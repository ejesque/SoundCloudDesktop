pub mod decoder;
pub mod output;

use crate::api::SoundCloudClient;
pub use crate::api::hls::is_definitely_unavailable;
use crate::api::hls::{HlsPlaylist, ResolvedAudioStream, StreamUnavailableError};
use crate::audio::decoder::{
    ChannelMediaSource, StereoResampler, apply_cosine_crossfade, build_format_hint,
    decode_audio_bytes, decode_media_source_continuous, decrypt_hls_segment,
    prepare_hls_segment_for_stream, resample_stereo, trim_leading_priming_silence,
};
use crate::audio::output::{AudioOutput, AudioSharedBuffer, SPECTRUM_BANDS};
use crate::config::AudioQuality;
use crate::models::{StreamQualityBadge, Track};
use anyhow::{Result, anyhow};
use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::runtime::Handle;

/// Pre-buffer target in seconds before unmuting/starting playback so network/decode jitter
/// never causes startup micro-stuttering.
const PREBUFFER_TARGET_SECS: f64 = 1.25;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackStatus {
    Idle,
    Loading,
    Playing,
    Paused,
    Unavailable {
        reason: String,
        permalink_url: Option<String>,
    },
    Error(String),
}

#[derive(Debug, Clone)]
pub struct AudioSnapshot {
    pub status: PlaybackStatus,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub leading_silence_secs: f64,
    pub buffered_secs: f64,
    pub audio_level: f32,
    pub bass_level: f32,
    pub beat_pulse: f32,
    pub quality_badge: Option<StreamQualityBadge>,
    pub track_finished: bool,
}

enum ActiveSource {
    None,
    Progressive {
        decoded_stereo: Arc<Vec<f32>>,
        sample_rate: u32,
    },
    Hls {
        playlist: HlsPlaylist,
        init_segment: Option<Arc<Vec<u8>>>,
    },
}

pub struct AudioEngine {
    _output: Option<AudioOutput>,
    shared: Arc<AudioSharedBuffer>,
    generation: Arc<AtomicU64>,
    status: Arc<RwLock<PlaybackStatus>>,
    duration_secs: Arc<RwLock<f64>>,
    leading_silence_secs: Arc<RwLock<f64>>,
    resolved_track: Arc<RwLock<Option<Track>>>,
    quality_badge: Arc<RwLock<Option<StreamQualityBadge>>>,
    active_source: Arc<RwLock<ActiveSource>>,
    client: SoundCloudClient,
    rt: Handle,
}

impl AudioEngine {
    pub fn new(
        client: SoundCloudClient,
        rt: Handle,
        initial_volume: f32,
        muted: bool,
    ) -> Self {
        let (output, shared) = match AudioOutput::open(initial_volume, muted) {
            Ok(out) => {
                let s = out.shared.clone();
                (Some(out), s)
            }
            Err(e) => {
                tracing::error!("Failed to initialize CPAL audio device: {}", e);
                (
                    None,
                    Arc::new(AudioSharedBuffer::new(44100, initial_volume, muted)),
                )
            }
        };

        Self {
            _output: output,
            shared,
            generation: Arc::new(AtomicU64::new(0)),
            status: Arc::new(RwLock::new(PlaybackStatus::Idle)),
            duration_secs: Arc::new(RwLock::new(0.0)),
            leading_silence_secs: Arc::new(RwLock::new(0.0)),
            resolved_track: Arc::new(RwLock::new(None)),
            quality_badge: Arc::new(RwLock::new(None)),
            active_source: Arc::new(RwLock::new(ActiveSource::None)),
            client,
            rt,
        }
    }

    pub fn snapshot(&self) -> AudioSnapshot {
        let finished = self.shared.finished.swap(false, Ordering::Relaxed);
        let status = self.status.read().clone();
        let dur = *self.duration_secs.read();
        let leading_silence = *self.leading_silence_secs.read();
        let pos = self.shared.position_secs().min(dur.max(0.0));
        let buffered = (pos + self.shared.buffered_secs()).min(dur.max(pos));
        AudioSnapshot {
            status,
            position_secs: pos,
            duration_secs: dur,
            leading_silence_secs: leading_silence,
            buffered_secs: buffered,
            audio_level: self.shared.level(),
            bass_level: self.shared.bass_level(),
            beat_pulse: self.shared.beat_pulse(),
            quality_badge: self.quality_badge.read().clone(),
            track_finished: finished,
        }
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared.set_volume(volume);
    }

