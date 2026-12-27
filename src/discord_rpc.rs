use crate::config::DiscordRpcConfig;
use crate::models::Track;
use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::RwLock;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Verified live public SoundCloud Discord Application ID (confirmed via
/// `https://discord.com/api/v10/applications/802958833214423081/rpc` -> `"name": "SoundCloud"`).
pub const DEFAULT_SOUNDCLOUD_CLIENT_ID: &str = "802958833214423081";

/// Repository link exposed as a compact "GitHub" button in Discord Rich Presence.
pub const GITHUB_REPO_URL: &str = "https://github.com/ejesque/SoundCloudDesktop";

/// Public HTTPS URL of our dark squircle app icon (`assets/app_icon.png`) used in Privacy Mode.
pub const APP_ICON_URL: &str =
    "https://raw.githubusercontent.com/ejesque/SoundCloudDesktop/main/assets/app_icon.png";

/// Previously shipped broken placeholder ID (HTTP 404 on Discord API) that may still be stored
/// in existing users' `config.json`. Automatically migrated to [`DEFAULT_SOUNDCLOUD_CLIENT_ID`].
const LEGACY_INVALID_CLIENT_ID: &str = "1239620031521685605";

// Discord IPC framing opcodes
const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordRpcStatus {
    Disabled,
    Disconnected,
    Connected,
    Error(String),
}

#[derive(Debug, Clone)]
enum RpcCommand {
    UpdateConfig(DiscordRpcConfig),
    SetTrack {
        track: Track,
        is_playing: bool,
        position_secs: f64,
        duration_secs: f64,
    },
    Clear,
    Shutdown,
}

#[derive(Clone)]
pub struct DiscordRpcHandle {
    tx: Sender<RpcCommand>,
    status: Arc<RwLock<DiscordRpcStatus>>,
}

impl DiscordRpcHandle {
    pub fn spawn(initial_config: DiscordRpcConfig) -> Self {
        let (tx, rx) = unbounded();
        let initial_status = if initial_config.enabled {
            DiscordRpcStatus::Disconnected
        } else {
            DiscordRpcStatus::Disabled
        };
        let status = Arc::new(RwLock::new(initial_status));
        let status_clone = status.clone();

        std::thread::Builder::new()
            .name("discord-rpc".to_string())
            .spawn(move || rpc_worker(rx, initial_config, status_clone))
            .expect("Failed to spawn discord-rpc thread");

        Self { tx, status }
    }

    pub fn status(&self) -> DiscordRpcStatus {
        self.status.read().clone()
    }

    pub fn update_config(&self, config: DiscordRpcConfig) {
        let _ = self.tx.send(RpcCommand::UpdateConfig(config));
    }

    pub fn set_track(&self, track: Track, is_playing: bool, position_secs: f64, duration_secs: f64) {
        let _ = self.tx.send(RpcCommand::SetTrack {
            track,
            is_playing,
            position_secs,
            duration_secs,
        });
    }

    pub fn clear(&self) {
        let _ = self.tx.send(RpcCommand::Clear);
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(RpcCommand::Shutdown);
    }
}

/// Resolves the effective Discord Application ID, migrating empty or known-invalid legacy defaults
/// to [`DEFAULT_SOUNDCLOUD_CLIENT_ID`].
pub fn resolve_client_id(configured: &str) -> &str {
    let trimmed = configured.trim();
    if trimmed.is_empty() || trimmed == LEGACY_INVALID_CLIENT_ID {
        DEFAULT_SOUNDCLOUD_CLIENT_ID
    } else {
        trimmed
    }
}

#[derive(Debug)]
enum IpcError {
    Io(std::io::Error),
    Closed { code: Option<i64>, message: String },
    DiscordError { code: Option<i64>, message: String },
}

impl std::fmt::Display for IpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "IPC I/O error: {}", e),
            Self::Closed { code: Some(c), message } => {
                write!(f, "Discord closed IPC ({}): {}", c, message)
            }
            Self::Closed { code: None, message } => {
                write!(f, "Discord closed IPC: {}", message)
            }
            Self::DiscordError { code: Some(c), message } => {
                write!(f, "Discord RPC error ({}): {}", c, message)
            }
            Self::DiscordError { code: None, message } => {
                write!(f, "Discord RPC error: {}", message)
            }
        }
    }
}

