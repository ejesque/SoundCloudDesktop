use crate::models::Track;
use anyhow::{Context, Result};
use serde::Deserialize;

const LRCLIB_GET_URL: &str = "https://lrclib.net/api/get";
const LRCLIB_SEARCH_URL: &str = "https://lrclib.net/api/search";

/// Single timed word inside a synchronized lyric line.
#[derive(Debug, Clone, PartialEq)]
pub struct LyricWord {
    pub text: String,
    pub start_secs: f64,
    pub end_secs: f64,
}

impl LyricWord {
    /// Returns smooth 0.0..=1.0 progress across this word at playback position `pos_secs`.
    #[allow(dead_code)]
    pub fn progress_at(&self, pos_secs: f64) -> f32 {
        if pos_secs <= self.start_secs {
            return 0.0;
        }
        if pos_secs >= self.end_secs {
            return 1.0;
        }
        let span = (self.end_secs - self.start_secs).max(0.04);
        ((pos_secs - self.start_secs) / span).clamp(0.0, 1.0) as f32
    }
}

/// Synchronized lyric line with start/end timestamps and word-level timings
/// (either parsed from Enhanced LRC `<mm:ss.xx>` tags or smoothly estimated by character weight).
#[derive(Debug, Clone, PartialEq)]
pub struct LyricLine {
    pub time_secs: f64,
    pub end_secs: f64,
    pub text: String,
    pub words: Vec<LyricWord>,
    pub has_exact_word_timings: bool,
}

/// Loaded lyrics payload for a track.
#[derive(Debug, Clone)]
pub struct TrackLyrics {
    pub synced: Vec<LyricLine>,
    pub plain: Vec<String>,
    pub instrumental: bool,
    /// Original studio track duration reported by LRCLIB (used for automatic tempo-ratio sync
    /// on slowed, sped-up, pitched, or nightcore uploads without relying on title keywords).
    pub original_duration_secs: Option<f64>,
    #[allow(dead_code)]
    pub matched_title: String,
    #[allow(dead_code)]
    pub matched_artist: String,
}

impl TrackLyrics {
    pub fn has_synced(&self) -> bool {
        !self.synced.is_empty()
    }

    pub fn has_plain(&self) -> bool {
        !self.plain.is_empty()
    }

    /// Computes automatic tempo scale (`actual_duration / original_duration`) by comparing the
    /// actual playing track's length against the canonical studio recording's duration.
    /// - Returns `1.0` when durations are close (normal speed) or out of realistic tempo bounds.
    /// - Returns e.g. `1.20` for a 20% slowed track, or `0.80` for a 25% sped-up track.
    pub fn tempo_time_scale(&self, actual_track_duration_secs: f64) -> f64 {
        let Some(orig) = self.original_duration_secs else {
            return 1.0;
        };
        if !orig.is_finite()
            || !actual_track_duration_secs.is_finite()
            || orig < 20.0
            || actual_track_duration_secs < 20.0
        {
            return 1.0;
        }
        let diff = (actual_track_duration_secs - orig).abs();
        let ratio = actual_track_duration_secs / orig;
        if diff <= 3.5 || (ratio - 1.0).abs() <= 0.03 {
            return 1.0;
        }
        if (0.58..=1.72).contains(&ratio) {
            ratio
        } else {
            1.0
        }
    }

    /// Maps actual audio playback position (seconds) into original LRC lyric timeline seconds.
    pub fn playback_to_lyric_time(&self, pos_secs: f64, actual_track_duration_secs: f64) -> f64 {
        let scale = self.tempo_time_scale(actual_track_duration_secs);
        (pos_secs / scale).max(0.0)
    }

    /// Maps an LRC lyric timestamp (seconds) into the actual audio playback timeline for seeking.
    pub fn lyric_to_playback_time(&self, lyric_secs: f64, actual_track_duration_secs: f64) -> f64 {
        let scale = self.tempo_time_scale(actual_track_duration_secs);
        (lyric_secs * scale).max(0.0)
    }