    pub fn set_muted(&self, muted: bool) {
        self.shared.set_muted(muted);
    }

    pub fn set_equalizer(&self, enabled: bool, bands_db: [f32; crate::config::EQ_BAND_COUNT]) {
        self.shared.set_equalizer(enabled, bands_db);
    }

    pub fn spectrum_bands(&self) -> [f32; SPECTRUM_BANDS] {
        self.shared.spectrum_bands()
    }

    pub fn shared_buffer(&self) -> Arc<AudioSharedBuffer> {
        self.shared.clone()
    }

    /// Returns the hydrated `Track` (including fresh `track_authorization`, `policy`, and `media`)
    /// resolved for the active stream, if it matches `track_id`.
    pub fn resolved_track(&self, track_id: u64) -> Option<Track> {
        self.resolved_track
            .read()
            .as_ref()
            .filter(|t| t.id == track_id)
            .cloned()
    }

    pub fn toggle_play_pause(&self) -> bool {
        let current = self.status.read().clone();
        match current {
            PlaybackStatus::Playing => {
                self.shared.set_playing(false);
                *self.status.write() = PlaybackStatus::Paused;
                false
            }
            PlaybackStatus::Paused => {
                self.shared.set_playing(true);
                *self.status.write() = PlaybackStatus::Playing;
                true
            }
            _ => false,
        }
    }