impl From<std::io::Error> for IpcError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

struct DiscordIpcPipe<S = std::fs::File> {
    stream: S,
}

impl DiscordIpcPipe<std::fs::File> {
    fn connect() -> std::io::Result<Self> {
        #[cfg(windows)]
        {
            use std::fs::OpenOptions;
            for i in 0..10 {
                let path = format!(r"\\.\pipe\discord-ipc-{}", i);
                if let Ok(file) = OpenOptions::new().read(true).write(true).open(&path) {
                    return Ok(Self { stream: file });
                }
            }
            Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "Discord IPC pipe not found (is Discord running?)",
            ))
        }
        #[cfg(not(windows))]
        {
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Named pipe IPC is Windows-specific",
            ))
        }
    }
}

impl<S: Read + Write> DiscordIpcPipe<S> {
    fn send_packet(&mut self, opcode: u32, payload: &Value) -> std::io::Result<()> {
        let body = serde_json::to_vec(payload)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let mut header = [0u8; 8];
        header[0..4].copy_from_slice(&opcode.to_le_bytes());
        header[4..8].copy_from_slice(&(body.len() as u32).to_le_bytes());
        self.stream.write_all(&header)?;
        self.stream.write_all(&body)?;
        self.stream.flush()?;
        Ok(())
    }

    fn recv_packet(&mut self) -> std::io::Result<(u32, Value)> {
        let mut header = [0u8; 8];
        self.stream.read_exact(&mut header)?;
        let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if len > 1024 * 1024 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Discord IPC frame too large",
            ));
        }
        let mut buf = vec![0u8; len];
        self.stream.read_exact(&mut buf)?;
        let val: Value = serde_json::from_slice(&buf).unwrap_or(Value::Null);
        Ok((opcode, val))
    }

    /// Reads the next meaningful response frame, automatically replying to `PING` (op=3) with
    /// `PONG` (op=4) and turning `CLOSE` (op=2) or `evt == "ERROR"` into structured [`IpcError`]s.
    fn read_response(&mut self) -> Result<Value, IpcError> {
        loop {
            let (opcode, val) = self.recv_packet()?;
            match opcode {
                OP_PING => {
                    // Reply with PONG echoing payload
                    self.send_packet(OP_PONG, &val)?;
                }
                OP_PONG => continue,
                OP_CLOSE => {
                    let code = val.get("code").and_then(|v| v.as_i64());
                    let message = val
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Connection closed by Discord")
                        .to_string();
                    return Err(IpcError::Closed { code, message });
                }
                OP_FRAME => {
                    if let Some(err) = parse_discord_error_frame(&val) {
                        return Err(err);
                    }
                    return Ok(val);
                }
                other => {
                    tracing::debug!("Ignoring unexpected Discord IPC opcode {}", other);
                }
            }
        }
    }

    fn handshake(&mut self, client_id: &str) -> Result<Value, IpcError> {
        self.send_packet(
            OP_HANDSHAKE,
            &json!({
                "v": 1,
                "client_id": client_id,
            }),
        )?;
        let resp = self.read_response()?;
        let evt = resp.get("evt").and_then(|v| v.as_str()).unwrap_or_default();
        if !evt.is_empty() && evt != "READY" {
            return Err(IpcError::DiscordError {
                code: None,
                message: format!("Unexpected handshake event '{}'", evt),
            });
        }
        Ok(resp)
    }

    fn set_activity(&mut self, activity: Option<Value>) -> Result<Value, IpcError> {
        let pid = std::process::id();
        let nonce = format!(
            "sc-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        self.send_packet(
            OP_FRAME,
            &json!({
                "cmd": "SET_ACTIVITY",
                "args": {
                    "pid": pid,
                    "activity": activity,
                },
                "nonce": nonce,
            }),
        )?;
        self.read_response()
    }
}

fn parse_discord_error_frame(val: &Value) -> Option<IpcError> {
    if val.get("evt").and_then(|v| v.as_str()) == Some("ERROR") {
        let data = val.get("data").unwrap_or(val);
        let code = data.get("code").and_then(|v| v.as_i64());
        let message = data
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown Discord RPC error")
            .to_string();
        return Some(IpcError::DiscordError { code, message });
    }
    None
}