    /// Returns the active synchronized line index at `lyric_pos_secs` (or `None` before the first line).
    #[allow(dead_code)]
    pub fn active_line_index(&self, lyric_pos_secs: f64) -> Option<usize> {
        if self.synced.is_empty() {
            return None;
        }
        let idx = self
            .synced
            .partition_point(|line| line.time_secs <= lyric_pos_secs + 0.06);
        if idx == 0 { None } else { Some(idx - 1) }
    }
}

/// Async load state cached per `track_id`.
#[derive(Debug, Clone)]
pub enum LyricsLoadState {
    Loading,
    Ready(TrackLyrics),
    NotFound,
    Error(#[allow(dead_code)] String),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibRecord {
    #[serde(default)]
    track_name: String,
    #[serde(default)]
    artist_name: String,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
}

/// Parses an `[mm:ss.xx]` or `[mm:ss.xxx]` or `<mm:ss.xx>` timestamp body into seconds.
fn parse_timestamp_secs(inner: &str) -> Option<f64> {
    let inner = inner.trim();
    let (min_s, rest) = inner.split_once(':')?;
    let mins: f64 = min_s.trim().parse().ok()?;
    let secs: f64 = rest.trim().replace(',', ".").parse().ok()?;
    if mins < 0.0 || secs < 0.0 || !mins.is_finite() || !secs.is_finite() {
        return None;
    }
    Some(mins * 60.0 + secs)
}

/// Parses standard LRC (`[mm:ss.xx]`) AND Enhanced LRC (`<mm:ss.xx>word`) into sorted `LyricLine`s.
pub fn parse_lrc(raw: &str, track_duration_secs: f64) -> Vec<LyricLine> {
    let mut entries: Vec<(f64, String)> = Vec::new();

    for line in raw.lines() {
        let mut rest = line.trim();
        if rest.is_empty() {
            continue;
        }
        let mut line_times: Vec<f64> = Vec::new();
        while rest.starts_with('[') {
            let Some(close) = rest.find(']') else {
                break;
            };
            let tag = &rest[1..close];
            if let Some(ts) = parse_timestamp_secs(tag) {
                line_times.push(ts);
                rest = rest[close + 1..].trim_start();
            } else {
                // Metadata tag like [ar:...], [ti:...], [offset:...]
                rest = "";
                break;
            }
        }
        if line_times.is_empty() {
            continue;
        }
        let text = rest.trim();
        for t in line_times {
            entries.push((t, text.to_string()));
        }
    }

    entries.sort_by(|a, b| a.0.total_cmp(&b.0));

    let total = entries.len();
    let mut out: Vec<LyricLine> = Vec::with_capacity(total);

    for i in 0..total {
        let (start, ref raw_body) = entries[i];
        let next_start = entries
            .get(i + 1)
            .map(|(t, _)| *t)
            .unwrap_or_else(|| {
                if track_duration_secs > start + 0.5 {
                    track_duration_secs
                } else {
                    start + 4.5
                }
            });
        let raw_end = next_start.max(start + 0.35);

        // Skip empty instrumental spacer lines when parsing into visible lyric lines
        if raw_body.trim().is_empty() {
            continue;
        }

        if let Some((clean_text, words)) = parse_enhanced_word_tags(raw_body, start, raw_end) {
            if !clean_text.is_empty() {
                let end = words
                    .last()
                    .map(|w| w.end_secs)
                    .unwrap_or(raw_end)
                    .max(start + 0.3);
                out.push(LyricLine {
                    time_secs: start,
                    end_secs: end,
                    text: clean_text,
                    words,
                    has_exact_word_timings: true,
                });
                continue;
            }
        }

        let clean_text = raw_body.trim().to_string();
        let (end_secs, words) = estimate_word_timings(&clean_text, start, raw_end);
        out.push(LyricLine {
            time_secs: start,
            end_secs,
            text: clean_text,
            words,
            has_exact_word_timings: false,
        });
    }

    out
}

/// Parses Enhanced LRC `<mm:ss.xx>word` inline tags if present on a line.
fn parse_enhanced_word_tags(
    body: &str,
    line_start: f64,
    line_end: f64,
) -> Option<(String, Vec<LyricWord>)> {
    if !body.contains('<') || !body.contains('>') {
        return None;
    }

    let mut segments: Vec<(f64, String)> = Vec::new();
    let mut cursor = body;
    let mut found_tag = false;
    let mut cur_time = line_start;

    while let Some(open) = cursor.find('<') {
        let before = cursor[..open].trim();
        if !before.is_empty() {
            segments.push((cur_time, before.to_string()));
        }
        let after_open = &cursor[open + 1..];
        let Some(close) = after_open.find('>') else {
            break;
        };
        let tag = &after_open[..close];
        if let Some(ts) = parse_timestamp_secs(tag) {
            found_tag = true;
            cur_time = ts;
        }
        cursor = &after_open[close + 1..];
    }
    let tail = cursor.trim();
    if !tail.is_empty() {
        segments.push((cur_time, tail.to_string()));
    }

    if !found_tag || segments.is_empty() {
        return None;
    }

    let mut words = Vec::new();
    let mut full_parts = Vec::new();
    for i in 0..segments.len() {
        let (st, ref chunk) = segments[i];
        let en = segments
            .get(i + 1)
            .map(|(t, _)| *t)
            .unwrap_or(line_end)
            .max(st + 0.12);
        let sub_tokens: Vec<&str> = chunk.split_whitespace().collect();
        if sub_tokens.is_empty() {
            continue;
        }
        let total_chars: usize = sub_tokens
            .iter()
            .map(|w| w.chars().count().max(1))
            .sum();
        let mut t_acc = st;
        let span = (en - st).max(0.12);
        for tok in sub_tokens {
            let weight = tok.chars().count().max(1) as f64 / total_chars.max(1) as f64;
            let w_end = t_acc + span * weight;
            words.push(LyricWord {
                text: tok.to_string(),
                start_secs: t_acc,
                end_secs: w_end.max(t_acc + 0.08),
            });
            full_parts.push(tok);
            t_acc = w_end;
        }
    }

    Some((full_parts.join(" "), words))
}

/// Distributes smooth character-weighted word timings across a line when exact `<mm:ss.xx>`
/// word tags are absent. Caps vocal sweep duration sensibly so long instrumental gaps after a
/// line never drag out the last word unnaturally.
fn estimate_word_timings(text: &str, start: f64, raw_end: f64) -> (f64, Vec<LyricWord>) {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.is_empty() {
        return (raw_end, Vec::new());
    }
    let gap = (raw_end - start).max(0.35);
    let char_count: usize = tokens.iter().map(|w| w.chars().count().max(1)).sum();
    // Typical singing pace ~75-95 ms per character + 0.9s phrase tail, clamped to actual gap
    let natural_dur = (char_count as f64 * 0.088 + 0.95).clamp(1.2, 8.5);
    let vocal_span = gap.min(natural_dur).max(0.35);
    let effective_end = start + vocal_span;

    // Slight pause weight on punctuation so sweeps breathe naturally at commas/periods
    let weights: Vec<f64> = tokens
        .iter()
        .map(|w| {
            let base = w.chars().count().max(1) as f64;
            let punct_bonus = if w.ends_with(',') || w.ends_with(';') {
                1.3
            } else if w.ends_with('.') || w.ends_with('!') || w.ends_with('?') {
                1.8
            } else {
                0.0
            };
            base + punct_bonus
        })
        .collect();
    let total_w: f64 = weights.iter().sum::<f64>().max(1.0);

    let mut words = Vec::with_capacity(tokens.len());
    let mut t = start;
    for (tok, w) in tokens.into_iter().zip(weights.into_iter()) {
        let dur = vocal_span * (w / total_w);
        let w_end = (t + dur).min(effective_end).max(t + 0.06);
        words.push(LyricWord {
            text: tok.to_string(),
            start_secs: t,
            end_secs: w_end,
        });
        t = w_end;
    }

    (effective_end, words)
}

/// Cleans SoundCloud track titles and extracts `(artist, title)` search candidates.
pub fn build_query_candidates(track: &Track) -> Vec<(String, String)> {
    let raw_title = track.title.trim();
    let uploader = track.artist_name().trim();

    let mut out: Vec<(String, String)> = Vec::new();
    let mut push_unique = |artist: String, title: String| {
        let a = clean_spaces(&artist);
        let t = clean_spaces(&title);
        if t.is_empty() {
            return;
        }
        let exists = out
            .iter()
            .any(|(ea, et)| ea.eq_ignore_ascii_case(&a) && et.eq_ignore_ascii_case(&t));
        if !exists {
            out.push((a, t));
        }
    };

    // 1. Check if SoundCloud title encodes "Artist - Title" (super common for re-uploads!)
    let stripped_title = strip_leading_track_num(raw_title);
    if let Some((lhs, rhs)) = split_artist_title(&stripped_title) {
        let clean_lhs = clean_artist_name(lhs);
        let clean_rhs = clean_track_title(rhs);
        if !clean_lhs.is_empty() && !clean_rhs.is_empty() {
            push_unique(clean_lhs, clean_rhs);
        }
    }

    // 2. Uploader / publisher artist + cleaned title
    let clean_uploader = clean_artist_name(uploader);
    let clean_title = clean_track_title(&stripped_title);
    if !clean_uploader.is_empty() && !clean_title.is_empty() {
        push_unique(clean_uploader.clone(), clean_title.clone());
    }

    // 3. Raw uploader + raw title fallback
    if !uploader.is_empty() && !raw_title.is_empty() {
        push_unique(uploader.to_string(), raw_title.to_string());
    }

    // 4. Title-only search fallback (helps when SoundCloud uploader is a fan repost account)
    if !clean_title.is_empty() {
        push_unique(String::new(), clean_title);
    }

    out
}

fn strip_leading_track_num(s: &str) -> String {
    let trimmed = s.trim();
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 && i <= 3 && i < bytes.len() {
        let rest = trimmed[i..].trim_start();
        if let Some(after) = rest
            .strip_prefix('-')
            .or_else(|| rest.strip_prefix('.'))
            .or_else(|| rest.strip_prefix(')'))
        {
            let candidate = after.trim();
            if !candidate.is_empty() {
                return candidate.to_string();
            }
        }
    }
    trimmed.to_string()
}

fn split_artist_title(s: &str) -> Option<(&str, &str)> {
    for sep in [" - ", " — ", " – ", " | "] {
        if let Some((a, b)) = s.split_once(sep) {
            let a = a.trim();
            let b = b.trim();
            if !a.is_empty() && !b.is_empty() && a.len() <= 60 {
                return Some((a, b));
            }
        }
    }
    None
}

fn clean_artist_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for marker in [" feat.", " ft.", " featuring ", " x ", " & "] {
        let lower = s.to_lowercase();
        if let Some(pos) = lower.find(marker) {
            if pos >= 2 {
                s.truncate(pos);
            }
        }
    }
    clean_spaces(&s)
}