    #[allow(dead_code)]
    pub fn pause(&self) {
        if *self.status.read() == PlaybackStatus::Playing {
            self.shared.set_playing(false);
            *self.status.write() = PlaybackStatus::Paused;
        }
    }

    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.shared.set_playing(false);
        self.shared.reset_for_position(0.0);
        *self.status.write() = PlaybackStatus::Idle;
        *self.active_source.write() = ActiveSource::None;
        *self.quality_badge.write() = None;
    }

    /// Loads and starts streaming a track (progressive, HLS, Go+ HQ AAC 256k, or AES-128 encrypted HLS).
    pub fn play_track(
        &self,
        track: Track,
        quality_pref: AudioQuality,
        prefer_aes_hls: bool,
    ) {
        let stream_gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.shared.set_playing(false);
        self.shared.reset_for_position(0.0);
        *self.status.write() = PlaybackStatus::Loading;
        *self.duration_secs.write() = (track.effective_duration_ms() as f64) / 1000.0;
        *self.leading_silence_secs.write() = 0.0;
        *self.resolved_track.write() = None;
        *self.quality_badge.write() = None;
        *self.active_source.write() = ActiveSource::None;

        let client = self.client.clone();
        let shared = self.shared.clone();
        let generation = self.generation.clone();
        let status = self.status.clone();
        let duration_secs = self.duration_secs.clone();
        let leading_silence_secs = self.leading_silence_secs.clone();
        let resolved_track_slot = self.resolved_track.clone();
        let quality_badge = self.quality_badge.clone();
        let active_source = self.active_source.clone();

        self.rt.spawn(async move {
            // Fast-path check for definitively blocked/unplayable tracks (still let resolve run if authenticated
            // and track might be unlocked via Go+ re-fetch).
            if let Some(reason) = is_definitely_unavailable(&track, client.is_authenticated()) {
                if !client.is_authenticated() || track.policy.as_deref() == Some("BLOCK") {
                    if generation.load(Ordering::SeqCst) == stream_gen {
                        *status.write() = PlaybackStatus::Unavailable {
                            reason: reason.to_string(),
                            permalink_url: track.permalink_url.clone(),
                        };
                    }
                    return;
                }
            }

            let (fresh_track, resolved) = match client
                .resolve_track_stream_fresh(&track, quality_pref, prefer_aes_hls)
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    if generation.load(Ordering::SeqCst) == stream_gen {
                        if let Some(unavail) = e.downcast_ref::<StreamUnavailableError>() {
                            *status.write() = PlaybackStatus::Unavailable {
                                reason: unavail.reason.clone(),
                                permalink_url: unavail
                                    .permalink_url
                                    .clone()
                                    .or_else(|| track.permalink_url.clone()),
                            };
                        } else {
                            *status.write() = PlaybackStatus::Error(e.to_string());
                        }
                    }
                    return;
                }
            };

            if generation.load(Ordering::SeqCst) != stream_gen {
                return;
            }

            *resolved_track_slot.write() = Some(fresh_track);
            *quality_badge.write() = Some(resolved.badge());

            match resolved {
                ResolvedAudioStream::Progressive {
                    url,
                    mime_type,
                    duration_secs: est_dur,
                    ..
                } => {
                    let bytes = match client.http().get(&url).send().await {
                        Ok(resp) => match resp.error_for_status() {
                            Ok(ok) => match ok.bytes().await {
                                Ok(b) => b.to_vec(),
                                Err(e) => {
                                    if generation.load(Ordering::SeqCst) == stream_gen {
                                        *status.write() = PlaybackStatus::Error(format!(
                                            "Stream read error: {}",
                                            e
                                        ));
                                    }
                                    return;
                                }
                            },
                            Err(e) => {
                                if generation.load(Ordering::SeqCst) == stream_gen {
                                    *status.write() = PlaybackStatus::Error(format!(
                                        "Stream HTTP error: {}",
                                        e
                                    ));
                                }
                                return;
                            }
                        },
                        Err(e) => {
                            if generation.load(Ordering::SeqCst) == stream_gen {
                                *status.write() = PlaybackStatus::Error(format!(
                                    "Stream network error: {}",
                                    e
                                ));
                            }
                            return;
                        }
                    };

                    if generation.load(Ordering::SeqCst) != stream_gen {
                        return;
                    }

                    let out_rate = shared.output_sample_rate;
                    let url_clone = url.clone();
                    let mime_clone = mime_type.clone();
                    let decoded_res = tokio::task::spawn_blocking(move || {
                        let decoded = decode_audio_bytes(bytes, None, &mime_clone, &url_clone)?;
                        let resampled =
                            resample_stereo(&decoded.samples, decoded.sample_rate, out_rate);
                        Ok::<(Vec<f32>, u32), anyhow::Error>((resampled, out_rate))
                    })
                    .await;

                    if generation.load(Ordering::SeqCst) != stream_gen {
                        return;
                    }

                    match decoded_res {
                        Ok(Ok((pcm, rate))) => {
                            let actual_dur = (pcm.len() / 2) as f64 / (rate.max(1) as f64);
                            let final_dur = if actual_dur > 1.0 { actual_dur } else { est_dur };
                            *duration_secs.write() = final_dur;
                            *leading_silence_secs.write() =
                                measure_leading_silence_secs(&pcm, rate);

                            let pcm_arc = Arc::new(pcm);
                            *active_source.write() = ActiveSource::Progressive {
                                decoded_stereo: pcm_arc.clone(),
                                sample_rate: rate,
                            };

                            stream_progressive_pcm(
                                pcm_arc,
                                0,
                                0.0,
                                true,
                                shared,
                                generation,
                                stream_gen,
                                status,
                            )
                            .await;
                        }
                        Ok(Err(e)) => {
                            *status.write() =
                                PlaybackStatus::Error(format!("Decode error: {}", e));
                        }
                        Err(e) => {
                            *status.write() =
                                PlaybackStatus::Error(format!("Decoder task failed: {}", e));
                        }
                    }
                }
                ResolvedAudioStream::Hls { playlist, .. } => {
                    if playlist.total_duration_secs > 1.0 {
                        *duration_secs.write() = playlist.total_duration_secs;
                    }

                    // Fetch fMP4 init segment (#EXT-X-MAP) once if present
                    let init_seg = if let Some(ref init_url) = playlist.init_segment_url {
                        match fetch_segment_with_retry(&client, init_url).await {
                            Ok(b) => Some(Arc::new(b)),
                            Err(e) => {
                                tracing::warn!("Failed to fetch fMP4 init segment: {}", e);
                                None
                            }
                        }
                    } else {
                        None
                    };

                    if generation.load(Ordering::SeqCst) != stream_gen {
                        return;
                    }

                    *active_source.write() = ActiveSource::Hls {
                        playlist: playlist.clone(),
                        init_segment: init_seg.clone(),
                    };

                    stream_hls_from_position(
                        client,
                        shared,
                        generation,
                        stream_gen,
                        status,
                        Some(leading_silence_secs),
                        playlist,
                        init_seg,
                        0.0,
                        true,
                        track.permalink_url.clone(),
                    )
                    .await;
                }
            }
        });
    }

    /// Seeks immediately to `target_secs` (supports both Progressive and HLS/Encrypted-HLS!).
    pub fn seek(&self, target_secs: f64) {
        let dur = *self.duration_secs.read();
        let clamped = target_secs.clamp(0.0, (dur - 0.1).max(0.0));
        let was_playing = matches!(
            *self.status.read(),
            PlaybackStatus::Playing | PlaybackStatus::Loading
        );

        let src_guard = self.active_source.read();
        match &*src_guard {
            ActiveSource::None => {}
            ActiveSource::Progressive {
                decoded_stereo,
                sample_rate,
            } => {
                let pcm = decoded_stereo.clone();
                let rate = *sample_rate;
                drop(src_guard);

                let stream_gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
                let frame_idx = ((clamped * rate as f64) as usize).min(pcm.len() / 2);
                let sample_offset = frame_idx * 2;

                let shared = self.shared.clone();
                let generation = self.generation.clone();
                let status = self.status.clone();

                self.rt.spawn(async move {
                    stream_progressive_pcm(
                        pcm,
                        sample_offset,
                        clamped,
                        was_playing,
                        shared,
                        generation,
                        stream_gen,
                        status,
                    )
                    .await;
                });
            }
            ActiveSource::Hls {
                playlist,
                init_segment,
            } => {
                let playlist = playlist.clone();
                let init_seg = init_segment.clone();
                drop(src_guard);

                let stream_gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
                self.shared.set_playing(false);
                self.shared.reset_for_position(clamped);
                *self.status.write() = PlaybackStatus::Loading;

                let client = self.client.clone();
                let shared = self.shared.clone();
                let generation = self.generation.clone();
                let status = self.status.clone();

                self.rt.spawn(async move {
                    stream_hls_from_position(
                        client,
                        shared,
                        generation,
                        stream_gen,
                        status,
                        None,
                        playlist,
                        init_seg,
                        clamped,
                        was_playing,
                        None,
                    )
                    .await;
                });
            }
        }
    }
}

