use crate::api::SoundCloudClient;
use crate::config::AppConfig;
use parking_lot::Mutex;
use rust_glass::{Color, Context, ImageId, Waker};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;

/// Maximum decoded textures uploaded to the GPU per frame (keeps scrolling 120fps smooth while
/// loading dense Home shelves rapidly).
const GPU_UPLOAD_BATCH_LIMIT: usize = 16;

struct DecodedImage {
    url: String,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    palette: [Color; 3],
}

#[derive(Debug, Clone, Copy)]
struct FailedAttempt {
    attempts: u32,
    next_retry_at: Instant,
}

impl FailedAttempt {
    fn next(prev: Option<Self>, now: Instant) -> Self {
        let attempts = prev.map(|p| p.attempts.saturating_add(1)).unwrap_or(1);
        let delay = retry_backoff_for_attempt(attempts);
        Self {
            attempts,
            next_retry_at: now + delay,
        }
    }

    fn can_retry(&self, now: Instant) -> bool {
        now >= self.next_retry_at
    }
}

/// Exponential backoff schedule for transient artwork download failures.
/// URLs are NEVER permanently blacklisted so VPN toggles or temporary CDN glitches self-heal.
pub(crate) fn retry_backoff_for_attempt(attempts: u32) -> Duration {
    match attempts {
        0 | 1 => Duration::from_secs(3),
        2 => Duration::from_secs(10),
        3 => Duration::from_secs(30),
        _ => Duration::from_secs(90),
    }
}

/// Generates ordered fallback artwork URLs for SoundCloud CDN images.
///
/// Many SoundCloud `system-playlist` `calculated_artwork_url`, older tracks, and user avatars
/// return HTTP 404/403 on `-t500x500.` while `-t300x300.`, `-large.`, or `-original.` succeed.
pub(crate) fn artwork_fallback_candidates(url: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(4);
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return out;
    }
    out.push(trimmed.to_string());

    let mut push_unique = |cand: String| {
        if !cand.is_empty() && !out.iter().any(|existing| existing == &cand) {
            out.push(cand);
        }
    };

    if trimmed.contains("-t500x500.") {
        push_unique(trimmed.replace("-t500x500.", "-t300x300."));
        push_unique(trimmed.replace("-t500x500.", "-large."));
        push_unique(trimmed.replace("-t500x500.", "-original."));
    } else if trimmed.contains("-t200x200.") {
        push_unique(trimmed.replace("-t200x200.", "-large."));
        push_unique(trimmed.replace("-t200x200.", "-t500x500."));
    } else if trimmed.contains("-original.") {
        push_unique(trimmed.replace("-original.", "-t500x500."));
        push_unique(trimmed.replace("-original.", "-large."));
    }

    out
}

pub struct CachedTexture {
    pub id: ImageId,
    pub palette: [Color; 3],
    pub loaded_at: f64,
}

pub struct ImageCache {
    textures: HashMap<String, CachedTexture>,
    in_flight: HashSet<String>,
    failed: HashMap<String, FailedAttempt>,
    ready_queue: Arc<Mutex<Vec<DecodedImage>>>,
    failed_queue: Arc<Mutex<Vec<String>>>,
    client: SoundCloudClient,
    rt: Handle,
    disk_dir: PathBuf,
    waker: Option<Waker>,
}

impl ImageCache {
    pub fn new(client: SoundCloudClient, rt: Handle) -> Self {
        let disk_dir = AppConfig::image_cache_dir();
        let _ = std::fs::create_dir_all(&disk_dir);
        Self {
            textures: HashMap::new(),
            in_flight: HashSet::new(),
            failed: HashMap::new(),
            ready_queue: Arc::new(Mutex::new(Vec::new())),
            failed_queue: Arc::new(Mutex::new(Vec::new())),
            client,
            rt,
            disk_dir,
            waker: None,
        }
    }

    /// Registers the `rust_glass::Waker` used to wake the UI thread when async image decodes finish.
    pub fn set_waker(&mut self, waker: Option<Waker>) {
        self.waker = waker;
    }

    /// Clears GPU image handles after a device reset so visible artwork reloads smoothly from disk cache.
    pub fn on_images_lost(&mut self) {
        self.textures.clear();
        self.in_flight.clear();
    }