fn clean_track_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut buf = String::new();

    for ch in raw.chars() {
        match ch {
            '(' if bracket_depth == 0 => {
                if paren_depth == 0 {
                    buf.clear();
                }
                paren_depth += 1;
            }
            ')' if paren_depth > 0 && bracket_depth == 0 => {
                paren_depth -= 1;
                if paren_depth == 0 && !is_noisy_tag(&buf) {
                    out.push('(');
                    out.push_str(&buf);
                    out.push(')');
                }
                buf.clear();
            }
            '[' if paren_depth == 0 => {
                if bracket_depth == 0 {
                    buf.clear();
                }
                bracket_depth += 1;
            }
            ']' if bracket_depth > 0 && paren_depth == 0 => {
                bracket_depth -= 1;
                if bracket_depth == 0 && !is_noisy_tag(&buf) {
                    out.push('[');
                    out.push_str(&buf);
                    out.push(']');
                }
                buf.clear();
            }
            _ => {
                if paren_depth > 0 || bracket_depth > 0 {
                    buf.push(ch);
                } else {
                    out.push(ch);
                }
            }
        }
    }

    // Strip trailing unparenthesized SoundCloud uploader tags so LRCLIB matches the canonical song
    for marker in [
        " feat.",
        " ft.",
        " prod.",
        " prod ",
        " slowed",
        " sped up",
        " speed up",
        " nightcore",
        " + reverb",
        " & reverb",
        " reverb",
        " bass boosted",
        " pitched",
    ] {
        let lower = out.to_lowercase();
        if let Some(pos) = lower.find(marker) {
            if pos >= 2 {
                out.truncate(pos);
            }
        }
    }

    clean_spaces(&out)
}

