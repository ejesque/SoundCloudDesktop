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

/// Persistent UI animation, smooth scroll, and frequency-spectrum state for Theater / Now Playing mode.
pub struct LyricsViewState {
    pub scroll_y: f32,
    pub manual_scroll_target: f32,
    pub scroll_spring: Spring,
    pub plain_scroll_y: f32,
    pub plain_scroll_target: f32,
    pub plain_scroll_spring: Spring,
    pub split_spring: Spring,
    pub settings_spring: Spring,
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

/// Complete visual specification for a Theater Mode theme.
#[derive(Clone, Copy)]
struct TheaterVisuals {
    bg_base: Color,
    orb_a: Color,
    orb_b: Color,
    orb_c: Color,
    lyric_accent: Color,
    lyric_aura: Color,
    lyric_inactive: Color,
    spec_a: Color,
    spec_b: Color,
    cover_glow: Color,
    cover_rim: Color,
    title_hover: Color,
    artist_col: Color,
}

/// Derives luminous cover-art colors for `TheaterTheme::Adaptive`.
fn derive_cover_colors(active_palette: Option<[Color; 3]>) -> (Color, Color, Color, Color) {
    let Some(pal) = active_palette else {
        let silver = rgba8(240, 242, 252, 255);
        let cool = rgba8(168, 178, 212, 255);
        return (silver, cool, cool, silver);
    };

    let c0 = pal[0];
    let c1 = pal[1];

    let max0 = c0.r.max(c0.g).max(c0.b);
    let min0 = c0.r.min(c0.g).min(c0.b);
    let sat0 = if max0 > 1e-4 { (max0 - min0) / max0 } else { 0.0 };

    if sat0 < 0.14 {
        let pearl = rgba8(244, 246, 255, 255);
        let mist = rgba8(180, 188, 214, 255);
        return (pearl, mist, rgba8(160, 168, 198, 255), pearl);
    }

    let lum0 = 0.2126 * c0.r + 0.7152 * c0.g + 0.0722 * c0.b;
    let boost = (0.76 - lum0).clamp(0.28, 0.62);
    let lyric_text_col = c0.lerp(Color::WHITE, boost);
    let aura_col = c0.lerp(Color::WHITE, 0.18);

    let max1 = c1.r.max(c1.g).max(c1.b);
    let min1 = c1.r.min(c1.g).min(c1.b);
    let sat1 = if max1 > 1e-4 { (max1 - min1) / max1 } else { 0.0 };
    let spec_a = c0.lerp(Color::WHITE, 0.22);
    let spec_b = if sat1 >= 0.14 {
        c1.lerp(Color::WHITE, 0.34)
    } else {
        c0.lerp(Color::WHITE, 0.56)
    };

    (lyric_text_col, aura_col, spec_a, spec_b)
}

/// Resolves the handcrafted color architecture for each Theater Mode theme.
fn resolve_theater_visuals(
    theme: TheaterTheme,
    active_palette: Option<[Color; 3]>,
    is_dark_app: bool,
) -> TheaterVisuals {
    match theme {
        TheaterTheme::Adaptive => {
            let (lyric_accent, lyric_aura, spec_a, spec_b) = derive_cover_colors(active_palette);
            let (c1, c2, c3) = active_palette
                .map(|p| (p[0], p[1], p[2]))
                .unwrap_or((
                    rgba8(96, 108, 152, 255),
                    rgba8(72, 62, 124, 255),
                    rgba8(54, 72, 118, 255),
                ));
            TheaterVisuals {
                bg_base: if is_dark_app {
                    rgba8(3, 3, 6, 248)
                } else {
                    rgba8(12, 12, 18, 242)
                },
                orb_a: c1,
                orb_b: c2,
                orb_c: c3,
                lyric_accent,
                lyric_aura,
                lyric_inactive: Color::WHITE,
                spec_a,
                spec_b,
                cover_glow: lyric_aura,
                cover_rim: Color::white(0.14),
                title_hover: SC_ORANGE_HOVER,
                artist_col: rgba8(204, 204, 222, 222),
            }
        }
        TheaterTheme::Obsidian => TheaterVisuals {
            bg_base: rgba8(0, 0, 0, 254),
            orb_a: rgba8(255, 118, 52, 255),
            orb_b: rgba8(232, 180, 112, 255),
            orb_c: rgba8(110, 68, 42, 255),
            lyric_accent: rgba8(255, 244, 230, 255),
            lyric_aura: rgba8(255, 156, 86, 255),
            lyric_inactive: rgba8(224, 214, 204, 255),
            spec_a: rgba8(255, 134, 66, 255),
            spec_b: rgba8(250, 212, 156, 255),
            cover_glow: rgba8(255, 130, 64, 255),
            cover_rim: rgba8(255, 224, 186, 46),
            title_hover: rgba8(255, 168, 102, 255),
            artist_col: rgba8(206, 196, 186, 222),
        },
        TheaterTheme::Aurora => TheaterVisuals {
            bg_base: rgba8(3, 8, 17, 252),
            orb_a: rgba8(16, 244, 164, 255),
            orb_b: rgba8(0, 212, 255, 255),
            orb_c: rgba8(136, 92, 248, 255),
            lyric_accent: rgba8(218, 255, 244, 255),
            lyric_aura: rgba8(28, 236, 188, 255),
            lyric_inactive: rgba8(196, 230, 236, 255),
            spec_a: rgba8(16, 244, 164, 255),
            spec_b: rgba8(92, 184, 255, 255),
            cover_glow: rgba8(18, 224, 192, 255),
            cover_rim: rgba8(120, 255, 224, 52),
            title_hover: rgba8(92, 250, 206, 255),
            artist_col: rgba8(178, 218, 226, 225),
        },
        TheaterTheme::CyberNeon => TheaterVisuals {
            bg_base: rgba8(6, 3, 18, 252),
            orb_a: rgba8(255, 36, 136, 255),
            orb_b: rgba8(0, 242, 255, 255),
            orb_c: rgba8(122, 28, 255, 255),
            lyric_accent: rgba8(230, 252, 255, 255),
            lyric_aura: rgba8(0, 238, 255, 255),
            lyric_inactive: rgba8(226, 198, 248, 255),
            spec_a: rgba8(0, 242, 255, 255),
            spec_b: rgba8(255, 42, 146, 255),
            cover_glow: rgba8(255, 44, 146, 255),
            cover_rim: rgba8(0, 242, 255, 68),
            title_hover: rgba8(0, 242, 255, 255),
            artist_col: rgba8(216, 186, 238, 228),
        },
        TheaterTheme::SunsetEmber => TheaterVisuals {
            bg_base: rgba8(14, 5, 9, 252),
            orb_a: rgba8(255, 85, 0, 255),
            orb_b: rgba8(255, 46, 99, 255),
            orb_c: rgba8(255, 179, 71, 255),
            lyric_accent: rgba8(255, 242, 224, 255),
            lyric_aura: rgba8(255, 114, 48, 255),
            lyric_inactive: rgba8(244, 206, 194, 255),
            spec_a: rgba8(255, 85, 0, 255),
            spec_b: rgba8(255, 182, 78, 255),
            cover_glow: rgba8(255, 90, 36, 255),
            cover_rim: rgba8(255, 176, 108, 56),
            title_hover: rgba8(255, 168, 76, 255),
            artist_col: rgba8(236, 192, 178, 224),
        },
        TheaterTheme::CrimsonVelvet => TheaterVisuals {
            bg_base: rgba8(12, 2, 5, 252),
            orb_a: rgba8(217, 22, 86, 255),
            orb_b: rgba8(126, 12, 46, 255),
            orb_c: rgba8(246, 176, 195, 255),
            lyric_accent: rgba8(255, 234, 240, 255),
            lyric_aura: rgba8(232, 48, 106, 255),
            lyric_inactive: rgba8(238, 192, 206, 255),
            spec_a: rgba8(224, 34, 96, 255),
            spec_b: rgba8(248, 180, 198, 255),
            cover_glow: rgba8(214, 28, 86, 255),
            cover_rim: rgba8(248, 182, 200, 56),
            title_hover: rgba8(250, 150, 178, 255),
            artist_col: rgba8(226, 182, 196, 224),
        },
        TheaterTheme::DeepOcean => TheaterVisuals {
            bg_base: rgba8(2, 7, 17, 252),
            orb_a: rgba8(18, 242, 214, 255),
            orb_b: rgba8(26, 125, 255, 255),
            orb_c: rgba8(24, 59, 138, 255),
            lyric_accent: rgba8(226, 252, 255, 255),
            lyric_aura: rgba8(34, 212, 238, 255),
            lyric_inactive: rgba8(184, 220, 242, 255),
            spec_a: rgba8(28, 134, 255, 255),
            spec_b: rgba8(20, 240, 214, 255),
            cover_glow: rgba8(24, 172, 244, 255),
            cover_rim: rgba8(116, 236, 244, 54),
            title_hover: rgba8(72, 240, 226, 255),
            artist_col: rgba8(174, 212, 234, 224),
        },
        TheaterTheme::AmethystMist => TheaterVisuals {
            bg_base: rgba8(8, 4, 18, 252),
            orb_a: rgba8(192, 110, 255, 255),
            orb_b: rgba8(123, 155, 255, 255),
            orb_c: rgba8(224, 120, 200, 255),
            lyric_accent: rgba8(245, 236, 255, 255),
            lyric_aura: rgba8(192, 116, 255, 255),
            lyric_inactive: rgba8(214, 204, 244, 255),
            spec_a: rgba8(186, 108, 255, 255),
            spec_b: rgba8(130, 178, 255, 255),
            cover_glow: rgba8(180, 108, 255, 255),
            cover_rim: rgba8(208, 168, 255, 58),
            title_hover: rgba8(208, 152, 255, 255),
            artist_col: rgba8(204, 194, 236, 224),
        },
        TheaterTheme::WarmVinyl => TheaterVisuals {
            bg_base: rgba8(11, 8, 5, 252),
            orb_a: rgba8(245, 175, 61, 255),
            orb_b: rgba8(207, 107, 40, 255),
            orb_c: rgba8(124, 62, 20, 255),
            lyric_accent: rgba8(255, 246, 228, 255),
            lyric_aura: rgba8(242, 168, 64, 255),
            lyric_inactive: rgba8(232, 214, 188, 255),
            spec_a: rgba8(218, 124, 48, 255),
            spec_b: rgba8(250, 194, 92, 255),
            cover_glow: rgba8(236, 152, 54, 255),
            cover_rim: rgba8(248, 204, 128, 64),
            title_hover: rgba8(250, 192, 92, 255),
            artist_col: rgba8(220, 200, 172, 224),
        },
    }
}

/// Paints each Theater Mode theme's bespoke multi-layered animated GPU ambient backdrop.
#[allow(clippy::too_many_arguments)]
fn paint_theater_backdrop(
    p: &mut Painter<'_>,
    screen: Rect,
    theme: TheaterTheme,
    vis: &TheaterVisuals,
    presence: f32,
    t: f32,
    beat: f32,
) {
    let w = screen.width();
    let h = screen.height();
    let min_dim = w.min(h);
    p.fill(screen, 0.0, vis.bg_base.fade(presence));

    match theme {
        TheaterTheme::Adaptive => {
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
            p.shadow(
                Rect::from_center_size(orb1, Vec2::splat(r1)),
                Corner::Capsule,
                r1 * 0.72,
                vis.orb_a.alpha((0.26 + beat * 0.08) * presence),
            );
            p.shadow(
                Rect::from_center_size(orb2, Vec2::splat(r2)),
                Corner::Capsule,
                r2 * 0.72,
                vis.orb_b.alpha((0.22 + beat * 0.06) * presence),
            );
        }
        TheaterTheme::Obsidian => {
            // Ultra-clean OLED cinema darkroom: focused warm overhead stage spotlight + subtle floor glow
            let spot_c = vec2(
                screen.center().x + w * 0.05 * (t * 0.16).sin(),
                screen.min.y + h * 0.14,
            );
            let spot_sz = vec2((w * 0.44).clamp(320.0, 680.0), (h * 0.24).clamp(140.0, 260.0));
            p.shadow(
                Rect::from_center_size(spot_c, spot_sz),
                Corner::Capsule,
                220.0 + beat * 28.0,
                vis.orb_a.alpha((0.14 + beat * 0.06) * presence),
            );
            let rim_c = vec2(
                screen.min.x + w * (0.30 + 0.06 * (t * 0.14).cos()),
                screen.max.y - h * 0.14,
            );
            let r_floor = (min_dim * (0.34 + beat * 0.05)).clamp(180.0, 420.0);
            p.shadow(
                Rect::from_center_size(rim_c, Vec2::splat(r_floor)),
                Corner::Capsule,
                r_floor * 0.75,
                vis.orb_b.alpha((0.09 + beat * 0.04) * presence),
            );
        }
        TheaterTheme::Aurora => {
            // Sweeping northern-lights curtains undulating across the upper & mid arctic sky
            let r1_c = vec2(
                screen.min.x + w * (0.28 + 0.12 * (t * 0.19).sin()),
                screen.min.y + h * (0.24 + 0.06 * (t * 0.27).cos()),
            );
            let r2_c = vec2(
                screen.min.x + w * (0.68 + 0.11 * (t * 0.16 + 1.4).cos()),
                screen.min.y + h * (0.32 + 0.08 * (t * 0.23 + 0.8).sin()),
            );
            let r3_c = vec2(
                screen.min.x + w * (0.50 + 0.14 * (t * 0.13 + 2.8).sin()),
                screen.min.y + h * (0.68 + 0.07 * (t * 0.18).cos()),
            );
            let ribbon_w = (w * 0.52).clamp(320.0, 760.0);
            let ribbon_h = (h * 0.18 + beat * 26.0).clamp(110.0, 220.0);
            p.shadow(
                Rect::from_center_size(r1_c, vec2(ribbon_w, ribbon_h)),
                Corner::Capsule,
                190.0,
                vis.orb_a.alpha((0.25 + beat * 0.09) * presence),
            );
            p.shadow(
                Rect::from_center_size(r2_c, vec2(ribbon_w * 0.92, ribbon_h * 0.95)),
                Corner::Capsule,
                200.0,
                vis.orb_b.alpha((0.22 + beat * 0.08) * presence),
            );
            p.shadow(
                Rect::from_center_size(r3_c, vec2(ribbon_w * 0.85, ribbon_h * 1.1)),
                Corner::Capsule,
                220.0,
                vis.orb_c.alpha((0.20 + beat * 0.07) * presence),
            );
        }
        TheaterTheme::CyberNeon => {
            // Synthwave dual-side neon wash + crisp glowing laser horizon strip
            let left_c = vec2(
                screen.min.x + w * (0.16 + 0.06 * (t * 0.24).sin()),
                screen.min.y + h * (0.48 + 0.09 * (t * 0.19).cos()),
            );
            let right_c = vec2(
                screen.max.x - w * (0.16 + 0.06 * (t * 0.22 + 1.5).cos()),
                screen.min.y + h * (0.40 + 0.09 * (t * 0.17 + 0.9).sin()),
            );
            let bot_c = vec2(screen.center().x, screen.max.y - h * 0.18);
            let r_side = (min_dim * (0.44 + beat * 0.08)).clamp(220.0, 540.0);
            p.shadow(
                Rect::from_center_size(left_c, Vec2::splat(r_side)),
                Corner::Capsule,
                r_side * 0.70,
                vis.orb_a.alpha((0.28 + beat * 0.10) * presence),
            );
            p.shadow(
                Rect::from_center_size(right_c, Vec2::splat(r_side)),
                Corner::Capsule,
                r_side * 0.70,
                vis.orb_b.alpha((0.24 + beat * 0.09) * presence),
            );
            p.shadow(
                Rect::from_center_size(bot_c, vec2(w * 0.64, 90.0 + beat * 24.0)),
                Corner::Capsule,
                160.0,
                vis.orb_c.alpha((0.22 + beat * 0.08) * presence),
            );
            // Subtle glowing synthwave horizon line
            let hor_y = screen.min.y + h * 0.74;
            let hor_rect = Rect::from_min_size(vec2(screen.min.x + w * 0.08, hor_y), vec2(w * 0.84, 1.5));
            p.shadow(
                hor_rect,
                Corner::Capsule,
                22.0,
                vis.orb_b.alpha((0.22 + beat * 0.16) * presence),
            );
            p.fill(hor_rect, Corner::Capsule, vis.orb_b.alpha((0.12 + beat * 0.10) * presence));
        }
        TheaterTheme::SunsetEmber => {
            // Molten sunset horizon dome rising from lower center + coral dusk upper haze
            let sun_c = vec2(
                screen.center().x + w * 0.07 * (t * 0.15).sin(),
                screen.max.y - h * (0.14 + 0.04 * (t * 0.19).cos()),
            );
            let coral_c = vec2(
                screen.min.x + w * (0.76 + 0.07 * (t * 0.18).cos()),
                screen.min.y + h * (0.34 + 0.06 * (t * 0.14).sin()),
            );
            let gold_c = vec2(
                screen.min.x + w * (0.24 + 0.07 * (t * 0.16 + 1.2).sin()),
                screen.min.y + h * (0.52 + 0.07 * (t * 0.20).cos()),
            );
            let sun_w = (w * 0.56 + beat * 40.0).clamp(320.0, 760.0);
            let sun_h = (h * 0.34 + beat * 28.0).clamp(180.0, 380.0);
            p.shadow(
                Rect::from_center_size(sun_c, vec2(sun_w, sun_h)),
                Corner::Capsule,
                230.0,
                vis.orb_a.alpha((0.30 + beat * 0.10) * presence),
            );
            let r_side = (min_dim * (0.42 + beat * 0.06)).clamp(200.0, 500.0);
            p.shadow(
                Rect::from_center_size(coral_c, Vec2::splat(r_side)),
                Corner::Capsule,
                r_side * 0.72,
                vis.orb_b.alpha((0.23 + beat * 0.07) * presence),
            );
            p.shadow(
                Rect::from_center_size(gold_c, Vec2::splat(r_side * 0.85)),
                Corner::Capsule,
                r_side * 0.68,
                vis.orb_c.alpha((0.16 + beat * 0.06) * presence),
            );
        }
        TheaterTheme::CrimsonVelvet => {
            // Plush cinema curtain glow: symmetric wine draperies + central ruby stage bloom
            let left_curtain = vec2(
                screen.min.x + w * 0.10,
                screen.min.y + h * (0.46 + 0.06 * (t * 0.15).sin()),
            );
            let right_curtain = vec2(
                screen.max.x - w * 0.10,
                screen.min.y + h * (0.54 + 0.06 * (t * 0.15 + 1.8).cos()),
            );
            let stage_bloom = vec2(
                screen.center().x + w * 0.05 * (t * 0.18).sin(),
                screen.min.y + h * 0.38,
            );
            let c_sz = vec2((w * 0.24).clamp(180.0, 360.0), (h * 0.72).clamp(320.0, 740.0));
            p.shadow(
                Rect::from_center_size(left_curtain, c_sz),
                Corner::Capsule,
                210.0,
                vis.orb_b.alpha((0.34 + beat * 0.08) * presence),
            );
            p.shadow(
                Rect::from_center_size(right_curtain, c_sz),
                Corner::Capsule,
                210.0,
                vis.orb_b.alpha((0.32 + beat * 0.08) * presence),
            );
            let r_mid = (min_dim * (0.44 + beat * 0.07)).clamp(220.0, 520.0);
            p.shadow(
                Rect::from_center_size(stage_bloom, Vec2::splat(r_mid)),
                Corner::Capsule,
                r_mid * 0.75,
                vis.orb_a.alpha((0.24 + beat * 0.08) * presence),
            );
        }
        TheaterTheme::DeepOcean => {
            // Abyssal bioluminescent caustic drift rising slowly from deep pelagic currents
            let c1 = vec2(
                screen.min.x + w * (0.26 + 0.10 * (t * 0.15).sin()),
                screen.min.y + h * (0.64 + 0.08 * (t * 0.21).cos()),
            );
            let c2 = vec2(
                screen.min.x + w * (0.72 + 0.10 * (t * 0.17 + 2.0).cos()),
                screen.min.y + h * (0.36 + 0.09 * (t * 0.14 + 0.6).sin()),
            );
            let c3 = vec2(
                screen.min.x + w * (0.48 + 0.08 * (t * 0.12 + 3.2).sin()),
                screen.min.y + h * (0.22 + 0.05 * (t * 0.19).cos()),
            );
            let r1 = (min_dim * (0.46 + beat * 0.07)).clamp(220.0, 540.0);
            let r2 = (min_dim * (0.48 + beat * 0.06)).clamp(240.0, 580.0);
            p.shadow(
                Rect::from_center_size(c1, Vec2::splat(r1)),
                Corner::Capsule,
                r1 * 0.72,
                vis.orb_a.alpha((0.22 + beat * 0.08) * presence),
            );
            p.shadow(
                Rect::from_center_size(c2, Vec2::splat(r2)),
                Corner::Capsule,
                r2 * 0.74,
                vis.orb_b.alpha((0.26 + beat * 0.08) * presence),
            );
            p.shadow(
                Rect::from_center_size(c3, vec2(w * 0.42, 120.0)),
                Corner::Capsule,
                190.0,
                vis.orb_c.alpha((0.28 + beat * 0.06) * presence),
            );
        }
        TheaterTheme::AmethystMist => {
            // Ethereal lavender/periwinkle cosmic nebula with delicate drifting stardust glints
            let n1 = vec2(
                screen.min.x + w * (0.28 + 0.09 * (t * 0.17).sin()),
                screen.min.y + h * (0.36 + 0.08 * (t * 0.14).cos()),
            );
            let n2 = vec2(
                screen.min.x + w * (0.74 + 0.09 * (t * 0.15 + 1.9).cos()),
                screen.min.y + h * (0.60 + 0.09 * (t * 0.18 + 1.0).sin()),
            );
            let n3 = vec2(
                screen.min.x + w * (0.54 + 0.08 * (t * 0.13 + 3.4).sin()),
                screen.min.y + h * (0.22 + 0.06 * (t * 0.16).cos()),
            );
            let r1 = (min_dim * (0.48 + beat * 0.07)).clamp(240.0, 580.0);
            let r2 = (min_dim * (0.44 + beat * 0.06)).clamp(220.0, 540.0);
            p.shadow(
                Rect::from_center_size(n1, Vec2::splat(r1)),
                Corner::Capsule,
                r1 * 0.74,
                vis.orb_a.alpha((0.25 + beat * 0.08) * presence),
            );
            p.shadow(
                Rect::from_center_size(n2, Vec2::splat(r2)),
                Corner::Capsule,
                r2 * 0.72,
                vis.orb_b.alpha((0.22 + beat * 0.07) * presence),
            );
            p.shadow(
                Rect::from_center_size(n3, Vec2::splat(r2 * 0.76)),
                Corner::Capsule,
                r2 * 0.68,
                vis.orb_c.alpha((0.18 + beat * 0.06) * presence),
            );
            // Subtle calm starlight motes
            const STARS: [(f32, f32, f32, f32); 10] = [
                (0.11, 0.18, 2.2, 0.0),
                (0.22, 0.78, 1.8, 1.2),
                (0.39, 0.14, 2.4, 2.1),
                (0.47, 0.86, 1.7, 3.0),
                (0.62, 0.20, 2.0, 0.7),
                (0.73, 0.82, 2.2, 1.9),
                (0.84, 0.28, 1.8, 2.7),
                (0.91, 0.64, 2.3, 4.1),
                (0.16, 0.52, 1.6, 3.5),
                (0.80, 0.12, 2.0, 0.4),
            ];
            for (sx, sy, sz, ph) in STARS {
                let tw = 0.25 + 0.75 * (0.5 + 0.5 * (t * 1.15 + ph).sin());
                let pos = vec2(screen.min.x + w * sx, screen.min.y + h * sy);
                p.fill(
                    Rect::from_center_size(pos, Vec2::splat(sz)),
                    Corner::Capsule,
                    vis.lyric_accent.alpha(0.34 * tw * presence),
                );
            }
        }
        TheaterTheme::WarmVinyl => {
            // Cozy analog hi-fi lounge: vintage tube-amp honey & roasted copper warmth
            let lamp_a = vec2(
                screen.min.x + w * (0.28 + 0.06 * (t * 0.14).sin()),
                screen.min.y + h * (0.44 + 0.06 * (t * 0.12).cos()),
            );
            let lamp_b = vec2(
                screen.min.x + w * (0.74 + 0.06 * (t * 0.13 + 1.7).cos()),
                screen.min.y + h * (0.60 + 0.07 * (t * 0.15 + 0.9).sin()),
            );
            let r1 = (min_dim * (0.48 + beat * 0.06)).clamp(240.0, 580.0);
            let r2 = (min_dim * (0.42 + beat * 0.05)).clamp(210.0, 500.0);
            p.shadow(
                Rect::from_center_size(lamp_a, Vec2::splat(r1)),
                Corner::Capsule,
                r1 * 0.74,
                vis.orb_a.alpha((0.22 + beat * 0.07) * presence),
            );
            p.shadow(
                Rect::from_center_size(lamp_b, Vec2::splat(r2)),
                Corner::Capsule,
                r2 * 0.74,
                vis.orb_b.alpha((0.20 + beat * 0.06) * presence),
            );
            p.shadow(
                Rect::from_center_size(vec2(screen.center().x, screen.max.y), vec2(w * 0.72, 160.0)),
                Corner::Capsule,
                180.0,
                vis.orb_c.alpha((0.24 + beat * 0.05) * presence),
            );
        }
    }
}

/// Full-viewport Apple-Music-style immersive Theater / Now Playing & Synced Lyrics Mode.
/// - 9 curated themes (`Cover Art` adaptive + 8 handcrafted cinema themes) persisted in `AppConfig`.
/// - Built-in floating Liquid Glass Theater Settings popover (toggle lyrics on/off + live theme picker).
/// - Clean crisp FFT spectrum visualizer below cover art & track title.
/// - Large smooth word-by-word blooming lyrics with silky spring-damped scrolling (auto & manual).
/// - Zero-pop line fade-out even after short non-musical pauses between lines.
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