    /// Clears all transient failure backoffs so every missing cover immediately retries on the next
    /// frame. Call this when VPN connects, proxy settings change, or the user clicks Refresh.
    #[allow(dead_code)]
    pub fn retry_failed(&mut self) {
        self.failed.clear();
        self.failed_queue.lock().clear();
    }

    /// Convenience alias for `retry_failed()` when network transport changes.
    #[allow(dead_code)]
    pub fn on_network_changed(&mut self) {
        self.retry_failed();
    }

    #[allow(dead_code)]
    pub fn failed_count(&self) -> usize {
        self.failed.len()
    }

    /// Uploads newly decoded images to the GPU on the UI thread (capped per frame for smooth FPS).
    pub fn poll_uploads(&mut self, ctx: &mut Context) {
        let now_inst = Instant::now();
        let failed: Vec<String> = self.failed_queue.lock().drain(..).collect();
        for url in failed {
            self.in_flight.remove(&url);
            let prev = self.failed.get(&url).copied();
            self.failed.insert(url, FailedAttempt::next(prev, now_inst));
        }

        let mut ready = self.ready_queue.lock();
        let now = ctx.time;
        let count = ready.len().min(GPU_UPLOAD_BATCH_LIMIT);
        for img in ready.drain(..count) {
            self.in_flight.remove(&img.url);
            self.failed.remove(&img.url);
            let id = ctx.add_image(img.width, img.height, img.rgba);
            self.textures.insert(
                img.url,
                CachedTexture {
                    id,
                    palette: img.palette,
                    loaded_at: now,
                },
            );
        }
        if !ready.is_empty() {
            ctx.request_repaint();
        }
    }

    /// Gets a loaded texture or queues an asynchronous fetch/decode (retrying expired backoffs).
    pub fn get_or_load(&mut self, url: &str) -> Option<&CachedTexture> {
        if url.is_empty() {
            return None;
        }
        if self.textures.contains_key(url) {
            return self.textures.get(url);
        }
        if let Some(fail) = self.failed.get(url) {
            if !fail.can_retry(Instant::now()) {
                return None;
            }
        }
        if !self.in_flight.contains(url) {
            self.failed.remove(url);
            self.in_flight.insert(url.to_string());
            let url_owned = url.to_string();
            let client = self.client.clone();
            let ready_q = self.ready_queue.clone();
            let failed_q = self.failed_queue.clone();
            let disk_path = self.cache_path_for(url);
            let waker = self.waker.clone();

            self.rt.spawn(async move {
                // 1. Try disk cache first; if corrupt/un-decodable, delete it and fall through to HTTP.
                if let Ok(disk_bytes) = tokio::fs::read(&disk_path).await {
                    let url_for_decode = url_owned.clone();
                    if let Ok(Some(img)) = tokio::task::spawn_blocking(move || {
                        decode_and_resize(&url_for_decode, &disk_bytes)
                    })
                    .await
                    {
                        ready_q.lock().push(img);
                        if let Some(w) = waker {
                            w.wake();
                        }
                        return;
                    } else {
                        let _ = tokio::fs::remove_file(&disk_path).await;
                    }
                }

                // 2. Always pull the latest `reqwest::Client` dynamically so VPN/proxy changes apply immediately.
                let http = client.http();
                let candidates = artwork_fallback_candidates(&url_owned);

                for cand in candidates {
                    match http.get(&cand).send().await {
                        Ok(resp) if resp.status().is_success() => {
                            if let Ok(b) = resp.bytes().await {
                                let vec = b.to_vec();
                                let url_for_decode = url_owned.clone();
                                let bytes_for_decode = vec.clone();
                                if let Ok(Some(img)) = tokio::task::spawn_blocking(move || {
                                    decode_and_resize(&url_for_decode, &bytes_for_decode)
                                })
                                .await
                                {
                                    let _ = tokio::fs::write(&disk_path, &vec).await;
                                    ready_q.lock().push(img);
                                    if let Some(w) = waker {
                                        w.wake();
                                    }
                                    return;
                                }
                            }
                        }
                        Ok(resp)
                            if matches!(
                                resp.status().as_u16(),
                                403 | 404 | 410
                            ) =>
                        {
                            // Try the next artwork resolution variant (e.g. -large. instead of -t500x500.)
                            tracing::debug!(
                                "Artwork variant {} returned {}, trying fallback",
                                cand,
                                resp.status()
                            );
                            continue;
                        }
                        Ok(resp) => {
                            tracing::debug!(
                                "Transient HTTP {} fetching artwork {}",
                                resp.status(),
                                cand
                            );
                            break;
                        }
                        Err(e) => {
                            tracing::debug!("Network error fetching artwork {}: {}", cand, e);
                            break;
                        }
                    }
                }

                failed_q.lock().push(url_owned);
            });
        }
        None
    }

