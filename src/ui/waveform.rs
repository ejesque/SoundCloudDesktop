use crate::config::WaveformStyle;
use crate::i18n::format_duration_secs;
use crate::models::{Comment, WaveformData};
use crate::ui::theme::{SC_ORANGE, SC_ORANGE_HOVER, SoundCloudPalette, rgba8, style_small};
use rust_glass::prelude::*;

pub struct WaveformResponse {
    pub seek_fraction: Option<f64>,
}

const MAX_WAVE_BARS: usize = 420;

#[derive(Clone, Copy)]
struct WaveformAnimState {
    track_id: u64,
    progress: f32,
    seek_target: f32,
    seek_hold_until: f64,
    bar_count: usize,
    bar_fills: [f32; MAX_WAVE_BARS],
    initialized: bool,
}

impl Default for WaveformAnimState {
    fn default() -> Self {
        Self {
            track_id: 0,
            progress: 0.0,
            seek_target: 0.0,
            seek_hold_until: 0.0,
            bar_count: 0,
            bar_fills: [0.0; MAX_WAVE_BARS],
            initialized: false,
        }
    }
}

/// Computes target orange fill (`0.0..=1.0`) for a waveform bar centered at `bar_center_x`
/// against a continuous pixel playhead `play_x`, sweeping smoothly over `fade_span` pixels
/// (zero height stretching, pure silky opacity fill).
#[inline]
pub(crate) fn bar_fill_opacity(bar_center_x: f32, play_x: f32, fade_span: f32) -> f32 {
    let half = (fade_span * 0.5).max(0.5);
    let raw = ((play_x - (bar_center_x - half)) / (half * 2.0)).clamp(0.0, 1.0);
    // Smoothstep S-curve for buttery opacity transition
    raw * raw * (3.0 - 2.0 * raw)
}

/// Advances a single bar's displayed fill opacity smoothly toward `target` using
/// frame-rate-independent exponential easing so every bar visibly fades in/out
/// instead of snapping abruptly on normal playback or seek jumps.
#[inline]
pub(crate) fn step_bar_fill(current: f32, target: f32, dt: f32) -> f32 {
    let dt = dt.clamp(0.0, 0.05);
    if dt <= 0.0 {
        return current;
    }
    // ~0.65s smooth bloom on fill-in, ~0.40s smooth fade on rewind/seek-back
    let rate = if target >= current { 4.2 } else { 7.5 };
    let k = 1.0 - (-rate * dt).exp();
    let next = current + (target - current) * k;
    if (target - next).abs() < 0.0015 {
        target
    } else {
        next.clamp(0.0, 1.0)
    }
}

fn resample_bar_fills(src: &[f32; MAX_WAVE_BARS], old_n: usize, new_n: usize) -> [f32; MAX_WAVE_BARS] {
    let mut dst = [0.0f32; MAX_WAVE_BARS];
    if old_n == 0 || new_n == 0 {
        return dst;
    }
    let old_max = (old_n - 1).max(1) as f32;
    let new_max = (new_n - 1).max(1) as f32;
    for (i, slot) in dst.iter_mut().take(new_n).enumerate() {
        let pos = (i as f32 / new_max) * old_max;
        let lo = (pos.floor() as usize).min(old_n - 1);
        let hi = (lo + 1).min(old_n - 1);
        let frac = pos - lo as f32;
        *slot = src[lo] + (src[hi] - src[lo]) * frac;
    }
    dst
}

