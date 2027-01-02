use crate::api::SoundCloudClient;
use crate::config::AudioQuality;
use crate::models::{StreamQualityBadge, Track, Transcoding};
use anyhow::{Context, Result, anyhow};
use base64::Engine as _;
use std::collections::HashMap;
use std::fmt;

/// Typed error indicating that a track is definitively unavailable for native playback
/// (e.g., proprietary Widevine/PlayReady/FairPlay CENC DRM or `policy == "BLOCK"`),
/// distinct from transient network/proxy errors.
#[derive(Debug, Clone)]
pub struct StreamUnavailableError {
    pub reason: String,
    pub permalink_url: Option<String>,
}

impl fmt::Display for StreamUnavailableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.reason)
    }
}

impl std::error::Error for StreamUnavailableError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HlsEncryptionMethod {
    #[allow(dead_code)]
    None,
    Aes128Cbc,
    Aes128Ctr,
}

#[derive(Debug, Clone)]
pub struct HlsKeyInfo {
    pub method: HlsEncryptionMethod,
    pub key_bytes: [u8; 16],
    pub explicit_iv: Option<[u8; 16]>,
}

#[derive(Debug, Clone)]
pub struct HlsSegment {
    pub url: String,
    pub duration_secs: f64,
    pub start_secs: f64,
    pub media_sequence: u64,
    pub key: Option<HlsKeyInfo>,
    /// Optional per-segment fMP4 init segment override when `#EXT-X-MAP` rotates.
    pub init_segment_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HlsPlaylist {
    pub init_segment_url: Option<String>,
    pub segments: Vec<HlsSegment>,
    pub total_duration_secs: f64,
    pub mime_type: String,
}

#[derive(Debug, Clone)]
pub enum ResolvedAudioStream {
    Progressive {
        url: String,
        mime_type: String,
        badge: StreamQualityBadge,
        duration_secs: f64,
    },
    Hls {
        playlist: HlsPlaylist,
        badge: StreamQualityBadge,
    },
}

impl ResolvedAudioStream {
    pub fn badge(&self) -> StreamQualityBadge {
        match self {
            Self::Progressive { badge, .. } | Self::Hls { badge, .. } => badge.clone(),
        }
    }
}

/// Checks track metadata to determine if a track is definitively unavailable for playback
/// without needing to hit the media resolver first.
///
/// Returns `Some(human_reason)` when the track is blocked or strictly non-playable;
/// returns `None` when the track is playable (or is a stub that still needs hydration).
pub fn is_definitely_unavailable(track: &Track, is_authenticated: bool) -> Option<&'static str> {
    // Stub tracks haven't been hydrated yet; don't mark them unavailable prematurely.
    if track.is_stub() {
        return None;
    }

    if track.policy.as_deref() == Some("BLOCK") {
        let has_unblocked_stream = track
            .media
            .as_ref()
            .map(|m| {
                m.transcodings
                    .iter()
                    .any(|t| !t.snipped && !t.format.protocol.to_lowercase().contains("encrypted"))
            })
            .unwrap_or(false);
        if !has_unblocked_stream {
            return Some("Track is blocked in your region or by the rights holder");
        }
    }

    if track.streamable == Some(false) {
        let has_transcodings = track
            .media
            .as_ref()
            .map(|m| !m.transcodings.is_empty())
            .unwrap_or(false);
        if !has_transcodings {
            return Some("Track is not streamable on SoundCloud");
        }
    }

    if let Some(ref media) = track.media {
        if media.transcodings.is_empty() {
            return Some("No playable audio streams available for this track");
        }

        // If every transcoding is encrypted HLS and the user is NOT signed in, AES/Go+ keys cannot be fetched.
        let all_encrypted = media
            .transcodings
            .iter()
            .all(|t| t.format.protocol.to_lowercase().contains("encrypted"));
        if all_encrypted && !is_authenticated {
            return Some("SoundCloud Go+ protected track — sign in with Go+ to play");
        }
    }

    None
}