fn is_noisy_tag(tag: &str) -> bool {
    let lower = tag.trim().to_lowercase();
    const NOISE: &[&str] = &[
        "official",
        "video",
        "audio",
        "lyric",
        "lyrics",
        "visualizer",
        "prod",
        "slowed",
        "reverb",
        "sped up",
        "speed up",
        "nightcore",
        "bass boosted",
        "hd",
        "hq",
        "4k",
        "free dl",
        "free download",
        "out now",
        "exclusive",
        "unreleased",
        "snippet",
        "feat",
        "ft.",
        "remaster",
    ];
    NOISE.iter().any(|kw| lower.contains(kw))
}

fn clean_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn record_to_lyrics(rec: LrcLibRecord, track_duration_secs: f64) -> Option<TrackLyrics> {
    let eff_dur = rec.duration.unwrap_or(track_duration_secs);
    let synced = rec
        .synced_lyrics
        .as_deref()
        .map(|raw| parse_lrc(raw, eff_dur))
        .unwrap_or_default();
    let plain: Vec<String> = rec
        .plain_lyrics
        .as_deref()
        .map(|raw| raw.lines().map(|l| l.trim().to_string()).collect())
        .unwrap_or_default();

    if !rec.instrumental && synced.is_empty() && plain.iter().all(|l| l.is_empty()) {
        return None;
    }

    Some(TrackLyrics {
        synced,
        plain,
        instrumental: rec.instrumental,
        original_duration_secs: rec.duration.filter(|d| d.is_finite() && *d >= 10.0),
        matched_title: rec.track_name,
        matched_artist: rec.artist_name,
    })
}