    pub fn dominant_color(&self, url: &str) -> Option<Color> {
        self.textures.get(url).map(|t| t.palette[0])
    }

    pub fn palette_colors(&self, url: &str) -> Option<[Color; 3]> {
        self.textures.get(url).map(|t| t.palette)
    }

    pub fn clear_cache(&mut self, ctx: &mut Context) -> usize {
        for (_, tex) in self.textures.drain() {
            ctx.remove_image(tex.id);
        }
        self.failed.clear();
        self.in_flight.clear();
        let mut removed = 0usize;
        if let Ok(entries) = std::fs::read_dir(&self.disk_dir) {
            for e in entries.flatten() {
                if std::fs::remove_file(e.path()).is_ok() {
                    removed += 1;
                }
            }
        }
        removed
    }

    fn cache_path_for(&self, url: &str) -> PathBuf {
        let mut hasher = Sha256::new();
        hasher.update(url.as_bytes());
        let hex = hex::encode(hasher.finalize());
        self.disk_dir.join(format!("{}.img", &hex[..24]))
    }
}

fn decode_and_resize(url: &str, bytes: &[u8]) -> Option<DecodedImage> {
    let mut img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    // Keep textures fast and GPU-friendly (max 512px)
    if w > 512 || h > 512 {
        img = img.thumbnail(512, 512);
    }
    let rgba_img = img.to_rgba8();
    let (width, height) = rgba_img.dimensions();
    let raw = rgba_img.into_raw();
    let palette = compute_palette_colors(&raw);
    Some(DecodedImage {
        url: url.to_string(),
        rgba: raw,
        width,
        height,
        palette,
    })
}

#[derive(Default, Clone, Copy)]
struct HueBin {
    weight: f64,
    r_sum: f64,
    g_sum: f64,
    b_sum: f64,
    count: u32,
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let delta = max_c - min_c;
    let s = if max_c > 1e-6 { delta / max_c } else { 0.0 };
    let h = if delta <= 1e-6 {
        0.0
    } else if (max_c - r).abs() <= 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max_c - g).abs() <= 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), max_c.clamp(0.0, 1.0))
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Color {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (rp, gp, bp) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    Color::rgb(
        (rp + m).clamp(0.0, 1.0),
        (gp + m).clamp(0.0, 1.0),
        (bp + m).clamp(0.0, 1.0),
    )
}

#[inline]
fn circular_bin_distance(a: usize, b: usize, num_bins: usize) -> usize {
    let diff = a.abs_diff(b);
    diff.min(num_bins - diff)
}

fn bin_cluster_rgb(bins: &[HueBin; 24], center: usize, exclude: Option<usize>) -> (f32, f32, f32) {
    let mut w_tot = 0.0f64;
    let mut r_tot = 0.0f64;
    let mut g_tot = 0.0f64;
    let mut b_tot = 0.0f64;
    for offset in [23usize, 0, 1] {
        let idx = (center + offset) % 24;
        if let Some(ex) = exclude {
            if circular_bin_distance(idx, ex, 24) < 2 {
                continue;
            }
        }
        let bin = bins[idx];
        if bin.weight > 0.0 {
            let k = if offset == 0 { 1.0 } else { 0.45 };
            w_tot += bin.weight * k;
            r_tot += bin.r_sum * k;
            g_tot += bin.g_sum * k;
            b_tot += bin.b_sum * k;
        }
    }
    if w_tot > 0.0 {
        (
            (r_tot / w_tot) as f32,
            (g_tot / w_tot) as f32,
            (b_tot / w_tot) as f32,
        )
    } else {
        (0.4, 0.25, 0.2)
    }
}

