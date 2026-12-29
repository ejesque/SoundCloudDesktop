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
    /// Original studio track duration reported by LRCLIB.
    #[allow(dead_code)]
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

    /// Studio tracks always play at 1.0x (altered-speed tracks are excluded by `is_modified_track`).
    pub fn tempo_time_scale(&self, _actual_track_duration_secs: f64) -> f64 {
        1.0
    }

    /// Maps actual audio playback position (seconds) into LRC lyric timeline seconds.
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

/// Detects modified/altered tracks (remixes, slowed, sped up, nightcore, reverb, bootlegs,
/// mashups, flips, edits, covers, 8D/bass-boosted, instrumentals, acapellas, live rips, etc.)
/// so lyrics are intentionally omitted for non-original versions.
pub fn is_modified_track(track: &Track) -> bool {
    let title = track.title.trim();
    if title.is_empty() {
        return false;
    }

    if text_has_unambiguous_mod_marker(title) {
        return true;
    }

    // Check bracketed/parenthesized segments in the title: e.g. "(edit)", "[flip]", "(reverb)", "(live)", "(vip)"
    for seg in extract_bracket_segments(title) {
        if segment_has_contextual_mod_marker(&seg) {
            return true;
        }
    }

    // Check trailing tokens or post-separator suffixes (e.g. "Song - Artist Edit", "Song VIP", "Song Flip", "Song + Reverb")
    let title_lower = title.to_lowercase();
    if title_lower.contains("+ reverb") || title_lower.contains("& reverb") {
        return true;
    }
    let title_tokens = normalize_tokens(title);
    if let Some(last) = title_tokens.last() {
        if matches!(
            last.as_str(),
            "remix"
                | "rmx"
                | "slowed"
                | "spedup"
                | "speedup"
                | "nightcore"
                | "daycore"
                | "bootleg"
                | "mashup"
                | "rework"
                | "refix"
                | "redrum"
                | "edit"
                | "flip"
                | "vip"
                | "reverb"
                | "cover"
                | "instrumental"
                | "karaoke"
                | "acapella"
                | "pitched"
                | "screwed"
                | "chopped"
                | "ремикс"
                | "кавер"
                | "эдит"
                | "едит"
                | "минус"
                | "минусовка"
                | "замедлено"
                | "ускорено"
                | "найткор"
                | "инструментал"
                | "акапелла"
                | "караоке"
        ) {
            return true;
        }
    }

    // Also inspect SoundCloud tags for clear modification tags (avoid overly broad tags like "mix" or "live")
    if let Some(ref tags) = track.tag_list {
        if text_has_unambiguous_mod_marker(tags) {
            return true;
        }
    }

    false
}

fn extract_bracket_segments(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0usize;
    for ch in s.chars() {
        match ch {
            '(' | '[' | '{' => {
                if depth == 0 {
                    cur.clear();
                } else {
                    cur.push(ch);
                }
                depth += 1;
            }
            ')' | ']' | '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    let trimmed = cur.trim();
                    if !trimmed.is_empty() {
                        out.push(trimmed.to_string());
                    }
                    cur.clear();
                } else {
                    cur.push(ch);
                }
            }
            _ => {
                if depth > 0 {
                    cur.push(ch);
                }
            }
        }
    }
    out
}