#[derive(serde::Deserialize)]
struct StreamUrlResponse {
    url: String,
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct PublicStreamsResponse {
    hls_aac_160_url: Option<String>,
    hls_mp3_128_url: Option<String>,
    http_mp3_128_url: Option<String>,
    hls_aac_96_url: Option<String>,
    preview_mp3_128_url: Option<String>,
}

impl SoundCloudClient {
    /// Resolves the highest-priority playable stream for a track and also returns the hydrated
    /// `Track` (containing fresh `track_authorization`, `policy`, `monetization_model`, `media`)
    /// so playback telemetry always reports verified SoundCloud credentials.
    pub async fn resolve_track_stream_fresh(
        &self,
        track: &Track,
        quality_pref: AudioQuality,
        prefer_aes_hls: bool,
    ) -> Result<(Track, ResolvedAudioStream)> {
        // Re-fetch full track metadata if transcodings or track_authorization are missing,
        // or if the user is authenticated and the cached track looks snipped/blocked (so Go+ rights apply).
        let fresh_track = if track.media.is_none()
            || track.track_authorization.is_none()
            || (self.is_authenticated()
                && (track.is_snipped_only() || track.policy.as_deref() == Some("BLOCK")))
        {
            self.get_track(track.id)
                .await
                .unwrap_or_else(|_| track.clone())
        } else {
            track.clone()
        };

        let transcodings = fresh_track
            .media
            .as_ref()
            .map(|m| m.transcodings.clone())
            .unwrap_or_default();

        if transcodings.is_empty() {
            // Try official public streams endpoint as a last resort for authenticated Go+ users
            if let Some(stream) = self.try_public_streams_fallback(&fresh_track, false).await {
                return Ok((fresh_track, stream));
            }
            let reason = if fresh_track.policy.as_deref() == Some("BLOCK") {
                "Track is blocked in your region or by the rights holder".to_string()
            } else {
                format!(
                    "Track '{}' has no available audio streams (region/policy restricted)",
                    fresh_track.title
                )
            };
            return Err(anyhow::Error::new(StreamUnavailableError {
                reason,
                permalink_url: fresh_track.permalink_url.clone(),
            }));
        }

        let mut ranked = transcodings;
        ranked.sort_by_key(|t| transcoding_priority(t, quality_pref, prefer_aes_hls));

        let mut saw_widevine_drm = false;
        let mut saw_policy_or_auth_block = false;
        let mut last_error: Option<anyhow::Error> = None;

        // First try all full (non-snipped) transcodings; before falling back to a 30s preview,
        // check if api.soundcloud.com/tracks/{urn}/streams provides a full non-DRM stream!
        let (full_transcodings, preview_transcodings): (Vec<&Transcoding>, Vec<&Transcoding>) =
            ranked.iter().partition(|t| !t.snipped);

        for tc in &full_transcodings {
            match self.resolve_single_transcoding(&fresh_track, tc).await {
                Ok(stream) => return Ok((fresh_track, stream)),
                Err(err) => {
                    let msg = err.to_string();
                    if msg.contains("DRM_CDM_REQUIRED") {
                        saw_widevine_drm = true;
                    } else if msg.contains("HTTP 403") || msg.contains("HTTP 404") || msg.contains("HTTP 401") {
                        saw_policy_or_auth_block = true;
                    }
                    tracing::warn!(
                        "Full transcoding {} ({}) failed: {}",
                        tc.preset,
                        tc.format.protocol,
                        msg
                    );
                    last_error = Some(err);
                }
            }
        }

        // If full api-v2 transcodings were Widevine-locked or missing, try official api.soundcloud.com streams endpoint
        if self.is_authenticated() || saw_widevine_drm || full_transcodings.is_empty() {
            if let Some(stream) = self.try_public_streams_fallback(&fresh_track, true).await {
                return Ok((fresh_track, stream));
            }
        }

        // Next try 30s preview transcodings if available
        for tc in &preview_transcodings {
            match self.resolve_single_transcoding(&fresh_track, tc).await {
                Ok(mut stream) => {
                    if saw_widevine_drm {
                        match &mut stream {
                            ResolvedAudioStream::Progressive { badge, .. }
                            | ResolvedAudioStream::Hls { badge, .. } => {
                                *badge = StreamQualityBadge::DrmBlocked;
                            }
                        }
                    }
                    return Ok((fresh_track, stream));
                }
                Err(err) => {
                    let msg = err.to_string();
                    if msg.contains("DRM_CDM_REQUIRED") {
                        saw_widevine_drm = true;
                    }
                    tracing::warn!(
                        "Preview transcoding {} ({}) failed: {}",
                        tc.preset,
                        tc.format.protocol,
                        msg
                    );
                    last_error = Some(err);
                }
            }
        }

        if saw_widevine_drm {
            return Err(anyhow::Error::new(StreamUnavailableError {
                reason: "Protected by Widevine/PlayReady DRM (open in browser to play)".to_string(),
                permalink_url: fresh_track.permalink_url.clone(),
            }));
        }

        if fresh_track.policy.as_deref() == Some("BLOCK") || saw_policy_or_auth_block {
            let reason = if !self.is_authenticated() && fresh_track.is_go_plus_track() {
                "SoundCloud Go+ track requires sign-in".to_string()
            } else {
                "Track is unavailable in your region or requires Go+ DRM playback".to_string()
            };
            return Err(anyhow::Error::new(StreamUnavailableError {
                reason,
                permalink_url: fresh_track.permalink_url.clone(),
            }));
        }

        Err(last_error.unwrap_or_else(|| anyhow!("No playable audio stream found for track")))
    }

