use crate::audio::output::AudioSharedBuffer;
use crate::config::LocalBroadcastConfig;
use crate::models::Track;
use crate::updater::CURRENT_VERSION;
use crossbeam_channel::Sender;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::watch;

/// Maximum incoming HTTP request size (headers + small JSON control body).
const MAX_HTTP_REQUEST_BYTES: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BroadcastStatus {
    Disabled,
    Running {
        port: u16,
        sample_rate: u32,
        listeners: usize,
    },
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastControlCommand {
    Play,
    Pause,
    Toggle,
    Next,
    Prev,
}

#[derive(Debug, Clone, Serialize)]
pub struct BroadcastAudioFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub bit_depth: u16,
    pub encoding: &'static str,
    pub wav_url: String,
    pub pcm_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BroadcastTrackInfo {
    pub id: u64,
    pub urn: Option<String>,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<u64>,
    pub genre: Option<String>,
    pub artwork_url: Option<String>,
    pub permalink_url: Option<String>,
    pub duration_ms: u64,
    pub likes_count: Option<u64>,
    pub playback_count: Option<u64>,
}

impl BroadcastTrackInfo {
    pub fn from_track(track: &Track) -> Self {
        Self {
            id: track.id,
            urn: track
                .urn
                .clone()
                .or_else(|| (track.id != 0).then(|| format!("soundcloud:tracks:{}", track.id))),
            title: track.title.clone(),
            artist: track.artist_name().to_string(),
            artist_id: track.user.as_ref().map(|u| u.id),
            genre: track.genre.clone().filter(|g| !g.trim().is_empty()),
            artwork_url: track.artwork_500(),
            permalink_url: track.permalink_url.clone(),
            duration_ms: track.effective_duration_ms(),
            likes_count: track.likes_count,
            playback_count: track.playback_count,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BroadcastSnapshot {
    pub app: &'static str,
    pub version: &'static str,
    pub status: String,
    pub is_playing: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub volume: f32,
    pub muted: bool,
    pub audio_level: f32,
    pub bass_level: f32,
    pub beat_pulse: f32,
    pub audio_format: BroadcastAudioFormat,
    pub track: Option<BroadcastTrackInfo>,
    pub updated_at_ms: u64,
}

impl BroadcastSnapshot {
    fn idle(port: u16, sample_rate: u32) -> Self {
        Self {
            app: "SoundCloudDesktop",
            version: CURRENT_VERSION,
            status: "idle".to_string(),
            is_playing: false,
            position_secs: 0.0,
            duration_secs: 0.0,
            volume: 0.8,
            muted: false,
            audio_level: 0.0,
            bass_level: 0.0,
            beat_pulse: 0.0,
            audio_format: make_audio_format(port, sample_rate),
            track: None,
            updated_at_ms: now_unix_ms(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct BroadcastStateInput {
    pub status_label: &'static str,
    pub is_playing: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub volume: f32,
    pub muted: bool,
    pub audio_level: f32,
    pub bass_level: f32,
    pub beat_pulse: f32,
    pub track: Option<Track>,
}

struct SharedServerState {
    audio: Arc<AudioSharedBuffer>,
    snapshot_json: RwLock<Arc<String>>,
    event_tx: watch::Sender<Arc<String>>,
    allow_control: AtomicBool,
    listeners: AtomicUsize,
    control_tx: Sender<BroadcastControlCommand>,
    wake_cb: Arc<dyn Fn() + Send + Sync>,
    status: RwLock<BroadcastStatus>,
}

struct ListenerGuard {
    shared: Arc<SharedServerState>,
}

impl ListenerGuard {
    fn new(shared: Arc<SharedServerState>) -> Self {
        let count = shared.listeners.fetch_add(1, Ordering::Relaxed) + 1;
        update_running_listeners(&shared.status, count);
        Self { shared }
    }
}

impl Drop for ListenerGuard {
    fn drop(&mut self) {
        let prev = self.shared.listeners.fetch_sub(1, Ordering::Relaxed);
        let count = prev.saturating_sub(1);
        update_running_listeners(&self.shared.status, count);
    }
}

fn update_running_listeners(status_lock: &RwLock<BroadcastStatus>, count: usize) {
    let mut guard = status_lock.write();
    if let BroadcastStatus::Running { listeners, .. } = &mut *guard {
        *listeners = count;
    }
}

/// Manages the localhost-only HTTP/SSE/WAV/PCM broadcast server for external processes (game mods,
/// OBS overlays, audio visualizers, etc.). Disabled by default with zero CPU/audio overhead.
pub struct LocalBroadcastHandle {
    rt: Handle,
    shared: Arc<SharedServerState>,
    stop_tx: watch::Sender<u64>,
    generation: u64,
    active_port: u16,
    enabled: bool,
}

impl LocalBroadcastHandle {
    pub fn new(
        rt: Handle,
        audio: Arc<AudioSharedBuffer>,
        initial_config: LocalBroadcastConfig,
        control_tx: Sender<BroadcastControlCommand>,
        wake_cb: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let initial_json = Arc::new(
            serde_json::to_string(&BroadcastSnapshot::idle(
                initial_config.port,
                audio.output_sample_rate,
            ))
            .unwrap_or_else(|_| "{}".to_string()),
        );
        let (event_tx, _event_rx) = watch::channel(initial_json.clone());
        let (stop_tx, _stop_rx) = watch::channel(0u64);

        let shared = Arc::new(SharedServerState {
            audio,
            snapshot_json: RwLock::new(initial_json),
            event_tx,
            allow_control: AtomicBool::new(initial_config.allow_control),
            listeners: AtomicUsize::new(0),
            control_tx,
            wake_cb,
            status: RwLock::new(BroadcastStatus::Disabled),
        });

        let mut handle = Self {
            rt,
            shared,
            stop_tx,
            generation: 0,
            active_port: initial_config.port,
            enabled: false,
        };
        handle.apply_config(initial_config);
        handle
    }

    pub fn apply_config(&mut self, cfg: LocalBroadcastConfig) {
        self.shared
            .allow_control
            .store(cfg.allow_control, Ordering::Relaxed);

        let needs_restart = self.enabled != cfg.enabled || self.active_port != cfg.port;
        if !needs_restart {
            return;
        }

        // Stop any running server generation cleanly
        self.generation = self.generation.wrapping_add(1);
        let gen_id = self.generation;
        let _ = self.stop_tx.send(gen_id);

        self.enabled = cfg.enabled;
        self.active_port = cfg.port;

        if !cfg.enabled {
            self.shared.audio.set_broadcast_enabled(false);
            self.shared.listeners.store(0, Ordering::Relaxed);
            *self.shared.status.write() = BroadcastStatus::Disabled;
            return;
        }

        self.shared.audio.set_broadcast_enabled(true);
        let shared = self.shared.clone();
        let mut stop_rx = self.stop_tx.subscribe();
        let requested_port = cfg.port;

        self.rt.spawn(async move {
            let bind_addr = format!("127.0.0.1:{requested_port}");
            let listener = match TcpListener::bind(&bind_addr).await {
                Ok(l) => l,
                Err(e) => {
                    tracing::warn!("Local Broadcast failed to bind {}: {}", bind_addr, e);
                    shared.audio.set_broadcast_enabled(false);
                    *shared.status.write() = BroadcastStatus::Error(format!(
                        "Cannot bind 127.0.0.1:{requested_port}: {e}"
                    ));
                    return;
                }
            };

            let bound_port = listener
                .local_addr()
                .map(|a| a.port())
                .unwrap_or(requested_port);
            let sample_rate = shared.audio.output_sample_rate;
            *shared.status.write() = BroadcastStatus::Running {
                port: bound_port,
                sample_rate,
                listeners: 0,
            };
            tracing::info!(
                "Local Broadcast server listening on http://127.0.0.1:{} ({} Hz stereo s16le)",
                bound_port,
                sample_rate
            );

            loop {
                tokio::select! {
                    changed = stop_rx.changed() => {
                        if changed.is_err() || *stop_rx.borrow() != gen_id {
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _peer)) => {
                                let _ = stream.set_nodelay(true);
                                let client_shared = shared.clone();
                                let client_stop = stop_rx.clone();
                                tokio::spawn(async move {
                                    handle_client(stream, bound_port, gen_id, client_shared, client_stop).await;
                                });
                            }
                            Err(e) => {
                                tracing::debug!("Local Broadcast accept error: {}", e);
                                tokio::time::sleep(Duration::from_millis(50)).await;
                            }
                        }
                    }
                }
            }
            tracing::info!("Local Broadcast server on 127.0.0.1:{} stopped", bound_port);
        });
    }

    pub fn update_state(&self, input: &BroadcastStateInput) {
        if !self.enabled {
            return;
        }
        let port = match *self.shared.status.read() {
            BroadcastStatus::Running { port, .. } => port,
            _ => self.active_port,
        };
        let snap = BroadcastSnapshot {
            app: "SoundCloudDesktop",
            version: CURRENT_VERSION,
            status: input.status_label.to_string(),
            is_playing: input.is_playing,
            position_secs: (input.position_secs * 100.0).round() / 100.0,
            duration_secs: (input.duration_secs * 100.0).round() / 100.0,
            volume: (input.volume * 1000.0).round() / 1000.0,
            muted: input.muted,
            audio_level: (input.audio_level * 1000.0).round() / 1000.0,
            bass_level: (input.bass_level * 1000.0).round() / 1000.0,
            beat_pulse: (input.beat_pulse * 1000.0).round() / 1000.0,
            audio_format: make_audio_format(port, self.shared.audio.output_sample_rate),
            track: input.track.as_ref().map(BroadcastTrackInfo::from_track),
            updated_at_ms: now_unix_ms(),
        };
        if let Ok(json) = serde_json::to_string(&snap) {
            let arc = Arc::new(json);
            *self.shared.snapshot_json.write() = arc.clone();
            let _ = self.shared.event_tx.send(arc);
        }
    }

    pub fn status(&self) -> BroadcastStatus {
        self.shared.status.read().clone()
    }
}

impl Drop for LocalBroadcastHandle {
    fn drop(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        let _ = self.stop_tx.send(self.generation);
        self.shared.audio.set_broadcast_enabled(false);
    }
}

fn make_audio_format(port: u16, sample_rate: u32) -> BroadcastAudioFormat {
    BroadcastAudioFormat {
        sample_rate,
        channels: 2,
        bit_depth: 16,
        encoding: "pcm_s16le",
        wav_url: format!("http://127.0.0.1:{port}/audio.wav"),
        pcm_url: format!("http://127.0.0.1:{port}/audio.pcm"),
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Builds a standard 44-byte RIFF/WAVE header for an infinite live stereo 16-bit PCM stream.
pub(crate) fn build_streaming_wav_header(sample_rate: u32, channels: u16) -> [u8; 44] {
    let bits_per_sample: u16 = 16;
    let block_align: u16 = channels * (bits_per_sample / 8);
    let byte_rate: u32 = sample_rate * block_align as u32;
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&u32::MAX.to_le_bytes()); // streaming unknown total length
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // AudioFormat = 1 (PCM)
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    h[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    h[32..34].copy_from_slice(&block_align.to_le_bytes());
    h[34..36].copy_from_slice(&bits_per_sample.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&u32::MAX.to_le_bytes()); // streaming unknown data length
    h
}

#[derive(Deserialize)]
struct ControlBody {
    action: String,
}

fn parse_control_command(action: &str) -> Option<BroadcastControlCommand> {
    match action.trim().to_ascii_lowercase().as_str() {
        "play" => Some(BroadcastControlCommand::Play),
        "pause" => Some(BroadcastControlCommand::Pause),
        "toggle" | "play_pause" | "playpause" => Some(BroadcastControlCommand::Toggle),
        "next" | "skip" => Some(BroadcastControlCommand::Next),
        "prev" | "previous" => Some(BroadcastControlCommand::Prev),
        _ => None,
    }
}

async fn handle_client(
    mut stream: TcpStream,
    port: u16,
    gen_id: u64,
    shared: Arc<SharedServerState>,
    stop_rx: watch::Receiver<u64>,
) {
    let mut req_buf = vec![0u8; MAX_HTTP_REQUEST_BYTES];
    let mut total_read = 0usize;
    let mut header_end = None;

    // Read HTTP request headers (with short timeout so idle probes don't linger)
    let read_res = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if total_read >= req_buf.len() {
                break;
            }
            let n = stream.read(&mut req_buf[total_read..]).await?;
            if n == 0 {
                break;
            }
            total_read += n;
            if let Some(pos) = find_subsequence(&req_buf[..total_read], b"\r\n\r\n") {
                header_end = Some(pos + 4);
                break;
            }
        }
        Ok::<(), std::io::Error>(())
    })
    .await;

    if read_res.is_err() || total_read == 0 {
        return;
    }

    let hdr_end = header_end.unwrap_or(total_read);
    let header_str = String::from_utf8_lossy(&req_buf[..hdr_end]);
    let mut lines = header_str.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let raw_target = parts.next().unwrap_or("/");
    let (path, query) = raw_target
        .split_once('?')
        .map(|(p, q)| (p, Some(q)))
        .unwrap_or((raw_target, None));

    // Read remaining POST body if Content-Length was specified
    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse::<usize>().unwrap_or(0).min(2048);
            }
        }
    }
    let mut body_bytes = req_buf[hdr_end..total_read].to_vec();
    if content_length > body_bytes.len() {
        let remaining = content_length - body_bytes.len();
        let mut rest = vec![0u8; remaining];
        if tokio::time::timeout(Duration::from_secs(2), stream.read_exact(&mut rest))
            .await
            .is_ok()
        {
            body_bytes.extend_from_slice(&rest);
        }
    }

    if method.eq_ignore_ascii_case("OPTIONS") {
        let resp = "HTTP/1.1 204 No Content\r\n\
            Access-Control-Allow-Origin: *\r\n\
            Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
            Access-Control-Allow-Headers: Content-Type\r\n\
            Connection: close\r\n\r\n";
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }

    match (method, path) {
        ("GET", "/") => {
            let sr = shared.audio.output_sample_rate;
            let index = serde_json::json!({
                "app": "SoundCloudDesktop",
                "version": CURRENT_VERSION,
                "endpoints": {
                    "now_playing": format!("http://127.0.0.1:{port}/now-playing"),
                    "events_sse": format!("http://127.0.0.1:{port}/events"),
                    "audio_wav": format!("http://127.0.0.1:{port}/audio.wav"),
                    "audio_pcm": format!("http://127.0.0.1:{port}/audio.pcm"),
                    "control": format!("http://127.0.0.1:{port}/control")
                },
                "audio_format": make_audio_format(port, sr),
                "control_enabled": shared.allow_control.load(Ordering::Relaxed)
            });
            send_json_response(&mut stream, "200 OK", &index.to_string()).await;
        }
        ("GET", "/now-playing") | ("GET", "/status") => {
            let body = shared.snapshot_json.read().clone();
            send_json_response(&mut stream, "200 OK", body.as_str()).await;
        }
        ("GET", "/events") => {
            serve_sse_stream(stream, gen_id, shared, stop_rx).await;
        }
        ("GET", "/audio.wav") => {
            serve_audio_stream(stream, true, gen_id, shared, stop_rx).await;
        }
        ("GET", "/audio.pcm") => {
            serve_audio_stream(stream, false, gen_id, shared, stop_rx).await;
        }
        ("POST", "/control") => {
            if !shared.allow_control.load(Ordering::Relaxed) {
                send_json_response(
                    &mut stream,
                    "403 Forbidden",
                    r#"{"ok":false,"error":"External playback control is disabled in Settings"}"#,
                )
                .await;
                return;
            }
            let action_from_body = serde_json::from_slice::<ControlBody>(&body_bytes)
                .ok()
                .map(|b| b.action);
            let action_from_query = query.and_then(|q| {
                q.split('&').find_map(|pair| {
                    let (k, v) = pair.split_once('=')?;
                    (k == "action").then(|| v.to_string())
                })
            });
            let cmd = action_from_body
                .or(action_from_query)
                .as_deref()
                .and_then(parse_control_command);
            match cmd {
                Some(c) => {
                    let _ = shared.control_tx.send(c);
                    (shared.wake_cb)();
                    send_json_response(&mut stream, "200 OK", r#"{"ok":true}"#).await;
                }
                None => {
                    send_json_response(
                        &mut stream,
                        "400 Bad Request",
                        r#"{"ok":false,"error":"Expected action: play, pause, toggle, next, or prev"}"#,
                    )
                    .await;
                }
            }
        }
        _ => {
            send_json_response(
                &mut stream,
                "404 Not Found",
                r#"{"error":"Unknown endpoint. Try /, /now-playing, /events, /audio.wav, /audio.pcm"}"#,
            )
            .await;
        }
    }
}

async fn send_json_response(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Cache-Control: no-store\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
}

async fn serve_sse_stream(
    mut stream: TcpStream,
    gen_id: u64,
    shared: Arc<SharedServerState>,
    mut stop_rx: watch::Receiver<u64>,
) {
    let _guard = ListenerGuard::new(shared.clone());
    let headers = "HTTP/1.1 200 OK\r\n\
        Content-Type: text/event-stream; charset=utf-8\r\n\
        Cache-Control: no-cache\r\n\
        Access-Control-Allow-Origin: *\r\n\
        Connection: keep-alive\r\n\r\n";
    if stream.write_all(headers.as_bytes()).await.is_err() {
        return;
    }

    let mut event_rx = shared.event_tx.subscribe();
    let initial = event_rx.borrow_and_update().clone();
    let first_msg = format!("event: now_playing\ndata: {initial}\n\n");
    if stream.write_all(first_msg.as_bytes()).await.is_err() {
        return;
    }

    let mut ping = tokio::time::interval(Duration::from_secs(15));
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ping.tick().await;

    loop {
        tokio::select! {
            changed = stop_rx.changed() => {
                if changed.is_err() || *stop_rx.borrow() != gen_id {
                    break;
                }
            }
            ev = event_rx.changed() => {
                if ev.is_err() {
                    break;
                }
                let payload = event_rx.borrow().clone();
                let msg = format!("event: now_playing\ndata: {payload}\n\n");
                if stream.write_all(msg.as_bytes()).await.is_err() {
                    break;
                }
            }
            _ = ping.tick() => {
                if stream.write_all(b": ping\n\n").await.is_err() {
                    break;
                }
            }
        }
    }
}

async fn serve_audio_stream(
    mut stream: TcpStream,
    as_wav: bool,
    gen_id: u64,
    shared: Arc<SharedServerState>,
    mut stop_rx: watch::Receiver<u64>,
) {
    let _guard = ListenerGuard::new(shared.clone());
    let sample_rate = shared.audio.output_sample_rate.max(8000);
    let content_type = if as_wav {
        "audio/wav".to_string()
    } else {
        format!("audio/L16; rate={sample_rate}; channels=2")
    };
    let headers = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: {content_type}\r\n\
         Cache-Control: no-store\r\n\
         Access-Control-Allow-Origin: *\r\n\
         X-Audio-Sample-Rate: {sample_rate}\r\n\
         X-Audio-Channels: 2\r\n\
         X-Audio-Bit-Depth: 16\r\n\
         X-Audio-Format: pcm_s16le\r\n\
         Connection: close\r\n\r\n"
    );
    if stream.write_all(headers.as_bytes()).await.is_err() {
        return;
    }

    if as_wav {
        let wav_hdr = build_streaming_wav_header(sample_rate, 2);
        if stream.write_all(&wav_hdr).await.is_err() {
            return;
        }
    }

    // Start reading slightly behind the live head (~40ms) for immediate smooth playback
    let prefill = (sample_rate as u64 / 25).max(256);
    let mut cursor = shared.audio.broadcast_write_frame().saturating_sub(prefill);
    let tick_ms = 15u64;
    let silence_frames = ((sample_rate as u64 * tick_ms) / 1000).max(128) as usize;
    let max_chunk_frames = (sample_rate as usize / 8).max(4096);
    let mut pcm_buf = Vec::with_capacity(max_chunk_frames * 4);
    let mut idle_ticks = 0u32;

    let mut ticker = tokio::time::interval(Duration::from_millis(tick_ms));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            changed = stop_rx.changed() => {
                if changed.is_err() || *stop_rx.borrow() != gen_id {
                    break;
                }
            }
            _ = ticker.tick() => {
                pcm_buf.clear();
                let frames = shared
                    .audio
                    .read_broadcast_pcm_s16le(&mut cursor, &mut pcm_buf, max_chunk_frames);
                if frames > 0 {
                    idle_ticks = 0;
                    if stream.write_all(&pcm_buf).await.is_err() {
                        break;
                    }
                } else {
                    // If audio hardware isn't advancing (e.g. headless/no audio device), keep radio
                    // clients alive with timed digital silence after a short 60ms grace period.
                    idle_ticks = idle_ticks.saturating_add(1);
                    if idle_ticks >= 4 {
                        pcm_buf.resize(silence_frames * 4, 0);
                        if stream.write_all(&pcm_buf).await.is_err() {
                            break;
                        }
                    }
                }
            }
        }
    }
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::output::AudioSharedBuffer;
    use crossbeam_channel::unbounded;

    #[test]
    fn wav_header_is_valid_44_byte_streaming_pcm() {
        let h = build_streaming_wav_header(48_000, 2);
        assert_eq!(&h[0..4], b"RIFF");
        assert_eq!(&h[8..12], b"WAVE");
        assert_eq!(&h[12..16], b"fmt ");
        assert_eq!(u16::from_le_bytes([h[20], h[21]]), 1); // PCM
        assert_eq!(u16::from_le_bytes([h[22], h[23]]), 2); // stereo
        assert_eq!(u32::from_le_bytes([h[24], h[25], h[26], h[27]]), 48_000);
        assert_eq!(u32::from_le_bytes([h[28], h[29], h[30], h[31]]), 192_000);
        assert_eq!(u16::from_le_bytes([h[32], h[33]]), 4); // block align
        assert_eq!(u16::from_le_bytes([h[34], h[35]]), 16); // bits per sample
        assert_eq!(&h[36..40], b"data");
    }

    #[test]
    fn broadcast_server_serves_metadata_wav_pcm_and_control_over_localhost() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();

        // Create audio buffer with local speakers MUTED to verify broadcast still taps full-scale stereo!
        let (shared_audio, mut consumer) = AudioSharedBuffer::create_pair(48_000, 0.8, true);
        let (ctrl_tx, ctrl_rx) = unbounded();
        let wake = Arc::new(|| {});

        // Pick an ephemeral free localhost port (port 0 binds OS-assigned port)
        let mut handle = LocalBroadcastHandle::new(
            rt.handle().clone(),
            shared_audio.clone(),
            LocalBroadcastConfig {
                enabled: true,
                port: 0,
                allow_control: false,
            },
            ctrl_tx,
            wake,
        );

        // Wait until listener binds
        let mut bound_port = 0u16;
        for _ in 0..50 {
            if let BroadcastStatus::Running { port, .. } = handle.status() {
                bound_port = port;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_ne!(bound_port, 0, "broadcast server should bind localhost port");

        // Feed stereo tone into audio engine while muted
        shared_audio.set_playing(true);
        let mut samples = Vec::with_capacity(4800 * 2);
        for i in 0..4800 {
            let s = ((i as f32) * 0.1).sin() * 0.5;
            samples.push(s);
            samples.push(-s);
        }
        shared_audio.try_push_stereo_samples(&samples);
        let mut out_local = vec![0.0f32; 4800 * 2];
        consumer.fill_output(&mut out_local, 2);
        // Local output is muted (near zero), yet broadcast tap captured full-scale stereo!
        assert!(out_local.iter().all(|&x| x.abs() < 1e-4));
        assert!(shared_audio.broadcast_write_frame() >= 4800);

        handle.update_state(&BroadcastStateInput {
            status_label: "playing",
            is_playing: true,
            position_secs: 12.34,
            duration_secs: 180.0,
            volume: 0.75,
            muted: true,
            audio_level: 0.5,
            bass_level: 0.4,
            beat_pulse: 0.2,
            track: Some(Track {
                id: 777,
                title: "GTA VI Radio Test".into(),
                duration: 180_000,
                ..Default::default()
            }),
        });

        rt.block_on(async {
            // 1. GET /now-playing returns live JSON track metadata
            let mut s = TcpStream::connect(("127.0.0.1", bound_port)).await.unwrap();
            s.write_all(b"GET /now-playing HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .await
                .unwrap();
            let mut resp = Vec::new();
            s.read_to_end(&mut resp).await.unwrap();
            let text = String::from_utf8_lossy(&resp);
            assert!(text.contains("200 OK"), "unexpected /now-playing: {text}");
            assert!(text.contains("GTA VI Radio Test"));
            assert!(text.contains("\"sample_rate\":48000"));

            // 2. GET /audio.wav returns 44-byte RIFF/WAVE header + live non-zero stereo PCM bytes
            let mut ws = TcpStream::connect(("127.0.0.1", bound_port)).await.unwrap();
            ws.write_all(b"GET /audio.wav HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .await
                .unwrap();
            let mut wav_buf = vec![0u8; 2048];
            let mut got = 0usize;
            while got < 512 {
                let n = tokio::time::timeout(Duration::from_secs(2), ws.read(&mut wav_buf[got..]))
                    .await
                    .unwrap()
                    .unwrap();
                assert!(n > 0);
                got += n;
            }
            let hdr_pos = find_subsequence(&wav_buf[..got], b"\r\n\r\n").unwrap() + 4;
            let wav_data = &wav_buf[hdr_pos..got];
            assert_eq!(&wav_data[0..4], b"RIFF");
            assert_eq!(&wav_data[8..12], b"WAVE");
            assert!(
                wav_data[44..].iter().any(|&b| b != 0),
                "expected live non-zero PCM audio even while local speakers are muted"
            );
            drop(ws);

            // 3. POST /control is rejected with 403 while allow_control is false
            let mut cs = TcpStream::connect(("127.0.0.1", bound_port)).await.unwrap();
            let body = r#"{"action":"next"}"#;
            let req = format!(
                "POST /control HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            cs.write_all(req.as_bytes()).await.unwrap();
            let mut cresp = Vec::new();
            cs.read_to_end(&mut cresp).await.unwrap();
            assert!(String::from_utf8_lossy(&cresp).contains("403 Forbidden"));
        });

        // 4. Enable allow_control and verify POST /control delivers BroadcastControlCommand::Next
        handle.apply_config(LocalBroadcastConfig {
            enabled: true,
            port: bound_port,
            allow_control: true,
        });
        // Note: port changed from 0 -> bound_port triggers clean rebind on bound_port; wait briefly
        std::thread::sleep(Duration::from_millis(40));
        rt.block_on(async {
            let mut cs = TcpStream::connect(("127.0.0.1", bound_port)).await.unwrap();
            let body = r#"{"action":"next"}"#;
            let req = format!(
                "POST /control HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            cs.write_all(req.as_bytes()).await.unwrap();
            let mut cresp = Vec::new();
            cs.read_to_end(&mut cresp).await.unwrap();
            assert!(String::from_utf8_lossy(&cresp).contains("200 OK"));
        });
        assert_eq!(ctrl_rx.try_recv().ok(), Some(BroadcastControlCommand::Next));
    }
}