fn text_has_unambiguous_mod_marker(raw: &str) -> bool {
    let tokens = normalize_tokens(raw);
    if tokens.is_empty() {
        return false;
    }
    let joined = format!(" {} ", tokens.join(" "));

    const PHRASES: &[&str] = &[
        " slowed down ",
        " slowed reverb ",
        " slowed and reverb ",
        " sped up ",
        " speed up ",
        " anti nightcore ",
        " pitched up ",
        " pitched down ",
        " high pitch ",
        " low pitch ",
        " bass boosted ",
        " bass boost ",
        " club mix ",
        " extended mix ",
        " vip mix ",
        " dj mix ",
        " dj set ",
        " radio edit ",
        " jersey club ",
        " drift phonk ",
        " chopped and screwed ",
        " chopped screwed ",
        " chopped n screwed ",
        " doomer wave ",
        " doomer version ",
        " 8d audio ",
        " 16d audio ",
        " 3d audio ",
        " a cappella ",
        " piano cover ",
        " acoustic cover ",
        " guitar cover ",
        " vocal cover ",
        " violin cover ",
        " lofi cover ",
        " lo fi cover ",
        " lofi remix ",
        " lo fi remix ",
        " live at ",
        " live from ",
        " live session ",
        " live version ",
        " in another room ",
        " from another room ",
        " car bass ",
        " car audio ",
        " without vocals ",
        " no vocals ",
        " спид ап ",
        " басс буст ",
        " бас буст ",
        " без слов ",
    ];
    if PHRASES.iter().any(|p| joined.contains(p)) {
        return true;
    }

    const TOKENS: &[&str] = &[
        "remix",
        "rmx",
        "slowed",
        "spedup",
        "speedup",
        "nightcore",
        "daycore",
        "antinightcore",
        "bootleg",
        "mashup",
        "megamix",
        "rework",
        "refix",
        "redrum",
        "bassboost",
        "bassboosted",
        "earrape",
        "8d",
        "16d",
        "32d",
        "muffled",
        "acapella",
        "instrumental",
        "karaoke",
        "doomer",
        "chipmunk",
        "ремикс",
        "замедлено",
        "замедленная",
        "замедленный",
        "ускорено",
        "ускоренная",
        "ускоренный",
        "спидап",
        "словед",
        "слоувед",
        "найткор",
        "дэйкор",
        "мэшап",
        "мешап",
        "бутлег",
        "инструментал",
        "минусовка",
        "караоке",
        "акапелла",
        "бассбуст",
        "басбуст",
    ];
    tokens.iter().any(|t| TOKENS.contains(&t.as_str()))
}

fn segment_has_contextual_mod_marker(seg: &str) -> bool {
    if text_has_unambiguous_mod_marker(seg) {
        return true;
    }
    let tokens = normalize_tokens(seg);
    const CONTEXTUAL: &[&str] = &[
        "edit",
        "flip",
        "vip",
        "reverb",
        "cover",
        "pitched",
        "chopped",
        "screwed",
        "mix",
        "live",
        "acoustic",
        "unplugged",
        "hardstyle",
        "phonk",
        "sped",
        "slow",
        "эдит",
        "едит",
        "кавер",
        "минус",
        "лайв",
    ];
    tokens.iter().any(|t| CONTEXTUAL.contains(&t.as_str()))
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

/// Normalizes text into lowercase Unicode alphanumeric tokens (folding `ё` -> `е` for Russian).
fn normalize_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(if lc == 'ё' { 'е' } else { lc });
            }
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Computes symmetric token overlap (Dice / F1 score in `0.0..=1.0`) between two strings.
fn token_similarity(a: &str, b: &str) -> f64 {
    let ta = normalize_tokens(a);
    let tb = normalize_tokens(b);
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    if ta == tb {
        return 1.0;
    }
    let joined_a = ta.join(" ");
    let joined_b = tb.join(" ");
    if joined_a == joined_b {
        return 1.0;
    }

    let mut used = vec![false; tb.len()];
    let mut matches = 0usize;
    for wa in &ta {
        if let Some((idx, _)) = tb
            .iter()
            .enumerate()
            .find(|(i, wb)| !used[*i] && *wb == wa)
        {
            used[idx] = true;
            matches += 1;
        }
    }
    (2.0 * matches as f64) / (ta.len() + tb.len()) as f64
}