    /// Queries the official SoundCloud public API `https://api.soundcloud.com/tracks/{urn}/streams`
    /// to check if a legitimate non-DRM HLS/progressive stream is available for this track.
    async fn try_public_streams_fallback(
        &self,
        track: &Track,
        full_only: bool,
    ) -> Option<ResolvedAudioStream> {
        let track_ref = track
            .urn
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| track.id.to_string());

        let cid = self.ensure_client_id().await.ok()?;
        let mut url =
            url::Url::parse(&format!("https://api.soundcloud.com/tracks/{}/streams", track_ref))
                .ok()?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("client_id", &cid);
            pairs.append_pair("app_version", &self.app_version());
            if let Some(ref auth) = track.track_authorization {
                if !auth.is_empty() {
                    pairs.append_pair("track_authorization", auth);
                }
            }
        }

        let resp = self
            .apply_auth(self.http().get(url))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let streams: PublicStreamsResponse = resp.json().await.ok()?;

        let hls_candidates = [
            (streams.hls_aac_160_url.as_deref(), "audio/mp4; codecs=\"mp4a.40.2\"", StreamQualityBadge::HlsAac160),
            (streams.hls_mp3_128_url.as_deref(), "audio/mpeg", StreamQualityBadge::HlsStandard),
            (streams.hls_aac_96_url.as_deref(), "audio/mp4; codecs=\"mp4a.40.2\"", StreamQualityBadge::HlsStandard),
        ];

        for (opt_url, mime, badge) in hls_candidates {
            if let Some(stream_url) = opt_url.filter(|u| !u.is_empty()) {
                if let Ok(playlist) = self
                    .fetch_and_parse_hls(stream_url, mime, false, track.track_authorization.as_deref())
                    .await
                {
                    return Some(ResolvedAudioStream::Hls { playlist, badge });
                }
            }
        }

        if let Some(mp3_url) = streams.http_mp3_128_url.filter(|u| !u.is_empty()) {
            return Some(ResolvedAudioStream::Progressive {
                url: mp3_url,
                mime_type: "audio/mpeg".to_string(),
                badge: StreamQualityBadge::ProgressiveMp3,
                duration_secs: (track.effective_duration_ms() as f64) / 1000.0,
            });
        }

        if !full_only {
            if let Some(preview_url) = streams.preview_mp3_128_url.filter(|u| !u.is_empty()) {
                return Some(ResolvedAudioStream::Progressive {
                    url: preview_url,
                    mime_type: "audio/mpeg".to_string(),
                    badge: StreamQualityBadge::Preview30s,
                    duration_secs: 30.0,
                });
            }
        }