/// Extracts a 3-color atmospheric palette from decoded RGBA cover art:
/// - `palette[0]`: Primary vibrant dominant color
/// - `palette[1]`: Secondary distinct hue/accent color
/// - `palette[2]`: Tertiary deep atmospheric shadow color
pub(crate) fn compute_palette_colors(rgba: &[u8]) -> [Color; 3] {
    const FALLBACK: [Color; 3] = [
        Color::rgb(0.42, 0.23, 0.16),
        Color::rgb(0.24, 0.19, 0.34),
        Color::rgb(0.11, 0.08, 0.11),
    ];

    let total_pixels = rgba.len() / 4;
    if total_pixels == 0 {
        return FALLBACK;
    }

    // Sample up to ~3,000 evenly distributed pixels for instant, representative clustering.
    let step = (total_pixels / 3000).max(1);
    let mut bins = [HueBin::default(); 24];

    let mut all_r = 0.0f64;
    let mut all_g = 0.0f64;
    let mut all_b = 0.0f64;
    let mut all_count = 0u64;

    let mut dark_r = 0.0f64;
    let mut dark_g = 0.0f64;
    let mut dark_b = 0.0f64;
    let mut dark_w = 0.0f64;

    let mut total_chroma_weight = 0.0f64;
    let mut chroma_count = 0u64;

    for px in rgba.chunks_exact(4).step_by(step) {
        if px[3] < 128 {
            continue;
        }
        let r = px[0] as f32 / 255.0;
        let g = px[1] as f32 / 255.0;
        let b = px[2] as f32 / 255.0;
        let (h, s, v) = rgb_to_hsv(r, g, b);

        all_r += r as f64;
        all_g += g as f64;
        all_b += b as f64;
        all_count += 1;

        // Collect darker atmospheric tones for tertiary shadow anchoring
        if (0.05..=0.45).contains(&v) {
            let dw = 0.4 + (s as f64) * 1.4;
            dark_r += r as f64 * dw;
            dark_g += g as f64 * dw;
            dark_b += b as f64 * dw;
            dark_w += dw;
        }

        // Cluster genuinely chromatic, non-washed pixels into 24 hue buckets (15 deg each)
        if s >= 0.16 && v >= 0.12 && !(s < 0.22 && v > 0.88) {
            let sat_boost = 0.35 + 1.85 * s * s;
            let val_bell = 1.0 - ((v - 0.58).abs() * 0.9).min(0.65);
            let w = (sat_boost * val_bell) as f64;
            let bin_idx = ((h / 15.0).floor() as usize) % 24;
            let bin = &mut bins[bin_idx];
            bin.weight += w;
            bin.r_sum += r as f64 * w;
            bin.g_sum += g as f64 * w;
            bin.b_sum += b as f64 * w;
            bin.count += 1;
            total_chroma_weight += w;
            chroma_count += 1;
        }
    }

    if all_count == 0 {
        return FALLBACK;
    }

    // Smooth bin scores across immediate neighbors so hues on 15-degree boundaries stay intact
    let mut scores = [0.0f64; 24];
    for i in 0..24 {
        let prev = bins[(i + 23) % 24].weight;
        let next = bins[(i + 1) % 24].weight;
        scores[i] = bins[i].weight + 0.35 * (prev + next);
    }

    let is_chromatic = chroma_count >= 3
        && total_chroma_weight > 0.0
        && (chroma_count as f64 / all_count as f64) >= 0.015;

    if !is_chromatic {
        // Grayscale / monochrome neutral cover art
        let avg_r = (all_r / all_count as f64) as f32;
        let avg_g = (all_g / all_count as f64) as f32;
        let avg_b = (all_b / all_count as f64) as f32;
        let (h, s, v) = rgb_to_hsv(avg_r, avg_g, avg_b);
        let p0 = hsv_to_rgb(h, s.min(0.18), (v * 0.72).clamp(0.24, 0.54));
        let p1 = hsv_to_rgb(
            (h + 25.0).rem_euclid(360.0),
            (s + 0.06).min(0.22),
            (v * 0.88).clamp(0.32, 0.64),
        );
        let p2 = hsv_to_rgb(h, s.min(0.16), (v * 0.30).clamp(0.09, 0.18));
        return [p0, p1, p2];
    }

    // 1. Primary vibrant dominant hue peak
    let mut primary_bin = 0usize;
    for i in 1..24 {
        if scores[i] > scores[primary_bin] {
            primary_bin = i;
        }
    }
    let primary_score = scores[primary_bin].max(1e-6);
    let (pr, pg, pb) = bin_cluster_rgb(&bins, primary_bin, None);
    let (ph, ps, pv) = rgb_to_hsv(pr, pg, pb);
    let primary = hsv_to_rgb(ph, ps.clamp(0.28, 0.92), pv.clamp(0.34, 0.76));

    // 2. Secondary genuinely distinct vibrant hue/accent
    // Prefer hue separation >= 45 deg (3 bins) with >= 5% of primary peak weight;
    // fall back to >= 30 deg (2 bins) with >= 10% weight before synthesizing an analogous accent.
    let mut secondary_bin: Option<usize> = None;
    let mut best_sec_score = 0.0f64;
    for i in 0..24 {
        if circular_bin_distance(i, primary_bin, 24) >= 3
            && bins[i].count >= 2
            && scores[i] >= primary_score * 0.05
            && scores[i] > best_sec_score
        {
            best_sec_score = scores[i];
            secondary_bin = Some(i);
        }
    }
    if secondary_bin.is_none() {
        for i in 0..24 {
            if circular_bin_distance(i, primary_bin, 24) >= 2
                && bins[i].count >= 2
                && scores[i] >= primary_score * 0.10
                && scores[i] > best_sec_score
            {
                best_sec_score = scores[i];
                secondary_bin = Some(i);
            }
        }
    }

    let secondary = if let Some(sec_idx) = secondary_bin {
        let (sr, sg, sb) = bin_cluster_rgb(&bins, sec_idx, Some(primary_bin));
        let (sh, ss, sv) = rgb_to_hsv(sr, sg, sb);
        hsv_to_rgb(sh, ss.clamp(0.32, 0.95), sv.clamp(0.36, 0.82))
    } else {
        // Single-hue cover art: derive a harmonious shifted vibrant accent
        let alt_h = (ph + 38.0).rem_euclid(360.0);
        let alt_s = (ps * 0.92).clamp(0.30, 0.88);
        let alt_v = (pv * 1.12).clamp(0.38, 0.80);
        hsv_to_rgb(alt_h, alt_s, alt_v)
    };

    // 3. Tertiary deep atmospheric shadow color anchored to the artwork's shadows & primary hue
    let shadow = if dark_w > 0.0 {
        let dr = (dark_r / dark_w) as f32;
        let dg = (dark_g / dark_w) as f32;
        let db = (dark_b / dark_w) as f32;
        let (dh, ds, dv) = rgb_to_hsv(dr, dg, db);
        let shadow_h = if ds >= 0.16 { dh } else { ph };
        let shadow_s = ds.max(ps * 0.55).clamp(0.24, 0.72);
        let shadow_v = (dv * 0.65).clamp(0.10, 0.22);
        hsv_to_rgb(shadow_h, shadow_s, shadow_v)
    } else {
        let shadow_h = (ph - 18.0).rem_euclid(360.0);
        hsv_to_rgb(shadow_h, (ps * 0.68).clamp(0.26, 0.72), 0.15)
    };

    [primary, secondary, shadow]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_fallback_chain_for_t500x500_includes_t300_large_and_original() {
        let cands = artwork_fallback_candidates(
            "https://i1.sndcdn.com/artworks-abc123-t500x500.jpg",
        );
        assert_eq!(
            cands,
            vec![
                "https://i1.sndcdn.com/artworks-abc123-t500x500.jpg",
                "https://i1.sndcdn.com/artworks-abc123-t300x300.jpg",
                "https://i1.sndcdn.com/artworks-abc123-large.jpg",
                "https://i1.sndcdn.com/artworks-abc123-original.jpg",
            ]
        );
    }

    #[test]
    fn artwork_fallback_chain_for_calculated_or_plain_url_is_single_unique_entry() {
        let url = "https://i1.sndcdn.com/artworks-calculated-mosaic.png";
        let cands = artwork_fallback_candidates(url);
        assert_eq!(cands, vec![url]);
    }

    #[test]
    fn failed_attempts_backoff_increases_and_allows_retry_after_window() {
        let t0 = Instant::now();
        let a1 = FailedAttempt::next(None, t0);
        assert_eq!(a1.attempts, 1);
        assert!(!a1.can_retry(t0 + Duration::from_secs(1)));
        assert!(a1.can_retry(t0 + Duration::from_secs(4)));

        let a2 = FailedAttempt::next(Some(a1), t0);
        assert_eq!(a2.attempts, 2);
        assert!(!a2.can_retry(t0 + Duration::from_secs(5)));
        assert!(a2.can_retry(t0 + Duration::from_secs(11)));

        let a4 = FailedAttempt::next(Some(FailedAttempt::next(Some(a2), t0)), t0);
        assert_eq!(a4.attempts, 4);
        assert_eq!(retry_backoff_for_attempt(a4.attempts), Duration::from_secs(90));
    }

    fn circular_hue_dist(h1: f32, h2: f32) -> f32 {
        let d = (h1 - h2).abs().rem_euclid(360.0);
        d.min(360.0 - d)
    }

    #[test]
    fn palette_extracts_distinct_vibrant_colors_for_purple_and_cyan_artwork() {
        // 65% vibrant purple (#8C2BFF), 25% vibrant cyan (#00D8E8), 10% deep indigo shadow (#140C28)
        let mut rgba = Vec::with_capacity(1000 * 4);
        for i in 0..1000 {
            let px = if i < 650 {
                [140u8, 43, 255, 255]
            } else if i < 900 {
                [0u8, 216, 232, 255]
            } else {
                [20u8, 12, 40, 255]
            };
            rgba.extend_from_slice(&px);
        }

        let palette = compute_palette_colors(&rgba);
        let (h0, s0, v0) = rgb_to_hsv(palette[0].r, palette[0].g, palette[0].b);
        let (h1, s1, v1) = rgb_to_hsv(palette[1].r, palette[1].g, palette[1].b);
        let (_h2, _s2, v2) = rgb_to_hsv(palette[2].r, palette[2].g, palette[2].b);

        assert!(s0 > 0.5 && v0 > 0.3, "primary should be vibrant purple: {:?}", palette[0]);
        assert!(s1 > 0.5 && v1 > 0.3, "secondary should be vibrant cyan: {:?}", palette[1]);
        assert!(
            circular_hue_dist(h0, h1) >= 60.0,
            "primary (h={h0}) and secondary (h={h1}) must be genuinely distinct hues"
        );
        assert!(
            v2 <= 0.25,
            "tertiary must be a deep atmospheric shadow, got v={v2}"
        );
    }

    #[test]
    fn palette_extracts_distinct_vibrant_colors_for_red_and_gold_artwork() {
        // 70% crimson red (#E62222), 30% rich gold (#F5B81A)
        let mut rgba = Vec::with_capacity(1000 * 4);
        for i in 0..1000 {
            let px = if i < 700 {
                [230u8, 34, 34, 255]
            } else {
                [245u8, 184, 26, 255]
            };
            rgba.extend_from_slice(&px);
        }

        let palette = compute_palette_colors(&rgba);
        let (h0, s0, _) = rgb_to_hsv(palette[0].r, palette[0].g, palette[0].b);
        let (h1, s1, _) = rgb_to_hsv(palette[1].r, palette[1].g, palette[1].b);
        let (_, _, v2) = rgb_to_hsv(palette[2].r, palette[2].g, palette[2].b);

        assert!(s0 > 0.5 && s1 > 0.5);
        assert!(
            circular_hue_dist(h0, h1) >= 35.0,
            "red (h={h0}) and gold (h={h1}) should extract two distinct hues"
        );
        assert!(v2 <= 0.25);
    }

    #[test]
    fn palette_handles_grayscale_and_empty_images_gracefully() {
        let empty = compute_palette_colors(&[]);
        for c in empty {
            assert!(c.r.is_finite() && c.g.is_finite() && c.b.is_finite());
        }

        let mut gray = Vec::with_capacity(400 * 4);
        for _ in 0..400 {
            gray.extend_from_slice(&[128u8, 128, 128, 255]);
        }
        let palette = compute_palette_colors(&gray);
        let (_, _, v2) = rgb_to_hsv(palette[2].r, palette[2].g, palette[2].b);
        assert!(v2 <= 0.25);
    }
}
