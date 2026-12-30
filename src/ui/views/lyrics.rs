use crate::assets::{Assets, FULL_UV, Icon as AppIcon};
use crate::audio::output::SPECTRUM_BANDS;
use crate::config::TheaterTheme;
use crate::i18n::I18n;
use crate::image_cache::ImageCache;
use crate::lyrics::{LyricLine, LyricWord, LyricsLoadState, TrackLyrics};
use crate::models::Track;
use crate::ui::actions::AppAction;
use crate::ui::components::{clickable_text, icon_button_png, paint_artwork, static_text};
use crate::ui::theme::{
    BAR_SIDE_MARGIN, NAVBAR_HEIGHT, NAVBAR_TOP_MARGIN, PLAYER_BAR_BOTTOM_MARGIN, PLAYER_BAR_HEIGHT,
    SC_ORANGE, SC_ORANGE_HOVER, SoundCloudPalette, floating_bar_material, hairline_divider, rgba8,
    style_body, style_body_bold, style_heading, style_small_bold,
};
use rust_glass::Painter;
use rust_glass::prelude::*;
use rust_glass::text::{TextAlign, Weight};
use rust_glass::widgets::press::PressEffect;

/// Persistent UI animation, smooth scroll, vinyl rotation, and frequency-spectrum state for Theater Mode.
pub struct LyricsViewState {
    pub scroll_y: f32,
    pub manual_scroll_target: f32,
    pub scroll_spring: Spring,
    pub plain_scroll_y: f32,
    pub plain_scroll_target: f32,
    pub plain_scroll_spring: Spring,
    pub split_spring: Spring,
    pub settings_spring: Spring,
    pub vinyl_slide_spring: Spring,
    pub vinyl_angle: f32,
    pub manual_scroll_until: f64,
    pub last_track_id: Option<u64>,
    pub smoothed_spectrum: [f32; SPECTRUM_BANDS],
}

impl Default for LyricsViewState {
    fn default() -> Self {
        Self {
            scroll_y: 0.0,
            manual_scroll_target: 0.0,
            scroll_spring: Spring::new(0.0),
            plain_scroll_y: 0.0,
            plain_scroll_target: 0.0,
            plain_scroll_spring: Spring::new(0.0),
            split_spring: Spring::new(0.0),
            settings_spring: Spring::new(0.0),
            vinyl_slide_spring: Spring::new(0.0),
            vinyl_angle: 0.0,
            manual_scroll_until: 0.0,
            last_track_id: None,
            smoothed_spectrum: [0.0; SPECTRUM_BANDS],
        }
    }
}

impl LyricsViewState {
    pub fn reset_for_track(&mut self, track_id: Option<u64>) {
        if self.last_track_id != track_id {
            self.last_track_id = track_id;
            self.scroll_y = 0.0;
            self.manual_scroll_target = 0.0;
            self.scroll_spring = Spring::new(0.0);
            self.plain_scroll_y = 0.0;
            self.plain_scroll_target = 0.0;
            self.plain_scroll_spring = Spring::new(0.0);
            self.manual_scroll_until = 0.0;
        }
    }

    fn update_spectrum(&mut self, raw: &[f32; SPECTRUM_BANDS], is_playing: bool, dt: f32) {
        let dt = dt.clamp(0.001, 0.08);
        let attack = 1.0 - (-dt * 26.0).exp();
        let release = 1.0 - (-dt * 8.2).exp();
        for i in 0..SPECTRUM_BANDS {
            let target = if is_playing {
                raw[i].clamp(0.0, 1.0)
            } else {
                0.0
            };
            let cur = self.smoothed_spectrum[i];
            let k = if target > cur { attack } else { release };
            let next = cur + (target - cur) * k;
            self.smoothed_spectrum[i] = if next < 0.002 { 0.0 } else { next };
        }
    }
}

/// Dynamic cover-art-derived color tokens shared across EVERY Theater Mode layout theme.
/// Every theme keeps the active track's cover-art color identity while transforming the entire
/// stage geometry, artwork presentation, visualizer architecture, and lyric typography.
#[derive(Clone, Copy)]
struct CoverColors {
    bg_base: Color,
    orb_a: Color,
    orb_b: Color,
    orb_c: Color,
    lyric_accent: Color,
    lyric_aura: Color,
    spec_a: Color,
    spec_b: Color,
    cover_rim: Color,
    artist_col: Color,
}

fn derive_cover_colors(active_palette: Option<[Color; 3]>, is_dark_app: bool) -> CoverColors {
    let bg_base = if is_dark_app {
        rgba8(3, 3, 6, 248)
    } else {
        rgba8(10, 10, 16, 244)
    };

    let Some(pal) = active_palette else {
        let silver = rgba8(240, 242, 252, 255);
        let cool = rgba8(168, 178, 212, 255);
        return CoverColors {
            bg_base,
            orb_a: rgba8(96, 108, 152, 255),
            orb_b: rgba8(72, 62, 124, 255),
            orb_c: rgba8(56, 78, 126, 255),
            lyric_accent: silver,
            lyric_aura: cool,
            spec_a: cool,
            spec_b: silver,
            cover_rim: Color::white(0.14),
            artist_col: rgba8(204, 204, 222, 224),
        };
    };

    let c0 = pal[0];
    let c1 = pal[1];
    let c2 = pal[2];

    let max0 = c0.r.max(c0.g).max(c0.b);
    let min0 = c0.r.min(c0.g).min(c0.b);
    let sat0 = if max0 > 1e-4 { (max0 - min0) / max0 } else { 0.0 };

    if sat0 < 0.14 {
        let pearl = rgba8(244, 246, 255, 255);
        let mist = rgba8(180, 188, 214, 255);
        return CoverColors {
            bg_base,
            orb_a: rgba8(112, 118, 142, 255),
            orb_b: rgba8(84, 90, 116, 255),
            orb_c: rgba8(68, 72, 92, 255),
            lyric_accent: pearl,
            lyric_aura: mist,
            spec_a: rgba8(164, 172, 200, 255),
            spec_b: pearl,
            cover_rim: Color::white(0.18),
            artist_col: rgba8(206, 208, 224, 224),
        };
    }

    let lum0 = 0.2126 * c0.r + 0.7152 * c0.g + 0.0722 * c0.b;
    let boost = (0.76 - lum0).clamp(0.28, 0.62);
    let lyric_accent = c0.lerp(Color::WHITE, boost);
    let lyric_aura = c0.lerp(Color::WHITE, 0.18);

    let max1 = c1.r.max(c1.g).max(c1.b);
    let min1 = c1.r.min(c1.g).min(c1.b);
    let sat1 = if max1 > 1e-4 { (max1 - min1) / max1 } else { 0.0 };
    let spec_a = c0.lerp(Color::WHITE, 0.22);
    let spec_b = if sat1 >= 0.14 {
        c1.lerp(Color::WHITE, 0.34)
    } else {
        c0.lerp(Color::WHITE, 0.56)
    };

    CoverColors {
        bg_base,
        orb_a: c0,
        orb_b: c1,
        orb_c: c2,
        lyric_accent,
        lyric_aura,
        spec_a,
        spec_b,
        cover_rim: lyric_accent.alpha(0.24),
        artist_col: lyric_accent.lerp(Color::WHITE, 0.55).alpha(0.84),
    }
}

/// Paints each Theater Mode layout's signature architectural backdrop — ALWAYS colored dynamically
/// by the active track's cover artwork!
#[allow(clippy::too_many_arguments)]
fn paint_theater_backdrop(
    p: &mut Painter<'_>,
    screen: Rect,
    theme: TheaterTheme,
    cols: &CoverColors,
    spectrum: &[f32; SPECTRUM_BANDS],
    presence: f32,
    t: f32,
    beat: f32,
    navbar_visibility: f32,
) {
    let w = screen.width();
    let h = screen.height();
    let min_dim = w.min(h);

    match theme {
        TheaterTheme::MinimalFocus => {
            // Pure true-OLED #000000 void with a whisper-quiet cover aura
            p.fill(screen, 0.0, rgba8(0, 0, 0, 255).fade(presence));
            let c = vec2(
                screen.center().x + w * 0.04 * (t * 0.12).sin(),
                screen.center().y,
            );
            let r = (min_dim * (0.42 + beat * 0.05)).clamp(200.0, 480.0);
            p.shadow(
                Rect::from_center_size(c, Vec2::splat(r)),
                Corner::Capsule,
                r * 0.80,
                cols.orb_a.alpha((0.10 + beat * 0.04) * presence),
            );
        }
        TheaterTheme::CinemaStage => {
            // Deep theater darkness + overhead volumetric spotlight cone + crisp 2.39:1 letterbox bars
            p.fill(screen, 0.0, rgba8(2, 2, 4, 252).fade(presence));

            // Overhead volumetric projection spotlight beam pouring onto the stage
            let beam_top = Rect::from_center_size(
                vec2(screen.center().x, screen.min.y + h * 0.12),
                vec2((w * 0.56).clamp(360.0, 820.0), (h * 0.22).clamp(120.0, 240.0)),
            );
            p.shadow(
                beam_top,
                Corner::Capsule,
                220.0 + beat * 30.0,
                cols.orb_a.alpha((0.26 + beat * 0.09) * presence),
            );
            let stage_glow = Rect::from_center_size(
                vec2(
                    screen.min.x + w * (0.34 + 0.04 * (t * 0.14).sin()),
                    screen.center().y + h * 0.06,
                ),
                Vec2::splat((min_dim * 0.46).clamp(220.0, 520.0)),
            );
            p.shadow(
                stage_glow,
                Corner::Capsule,
                240.0,
                cols.orb_b.alpha((0.18 + beat * 0.06) * presence),
            );

            // Anamorphic 2.39:1 widescreen matte letterbox bars when in clean cinema view
            let bar_h = if navbar_visibility < 0.3 {
                (h * 0.075).clamp(36.0, 74.0)
            } else {
                12.0
            };
            let top_bar = Rect::from_min_size(screen.min, vec2(w, bar_h));
            let bot_bar = Rect::from_min_size(vec2(screen.min.x, screen.max.y - bar_h), vec2(w, bar_h));
            p.fill(top_bar, 0.0, rgba8(0, 0, 0, 242).fade(presence));
            p.fill(bot_bar, 0.0, rgba8(0, 0, 0, 242).fade(presence));
            p.line(
                vec2(screen.min.x, top_bar.max.y),
                vec2(screen.max.x, top_bar.max.y),
                1.0,
                cols.lyric_accent.alpha(0.14 * presence),
            );
            p.line(
                vec2(screen.min.x, bot_bar.min.y),
                vec2(screen.max.x, bot_bar.min.y),
                1.0,
                cols.lyric_accent.alpha(0.14 * presence),
            );
        }
        TheaterTheme::GlassCard => {
            // Vivid luminous cover-art wash specifically designed to shine richly behind frosted glass cards!
            p.fill(screen, 0.0, rgba8(4, 4, 8, 248).fade(presence));
            let o1 = vec2(
                screen.min.x + w * (0.22 + 0.09 * (t * 0.19).sin()),
                screen.min.y + h * (0.34 + 0.09 * (t * 0.15).cos()),
            );
            let o2 = vec2(
                screen.min.x + w * (0.76 + 0.09 * (t * 0.17 + 1.8).cos()),
                screen.min.y + h * (0.64 + 0.09 * (t * 0.14 + 0.9).sin()),
            );
            let o3 = vec2(
                screen.min.x + w * (0.48 + 0.08 * (t * 0.13 + 3.1).sin()),
                screen.min.y + h * (0.20 + 0.06 * (t * 0.16).cos()),
            );
            let r1 = (min_dim * (0.54 + beat * 0.08)).clamp(260.0, 660.0);
            let r2 = (min_dim * (0.50 + beat * 0.07)).clamp(240.0, 600.0);
            p.shadow(
                Rect::from_center_size(o1, Vec2::splat(r1)),
                Corner::Capsule,
                r1 * 0.68,
                cols.orb_a.alpha((0.36 + beat * 0.10) * presence),
            );
            p.shadow(
                Rect::from_center_size(o2, Vec2::splat(r2)),
                Corner::Capsule,
                r2 * 0.68,
                cols.orb_b.alpha((0.30 + beat * 0.09) * presence),
            );
            p.shadow(
                Rect::from_center_size(o3, Vec2::splat(r2 * 0.72)),
                Corner::Capsule,
                r2 * 0.65,
                cols.orb_c.alpha((0.22 + beat * 0.06) * presence),
            );
        }
        TheaterTheme::PulseWave => {
            // Dramatic concert-hall panoramic full-width mirrored FFT visualizer across the lower horizon!
            p.fill(screen, 0.0, rgba8(3, 3, 6, 250).fade(presence));
            let o1 = vec2(screen.center().x, screen.max.y - h * 0.22);
            p.shadow(
                Rect::from_center_size(o1, vec2(w * 0.76, (h * 0.26 + beat * 40.0).clamp(140.0, 320.0))),
                Corner::Capsule,
                210.0,
                cols.orb_a.alpha((0.24 + beat * 0.10) * presence),
            );
            let o2 = vec2(
                screen.min.x + w * (0.24 + 0.06 * (t * 0.16).sin()),
                screen.min.y + h * 0.28,
            );
            p.shadow(
                Rect::from_center_size(o2, Vec2::splat((min_dim * 0.42).clamp(200.0, 480.0))),
                Corner::Capsule,
                220.0,
                cols.orb_b.alpha((0.18 + beat * 0.06) * presence),
            );

            // Panoramic symmetrical 28-band background visualizer horizon
            let n = SPECTRUM_BANDS;
            let side_pad = (w * 0.035).clamp(18.0, 52.0);
            let span_w = (w - side_pad * 2.0).max(240.0);
            let gap = (span_w * 0.008).clamp(4.0, 10.0);
            let bar_w = ((span_w - gap * (n - 1) as f32) / n as f32).clamp(6.0, 26.0);
            let total_w = bar_w * n as f32 + gap * (n - 1) as f32;
            let start_x = screen.center().x - total_w * 0.5;
            let axis_y = screen.max.y - (h * 0.19).clamp(120.0, 210.0);
            let max_up = (h * 0.30).clamp(130.0, 280.0);
            let max_down = (h * 0.11).clamp(48.0, 110.0);

            for i in 0..n {
                // Symmetrical mirror energy from center outward for majestic concert look
                let mir_i = if i < n / 2 {
                    (n / 2 - 1 - i) * 2
                } else {
                    (i - n / 2) * 2
                }
                .min(n - 1);
                let val = spectrum[mir_i].clamp(0.0, 1.0);
                let frac = i as f32 / (n - 1).max(1) as f32;
                let x = start_x + i as f32 * (bar_w + gap);
                let up_h = 6.0 + val * max_up;
                let down_h = 4.0 + val * max_down;
                let base_col = cols.spec_a.lerp(cols.spec_b, frac);

                let up_r = Rect::from_min_size(vec2(x, axis_y - up_h), vec2(bar_w, up_h));
                let down_r = Rect::from_min_size(vec2(x, axis_y + 2.0), vec2(bar_w, down_h));
                if val > 0.22 {
                    p.shadow(
                        up_r,
                        Corner::Capsule,
                        18.0,
                        base_col.alpha((val - 0.15) * 0.16 * presence),
                    );
                }
                p.gradient(
                    up_r,
                    Corner::Capsule,
                    base_col.alpha((0.18 + val * 0.26) * presence),
                    base_col.alpha(0.04 * presence),
                    vec2(0.0, 1.0),
                );
                p.gradient(
                    down_r,
                    Corner::Capsule,
                    base_col.alpha((0.10 + val * 0.14) * presence),
                    base_col.alpha(0.0),
                    vec2(0.0, 1.0),
                );
            }
            p.line(
                vec2(start_x, axis_y + 1.0),
                vec2(start_x + total_w, axis_y + 1.0),
                1.0,
                cols.lyric_accent.alpha(0.14 * presence),
            );
        }
        TheaterTheme::SpotlightCenter => {
            // Concert-hall centered radial spotlight pool under the upper artwork pedestal
            p.fill(screen, 0.0, rgba8(3, 3, 6, 250).fade(presence));
            let top_pool = vec2(
                screen.center().x + w * 0.03 * (t * 0.15).sin(),
                screen.min.y + h * 0.24,
            );
            let r_top = (min_dim * (0.48 + beat * 0.08)).clamp(220.0, 560.0);
            p.shadow(
                Rect::from_center_size(top_pool, Vec2::splat(r_top)),
                Corner::Capsule,
                r_top * 0.72,
                cols.orb_a.alpha((0.28 + beat * 0.09) * presence),
            );
            let bot_glow = vec2(screen.center().x, screen.max.y - h * 0.16);
            p.shadow(
                Rect::from_center_size(bot_glow, vec2(w * 0.54, 150.0)),
                Corner::Capsule,
                200.0,
                cols.orb_b.alpha((0.18 + beat * 0.06) * presence),
            );
        }
        TheaterTheme::OrbitalHalo => {
            // Deep cosmic backdrop with subtle radial halo aura anchored behind the circular medallion
            p.fill(screen, 0.0, rgba8(2, 3, 7, 250).fade(presence));
            let c1 = vec2(
                screen.min.x + w * (0.30 + 0.05 * (t * 0.18).sin()),
                screen.center().y + h * 0.04 * (t * 0.15).cos(),
            );
            let c2 = vec2(
                screen.min.x + w * (0.76 + 0.06 * (t * 0.16 + 1.5).cos()),
                screen.center().y - h * 0.06 * (t * 0.14).sin(),
            );
            let r1 = (min_dim * (0.48 + beat * 0.08)).clamp(230.0, 560.0);
            p.shadow(
                Rect::from_center_size(c1, Vec2::splat(r1)),
                Corner::Capsule,
                r1 * 0.74,
                cols.orb_a.alpha((0.26 + beat * 0.09) * presence),
            );
            p.shadow(
                Rect::from_center_size(c2, Vec2::splat(r1 * 0.85)),
                Corner::Capsule,
                r1 * 0.70,
                cols.orb_b.alpha((0.20 + beat * 0.06) * presence),
            );
        }
        TheaterTheme::VinylTurntable | TheaterTheme::EditorialSplit | TheaterTheme::Classic => {
            p.fill(screen, 0.0, cols.bg_base.fade(presence));
            let orb1 = vec2(
                screen.min.x + w * (0.24 + 0.08 * (t * 0.21).sin()),
                screen.min.y + h * (0.42 + 0.09 * (t * 0.17).cos()),
            );
            let orb2 = vec2(
                screen.min.x + w * (0.76 + 0.08 * (t * 0.19 + 2.1).cos()),
                screen.min.y + h * (0.58 + 0.10 * (t * 0.15 + 1.1).sin()),
            );
            let r1 = (min_dim * (0.48 + beat * 0.07)).clamp(240.0, 620.0);
            let r2 = (min_dim * (0.45 + beat * 0.06)).clamp(220.0, 560.0);
            let alpha_mul = if theme == TheaterTheme::EditorialSplit {
                0.76
            } else {
                1.0
            };
            p.shadow(
                Rect::from_center_size(orb1, Vec2::splat(r1)),
                Corner::Capsule,
                r1 * 0.72,
                cols.orb_a.alpha((0.26 + beat * 0.08) * alpha_mul * presence),
            );
            p.shadow(
                Rect::from_center_size(orb2, Vec2::splat(r2)),
                Corner::Capsule,
                r2 * 0.72,
                cols.orb_b.alpha((0.22 + beat * 0.06) * alpha_mul * presence),
            );
        }
    }
}