/// Feeds decoded progressive stereo PCM into the lock-free `rtrb` ring buffer without overflowing
/// its fixed capacity, pre-buffering up to ~1.25s before enabling playback.
#[allow(clippy::too_many_arguments)]
async fn stream_progressive_pcm(
    pcm: Arc<Vec<f32>>,
    sample_offset: usize,
    offset_secs: f64,
    autoplay: bool,
    shared: Arc<AudioSharedBuffer>,
    generation: Arc<AtomicU64>,
    stream_gen: u64,
    status: Arc<RwLock<PlaybackStatus>>,
) {
    shared.reset_for_position(offset_secs);

    let _ = tokio::task::spawn_blocking(move || {
        let mut cursor = sample_offset & !1;
        let total = pcm.len() & !1;
        let chunk_samples = (shared.output_sample_rate as usize / 20).max(512) * 2; // ~50ms chunks
        let mut started = false;

        while cursor < total {
            if generation.load(Ordering::SeqCst) != stream_gen {
                return;
            }
            let end = (cursor + chunk_samples).min(total);
            let pushed = shared.try_push_stereo_samples(&pcm[cursor..end]);
            if pushed > 0 {
                cursor += pushed;
                if !started && (shared.buffered_secs() >= PREBUFFER_TARGET_SECS || cursor >= total) {
                    started = true;
                    shared.set_playing(autoplay);
                    *status.write() = if autoplay {
                        PlaybackStatus::Playing
                    } else {
                        PlaybackStatus::Paused
                    };
                }
            } else {
                // Ring buffer is full (~6s buffered ahead); ensure playback started and wait briefly.
                if !started {
                    started = true;
                    shared.set_playing(autoplay);
                    *status.write() = if autoplay {
                        PlaybackStatus::Playing
                    } else {
                        PlaybackStatus::Paused
                    };
                }
                std::thread::sleep(Duration::from_millis(8));
            }
        }

        if generation.load(Ordering::SeqCst) == stream_gen {
            if !started {
                shared.set_playing(autoplay);
                *status.write() = if autoplay {
                    PlaybackStatus::Playing
                } else {
                    PlaybackStatus::Paused
                };
            }
            shared.end_of_stream.store(true, Ordering::Release);
        }
    })
    .await;
}