        None
    }

    async fn resolve_single_transcoding(
        &self,
        track: &Track,
        tc: &Transcoding,
    ) -> Result<ResolvedAudioStream> {
        let cid = self.ensure_client_id().await?;
        let app_ver = self.app_version();
        let mut media_url = url::Url::parse(&tc.url)?;
        append_sc_query_params(
            &mut media_url,
            &cid,
            &app_ver,
            track.track_authorization.as_deref(),
        );

        let resp = self
            .apply_auth(self.http().get(media_url))
            .send()
            .await
            .context("Failed to contact SoundCloud media resolver")?;

        if !resp.status().is_success() {
            return Err(anyhow!(
                "Media resolver returned HTTP {} for {}",
                resp.status(),
                tc.preset
            ));
        }

        let resolved: StreamUrlResponse = resp.json().await?;
        let proto = tc.format.protocol.to_lowercase();
        let preset = tc.preset.to_lowercase();
        let quality_is_hq = tc.quality.as_deref() == Some("hq") || preset.contains("256");

        if proto == "progressive" {
            let badge = if tc.snipped {
                StreamQualityBadge::Preview30s
            } else {
                StreamQualityBadge::ProgressiveMp3
            };
            return Ok(ResolvedAudioStream::Progressive {
                url: resolved.url,
                mime_type: tc.format.mime_type.clone(),
                badge,
                duration_secs: (tc.duration.max(track.effective_duration_ms()) as f64) / 1000.0,
            });
        }

        // HLS or Encrypted-HLS (cbc-encrypted-hls / ctr-encrypted-hls / abr_sq / hls)
        let is_ctr_hint = proto.contains("ctr");
        let playlist = self
            .fetch_and_parse_hls(
                &resolved.url,
                &tc.format.mime_type,
                is_ctr_hint,
                track.track_authorization.as_deref(),
            )
            .await?;

        let has_aes_key = playlist.segments.iter().any(|s| s.key.is_some());
        let badge = if tc.snipped {
            StreamQualityBadge::Preview30s
        } else if has_aes_key {
            StreamQualityBadge::AesEncryptedHls
        } else if quality_is_hq {
            StreamQualityBadge::GoPlusHq256
        } else if preset.contains("160") || tc.format.mime_type.contains("mp4a") {
            StreamQualityBadge::HlsAac160
        } else {
            StreamQualityBadge::HlsStandard
        };

        Ok(ResolvedAudioStream::Hls { playlist, badge })
    }

    async fn fetch_and_parse_hls(
        &self,
        m3u8_url: &str,
        mime_type: &str,
        is_ctr_hint: bool,
        track_auth: Option<&str>,
    ) -> Result<HlsPlaylist> {
        let base_url = url::Url::parse(m3u8_url)?;
        let mut req = self.http().get(m3u8_url);
        if is_soundcloud_host(base_url.host_str()) {
            req = self.apply_auth(req);
        }
        let text = req.send().await?.error_for_status()?.text().await?;

        // Handle Master Playlist (#EXT-X-STREAM-INF): try variants from highest bandwidth down
        // so if an HQ variant is DRM-locked, a playable standard variant still succeeds.
        if text.contains("#EXT-X-STREAM-INF") {
            let mut variants: Vec<(u64, String)> = Vec::new();
            let mut pending_bw: Option<u64> = None;

            for line in text.lines().map(str::trim) {
                if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
                    let bw = parse_m3u8_attrs(attrs)
                        .get("BANDWIDTH")
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or(1);
                    pending_bw = Some(bw);
                } else if !line.is_empty() && !line.starts_with('#') {
                    if let Some(bw) = pending_bw.take() {
                        if let Ok(u) = base_url.join(line) {
                            variants.push((bw, u.to_string()));
                        }
                    }
                }
            }

            variants.sort_by(|a, b| b.0.cmp(&a.0));
            let mut last_err = None;
            for (_, variant_url) in variants {
                match Box::pin(self.fetch_and_parse_hls(
                    &variant_url,
                    mime_type,
                    is_ctr_hint,
                    track_auth,
                ))
                .await
                {
                    Ok(pl) => return Ok(pl),
                    Err(e) => last_err = Some(e),
                }
            }
            if let Some(err) = last_err {
                return Err(err);
            }
        }

        // Parse media playlist tags synchronously, collecting unique key URIs to fetch asynchronously.
        let parsed = parse_media_playlist_structure(&text, &base_url, is_ctr_hint)?;

        // Fetch all distinct usable AES-128 keys once (respecting key rotation across segments).
        let mut key_cache: HashMap<String, [u8; 16]> = HashMap::new();
        for seg in &parsed.raw_segments {
            if let Some(ref key_spec) = seg.key_spec {
                match key_spec {
                    ParsedKeySpec::Inline { .. } => {}
                    ParsedKeySpec::Remote { uri, .. } => {
                        if !key_cache.contains_key(uri) {
                            let bytes = self.fetch_aes128_key(uri, track_auth).await?;
                            key_cache.insert(uri.clone(), bytes);
                        }
                    }
                }
            }
        }

        let mut segments = Vec::with_capacity(parsed.raw_segments.len());
        for raw in parsed.raw_segments {
            let key = match raw.key_spec {
                None => None,
                Some(ParsedKeySpec::Inline {
                    method,
                    key_bytes,
                    explicit_iv,
                }) => Some(HlsKeyInfo {
                    method,
                    key_bytes,
                    explicit_iv,
                }),
                Some(ParsedKeySpec::Remote {
                    method,
                    uri,
                    explicit_iv,
                }) => {
                    let key_bytes = *key_cache
                        .get(&uri)
                        .ok_or_else(|| anyhow!("Missing fetched key for {}", uri))?;
                    Some(HlsKeyInfo {
                        method,
                        key_bytes,
                        explicit_iv,
                    })
                }
            };

            segments.push(HlsSegment {
                url: raw.url,
                duration_secs: raw.duration_secs,
                start_secs: raw.start_secs,
                media_sequence: raw.media_sequence,
                key,
                init_segment_url: raw.init_segment_url,
            });
        }

        Ok(HlsPlaylist {
            init_segment_url: parsed.init_segment_url,
            segments,
            total_duration_secs: parsed.total_duration_secs,
            mime_type: mime_type.to_string(),
        })
    }

    async fn fetch_aes128_key(
        &self,
        key_url: &str,
        track_auth: Option<&str>,
    ) -> Result<[u8; 16]> {
        let mut parsed_url = url::Url::parse(key_url)?;
        let is_sc_api = parsed_url
            .host_str()
            .map(|h| h.eq_ignore_ascii_case("api-v2.soundcloud.com") || h.eq_ignore_ascii_case("api.soundcloud.com"))
            .unwrap_or(false);

        if is_sc_api {
            if let Ok(cid) = self.ensure_client_id().await {
                append_sc_query_params(&mut parsed_url, &cid, &self.app_version(), track_auth);
            }
        }

        let mut req = self.http().get(parsed_url.clone());
        if is_soundcloud_host(parsed_url.host_str()) {
            req = self.apply_auth(req);
        }

        let resp = req
            .send()
            .await
            .context("Failed to fetch AES-128 HLS decryption key")?;
        if !resp.status().is_success() {
            return Err(anyhow!(
                "AES-128 key server returned HTTP {} (check Go+ OAuth token)",
                resp.status()
            ));
        }
        let bytes = resp.bytes().await?;
        if bytes.len() != 16 {
            return Err(anyhow!(
                "Unexpected AES-128 key length: {} bytes (expected 16)",
                bytes.len()
            ));
        }
        let mut key = [0u8; 16];
        key.copy_from_slice(&bytes);
        Ok(key)
    }
}