/// Full-viewport immersive Theater / Now Playing & Synced Lyrics Mode.
/// - 9 genuinely distinct visual layouts/themes (all dynamically colored by the active track's cover art).
/// - Floating Liquid Glass Theater Settings popover (toggle lyrics + visual layout picker, zero clipping).
/// - Zero-pop line fade-out even after short non-musical pauses + silky spring-damped scrolling of all lyrics.
#[allow(clippy::too_many_arguments)]
pub fn show_lyrics_overlay(
    ctx: &mut Context,
    presence: f32,
    navbar_visibility: f32,
    player_bar_visibility: f32,
    current_track: Option<&Track>,
    lyrics_state: Option<&LyricsLoadState>,
    show_lyrics_enabled: bool,
    theater_theme: TheaterTheme,
    theater_settings_open: bool,
    position_secs: f64,
    actual_duration_secs: f64,
    is_playing: bool,
    bass_level: f32,
    beat_pulse: f32,
    spectrum: &[f32; SPECTRUM_BANDS],
    reactive_bg: bool,
    active_palette: Option<[Color; 3]>,
    is_liked: bool,
    is_reposted: bool,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    if presence <= 0.01 {
        return;
    }

    let track_id = current_track.map(|t| t.id);
    view_state.reset_for_track(track_id);
    view_state.update_spectrum(spectrum, is_playing, ctx.dt);

    // Smoothly spin the 33⅓ RPM vinyl disc & slide it out while playing
    if is_playing && theater_theme == TheaterTheme::VinylTurntable {
        view_state.vinyl_angle = (view_state.vinyl_angle + ctx.dt * 1.15) % std::f32::consts::TAU;
    }
    let vinyl_target = if theater_theme == TheaterTheme::VinylTurntable && is_playing {
        1.0
    } else if theater_theme == TheaterTheme::VinylTurntable {
        0.58
    } else {
        0.0
    };
    if view_state.vinyl_slide_spring.step(
        vinyl_target,
        ctx.tuning(Tuning::new(0.45, 0.90)),
        ctx.dt,
    ) {
        ctx.request_repaint();
    }

    let cols = derive_cover_colors(active_palette, pal.is_dark);

    let screen = ctx.screen;
    let cinema_extra = if theater_theme == TheaterTheme::CinemaStage && navbar_visibility < 0.3 {
        (screen.height() * 0.075).clamp(36.0, 74.0)
    } else {
        0.0
    };
    let top_inset = (NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 8.0) * navbar_visibility + cinema_extra;
    let bot_inset =
        (PLAYER_BAR_HEIGHT + PLAYER_BAR_BOTTOM_MARGIN + 8.0) * navbar_visibility + cinema_extra;
    let top_y = screen.min.y + top_inset;
    let bot_y = (screen.max.y - bot_inset).max(top_y + 200.0);
    let slide_offset = (1.0 - presence) * 26.0;

    // 1. Full-screen cover-colored themed backdrop
    let bg_layer = ctx.layer(Id::new("sc_lyrics_backdrop_layer"), Order::Content);
    let now_time = ctx.time as f32;
    {
        let mut p = ctx.painter(bg_layer, screen);
        let t = if reactive_bg && is_playing {
            now_time
        } else {
            0.0
        };
        let beat = if reactive_bg && is_playing {
            (bass_level * 0.65 + beat_pulse * 0.45).clamp(0.0, 1.0)
        } else {
            0.0
        };
        paint_theater_backdrop(
            &mut p,
            screen,
            theater_theme,
            &cols,
            &view_state.smoothed_spectrum,
            presence,
            t,
            beat,
            navbar_visibility,
        );
    }

    // 2. Interactive Theater Stage
    let stage_rect = Rect {
        min: vec2(screen.min.x, top_y + slide_offset),
        max: vec2(screen.max.x, bot_y + slide_offset),
    };
    let stage_layer = ctx.layer(Id::new("sc_lyrics_stage_layer"), Order::Content);
    let mut ui = Ui::new(ctx, stage_layer, Id::new("sc_lyrics_stage_ui"), stage_rect);
    ui.opacity = presence;

    if let Some(track) = current_track {
        let eff_track_dur = if actual_duration_secs > 10.0 {
            actual_duration_secs
        } else {
            track.effective_duration_ms() as f64 / 1000.0
        };

        let pad_x = (stage_rect.width() * 0.055).clamp(28.0, 88.0);
        let inner = Rect {
            min: vec2(stage_rect.min.x + pad_x, stage_rect.min.y + 14.0),
            max: vec2(stage_rect.max.x - pad_x, stage_rect.max.y - 14.0),
        };
        let wide = inner.width() >= 760.0;

        let ready_lyrics = if show_lyrics_enabled {
            match lyrics_state {
                Some(LyricsLoadState::Ready(l)) if l.has_synced() || l.has_plain() => Some(l),
                _ => None,
            }
        } else {
            None
        };
        let is_loading = show_lyrics_enabled
            && matches!(lyrics_state, None | Some(LyricsLoadState::Loading));
        let has_lyrics_panel = ready_lyrics.is_some();

        // Dispatch into each theme's unique spatial layout!
        match theater_theme {
            TheaterTheme::SpotlightCenter if has_lyrics_panel => {
                // Centered vertical pedestal on top + centered symmetrical karaoke lyrics below!
                let top_h = (inner.height() * 0.31).clamp(178.0, 232.0);
                let ped_rect = Rect::from_min_size(inner.min, vec2(inner.width(), top_h));
                let lyr_w = inner.width().min(860.0);
                let lyr_rect = Rect::from_min_size(
                    vec2(inner.center().x - lyr_w * 0.5, inner.min.y + top_h + 6.0),
                    vec2(lyr_w, (inner.height() - top_h - 6.0).max(160.0)),
                );
                paint_spotlight_pedestal(
                    &mut ui,
                    ped_rect,
                    track,
                    &cols,
                    &view_state.smoothed_spectrum,
                    is_liked,
                    is_reposted,
                    navbar_visibility,
                    pal,
                    assets,
                    images,
                    actions,
                );
                if let Some(lyrics) = ready_lyrics {
                    paint_lyrics_panel(
                        &mut ui,
                        lyr_rect,
                        lyrics,
                        position_secs,
                        eff_track_dur,
                        &cols,
                        LyricRenderStyle {
                            font_size: if wide { 31.0 } else { 25.0 },
                            centered: true,
                            glass_panel: false,
                        },
                        view_state,
                        assets,
                        i18n,
                        actions,
                    );
                }
            }
            TheaterTheme::MinimalFocus if has_lyrics_panel => {
                // Pure OLED zen focus: compact minimal header on top + huge oversized 36px lyrics hero!
                let hdr_h = 84.0_f32;
                let hero_w = inner.width().min(880.0);
                let hero_x = inner.center().x - hero_w * 0.5;
                let hdr_rect = Rect::from_min_size(vec2(hero_x, inner.min.y + 4.0), vec2(hero_w, hdr_h));
                let lyr_rect = Rect::from_min_size(
                    vec2(hero_x, inner.min.y + hdr_h + 14.0),
                    vec2(hero_w, (inner.height() - hdr_h - 14.0).max(180.0)),
                );
                paint_minimal_header(
                    &mut ui,
                    hdr_rect,
                    track,
                    &cols,
                    &view_state.smoothed_spectrum,
                    is_liked,
                    navbar_visibility,
                    pal,
                    assets,
                    images,
                    actions,
                );
                if let Some(lyrics) = ready_lyrics {
                    paint_lyrics_panel(
                        &mut ui,
                        lyr_rect,
                        lyrics,
                        position_secs,
                        eff_track_dur,
                        &cols,
                        LyricRenderStyle {
                            font_size: if wide { 36.0 } else { 28.0 },
                            centered: false,
                            glass_panel: false,
                        },
                        view_state,
                        assets,
                        i18n,
                        actions,
                    );
                }
            }
            _ => {
                // Split / Centered responsive stage (Classic, VinylTurntable, CinemaStage,
                // OrbitalHalo, GlassCard, EditorialSplit, PulseWave, and centered-no-lyrics fallback)
                let split_target = if has_lyrics_panel && wide { 1.0 } else { 0.0 };
                if view_state.split_spring.step(
                    split_target,
                    ui.ctx.tuning(Tuning::new(0.42, 0.90)),
                    ui.ctx.dt,
                ) {
                    ui.ctx.request_repaint();
                }
                let split_t = view_state.split_spring.value.clamp(0.0, 1.0);

                if wide {
                    let gap = (inner.width() * 0.05).clamp(30.0, 68.0);
                    let split_left_w = match theater_theme {
                        TheaterTheme::VinylTurntable => (inner.width() * 0.42).clamp(330.0, 480.0),
                        TheaterTheme::GlassCard => (inner.width() * 0.39).clamp(310.0, 440.0),
                        _ => (inner.width() * 0.37).clamp(290.0, 430.0),
                    };
                    let center_w = match theater_theme {
                        TheaterTheme::VinylTurntable => inner.width().min(560.0),
                        _ => inner.width().min(500.0),
                    };
                    let col_w = center_w + (split_left_w - center_w) * split_t;
                    let center_x = inner.center().x - col_w * 0.5;
                    let split_x = inner.min.x;
                    let cur_x = center_x + (split_x - center_x) * split_t;

                    let art_col_rect =
                        Rect::from_min_size(vec2(cur_x, inner.min.y), vec2(col_w, inner.height()));
                    let centered_mode = split_t < 0.45;

                    paint_artwork_column(
                        &mut ui,
                        art_col_rect,
                        track,
                        theater_theme,
                        &cols,
                        &view_state.smoothed_spectrum,
                        view_state.vinyl_slide_spring.value,
                        view_state.vinyl_angle,
                        now_time,
                        is_liked,
                        is_reposted,
                        centered_mode,
                        navbar_visibility,
                        is_loading,
                        pal,
                        assets,
                        images,
                        actions,
                    );

                    // Editorial theme architectural vertical divider rule between artwork & lyrics
                    if theater_theme == TheaterTheme::EditorialSplit && split_t > 0.15 {
                        let div_x = inner.min.x + split_left_w + gap * 0.46;
                        let mut p = ui.ctx.painter(ui.layer, inner);
                        p.line(
                            vec2(div_x, inner.min.y + 34.0),
                            vec2(div_x, inner.max.y - 34.0),
                            1.0,
                            cols.lyric_accent.alpha(0.18 * split_t * ui.opacity),
                        );
                    }

                    if let Some(lyrics) = ready_lyrics {
                        if split_t > 0.04 {
                            let right_w = (inner.width() - split_left_w - gap).max(320.0);
                            let slide_x = (1.0 - split_t) * 28.0;
                            let right_rect = Rect::from_min_size(
                                vec2(inner.min.x + split_left_w + gap + slide_x, inner.min.y),
                                vec2(right_w, inner.height()),
                            );
                            ui.opacity *= split_t;
                            paint_lyrics_panel(
                                &mut ui,
                                right_rect,
                                lyrics,
                                position_secs,
                                eff_track_dur,
                                &cols,
                                LyricRenderStyle {
                                    font_size: match theater_theme {
                                        TheaterTheme::CinemaStage => 32.0,
                                        TheaterTheme::EditorialSplit => 30.0,
                                        _ => 31.0,
                                    },
                                    centered: false,
                                    glass_panel: theater_theme == TheaterTheme::GlassCard,
                                },
                                view_state,
                                assets,
                                i18n,
                                actions,
                            );
                        }
                    }
                } else if let Some(lyrics) = ready_lyrics {
                    let top_h = 148.0;
                    let top_rect = Rect::from_min_size(inner.min, vec2(inner.width(), top_h));
                    let bot_rect = Rect::from_min_size(
                        vec2(inner.min.x, inner.min.y + top_h + 10.0),
                        vec2(inner.width(), (inner.height() - top_h - 10.0).max(160.0)),
                    );
                    paint_compact_header(
                        &mut ui,
                        top_rect,
                        track,
                        &cols,
                        &view_state.smoothed_spectrum,
                        is_liked,
                        navbar_visibility,
                        pal,
                        assets,
                        images,
                        actions,
                    );
                    paint_lyrics_panel(
                        &mut ui,
                        bot_rect,
                        lyrics,
                        position_secs,
                        eff_track_dur,
                        &cols,
                        LyricRenderStyle {
                            font_size: 25.0,
                            centered: false,
                            glass_panel: theater_theme == TheaterTheme::GlassCard,
                        },
                        view_state,
                        assets,
                        i18n,
                        actions,
                    );
                } else {
                    let center_w = inner.width().min(460.0);
                    let art_col_rect = Rect::from_min_size(
                        vec2(inner.center().x - center_w * 0.5, inner.min.y),
                        vec2(center_w, inner.height()),
                    );
                    paint_artwork_column(
                        &mut ui,
                        art_col_rect,
                        track,
                        theater_theme,
                        &cols,
                        &view_state.smoothed_spectrum,
                        view_state.vinyl_slide_spring.value,
                        view_state.vinyl_angle,
                        now_time,
                        is_liked,
                        is_reposted,
                        true,
                        navbar_visibility,
                        is_loading,
                        pal,
                        assets,
                        images,
                        actions,
                    );
                }
            }
        }
    } else {
        let empty_r = Rect::from_center_size(stage_rect.center(), vec2(380.0, 90.0));
        ui.in_rect("lyrics_empty_track", empty_r, |ui| {
            ui.horizontal_centered(|ui| {
                static_text(
                    ui,
                    i18n.t(
                        "Включите любой трек, чтобы открыть режим кинотеатра",
                        "Play any track to open Theater Mode",
                    ),
                    style_heading().wrap(360.0).align(TextAlign::Center),
                    rgba8(215, 215, 228, 220),
                );
            });
        });
    }

    // Subtle home-bar hint at the very bottom center when Zen Hide-UI is active
    if navbar_visibility < 0.15 && player_bar_visibility < 0.15 {
        let hint_r = Rect::from_center_size(
            vec2(screen.center().x, screen.max.y - 8.0),
            vec2(46.0, 3.0),
        );
        let mut p = ctx.painter(stage_layer, screen);
        p.fill(hint_r, Corner::Capsule, Color::white(0.14 * presence));
    }

    // 3. Floating Liquid Glass Theater Settings Popover (Lyrics Toggle + 9 Visual Themes, exact fit!)
    let settings_target = if theater_settings_open && presence > 0.5 {
        1.0
    } else {
        0.0
    };
    if view_state.settings_spring.step(
        settings_target,
        ctx.tuning(Tuning::new(0.24, 0.90)),
        ctx.dt,
    ) {
        ctx.request_repaint();
    }
    let settings_vis = view_state.settings_spring.value.clamp(0.0, 1.0) * presence;
    if settings_vis > 0.02 {
        paint_theater_settings_popover(
            ctx,
            settings_vis,
            show_lyrics_enabled,
            theater_theme,
            &cols,
            pal,
            i18n,
            assets,
            actions,
        );
    }
}