/// Continuously streams HLS segments (ADTS AAC, MP3, MPEG-TS, or fMP4 `#EXT-X-MAP` + `.m4s`)
/// through ONE `ChannelMediaSource` -> ONE `FormatReader` -> ONE `AudioDecoder` -> ONE stateful
/// `StereoResampler` -> lock-free `rtrb` ring buffer!
///
/// Zero MDCT priming resets, zero resampler phase resets, ~1.25s pre-buffering, and automatic
/// crossfaded fallback if an exotic fragmented stream ever interrupts continuous demuxing.
#[allow(clippy::too_many_arguments)]
async fn stream_hls_from_position(
    client: SoundCloudClient,
    shared: Arc<AudioSharedBuffer>,
    generation: Arc<AtomicU64>,
    stream_gen: u64,
    status: Arc<RwLock<PlaybackStatus>>,
    leading_silence_slot: Option<Arc<RwLock<f64>>>,
    playlist: HlsPlaylist,
    init_segment: Option<Arc<Vec<u8>>>,
    start_secs: f64,
    autoplay: bool,
    permalink_url: Option<String>,
) {
    if playlist.segments.is_empty() {
        if generation.load(Ordering::SeqCst) == stream_gen {
            *status.write() = PlaybackStatus::Unavailable {
                reason: "HLS playlist contained no playable segments".to_string(),
                permalink_url,
            };
        }
        return;
    }

    let start_idx = playlist
        .segments
        .iter()
        .position(|s| s.start_secs + s.duration_secs > start_secs)
        .unwrap_or(0);

    let first_seg_offset_secs = (start_secs - playlist.segments[start_idx].start_secs).max(0.0);
    let out_rate = shared.output_sample_rate;
    let is_fmp4 = init_segment.is_some()
        || playlist.mime_type.to_lowercase().contains("mp4")
        || playlist.segments[start_idx]
            .url
            .to_lowercase()
            .contains(".m4s");

    // Fetch & prepare the first segment before starting the continuous decoder so we can detect
    // exact container magic bytes and avoid probing an empty/failed stream.
    let first_seg = &playlist.segments[start_idx];
    let first_clear = match fetch_and_decrypt_segment(&client, first_seg, is_fmp4, false).await {
        Ok(bytes) => bytes,
        Err(e) => {
            tracing::warn!("First HLS segment {} failed: {}", start_idx, e);
            if generation.load(Ordering::SeqCst) == stream_gen {
                *status.write() =
                    PlaybackStatus::Error(format!("Failed to load initial audio segment: {}", e));
            }
            return;
        }
    };

    if generation.load(Ordering::SeqCst) != stream_gen {
        return;
    }

    // Build exact format hint from init segment (if fMP4) or first segment magic bytes.
    let hint_probe_bytes: &[u8] = init_segment
        .as_deref()
        .map(|v| v.as_slice())
        .unwrap_or(&first_clear);
    let hint = build_format_hint(
        hint_probe_bytes,
        init_segment.is_some(),
        &playlist.mime_type,
        &first_seg.url,
    );

    // Bounded channel prefetches up to 4 segments (~20-30s compressed) ahead of the decoder.
    let (byte_tx, byte_rx) = crossbeam_channel::bounded::<Vec<u8>>(4);
    let started_playback = Arc::new(AtomicBool::new(false));
    let decoded_any = Arc::new(AtomicBool::new(false));
    let last_fed_seg_idx = Arc::new(AtomicU64::new(start_idx as u64));

    // Spawn the single continuous Symphonia decoder + stateful resampler on a blocking thread.
    let dec_shared = shared.clone();
    let dec_gen = generation.clone();
    let dec_status = status.clone();
    let dec_started = started_playback.clone();
    let dec_any = decoded_any.clone();
    let skip_initial_frames = ((first_seg_offset_secs * out_rate as f64) as u64).max(0);
    let measure_silence = start_idx == 0 && start_secs < 0.05 && leading_silence_slot.is_some();

    let decoder_handle = tokio::task::spawn_blocking(move || -> Result<u64> {
        let source = Box::new(ChannelMediaSource::new(byte_rx));
        let mut remaining_skip_frames = skip_initial_frames;
        let mut silence_done = !measure_silence;
        let mut silent_frames: u64 = 0;
        let max_silence_frames = (out_rate as u64).saturating_mul(5);

        let res = decode_media_source_continuous(source, &hint, out_rate, |pcm| {
            if dec_gen.load(Ordering::SeqCst) != stream_gen {
                return false;
            }

            let mut slice = pcm;
            if remaining_skip_frames > 0 {
                let avail_frames = (slice.len() / 2) as u64;
                if avail_frames <= remaining_skip_frames {
                    remaining_skip_frames -= avail_frames;
                    return true;
                }
                let cut = (remaining_skip_frames as usize) * 2;
                slice = &slice[cut..];
                remaining_skip_frames = 0;
            }

            if slice.is_empty() {
                return true;
            }

            if !silence_done {
                for frame in slice.chunks_exact(2) {
                    if frame[0].abs().max(frame[1].abs()) >= 0.003 || silent_frames >= max_silence_frames {
                        silence_done = true;
                        if let Some(ref slot) = leading_silence_slot {
                            *slot.write() = silent_frames as f64 / (out_rate.max(1) as f64);
                        }
                        break;
                    }
                    silent_frames += 1;
                }
            }

            dec_any.store(true, Ordering::Release);

            // Push into the lock-free ring buffer (blocking gently if full at ~6s ahead).
            let ok = dec_shared.push_stereo_blocking(slice, || {
                dec_gen.load(Ordering::SeqCst) != stream_gen
            });
            if !ok {
                return false;
            }

            // Start playback once pre-buffer target (~1.25s) is filled!
            if !dec_started.load(Ordering::Acquire)
                && dec_shared.buffered_secs() >= PREBUFFER_TARGET_SECS
            {
                dec_started.store(true, Ordering::Release);
                dec_shared.set_playing(autoplay);
                *dec_status.write() = if autoplay {
                    PlaybackStatus::Playing
                } else {
                    PlaybackStatus::Paused
                };
            }

            true
        });

        // If stream was shorter than PREBUFFER_TARGET_SECS, start playback as soon as decoding completes.
        if dec_gen.load(Ordering::SeqCst) == stream_gen
            && dec_any.load(Ordering::Acquire)
            && !dec_started.load(Ordering::Acquire)
        {
            dec_started.store(true, Ordering::Release);
            dec_shared.set_playing(autoplay);
            *dec_status.write() = if autoplay {
                PlaybackStatus::Playing
            } else {
                PlaybackStatus::Paused
            };
        }

        res
    });

    // Feed init segment + first segment into the continuous pipe.
    if let Some(ref init) = init_segment {
        if !send_chunk_async(&byte_tx, init.as_ref().clone(), &generation, stream_gen).await {
            return;
        }
    }
    if !send_chunk_async(&byte_tx, first_clear, &generation, stream_gen).await {
        return;
    }

    // Stream remaining segments continuously into the same decoder pipe.
    for (seg_idx, seg) in playlist.segments.iter().enumerate().skip(start_idx + 1) {
        if generation.load(Ordering::SeqCst) != stream_gen {
            drop(byte_tx);
            return;
        }

        // Note: if #EXT-X-MAP rotated mid-playlist, we still keep streaming sequential moof/mdat.
        let bytes = match fetch_and_decrypt_segment(&client, seg, is_fmp4, true).await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("HLS segment {} fetch/decrypt failed: {}", seg_idx, e);
                continue;
            }
        };

        if generation.load(Ordering::SeqCst) != stream_gen {
            drop(byte_tx);
            return;
        }

        if !send_chunk_async(&byte_tx, bytes, &generation, stream_gen).await {
            // Decoder exited early (possibly an fMP4 fragment boundary incompatibility).
            break;
        }
        last_fed_seg_idx.store(seg_idx as u64, Ordering::Release);
    }

    // Close the pipe so the decoder sees clean EOF.
    drop(byte_tx);

    let decoder_result = decoder_handle.await;

    if generation.load(Ordering::SeqCst) != stream_gen {
        return;
    }

    match decoder_result {
        Ok(Ok(_frames)) => {
            if !decoded_any.load(Ordering::Acquire) {
                *status.write() = PlaybackStatus::Unavailable {
                    reason: "Could not decode HLS audio stream (may require browser DRM)"
                        .to_string(),
                    permalink_url,
                };
            } else {
                shared.end_of_stream.store(true, Ordering::Release);
            }
        }
        Ok(Err(e)) => {
            tracing::warn!("Continuous HLS decoder interrupted: {}", e);
            let resume_idx = (last_fed_seg_idx.load(Ordering::Acquire) as usize) + 1;
            if is_fmp4 && resume_idx < playlist.segments.len() {
                // Graceful fMP4 per-fragment fallback with priming-silence trim + 2ms cosine crossfade.
                tracing::info!(
                    "Falling back to crossfaded fMP4 fragment decode from segment {}",
                    resume_idx
                );
                fallback_decode_remaining_fmp4(
                    &client,
                    &shared,
                    &generation,
                    stream_gen,
                    &status,
                    &playlist,
                    init_segment,
                    resume_idx,
                    autoplay,
                    &started_playback,
                    &decoded_any,
                )
                .await;
            }

            if generation.load(Ordering::SeqCst) == stream_gen {
                if decoded_any.load(Ordering::Acquire) {
                    shared.end_of_stream.store(true, Ordering::Release);
                } else {
                    *status.write() = PlaybackStatus::Unavailable {
                        reason: "Could not decode HLS audio stream (may require browser DRM)"
                            .to_string(),
                        permalink_url,
                    };
                }
            }
        }
        Err(e) => {
            tracing::error!("Continuous HLS decoder task panicked: {}", e);
            if !decoded_any.load(Ordering::Acquire) {
                *status.write() = PlaybackStatus::Error(format!("Audio decoder error: {}", e));
            } else {
                shared.end_of_stream.store(true, Ordering::Release);
            }
        }
    }
}