#[derive(Clone)]
struct LastTrackState {
    track: Track,
    is_playing: bool,
    position_secs: f64,
    duration_secs: f64,
    recorded_at: std::time::Instant,
}

impl LastTrackState {
    fn estimated_position_secs(&self) -> f64 {
        if self.is_playing {
            (self.position_secs + self.recorded_at.elapsed().as_secs_f64())
                .clamp(0.0, self.duration_secs.max(self.position_secs))
        } else {
            self.position_secs.max(0.0)
        }
    }
}

fn rpc_worker(
    rx: Receiver<RpcCommand>,
    mut config: DiscordRpcConfig,
    status: Arc<RwLock<DiscordRpcStatus>>,
) {
    let mut pipe: Option<DiscordIpcPipe<std::fs::File>> = None;
    let mut last_state: Option<LastTrackState> = None;
    let mut last_reconnect_attempt = std::time::Instant::now() - Duration::from_secs(60);

    let ensure_connected = |pipe: &mut Option<DiscordIpcPipe<std::fs::File>>,
                            cfg: &DiscordRpcConfig,
                            status: &Arc<RwLock<DiscordRpcStatus>>,
                            last_attempt: &mut std::time::Instant| {
        if !cfg.enabled {
            *status.write() = DiscordRpcStatus::Disabled;
            return false;
        }
        if pipe.is_some() {
            return true;
        }
        if last_attempt.elapsed() < Duration::from_secs(5) {
            return false;
        }
        *last_attempt = std::time::Instant::now();
        let cid = resolve_client_id(&cfg.client_id);
        match DiscordIpcPipe::connect() {
            Ok(mut p) => match p.handshake(cid) {
                Ok(_) => {
                    *pipe = Some(p);
                    *status.write() = DiscordRpcStatus::Connected;
                    true
                }
                Err(e) => {
                    tracing::warn!("Discord RPC handshake failed (client_id={}): {}", cid, e);
                    *status.write() = DiscordRpcStatus::Error(e.to_string());
                    false
                }
            },
            Err(_) => {
                *status.write() = DiscordRpcStatus::Disconnected;
                false
            }
        }
    };

    let push_state = |pipe: &mut Option<DiscordIpcPipe<std::fs::File>>,
                      cfg: &DiscordRpcConfig,
                      state: &Option<LastTrackState>,
                      status: &Arc<RwLock<DiscordRpcStatus>>| {
        let Some(p) = pipe.as_mut() else {
            return;
        };
        let now_secs = now_unix_secs();
        let activity = state
            .as_ref()
            .and_then(|s| build_activity_at(s, cfg, now_secs));
        match p.set_activity(activity) {
            Ok(_) => {
                *status.write() = DiscordRpcStatus::Connected;
            }
            Err(IpcError::DiscordError { code, message }) => {
                let err_str = match code {
                    Some(c) => format!("Discord RPC error ({}): {}", c, message),
                    None => format!("Discord RPC error: {}", message),
                };
                tracing::warn!("{}", err_str);
                *status.write() = DiscordRpcStatus::Error(err_str);
            }
            Err(IpcError::Closed { code, message }) => {
                let err_str = match code {
                    Some(c) => format!("Discord closed IPC ({}): {}", c, message),
                    None => format!("Discord closed IPC: {}", message),
                };
                tracing::warn!("{}", err_str);
                *pipe = None;
                *status.write() = DiscordRpcStatus::Error(err_str);
            }
            Err(IpcError::Io(e)) => {
                tracing::debug!("Discord IPC I/O failed: {}", e);
                *pipe = None;
                *status.write() = DiscordRpcStatus::Disconnected;
            }
        }
    };

    if config.enabled {
        ensure_connected(&mut pipe, &config, &status, &mut last_reconnect_attempt);
    }

    loop {
        match rx.recv_timeout(Duration::from_secs(4)) {
            Ok(RpcCommand::Shutdown) => {
                if let Some(mut p) = pipe.take() {
                    let _ = p.set_activity(None);
                }
                break;
            }
            Ok(RpcCommand::UpdateConfig(new_cfg)) => {
                let old_cid = resolve_client_id(&config.client_id).to_string();
                let new_cid = resolve_client_id(&new_cfg.client_id).to_string();
                let client_id_changed = old_cid != new_cid;
                let was_enabled = config.enabled;
                config = new_cfg;

                if !config.enabled {
                    if let Some(mut p) = pipe.take() {
                        let _ = p.set_activity(None);
                    }
                    *status.write() = DiscordRpcStatus::Disabled;
                } else {
                    if client_id_changed || !was_enabled {
                        if let Some(mut p) = pipe.take() {
                            let _ = p.set_activity(None);
                        }
                        last_reconnect_attempt = std::time::Instant::now() - Duration::from_secs(60);
                    }
                    if ensure_connected(&mut pipe, &config, &status, &mut last_reconnect_attempt) {
                        push_state(&mut pipe, &config, &last_state, &status);
                    }
                }
            }
            Ok(RpcCommand::SetTrack {
                track,
                is_playing,
                position_secs,
                duration_secs,
            }) => {
                // Avoid spamming Discord IPC if track/play-state/position didn't meaningfully change.
                let meaningful_change = match &last_state {
                    None => true,
                    Some(prev) => {
                        prev.track.id != track.id
                            || prev.is_playing != is_playing
                            || (prev.estimated_position_secs() - position_secs).abs() > 3.0
                            || (prev.duration_secs - duration_secs).abs() > 2.0
                    }
                };

                last_state = Some(LastTrackState {
                    track,
                    is_playing,
                    position_secs,
                    duration_secs,
                    recorded_at: std::time::Instant::now(),
                });

                if config.enabled
                    && meaningful_change
                    && ensure_connected(&mut pipe, &config, &status, &mut last_reconnect_attempt)
                {
                    push_state(&mut pipe, &config, &last_state, &status);
                }
            }
            Ok(RpcCommand::Clear) => {
                last_state = None;
                if let Some(p) = pipe.as_mut() {
                    if let Err(e) = p.set_activity(None) {
                        tracing::debug!("Discord RPC clear failed: {}", e);
                        pipe = None;
                        if config.enabled {
                            *status.write() = DiscordRpcStatus::Disconnected;
                        }
                    }
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                if config.enabled && pipe.is_none() {
                    if ensure_connected(&mut pipe, &config, &status, &mut last_reconnect_attempt)
                        && last_state.is_some()
                    {
                        push_state(&mut pipe, &config, &last_state, &status);
                    }
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn clamp_rpc_text(raw: &str, max_chars: usize) -> String {
    let mut s = raw.trim().to_string();
    if s.chars().count() > max_chars {
        s = s.chars().take(max_chars).collect();
    }
    while s.len() < 2 {
        s.push(' ');
    }
    s
}

fn build_activity_at(
    state: &LastTrackState,
    cfg: &DiscordRpcConfig,
    now_unix_secs: i64,
) -> Option<Value> {
    if !state.is_playing && !cfg.show_when_paused {
        return None;
    }

    let mut activity = serde_json::Map::new();
    // Activity type 2 = Listening to SoundCloud
    activity.insert("type".into(), json!(2));

    if cfg.hide_track_details {
        // Privacy mode: omit track title, artist, timestamps, and track link —
        // Discord displays simply "Listening to SoundCloud" with our dark squircle icon + GitHub button.
        activity.insert(
            "assets".into(),
            json!({
                "large_image": APP_ICON_URL,
                "large_text": "SoundCloudDesktop",
            }),
        );
        activity.insert(
            "buttons".into(),
            json!([
                {
                    "label": "GitHub",
                    "url": GITHUB_REPO_URL,
                }
            ]),
        );
        return Some(Value::Object(activity));
    }

    let details = clamp_rpc_text(&state.track.title, 128);
    let artist = state.track.artist_name().trim();
    let state_raw = if state.is_playing {
        format!("by {}", artist)
    } else {
        format!("Paused • by {}", artist)
    };
    let state_line = clamp_rpc_text(&state_raw, 128);

    activity.insert("details".into(), json!(details));
    activity.insert("state".into(), json!(state_line));

    // Discord IPC SET_ACTIVITY expects Unix timestamps in SECONDS (10-digit epoch, NOT milliseconds!).
    if cfg.show_timestamps && state.is_playing && state.duration_secs > 1.0 {
        let pos = state.estimated_position_secs().round() as i64;
        let dur = state.duration_secs.round().max(1.0) as i64;
        let start_secs = (now_unix_secs - pos).max(0);
        let end_secs = start_secs + dur;
        activity.insert(
            "timestamps".into(),
            json!({
                "start": start_secs,
                "end": end_secs,
            }),
        );
    }

    if cfg.show_artwork {
        let mut assets = serde_json::Map::new();
        if let Some(art) = state.track.artwork_500() {
            if is_valid_https_url(&art, 256) {
                assets.insert("large_image".into(), json!(art));
            }
        }
        assets.insert("large_text".into(), json!("SoundCloud"));
        activity.insert("assets".into(), Value::Object(assets));
    }

    let mut buttons = Vec::new();
    if let Some(ref url) = state.track.permalink_url {
        if is_valid_https_url(url, 512) {
            buttons.push(json!({
                "label": "Listen on SoundCloud",
                "url": url,
            }));
        }
    }
    buttons.push(json!({
        "label": "GitHub",
        "url": GITHUB_REPO_URL,
    }));
    activity.insert("buttons".into(), Value::Array(buttons));

    Some(Value::Object(activity))
}

fn is_valid_https_url(raw: &str, max_len: usize) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > max_len {
        return false;
    }
    match url::Url::parse(trimmed) {
        Ok(u) => u.scheme() == "https" && u.host_str().is_some(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::User;
    use std::io::Cursor;

    struct MockPipe {
        rx: Cursor<Vec<u8>>,
        tx: Vec<u8>,
    }

    impl MockPipe {
        fn new(incoming_frames: &[(u32, Value)]) -> Self {
            let mut buf = Vec::new();
            for (op, val) in incoming_frames {
                let body = serde_json::to_vec(val).unwrap();
                buf.extend_from_slice(&op.to_le_bytes());
                buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
                buf.extend_from_slice(&body);
            }
            Self {
                rx: Cursor::new(buf),
                tx: Vec::new(),
            }
        }

        fn sent_frames(&self) -> Vec<(u32, Value)> {
            let mut out = Vec::new();
            let mut idx = 0usize;
            while idx + 8 <= self.tx.len() {
                let op = u32::from_le_bytes(self.tx[idx..idx + 4].try_into().unwrap());
                let len = u32::from_le_bytes(self.tx[idx + 4..idx + 8].try_into().unwrap()) as usize;
                idx += 8;
                let val: Value = serde_json::from_slice(&self.tx[idx..idx + len]).unwrap();
                idx += len;
                out.push((op, val));
            }
            out
        }
    }

    impl Read for MockPipe {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.rx.read(buf)
        }
    }

    impl Write for MockPipe {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.tx.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn resolves_and_migrates_legacy_invalid_client_id() {
        assert_eq!(resolve_client_id(""), DEFAULT_SOUNDCLOUD_CLIENT_ID);
        assert_eq!(
            resolve_client_id("1239620031521685605"),
            DEFAULT_SOUNDCLOUD_CLIENT_ID
        );
        assert_eq!(resolve_client_id("999888777666555444"), "999888777666555444");
    }

    #[test]
    fn builds_valid_listening_activity_with_unix_seconds_timestamps() {
        let track = Track {
            id: 42,
            title: "Midnight City".into(),
            artwork_url: Some("https://i1.sndcdn.com/artworks-abc-large.jpg".into()),
            permalink_url: Some("https://soundcloud.com/m83/midnight-city".into()),
            user: Some(User {
                username: "M83".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let state = LastTrackState {
            track,
            is_playing: true,
            position_secs: 30.0,
            duration_secs: 243.0,
            recorded_at: std::time::Instant::now(),
        };
        let cfg = DiscordRpcConfig::default();
        let now_secs = 1_735_000_000_i64;
        let act = build_activity_at(&state, &cfg, now_secs).unwrap();

        assert_eq!(act["type"], json!(2));
        assert_eq!(act["details"], json!("Midnight City"));
        assert_eq!(act["state"], json!("by M83"));

        // Verify Unix SECONDS (not milliseconds!)
        let start = act["timestamps"]["start"].as_i64().unwrap();
        let end = act["timestamps"]["end"].as_i64().unwrap();
        assert_eq!(start, now_secs - 30);
        assert_eq!(end, start + 243);
        assert!(start < 10_000_000_000, "timestamp must be in seconds, not milliseconds");

        assert_eq!(
            act["assets"]["large_image"],
            json!("https://i1.sndcdn.com/artworks-abc-t500x500.jpg")
        );
        assert_eq!(act["buttons"][0]["label"], json!("Listen on SoundCloud"));
        assert_eq!(
            act["buttons"][0]["url"],
            json!("https://soundcloud.com/m83/midnight-city")
        );
        assert_eq!(act["buttons"][1]["label"], json!("GitHub"));
        assert_eq!(act["buttons"][1]["url"], json!(GITHUB_REPO_URL));
        // Must never set secrets alongside buttons
        assert!(act.get("secrets").is_none());
    }

    #[test]
    fn hide_track_details_omits_track_info_and_keeps_github_button() {
        let track = Track {
            id: 77,
            title: "Secret Track".into(),
            artwork_url: Some("https://i1.sndcdn.com/artworks-xyz-large.jpg".into()),
            permalink_url: Some("https://soundcloud.com/artist/secret".into()),
            user: Some(User {
                username: "Hidden Artist".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let state = LastTrackState {
            track,
            is_playing: true,
            position_secs: 12.0,
            duration_secs: 180.0,
            recorded_at: std::time::Instant::now(),
        };
        let cfg = DiscordRpcConfig {
            hide_track_details: true,
            ..Default::default()
        };
        let act = build_activity_at(&state, &cfg, 1_735_000_000).unwrap();

        assert_eq!(act["type"], json!(2));
        assert!(act.get("details").is_none());
        assert!(act.get("state").is_none());
        assert!(act.get("timestamps").is_none());
        assert_eq!(act["assets"]["large_image"], json!(APP_ICON_URL));
        assert_eq!(act["assets"]["large_text"], json!("SoundCloudDesktop"));
        assert_eq!(act["buttons"].as_array().unwrap().len(), 1);
        assert_eq!(act["buttons"][0]["label"], json!("GitHub"));
        assert_eq!(act["buttons"][0]["url"], json!(GITHUB_REPO_URL));
    }

    #[test]
    fn handles_ping_pong_handshake_ready_and_error_frames() {
        // 1. Handshake receives PING first, replies PONG, then receives READY
        let mock = MockPipe::new(&[
            (OP_PING, json!({"nonce": "ping-1"})),
            (OP_FRAME, json!({"cmd": "DISPATCH", "evt": "READY", "data": {"v": 1}})),
        ]);
        let mut pipe = DiscordIpcPipe { stream: mock };
        pipe.handshake(DEFAULT_SOUNDCLOUD_CLIENT_ID).unwrap();
        let sent = pipe.stream.sent_frames();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].0, OP_HANDSHAKE);
        assert_eq!(sent[0].1["client_id"], json!(DEFAULT_SOUNDCLOUD_CLIENT_ID));
        assert_eq!(sent[1].0, OP_PONG);
        assert_eq!(sent[1].1["nonce"], json!("ping-1"));

        // 2. Discord evt == "ERROR" surfaces exact message
        let mock_err = MockPipe::new(&[(
            OP_FRAME,
            json!({
                "cmd": "SET_ACTIVITY",
                "evt": "ERROR",
                "data": {"code": 4000, "message": "Invalid Client ID"}
            }),
        )]);
        let mut pipe_err = DiscordIpcPipe { stream: mock_err };
        let err = pipe_err.set_activity(None).unwrap_err();
        assert!(err.to_string().contains("Invalid Client ID"));

        // 3. Discord OP_CLOSE surfaces exact close message
        let mock_close = MockPipe::new(&[(
            OP_CLOSE,
            json!({"code": 4000, "message": "Invalid Client ID"}),
        )]);
        let mut pipe_close = DiscordIpcPipe { stream: mock_close };
        let err = pipe_close.handshake("bad").unwrap_err();
        assert!(err.to_string().contains("4000"));
        assert!(err.to_string().contains("Invalid Client ID"));
    }
}