/// High-FPS GPU-painted SoundCloud interactive waveform using `rust_glass::Painter`:
/// mirrored reflection, static true-amplitude bars (no beat stretching), silky opacity
/// fill across the continuous playhead, smooth hover seek hairline, and timed comment dots.
#[allow(clippy::too_many_arguments)]
pub fn show_waveform(
    ui: &mut Ui,
    track_id: u64,
    waveform: Option<&WaveformData>,
    progress: f64,
    duration_secs: f64,
    is_active_track: bool,
    is_playing: bool,
    _audio_level: f32,
    height: f32,
    style: WaveformStyle,
    pal: &SoundCloudPalette,
    comments: &[Comment],
    on_dark_hero: bool,
) -> WaveformResponse {
    let desired_w = ui.available_width().max(120.0);
    let response = ui.allocate_response(vec2(desired_w, height), Sense::Drag);
    let r = response.rect;

    if response.hovered || response.held {
        ui.ctx.set_cursor_pointer();
    }

    let mut seek_fraction = None;
    let hover_pos = if response.hovered || response.held {
        response.pointer
    } else {
        None
    };
    let hover_frac = hover_pos
        .map(|p| ((p.x - r.min.x) / r.width().max(1.0)).clamp(0.0, 1.0) as f64);

    if response.pressed || (response.held && response.delta.x.abs() > 0.01) || response.clicked {
        if let Some(pos) = response.pointer {
            let frac = ((pos.x - r.min.x) / r.width().max(1.0)).clamp(0.0, 1.0) as f64;
            seek_fraction = Some(frac);
        }
    }

    // Smooth hover fade + continuous frame-delta interpolated playhead
    let hover_alpha = ui.ctx.animate_bool(
        response.id.with("wf_hov"),
        hover_frac.is_some(),
        Tuning::SNAP,
    );

    let bar_w = 2.4f32;
    let gap = 1.4f32;
    let step = bar_w + gap;
    let bar_count = ((r.width() / step).floor() as usize).clamp(24, MAX_WAVE_BARS);
    let fade_span = (step * 4.5).max(16.0);

    let now = ui.ctx.time;
    let dt = ui.ctx.dt.clamp(0.0, 0.05);
    let reported_progress = if is_active_track {
        progress.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    // Stable animation ID: track hero is unique per track so conditional banners above never
    // reset fills, while stream cards keep per-slot IDs in case a track appears twice in Feed.
    let anim_id = if on_dark_hero {
        Id::new(("sc_wf_hero_anim", track_id))
    } else {
        response.id.with(("sc_wf_card_anim", track_id))
    };
    let mut st: WaveformAnimState = ui.ctx.get(anim_id);

    let mut needs_anim_repaint = false;
    let active_progress: f64 = if is_active_track {
        if !st.initialized || st.track_id != track_id {
            // First frame for this track: initialize playhead and bar fills cleanly in place.
            let init_p = seek_fraction
                .map(|f| f.clamp(0.0, 1.0) as f32)
                .unwrap_or(reported_progress);
            st.track_id = track_id;
            st.progress = init_p;
            st.seek_target = init_p;
            st.seek_hold_until = if seek_fraction.is_some() { now + 0.24 } else { 0.0 };
            st.bar_count = bar_count;
            st.initialized = true;
            let init_play_x = r.min.x + init_p * r.width();
            for i in 0..bar_count {
                let cx = r.min.x + i as f32 * step + bar_w * 0.5;
                st.bar_fills[i] = if init_p > 0.0001 {
                    bar_fill_opacity(cx, init_play_x, fade_span)
                } else {
                    0.0
                };
            }
        } else {
            if st.bar_count != bar_count {
                st.bar_fills = resample_bar_fills(&st.bar_fills, st.bar_count, bar_count);
                st.bar_count = bar_count;
            }

            if let Some(sf) = seek_fraction {
                st.seek_target = sf.clamp(0.0, 1.0) as f32;
                st.seek_hold_until = now + 0.24;
            }

            let target_p = if now < st.seek_hold_until {
                st.seek_target
            } else {
                reported_progress
            };

            let diff = target_p - st.progress;
            if now < st.seek_hold_until || diff.abs() > 0.025 {
                // Smooth playhead glide on seek (never teleports or snaps back while audio seeks)
                let k = 1.0 - (-16.0 * dt).exp();
                st.progress = (st.progress + diff * k).clamp(0.0, 1.0);
                if (target_p - st.progress).abs() < 0.0005 {
                    st.progress = target_p;
                } else {
                    needs_anim_repaint = true;
                }
            } else if is_playing {
                // Silky continuous sub-pixel advance at native refresh rate, gently phase-locked
                // to the audio thread so there is zero buffer-chunk stepping or drift.
                if duration_secs > 0.25 {
                    st.progress += dt / (duration_secs as f32);
                }
                let k = 1.0 - (-10.0 * dt).exp();
                st.progress = (st.progress + (target_p - st.progress) * k).clamp(0.0, 1.0);
            } else {
                let k = 1.0 - (-14.0 * dt).exp();
                st.progress = (st.progress + diff * k).clamp(0.0, 1.0);
                if (target_p - st.progress).abs() > 0.0005 {
                    needs_anim_repaint = true;
                }
            }
        }
        st.progress as f64
    } else {
        if st.initialized && st.track_id == track_id {
            if st.bar_count != bar_count {
                st.bar_fills = resample_bar_fills(&st.bar_fills, st.bar_count, bar_count);
                st.bar_count = bar_count;
            }
            for i in 0..bar_count {
                if st.bar_fills[i] > 0.001 {
                    st.bar_fills[i] = step_bar_fill(st.bar_fills[i], 0.0, dt);
                    if st.bar_fills[i] > 0.001 {
                        needs_anim_repaint = true;
                    }
                }
            }
        }
        0.0
    };

    // Update each bar's animated fill opacity smoothly toward the playhead target.
    let play_x = r.min.x + (active_progress as f32) * r.width();
    if is_active_track && st.initialized {
        for i in 0..bar_count {
            let cx = r.min.x + i as f32 * step + bar_w * 0.5;
            let target_fill = if active_progress > 0.0001 {
                bar_fill_opacity(cx, play_x, fade_span)
            } else {
                0.0
            };
            let next_fill = step_bar_fill(st.bar_fills[i], target_fill, dt);
            if (target_fill - next_fill).abs() > 0.002 {
                needs_anim_repaint = true;
            }
            st.bar_fills[i] = next_fill;
        }
    }

    ui.ctx.set(anim_id, st);
    if needs_anim_repaint && ui.ctx.is_window_focused() {
        ui.ctx.request_repaint();
    }

    if !r.intersects(&ui.clip) {
        return WaveformResponse { seek_fraction };
    }

    let split_ratio = match style {
        WaveformStyle::Mirrored => 0.72,
        WaveformStyle::ClassicBars => 0.96,
    };
    let baseline_y = r.min.y + r.height() * split_ratio;
    let max_top_h = (baseline_y - r.min.y - 2.0).max(4.0);
    let max_bot_h = (r.max.y - baseline_y - 2.0).max(2.0);

    let unplayed_col = if on_dark_hero {
        rgba8(240, 240, 244, 195)
    } else {
        pal.wave_unplayed
    };
    let unplayed_reflect = if on_dark_hero {
        rgba8(195, 195, 205, 90)
    } else {
        pal.wave_unplayed_reflect
    };
    let hover_preview_top = Color::rgb(1.0, 148.0 / 255.0, 86.0 / 255.0);
    let hover_preview_bot = Color::rgb(180.0 / 255.0, 96.0 / 255.0, 52.0 / 255.0);

    let samples = waveform
        .map(|w| w.samples.as_slice())
        .filter(|s| !s.is_empty());
    let max_sample = samples
        .map(|s| s.iter().copied().max().unwrap_or(140).max(1) as f32)
        .unwrap_or(140.0);

    // Pre-layout hover tooltip text before borrowing painter mutably
    let hover_time_label = hover_frac
        .filter(|_| duration_secs > 0.5)
        .map(|hf| format_duration_secs(hf * duration_secs));
    let hover_time_layout = hover_time_label
        .as_deref()
        .map(|s| ui.layout_text(s, &style_small()));

    let mut hovered_comment: Option<(f32, String)> = None;
    if !comments.is_empty() && duration_secs > 1.0 {
        for c in comments.iter().take(48) {
            let Some(ts_ms) = c.timestamp else {
                continue;
            };
            let c_frac = ((ts_ms as f64 / 1000.0) / duration_secs).clamp(0.0, 1.0) as f32;
            let cx = r.min.x + c_frac * r.width();
            let is_hov = hover_pos
                .map(|p| (p.x - cx).abs() < 7.0 && (p.y - baseline_y).abs() < 18.0)
                .unwrap_or(false);
            if is_hov {
                let author = c
                    .user
                    .as_ref()
                    .map(|u| u.display_name())
                    .unwrap_or("User");
                let body_short: String = c.body.chars().take(48).collect();
                hovered_comment = Some((cx, format!("{author}: {body_short}")));
                break;
            }
        }
    }
    let hovered_comment_layout = hovered_comment
        .as_ref()
        .map(|(cx, label)| (*cx, ui.layout_text(label, &style_small())));

    let mut painter = ui.painter();
    let hover_x = hover_frac.map(|hf| r.min.x + (hf as f32) * r.width());

    for i in 0..bar_count {
        let frac = i as f64 / bar_count as f64;
        let x = r.min.x + i as f32 * step;
        let bar_end = x + bar_w;
        let bar_center_x = x + bar_w * 0.5;

        let norm = if let Some(s) = samples {
            let s_idx = ((frac * s.len() as f64) as usize).min(s.len() - 1);
            (s[s_idx] as f32 / max_sample).clamp(0.08, 1.0)
        } else {
            deterministic_wave_height(track_id, i, bar_count)
        };

        let top_h = (norm * max_top_h).max(2.0);
        let bot_h = (norm * max_bot_h * 0.80).max(1.5);
        let top_rect = Rect {
            min: vec2(x, baseline_y - top_h),
            max: vec2(bar_end, baseline_y - 0.6),
        };
        let bot_rect = Rect {
            min: vec2(x, baseline_y + 1.2),
            max: vec2(bar_end, baseline_y + 1.2 + bot_h),
        };

        let fill_t = if st.initialized {
            st.bar_fills[i].clamp(0.0, 1.0)
        } else {
            0.0
        };

        let in_fwd_hover = hover_x
            .map(|hx| hx >= play_x && bar_center_x >= play_x && bar_center_x <= hx)
            .unwrap_or(false);
        let in_back_hover = hover_x
            .map(|hx| hx < play_x && bar_center_x >= hx && bar_center_x <= play_x)
            .unwrap_or(false);

        let base_top = if in_fwd_hover {
            unplayed_col.lerp(hover_preview_top, hover_alpha)
        } else {
            unplayed_col
        };
        let played_top = if in_back_hover {
            SC_ORANGE.lerp(SC_ORANGE_HOVER, hover_alpha)
        } else {
            SC_ORANGE
        };
        let base_bot = if in_fwd_hover {
            unplayed_reflect.lerp(hover_preview_bot, hover_alpha)
        } else {
            unplayed_reflect
        };

        // Single-pass perceptual interpolation (no double-draw alpha kink, zero height stretch)
        let col_top = if fill_t >= 0.999 {
            played_top
        } else if fill_t <= 0.001 {
            base_top
        } else {
            base_top.lerp(played_top, fill_t)
        };
        painter.fill(top_rect, Corner::Radius(1.0), col_top);

        if style == WaveformStyle::Mirrored {
            let col_bot = if fill_t >= 0.999 {
                pal.wave_played_reflect
            } else if fill_t <= 0.001 {
                base_bot
            } else {
                base_bot.lerp(pal.wave_played_reflect, fill_t)
            };
            painter.fill(bot_rect, Corner::Radius(1.0), col_bot);
        }
    }

    // Subtle timed comment markers along baseline
    if !comments.is_empty() && duration_secs > 1.0 {
        for c in comments.iter().take(48) {
            let Some(ts_ms) = c.timestamp else {
                continue;
            };
            let c_frac = ((ts_ms as f64 / 1000.0) / duration_secs).clamp(0.0, 1.0) as f32;
            let cx = r.min.x + c_frac * r.width();
            let is_hov = hovered_comment_layout
                .as_ref()
                .map(|(hcx, _)| (hcx - cx).abs() < 1.0)
                .unwrap_or(false);
            let dot_r = if is_hov { 4.2 } else { 3.0 };
            let dot_col = if is_hov {
                SC_ORANGE
            } else {
                rgba8(240, 240, 244, 185)
            };
            let dot_rect =
                Rect::from_center_size(vec2(cx, baseline_y + 6.0), Vec2::splat(dot_r * 2.0));
            painter.fill(dot_rect, Corner::Capsule, dot_col);
        }
    }

    // Smooth hover seek hairline + crisp smoked glass 13px timestamp readout
    if let (Some(hf), Some(layout)) = (hover_frac, hover_time_layout) {
        if hover_alpha > 0.01 {
            let hx = r.min.x + (hf as f32) * r.width();
            painter.line(
                vec2(hx, r.min.y),
                vec2(hx, r.max.y),
                1.2,
                SC_ORANGE.alpha(0.85 * hover_alpha),
            );
            let tip_w = (layout.size.x + 14.0).max(48.0);
            let tip_x = hx.clamp(r.min.x + tip_w * 0.5, r.max.x - tip_w * 0.5);
            let tip_rect = Rect::from_center_size(
                vec2(tip_x, r.min.y + 12.0 - (1.0 - hover_alpha) * 3.0),
                vec2(tip_w, 22.0),
            );
            painter.fill(tip_rect, Corner::Capsule, rgba8(6, 6, 10, 236).fade(hover_alpha));
            painter.stroke(
                tip_rect,
                Corner::Capsule,
                1.0,
                rgba8(255, 255, 255, 32).fade(hover_alpha),
            );
            painter.text_centered(tip_rect, &layout, Color::WHITE.fade(hover_alpha), 1.0);
        }
    }

    // Timed comment hover tooltip
    if let Some((cx, layout)) = hovered_comment_layout {
        let tip_w = (layout.size.x + 18.0).clamp(110.0, 360.0);
        let tip_x = cx.clamp(r.min.x + tip_w * 0.5, r.max.x - tip_w * 0.5);
        let tip_rect = Rect::from_center_size(vec2(tip_x, r.min.y + 38.0), vec2(tip_w, 24.0));
        painter.fill(tip_rect, Corner::Capsule, rgba8(6, 6, 10, 242));
        painter.stroke(tip_rect, Corner::Capsule, 1.0, rgba8(255, 255, 255, 30));
        painter.text_centered(tip_rect, &layout, Color::WHITE, 1.0);
    }

    WaveformResponse { seek_fraction }
}

fn deterministic_wave_height(track_id: u64, idx: usize, total: usize) -> f32 {
    let x = idx as f32 / total.max(1) as f32;
    let env = if x < 0.08 {
        0.25 + (x / 0.08) * 0.45
    } else if x > 0.90 {
        0.25 + ((1.0 - x) / 0.10) * 0.55
    } else {
        0.58 + 0.25 * (x * std::f32::consts::PI * 3.0).sin().abs()
    };

    let seed = track_id
        .wrapping_mul(6364136223846793005)
        .wrapping_add((idx as u64).wrapping_mul(1442695040888963407));
    let h = ((seed >> 33) ^ seed).wrapping_mul(0xff51afd7ed558ccd);
    let rand01 = ((h >> 40) as f32) / (u32::MAX as f32 / 256.0);
    let jitter = (rand01.fract().abs()) * 0.45 + 0.55;
    (env * jitter).clamp(0.14, 0.98)
}

#[cfg(test)]
mod tests {
    use super::{MAX_WAVE_BARS, bar_fill_opacity, resample_bar_fills, step_bar_fill};

    #[test]
    fn bar_fill_opacity_glides_smoothly_across_playhead() {
        assert_eq!(bar_fill_opacity(10.0, 30.0, 10.0), 1.0);
        assert_eq!(bar_fill_opacity(30.0, 10.0, 10.0), 0.0);
        let mid = bar_fill_opacity(20.0, 20.0, 10.0);
        assert!((mid - 0.5).abs() < 1e-4, "expected 0.5 at playhead center, got {mid}");
        let left_edge = bar_fill_opacity(17.5, 20.0, 10.0);
        let right_edge = bar_fill_opacity(22.5, 20.0, 10.0);
        assert!(left_edge > 0.5 && left_edge < 1.0);
        assert!(right_edge > 0.0 && right_edge < 0.5);
    }

    #[test]
    fn step_bar_fill_animates_gradually_instead_of_snapping() {
        let mut fill = 0.0f32;
        let dt = 1.0 / 60.0;
        for _ in 0..10 {
            let prev = fill;
            fill = step_bar_fill(fill, 1.0, dt);
            assert!(fill > prev && fill < 0.9, "frame fill should rise smoothly, got {fill}");
        }
        // After ~1.5s it should converge cleanly to 1.0
        for _ in 0..90 {
            fill = step_bar_fill(fill, 1.0, dt);
        }
        assert!((fill - 1.0).abs() < 0.01);

        // Resampling preserves gradient across window resize
        let mut src = [0.0f32; MAX_WAVE_BARS];
        for i in 0..100 {
            src[i] = i as f32 / 99.0;
        }
        let dst = resample_bar_fills(&src, 100, 200);
        assert!((dst[0] - 0.0).abs() < 1e-3);
        assert!((dst[100] - 0.5).abs() < 0.02);
        assert!((dst[199] - 1.0).abs() < 1e-3);
    }
}