fn score_candidate(rec: &LrcLibRecord, artist: &str, title: &str, duration_secs: f64) -> f64 {
    let has_synced = rec
        .synced_lyrics
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_plain = rec
        .plain_lyrics
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_synced && !has_plain && !rec.instrumental {
        return -1000.0;
    }

    let mut score = if has_synced {
        100.0
    } else if has_plain {
        35.0
    } else {
        10.0
    };

    let rt = rec.track_name.to_lowercase();
    let qt = title.to_lowercase();
    if rt == qt {
        score += 48.0;
    } else if rt.contains(&qt) || qt.contains(&rt) {
        score += 24.0;
    }

    if !artist.is_empty() {
        let ra = rec.artist_name.to_lowercase();
        let qa = artist.to_lowercase();
        if ra == qa {
            score += 38.0;
        } else if ra.contains(&qa) || qa.contains(&ra) {
            score += 18.0;
        } else {
            score -= 12.0;
        }
    }

    if let Some(d) = rec.duration {
        if duration_secs > 15.0 && d > 15.0 {
            let diff = (d - duration_secs).abs();
            let ratio = duration_secs / d;
            if diff <= 3.5 {
                score += 34.0;
            } else if diff <= 9.0 {
                score += 18.0;
            } else if (0.58..=1.72).contains(&ratio) {
                // Valid slowed/sped-up duration ratio relative to original studio recording:
                // prefer closer durations when tied, without penalizing authentic tempo edits!
                let dist_from_one = (ratio - 1.0).abs();
                score += (10.0 - dist_from_one * 10.0).max(2.0);
            } else {
                score -= 38.0;
            }
        }
    }

    score
}

