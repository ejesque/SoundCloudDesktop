use crate::config::WaveformStyle;
use crate::i18n::format_duration_secs;
use crate::models::{Comment, WaveformData};
use crate::ui::theme::{SC_ORANGE, SC_ORANGE_HOVER, SoundCloudPalette, rgba8, style_small};
use rust_glass::prelude::*;

pub struct WaveformResponse {
    pub seek_fraction: Option<f64>,
}

#[derive(Clone, Copy, Default)]
struct PlayheadSmooth {
    track_id: u64,
    progress: f32,
}

/// Computes smooth orange fill opacity (`0.0..=1.0`) for a waveform bar centered at `bar_center_x`
/// against a continuous pixel playhead `play_x`, gliding smoothly over `fade_span` pixels
/// (zero height stretching, pure silky opacity fill).
#[inline]
pub(crate) fn bar_fill_opacity(bar_center_x: f32, play_x: f32, fade_span: f32) -> f32 {
    let half = (fade_span * 0.5).max(0.5);
    let raw = ((play_x - (bar_center_x - half)) / (half * 2.0)).clamp(0.0, 1.0);
    // Smoothstep S-curve for buttery opacity transition
    raw * raw * (3.0 - 2.0 * raw)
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

    let target_progress = if is_active_track {
        seek_fraction.unwrap_or(progress).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let smooth_prog_id = response.id.with(("wf_prog_smooth", track_id));
    let active_progress = if is_active_track {
        let mut st: PlayheadSmooth = ui.ctx.get(smooth_prog_id);
        let jump = (target_progress - st.progress).abs();
        if st.track_id != track_id || seek_fraction.is_some() || !is_playing || jump > 0.035 {
            st.track_id = track_id;
            st.progress = target_progress;
        } else {
            // Advance smoothly by frame delta between audio ticks, then gently lock onto
            // reported audio progress so the playhead glides pixel-by-pixel with zero lag.
            let dt = ui.ctx.dt.clamp(0.0, 0.05);
            if duration_secs > 0.25 {
                st.progress += dt / (duration_secs as f32);
            }
            let k = 1.0 - (-18.0 * dt).exp();
            st.progress = (st.progress + (target_progress - st.progress) * k).clamp(0.0, 1.0);
        }
        ui.ctx.set(smooth_prog_id, st);
        st.progress as f64
    } else {
        0.0
    };

    if !r.intersects(&ui.clip) {
        return WaveformResponse { seek_fraction };
    }

    let bar_w = 2.4f32;
    let gap = 1.4f32;
    let step = bar_w + gap;
    let bar_count = ((r.width() / step).floor() as usize).clamp(24, 420);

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
    let play_x = r.min.x + (active_progress as f32) * r.width();
    let hover_x = hover_frac.map(|hf| r.min.x + (hf as f32) * r.width());

    let fade_span = (step * 2.6).max(6.0);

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

        let fill_t = if is_active_track && active_progress > 0.0001 {
            bar_fill_opacity(bar_center_x, play_x, fade_span)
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

        if fill_t >= 0.999 {
            painter.fill(top_rect, Corner::Radius(1.0), played_top);
            if style == WaveformStyle::Mirrored {
                painter.fill(bot_rect, Corner::Radius(1.0), pal.wave_played_reflect);
            }
        } else if fill_t <= 0.001 {
            painter.fill(top_rect, Corner::Radius(1.0), base_top);
            if style == WaveformStyle::Mirrored {
                let base_bot = if in_fwd_hover {
                    unplayed_reflect.lerp(hover_preview_bot, hover_alpha)
                } else {
                    unplayed_reflect
                };
                painter.fill(bot_rect, Corner::Radius(1.0), base_bot);
            }
        } else {
            // Smooth opacity overlay fade as playhead passes through this bar
            painter.fill(top_rect, Corner::Radius(1.0), base_top);
            painter.fill(top_rect, Corner::Radius(1.0), played_top.alpha(fill_t));
            if style == WaveformStyle::Mirrored {
                let base_bot = if in_fwd_hover {
                    unplayed_reflect.lerp(hover_preview_bot, hover_alpha)
                } else {
                    unplayed_reflect
                };
                painter.fill(bot_rect, Corner::Radius(1.0), base_bot);
                painter.fill(
                    bot_rect,
                    Corner::Radius(1.0),
                    pal.wave_played_reflect.alpha(fill_t),
                );
            }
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
    use super::bar_fill_opacity;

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
}