#[derive(Debug, Clone)]
enum ParsedKeySpec {
    Inline {
        method: HlsEncryptionMethod,
        key_bytes: [u8; 16],
        explicit_iv: Option<[u8; 16]>,
    },
    Remote {
        method: HlsEncryptionMethod,
        uri: String,
        explicit_iv: Option<[u8; 16]>,
    },
}

#[derive(Debug, Clone)]
struct RawHlsSegment {
    url: String,
    duration_secs: f64,
    start_secs: f64,
    media_sequence: u64,
    key_spec: Option<ParsedKeySpec>,
    init_segment_url: Option<String>,
}

struct ParsedMediaPlaylist {
    init_segment_url: Option<String>,
    raw_segments: Vec<RawHlsSegment>,
    total_duration_secs: f64,
}

/// Pure, testable RFC 8216 HLS media playlist parser supporting:
/// - `#EXT-X-MAP` init segments (and mid-playlist rotation)
/// - `#EXT-X-MEDIA-SEQUENCE` & RFC 8216 IV handling
/// - `#EXT-X-KEY` rotation across segments
/// - Multi-`#EXT-X-KEY` manifests where Widevine/FairPlay DRM tags appear alongside an
///   `identity` AES-128 key (selects the usable `identity` key instead of falsely failing!)
/// - Accurate Widevine / PlayReady / FairPlay CENC DRM detection when no `identity` key exists.
fn parse_media_playlist_structure(
    text: &str,
    base_url: &url::Url,
    is_ctr_hint: bool,
) -> Result<ParsedMediaPlaylist> {
    let mut first_init_url: Option<String> = None;
    let mut current_init_url: Option<String> = None;
    let mut media_sequence: u64 = 0;

    // Active key state for subsequent segments:
    // Because multi-DRM manifests can emit multiple #EXT-X-KEY lines before a segment
    // (e.g. Widevine + FairPlay + identity), we track whether a usable key is active AND
    // whether an unsupported DRM key was seen in the current key block.
    let mut current_key: Option<ParsedKeySpec> = None;
    let mut current_key_explicitly_none = true;
    let mut drm_keyformat_seen: Option<String> = None;
    let mut in_key_block = false;

    let mut raw_segments = Vec::new();
    let mut pending_dur: Option<f64> = None;
    let mut elapsed_secs: f64 = 0.0;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            media_sequence = val.trim().parse::<u64>().unwrap_or(0);
        } else if let Some(attrs_str) = line.strip_prefix("#EXT-X-MAP:") {
            let attrs = parse_m3u8_attrs(attrs_str);
            if let Some(uri) = attrs.get("URI") {
                let resolved = base_url.join(uri)?.to_string();
                if first_init_url.is_none() {
                    first_init_url = Some(resolved.clone());
                }
                current_init_url = Some(resolved);
            }
        } else if let Some(attrs_str) = line.strip_prefix("#EXT-X-KEY:") {
            // Starting a new key group resets DRM flags from previous segments once we've emitted segments.
            if !in_key_block {
                in_key_block = true;
                drm_keyformat_seen = None;
            }

            let attrs = parse_m3u8_attrs(attrs_str);
            let method_str = attrs
                .get("METHOD")
                .map(|s| s.to_uppercase())
                .unwrap_or_else(|| "NONE".to_string());
            let keyformat = attrs
                .get("KEYFORMAT")
                .map(|s| s.to_lowercase())
                .unwrap_or_default();

            let is_proprietary_drm = keyformat.contains("edef8ba9-79d6-4ace-a3c8-27dcd51d21ed")
                || keyformat.contains("widevine")
                || keyformat.contains("playready")
                || keyformat.contains("streamingkeydelivery")
                || keyformat.contains("9a04f079-9840-4286-ab92-e65be0885f95");

            if is_proprietary_drm {
                drm_keyformat_seen = Some(keyformat);
                continue;
            }

            let is_identity = keyformat.is_empty() || keyformat == "identity";

            match method_str.as_str() {
                "NONE" => {
                    current_key = None;
                    current_key_explicitly_none = true;
                    drm_keyformat_seen = None;
                }
                "AES-128" | "SAMPLE-AES" | "SAMPLE-AES-CTR" if is_identity => {
                    let uri = attrs
                        .get("URI")
                        .ok_or_else(|| anyhow!("Missing URI in #EXT-X-KEY"))?;
                    if uri.starts_with("data:text/plain;base64,") {
                        drm_keyformat_seen = Some("pssh-data-uri".to_string());
                        continue;
                    }

                    let explicit_iv = attrs.get("IV").and_then(|s| parse_hex_iv(s));
                    let method = if method_str.contains("CTR") || is_ctr_hint {
                        HlsEncryptionMethod::Aes128Ctr
                    } else {
                        HlsEncryptionMethod::Aes128Cbc
                    };

                    if let Some(b64) = uri
                        .strip_prefix("data:application/octet-stream;base64,")
                        .or_else(|| uri.strip_prefix("data:;base64,"))
                    {
                        let decoded = base64::engine::general_purpose::STANDARD
                            .decode(b64.trim())
                            .map_err(|e| anyhow!("Invalid inline AES-128 key base64: {}", e))?;
                        if decoded.len() != 16 {
                            return Err(anyhow!(
                                "Unexpected inline AES-128 key length: {}",
                                decoded.len()
                            ));
                        }
                        let mut key_bytes = [0u8; 16];
                        key_bytes.copy_from_slice(&decoded);
                        current_key = Some(ParsedKeySpec::Inline {
                            method,
                            key_bytes,
                            explicit_iv,
                        });
                    } else {
                        let full_key_url = base_url.join(uri)?.to_string();
                        current_key = Some(ParsedKeySpec::Remote {
                            method,
                            uri: full_key_url,
                            explicit_iv,
                        });
                    }
                    current_key_explicitly_none = false;
                }
                other => {
                    drm_keyformat_seen = Some(format!("{}:{}", other, keyformat));
                }
            }
        } else if let Some(dur_str) = line.strip_prefix("#EXTINF:") {
            let first = dur_str.split(',').next().unwrap_or("0").trim();
            pending_dur = first.parse::<f64>().ok();
        } else if !line.starts_with('#') {
            in_key_block = false;

            // If this segment only had proprietary DRM keys (no identity AES-128 key and not METHOD=NONE), fail with DRM_CDM_REQUIRED!
            if current_key.is_none() && !current_key_explicitly_none {
                if let Some(ref drm) = drm_keyformat_seen {
                    return Err(anyhow!(
                        "DRM_CDM_REQUIRED: Playlist requires proprietary DRM ({})",
                        drm
                    ));
                }
            }
            if current_key.is_none() && drm_keyformat_seen.is_some() {
                return Err(anyhow!(
                    "DRM_CDM_REQUIRED: Playlist requires proprietary DRM ({})",
                    drm_keyformat_seen.as_deref().unwrap_or("unknown")
                ));
            }

            let seg_url = base_url.join(line)?.to_string();
            let dur = pending_dur.take().unwrap_or(5.0).max(0.1);
            let seq = media_sequence + raw_segments.len() as u64;
            raw_segments.push(RawHlsSegment {
                url: seg_url,
                duration_secs: dur,
                start_secs: elapsed_secs,
                media_sequence: seq,
                key_spec: current_key.clone(),
                init_segment_url: current_init_url.clone(),
            });
            elapsed_secs += dur;
        }
    }

    if raw_segments.is_empty() {
        if let Some(drm) = drm_keyformat_seen {
            return Err(anyhow!(
                "DRM_CDM_REQUIRED: Playlist requires proprietary DRM ({})",
                drm
            ));
        }
        return Err(anyhow!("HLS playlist contained 0 playable segments"));
    }

    Ok(ParsedMediaPlaylist {
        init_segment_url: first_init_url,
        raw_segments,
        total_duration_secs: elapsed_secs,
    })
}