/// Fetches synced/plain lyrics for a SoundCloud track from the public LRCLIB API.
pub async fn fetch_lyrics_for_track(
    http: &reqwest::Client,
    track: &Track,
) -> Result<Option<TrackLyrics>> {
    let duration_secs = track.effective_duration_ms() as f64 / 1000.0;
    let candidates = build_query_candidates(track);
    if candidates.is_empty() {
        return Ok(None);
    }

    // 1. Try fast exact `/api/get` with the strongest `(artist, title)` candidates
    for (artist, title) in candidates.iter().take(2) {
        if artist.is_empty() {
            continue;
        }
        let mut params: Vec<(&str, String)> = vec![
            ("artist_name", artist.clone()),
            ("track_name", title.clone()),
        ];
        if duration_secs >= 10.0 {
            params.push(("duration", (duration_secs.round() as u64).to_string()));
        }
        let Ok(url) = reqwest::Url::parse_with_params(LRCLIB_GET_URL, &params) else {
            continue;
        };
        let req = http.get(url).header("Accept", "application/json");
        if let Ok(resp) = req.send().await {
            if resp.status().is_success() {
                if let Ok(rec) = resp.json::<LrcLibRecord>().await {
                    if let Some(parsed) = record_to_lyrics(rec, duration_secs) {
                        if parsed.has_synced() || parsed.instrumental {
                            return Ok(Some(parsed));
                        }
                    }
                }
            }
        }
    }

    // 2. Broader `/api/search` across cleaned candidates, picking highest-scoring synced match
    let mut best_record: Option<(f64, LrcLibRecord)> = None;
    for (artist, title) in candidates.iter().take(3) {
        let q = if artist.is_empty() {
            title.clone()
        } else {
            format!("{} {}", artist, title)
        };
        let Ok(url) = reqwest::Url::parse_with_params(LRCLIB_SEARCH_URL, &[("q", q.as_str())])
        else {
            continue;
        };
        let resp = http
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await
            .context("Failed to reach LRCLIB")?;
        if !resp.status().is_success() {
            continue;
        }
        let list: Vec<LrcLibRecord> = resp.json().await.unwrap_or_default();
        for rec in list {
            let sc = score_candidate(&rec, artist, title, duration_secs);
            if sc > 20.0 {
                let replace = best_record
                    .as_ref()
                    .map(|(best_sc, _)| sc > *best_sc)
                    .unwrap_or(true);
                if replace {
                    best_record = Some((sc, rec));
                }
            }
        }
        if best_record
            .as_ref()
            .map(|(sc, r)| *sc >= 140.0 && r.synced_lyrics.is_some())
            .unwrap_or(false)
        {
            break;
        }
    }

    Ok(best_record.and_then(|(_, rec)| record_to_lyrics(rec, duration_secs)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::User;

    #[test]
    fn parses_standard_and_multi_timestamp_lrc_with_word_timings() {
        let lrc = "\
[ar:Crystal Castles]
[ti:Pale Flesh]
[00:10.50]First line here
[00:14.00][00:40.00]Repeated chorus
[00:18.25]Final verse
";
        let lines = parse_lrc(lrc, 120.0);
        assert_eq!(lines.len(), 4);
        assert!((lines[0].time_secs - 10.5).abs() < 1e-4);
        assert_eq!(lines[0].text, "First line here");
        assert_eq!(lines[0].words.len(), 3);
        assert!((lines[1].time_secs - 14.0).abs() < 1e-4);
        assert!((lines[3].time_secs - 40.0).abs() < 1e-4);
        assert_eq!(lines[3].text, "Repeated chorus");
        // Smooth progress moves monotonically across words
        let w = &lines[0].words[0];
        assert_eq!(w.progress_at(w.start_secs - 0.1), 0.0);
        assert!(w.progress_at((w.start_secs + w.end_secs) * 0.5) > 0.45);
        assert_eq!(w.progress_at(w.end_secs + 0.1), 1.0);
    }

    #[test]
    fn parses_enhanced_word_synced_lrc_tags() {
        let lrc = "[00:05.00]<00:05.00>Hello <00:05.60>world <00:06.30>tonight";
        let lines = parse_lrc(lrc, 60.0);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].has_exact_word_timings);
        assert_eq!(lines[0].text, "Hello world tonight");
        assert_eq!(lines[0].words.len(), 3);
        assert!((lines[0].words[1].start_secs - 5.6).abs() < 1e-4);
    }

    #[test]
    fn cleans_soundcloud_reupload_titles_into_artist_and_track() {
        let track = Track {
            title: "01 - Crystal Castles - Pale Flesh (Slowed + Reverb) [prod. xyz]".to_string(),
            user: Some(User {
                username: "gotsawe".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let cands = build_query_candidates(&track);
        assert!(!cands.is_empty());
        assert_eq!(cands[0].0, "Crystal Castles");
        assert_eq!(cands[0].1, "Pale Flesh");
    }

    #[test]
    fn active_line_lookup_tracks_playback_position() {
        let lines = parse_lrc("[00:05.00]Line A\n[00:12.00]Line B\n[00:20.00]Line C", 60.0);
        let tl = TrackLyrics {
            synced: lines,
            plain: Vec::new(),
            instrumental: false,
            original_duration_secs: Some(60.0),
            matched_title: "T".into(),
            matched_artist: "A".into(),
        };
        assert_eq!(tl.active_line_index(2.0), None);
        assert_eq!(tl.active_line_index(5.0), Some(0));
        assert_eq!(tl.active_line_index(12.2), Some(1));
        assert_eq!(tl.active_line_index(25.0), Some(2));
    }

    #[test]
    fn duration_ratio_auto_scales_slowed_and_sped_up_lyrics_without_title_keywords() {
        let tl = TrackLyrics {
            synced: parse_lrc("[00:50.00]Chorus drop", 180.0),
            plain: Vec::new(),
            instrumental: false,
            original_duration_secs: Some(180.0),
            matched_title: "Song".into(),
            matched_artist: "Artist".into(),
        };
        // Normal speed (within ±3.5s): exact 1.0x
        assert!((tl.tempo_time_scale(182.0) - 1.0).abs() < 1e-6);

        // Slowed version (216s vs 180s original = 1.20x): chorus at 50s original lands at 60s actual
        assert!((tl.tempo_time_scale(216.0) - 1.2).abs() < 1e-6);
        assert!((tl.playback_to_lyric_time(60.0, 216.0) - 50.0).abs() < 1e-4);
        assert!((tl.lyric_to_playback_time(50.0, 216.0) - 60.0).abs() < 1e-4);

        // Sped-up version (144s vs 180s original = 0.80x): chorus at 50s original lands at 40s actual
        assert!((tl.tempo_time_scale(144.0) - 0.8).abs() < 1e-6);
        assert!((tl.playback_to_lyric_time(40.0, 144.0) - 50.0).abs() < 1e-4);
        assert!((tl.lyric_to_playback_time(50.0, 144.0) - 40.0).abs() < 1e-4);

        // Extreme mismatch (e.g., 30s snippet or 1-hour loop): safely stays 1.0x
        assert!((tl.tempo_time_scale(30.0) - 1.0).abs() < 1e-6);
        assert!((tl.tempo_time_scale(3600.0) - 1.0).abs() < 1e-6);
    }
}