/// Floating Liquid Glass Theater Settings Popover sized cleanly so ALL 9 visual layout themes
/// fit with generous breathing room (and smooth ScrollArea fallback on ultra-short windows).
#[allow(clippy::too_many_arguments)]
fn paint_theater_settings_popover(
    ctx: &mut Context,
    vis: f32,
    show_lyrics_enabled: bool,
    current_theme: TheaterTheme,
    cols: &CoverColors,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    actions: &mut Vec<AppAction>,
) {
    let screen = ctx.screen;
    let pop_w = 424.0_f32.min(screen.width() - 32.0);
    let max_avail_h = (screen.height()
        - PLAYER_BAR_HEIGHT
        - PLAYER_BAR_BOTTOM_MARGIN
        - NAVBAR_HEIGHT
        - NAVBAR_TOP_MARGIN
        - 32.0)
        .max(280.0);
    // Exact fit with ui.spacing = 0.0:
    // Top pad (16) + Header (28) + Space/Div/Space (17) + Toggle (32) + Space/Div/Space (19)
    // + Grid Heading (16+8=24) + 3x72 cards + 2x8 gaps (232) + Bottom pad (16) = 384px (+8px cushion = 392px)
    let desired_h = 392.0_f32;
    let pop_h = desired_h.min(max_avail_h);
    let needs_scroll = pop_h < desired_h - 2.0;

    let slide_y = (1.0 - vis) * 18.0;
    let pop_x = (screen.max.x - BAR_SIDE_MARGIN - pop_w).max(16.0);
    let pop_y = (screen.max.y - PLAYER_BAR_HEIGHT - PLAYER_BAR_BOTTOM_MARGIN - pop_h - 14.0
        + slide_y)
        .max(NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 12.0);
    let pop_rect = Rect::from_min_size(vec2(pop_x, pop_y), vec2(pop_w, pop_h));

    if vis > 0.85 && ctx.input.pressed {
        if let Some(pos) = ctx.input.pointer {
            let bar_top = screen.max.y - PLAYER_BAR_HEIGHT - PLAYER_BAR_BOTTOM_MARGIN - 6.0;
            if !pop_rect.contains(pos) && pos.y < bar_top {
                actions.push(AppAction::CloseTheaterSettings);
            }
        }
    }

    let material = floating_bar_material(true);
    Panel::new("sc_theater_settings_popover", pop_rect)
        .corner(Corner::Radius(22.0))
        .material(material)
        .padding(16.0)
        .order(Order::Bar)
        .show(ctx, |ui| {
            ui.opacity = vis;
            ui.spacing = 0.0;
            let content_w = (pop_w - 32.0).max(240.0);

            // Header row
            let hdr_r = ui.allocate(vec2(content_w, 28.0));
            ui.row_in_rect("theater_cfg_hdr", hdr_r, |ui| {
                static_text(
                    ui,
                    i18n.t("Параметры кинотеатра", "Theater Settings"),
                    style_body_bold(),
                    Color::WHITE,
                );
                ui.spacer();
                if icon_button_png(
                    ui,
                    assets,
                    AppIcon::CLOSE,
                    Vec2::splat(26.0),
                    13.0,
                    rgba8(190, 190, 206, 210),
                    Color::WHITE,
                    rgba8(255, 255, 255, 18),
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::CloseTheaterSettings);
                }
            });

            ui.space(8.0);
            hairline_divider(ui, pal);
            ui.space(8.0);

            // 1. Lyrics enable/disable toggle row
            let toggle_r = ui.allocate(vec2(content_w, 32.0));
            ui.row_in_rect("theater_cfg_lyrics_row", toggle_r, |ui| {
                static_text(
                    ui,
                    i18n.t("Показывать текст (Lyrics)", "Show synced lyrics"),
                    style_body(),
                    rgba8(236, 236, 246, 240),
                );
                ui.spacer();
                let mut on = show_lyrics_enabled;
                let sw = ui.add(Toggle::new(&mut on).tint(SC_ORANGE).scale(0.86));
                if sw.hovered {
                    ui.ctx.set_cursor_pointer();
                }
                if sw.changed {
                    actions.push(AppAction::SetTheaterShowLyrics(on));
                }
            });

            ui.space(8.0);
            hairline_divider(ui, pal);
            ui.space(10.0);

            // 2. Theme grid header
            static_text(
                ui,
                i18n.t("Стиль оформления (цвета из обложки)", "Visual Style (Cover Art Colors)"),
                style_small_bold(),
                rgba8(178, 178, 196, 224),
            );
            ui.space(8.0);

            let check_icon = assets.icon_id(ui.ctx, AppIcon::Check);
            let grid_w = if needs_scroll { content_w - 8.0 } else { content_w };

            let render_grid = |ui: &mut Ui, actions: &mut Vec<AppAction>| {
                ui.spacing = 0.0;
                let grid_cols = 3usize;
                let gap = 8.0_f32;
                let card_w = ((grid_w - gap * (grid_cols - 1) as f32) / grid_cols as f32).floor();
                let card_h = 72.0_f32;

                for (row_idx, chunk) in TheaterTheme::ALL.chunks(grid_cols).enumerate() {
                    let row_r = ui.allocate(vec2(grid_w, card_h));
                    ui.row_in_rect(Id::new(("theater_theme_row", row_idx)), row_r, |ui| {
                        ui.spacing = gap;
                        for &theme in chunk {
                            let selected = theme == current_theme;
                            let resp = ui.allocate_response(vec2(card_w, card_h), Sense::Click);
                            if resp.hovered {
                                ui.ctx.set_cursor_pointer();
                            }
                            let gel = PressEffect::update(ui.ctx, &resp, 1.0);
                            let r = gel.rect;
                            let label_style = TextStyle::new(11.5)
                                .weight(if selected {
                                    Weight::Semibold
                                } else {
                                    Weight::Medium
                                })
                                .truncate(card_w - 14.0);
                            let label_layout = ui.layout_text(theme.label(i18n.lang), &label_style);
                            let op = ui.opacity;

                            {
                                let mut p = ui.painter();
                                // Sleek dark card background with subtle cover-art tint
                                p.fill(r, Corner::Radius(13.0), rgba8(10, 10, 15, 232).fade(op));
                                let preview_area = Rect {
                                    min: vec2(r.min.x + 6.0, r.min.y + 6.0),
                                    max: vec2(r.max.x - 6.0, r.max.y - 25.0),
                                };
                                paint_theme_wireframe_preview(
                                    &mut p,
                                    preview_area,
                                    theme,
                                    cols,
                                    selected || resp.hovered,
                                    op,
                                );

                                // Theme title at bottom
                                p.text(
                                    vec2(r.min.x + 9.0, r.max.y - 19.0),
                                    &label_layout,
                                    if selected || resp.hovered {
                                        Color::WHITE.alpha(op)
                                    } else {
                                        rgba8(208, 208, 224, 224).fade(op)
                                    },
                                );

                                // Selection checkmark badge + crisp highlight border
                                if selected {
                                    let badge = Rect::from_center_size(
                                        vec2(r.max.x - 13.0, r.min.y + 13.0),
                                        Vec2::splat(16.0),
                                    );
                                    p.fill(badge, Corner::Capsule, SC_ORANGE.alpha(op));
                                    p.image(
                                        Rect::from_center_size(badge.center(), Vec2::splat(10.0)),
                                        0.0,
                                        check_icon,
                                        FULL_UV,
                                        Color::WHITE.alpha(op),
                                    );
                                    p.stroke(
                                        r,
                                        Corner::Radius(13.0),
                                        1.6,
                                        SC_ORANGE.alpha(0.95 * op),
                                    );
                                } else {
                                    let border_alpha = 0.13 + gel.hover * 0.25;
                                    p.stroke(
                                        r,
                                        Corner::Radius(13.0),
                                        1.0,
                                        Color::white(border_alpha * op),
                                    );
                                }
                            }

                            if resp.clicked {
                                actions.push(AppAction::SetTheaterTheme(theme));
                            }
                        }
                    });
                    if row_idx < 2 {
                        ui.space(gap);
                    }
                }
            };

            if needs_scroll {
                let scroll_h = (pop_h - 152.0).max(110.0);
                ScrollArea::new()
                    .id("theater_themes_scroll")
                    .height(scroll_h)
                    .fade(8.0, 10.0)
                    .show(ui, |ui| {
                        render_grid(ui, actions);
                        ui.space(4.0);
                    });
            } else {
                render_grid(ui, actions);
            }
        });
}