fn is_soundcloud_host(host: Option<&str>) -> bool {
    let Some(h) = host else {
        return false;
    };
    let lower = h.to_lowercase();
    lower.ends_with("soundcloud.com")
        || lower.ends_with("sndcdn.com")
        || lower.ends_with("soundcloud.cloud")
}

fn append_sc_query_params(
    url: &mut url::Url,
    client_id: &str,
    app_version: &str,
    track_authorization: Option<&str>,
) {
    let existing: Vec<String> = url.query_pairs().map(|(k, _)| k.into_owned()).collect();
    let has_cid = existing.iter().any(|k| k == "client_id");
    let has_app_ver = existing.iter().any(|k| k == "app_version");
    let has_auth = existing.iter().any(|k| k == "track_authorization");

    let mut pairs = url.query_pairs_mut();
    if !has_cid && !client_id.is_empty() {
        pairs.append_pair("client_id", client_id);
    }
    if !has_app_ver && !app_version.is_empty() {
        pairs.append_pair("app_version", app_version);
    }
    if !has_auth {
        if let Some(auth) = track_authorization {
            if !auth.is_empty() {
                pairs.append_pair("track_authorization", auth);
            }
        }
    }
}

/// Lower score = higher priority.
fn transcoding_priority(
    tc: &Transcoding,
    quality_pref: AudioQuality,
    prefer_aes_hls: bool,
) -> (u8, u8, u8) {
    let snipped_rank = if tc.snipped { 1 } else { 0 };
    let proto = tc.format.protocol.to_lowercase();
    let preset = tc.preset.to_lowercase();
    let mime = tc.format.mime_type.to_lowercase();
    let is_hq = tc.quality.as_deref() == Some("hq") || preset.contains("256");
    let is_encrypted = proto.contains("encrypted");
    let is_opus = preset.contains("opus") || mime.contains("opus");

    let codec_penalty = if is_opus { 1 } else { 0 };

    let quality_rank = match quality_pref {
        AudioQuality::HighGoPlus | AudioQuality::Auto => {
            if is_hq && !is_encrypted {
                0 // Go+ HQ 256k unencrypted HLS
            } else if !is_encrypted && proto == "hls" && preset.contains("160") {
                1 // AAC 160k HLS
            } else if !is_encrypted && proto == "progressive" {
                2 // Direct MP3 progressive
            } else if !is_encrypted && proto == "hls" {
                3 // Standard HLS (MP3/AAC 96k/abr_sq)
            } else if is_encrypted && prefer_aes_hls && is_hq {
                4 // Go+ HQ AES-128 Encrypted HLS
            } else if is_encrypted && prefer_aes_hls {
                5 // AES-128 Encrypted HLS
            } else {
                6
            }
        }
        AudioQuality::Standard => {
            if !is_encrypted && proto == "progressive" {
                0
            } else if !is_encrypted && proto == "hls" && preset.contains("160") {
                1
            } else if !is_encrypted && proto == "hls" && !is_hq {
                2
            } else if !is_encrypted && is_hq {
                3
            } else if is_encrypted && prefer_aes_hls {
                4
            } else {
                5
            }
        }
    };

    (snipped_rank, codec_penalty, quality_rank)
}