    let visuals = resolve_theater_visuals(theater_theme, active_palette, pal.is_dark);

    let screen = ctx.screen;
    let top_inset = (NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 8.0) * navbar_visibility;
    let bot_inset = (PLAYER_BAR_HEIGHT + PLAYER_BAR_BOTTOM_MARGIN + 8.0) * navbar_visibility;
    let top_y = screen.min.y + top_inset;
    let bot_y = (screen.max.y - bot_inset).max(top_y + 200.0);
    let slide_offset = (1.0 - presence) * 26.0;

    // 1. Full-screen atmospheric themed backdrop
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
        paint_theater_backdrop(&mut p, screen, theater_theme, &visuals, presence, t, beat);
    }

    // 2. Interactive Theater / Lyrics Stage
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
            min: vec2(stage_rect.min.x + pad_x, stage_rect.min.y + 18.0),
            max: vec2(stage_rect.max.x - pad_x, stage_rect.max.y - 16.0),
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
            let gap = (inner.width() * 0.05).clamp(28.0, 64.0);
            let split_left_w = (inner.width() * 0.37).clamp(290.0, 420.0);
            let center_w = inner.width().min(500.0);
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
                &visuals,
                &view_state.smoothed_spectrum,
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
                        &visuals,
                        true,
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
                &visuals,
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
                &visuals,
                false,
                view_state,
                assets,
                i18n,
                actions,
            );
        } else {
            let center_w = inner.width().min(440.0);
            let art_col_rect = Rect::from_min_size(
                vec2(inner.center().x - center_w * 0.5, inner.min.y),
                vec2(center_w, inner.height()),
            );
            paint_artwork_column(
                &mut ui,
                art_col_rect,
                track,
                theater_theme,
                &visuals,
                &view_state.smoothed_spectrum,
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

    // 3. Floating Liquid Glass Theater Mode Settings Popover (Lyrics toggle + 9 Themes)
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
            active_palette,
            pal,
            i18n,
            assets,
            actions,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_theater_settings_popover(
    ctx: &mut Context,
    vis: f32,
    show_lyrics_enabled: bool,
    current_theme: TheaterTheme,
    active_palette: Option<[Color; 3]>,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    actions: &mut Vec<AppAction>,
) {
    let screen = ctx.screen;
    let pop_w = 392.0_f32.min(screen.width() - 32.0);
    let pop_h = 378.0_f32;
    let slide_y = (1.0 - vis) * 18.0;
    let pop_x = (screen.max.x - BAR_SIDE_MARGIN - pop_w).max(16.0);
    let pop_y = (screen.max.y - PLAYER_BAR_HEIGHT - PLAYER_BAR_BOTTOM_MARGIN - pop_h - 14.0
        + slide_y)
        .max(NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 12.0);
    let pop_rect = Rect::from_min_size(vec2(pop_x, pop_y), vec2(pop_w, pop_h));

    // Close smoothly when clicking outside the popover & outside the bottom player bar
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
            ui.space(10.0);

            // 1. Lyrics enable/disable toggle row
            let toggle_r = ui.allocate(vec2(content_w, 34.0));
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

            ui.space(10.0);
            hairline_divider(ui, pal);
            ui.space(10.0);

            // 2. Theme grid header
            static_text(
                ui,
                i18n.t("Тема кинотеатра", "Theater Theme"),
                style_small_bold(),
                rgba8(178, 178, 196, 220),
            );
            ui.space(10.0);

            // 3x3 Visual Theme Swatch Grid (Cover Art + 8 handcrafted themes)
            let cols = 3usize;
            let gap = 8.0_f32;
            let card_w = ((content_w - gap * (cols - 1) as f32) / cols as f32).floor();
            let card_h = 68.0_f32;
            let check_icon = assets.icon_id(ui.ctx, AppIcon::Check);

            for (row_idx, chunk) in TheaterTheme::ALL.chunks(cols).enumerate() {
                let row_r = ui.allocate(vec2(content_w, card_h));
                ui.row_in_rect(Id::new(("theater_theme_row", row_idx)), row_r, |ui| {
                    ui.spacing = gap;
                    for &theme in chunk {
                        let selected = theme == current_theme;
                        let resp = ui.allocate_response(vec2(card_w, card_h), Sense::Click);
                        if resp.hovered {
                            ui.ctx.set_cursor_pointer();
                        }
                        let gel = PressEffect::update(ui.ctx, &resp, 1.0);
                        let tv = resolve_theater_visuals(theme, active_palette, true);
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
                            // Base theme swatch background
                            p.fill(r, Corner::Radius(12.0), tv.bg_base.alpha(0.96 * op));

                            // Mini dual-orb ambient preview inside the swatch
                            let orb1_c = vec2(r.min.x + r.width() * 0.28, r.min.y + r.height() * 0.36);
                            let orb2_c = vec2(r.min.x + r.width() * 0.74, r.min.y + r.height() * 0.44);
                            p.shadow(
                                Rect::from_center_size(orb1_c, vec2(26.0, 20.0)),
                                Corner::Capsule,
                                20.0,
                                tv.orb_a.alpha(0.55 * op),
                            );
                            p.shadow(
                                Rect::from_center_size(orb2_c, vec2(26.0, 20.0)),
                                Corner::Capsule,
                                20.0,
                                tv.orb_b.alpha(0.50 * op),
                            );
                            p.fill(
                                Rect::from_center_size(
                                    vec2(r.min.x + 16.0, r.min.y + 18.0),
                                    Vec2::splat(9.0),
                                ),
                                Corner::Capsule,
                                tv.spec_a.alpha(0.92 * op),
                            );
                            p.fill(
                                Rect::from_center_size(
                                    vec2(r.min.x + 28.0, r.min.y + 18.0),
                                    Vec2::splat(9.0),
                                ),
                                Corner::Capsule,
                                tv.spec_b.alpha(0.92 * op),
                            );

                            // Bottom dark scrim for crystal-clear swatch title readability
                            let scrim = Rect::from_min_size(
                                vec2(r.min.x, r.max.y - 26.0),
                                vec2(r.width(), 26.0),
                            );
                            p.fill(scrim, Corner::Radius(10.0), rgba8(4, 4, 8, 178).fade(op));

                            // Theme label
                            p.text(
                                vec2(r.min.x + 8.0, r.max.y - 20.0),
                                &label_layout,
                                if selected || resp.hovered {
                                    Color::WHITE.alpha(op)
                                } else {
                                    rgba8(216, 216, 228, 225).fade(op)
                                },
                            );

                            // Selection badge + crisp border
                            if selected {
                                let badge = Rect::from_center_size(
                                    vec2(r.max.x - 14.0, r.min.y + 14.0),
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
                                p.stroke(r, Corner::Radius(12.0), 1.6, SC_ORANGE.alpha(0.95 * op));
                            } else {
                                let border_alpha = 0.14 + gel.hover * 0.24;
                                p.stroke(
                                    r,
                                    Corner::Radius(12.0),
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
        });
}

#[allow(clippy::too_many_arguments)]
fn paint_artwork_column(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    theme: TheaterTheme,
    visuals: &TheaterVisuals,
    spectrum: &[f32; SPECTRUM_BANDS],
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
    let text_align = if centered {
        TextAlign::Center
    } else {
        TextAlign::Left
    };
    let text_w = if centered {
        bounds.width().clamp(260.0, 460.0)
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

    let spec_h = if centered { 56.0 } else { 44.0 };
    let show_actions = chrome_visibility > 0.05;
    let actions_h = if show_actions { 36.0 } else { 0.0 };
    let extra_h =
        title_h + artist_h + actions_h + spec_h + 52.0 + if is_loading_lyrics { 24.0 } else { 0.0 };
    let max_art = if centered { 340.0 } else { 300.0 };
    let art_sz = bounds
        .width()
        .min(bounds.height() - extra_h)
        .clamp(160.0, max_art);

    let block_w = text_w.max(art_sz);
    let block_h = art_sz + extra_h;
    let start_y = (bounds.center().y - block_h * 0.5).max(bounds.min.y + 4.0);
    let start_x = bounds.center().x - block_w * 0.5;
    let col_rect = Rect::from_min_size(vec2(start_x, start_y), vec2(block_w, block_h));

    ui.in_rect("lyrics_art_col", col_rect, |ui| {
        ui.spacing = 10.0;

        // 1. High-res cover artwork with theme-matched halo & signature WarmVinyl record sheen
        let art_row = ui.allocate(vec2(block_w, art_sz));
        let art_x = if centered {
            col_rect.center().x - art_sz * 0.5
        } else {
            col_rect.min.x
        };
        let art_rect = Rect::from_min_size(vec2(art_x, art_row.min.y), Vec2::splat(art_sz));
        let art_corner = 18.0;
        {
            let mut p = ui.painter();
            if theme == TheaterTheme::WarmVinyl {
                // Subtle warm vinyl-disc sheen peeking smoothly behind the cover sleeve
                let disc_c = vec2(art_rect.center().x + art_sz * 0.14, art_rect.center().y);
                let disc_r = art_sz * 0.92;
                let disc_rect = Rect::from_center_size(disc_c, Vec2::splat(disc_r));
                p.shadow(disc_rect, Corner::Capsule, 26.0, Color::black(0.65));
                p.fill(disc_rect, Corner::Capsule, rgba8(16, 13, 10, 235));
                p.stroke(
                    disc_rect.shrink(6.0),
                    Corner::Capsule,
                    1.0,
                    visuals.orb_a.alpha(0.14),
                );
                p.stroke(
                    disc_rect.shrink(18.0),
                    Corner::Capsule,
                    1.0,
                    visuals.orb_a.alpha(0.10),
                );
                p.stroke(
                    disc_rect.shrink(32.0),
                    Corner::Capsule,
                    1.0,
                    visuals.orb_a.alpha(0.08),
                );
            }
            p.shadow(
                art_rect.translate(vec2(0.0, 14.0)),
                Corner::Radius(art_corner),
                44.0,
                visuals.cover_glow.alpha(0.36),
            );
            p.shadow(
                art_rect.translate(vec2(0.0, 8.0)),
                Corner::Radius(art_corner),
                24.0,
                Color::black(0.68),
            );
        }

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
            p.stroke(art_rect, Corner::Radius(art_corner), 1.0, visuals.cover_rim);
        }
        if art_clicked && !is_zen_locked(chrome_visibility) {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        ui.space(4.0);

        // 2. Wrapped Track Title
        let title_x = if centered {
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
                    visuals.title_hover
                } else {
                    Color::WHITE
                },
            );
        }
        if title_resp.clicked && !is_zen_locked(chrome_visibility) {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        // 3. Wrapped Artist Name
        let artist_row = ui.allocate(vec2(block_w, artist_h));
        let artist_box =
            Rect::from_min_size(vec2(title_x, artist_row.min.y), vec2(text_w, artist_h));
        let artist_resp = ui.interact(ui.make_id("lyrics_track_artist"), artist_box, Sense::Click);
        if artist_resp.hovered && !is_zen_locked(chrome_visibility) {
            ui.ctx.set_cursor_pointer();
        }
        let artist_layout = ui.layout_text(track.artist_name(), &artist_style);
        {
            let mut p = ui.painter();
            p.text(
                artist_box.min,
                &artist_layout,
                if artist_resp.hovered && !is_zen_locked(chrome_visibility) {
                    Color::WHITE
                } else {
                    visuals.artist_col
                },
            );
        }
        if artist_resp.clicked && !is_zen_locked(chrome_visibility) {
            if let Some(ref u) = track.user {
                actions.push(AppAction::CloseLyricsMode);
                actions.push(AppAction::OpenUser(u.clone()));
            }
        }

        // 4. Compact Like & Repost buttons (smoothly hidden in Zen Hide-UI mode!)
        if show_actions {
            let actions_r = ui.allocate(vec2(block_w, 32.0));
            let prev_op = ui.opacity;
            ui.opacity *= chrome_visibility;
            let row_bounds = if centered {
                actions_r
            } else {
                Rect {
                    min: vec2(art_rect.min.x, actions_r.min.y),
                    max: actions_r.max,
                }
            };
            ui.row_in_rect("lyrics_art_actions", row_bounds, |ui| {
                ui.spacing = 10.0;
                if centered {
                    ui.spacer();
                }
                if icon_button_png(
                    ui,
                    assets,
                    if is_liked {
                        AppIcon::HeartFilled
                    } else {
                        AppIcon::Heart
                    },
                    Vec2::splat(30.0),
                    16.0,
                    if is_liked {
                        SC_ORANGE
                    } else {
                        rgba8(200, 200, 214, 200)
                    },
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
                    if is_reposted {
                        SC_ORANGE
                    } else {
                        rgba8(200, 200, 214, 200)
                    },
                    SC_ORANGE,
                    rgba8(255, 255, 255, 20),
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleRepostTrack(track.clone()));
                }
                if centered {
                    ui.spacer();
                }
            });
            ui.opacity = prev_op;
        }

        // 5. Crisp FFT Frequency Spectrum Visualizer styled by the active Theater theme
        let spec_w = if centered {
            block_w.clamp(260.0, 400.0)
        } else {
            art_sz.min(block_w)
        };
        let spec_row = ui.allocate(vec2(block_w, spec_h));
        let spec_x = if centered {
            col_rect.center().x - spec_w * 0.5
        } else {
            art_rect.min.x
        };
        let spec_rect = Rect::from_min_size(vec2(spec_x, spec_row.min.y), vec2(spec_w, spec_h));
        paint_clean_spectrum(ui, spec_rect, spectrum, visuals.spec_a, visuals.spec_b);

        // 6. Discreet tiny spinner ONLY while fetching lyrics
        if is_loading_lyrics {
            let sp_row = ui.allocate(vec2(block_w, 20.0));
            ui.row_in_rect("lyrics_subtle_loading", sp_row, |ui| {
                if centered {
                    ui.spacer();
                }
                ui.add(Spinner::new().size(14.0));
                if centered {
                    ui.spacer();
                }
            });
        }
    });
}

fn is_zen_locked(chrome_visibility: f32) -> bool {
    chrome_visibility < 0.15
}

/// Crisp GPU SDF capsule FFT frequency spectrum visualizer colored by the active Theater theme.
fn paint_clean_spectrum(
    ui: &mut Ui,
    bounds: Rect,
    spectrum: &[f32; SPECTRUM_BANDS],
    col_left: Color,
    col_right: Color,
) {
    let n = SPECTRUM_BANDS;
    let gap = 3.5_f32;
    let total_gap = gap * (n - 1) as f32;
    let bar_w = ((bounds.width() - total_gap) / n as f32).clamp(3.0, 10.0);
    let used_w = bar_w * n as f32 + total_gap;
    let start_x = bounds.center().x - used_w * 0.5;
    let axis_y = bounds.min.y + bounds.height() * 0.68;
    let max_up = (axis_y - bounds.min.y - 3.0).max(10.0);
    let max_down = (bounds.max.y - axis_y - 2.0).max(5.0);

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

        let up_h = (3.0 + val * max_up).max(3.0);
        let down_h = (1.8 + val * max_down).max(1.8);

        let base_col = col_left.lerp(col_right, t);
        let peak_col = base_col.lerp(Color::WHITE, (val * 0.42).clamp(0.0, 0.42));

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

#[allow(clippy::too_many_arguments)]
fn paint_compact_header(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    visuals: &TheaterVisuals,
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
                    Some(visuals.title_hover),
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
                    visuals.artist_col,
                );
            });
            ui.spacer();
            if chrome_visibility > 0.05 {
                if icon_button_png(
                    ui,
                    assets,
                    if is_liked {
                        AppIcon::HeartFilled
                    } else {
                        AppIcon::Heart
                    },
                    Vec2::splat(32.0),
                    17.0,
                    if is_liked {
                        SC_ORANGE
                    } else {
                        rgba8(200, 200, 214, 200)
                    },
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
        paint_clean_spectrum(ui, spec_r, spectrum, visuals.spec_a, visuals.spec_b);
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_lyrics_panel(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    actual_duration_secs: f64,
    visuals: &TheaterVisuals,
    wide: bool,
    view_state: &mut LyricsViewState,
    assets: &mut Assets,
    i18n: I18n,
    actions: &mut Vec<AppAction>,
) {
    if lyrics.has_synced() {
        paint_synced_lyrics_stream(
            ui,
            bounds,
            lyrics,
            position_secs,
            actual_duration_secs,
            visuals,
            wide,
            view_state,
            assets,
            actions,
        );
    } else if lyrics.has_plain() {
        paint_plain_lyrics_stream(ui, bounds, lyrics, visuals, view_state, i18n);
    }
}

fn style_lyric_base(wide: bool) -> TextStyle {
    TextStyle::new(if wide { 31.0 } else { 26.0 }).weight(Weight::Bold)
}

struct WrappedRow {
    words: Vec<(usize, f32, f32)>,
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
            rows.push(WrappedRow {
                words: std::mem::take(&mut cur_row),
                height: line_h,
            });
            x = 0.0;
        }
        cur_row.push((idx, x, w));
        x += w + space_w;
    }
    if !cur_row.is_empty() {
        rows.push(WrappedRow {
            words: cur_row,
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
    visuals: &TheaterVisuals,
    wide: bool,
    view_state: &mut LyricsViewState,
    assets: &mut Assets,
    actions: &mut Vec<AppAction>,
) {
    let aligned_lyric_pos =
        lyrics.playback_to_lyric_time(position_secs + 0.07, actual_duration_secs);
    let max_text_w = (bounds.width() - 48.0).max(220.0);

    // Build flow entries including musical-note interlude markers for intro, mid-song breaks, AND outro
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

    // Determine which flow entry is currently active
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

    // Single consistent layout font size prevents abrupt vertical reflow snaps when active line changes
    let base_style = style_lyric_base(wide);
    let pad_top = bounds.height() * 0.36;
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

    // Wide horizontal clip prevents active word bloom from clipping next to cover artwork
    let clip_rect = Rect {
        min: vec2(
            ui.ctx.screen.min.x,
            (bounds.min.y - 72.0).max(ui.ctx.screen.min.y),
        ),
        max: vec2(
            ui.ctx.screen.max.x,
            (bounds.max.y + 36.0).min(ui.ctx.screen.max.y),
        ),
    };
    let hit_clip_rect = bounds;
    let fade_h = 88.0_f32.min(bounds.height() * 0.24);
    let base_x = bounds.min.x + 20.0;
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
                        base_x + 4.0,
                        line_center_y,
                        prog,
                        now_time,
                        visuals.lyric_accent,
                        visuals.lyric_aura,
                        pause_vis * edge_fade * ui.opacity,
                    );
                } else if !is_past && end.is_finite() {
                    let ir = Rect::from_center_size(
                        vec2(base_x + 12.0, line_center_y),
                        Vec2::splat(16.0),
                    );
                    let mut p = ui.ctx.painter(ui.layer, clip_rect);
                    p.image(
                        ir,
                        0.0,
                        music_icon_id,
                        FULL_UV,
                        visuals.lyric_accent.alpha(0.20 * edge_fade * ui.opacity),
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

                // Continuous spring animations guarantee ZERO abrupt disappearance even when a line
                // sits through a short non-musical breath before the next line begins!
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

                if is_active {
                    // Gently relax active brightness slightly during a short breath after the last word
                    // so transitioning to past feels completely organic and never pops!
                    let post_word_secs = (aligned_lyric_pos - line.end_secs).max(0.0) as f32;
                    let breath_soften = smoothstep01((post_word_secs - 0.25) / 1.8) * 0.16;
                    paint_active_line_cover_colored_words(
                        ui,
                        clip_rect,
                        line,
                        &m.rows,
                        base_x,
                        screen_y,
                        &base_style,
                        aligned_lyric_pos,
                        focus_t,
                        visuals.lyric_accent,
                        visuals.lyric_aura,
                        (1.0 - breath_soften) * edge_fade * ui.opacity,
                    );
                } else if is_past {
                    // Smooth spring-driven fade from 100% -> 0% starting the exact moment the line
                    // stops being active (never snapping off after a short pause!), and smoothly
                    // lifting back up when browsing manually or hovering to seek.
                    let smooth_fade = past_fade_keep * past_fade_keep * 0.86;
                    let browse_floor = browse_reveal * 0.48;
                    let visibility =
                        smooth_fade.max(browse_floor).max(hov_t * 0.88).clamp(0.0, 0.95);

                    if visibility > 0.005 {
                        let line_scale = 0.90 + 0.22 * focus_t;
                        let scale_origin = vec2(base_x, screen_y + m.height * 0.5);
                        let col = visuals
                            .lyric_accent
                            .lerp(visuals.lyric_inactive, 0.30)
                            .alpha(visibility * edge_fade * ui.opacity);
                        let mut row_y = screen_y;
                        for row in &m.rows {
                            for &(w_idx, x_off, _) in &row.words {
                                let word = &line.words[w_idx];
                                let layout = ui.ctx.text.layout(&word.text, &base_style);
                                let mut p = ui.ctx.painter(ui.layer, clip_rect);
                                p.text_scaled(
                                    vec2(base_x + x_off, row_y),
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
                    let col = visuals.lyric_inactive.alpha(
                        ((base_alpha + browse_reveal * 0.14 + hov_t * 0.46).min(0.92))
                            * edge_fade
                            * ui.opacity,
                    );
                    let line_scale = 0.90 + 0.22 * focus_t;
                    let scale_origin = vec2(base_x, screen_y + m.height * 0.5);
                    let mut row_y = screen_y;
                    for row in &m.rows {
                        for &(w_idx, x_off, _) in &row.words {
                            let word = &line.words[w_idx];
                            let layout = ui.ctx.text.layout(&word.text, &base_style);
                            let mut p = ui.ctx.painter(ui.layer, clip_rect);
                            p.text_scaled(
                                vec2(base_x + x_off, row_y),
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

    // Sleek minimal pill scrollbar indicator when manually scrolling through lyrics
    paint_smooth_scrollbar_indicator(
        ui,
        bounds,
        view_state.scroll_y,
        max_scroll,
        total_content_h,
        browsing_manually,
        visuals.lyric_accent,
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
    let thumb_h = ((bounds.height() / total_content_h.max(1.0)) * track_h).clamp(28.0, track_h * 0.55);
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

/// Paints 3 softly pulsing musical notes (`♫  ♫  ♫`) during instrumental gaps & pauses in lyrics.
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

/// Paints the active lyric line with ultra-smooth word-by-word blooming light
/// tinted in the active Theater theme's signature color.
#[allow(clippy::too_many_arguments)]
fn paint_active_line_cover_colored_words(
    ui: &mut Ui,
    clip_rect: Rect,
    line: &LyricLine,
    rows: &[WrappedRow],
    origin_x: f32,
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
    let scale_origin = vec2(origin_x, origin_y + total_h * 0.5);

    let mut row_y = origin_y;
    for row in rows {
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

            let wx = origin_x + x_off;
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

/// Renders unsynced (plain) lyrics with the exact same silky spring-damped smooth scroll & edge fade.
fn paint_plain_lyrics_stream(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    visuals: &TheaterVisuals,
    view_state: &mut LyricsViewState,
    i18n: I18n,
) {
    let hdr_h = 26.0_f32;
    let hdr_r = Rect::from_min_size(vec2(bounds.min.x + 16.0, bounds.min.y), vec2(bounds.width() - 32.0, hdr_h));
    ui.in_rect("lyrics_plain_hdr", hdr_r, |ui| {
        static_text(
            ui,
            i18n.t(
                "Текст песни (без синхронизации по времени)",
                "Lyrics (unsynced)",
            ),
            style_small_bold(),
            visuals.artist_col,
        );
    });

    let list_bounds = Rect {
        min: vec2(bounds.min.x, bounds.min.y + hdr_h + 8.0),
        max: bounds.max,
    };
    let text_w = (list_bounds.width() - 40.0).max(200.0);
    let style = TextStyle::new(24.0).weight(Weight::Medium).wrap(text_w);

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
            visuals.lyric_accent.alpha(0.90 * ef * ui.opacity),
        );
    }

    paint_smooth_scrollbar_indicator(
        ui,
        list_bounds,
        view_state.plain_scroll_y,
        max_scroll,
        total_h,
        scrolled_now || ui.ctx.time < view_state.manual_scroll_until,
        visuals.lyric_accent,
    );
}