/// Fallback per-fragment fMP4 decoder ONLY used if continuous `IsoMp4Reader` streaming is
/// interrupted on an exotic fragmented stream. Trims leading AAC priming silence and applies a
/// 2ms raised-cosine crossfade between segments so there is zero audible click or gap.
#[allow(clippy::too_many_arguments)]
async fn fallback_decode_remaining_fmp4(
    client: &SoundCloudClient,
    shared: &Arc<AudioSharedBuffer>,
    generation: &Arc<AtomicU64>,
    stream_gen: u64,
    status: &Arc<RwLock<PlaybackStatus>>,
    playlist: &HlsPlaylist,
    init_segment: Option<Arc<Vec<u8>>>,
    start_idx: usize,
    autoplay: bool,
    started_playback: &Arc<AtomicBool>,
    decoded_any: &Arc<AtomicBool>,
) {
    let out_rate = shared.output_sample_rate;
    let xfade_frames = ((out_rate as f64) * 0.002).round().max(16.0) as usize; // 2ms cosine crossfade
    let xfade_samples = xfade_frames * 2;
    let mut prev_tail: Vec<f32> = Vec::new();
    let mut resampler = StereoResampler::new(44100, out_rate);

    let mut current_init_url = playlist.init_segment_url.clone();
    let mut current_init_bytes = init_segment;

    for (seg_idx, seg) in playlist.segments.iter().enumerate().skip(start_idx) {
        if generation.load(Ordering::SeqCst) != stream_gen {
            return;
        }

        if seg.init_segment_url.is_some() && seg.init_segment_url != current_init_url {
            if let Some(ref new_url) = seg.init_segment_url {
                if let Ok(b) = fetch_segment_with_retry(client, new_url).await {
                    current_init_url = Some(new_url.clone());
                    current_init_bytes = Some(Arc::new(b));
                }
            }
        }

        let clear = match fetch_and_decrypt_segment(client, seg, true, false).await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("Fallback fMP4 segment {} failed: {}", seg_idx, e);
                continue;
            }
        };

        let init_clone = current_init_bytes.clone();
        let mime = playlist.mime_type.clone();
        let url = seg.url.clone();
        let decoded = tokio::task::spawn_blocking(move || {
            decode_audio_bytes(clear, init_clone.as_deref().map(|v| v.as_slice()), &mime, &url)
        })
        .await;

        let Ok(Ok(dec)) = decoded else {
            continue;
        };

        let trimmed = trim_leading_priming_silence(&dec.samples, 2112);
        resampler.set_src_rate(dec.sample_rate);
        let mut pcm = Vec::new();
        resampler.process_into(trimmed, &mut pcm);
        if pcm.is_empty() {
            continue;
        }

        if !prev_tail.is_empty() {
            apply_cosine_crossfade(&prev_tail, &mut pcm);
        }

        // Hold back the final 2ms as crossfade tail for the next segment
        let push_len = if pcm.len() > xfade_samples {
            let cut = pcm.len() - xfade_samples;
            prev_tail = pcm[cut..].to_vec();
            cut
        } else {
            prev_tail.clear();
            pcm.len()
        };

        decoded_any.store(true, Ordering::Release);
        let shared_c = shared.clone();
        let gen_c = generation.clone();
        let to_push = pcm[..push_len].to_vec();
        let pushed_ok = tokio::task::spawn_blocking(move || {
            shared_c.push_stereo_blocking(&to_push, || gen_c.load(Ordering::SeqCst) != stream_gen)
        })
        .await
        .unwrap_or(false);

        if !pushed_ok {
            return;
        }

        if !started_playback.load(Ordering::Acquire) && shared.buffered_secs() >= PREBUFFER_TARGET_SECS {
            started_playback.store(true, Ordering::Release);
            shared.set_playing(autoplay);
            *status.write() = if autoplay {
                PlaybackStatus::Playing
            } else {
                PlaybackStatus::Paused
            };
        }
    }

    if !prev_tail.is_empty() && generation.load(Ordering::SeqCst) == stream_gen {
        let shared_c = shared.clone();
        let gen_c = generation.clone();
        let _ = tokio::task::spawn_blocking(move || {
            shared_c.push_stereo_blocking(&prev_tail, || gen_c.load(Ordering::SeqCst) != stream_gen)
        })
        .await;
    }
}