/// Checks whether artist `query_artist` genuinely matches `rec_artist` (exact, featured artist,
/// or strong token overlap).
fn artist_match_score(query_artist: &str, rec_artist: &str) -> f64 {
    let sim = token_similarity(query_artist, rec_artist);
    if sim >= 0.8 {
        return sim;
    }
    let qa = normalize_tokens(query_artist);
    let ra = normalize_tokens(rec_artist);
    if qa.is_empty() || ra.is_empty() {
        return 0.0;
    }
    // Check if ALL tokens of the shorter artist name appear in the longer one
    // (handles "Crystal Castles" vs "Crystal Castles, Robert Smith")
    let (shorter, longer) = if qa.len() <= ra.len() {
        (&qa, &ra)
    } else {
        (&ra, &qa)
    };
    let all_present = shorter.iter().all(|w| longer.iter().any(|lw| lw == w));
    if all_present && shorter.iter().map(|w| w.chars().count()).sum::<usize>() >= 3 {
        return 0.85;
    }
    sim
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptKind {
    Latin,
    Cyrillic,
    Devanagari,
    Thai,
    Arabic,
    Hebrew,
    Hangul,
    Cjk,
    OtherNonLatin,
}

fn classify_char_script(ch: char) -> Option<ScriptKind> {
    if !ch.is_alphabetic() {
        return None;
    }
    let cp = ch as u32;
    Some(match cp {
        0x0041..=0x024F | 0x1E00..=0x1EFF => ScriptKind::Latin,
        0x0400..=0x052F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => ScriptKind::Cyrillic,
        0x0900..=0x097F => ScriptKind::Devanagari,
        0x0E00..=0x0E7F => ScriptKind::Thai,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF => ScriptKind::Arabic,
        0x0590..=0x05FF => ScriptKind::Hebrew,
        0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => ScriptKind::Hangul,
        0x3040..=0x30FF | 0x4E00..=0x9FFF | 0x3400..=0x4DBF => ScriptKind::Cjk,
        _ => ScriptKind::OtherNonLatin,
    })
}

fn count_script_chars(text: &str) -> (usize, [usize; 9]) {
    let mut counts = [0usize; 9];
    let mut total = 0usize;
    for ch in text.chars() {
        if let Some(sk) = classify_char_script(ch) {
            counts[sk as usize] += 1;
            total += 1;
        }
    }
    (total, counts)
}

/// Strips `[mm:ss.xx]` / `<mm:ss.xx>` LRC tags before checking the script of lyric text.
fn strip_lrc_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_bracket = false;
    let mut in_angle = false;
    for ch in raw.chars() {
        match ch {
            '[' => in_bracket = true,
            ']' if in_bracket => in_bracket = false,
            '<' => in_angle = true,
            '>' if in_angle => in_angle = false,
            _ if !in_bracket && !in_angle => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Rejects clearly mismatched scripts (e.g. Hindi/Thai/Arabic/CJK lyrics returned for a Russian
/// or English track, or non-Cyrillic lyrics returned for a Cyrillic track without an exact artist match).
fn is_script_compatible(
    query_title: &str,
    query_artist: &str,
    rec: &LrcLibRecord,
    artist_sim: f64,
) -> bool {
    let meta = format!("{} {}", query_title, query_artist);
    let (meta_total, meta_counts) = count_script_chars(&meta);
    let (title_total, title_counts) = count_script_chars(query_title);

    let raw_lyrics = rec
        .synced_lyrics
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| rec.plain_lyrics.as_deref().filter(|s| !s.trim().is_empty()));
    let Some(raw_lyrics) = raw_lyrics else {
        return true;
    };
    let clean_lyrics = strip_lrc_tags(raw_lyrics);
    let (lyr_total, lyr_counts) = count_script_chars(&clean_lyrics);
    if lyr_total < 15 || meta_total == 0 {
        return true;
    }

    // 1. Block completely foreign scripts (Hindi/Devanagari, Thai, Arabic, Hebrew, Korean, CJK, etc.)
    //    unless the track title or artist ALSO contains that script!
    for foreign in [
        ScriptKind::Devanagari,
        ScriptKind::Thai,
        ScriptKind::Arabic,
        ScriptKind::Hebrew,
        ScriptKind::Hangul,
        ScriptKind::Cjk,
        ScriptKind::OtherNonLatin,
    ] {
        let lyr_share = lyr_counts[foreign as usize] as f64 / lyr_total as f64;
        if lyr_share >= 0.25 && meta_counts[foreign as usize] == 0 {
            return false;
        }
    }

    // 2. If the track title is predominantly Cyrillic (Russian/Ukrainian/etc.), reject lyrics
    //    that contain almost no Cyrillic unless the artist matched very strongly (e.g. bilingual song).
    if title_total >= 3 {
        let title_cyr_share = title_counts[ScriptKind::Cyrillic as usize] as f64 / title_total as f64;
        let lyr_cyr_share = lyr_counts[ScriptKind::Cyrillic as usize] as f64 / lyr_total as f64;
        if title_cyr_share >= 0.60 && lyr_cyr_share < 0.12 && artist_sim < 0.85 {
            return false;
        }
    }

    // 3. Conversely, if the track metadata is 100% Latin (no Cyrillic at all) and lyrics are
    //    predominantly Cyrillic, require a very strong artist + title match.
    let lyr_cyr_share = lyr_counts[ScriptKind::Cyrillic as usize] as f64 / lyr_total as f64;
    if lyr_cyr_share >= 0.50 && meta_counts[ScriptKind::Cyrillic as usize] == 0 && artist_sim < 0.85 {
        return false;
    }

    true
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

    // Clean parenthetical suffixes (e.g. "(Remastered)", "(Album Version)") on LRCLIB track name
    let clean_rec_title = clean_track_title(&rec.track_name);
    let title_sim = token_similarity(title, &rec.track_name)
        .max(token_similarity(title, &clean_rec_title));

    // HARD GATE 1: Title must genuinely match — never accept an unrelated track!
    if title_sim < 0.60 {
        return -1000.0;
    }

    let has_artist = !artist.trim().is_empty();
    let artist_sim = if has_artist {
        artist_match_score(artist, &rec.artist_name)
    } else {
        0.0
    };

    // HARD GATE 2: Artist verification
    if has_artist {
        if artist_sim < 0.45 {
            return -1000.0;
        }
    } else {
        // Title-only fallback (when SoundCloud uploader is a fan repost account without "Artist - Title"):
        // Require a very specific, near-exact title match so generic words never grab random songs!
        let title_tokens = normalize_tokens(title);
        let title_chars: usize = title_tokens.iter().map(|w| w.chars().count()).sum();
        if title_sim < 0.90 || (title_tokens.len() < 2 && title_chars < 8) {
            return -1000.0;
        }
    }

    // HARD GATE 3: Script / alphabet sanity (never put Hindi/Thai/Arabic/CJK lyrics on Russian/English tracks!)
    if !is_script_compatible(title, artist, rec, artist_sim) {
        return -1000.0;
    }

    // HARD GATE 4: Strict original-recording duration compatibility — reject unmarked slowed,
    // sped-up, or extended-remix uploads whose duration diverges from the studio recording.
    let mut duration_bonus = 0.0;
    if let Some(d) = rec.duration {
        if duration_secs > 15.0 && d > 15.0 {
            let diff = (d - duration_secs).abs();
            let ratio = duration_secs / d;
            if diff <= 3.5 {
                duration_bonus = 36.0;
            } else if diff <= 9.0 && (0.91..=1.09).contains(&ratio) {
                duration_bonus = 22.0;
            } else if diff <= 12.0 && (0.90..=1.10).contains(&ratio) && has_artist {
                duration_bonus = 10.0;
            } else {
                return -1000.0;
            }
        }
    }

    let mut score = if has_synced {
        50.0
    } else if has_plain {
        20.0
    } else {
        5.0
    };
    score += title_sim * 60.0;
    if has_artist {
        score += artist_sim * 50.0;
    }
    score += duration_bonus;
    score
}

/// Fetches synced/plain lyrics for an original SoundCloud track from the public LRCLIB API.
/// Modified versions (remixes, slowed, sped up, nightcore, edits, covers, etc.) return `Ok(None)`.
pub async fn fetch_lyrics_for_track(
    http: &reqwest::Client,
    track: &Track,
) -> Result<Option<TrackLyrics>> {
    if is_modified_track(track) {
        tracing::info!(
            "Skipping lyrics for modified/altered track {} ({})",
            track.id,
            track.title
        );
        return Ok(None);
    }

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
                    if score_candidate(&rec, artist, title, duration_secs) >= 95.0 {
                        if let Some(parsed) = record_to_lyrics(rec, duration_secs) {
                            if parsed.has_synced() || parsed.instrumental {
                                return Ok(Some(parsed));
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Structured `/api/search` (track_name + artist_name first, falling back to `q=`)
    //    with strict multi-gate verification so unrelated/wrong-language songs are NEVER shown!
    let mut best_record: Option<(f64, LrcLibRecord)> = None;
    for (artist, title) in candidates.iter().take(4) {
        let search_url = if !artist.is_empty() {
            reqwest::Url::parse_with_params(
                LRCLIB_SEARCH_URL,
                &[
                    ("track_name", title.as_str()),
                    ("artist_name", artist.as_str()),
                ],
            )
            .ok()
        } else {
            reqwest::Url::parse_with_params(LRCLIB_SEARCH_URL, &[("track_name", title.as_str())])
                .ok()
        };

        if let Some(url) = search_url {
            let resp = http
                .get(url)
                .header("Accept", "application/json")
                .send()
                .await
                .context("Failed to reach LRCLIB")?;
            if resp.status().is_success() {
                let list: Vec<LrcLibRecord> = resp.json().await.unwrap_or_default();
                for rec in list {
                    let sc = score_candidate(&rec, artist, title, duration_secs);
                    if sc >= 95.0 {
                        let replace = best_record
                            .as_ref()
                            .map(|(best_sc, _)| sc > *best_sc)
                            .unwrap_or(true);
                        if replace {
                            best_record = Some((sc, rec));
                        }
                    }
                }
            }
        }

        // Stop early as soon as we have a high-confidence synced match
        if best_record
            .as_ref()
            .map(|(sc, r)| *sc >= 155.0 && r.synced_lyrics.is_some())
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
    fn modified_track_filter_blocks_remixes_slowed_sped_up_and_keeps_originals() {
        let make = |title: &str, tags: Option<&str>| Track {
            id: 1,
            title: title.to_string(),
            tag_list: tags.map(str::to_string),
            ..Default::default()
        };

        // Must be filtered OUT (no lyrics)
        assert!(is_modified_track(&make("Crystal Castles - Pale Flesh (Slowed + Reverb)", None)));
        assert!(is_modified_track(&make("Song Name [Sped Up]", None)));
        assert!(is_modified_track(&make("Song Name speed up", None)));
        assert!(is_modified_track(&make("Artist - Track (DJ XYZ Remix)", None)));
        assert!(is_modified_track(&make("Nightcore - Rockefeller Street", None)));
        assert!(is_modified_track(&make("Track Name (Bootleg)", None)));
        assert!(is_modified_track(&make("Track A x Track B Mashup", None)));
        assert!(is_modified_track(&make("Song Name (8D Audio)", None)));
        assert!(is_modified_track(&make("Song Name Bass Boosted", None)));
        assert!(is_modified_track(&make("Song Name (Live)", None)));
        assert!(is_modified_track(&make("Song Name (Instrumental)", None)));
        assert!(is_modified_track(&make("Кино - Группа крови (замедлено)", None)));
        assert!(is_modified_track(&make("Трек (ремикс)", None)));
        assert!(is_modified_track(&make("Track Name (Prod Edit)", None)));
        assert!(is_modified_track(&make("Song Name", Some("electronic slowed reverb"))));

        // Genuine original studio tracks MUST pass!
        assert!(!is_modified_track(&make("Crystal Castles - Pale Flesh", None)));
        assert!(!is_modified_track(&make("Slow Dancing in a Burning Room", None)));
        assert!(!is_modified_track(&make("Speed of Sound", None)));
        assert!(!is_modified_track(&make("Alive", None)));
        assert!(!is_modified_track(&make("Кино - Группа крови", None)));
        assert!(!is_modified_track(&make("Mixtape", None)));
    }

    #[test]
    fn rejects_unrelated_foreign_script_and_altered_speed_durations() {
        // 1. Random Hindi/Devanagari synced track returned for a Russian song MUST be rejected!
        let hindi_garbage = LrcLibRecord {
            track_name: "कुछ अलग गाना".into(),
            artist_name: "Some Bollywood Artist".into(),
            duration: Some(180.0),
            instrumental: false,
            plain_lyrics: None,
            synced_lyrics: Some("[00:10.00]तेरे बिना जिया जाए ना मेरे यार".into()),
        };
        assert!(score_candidate(&hindi_garbage, "nahojku", "прощай", 180.0) < 0.0);

        // 2. Random Thai lyrics even if title accidentally matched MUST be rejected on Russian song!
        let thai_garbage = LrcLibRecord {
            track_name: "прощай".into(),
            artist_name: "nahojku".into(),
            duration: Some(180.0),
            instrumental: false,
            plain_lyrics: None,
            synced_lyrics: Some("[00:10.00]ความรักของเราไม่เคยเปลี่ยนแปลงไปไหนเลย".into()),
        };
        assert!(score_candidate(&thai_garbage, "nahojku", "прощай", 180.0) < 0.0);

        // 3. Wrong artist with synced lyrics MUST be rejected even with same title!
        let wrong_artist = LrcLibRecord {
            track_name: "Dreams".into(),
            artist_name: "Fleetwood Mac".into(),
            duration: Some(180.0),
            instrumental: false,
            plain_lyrics: None,
            synced_lyrics: Some("[00:10.00]Now here you go again you say you want your freedom".into()),
        };
        assert!(score_candidate(&wrong_artist, "prod. R3RR0", "DREAMS", 180.0) < 0.0);
        assert!(score_candidate(&wrong_artist, "", "DREAMS", 180.0) < 0.0);

        // 4. Genuine Russian Cyrillic match MUST score high and pass cleanly!
        let genuine_ru = LrcLibRecord {
            track_name: "Группа крови".into(),
            artist_name: "Кино".into(),
            duration: Some(284.0),
            instrumental: false,
            plain_lyrics: None,
            synced_lyrics: Some("[00:25.00]Тёплое место, но улицы ждут отпечатков наших ног".into()),
        };
        assert!(score_candidate(&genuine_ru, "Кино", "Группа крови", 285.0) >= 150.0);

        // 5. Unmarked slowed/sped-up upload (e.g. 220s vs 180s original = 1.22x) MUST now be rejected!
        let studio_en = LrcLibRecord {
            track_name: "Pale Flesh".into(),
            artist_name: "Crystal Castles".into(),
            duration: Some(180.0),
            instrumental: false,
            plain_lyrics: None,
            synced_lyrics: Some("[00:15.00]Shadows dancing in the dark tonight".into()),
        };
        assert!(score_candidate(&studio_en, "Crystal Castles", "Pale Flesh", 220.0) < 0.0);
        // Same track at original studio duration passes cleanly
        assert!(score_candidate(&studio_en, "Crystal Castles", "Pale Flesh", 181.0) >= 150.0);
    }
}