/// Draws a miniature architectural wireframe preview illustrating each Theater layout style
/// (all tinted dynamically in the active track's cover-art color!).
fn paint_theme_wireframe_preview(
    p: &mut Painter<'_>,
    r: Rect,
    theme: TheaterTheme,
    cols: &CoverColors,
    active: bool,
    op: f32,
) {
    let accent = cols.lyric_accent;
    let glow = cols.orb_a;
    let hi = if active { 1.0 } else { 0.78 };
    let line_c = Color::white(0.36 * hi * op);
    let accent_hi = accent.alpha(0.88 * hi * op);
    let soft_fill = glow.alpha(0.24 * hi * op);

    // Subtle inset stage frame
    p.fill(r, Corner::Radius(8.0), rgba8(4, 4, 8, 210).fade(op));
    p.shadow(
        Rect::from_center_size(r.center(), vec2(r.width() * 0.55, r.height() * 0.55)),
        Corner::Capsule,
        14.0,
        glow.alpha(0.26 * hi * op),
    );

    let cx = r.center().x;
    let cy = r.center().y;

    match theme {
        TheaterTheme::Classic => {
            // Left rounded square cover + right lyric lines
            let sq = Rect::from_min_size(vec2(r.min.x + 9.0, cy - 13.0), Vec2::splat(22.0));
            p.fill(sq, Corner::Radius(5.0), soft_fill);
            p.stroke(sq, Corner::Radius(5.0), 1.0, accent_hi);
            for (k, w) in [(0, 38.0), (1, 46.0), (2, 32.0)] {
                let y = cy - 9.0 + k as f32 * 8.0;
                let lr = Rect::from_min_size(vec2(r.min.x + 40.0, y), vec2(w, 3.0));
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::VinylTurntable => {
            // Album sleeve with spinning vinyl disc peeking out on the right
            let disc = Rect::from_center_size(vec2(r.min.x + 34.0, cy), Vec2::splat(26.0));
            p.fill(disc, Corner::Capsule, rgba8(18, 18, 22, 240).fade(op));
            p.stroke(disc, Corner::Capsule, 1.0, accent.alpha(0.55 * hi * op));
            p.fill(
                Rect::from_center_size(disc.center(), Vec2::splat(7.0)),
                Corner::Capsule,
                accent_hi,
            );
            let sq = Rect::from_min_size(vec2(r.min.x + 10.0, cy - 12.0), Vec2::splat(24.0));
            p.fill(sq, Corner::Radius(3.0), rgba8(12, 12, 18, 245).fade(op));
            p.stroke(sq, Corner::Radius(3.0), 1.0, accent_hi);
            for (k, w) in [(0, 28.0), (1, 34.0), (2, 22.0)] {
                let lr = Rect::from_min_size(
                    vec2(r.min.x + 54.0, cy - 8.0 + k as f32 * 7.5),
                    vec2(w, 2.8),
                );
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::CinemaStage => {
            // Top & bottom cinema letterbox bars + overhead spotlight + poster frame
            p.fill(Rect::from_min_size(r.min, vec2(r.width(), 6.0)), 0.0, Color::black(0.95 * op));
            p.fill(
                Rect::from_min_size(vec2(r.min.x, r.max.y - 6.0), vec2(r.width(), 6.0)),
                0.0,
                Color::black(0.95 * op),
            );
            p.line(vec2(r.min.x, r.min.y + 6.0), vec2(r.max.x, r.min.y + 6.0), 0.8, accent.alpha(0.32 * op));
            p.line(vec2(r.min.x, r.max.y - 6.0), vec2(r.max.x, r.max.y - 6.0), 0.8, accent.alpha(0.32 * op));
            let poster = Rect::from_min_size(vec2(r.min.x + 10.0, cy - 10.0), Vec2::splat(20.0));
            p.fill(poster, Corner::Radius(2.0), soft_fill);
            p.stroke(poster, Corner::Radius(2.0), 1.0, accent_hi);
            for (k, w) in [(0, 42.0), (1, 36.0)] {
                let lr = Rect::from_min_size(
                    vec2(r.min.x + 38.0, cy - 4.0 + k as f32 * 8.0),
                    vec2(w, 3.0),
                );
                p.fill(lr, Corner::Capsule, if k == 0 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::OrbitalHalo => {
            // Circular cover medallion with radial rays around perimeter
            let mc = vec2(r.min.x + 25.0, cy);
            let rad = 11.0_f32;
            for k in 0..12 {
                let ang = k as f32 * std::f32::consts::TAU / 12.0;
                let dir = vec2(ang.cos(), ang.sin());
                let len = if k % 2 == 0 { 5.0 } else { 3.0 };
                p.line(mc + dir * (rad + 1.5), mc + dir * (rad + 1.5 + len), 1.4, accent_hi);
            }
            let disc = Rect::from_center_size(mc, Vec2::splat(rad * 2.0));
            p.fill(disc, Corner::Capsule, soft_fill);
            p.stroke(disc, Corner::Capsule, 1.0, accent_hi);
            for (k, w) in [(0, 32.0), (1, 38.0), (2, 26.0)] {
                let lr = Rect::from_min_size(
                    vec2(r.min.x + 48.0, cy - 8.0 + k as f32 * 7.5),
                    vec2(w, 2.8),
                );
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::GlassCard => {
            // Two elevated frosted glass cards side-by-side
            let c1 = Rect::from_min_size(vec2(r.min.x + 7.0, r.min.y + 6.0), vec2(34.0, r.height() - 12.0));
            let c2 = Rect::from_min_size(vec2(r.min.x + 46.0, r.min.y + 6.0), vec2(r.width() - 53.0, r.height() - 12.0));
            p.fill(c1, Corner::Radius(6.0), Color::white(0.08 * hi * op));
            p.stroke(c1, Corner::Radius(6.0), 1.0, accent.alpha(0.55 * hi * op));
            p.fill(c2, Corner::Radius(6.0), Color::white(0.06 * hi * op));
            p.stroke(c2, Corner::Radius(6.0), 0.8, Color::white(0.24 * hi * op));
            let sq = Rect::from_center_size(vec2(c1.center().x, c1.min.y + 13.0), Vec2::splat(16.0));
            p.fill(sq, Corner::Radius(4.0), soft_fill);
            for k in 0..3 {
                let lr = Rect::from_min_size(
                    vec2(c2.min.x + 6.0, c2.min.y + 8.0 + k as f32 * 7.0),
                    vec2((c2.width() - 14.0) * if k == 1 { 1.0 } else { 0.72 }, 2.6),
                );
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::EditorialSplit => {
            // Sharp gallery matted art + crisp vertical architectural divider rule
            let outer = Rect::from_min_size(vec2(r.min.x + 8.0, cy - 12.0), Vec2::splat(24.0));
            p.stroke(outer, Corner::Radius(2.0), 1.0, Color::white(0.32 * hi * op));
            p.fill(outer.shrink(3.0), Corner::Radius(1.0), soft_fill);
            p.line(vec2(r.min.x + 39.0, r.min.y + 6.0), vec2(r.min.x + 39.0, r.max.y - 6.0), 1.0, accent.alpha(0.45 * op));
            for (k, w) in [(0, 34.0), (1, 42.0), (2, 28.0)] {
                let lr = Rect::from_min_size(
                    vec2(r.min.x + 46.0, cy - 9.0 + k as f32 * 8.0),
                    vec2(w, 2.8),
                );
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::MinimalFocus => {
            // Pure black + tiny top-left thumb + huge bold hero lyrics across full width
            p.fill(r, Corner::Radius(8.0), Color::black(0.95 * op));
            let thumb = Rect::from_min_size(vec2(r.min.x + 9.0, r.min.y + 6.0), Vec2::splat(9.0));
            p.fill(thumb, Corner::Radius(2.0), accent_hi);
            p.fill(Rect::from_min_size(vec2(r.min.x + 22.0, r.min.y + 9.0), vec2(26.0, 2.4)), Corner::Capsule, line_c);
            for (k, w) in [(0usize, 56.0_f32), (1, 74.0), (2, 48.0)] {
                let lr = Rect::from_min_size(
                    vec2(r.min.x + 12.0, r.min.y + 20.0 + k as f32 * 7.5),
                    vec2(w.min(r.width() - 24.0), if k == 1 { 4.2 } else { 3.0 }),
                );
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::PulseWave => {
            // Panoramic concert spectrum bars across entire bottom width
            let bars = 11;
            let bw = 4.0_f32;
            let gap = 3.0_f32;
            let tw = bars as f32 * bw + (bars - 1) as f32 * gap;
            let sx = cx - tw * 0.5;
            let base_y = r.max.y - 6.0;
            const HS: [f32; 11] = [7.0, 12.0, 18.0, 24.0, 16.0, 28.0, 16.0, 24.0, 18.0, 12.0, 7.0];
            for (i, &bh) in HS.iter().enumerate() {
                let br = Rect::from_min_size(vec2(sx + i as f32 * (bw + gap), base_y - bh), vec2(bw, bh));
                p.fill(br, Corner::Capsule, cols.spec_a.lerp(cols.spec_b, i as f32 / 10.0).alpha(0.76 * hi * op));
            }
        }
        TheaterTheme::SpotlightCenter => {
            // Centered top cover pedestal + centered symmetrical karaoke lines underneath
            let sq = Rect::from_center_size(vec2(cx, r.min.y + 13.0), Vec2::splat(16.0));
            p.fill(sq, Corner::Radius(4.0), soft_fill);
            p.stroke(sq, Corner::Radius(4.0), 1.0, accent_hi);
            for (k, w) in [(0, 42.0), (1, 56.0), (2, 34.0)] {
                let lr = Rect::from_center_size(
                    vec2(cx, r.min.y + 27.0 + k as f32 * 6.5),
                    vec2(w, if k == 1 { 3.4 } else { 2.4 }),
                );
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
    }
}

/// Centered top pedestal used by `TheaterTheme::SpotlightCenter` when lyrics are displayed below.
#[allow(clippy::too_many_arguments)]
fn paint_spotlight_pedestal(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    cols: &CoverColors,
    spectrum: &[f32; SPECTRUM_BANDS],
    is_liked: bool,
    is_reposted: bool,
    chrome_visibility: f32,
    pal: &SoundCloudPalette,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let art_sz = (bounds.height() - 92.0).clamp(76.0, 128.0);
    let ped_w = bounds.width().min(620.0);
    let ped_rect = Rect::from_min_size(
        vec2(bounds.center().x - ped_w * 0.5, bounds.min.y),
        vec2(ped_w, bounds.height()),
    );
    ui.in_rect("theater_spotlight_ped", ped_rect, |ui| {
        ui.spacing = 6.0;

        // Centered artwork with radial spotlight floor reflection
        let art_row = ui.allocate(vec2(ped_w, art_sz));
        let art_rect = Rect::from_center_size(art_row.center(), Vec2::splat(art_sz));
        {
            let op = ui.opacity;
            let mut p = ui.painter();
            p.shadow(
                Rect::from_center_size(
                    vec2(art_rect.center().x, art_rect.max.y + 2.0),
                    vec2(art_sz * 1.35, 18.0),
                ),
                Corner::Capsule,
                28.0,
                cols.lyric_aura.alpha(0.42 * op),
            );
            p.shadow(art_rect.translate(vec2(0.0, 6.0)), Corner::Radius(14.0), 20.0, Color::black(0.65));
        }
        let art_url = track.artwork_500();
        let mut clicked = false;
        ui.in_rect("spot_art", art_rect, |ui| {
            let (_, r) = paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(art_sz), 14.0, pal);
            clicked = r.clicked;
        });
        {
            let mut p = ui.painter();
            p.stroke(art_rect, Corner::Radius(14.0), 1.0, cols.cover_rim);
        }
        if clicked && !is_zen_locked(chrome_visibility) {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        // Centered title & artist + quick like/repost
        let title_w = ped_w.min(540.0);
        let title_style = TextStyle::new(20.0)
            .weight(Weight::Bold)
            .truncate(title_w)
            .align(TextAlign::Center);
        let title_row = ui.allocate(vec2(ped_w, 26.0));
        let title_layout = ui.layout_text(&track.title, &title_style);
        {
            let mut p = ui.painter();
            p.text_centered(title_row, &title_layout, Color::WHITE, 1.0);
        }

        let sub_row = ui.allocate(vec2(ped_w, 24.0));
        ui.row_in_rect("spot_sub_row", sub_row, |ui| {
            ui.spacing = 8.0;
            ui.spacer();
            static_text(
                ui,
                track.artist_name(),
                TextStyle::new(14.0).weight(Weight::Semibold).truncate(320.0),
                cols.artist_col,
            );
            if chrome_visibility > 0.05 {
                if icon_button_png(
                    ui,
                    assets,
                    if is_liked { AppIcon::HeartFilled } else { AppIcon::Heart },
                    Vec2::splat(24.0),
                    13.5,
                    if is_liked { SC_ORANGE } else { rgba8(200, 200, 214, 190) },
                    SC_ORANGE,
                    rgba8(255, 255, 255, 18),
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleLikeTrack(track.clone()));
                }
                if icon_button_png(
                    ui,
                    assets,
                    AppIcon::REPOST,
                    Vec2::splat(24.0),
                    13.0,
                    if is_reposted { SC_ORANGE } else { rgba8(200, 200, 214, 190) },
                    SC_ORANGE,
                    rgba8(255, 255, 255, 18),
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleRepostTrack(track.clone()));
                }
            }
            ui.spacer();
        });

        let spec_w = ped_w.min(340.0);
        let spec_row = ui.allocate(vec2(ped_w, 28.0));
        let spec_rect = Rect::from_center_size(spec_row.center(), vec2(spec_w, 26.0));
        paint_clean_spectrum(ui, spec_rect, spectrum, cols.spec_a, cols.spec_b, false);
    });
}

/// Ultra-minimal OLED header used by `TheaterTheme::MinimalFocus` so oversized 36px lyrics dominate.
#[allow(clippy::too_many_arguments)]
fn paint_minimal_header(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    cols: &CoverColors,
    spectrum: &[f32; SPECTRUM_BANDS],
    is_liked: bool,
    chrome_visibility: f32,
    pal: &SoundCloudPalette,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    ui.in_rect("theater_min_hdr", bounds, |ui| {
        ui.spacing = 6.0;
        let row_r = ui.allocate(vec2(bounds.width(), 60.0));
        ui.row_in_rect("theater_min_row", row_r, |ui| {
            ui.spacing = 14.0;
            let art_url = track.artwork_200();
            let (_, r) = paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(56.0), 10.0, pal);
            if r.clicked && !is_zen_locked(chrome_visibility) {
                actions.push(AppAction::CloseLyricsMode);
                actions.push(AppAction::OpenTrack(track.clone()));
            }
            let tw = (bounds.width() - 280.0).max(160.0);
            ui.vertical(tw, |ui| {
                ui.spacing = 2.0;
                if clickable_text(
                    ui,
                    &track.title,
                    TextStyle::new(17.0).weight(Weight::Bold).truncate(tw),
                    Color::WHITE,
                    Some(SC_ORANGE_HOVER),
                    false,
                )
                .clicked
                    && !is_zen_locked(chrome_visibility)
                {
                    actions.push(AppAction::CloseLyricsMode);
                    actions.push(AppAction::OpenTrack(track.clone()));
                }
                static_text(
                    ui,
                    track.artist_name(),
                    TextStyle::new(13.5).weight(Weight::Medium).truncate(tw),
                    cols.artist_col,
                );
            });
            ui.spacer();
            let mini_spec_r = ui.allocate(vec2(130.0, 26.0));
            paint_clean_spectrum(ui, mini_spec_r, spectrum, cols.spec_a, cols.spec_b, true);
            if chrome_visibility > 0.05 {
                if icon_button_png(
                    ui,
                    assets,
                    if is_liked { AppIcon::HeartFilled } else { AppIcon::Heart },
                    Vec2::splat(30.0),
                    15.5,
                    if is_liked { SC_ORANGE } else { rgba8(200, 200, 214, 190) },
                    SC_ORANGE,
                    rgba8(255, 255, 255, 18),
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleLikeTrack(track.clone()));
                }
            }
        });
        let op = ui.opacity;
        let mut p = ui.painter();
        p.line(
            vec2(bounds.min.x, bounds.max.y - 2.0),
            vec2(bounds.max.x, bounds.max.y - 2.0),
            1.0,
            cols.lyric_accent.alpha(0.14 * op),
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_artwork_column(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    theme: TheaterTheme,
    cols: &CoverColors,
    spectrum: &[f32; SPECTRUM_BANDS],
    vinyl_slide: f32,
    vinyl_angle: f32,
    now_time: f32,
    is_liked: bool,
    is_reposted: bool,
    centered: bool,
    chrome_visibility: f32,
    is_loading_lyrics: bool,
    pal: &SoundCloudPalette,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let text_align = if centered || theme == TheaterTheme::OrbitalHalo || theme == TheaterTheme::GlassCard {
        TextAlign::Center
    } else {
        TextAlign::Left
    };
    let text_w = if centered {
        bounds.width().clamp(260.0, 440.0)
    } else {
        bounds.width().clamp(240.0, 360.0)
    };

    let title_style = TextStyle::new(if centered { 25.0 } else { 22.0 })
        .weight(Weight::Bold)
        .wrap(text_w)
        .align(text_align);
    let artist_style = TextStyle::new(if centered { 16.0 } else { 15.0 })
        .weight(Weight::Semibold)
        .wrap(text_w)
        .align(text_align);
    let title_h = ui
        .layout_text(&track.title, &title_style)
        .size
        .y
        .clamp(28.0, 108.0);
    let artist_h = ui
        .layout_text(track.artist_name(), &artist_style)
        .size
        .y
        .clamp(20.0, 48.0);

    // OrbitalHalo has radial spectrum built around the circular artwork; PulseWave has panoramic backdrop spectrum!
    let inline_spec = !matches!(theme, TheaterTheme::OrbitalHalo | TheaterTheme::PulseWave);
    let spec_h = if !inline_spec {
        0.0
    } else if centered {
        56.0
    } else {
        44.0
    };
    let show_actions = chrome_visibility > 0.05;
    let actions_h = if show_actions { 36.0 } else { 0.0 };
    let orbital_pad = if theme == TheaterTheme::OrbitalHalo { 56.0 } else { 0.0 };
    let extra_h = title_h
        + artist_h
        + actions_h
        + spec_h
        + orbital_pad
        + 52.0
        + if is_loading_lyrics { 24.0 } else { 0.0 };

    let max_art = match theme {
        TheaterTheme::VinylTurntable => if centered { 286.0 } else { 246.0 },
        TheaterTheme::OrbitalHalo => if centered { 268.0 } else { 232.0 },
        TheaterTheme::GlassCard => if centered { 300.0 } else { 260.0 },
        _ => if centered { 340.0 } else { 300.0 },
    };
    let art_sz = bounds
        .width()
        .min(bounds.height() - extra_h)
        .clamp(156.0, max_art);

    let block_w = text_w.max(art_sz + if theme == TheaterTheme::VinylTurntable { art_sz * 0.36 } else { 0.0 });
    let block_h = art_sz + extra_h;
    let start_y = (bounds.center().y - block_h * 0.5).max(bounds.min.y + 4.0);
    let start_x = bounds.center().x - block_w * 0.5;
    let col_rect = Rect::from_min_size(vec2(start_x, start_y), vec2(block_w, block_h));

    // GlassCard theme wraps the entire hero artwork column inside a real GPU-blurred frosted Liquid Glass card!
    if theme == TheaterTheme::GlassCard {
        let card_rect = col_rect.expand2(vec2(24.0, 22.0));
        let op = ui.opacity;
        let mut p = ui.painter();
        p.shadow(
            card_rect.translate(vec2(0.0, 14.0)),
            Corner::Radius(28.0),
            36.0,
            Color::black(0.62 * op),
        );
        p.blur(card_rect, Corner::Radius(28.0), 26.0);
        p.gradient(
            card_rect,
            Corner::Radius(28.0),
            Color::white(0.09 * op),
            rgba8(8, 8, 14, 185).fade(op),
            vec2(0.0, 1.0),
        );
        p.stroke(
            card_rect,
            Corner::Radius(28.0),
            1.1,
            cols.lyric_accent.alpha(0.24 * op),
        );
    }

    ui.in_rect("lyrics_art_col", col_rect, |ui| {
        ui.spacing = 10.0;

        // 1. Artwork Presentation — uniquely crafted per Theater theme!
        let art_row_h = art_sz + orbital_pad;
        let art_row = ui.allocate(vec2(block_w, art_row_h));
        let art_x = match theme {
            TheaterTheme::VinylTurntable => {
                // Shift sleeve slightly left so emerging vinyl disc balances cleanly inside block_w
                let total_vinyl_w = art_sz + art_sz * 0.36 * vinyl_slide;
                if centered {
                    col_rect.center().x - total_vinyl_w * 0.5
                } else {
                    col_rect.min.x
                }
            }
            TheaterTheme::OrbitalHalo | TheaterTheme::GlassCard => col_rect.center().x - art_sz * 0.5,
            _ => {
                if centered {
                    col_rect.center().x - art_sz * 0.5
                } else {
                    col_rect.min.x
                }
            }
        };
        let art_y = art_row.center().y - art_sz * 0.5;
        let art_rect = Rect::from_min_size(vec2(art_x, art_y), Vec2::splat(art_sz));

        let art_corner = match theme {
            TheaterTheme::OrbitalHalo => art_sz * 0.5,
            TheaterTheme::EditorialSplit => 4.0,
            TheaterTheme::CinemaStage => 6.0,
            TheaterTheme::VinylTurntable => 8.0,
            _ => 18.0,
        };

        // Pre-artwork theme geometry (Vinyl record disc / Orbital 360° FFT rays / Editorial matte)
        let op = ui.opacity;
        match theme {
            TheaterTheme::VinylTurntable => {
                let disc_offset = art_sz * (0.14 + 0.32 * vinyl_slide);
                let disc_center = vec2(art_rect.center().x + disc_offset, art_rect.center().y);
                let disc_diam = art_sz * 0.94;
                let disc_r = disc_diam * 0.5;
                let disc_rect = Rect::from_center_size(disc_center, Vec2::splat(disc_diam));
                let mut p = ui.painter();
                // Vinyl shadow & glossy obsidian body
                p.shadow(disc_rect.translate(vec2(4.0, 10.0)), Corner::Capsule, 28.0, Color::black(0.75 * op));
                p.shadow(disc_rect, Corner::Capsule, 34.0, cols.orb_a.alpha(0.28 * op));
                p.fill(disc_rect, Corner::Capsule, rgba8(12, 12, 15, 250).fade(op));
                p.stroke(disc_rect, Corner::Capsule, 1.2, Color::white(0.14 * op));

                // Concentric analog record grooves
                for g in 1..=6 {
                    let inset = g as f32 * (disc_r * 0.10);
                    p.stroke(
                        disc_rect.shrink(inset),
                        Corner::Capsule,
                        0.8,
                        Color::white((0.05 + (g % 2) as f32 * 0.03) * op),
                    );
                }

                // Live spinning 33⅓ RPM light specular arcs across the vinyl surface!
                let sheen_r = disc_r * 0.72;
                p.arc(
                    disc_center,
                    sheen_r,
                    disc_r * 0.16,
                    vinyl_angle,
                    0.75,
                    Color::white(0.0),
                    cols.lyric_accent.alpha(0.18 * op),
                );
                p.arc(
                    disc_center,
                    sheen_r,
                    disc_r * 0.16,
                    vinyl_angle + std::f32::consts::PI,
                    0.75,
                    Color::white(0.0),
                    cols.lyric_accent.alpha(0.14 * op),
                );

                // Cover-colored center record label & metallic spindle dot
                let label_rect = Rect::from_center_size(disc_center, Vec2::splat(disc_diam * 0.34));
                p.fill(label_rect, Corner::Capsule, cols.orb_a.lerp(cols.orb_b, 0.35).alpha(0.92 * op));
                p.stroke(label_rect, Corner::Capsule, 1.2, cols.lyric_accent.alpha(0.55 * op));
                p.fill(
                    Rect::from_center_size(disc_center, Vec2::splat(disc_diam * 0.07)),
                    Corner::Capsule,
                    rgba8(6, 6, 9, 255).fade(op),
                );

                // Sleek metallic tonearm resting on outer vinyl groove when playing
                let pivot = vec2(disc_rect.max.x - disc_r * 0.08, disc_rect.min.y + disc_r * 0.14);
                let stylus = vec2(
                    disc_center.x + disc_r * (0.64 - 0.12 * vinyl_slide),
                    disc_center.y + disc_r * 0.28,
                );
                p.line(pivot, stylus, 2.6, rgba8(210, 214, 224, 185).fade(op));
                p.fill(
                    Rect::from_center_size(pivot, Vec2::splat(11.0)),
                    Corner::Capsule,
                    rgba8(190, 194, 206, 220).fade(op),
                );
                p.fill(
                    Rect::from_center_size(stylus, Vec2::splat(6.0)),
                    Corner::Capsule,
                    cols.lyric_accent.alpha(0.92 * op),
                );
            }
            TheaterTheme::OrbitalHalo => {
                // 360-degree live radial harmonic FFT rays orbiting around the circular cover medallion!
                let center = art_rect.center();
                let base_r = art_sz * 0.5 + 8.0;
                let max_ray = 34.0_f32;
                let mut p = ui.painter();

                // Soft glowing orbital rings & rotating satellite arcs
                p.shadow(
                    Rect::from_center_size(center, Vec2::splat(art_sz + 32.0)),
                    Corner::Capsule,
                    48.0,
                    cols.lyric_aura.alpha(0.32 * op),
                );
                p.stroke(
                    Rect::from_center_size(center, Vec2::splat((base_r + 14.0) * 2.0)),
                    Corner::Capsule,
                    0.9,
                    cols.lyric_accent.alpha(0.14 * op),
                );
                p.arc(
                    center,
                    base_r + 22.0,
                    1.6,
                    now_time * 0.35,
                    1.15,
                    cols.spec_a.alpha(0.0),
                    cols.spec_a.alpha(0.42 * op),
                );
                p.arc(
                    center,
                    base_r + 22.0,
                    1.6,
                    now_time * 0.35 + std::f32::consts::PI,
                    1.15,
                    cols.spec_b.alpha(0.0),
                    cols.spec_b.alpha(0.42 * op),
                );

                let rays = 36usize;
                for i in 0..rays {
                    let ang = (i as f32 / rays as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                    // Mirror spectrum cleanly across left & right hemispheres
                    let half = rays / 2;
                    let mir = if i < half { i } else { rays - 1 - i };
                    let band = ((mir * (SPECTRUM_BANDS - 1)) / half.max(1)).min(SPECTRUM_BANDS - 1);
                    let val = spectrum[band].clamp(0.0, 1.0);
                    let len = 4.0 + val * max_ray;
                    let dir = vec2(ang.cos(), ang.sin());
                    let ray_col = cols
                        .spec_a
                        .lerp(cols.spec_b, mir as f32 / half.max(1) as f32)
                        .lerp(Color::WHITE, val * 0.35)
                        .alpha((0.32 + val * 0.68) * op);
                    p.line(center + dir * base_r, center + dir * (base_r + len), 3.2, ray_col);
                }
            }
            TheaterTheme::EditorialSplit => {
                // Museum gallery passe-partout dark matte frame around crisp cover print
                let matte = art_rect.expand(11.0);
                let mut p = ui.painter();
                p.shadow(matte.translate(vec2(0.0, 12.0)), Corner::Radius(6.0), 28.0, Color::black(0.75 * op));
                p.fill(matte, Corner::Radius(6.0), rgba8(12, 12, 16, 235).fade(op));
                p.stroke(matte, Corner::Radius(6.0), 1.0, cols.lyric_accent.alpha(0.24 * op));
            }
            TheaterTheme::CinemaStage => {
                // Double-matted theatrical movie-poster frame
                let frame = art_rect.expand(7.0);
                let mut p = ui.painter();
                p.shadow(frame.translate(vec2(0.0, 14.0)), Corner::Radius(8.0), 40.0, cols.lyric_aura.alpha(0.36 * op));
                p.fill(frame, Corner::Radius(8.0), rgba8(5, 5, 8, 240).fade(op));
                p.stroke(frame, Corner::Radius(8.0), 1.2, cols.lyric_accent.alpha(0.30 * op));
            }
            _ => {
                let mut p = ui.painter();
                p.shadow(
                    art_rect.translate(vec2(0.0, 14.0)),
                    Corner::Radius(art_corner),
                    44.0,
                    cols.lyric_aura.alpha(0.34 * op),
                );
                p.shadow(
                    art_rect.translate(vec2(0.0, 8.0)),
                    Corner::Radius(art_corner),
                    24.0,
                    Color::black(0.68 * op),
                );
            }
        }

        // Paint the actual high-res cover artwork
        let art_url = track.artwork_500();
        let mut art_clicked = false;
        ui.in_rect("lyrics_art_box", art_rect, |ui| {
            let (_, art_resp) = paint_artwork(
                ui,
                images,
                art_url.as_deref(),
                Vec2::splat(art_sz),
                art_corner,
                pal,
            );
            art_clicked = art_resp.clicked;
        });
        {
            let mut p = ui.painter();
            let corner_shape = if theme == TheaterTheme::OrbitalHalo {
                Corner::Capsule
            } else {
                Corner::Radius(art_corner)
            };
            p.stroke(art_rect, corner_shape, 1.1, cols.cover_rim);
        }
        if art_clicked && !is_zen_locked(chrome_visibility) {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        ui.space(4.0);

        // 2. Wrapped Track Title
        let title_x = if text_align == TextAlign::Center {
            col_rect.center().x - text_w * 0.5
        } else {
            art_rect.min.x
        };
        let title_row = ui.allocate(vec2(block_w, title_h));
        let title_box = Rect::from_min_size(vec2(title_x, title_row.min.y), vec2(text_w, title_h));
        let title_resp = ui.interact(ui.make_id("lyrics_track_title"), title_box, Sense::Click);
        if title_resp.hovered && !is_zen_locked(chrome_visibility) {
            ui.ctx.set_cursor_pointer();
        }
        let title_layout = ui.layout_text(&track.title, &title_style);
        {
            let mut p = ui.painter();
            p.text(
                title_box.min,
                &title_layout,
                if title_resp.hovered && !is_zen_locked(chrome_visibility) {
                    cols.lyric_accent
                } else {
                    Color::WHITE
                },
            );
        }
        if title_resp.clicked && !is_zen_locked(chrome_visibility) {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        // 3. Wrapped Artist Name (+ Editorial accent underline rule)
        let artist_row = ui.allocate(vec2(block_w, artist_h));
        let artist_box =
            Rect::from_min_size(vec2(title_x, artist_row.min.y), vec2(text_w, artist_h));
        let artist_resp = ui.interact(ui.make_id("lyrics_track_artist"), artist_box, Sense::Click);
        if artist_resp.hovered && !is_zen_locked(chrome_visibility) {
            ui.ctx.set_cursor_pointer();
        }
        let artist_layout = ui.layout_text(track.artist_name(), &artist_style);
        {
            let op = ui.opacity;
            let mut p = ui.painter();
            p.text(
                artist_box.min,
                &artist_layout,
                if artist_resp.hovered && !is_zen_locked(chrome_visibility) {
                    Color::WHITE
                } else {
                    cols.artist_col
                },
            );
            if theme == TheaterTheme::EditorialSplit {
                let rule_x = if text_align == TextAlign::Center {
                    col_rect.center().x - 24.0
                } else {
                    art_rect.min.x
                };
                p.fill(
                    Rect::from_min_size(vec2(rule_x, artist_box.max.y + 4.0), vec2(48.0, 2.0)),
                    Corner::Capsule,
                    cols.lyric_accent.alpha(0.65 * op),
                );
            }
        }
        if artist_resp.clicked && !is_zen_locked(chrome_visibility) {
            if let Some(ref u) = track.user {
                actions.push(AppAction::CloseLyricsMode);
                actions.push(AppAction::OpenUser(u.clone()));
            }
        }

        // 4. Compact Like & Repost buttons (smoothly hidden in Zen Hide-UI mode)
        if show_actions {
            let actions_r = ui.allocate(vec2(block_w, 32.0));
            let prev_op = ui.opacity;
            ui.opacity *= chrome_visibility;
            let center_btns = text_align == TextAlign::Center;
            let row_bounds = if center_btns {
                actions_r
            } else {
                Rect {
                    min: vec2(art_rect.min.x, actions_r.min.y),
                    max: actions_r.max,
                }
            };
            ui.row_in_rect("lyrics_art_actions", row_bounds, |ui| {
                ui.spacing = 10.0;
                if center_btns {
                    ui.spacer();
                }
                if icon_button_png(
                    ui,
                    assets,
                    if is_liked { AppIcon::HeartFilled } else { AppIcon::Heart },
                    Vec2::splat(30.0),
                    16.0,
                    if is_liked { SC_ORANGE } else { rgba8(200, 200, 214, 200) },
                    SC_ORANGE,
                    rgba8(255, 255, 255, 20),
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleLikeTrack(track.clone()));
                }

                if icon_button_png(
                    ui,
                    assets,
                    AppIcon::REPOST,
                    Vec2::splat(30.0),
                    15.5,
                    if is_reposted { SC_ORANGE } else { rgba8(200, 200, 214, 200) },
                    SC_ORANGE,
                    rgba8(255, 255, 255, 20),
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleRepostTrack(track.clone()));
                }
                if center_btns {
                    ui.spacer();
                }
            });
            ui.opacity = prev_op;
        }

        // 5. Theme-styled inline FFT Frequency Spectrum (when not orbital or panoramic backdrop)
        if inline_spec {
            let spec_w = if text_align == TextAlign::Center {
                block_w.clamp(240.0, 380.0)
            } else {
                art_sz.min(block_w)
            };
            let spec_row = ui.allocate(vec2(block_w, spec_h));
            let spec_x = if text_align == TextAlign::Center {
                col_rect.center().x - spec_w * 0.5
            } else {
                art_rect.min.x
            };
            let spec_rect = Rect::from_min_size(vec2(spec_x, spec_row.min.y), vec2(spec_w, spec_h));
            let minimalist = matches!(
                theme,
                TheaterTheme::EditorialSplit | TheaterTheme::VinylTurntable | TheaterTheme::MinimalFocus
            );
            paint_clean_spectrum(ui, spec_rect, spectrum, cols.spec_a, cols.spec_b, minimalist);
        }

        // 6. Discreet tiny spinner ONLY while fetching lyrics
        if is_loading_lyrics {
            let sp_row = ui.allocate(vec2(block_w, 20.0));
            ui.row_in_rect("lyrics_subtle_loading", sp_row, |ui| {
                if text_align == TextAlign::Center {
                    ui.spacer();
                }
                ui.add(Spinner::new().size(14.0));
                if text_align == TextAlign::Center {
                    ui.spacer();
                }
            });
        }
    });
}

fn is_zen_locked(chrome_visibility: f32) -> bool {
    chrome_visibility < 0.15
}

/// Crisp GPU SDF capsule FFT frequency spectrum visualizer colored strictly from the cover art.
fn paint_clean_spectrum(
    ui: &mut Ui,
    bounds: Rect,
    spectrum: &[f32; SPECTRUM_BANDS],
    col_left: Color,
    col_right: Color,
    thin_minimal: bool,
) {
    let n = SPECTRUM_BANDS;
    let gap = if thin_minimal { 4.5_f32 } else { 3.5_f32 };
    let total_gap = gap * (n - 1) as f32;
    let bar_w = if thin_minimal {
        ((bounds.width() - total_gap) / n as f32).clamp(2.0, 3.2)
    } else {
        ((bounds.width() - total_gap) / n as f32).clamp(3.0, 10.0)
    };
    let used_w = bar_w * n as f32 + total_gap;
    let start_x = bounds.center().x - used_w * 0.5;
    let axis_y = if thin_minimal {
        bounds.center().y
    } else {
        bounds.min.y + bounds.height() * 0.68
    };
    let max_up = if thin_minimal {
        (bounds.height() * 0.44).max(8.0)
    } else {
        (axis_y - bounds.min.y - 3.0).max(10.0)
    };
    let max_down = if thin_minimal {
        max_up
    } else {
        (bounds.max.y - axis_y - 2.0).max(5.0)
    };

    let mut wave = [0.0_f32; SPECTRUM_BANDS];
    for i in 0..n {
        let prev = if i > 0 { spectrum[i - 1] } else { spectrum[i] };
        let next = if i + 1 < n { spectrum[i + 1] } else { spectrum[i] };
        wave[i] = (prev * 0.16 + spectrum[i] * 0.68 + next * 0.16).clamp(0.0, 1.0);
    }

    let op = ui.opacity;
    let mut p = ui.painter();

    for (i, &val) in wave.iter().enumerate() {
        let t = i as f32 / (n - 1).max(1) as f32;
        let x = start_x + i as f32 * (bar_w + gap);

        let base_col = col_left.lerp(col_right, t);
        let peak_col = base_col.lerp(Color::WHITE, (val * 0.42).clamp(0.0, 0.42));

        if thin_minimal {
            let h = (2.5 + val * max_up).max(2.5);
            let r = Rect::from_min_size(vec2(x, axis_y - h), vec2(bar_w, h * 2.0));
            p.fill(r, Corner::Capsule, peak_col.alpha((0.28 + val * 0.70) * op));
        } else {
            let up_h = (3.0 + val * max_up).max(3.0);
            let down_h = (1.8 + val * max_down).max(1.8);
            let up_rect = Rect::from_min_size(vec2(x, axis_y - up_h), vec2(bar_w, up_h));
            let down_rect = Rect::from_min_size(vec2(x, axis_y + 1.5), vec2(bar_w, down_h));
            if val > 0.25 {
                p.shadow(
                    up_rect,
                    Corner::Capsule,
                    9.0,
                    base_col.alpha((val - 0.20) * 0.28 * op),
                );
            }
            p.fill(up_rect, Corner::Capsule, peak_col.alpha((0.32 + val * 0.68) * op));
            p.fill(
                down_rect,
                Corner::Capsule,
                base_col.alpha((0.10 + val * 0.22) * op),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_compact_header(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    cols: &CoverColors,
    spectrum: &[f32; SPECTRUM_BANDS],
    is_liked: bool,
    chrome_visibility: f32,
    pal: &SoundCloudPalette,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    ui.in_rect("lyrics_compact_hdr", bounds, |ui| {
        ui.spacing = 8.0;
        let row_r = ui.allocate(vec2(bounds.width(), 90.0));
        ui.row_in_rect("lyrics_compact_row", row_r, |ui| {
            ui.spacing = 14.0;
            let art_url = track.artwork_200();
            paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(80.0), 12.0, pal);
            let tw = (bounds.width() - 160.0).max(120.0);
            ui.vertical(tw, |ui| {
                ui.spacing = 4.0;
                if clickable_text(
                    ui,
                    &track.title,
                    TextStyle::new(18.0).weight(Weight::Bold).wrap(tw),
                    Color::WHITE,
                    Some(cols.lyric_accent),
                    false,
                )
                .clicked
                {
                    actions.push(AppAction::CloseLyricsMode);
                    actions.push(AppAction::OpenTrack(track.clone()));
                }
                static_text(
                    ui,
                    track.artist_name(),
                    TextStyle::new(14.0).weight(Weight::Medium).wrap(tw),
                    cols.artist_col,
                );
            });
            ui.spacer();
            if chrome_visibility > 0.05 {
                if icon_button_png(
                    ui,
                    assets,
                    if is_liked { AppIcon::HeartFilled } else { AppIcon::Heart },
                    Vec2::splat(32.0),
                    17.0,
                    if is_liked { SC_ORANGE } else { rgba8(200, 200, 214, 200) },
                    SC_ORANGE,
                    rgba8(255, 255, 255, 20),
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleLikeTrack(track.clone()));
                }
            }
        });
        let spec_r = ui.allocate(vec2(bounds.width(), 42.0));
        paint_clean_spectrum(ui, spec_r, spectrum, cols.spec_a, cols.spec_b, false);
    });
}

#[derive(Clone, Copy)]
struct LyricRenderStyle {
    font_size: f32,
    centered: bool,
    glass_panel: bool,
}

#[allow(clippy::too_many_arguments)]
fn paint_lyrics_panel(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    actual_duration_secs: f64,
    cols: &CoverColors,
    style_cfg: LyricRenderStyle,
    view_state: &mut LyricsViewState,
    assets: &mut Assets,
    i18n: I18n,
    actions: &mut Vec<AppAction>,
) {
    let inner_bounds = if style_cfg.glass_panel {
        let op = ui.opacity;
        let mut p = ui.painter();
        p.shadow(
            bounds.translate(vec2(0.0, 12.0)),
            Corner::Radius(26.0),
            34.0,
            Color::black(0.45 * op),
        );
        p.blur(bounds, Corner::Radius(26.0), 22.0);
        p.gradient(
            bounds,
            Corner::Radius(26.0),
            Color::white(0.06 * op),
            rgba8(6, 6, 12, 162).fade(op),
            vec2(0.0, 1.0),
        );
        p.stroke(
            bounds,
            Corner::Radius(26.0),
            1.0,
            cols.lyric_accent.alpha(0.18 * op),
        );
        bounds.shrink2(vec2(14.0, 10.0))
    } else {
        bounds
    };

    if lyrics.has_synced() {
        paint_synced_lyrics_stream(
            ui,
            inner_bounds,
            lyrics,
            position_secs,
            actual_duration_secs,
            cols,
            style_cfg,
            view_state,
            assets,
            actions,
        );
    } else if lyrics.has_plain() {
        paint_plain_lyrics_stream(ui, inner_bounds, lyrics, cols, style_cfg, view_state, i18n);
    }
}

struct WrappedRow {
    words: Vec<(usize, f32, f32)>,
    width: f32,
    height: f32,
}

fn wrap_lyric_words(
    ui: &mut Ui,
    words: &[LyricWord],
    style: &TextStyle,
    max_w: f32,
) -> (Vec<WrappedRow>, f32) {
    let space_w = ui.layout_text(" ", style).size.x.max(8.0);
    let line_h = (style.size * 1.34).max(32.0);
    let mut rows: Vec<WrappedRow> = Vec::new();
    let mut cur_row: Vec<(usize, f32, f32)> = Vec::new();
    let mut x = 0.0_f32;

    for (idx, word) in words.iter().enumerate() {
        let w = ui.layout_text(&word.text, style).size.x;
        if !cur_row.is_empty() && x + w > max_w {
            let row_w = (x - space_w).max(0.0);
            rows.push(WrappedRow {
                words: std::mem::take(&mut cur_row),
                width: row_w,
                height: line_h,
            });
            x = 0.0;
        }
        cur_row.push((idx, x, w));
        x += w + space_w;
    }
    if !cur_row.is_empty() {
        let row_w = (x - space_w).max(0.0);
        rows.push(WrappedRow {
            words: cur_row,
            width: row_w,
            height: line_h,
        });
    }
    let total_h = (rows.len().max(1) as f32) * line_h;
    (rows, total_h)
}

#[inline]
fn smoothstep01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

enum LyricFlowItem {
    Line(usize),
    MusicPause { start: f64, end: f64 },
}

#[allow(clippy::too_many_arguments)]
fn paint_synced_lyrics_stream(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    actual_duration_secs: f64,
    cols: &CoverColors,
    style_cfg: LyricRenderStyle,
    view_state: &mut LyricsViewState,
    assets: &mut Assets,
    actions: &mut Vec<AppAction>,
) {
    let aligned_lyric_pos =
        lyrics.playback_to_lyric_time(position_secs + 0.07, actual_duration_secs);
    let max_text_w = (bounds.width() - 48.0).max(220.0);

    let mut flow: Vec<LyricFlowItem> = Vec::with_capacity(lyrics.synced.len() + 10);
    if let Some(first) = lyrics.synced.first() {
        if first.time_secs >= 2.2 {
            flow.push(LyricFlowItem::MusicPause {
                start: 0.0,
                end: first.time_secs,
            });
        }
    }
    for (i, line) in lyrics.synced.iter().enumerate() {
        flow.push(LyricFlowItem::Line(i));
        if let Some(next) = lyrics.synced.get(i + 1) {
            if next.time_secs - line.end_secs >= 3.4 {
                flow.push(LyricFlowItem::MusicPause {
                    start: line.end_secs,
                    end: next.time_secs,
                });
            }
        }
    }
    if let Some(last) = lyrics.synced.last() {
        flow.push(LyricFlowItem::MusicPause {
            start: last.end_secs,
            end: f64::INFINITY,
        });
    }

    let mut active_flow_idx: Option<usize> = None;
    for (fi, item) in flow.iter().enumerate() {
        match *item {
            LyricFlowItem::MusicPause { start, end } => {
                if aligned_lyric_pos >= start && aligned_lyric_pos < end {
                    active_flow_idx = Some(fi);
                    break;
                }
            }
            LyricFlowItem::Line(li) => {
                let line = &lyrics.synced[li];
                let next_start = lyrics
                    .synced
                    .get(li + 1)
                    .map(|n| n.time_secs)
                    .unwrap_or(line.end_secs);
                let has_pause_after = lyrics
                    .synced
                    .get(li + 1)
                    .map(|n| n.time_secs - line.end_secs >= 3.4)
                    .unwrap_or(true);
                let line_window_end = if has_pause_after {
                    line.end_secs
                } else {
                    next_start
                };
                if aligned_lyric_pos + 0.06 >= line.time_secs && aligned_lyric_pos < line_window_end
                {
                    active_flow_idx = Some(fi);
                    break;
                }
            }
        }
    }
    if active_flow_idx.is_none() {
        if let Some(last) = lyrics.synced.last() {
            if aligned_lyric_pos >= last.end_secs && !flow.is_empty() {
                active_flow_idx = Some(flow.len() - 1);
            }
        }
    }

    let base_style = TextStyle::new(style_cfg.font_size).weight(Weight::Bold);
    let pad_top = bounds.height() * 0.35;
    let pad_bottom = bounds.height() * 0.50;
    let line_gap = 32.0_f32;

    struct MeasuredFlow {
        y: f32,
        height: f32,
        rows: Vec<WrappedRow>,
    }

    let mut measured: Vec<MeasuredFlow> = Vec::with_capacity(flow.len());
    let mut cursor_y = pad_top;
    for (fi, item) in flow.iter().enumerate() {
        let is_active = active_flow_idx == Some(fi);
        match *item {
            LyricFlowItem::Line(li) => {
                let (rows, h) =
                    wrap_lyric_words(ui, &lyrics.synced[li].words, &base_style, max_text_w * 0.88);
                measured.push(MeasuredFlow {
                    y: cursor_y,
                    height: h,
                    rows,
                });
                cursor_y += h + line_gap;
            }
            LyricFlowItem::MusicPause { .. } => {
                let pause_act = ui.ctx.animate_bool(
                    Id::new(("lyric_pause_act", fi)),
                    is_active,
                    Tuning::new(0.48, 0.94),
                );
                let h = 24.0 + pause_act * 26.0;
                measured.push(MeasuredFlow {
                    y: cursor_y,
                    height: h,
                    rows: Vec::new(),
                });
                cursor_y += h + 16.0 + pause_act * 10.0;
            }
        }
    }
    let total_content_h = cursor_y + pad_bottom;
    let max_scroll = (total_content_h - bounds.height()).max(0.0);

    // Silky spring-damped scrolling for BOTH manual mouse-wheel browsing AND automatic playback glide!
    let pointer_in_bounds = ui
        .ctx
        .input
        .pointer
        .map(|pos| bounds.contains(pos))
        .unwrap_or(false);
    let was_browsing = ui.ctx.time < view_state.manual_scroll_until;
    if pointer_in_bounds && ui.ctx.input.scroll.y.abs() > 0.01 {
        if !was_browsing {
            view_state.manual_scroll_target = view_state.scroll_y;
        }
        view_state.manual_scroll_target =
            (view_state.manual_scroll_target - ui.ctx.input.scroll.y * 1.45).clamp(0.0, max_scroll);
        view_state.manual_scroll_until = ui.ctx.time + 4.5;
        ui.ctx.request_repaint();
    }

    let browsing_manually = ui.ctx.time < view_state.manual_scroll_until;
    let auto_target = if let Some(idx) = active_flow_idx {
        let m = &measured[idx];
        (m.y + m.height * 0.5 - bounds.height() * 0.38).clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let (scroll_target, scroll_tuning) = if browsing_manually {
        (
            view_state.manual_scroll_target.clamp(0.0, max_scroll),
            Tuning::new(0.24, 0.94),
        )
    } else {
        (auto_target, Tuning::new(0.62, 0.96))
    };

    if view_state
        .scroll_spring
        .step(scroll_target, ui.ctx.tuning(scroll_tuning), ui.ctx.dt)
    {
        ui.ctx.request_repaint();
    }
    view_state.scroll_y = view_state.scroll_spring.value.clamp(0.0, max_scroll);

    let clip_rect = if style_cfg.glass_panel {
        bounds
    } else {
        Rect {
            min: vec2(
                ui.ctx.screen.min.x,
                (bounds.min.y - 72.0).max(ui.ctx.screen.min.y),
            ),
            max: vec2(
                ui.ctx.screen.max.x,
                (bounds.max.y + 36.0).min(ui.ctx.screen.max.y),
            ),
        }
    };
    let hit_clip_rect = bounds;
    let fade_h = 84.0_f32.min(bounds.height() * 0.24);
    let base_x = bounds.min.x + 20.0;
    let center_x = bounds.center().x;
    let music_icon_id = assets.icon_id(ui.ctx, AppIcon::Music);
    let now_time = ui.ctx.time as f32;

    for (fi, (item, m)) in flow.iter().zip(measured.iter()).enumerate() {
        let screen_y = bounds.min.y + m.y - view_state.scroll_y;
        if screen_y + m.height < bounds.min.y - 190.0 || screen_y > bounds.max.y + 70.0 {
            continue;
        }

        let is_active = active_flow_idx == Some(fi);
        let is_past = active_flow_idx.map(|a| fi < a).unwrap_or(false);

        let line_center_y = screen_y + m.height * 0.5;
        let top_fade = ((line_center_y - bounds.min.y) / fade_h).clamp(0.0, 1.0);
        let bot_fade = ((bounds.max.y - line_center_y) / fade_h).clamp(0.0, 1.0);
        let edge_fade = (top_fade * bot_fade).clamp(0.0, 1.0);

        match *item {
            LyricFlowItem::MusicPause { start, end } => {
                let pause_vis = ui.ctx.animate_bool(
                    Id::new(("lyric_pause_vis", fi)),
                    is_active,
                    Tuning::new(0.45, 0.94),
                );
                let note_start_x = if style_cfg.centered {
                    center_x - 50.0
                } else {
                    base_x + 4.0
                };
                if pause_vis > 0.02 {
                    let prog = if end.is_finite() {
                        let span = (end - start).max(0.5);
                        ((aligned_lyric_pos - start) / span).clamp(0.0, 1.0) as f32
                    } else {
                        0.5 + 0.5 * (now_time * 0.7).sin()
                    };
                    paint_music_pause_notes(
                        ui,
                        clip_rect,
                        music_icon_id,
                        note_start_x,
                        line_center_y,
                        prog,
                        now_time,
                        cols.lyric_accent,
                        cols.lyric_aura,
                        pause_vis * edge_fade * ui.opacity,
                    );
                } else if !is_past && end.is_finite() {
                    let ir = Rect::from_center_size(
                        vec2(if style_cfg.centered { center_x } else { base_x + 12.0 }, line_center_y),
                        Vec2::splat(16.0),
                    );
                    let mut p = ui.ctx.painter(ui.layer, clip_rect);
                    p.image(
                        ir,
                        0.0,
                        music_icon_id,
                        FULL_UV,
                        cols.lyric_accent.alpha(0.20 * edge_fade * ui.opacity),
                    );
                }
            }
            LyricFlowItem::Line(li) => {
                let line = &lyrics.synced[li];
                let line_rect = Rect::from_min_size(
                    vec2(base_x - 8.0, screen_y - 4.0),
                    vec2(max_text_w + 16.0, m.height + 8.0),
                );
                let resp = ui.ctx.interact(
                    Id::new(("lyric_line_hit", li)),
                    line_rect,
                    hit_clip_rect,
                    ui.layer,
                    Sense::Click,
                );
                if resp.hovered {
                    ui.ctx.set_cursor_pointer();
                }
                if resp.clicked {
                    let seek_secs =
                        lyrics.lyric_to_playback_time(line.time_secs, actual_duration_secs);
                    actions.push(AppAction::Seek(seek_secs));
                    view_state.manual_scroll_until = 0.0;
                }

                let focus_t = ui.ctx.animate_bool(
                    Id::new(("lyric_line_focus", li)),
                    is_active,
                    Tuning::new(0.46, 0.92),
                );
                let past_fade_keep = ui.ctx.animate_bool(
                    Id::new(("lyric_line_past_keep", li)),
                    !is_past,
                    Tuning::new(0.82, 0.96),
                );
                let browse_reveal = ui.ctx.animate_bool(
                    Id::new(("lyric_line_browse_vis", li)),
                    browsing_manually,
                    Tuning::new(0.32, 0.94),
                );
                let hov_t = ui.ctx.animate_bool(
                    Id::new(("lyric_line_hov", li)),
                    resp.hovered,
                    Tuning::SNAP,
                );

                if hov_t > 0.02 && !is_active {
                    let mut p = ui.ctx.painter(ui.layer, clip_rect);
                    p.fill(
                        line_rect,
                        Corner::Radius(14.0),
                        Color::white(0.06 * hov_t * edge_fade * ui.opacity),
                    );
                }

                let scale_origin_x = if style_cfg.centered { center_x } else { base_x };

                if is_active {
                    let post_word_secs = (aligned_lyric_pos - line.end_secs).max(0.0) as f32;
                    let breath_soften = smoothstep01((post_word_secs - 0.25) / 1.8) * 0.16;
                    paint_active_line_cover_colored_words(
                        ui,
                        clip_rect,
                        line,
                        &m.rows,
                        base_x,
                        center_x,
                        style_cfg.centered,
                        screen_y,
                        &base_style,
                        aligned_lyric_pos,
                        focus_t,
                        cols.lyric_accent,
                        cols.lyric_aura,
                        (1.0 - breath_soften) * edge_fade * ui.opacity,
                    );
                } else if is_past {
                    let smooth_fade = past_fade_keep * past_fade_keep * 0.86;
                    let browse_floor = browse_reveal * 0.48;
                    let visibility =
                        smooth_fade.max(browse_floor).max(hov_t * 0.88).clamp(0.0, 0.95);

                    if visibility > 0.005 {
                        let line_scale = 0.90 + 0.22 * focus_t;
                        let scale_origin = vec2(scale_origin_x, screen_y + m.height * 0.5);
                        let col = cols
                            .lyric_accent
                            .lerp(Color::WHITE, 0.30)
                            .alpha(visibility * edge_fade * ui.opacity);
                        let mut row_y = screen_y;
                        for row in &m.rows {
                            let row_origin_x = if style_cfg.centered {
                                center_x - row.width * 0.5
                            } else {
                                base_x
                            };
                            for &(w_idx, x_off, _) in &row.words {
                                let word = &line.words[w_idx];
                                let layout = ui.ctx.text.layout(&word.text, &base_style);
                                let mut p = ui.ctx.painter(ui.layer, clip_rect);
                                p.text_scaled(
                                    vec2(row_origin_x + x_off, row_y),
                                    &layout,
                                    col,
                                    line_scale,
                                    scale_origin,
                                );
                            }
                            row_y += row.height;
                        }
                    }
                } else {
                    let dist = match active_flow_idx {
                        Some(a) => fi.saturating_sub(a),
                        None => fi + 1,
                    };
                    let base_alpha =
                        (0.42 - (dist.saturating_sub(1) as f32) * 0.055).clamp(0.14, 0.42);
                    let col = Color::WHITE.alpha(
                        ((base_alpha + browse_reveal * 0.14 + hov_t * 0.46).min(0.92))
                            * edge_fade
                            * ui.opacity,
                    );
                    let line_scale = 0.90 + 0.22 * focus_t;
                    let scale_origin = vec2(scale_origin_x, screen_y + m.height * 0.5);
                    let mut row_y = screen_y;
                    for row in &m.rows {
                        let row_origin_x = if style_cfg.centered {
                            center_x - row.width * 0.5
                        } else {
                            base_x
                        };
                        for &(w_idx, x_off, _) in &row.words {
                            let word = &line.words[w_idx];
                            let layout = ui.ctx.text.layout(&word.text, &base_style);
                            let mut p = ui.ctx.painter(ui.layer, clip_rect);
                            p.text_scaled(
                                vec2(row_origin_x + x_off, row_y),
                                &layout,
                                col,
                                line_scale,
                                scale_origin,
                            );
                        }
                        row_y += row.height;
                    }
                }
            }
        }
    }

    paint_smooth_scrollbar_indicator(
        ui,
        bounds,
        view_state.scroll_y,
        max_scroll,
        total_content_h,
        browsing_manually,
        cols.lyric_accent,
    );
}

fn paint_smooth_scrollbar_indicator(
    ui: &mut Ui,
    bounds: Rect,
    scroll_y: f32,
    max_scroll: f32,
    total_content_h: f32,
    active: bool,
    accent: Color,
) {
    if max_scroll <= 10.0 {
        return;
    }
    let vis = ui.ctx.animate_bool(
        Id::new("lyrics_scrollbar_vis"),
        active,
        Tuning::new(0.28, 0.94),
    );
    if vis <= 0.02 {
        return;
    }
    let track_h = (bounds.height() - 36.0).max(40.0);
    let thumb_h =
        ((bounds.height() / total_content_h.max(1.0)) * track_h).clamp(28.0, track_h * 0.55);
    let frac = (scroll_y / max_scroll).clamp(0.0, 1.0);
    let thumb_y = bounds.min.y + 18.0 + frac * (track_h - thumb_h);
    let thumb_r = Rect::from_min_size(vec2(bounds.max.x - 6.0, thumb_y), vec2(3.5, thumb_h));
    let mut p = ui.ctx.painter(ui.layer, bounds);
    p.fill(
        thumb_r,
        Corner::Capsule,
        accent.alpha(0.42 * vis * ui.opacity),
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_music_pause_notes(
    ui: &mut Ui,
    clip_rect: Rect,
    music_icon_id: ImageId,
    start_x: f32,
    center_y: f32,
    pause_progress: f32,
    time_secs: f32,
    accent: Color,
    aura: Color,
    alpha_mul: f32,
) {
    let mut p = ui.ctx.painter(ui.layer, clip_rect);
    for idx in 0..3 {
        let phase = time_secs * 3.1 - idx as f32 * 0.85;
        let pulse = 0.5 + 0.5 * phase.sin();
        let seq_lit = smoothstep01((pause_progress * 3.2 - idx as f32 * 0.85).clamp(0.0, 1.0));
        let energy = (0.35 + 0.45 * pulse + 0.20 * seq_lit).clamp(0.25, 1.0);
        let sz = 21.0 + energy * 5.0;
        let bob_y = (phase).sin() * 3.0;
        let cx = start_x + 16.0 + idx as f32 * 34.0;
        let cy = center_y - bob_y;
        let r = Rect::from_center_size(vec2(cx, cy), Vec2::splat(sz));

        p.shadow(
            r,
            Corner::Capsule,
            16.0,
            aura.alpha(0.28 * energy * alpha_mul),
        );
        p.image(r, 0.0, music_icon_id, FULL_UV, accent.alpha(energy * alpha_mul));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_active_line_cover_colored_words(
    ui: &mut Ui,
    clip_rect: Rect,
    line: &LyricLine,
    rows: &[WrappedRow],
    origin_x: f32,
    center_x: f32,
    centered: bool,
    origin_y: f32,
    style: &TextStyle,
    pos_secs: f64,
    focus_t: f32,
    lyric_accent: Color,
    lyric_aura: Color,
    alpha_mul: f32,
) {
    let total_h: f32 = rows.iter().map(|r| r.height).sum();
    let line_scale = 0.90 + 0.22 * focus_t;
    let scale_origin = vec2(
        if centered { center_x } else { origin_x },
        origin_y + total_h * 0.5,
    );

    let mut row_y = origin_y;
    for row in rows {
        let row_origin_x = if centered {
            center_x - row.width * 0.5
        } else {
            origin_x
        };
        for &(w_idx, x_off, word_w) in &row.words {
            let word = &line.words[w_idx];
            let dur = (word.end_secs - word.start_secs).max(0.24);
            let pre_lead = 0.16_f64;
            let raw_t = ((pos_secs - (word.start_secs - pre_lead)) / (dur + pre_lead)) as f32;
            let bloom = smoothstep01(raw_t);

            let is_singing_pulse = if raw_t > 0.0 && raw_t < 1.35 {
                ((raw_t / 1.35).clamp(0.0, 1.0) * std::f32::consts::PI).sin()
            } else {
                0.0
            };

            let wx = row_origin_x + x_off;
            let lift = (is_singing_pulse * 2.6 + bloom * 0.8) * focus_t;
            let layout = ui.ctx.text.layout(&word.text, style);

            let dim_col = Color::WHITE
                .lerp(lyric_accent, focus_t)
                .alpha((0.36 - 0.10 * focus_t) * alpha_mul);
            let lit_col = lyric_accent.alpha(alpha_mul);
            let col = dim_col.lerp(lit_col, bloom);

            let mut p = ui.ctx.painter(ui.layer, clip_rect);
            if is_singing_pulse > 0.04 {
                let scaled_wx = scale_origin.x + (wx - scale_origin.x) * line_scale;
                let scaled_wy = scale_origin.y + (row_y - lift - scale_origin.y) * line_scale;
                let glow_r = Rect::from_min_size(
                    vec2(scaled_wx - 6.0, scaled_wy + 3.0),
                    vec2(word_w * line_scale + 12.0, style.size * line_scale),
                );
                p.shadow(
                    glow_r,
                    Corner::Capsule,
                    22.0,
                    lyric_aura.alpha(0.26 * is_singing_pulse * focus_t * alpha_mul),
                );
            }
            p.text_scaled(
                vec2(wx, row_y - lift),
                &layout,
                col,
                line_scale,
                scale_origin,
            );
        }
        row_y += row.height;
    }
}

fn paint_plain_lyrics_stream(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    cols: &CoverColors,
    style_cfg: LyricRenderStyle,
    view_state: &mut LyricsViewState,
    i18n: I18n,
) {
    let hdr_h = 26.0_f32;
    let hdr_r = Rect::from_min_size(
        vec2(bounds.min.x + 16.0, bounds.min.y),
        vec2(bounds.width() - 32.0, hdr_h),
    );
    ui.in_rect("lyrics_plain_hdr", hdr_r, |ui| {
        static_text(
            ui,
            i18n.t(
                "Текст песни (без синхронизации по времени)",
                "Lyrics (unsynced)",
            ),
            style_small_bold().align(if style_cfg.centered {
                TextAlign::Center
            } else {
                TextAlign::Left
            }),
            cols.artist_col,
        );
    });

    let list_bounds = Rect {
        min: vec2(bounds.min.x, bounds.min.y + hdr_h + 8.0),
        max: bounds.max,
    };
    let text_w = (list_bounds.width() - 40.0).max(200.0);
    let style = TextStyle::new((style_cfg.font_size * 0.78).clamp(22.0, 28.0))
        .weight(Weight::Medium)
        .wrap(text_w)
        .align(if style_cfg.centered {
            TextAlign::Center
        } else {
            TextAlign::Left
        });

    let mut measured: Vec<(f32, f32, Option<&str>)> = Vec::with_capacity(lyrics.plain.len());
    let mut cursor_y = 20.0_f32;
    for line in &lyrics.plain {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            measured.push((cursor_y, 18.0, None));
            cursor_y += 18.0;
        } else {
            let h = ui.layout_text(trimmed, &style).size.y.max(28.0);
            measured.push((cursor_y, h, Some(trimmed)));
            cursor_y += h + 14.0;
        }
    }
    let total_h = cursor_y + 72.0;
    let max_scroll = (total_h - list_bounds.height()).max(0.0);

    let pointer_in = ui
        .ctx
        .input
        .pointer
        .map(|pos| list_bounds.contains(pos))
        .unwrap_or(false);
    let mut scrolled_now = false;
    if pointer_in && ui.ctx.input.scroll.y.abs() > 0.01 {
        view_state.plain_scroll_target =
            (view_state.plain_scroll_target - ui.ctx.input.scroll.y * 1.45).clamp(0.0, max_scroll);
        view_state.manual_scroll_until = ui.ctx.time + 2.5;
        scrolled_now = true;
        ui.ctx.request_repaint();
    }

    if view_state.plain_scroll_spring.step(
        view_state.plain_scroll_target.clamp(0.0, max_scroll),
        ui.ctx.tuning(Tuning::new(0.24, 0.94)),
        ui.ctx.dt,
    ) {
        ui.ctx.request_repaint();
    }
    view_state.plain_scroll_y = view_state.plain_scroll_spring.value.clamp(0.0, max_scroll);

    let fade_h = 64.0_f32.min(list_bounds.height() * 0.22);
    let base_x = list_bounds.min.x + 16.0;
    for &(y, h, opt_text) in &measured {
        let Some(text) = opt_text else {
            continue;
        };
        let sy = list_bounds.min.y + y - view_state.plain_scroll_y;
        if sy + h < list_bounds.min.y - 30.0 || sy > list_bounds.max.y + 30.0 {
            continue;
        }
        let cy = sy + h * 0.5;
        let top_f = ((cy - list_bounds.min.y) / fade_h).clamp(0.0, 1.0);
        let bot_f = ((list_bounds.max.y - cy) / fade_h).clamp(0.0, 1.0);
        let ef = (top_f * bot_f).clamp(0.0, 1.0);
        let layout = ui.ctx.text.layout(text, &style);
        let mut p = ui.ctx.painter(ui.layer, list_bounds);
        p.text(
            vec2(base_x, sy),
            &layout,
            cols.lyric_accent.alpha(0.90 * ef * ui.opacity),
        );
    }

    paint_smooth_scrollbar_indicator(
        ui,
        list_bounds,
        view_state.plain_scroll_y,
        max_scroll,
        total_h,
        scrolled_now || ui.ctx.time < view_state.manual_scroll_until,
        cols.lyric_accent,
    );
}