fn parse_m3u8_attrs(input: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b',') {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key = input[key_start..i].trim().to_uppercase();
        i += 1;
        if i >= bytes.len() {
            break;
        }
        let val = if bytes[i] == b'"' {
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let v = input[val_start..i].to_string();
            if i < bytes.len() {
                i += 1;
            }
            v
        } else {
            let val_start = i;
            while i < bytes.len() && bytes[i] != b',' {
                i += 1;
            }
            input[val_start..i].trim().to_string()
        };
        map.insert(key, val);
    }
    map
}

fn parse_hex_iv(raw: &str) -> Option<[u8; 16]> {
    let clean = raw
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    let padded = if clean.len() < 32 {
        format!("{:0>32}", clean)
    } else {
        clean[clean.len() - 32..].to_string()
    };
    let bytes = hex::decode(padded).ok()?;
    if bytes.len() == 16 {
        let mut iv = [0u8; 16];
        iv.copy_from_slice(&bytes);
        Some(iv)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{TrackMedia, TranscodingFormat};

    #[test]
    fn parses_m3u8_attributes_and_iv() {
        let attrs = parse_m3u8_attrs(
            r#"METHOD=AES-128,URI="https://api-v2.soundcloud.com/key?a=1&b=2",IV=0x0000000000000000000000000000002A"#,
        );
        assert_eq!(attrs.get("METHOD").map(String::as_str), Some("AES-128"));
        assert_eq!(
            attrs.get("URI").map(String::as_str),
            Some("https://api-v2.soundcloud.com/key?a=1&b=2")
        );
        let iv = parse_hex_iv(attrs.get("IV").unwrap()).unwrap();
        assert_eq!(iv[15], 0x2A);
    }

    #[test]
    fn multi_drm_manifest_prefers_identity_aes_key_and_supports_key_rotation() {
        let m3u8 = r#"#EXTM3U
#EXT-X-VERSION:7
#EXT-X-MEDIA-SEQUENCE:10
#EXT-X-MAP:URI="init.mp4"
#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,URI="data:text/plain;base64,AAA",KEYFORMAT="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"
#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,URI="https://api-v2.soundcloud.com/key1",KEYFORMAT="identity",IV=0x00000000000000000000000000000001
#EXTINF:5.0,
seg1.m4s
#EXT-X-KEY:METHOD=AES-128,URI="https://api-v2.soundcloud.com/key2",KEYFORMAT="identity"
#EXTINF:5.0,
seg2.m4s
#EXT-X-ENDLIST
"#;
        let base = url::Url::parse("https://cf-hls-media.sndcdn.com/playlist/index.m3u8").unwrap();
        let parsed = parse_media_playlist_structure(m3u8, &base, true).unwrap();
        assert_eq!(
            parsed.init_segment_url.as_deref(),
            Some("https://cf-hls-media.sndcdn.com/playlist/init.mp4")
        );
        assert_eq!(parsed.raw_segments.len(), 2);
        assert_eq!(parsed.raw_segments[0].media_sequence, 10);
        assert_eq!(parsed.raw_segments[1].media_sequence, 11);

        match &parsed.raw_segments[0].key_spec {
            Some(ParsedKeySpec::Remote { method, uri, explicit_iv }) => {
                assert_eq!(*method, HlsEncryptionMethod::Aes128Ctr);
                assert_eq!(uri, "https://api-v2.soundcloud.com/key1");
                assert_eq!(explicit_iv.unwrap()[15], 1);
            }
            other => panic!("unexpected key0: {:?}", other),
        }

        match &parsed.raw_segments[1].key_spec {
            Some(ParsedKeySpec::Remote { method, uri, explicit_iv }) => {
                assert_eq!(*method, HlsEncryptionMethod::Aes128Ctr);
                assert_eq!(uri, "https://api-v2.soundcloud.com/key2");
                assert!(explicit_iv.is_none());
            }
            other => panic!("unexpected key1: {:?}", other),
        }
    }

    #[test]
    fn widevine_only_manifest_returns_drm_cdm_required() {
        let m3u8 = r#"#EXTM3U
#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,URI="data:text/plain;base64,AAA",KEYFORMAT="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"
#EXTINF:5.0,
seg1.m4s
"#;
        let base = url::Url::parse("https://cf-hls-media.sndcdn.com/index.m3u8").unwrap();
        let err = parse_media_playlist_structure(m3u8, &base, true)
            .err()
            .expect("must fail with DRM error");
        assert!(err.to_string().contains("DRM_CDM_REQUIRED"));
    }

    #[test]
    fn definitely_unavailable_detects_block_and_unauth_encrypted_only() {
        let blocked = Track {
            id: 1,
            title: "Blocked Track".into(),
            policy: Some("BLOCK".into()),
            ..Default::default()
        };
        assert!(is_definitely_unavailable(&blocked, true).is_some());

        let encrypted_only = Track {
            id: 2,
            title: "Go+ Encrypted".into(),
            media: Some(TrackMedia {
                transcodings: vec![Transcoding {
                    url: "https://api-v2.soundcloud.com/media/1".into(),
                    preset: "aac_256k".into(),
                    duration: 180_000,
                    snipped: false,
                    format: TranscodingFormat {
                        protocol: "ctr-encrypted-hls".into(),
                        mime_type: "audio/mp4".into(),
                    },
                    quality: Some("hq".into()),
                }],
            }),
            ..Default::default()
        };
        // Unavailable when signed out, potentially playable when signed in with Go+
        assert!(is_definitely_unavailable(&encrypted_only, false).is_some());
        assert!(is_definitely_unavailable(&encrypted_only, true).is_none());

        // Stub tracks must NOT be prematurely marked unavailable
        let stub = Track {
            id: 3,
            ..Default::default()
        };
        assert!(is_definitely_unavailable(&stub, false).is_none());
    }

    #[test]
    fn prioritizes_go_plus_hq_over_standard_and_snipped() {
        let mk = |proto: &str, preset: &str, quality: Option<&str>, snipped: bool| Transcoding {
            url: "https://example.com".into(),
            preset: preset.into(),
            duration: 180_000,
            snipped,
            format: TranscodingFormat {
                protocol: proto.into(),
                mime_type: "audio/mp4".into(),
            },
            quality: quality.map(str::to_string),
        };
        let mut list = vec![
            mk("progressive", "mp3_1_0", Some("sq"), true),
            mk("ctr-encrypted-hls", "aac_256k", Some("hq"), false),
            mk("progressive", "mp3_1_0", Some("sq"), false),
            mk("hls", "aac_256k", Some("hq"), false),
        ];
        list.sort_by_key(|t| transcoding_priority(t, AudioQuality::HighGoPlus, true));
        assert_eq!(list[0].preset, "aac_256k");
        assert_eq!(list[0].format.protocol, "hls");
        assert!(!list[0].snipped);
        assert!(list.last().unwrap().snipped);
    }
}