async fn send_chunk_async(
    tx: &crossbeam_channel::Sender<Vec<u8>>,
    mut bytes: Vec<u8>,
    generation: &Arc<AtomicU64>,
    stream_gen: u64,
) -> bool {
    loop {
        if generation.load(Ordering::SeqCst) != stream_gen {
            return false;
        }
        match tx.try_send(bytes) {
            Ok(()) => return true,
            Err(crossbeam_channel::TrySendError::Full(b)) => {
                bytes = b;
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            Err(crossbeam_channel::TrySendError::Disconnected(_)) => return false,
        }
    }
}

async fn fetch_and_decrypt_segment(
    client: &SoundCloudClient,
    seg: &crate::api::hls::HlsSegment,
    is_fmp4: bool,
    strip_id3: bool,
) -> Result<Vec<u8>> {
    let raw = fetch_segment_with_retry(client, &seg.url).await?;
    let key_opt = seg.key.clone();
    let seq = seg.media_sequence;
    tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let clear = if let Some(ref key_info) = key_opt {
            decrypt_hls_segment(&raw, key_info, seq)?
        } else {
            raw
        };
        Ok(prepare_hls_segment_for_stream(clear, is_fmp4, strip_id3))
    })
    .await?
}

/// Measures exact leading digital silence (peak `< -50 dBFS` = `0.003`) at the start of stereo
/// PCM, capped at 5 seconds, used to auto-align synced lyrics on silence-padded SoundCloud uploads.
fn measure_leading_silence_secs(stereo_pcm: &[f32], sample_rate: u32) -> f64 {
    let rate = sample_rate.max(1) as usize;
    let max_frames = rate.saturating_mul(5);
    let mut silent_frames = 0usize;
    for frame in stereo_pcm.chunks_exact(2).take(max_frames) {
        if frame[0].abs().max(frame[1].abs()) >= 0.003 {
            break;
        }
        silent_frames += 1;
    }
    silent_frames as f64 / rate as f64
}

async fn fetch_segment_with_retry(client: &SoundCloudClient, url: &str) -> Result<Vec<u8>> {
    let mut last_err = None;
    for attempt in 0..3 {
        match client.http().get(url).send().await {
            Ok(resp) if resp.status().is_success() => {
                return Ok(resp.bytes().await?.to_vec());
            }
            Ok(resp) => {
                last_err = Some(anyhow!("HTTP {}", resp.status()));
            }
            Err(e) => {
                last_err = Some(e.into());
            }
        }
        tokio::time::sleep(Duration::from_millis(120 * (attempt as u64 + 1))).await;
    }
    Err(last_err.unwrap_or_else(|| anyhow!("Failed to fetch HLS segment")))
}
