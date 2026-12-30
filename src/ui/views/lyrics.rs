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
    pub vinyl_arm_spring: Spring,
    pub vinyl_angle: f32,
    pub manual_scroll_until: f64,
    pub force_snap_scroll: bool,
    pub last_synced_frame: u64,
    pub last_synced_theme: Option<TheaterTheme>,
    pub last_synced_width: i32,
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
            vinyl_arm_spring: Spring::new(0.0),
            vinyl_angle: 0.0,
            manual_scroll_until: 0.0,
            force_snap_scroll: true,
            last_synced_frame: 0,
            last_synced_theme: None,
            last_synced_width: 0,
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
            self.force_snap_scroll = true;
        }
    }

    /// Forces the synced lyrics viewport to snap immediately to the active playback timestamp
    /// on the next frame (used when toggling lyrics ON, reopening Theater Mode, seeking, or
    /// switching Theater layouts).
    pub fn force_resync_scroll(&mut self) {
        self.manual_scroll_until = 0.0;
        self.force_snap_scroll = true;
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
    let spec_b = if sat1 > 0.15 {
        c1.lerp(Color::WHITE, 0.34)
    } else {
        lyric_accent.lerp(Color::WHITE, 0.25)
    };

    CoverColors {
        bg_base,
        orb_a: c0,
        orb_b: c1,
        orb_c: c2,
        lyric_accent,
        lyric_aura,
        spec_a: c0.lerp(Color::WHITE, 0.22),
        spec_b,
        cover_rim: lyric_accent.alpha(0.24),
        artist_col: lyric_accent.lerp(Color::WHITE, 0.48).alpha(0.86),
    }
}

/// Computes aspect-fill UVs for a 1:1 square cover artwork stretched edge-to-edge across `rect`.
fn square_aspect_fill_uv(rect: Rect) -> Rect {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    if w >= h {
        let span = (h / w).clamp(0.08, 1.0);
        let pad = (1.0 - span) * 0.5;
        Rect {
            min: vec2(0.0, pad),
            max: vec2(1.0, 1.0 - pad),
        }
    } else {
        let span = (w / h).clamp(0.08, 1.0);
        let pad = (1.0 - span) * 0.5;
        Rect {
            min: vec2(pad, 0.0),
            max: vec2(1.0 - pad, 1.0),
        }
    }
}

#[derive(Clone, Copy)]
struct LyricRenderStyle {
    theme: TheaterTheme,
    font_size: f32,
    centered: bool,
    strict_clip: bool,
    accent_bar_left: bool,
    line_gap: f32,
}

#[inline]
fn is_zen_locked(chrome_visibility: f32) -> bool {
    chrome_visibility < 0.25
}

fn compute_settings_popover_rect(screen: Rect, vis: f32) -> (Rect, bool) {
    let pop_w = 424.0_f32.min(screen.width() - 32.0);
    let max_avail_h = (screen.height()
        - PLAYER_BAR_HEIGHT
        - PLAYER_BAR_BOTTOM_MARGIN
        - NAVBAR_HEIGHT
        - NAVBAR_TOP_MARGIN
        - 32.0)
        .max(260.0);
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
    (Rect::from_min_size(vec2(pop_x, pop_y), vec2(pop_w, pop_h)), needs_scroll)
}

/// Renders the immersive full-viewport Theater Mode overlay with 9 radically distinct
/// cover-art-colored visual architectures + floating Theater Settings popover.
#[allow(clippy::too_many_arguments)]
pub fn show_lyrics_overlay(
    ctx: &mut Context,
    presence: f32,
    navbar_visibility: f32,
    _player_bar_visibility: f32,
    current_track: Option<&Track>,
    lyrics_state: Option<&LyricsLoadState>,
    show_lyrics_enabled: bool,
    theater_theme: TheaterTheme,
    settings_open: bool,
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

    // Smoothly spin the 33⅓ RPM vinyl platter & lower the tonearm when playing
    if is_playing && theater_theme == TheaterTheme::VinylLounge {
        view_state.vinyl_angle = (view_state.vinyl_angle + ctx.dt * 1.12) % std::f32::consts::TAU;
    }
    let arm_target = if theater_theme == TheaterTheme::VinylLounge && is_playing {
        1.0
    } else {
        0.0
    };
    if view_state
        .vinyl_arm_spring
        .step(arm_target, ctx.tuning(Tuning::new(0.45, 0.90)), ctx.dt)
    {
        ctx.request_repaint();
    }

    // Step Theater Settings popover spring up front so we know its exact occlusion rect!
    let cfg_target = if settings_open && navbar_visibility > 0.15 {
        1.0
    } else {
        0.0
    };
    if view_state
        .settings_spring
        .step(cfg_target, ctx.tuning(Tuning::new(0.28, 0.90)), ctx.dt)
    {
        ctx.request_repaint();
    }
    let settings_vis = (view_state.settings_spring.value * presence).clamp(0.0, 1.0);
    let screen = ctx.screen;
    let (settings_pop_rect, settings_needs_scroll) =
        compute_settings_popover_rect(screen, settings_vis);
    let active_popover_rect = if settings_vis > 0.02 {
        Some(settings_pop_rect)
    } else {
        None
    };

    let cols = derive_cover_colors(active_palette, pal.is_dark);

    // Ensure high-res artwork texture is loaded for FullBleed / GlassStage / VinylLounge backdrops
    let cover_tex_id: Option<ImageId> = current_track.and_then(|t| {
        t.artwork_500()
            .and_then(|u| images.get_or_load(&u).map(|tex| tex.id))
            .or_else(|| {
                t.artwork_200()
                    .and_then(|u| images.get_or_load(&u).map(|tex| tex.id))
            })
    });

    // CinemaSubtitles uses 2.39:1 widescreen letterbox bars
    let letterbox_h = if theater_theme == TheaterTheme::CinemaSubtitles {
        (screen.height() * 0.095).clamp(44.0, 88.0)
    } else {
        0.0
    };
    let top_inset = ((NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 8.0) * navbar_visibility).max(letterbox_h);
    let bot_inset =
        ((PLAYER_BAR_HEIGHT + PLAYER_BAR_BOTTOM_MARGIN + 8.0) * navbar_visibility).max(letterbox_h);
    let top_y = screen.min.y + top_inset;
    let bot_y = (screen.max.y - bot_inset).max(top_y + 200.0);
    let slide_offset = (1.0 - presence) * 26.0;

    // 1. Full-screen cover-colored themed backdrop (distinct per layout!)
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
            cover_tex_id,
            &view_state.smoothed_spectrum,
            presence,
            t,
            beat,
            letterbox_h,
        );
    }

    // 2. Interactive Theater Stage — 9 genuinely distinct visual architectures!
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

        let pad_x = (stage_rect.width() * 0.05).clamp(24.0, 84.0);
        let inner = Rect {
            min: vec2(stage_rect.min.x + pad_x, stage_rect.min.y + 10.0),
            max: vec2(stage_rect.max.x - pad_x, stage_rect.max.y - 10.0),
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

        match theater_theme {
            // 1. CLASSIC: Balanced left cover + spectrum | right synced lyrics stream
            TheaterTheme::Classic => {
                paint_layout_classic(
                    &mut ui,
                    inner,
                    wide,
                    track,
                    ready_lyrics,
                    is_loading,
                    position_secs,
                    eff_track_dur,
                    &cols,
                    navbar_visibility,
                    is_liked,
                    is_reposted,
                    active_popover_rect,
                    view_state,
                    pal,
                    i18n,
                    assets,
                    images,
                    actions,
                );
            }

            // 2. MINIMAL FOCUS: Pure OLED #000 + slim top track strip + giant 36px lyrics hero
            TheaterTheme::MinimalFocus => {
                paint_layout_minimal_focus(
                    &mut ui,
                    inner,
                    wide,
                    track,
                    ready_lyrics,
                    is_loading,
                    position_secs,
                    eff_track_dur,
                    &cols,
                    navbar_visibility,
                    is_liked,
                    is_reposted,
                    active_popover_rect,
                    view_state,
                    pal,
                    i18n,
                    assets,
                    images,
                    actions,
                );
            }

            // 3. FULL BLEED: Full-screen cover artwork canvas + floating top-left pill + centered lyrics
            TheaterTheme::FullBleed => {
                paint_layout_full_bleed(
                    &mut ui,
                    inner,
                    wide,
                    track,
                    ready_lyrics,
                    position_secs,
                    eff_track_dur,
                    &cols,
                    navbar_visibility,
                    is_liked,
                    is_reposted,
                    active_popover_rect,
                    view_state,
                    pal,
                    i18n,
                    assets,
                    images,
                    actions,
                );
            }

            // 4. CINEMA SUBTITLES: 2.39:1 widescreen letterbox + center hero poster + 2-line IMAX subtitles
            TheaterTheme::CinemaSubtitles => {
                paint_layout_cinema_subtitles(
                    &mut ui,
                    inner,
                    wide,
                    track,
                    ready_lyrics,
                    position_secs,
                    eff_track_dur,
                    &cols,
                    navbar_visibility,
                    is_liked,
                    is_reposted,
                    view_state,
                    pal,
                    i18n,
                    assets,
                    images,
                    actions,
                );
            }

            // 5. VINYL LOUNGE: Massive 12" spinning LP turntable (cover = center label) + tonearm + liner notes
            TheaterTheme::VinylLounge => {
                paint_layout_vinyl_lounge(
                    &mut ui,
                    inner,
                    wide,
                    track,
                    ready_lyrics,
                    position_secs,
                    eff_track_dur,
                    &cols,
                    cover_tex_id,
                    navbar_visibility,
                    is_liked,
                    is_reposted,
                    active_popover_rect,
                    view_state,
                    pal,
                    i18n,
                    assets,
                    images,
                    actions,
                );
            }

            // 6. AURA PULSE: Giant 360° 64-ray circular FFT orb centerpiece + 3-line focus HUD
            TheaterTheme::AuraPulse => {
                paint_layout_aura_pulse(
                    &mut ui,
                    inner,
                    wide,
                    track,
                    ready_lyrics,
                    position_secs,
                    eff_track_dur,
                    &cols,
                    now_time,
                    navbar_visibility,
                    is_liked,
                    is_reposted,
                    view_state,
                    pal,
                    i18n,
                    assets,
                    images,
                    actions,
                );
            }

            // 7. EDITORIAL POSTER: Flipped Swiss magazine spread — Left giant lyrics + active bar | Right poster
            TheaterTheme::EditorialPoster => {
                paint_layout_editorial_poster(
                    &mut ui,
                    inner,
                    wide,
                    track,
                    ready_lyrics,
                    position_secs,
                    eff_track_dur,
                    &cols,
                    navbar_visibility,
                    is_liked,
                    is_reposted,
                    active_popover_rect,
                    view_state,
                    pal,
                    i18n,
                    assets,
                    images,
                    actions,
                );
            }

            // 8. GLASS STAGE: visionOS unified floating frosted glass card over GPU-blurred cover art
            TheaterTheme::GlassStage => {
                paint_layout_glass_stage(
                    &mut ui,
                    inner,
                    wide,
                    track,
                    ready_lyrics,
                    position_secs,
                    eff_track_dur,
                    &cols,
                    navbar_visibility,
                    is_liked,
                    is_reposted,
                    active_popover_rect,
                    view_state,
                    pal,
                    i18n,
                    assets,
                    images,
                    actions,
                );
            }

            // 9. SPOTLIGHT CENTER: Symmetrical vertical concert hall — top pedestal + centered karaoke
            TheaterTheme::SpotlightCenter => {
                paint_layout_spotlight_center(
                    &mut ui,
                    inner,
                    wide,
                    track,
                    ready_lyrics,
                    position_secs,
                    eff_track_dur,
                    &cols,
                    navbar_visibility,
                    is_liked,
                    is_reposted,
                    active_popover_rect,
                    view_state,
                    pal,
                    i18n,
                    assets,
                    images,
                    actions,
                );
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

    // 3. Floating Liquid Glass Theater Settings Popover (exact fit for all 9 visual style cards!)
    if settings_vis > 0.02 {
        paint_theater_settings_popover(
            ctx,
            settings_pop_rect,
            settings_needs_scroll,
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

// =================================================================================================
// 1. THEMED COVER-ART BACKDROPS
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_theater_backdrop(
    p: &mut Painter<'_>,
    screen: Rect,
    theme: TheaterTheme,
    cols: &CoverColors,
    cover_tex_id: Option<ImageId>,
    spectrum: &[f32; SPECTRUM_BANDS],
    presence: f32,
    t: f32,
    beat: f32,
    letterbox_h: f32,
) {
    let w = screen.width();
    let h = screen.height();

    match theme {
        TheaterTheme::MinimalFocus => {
            // Pure OLED #000000 void with whisper-soft cover aura along top edge
            p.fill(screen, Corner::Radius(0.0), Color::black(0.99 * presence));
            let top_aura = Rect::from_center_size(
                vec2(screen.center().x, screen.min.y + h * 0.08),
                vec2(w * 0.72, h * 0.24),
            );
            p.shadow(
                top_aura,
                Corner::Capsule,
                220.0,
                cols.orb_a.alpha((0.06 + beat * 0.04) * presence),
            );
        }

        TheaterTheme::FullBleed => {
            // Edge-to-edge live cover artwork filling 100% of the viewport!
            p.fill(screen, Corner::Radius(0.0), Color::black(presence));
            if let Some(tex) = cover_tex_id {
                let uv = square_aspect_fill_uv(screen);
                p.image(screen, 0.0, tex, uv, Color::white(0.92 * presence));
                // Gentle dreamy GPU blur so lyrics & controls stay crisp over busy cover art
                p.blur(screen, Corner::Radius(0.0), 12.0);
                // Subtle cover-tinted atmospheric glaze + top/bottom cinematic readability scrim
                p.gradient(
                    screen,
                    Corner::Radius(0.0),
                    Color::black(0.48 * presence),
                    Color::black(0.84 * presence),
                    vec2(0.0, 1.0),
                );
                p.gradient(
                    screen,
                    Corner::Radius(0.0),
                    cols.orb_a.alpha((0.12 + beat * 0.06) * presence),
                    Color::black(0.18 * presence),
                    vec2(1.0, 0.0),
                );
            } else {
                p.gradient(
                    screen,
                    Corner::Radius(0.0),
                    cols.orb_a.alpha(0.32 * presence),
                    Color::black(0.94 * presence),
                    vec2(0.0, 1.0),
                );
            }
        }

        TheaterTheme::GlassStage => {
            // Luminous, lush full-bleed GPU-blurred cover artwork world behind the floating visionOS glass card
            p.fill(screen, Corner::Radius(0.0), rgba8(6, 6, 12, 252).fade(presence));
            if let Some(tex) = cover_tex_id {
                let uv = square_aspect_fill_uv(screen);
                p.image(screen, 0.0, tex, uv, Color::white(0.84 * presence));
                p.blur(screen, Corner::Radius(0.0), 42.0);
                p.gradient(
                    screen,
                    Corner::Radius(0.0),
                    cols.orb_a.alpha((0.18 + beat * 0.08) * presence),
                    Color::black(0.56 * presence),
                    vec2(0.0, 1.0),
                );
            } else {
                let glow_a = Rect::from_center_size(
                    vec2(screen.min.x + w * 0.28, screen.min.y + h * 0.35),
                    vec2(w * 0.56, h * 0.56),
                );
                let glow_b = Rect::from_center_size(
                    vec2(screen.max.x - w * 0.24, screen.max.y - h * 0.30),
                    vec2(w * 0.52, h * 0.52),
                );
                p.shadow(glow_a, Corner::Capsule, 240.0, cols.orb_a.alpha(0.34 * presence));
                p.shadow(glow_b, Corner::Capsule, 240.0, cols.orb_b.alpha(0.30 * presence));
            }
        }

        TheaterTheme::CinemaSubtitles => {
            // Deep theater stage + overhead volumetric spotlight cone + 2.39:1 matte black letterbox bars!
            p.fill(screen, Corner::Radius(0.0), rgba8(2, 2, 4, 253).fade(presence));
            // Overhead stage spotlight cone
            let cone = Rect::from_center_size(
                vec2(screen.center().x + (t * 0.22).sin() * w * 0.04, screen.min.y + h * 0.28),
                vec2(w * 0.42, h * 0.62),
            );
            p.shadow(
                cone,
                Corner::Capsule,
                230.0,
                cols.orb_a.alpha((0.20 + beat * 0.11) * presence),
            );
            let floor_pool = Rect::from_center_size(
                vec2(screen.center().x, screen.max.y - letterbox_h - 32.0),
                vec2(w * 0.62, 56.0),
            );
            p.shadow(
                floor_pool,
                Corner::Capsule,
                160.0,
                cols.orb_b.alpha((0.12 + beat * 0.08) * presence),
            );
            // Crisp matte black 2.39:1 anamorphic letterbox bars
            if letterbox_h > 4.0 {
                let top_bar = Rect::from_min_size(screen.min, vec2(w, letterbox_h));
                let bot_bar = Rect::from_min_size(
                    vec2(screen.min.x, screen.max.y - letterbox_h),
                    vec2(w, letterbox_h),
                );
                p.fill(top_bar, Corner::Radius(0.0), Color::black(0.99 * presence));
                p.fill(bot_bar, Corner::Radius(0.0), Color::black(0.99 * presence));
                let edge_col = cols.lyric_accent.alpha(0.20 * presence);
                p.line(
                    vec2(screen.min.x, top_bar.max.y),
                    vec2(screen.max.x, top_bar.max.y),
                    1.0,
                    edge_col,
                );
                p.line(
                    vec2(screen.min.x, bot_bar.min.y),
                    vec2(screen.max.x, bot_bar.min.y),
                    1.0,
                    edge_col,
                );
            }
        }

        TheaterTheme::VinylLounge => {
            // Warm studio listening room bathed in soft diagonal cover glow behind the turntable
            p.fill(screen, Corner::Radius(0.0), rgba8(5, 4, 7, 252).fade(presence));
            let deck_glow = Rect::from_center_size(
                vec2(screen.min.x + w * 0.34, screen.center().y),
                vec2(w * 0.44, h * 0.62),
            );
            p.shadow(
                deck_glow,
                Corner::Capsule,
                250.0,
                cols.orb_a.alpha((0.20 + beat * 0.09) * presence),
            );
            let ambient_r = Rect::from_center_size(
                vec2(screen.max.x - w * 0.18, screen.min.y + h * 0.25),
                vec2(w * 0.32, h * 0.38),
            );
            p.shadow(
                ambient_r,
                Corner::Capsule,
                220.0,
                cols.orb_b.alpha((0.12 + beat * 0.05) * presence),
            );
        }

        TheaterTheme::AuraPulse => {
            // Deep cosmic visualizer void with concentric central beat aura
            p.fill(screen, Corner::Radius(0.0), rgba8(2, 2, 5, 252).fade(presence));
            let pulse_orb = Rect::from_center_size(
                vec2(screen.center().x, screen.min.y + h * 0.38),
                Vec2::splat((w.min(h) * (0.36 + beat * 0.10)).max(220.0)),
            );
            p.shadow(
                pulse_orb,
                Corner::Capsule,
                240.0,
                cols.orb_a.alpha((0.22 + beat * 0.16) * presence),
            );
            p.shadow(
                pulse_orb.shrink(40.0),
                Corner::Capsule,
                160.0,
                cols.orb_b.alpha((0.14 + beat * 0.10) * presence),
            );
        }

        TheaterTheme::EditorialPoster => {
            // Architectural gallery canvas with subtle right-side cover wash
            p.fill(screen, Corner::Radius(0.0), rgba8(5, 5, 8, 252).fade(presence));
            let right_wash = Rect {
                min: vec2(screen.min.x + w * 0.60, screen.min.y),
                max: screen.max,
            };
            p.gradient(
                right_wash,
                Corner::Radius(0.0),
                cols.orb_a.alpha((0.12 + beat * 0.05) * presence),
                Color::black(0.18 * presence),
                vec2(0.0, 1.0),
            );
            let corner_orb = Rect::from_center_size(
                vec2(screen.max.x - w * 0.16, screen.min.y + h * 0.24),
                vec2(w * 0.30, h * 0.42),
            );
            p.shadow(
                corner_orb,
                Corner::Capsule,
                220.0,
                cols.orb_b.alpha((0.14 + beat * 0.06) * presence),
            );
        }

        TheaterTheme::SpotlightCenter => {
            // Concert hall: twin sweeping diagonal volumetric stage beams + bottom horizon spectrum wave
            p.fill(screen, Corner::Radius(0.0), rgba8(2, 2, 5, 252).fade(presence));
            let sway = (t * 0.32).sin() * w * 0.07;
            let beam_l = Rect::from_center_size(
                vec2(screen.min.x + w * 0.24 + sway, screen.min.y + h * 0.26),
                vec2(w * 0.30, h * 0.64),
            );
            let beam_r = Rect::from_center_size(
                vec2(screen.max.x - w * 0.24 - sway, screen.min.y + h * 0.26),
                vec2(w * 0.30, h * 0.64),
            );
            p.shadow(
                beam_l,
                Corner::Capsule,
                220.0,
                cols.orb_a.alpha((0.18 + beat * 0.11) * presence),
            );
            p.shadow(
                beam_r,
                Corner::Capsule,
                220.0,
                cols.orb_b.alpha((0.16 + beat * 0.10) * presence),
            );
            // Live subtle bottom concert horizon spectrum
            let horizon_rect = Rect {
                min: vec2(screen.min.x + 24.0, screen.max.y - 160.0),
                max: vec2(screen.max.x - 24.0, screen.max.y - 16.0),
            };
            paint_horizon_spectrum(p, horizon_rect, spectrum, cols, 0.22 * presence);
        }

        TheaterTheme::Classic => {
            // Classic Apple-Music style drifting soft cover-art orbs over deep obsidian base
            p.fill(screen, Corner::Radius(0.0), cols.bg_base.fade(presence));
            let orb_a_x = screen.min.x + w * (0.24 + 0.09 * (t * 0.21).sin());
            let orb_a_y = screen.min.y + h * (0.26 + 0.09 * (t * 0.17).cos());
            let orb_b_x = screen.max.x - w * (0.22 + 0.10 * (t * 0.19 + 1.4).cos());
            let orb_b_y = screen.max.y - h * (0.26 + 0.08 * (t * 0.23 + 0.8).sin());
            let orb_c_x = screen.center().x + w * 0.14 * (t * 0.14 + 2.2).sin();
            let orb_c_y = screen.center().y + h * 0.10 * (t * 0.16 + 1.1).cos();

            p.shadow(
                Rect::from_center_size(vec2(orb_a_x, orb_a_y), vec2(w * 0.44, h * 0.46)),
                Corner::Capsule,
                240.0,
                cols.orb_a.alpha((0.16 + beat * 0.10) * presence),
            );
            p.shadow(
                Rect::from_center_size(vec2(orb_b_x, orb_b_y), vec2(w * 0.42, h * 0.44)),
                Corner::Capsule,
                230.0,
                cols.orb_b.alpha((0.14 + beat * 0.09) * presence),
            );
            p.shadow(
                Rect::from_center_size(vec2(orb_c_x, orb_c_y), vec2(w * 0.32, h * 0.32)),
                Corner::Capsule,
                195.0,
                cols.orb_c.alpha((0.09 + beat * 0.06) * presence),
            );
        }
    }
}

fn paint_horizon_spectrum(
    p: &mut Painter<'_>,
    bounds: Rect,
    spectrum: &[f32; SPECTRUM_BANDS],
    cols: &CoverColors,
    alpha_mul: f32,
) {
    let bars = 36usize;
    let half = bars / 2;
    let gap = 6.0_f32;
    let bw = ((bounds.width() - gap * (bars - 1) as f32) / bars as f32).clamp(3.0, 14.0);
    let total_w = bars as f32 * bw + (bars - 1) as f32 * gap;
    let sx = bounds.center().x - total_w * 0.5;
    let base_y = bounds.max.y;
    let max_h = bounds.height().max(24.0);

    for i in 0..bars {
        let dist = if i < half {
            (half - 1 - i) as f32 / half.max(1) as f32
        } else {
            (i - half) as f32 / half.max(1) as f32
        };
        let band = ((dist * (SPECTRUM_BANDS - 1) as f32).round() as usize).min(SPECTRUM_BANDS - 1);
        let val = spectrum[band].clamp(0.0, 1.0);
        let bh = (4.0 + val * max_h * (1.0 - dist * 0.32)).max(4.0);
        let bx = sx + i as f32 * (bw + gap);
        let bar_r = Rect::from_min_size(vec2(bx, base_y - bh), vec2(bw, bh));
        let col = cols
            .spec_a
            .lerp(cols.spec_b, dist)
            .alpha((0.28 + val * 0.72) * alpha_mul);
        p.fill(bar_r, Corner::Capsule, col);
    }
}

// =================================================================================================
// 2. LAYOUT #1: CLASSIC (Balanced Split: Left Cover + Spectrum | Right Synced Lyrics)
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_layout_classic(
    ui: &mut Ui,
    inner: Rect,
    wide: bool,
    track: &Track,
    ready_lyrics: Option<&TrackLyrics>,
    is_loading: bool,
    position_secs: f64,
    eff_track_dur: f64,
    cols: &CoverColors,
    chrome_visibility: f32,
    is_liked: bool,
    is_reposted: bool,
    popover_rect: Option<Rect>,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let has_lyrics = ready_lyrics.is_some();
    let split_target = if has_lyrics && wide { 1.0 } else { 0.0 };
    if view_state
        .split_spring
        .step(split_target, ui.ctx.tuning(Tuning::new(0.42, 0.90)), ui.ctx.dt)
    {
        ui.ctx.request_repaint();
    }
    let split_t = view_state.split_spring.value.clamp(0.0, 1.0);

    if wide {
        let gap = (inner.width() * 0.05).clamp(30.0, 68.0);
        let split_left_w = (inner.width() * 0.37).clamp(290.0, 430.0);
        let center_w = inner.width().min(500.0);
        let col_w = center_w + (split_left_w - center_w) * split_t;
        let cur_x = (inner.center().x - col_w * 0.5) * (1.0 - split_t) + inner.min.x * split_t;
        let art_col_rect = Rect::from_min_size(vec2(cur_x, inner.min.y), vec2(col_w, inner.height()));

        paint_classic_artwork_column(
            ui,
            art_col_rect,
            track,
            cols,
            &view_state.smoothed_spectrum,
            is_liked,
            is_reposted,
            split_t < 0.45,
            chrome_visibility,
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
                let prev = ui.opacity;
                ui.opacity *= split_t;
                paint_lyrics_panel(
                    ui,
                    right_rect,
                    lyrics,
                    position_secs,
                    eff_track_dur,
                    cols,
                    LyricRenderStyle {
                        theme: TheaterTheme::Classic,
                        font_size: 31.0,
                        centered: false,
                        strict_clip: false,
                        accent_bar_left: false,
                        line_gap: 32.0,
                    },
                    popover_rect,
                    view_state,
                    assets,
                    i18n,
                    actions,
                );
                ui.opacity = prev;
            }
        }
    } else if let Some(lyrics) = ready_lyrics {
        let top_h = 138.0;
        paint_compact_header(
            ui,
            Rect::from_min_size(inner.min, vec2(inner.width(), top_h)),
            track,
            cols,
            &view_state.smoothed_spectrum,
            is_liked,
            chrome_visibility,
            pal,
            assets,
            images,
            actions,
        );
        paint_lyrics_panel(
            ui,
            Rect::from_min_size(
                vec2(inner.min.x, inner.min.y + top_h + 10.0),
                vec2(inner.width(), (inner.height() - top_h - 10.0).max(160.0)),
            ),
            lyrics,
            position_secs,
            eff_track_dur,
            cols,
            LyricRenderStyle {
                theme: TheaterTheme::Classic,
                font_size: 25.0,
                centered: false,
                strict_clip: false,
                accent_bar_left: false,
                line_gap: 26.0,
            },
            popover_rect,
            view_state,
            assets,
            i18n,
            actions,
        );
    } else {
        let cw = inner.width().min(460.0);
        paint_classic_artwork_column(
            ui,
            Rect::from_min_size(vec2(inner.center().x - cw * 0.5, inner.min.y), vec2(cw, inner.height())),
            track,
            cols,
            &view_state.smoothed_spectrum,
            is_liked,
            is_reposted,
            true,
            chrome_visibility,
            is_loading,
            pal,
            assets,
            images,
            actions,
        );
    }
}

// =================================================================================================
// 3. LAYOUT #2: MINIMAL FOCUS (Pure OLED #000 + Slim Top Strip + Giant 36px Lyrics Hero)
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_layout_minimal_focus(
    ui: &mut Ui,
    inner: Rect,
    wide: bool,
    track: &Track,
    ready_lyrics: Option<&TrackLyrics>,
    is_loading: bool,
    position_secs: f64,
    eff_track_dur: f64,
    cols: &CoverColors,
    chrome_visibility: f32,
    is_liked: bool,
    is_reposted: bool,
    popover_rect: Option<Rect>,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    if let Some(lyrics) = ready_lyrics {
        let hdr_h = 78.0_f32;
        let hero_w = inner.width().min(880.0);
        let hero_x = inner.center().x - hero_w * 0.5;
        let hdr_rect = Rect::from_min_size(vec2(hero_x, inner.min.y + 4.0), vec2(hero_w, hdr_h));
        let lyr_rect = Rect::from_min_size(
            vec2(hero_x, inner.min.y + hdr_h + 12.0),
            vec2(hero_w, (inner.height() - hdr_h - 12.0).max(180.0)),
        );
        paint_minimal_header(
            ui,
            hdr_rect,
            track,
            cols,
            &view_state.smoothed_spectrum,
            is_liked,
            chrome_visibility,
            pal,
            assets,
            images,
            actions,
        );
        paint_lyrics_panel(
            ui,
            lyr_rect,
            lyrics,
            position_secs,
            eff_track_dur,
            cols,
            LyricRenderStyle {
                theme: TheaterTheme::MinimalFocus,
                font_size: if wide { 36.0 } else { 27.0 },
                centered: false,
                strict_clip: false,
                accent_bar_left: false,
                line_gap: 34.0,
            },
            popover_rect,
            view_state,
            assets,
            i18n,
            actions,
        );
    } else {
        // Minimal OLED centered hero when lyrics are off
        let cw = inner.width().min(440.0);
        paint_classic_artwork_column(
            ui,
            Rect::from_min_size(vec2(inner.center().x - cw * 0.5, inner.min.y), vec2(cw, inner.height())),
            track,
            cols,
            &view_state.smoothed_spectrum,
            is_liked,
            is_reposted,
            true,
            chrome_visibility,
            is_loading,
            pal,
            assets,
            images,
            actions,
        );
    }
}

// =================================================================================================
// 4. LAYOUT #3: FULL BLEED (Full-Screen Cover Canvas + Floating Pill + Giant Centered Lyrics)
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_layout_full_bleed(
    ui: &mut Ui,
    inner: Rect,
    wide: bool,
    track: &Track,
    ready_lyrics: Option<&TrackLyrics>,
    position_secs: f64,
    eff_track_dur: f64,
    cols: &CoverColors,
    chrome_visibility: f32,
    is_liked: bool,
    is_reposted: bool,
    popover_rect: Option<Rect>,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    if let Some(lyrics) = ready_lyrics {
        // Top-left compact floating Liquid Glass track badge over the full-bleed cover canvas
        let pill_w = inner.width().min(370.0);
        let pill_h = 56.0_f32;
        let pill_r = Rect::from_min_size(vec2(inner.min.x, inner.min.y + 4.0), vec2(pill_w, pill_h));
        {
            let op = ui.opacity;
            let mut p = ui.painter();
            p.blur(pill_r, Corner::Radius(18.0), 18.0);
            p.fill(pill_r, Corner::Radius(18.0), rgba8(8, 8, 12, 168).fade(op));
            p.stroke(pill_r, Corner::Radius(18.0), 1.0, cols.lyric_accent.alpha(0.24 * op));
        }
        ui.in_rect("fb_pill", pill_r.shrink2(vec2(10.0, 8.0)), |ui| {
            let row = ui.allocate(vec2(pill_w - 20.0, 40.0));
            ui.row_in_rect("fb_pill_row", row, |ui| {
                ui.spacing = 10.0;
                let art_url = track.artwork_200();
                let (_, r) = paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(40.0), 9.0, pal);
                if r.clicked && !is_zen_locked(chrome_visibility) {
                    actions.push(AppAction::CloseLyricsMode);
                    actions.push(AppAction::OpenTrack(track.clone()));
                }
                let tw = (pill_w - 116.0).max(110.0);
                ui.vertical(tw, |ui| {
                    ui.spacing = 1.0;
                    static_text(
                        ui,
                        &track.title,
                        TextStyle::new(14.0).weight(Weight::Bold).truncate(tw),
                        Color::WHITE,
                    );
                    static_text(
                        ui,
                        track.artist_name(),
                        TextStyle::new(12.0).weight(Weight::Medium).truncate(tw),
                        cols.artist_col,
                    );
                });
                ui.spacer();
                if chrome_visibility > 0.05 {
                    if icon_button_png(
                        ui,
                        assets,
                        if is_liked { AppIcon::HeartFilled } else { AppIcon::Heart },
                        Vec2::splat(28.0),
                        14.0,
                        if is_liked { SC_ORANGE } else { rgba8(220, 220, 232, 210) },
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
        });

        // Giant centered karaoke lyrics floating directly over the full-bleed cover artwork!
        let lyr_w = inner.width().min(920.0);
        let lyr_top = inner.min.y + pill_h + 14.0;
        let lyr_h = (inner.max.y - lyr_top - 30.0).max(180.0);
        let lyr_rect = Rect::from_min_size(vec2(inner.center().x - lyr_w * 0.5, lyr_top), vec2(lyr_w, lyr_h));
        paint_lyrics_panel(
            ui,
            lyr_rect,
            lyrics,
            position_secs,
            eff_track_dur,
            cols,
            LyricRenderStyle {
                theme: TheaterTheme::FullBleed,
                font_size: if wide { 35.0 } else { 26.0 },
                centered: true,
                strict_clip: false,
                accent_bar_left: false,
                line_gap: 36.0,
            },
            popover_rect,
            view_state,
            assets,
            i18n,
            actions,
        );

        // Subtle horizontal micro-spectrum strip centered at bottom
        let spec_rect = Rect::from_center_size(
            vec2(inner.center().x, inner.max.y - 12.0),
            vec2(inner.width().min(360.0), 18.0),
        );
        paint_clean_spectrum(ui, spec_rect, &view_state.smoothed_spectrum, cols.spec_a, cols.spec_b, true);
    } else {
        // Lyrics OFF: Full-bleed Apple-TV poster hero — huge bold title anchored bottom-left!
        let text_w = inner.width().min(760.0);
        let title_style = TextStyle::new(if wide { 44.0 } else { 32.0 })
            .weight(Weight::Bold)
            .wrap(text_w);
        let title_h = ui.layout_text(&track.title, &title_style).size.y.clamp(42.0, 148.0);
        let block_h = title_h + 116.0;
        let block_r = Rect::from_min_size(
            vec2(inner.min.x, (inner.max.y - block_h - 18.0).max(inner.min.y + 20.0)),
            vec2(text_w, block_h),
        );
        ui.in_rect("fb_poster_title", block_r, |ui| {
            ui.spacing = 10.0;
            // Accent pill tag
            let tag_r = ui.allocate(vec2(52.0, 4.0));
            {
                let op = ui.opacity;
                ui.painter().fill(tag_r, Corner::Capsule, cols.lyric_accent.alpha(0.90 * op));
            }
            let tr = ui.allocate(vec2(text_w, title_h));
            let tl = ui.layout_text(&track.title, &title_style);
            {
                let op = ui.opacity;
                ui.painter().text(tr.min, &tl, Color::WHITE.alpha(op));
            }
            let ar = ui.allocate(vec2(text_w, 30.0));
            ui.row_in_rect("fb_artist_row", ar, |ui| {
                ui.spacing = 12.0;
                static_text(
                    ui,
                    track.artist_name(),
                    TextStyle::new(20.0).weight(Weight::Semibold).truncate(text_w - 110.0),
                    cols.artist_col,
                );
                if chrome_visibility > 0.05 {
                    if icon_button_png(
                        ui,
                        assets,
                        if is_liked { AppIcon::HeartFilled } else { AppIcon::Heart },
                        Vec2::splat(30.0),
                        15.0,
                        if is_liked { SC_ORANGE } else { Color::WHITE.alpha(0.85) },
                        SC_ORANGE,
                        rgba8(255, 255, 255, 22),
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
                        14.5,
                        if is_reposted { SC_ORANGE } else { Color::WHITE.alpha(0.85) },
                        SC_ORANGE,
                        rgba8(255, 255, 255, 22),
                        true,
                    )
                    .clicked
                    {
                        actions.push(AppAction::ToggleRepostTrack(track.clone()));
                    }
                }
            });
            let sr = ui.allocate(vec2(text_w.min(420.0), 34.0));
            paint_clean_spectrum(ui, sr, &view_state.smoothed_spectrum, cols.spec_a, cols.spec_b, false);
        });
    }
}

// =================================================================================================
// 5. LAYOUT #4: CINEMA SUBTITLES (2.39:1 Letterbox + Center Hero Poster + 2-Line IMAX Subtitles!)
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_layout_cinema_subtitles(
    ui: &mut Ui,
    inner: Rect,
    wide: bool,
    track: &Track,
    ready_lyrics: Option<&TrackLyrics>,
    position_secs: f64,
    eff_track_dur: f64,
    cols: &CoverColors,
    chrome_visibility: f32,
    is_liked: bool,
    is_reposted: bool,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    // Film-credit style minimal title card tucked in top-left of the cinema frame
    let cred_w = (inner.width() * 0.36).clamp(180.0, 340.0);
    let cred_r = Rect::from_min_size(vec2(inner.min.x, inner.min.y + 4.0), vec2(cred_w, 54.0));
    ui.in_rect("cinema_credits", cred_r, |ui| {
        ui.spacing = 2.0;
        static_text(
            ui,
            &track.title,
            TextStyle::new(15.0).weight(Weight::Bold).truncate(cred_w),
            Color::WHITE.alpha(0.92),
        );
        static_text(
            ui,
            track.artist_name(),
            TextStyle::new(12.5).weight(Weight::Medium).truncate(cred_w),
            cols.artist_col,
        );
    });

    // Subtle like/repost controls tucked in top-right of the cinema frame
    if chrome_visibility > 0.05 {
        let act_r = Rect::from_min_size(vec2(inner.max.x - 76.0, inner.min.y + 4.0), vec2(76.0, 34.0));
        ui.row_in_rect("cinema_acts", act_r, |ui| {
            ui.spacing = 8.0;
            if icon_button_png(
                ui,
                assets,
                if is_liked { AppIcon::HeartFilled } else { AppIcon::Heart },
                Vec2::splat(30.0),
                15.0,
                if is_liked { SC_ORANGE } else { rgba8(210, 210, 224, 195) },
                SC_ORANGE,
                rgba8(255, 255, 255, 16),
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
                14.5,
                if is_reposted { SC_ORANGE } else { rgba8(210, 210, 224, 195) },
                SC_ORANGE,
                rgba8(255, 255, 255, 16),
                true,
            )
            .clicked
            {
                actions.push(AppAction::ToggleRepostTrack(track.clone()));
            }
        });
    }

    let has_subtitles = ready_lyrics.is_some();
    let sub_h = if has_subtitles { 132.0 } else { 56.0 };
    let art_area_h = (inner.height() - sub_h - 24.0).max(150.0);
    let art_sz = art_area_h.min(inner.width() * 0.48).clamp(156.0, 360.0);
    let art_center = vec2(inner.center().x, inner.min.y + art_area_h * 0.50);
    let art_rect = Rect::from_center_size(art_center, Vec2::splat(art_sz));

    // Double-matted theatrical cinema frame around centered hero artwork
    {
        let op = ui.opacity;
        let frame = art_rect.expand(8.0);
        let mut p = ui.painter();
        p.shadow(
            frame.translate(vec2(0.0, 16.0)),
            Corner::Radius(8.0),
            48.0,
            cols.lyric_aura.alpha(0.38 * op),
        );
        p.fill(frame, Corner::Radius(8.0), rgba8(4, 4, 7, 244).fade(op));
        p.stroke(frame, Corner::Radius(8.0), 1.1, cols.lyric_accent.alpha(0.28 * op));
    }
    let art_url = track.artwork_500();
    let mut clicked = false;
    ui.in_rect("cinema_hero_art", art_rect, |ui| {
        let (_, r) = paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(art_sz), 6.0, pal);
        clicked = r.clicked;
    });
    if clicked && !is_zen_locked(chrome_visibility) {
        actions.push(AppAction::CloseLyricsMode);
        actions.push(AppAction::OpenTrack(track.clone()));
    }

    // Bottom zone: True IMAX 2-line centered movie subtitles (active singing line + faint next line)
    if let Some(lyrics) = ready_lyrics {
        let sub_w = inner.width().min(940.0);
        let sub_rect = Rect::from_min_size(
            vec2(inner.center().x - sub_w * 0.5, inner.max.y - sub_h),
            vec2(sub_w, sub_h),
        );
        paint_cinema_subtitles(
            ui,
            sub_rect,
            lyrics,
            position_secs,
            eff_track_dur,
            cols,
            if wide { 31.0 } else { 24.0 },
            assets,
            i18n,
        );
    } else {
        // Lyrics OFF: Wide cinematic equalizer under the centered poster
        let spec_rect = Rect::from_center_size(
            vec2(inner.center().x, inner.max.y - 26.0),
            vec2(inner.width().min(480.0), 36.0),
        );
        paint_clean_spectrum(ui, spec_rect, &view_state.smoothed_spectrum, cols.spec_a, cols.spec_b, false);
    }
}

/// Dedicated 2-line IMAX movie subtitle renderer (zero vertical scrolling list — pure cinema focus!).
#[allow(clippy::too_many_arguments)]
fn paint_cinema_subtitles(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    actual_duration_secs: f64,
    cols: &CoverColors,
    font_size: f32,
    assets: &mut Assets,
    i18n: I18n,
) {
    if !lyrics.has_synced() {
        let fallback = lyrics
            .plain
            .first()
            .map(String::as_str)
            .unwrap_or(i18n.t("Текст без синхронизации", "Unsynced lyrics"));
        let st = TextStyle::new(font_size * 0.78)
            .weight(Weight::Semibold)
            .wrap(bounds.width() - 32.0)
            .align(TextAlign::Center);
        let layout = ui.layout_text(fallback, &st);
        let op = ui.opacity;
        ui.painter()
            .text_centered(bounds, &layout, Color::WHITE.alpha(0.82 * op), 1.0);
        return;
    }

    let aligned_pos = lyrics.playback_to_lyric_time(position_secs + 0.07, actual_duration_secs);
    let flow = build_lyric_flow(lyrics);
    let active_idx = resolve_active_flow_index(&flow, &lyrics.synced, aligned_pos);
    let max_w = (bounds.width() - 40.0).max(220.0);
    let active_style = TextStyle::new(font_size).weight(Weight::Bold);
    let next_style = TextStyle::new((font_size * 0.60).clamp(15.0, 20.0))
        .weight(Weight::Medium)
        .truncate(max_w)
        .align(TextAlign::Center);

    let center_x = bounds.center().x;
    let main_y = bounds.min.y + 12.0;
    let next_y = bounds.max.y - 34.0;
    let op = ui.opacity;

    match active_idx.and_then(|i| flow.get(i)) {
        Some(LyricFlowItem::Line(li)) => {
            let line = &lyrics.synced[*li];
            let (rows, _h) = wrap_lyric_words(ui, &line.words, &active_style, max_w);
            paint_active_line_cover_colored_words(
                ui,
                bounds.expand(24.0),
                line,
                &rows,
                bounds.min.x,
                center_x,
                true,
                main_y,
                &active_style,
                aligned_pos,
                1.0,
                cols.lyric_accent,
                cols.lyric_aura,
                op,
            );
            // Single faint upcoming subtitle line preview below
            if let Some(next_line) = lyrics.synced.get(*li + 1) {
                let nl = ui.layout_text(&next_line.text, &next_style);
                let nr = Rect::from_min_size(vec2(bounds.min.x + 20.0, next_y), vec2(max_w, 28.0));
                ui.painter()
                    .text_centered(nr, &nl, Color::WHITE.alpha(0.36 * op), 1.0);
            }
        }
        Some(LyricFlowItem::MusicPause { start, end }) => {
            let prog = if end.is_finite() {
                ((aligned_pos - start) / (end - start).max(0.5)).clamp(0.0, 1.0) as f32
            } else {
                0.5 + 0.5 * (ui.ctx.time as f32 * 0.7).sin()
            };
            let music_icon = assets.icon_id(ui.ctx, AppIcon::Music);
            paint_music_pause_notes(
                ui,
                bounds.expand(24.0),
                music_icon,
                center_x - 50.0,
                main_y + 24.0,
                prog,
                ui.ctx.time as f32,
                cols.lyric_accent,
                cols.lyric_aura,
                op,
            );
            // Preview the next incoming lyric line after the instrumental break
            if let Some(next_line) = lyrics.synced.iter().find(|l| l.time_secs >= aligned_pos) {
                let nl = ui.layout_text(&next_line.text, &next_style);
                let nr = Rect::from_min_size(vec2(bounds.min.x + 20.0, next_y), vec2(max_w, 28.0));
                ui.painter()
                    .text_centered(nr, &nl, Color::WHITE.alpha(0.34 * op), 1.0);
            }
        }
        None => {
            if let Some(first) = lyrics.synced.first() {
                let nl = ui.layout_text(&first.text, &next_style);
                let nr = Rect::from_min_size(vec2(bounds.min.x + 20.0, main_y + 18.0), vec2(max_w, 28.0));
                ui.painter()
                    .text_centered(nr, &nl, Color::WHITE.alpha(0.40 * op), 1.0);
            }
        }
    }
}

// =================================================================================================
// 6. LAYOUT #5: VINYL LOUNGE (12-Inch Spinning LP Turntable Deck — Cover IS the Center Label!)
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_layout_vinyl_lounge(
    ui: &mut Ui,
    inner: Rect,
    wide: bool,
    track: &Track,
    ready_lyrics: Option<&TrackLyrics>,
    position_secs: f64,
    eff_track_dur: f64,
    cols: &CoverColors,
    cover_tex_id: Option<ImageId>,
    chrome_visibility: f32,
    is_liked: bool,
    is_reposted: bool,
    popover_rect: Option<Rect>,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let has_lyrics = ready_lyrics.is_some();

    if wide && has_lyrics {
        // Left 50%: Massive 12" Hi-Fi Spinning Vinyl Deck!
        // Right 46%: Printed Vinyl Liner-Notes Header + Airy Synced Lyrics!
        let deck_w = (inner.width() * 0.48).clamp(320.0, 520.0);
        let deck_rect = Rect::from_min_size(inner.min, vec2(deck_w, inner.height()));
        let disc_diam = (deck_w - 42.0).min(inner.height() - 48.0).clamp(240.0, 420.0);
        paint_hifi_turntable(
            ui,
            deck_rect.center(),
            disc_diam,
            cover_tex_id,
            cols,
            view_state.vinyl_angle,
            view_state.vinyl_arm_spring.value,
            &view_state.smoothed_spectrum,
            track,
            chrome_visibility,
            actions,
        );

        let right_x = inner.min.x + deck_w + 28.0;
        let right_w = (inner.max.x - right_x).max(280.0);
        let hdr_h = 88.0_f32;
        let hdr_rect = Rect::from_min_size(vec2(right_x, inner.min.y + 8.0), vec2(right_w, hdr_h));
        ui.in_rect("vinyl_liner_hdr", hdr_rect, |ui| {
            ui.spacing = 4.0;
            let row = ui.allocate(vec2(right_w, 30.0));
            ui.row_in_rect("vinyl_title_row", row, |ui| {
                ui.spacing = 10.0;
                static_text(
                    ui,
                    &track.title,
                    TextStyle::new(22.0).weight(Weight::Bold).truncate(right_w - 86.0),
                    Color::WHITE,
                );
                ui.spacer();
                if chrome_visibility > 0.05 {
                    if icon_button_png(
                        ui,
                        assets,
                        if is_liked { AppIcon::HeartFilled } else { AppIcon::Heart },
                        Vec2::splat(28.0),
                        14.5,
                        if is_liked { SC_ORANGE } else { rgba8(205, 205, 220, 195) },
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
                        Vec2::splat(28.0),
                        14.0,
                        if is_reposted { SC_ORANGE } else { rgba8(205, 205, 220, 195) },
                        SC_ORANGE,
                        rgba8(255, 255, 255, 18),
                        true,
                    )
                    .clicked
                    {
                        actions.push(AppAction::ToggleRepostTrack(track.clone()));
                    }
                }
            });
            static_text(
                ui,
                track.artist_name(),
                TextStyle::new(14.5).weight(Weight::Semibold).truncate(right_w),
                cols.artist_col,
            );
            ui.space(4.0);
            let op = ui.opacity;
            let div = ui.allocate(vec2(right_w, 1.0));
            ui.painter().line(
                vec2(div.min.x, div.center().y),
                vec2(div.max.x, div.center().y),
                1.0,
                cols.lyric_accent.alpha(0.22 * op),
            );
        });

        let lyr_rect = Rect::from_min_size(
            vec2(right_x, inner.min.y + hdr_h + 12.0),
            vec2(right_w, (inner.height() - hdr_h - 12.0).max(160.0)),
        );
        if let Some(lyrics) = ready_lyrics {
            paint_lyrics_panel(
                ui,
                lyr_rect,
                lyrics,
                position_secs,
                eff_track_dur,
                cols,
                LyricRenderStyle {
                    theme: TheaterTheme::VinylLounge,
                    font_size: 26.0,
                    centered: false,
                    strict_clip: false,
                    accent_bar_left: false,
                    line_gap: 28.0,
                },
                popover_rect,
                view_state,
                assets,
                i18n,
                actions,
            );
        }
    } else if let Some(lyrics) = ready_lyrics {
        // Compact narrow stack: spinning mini-platter top + lyrics below
        let top_h = 160.0;
        paint_hifi_turntable(
            ui,
            vec2(inner.min.x + 80.0, inner.min.y + top_h * 0.5),
            132.0,
            cover_tex_id,
            cols,
            view_state.vinyl_angle,
            view_state.vinyl_arm_spring.value,
            &view_state.smoothed_spectrum,
            track,
            chrome_visibility,
            actions,
        );
        let meta_r = Rect::from_min_size(
            vec2(inner.min.x + 170.0, inner.min.y + 38.0),
            vec2((inner.width() - 170.0).max(140.0), 90.0),
        );
        ui.in_rect("vinyl_narrow_meta", meta_r, |ui| {
            ui.spacing = 4.0;
            static_text(ui, &track.title, TextStyle::new(20.0).weight(Weight::Bold).truncate(meta_r.width()), Color::WHITE);
            static_text(ui, track.artist_name(), TextStyle::new(14.0).weight(Weight::Medium).truncate(meta_r.width()), cols.artist_col);
        });
        paint_lyrics_panel(
            ui,
            Rect::from_min_size(
                vec2(inner.min.x, inner.min.y + top_h + 10.0),
                vec2(inner.width(), (inner.height() - top_h - 10.0).max(160.0)),
            ),
            lyrics,
            position_secs,
            eff_track_dur,
            cols,
            LyricRenderStyle {
                theme: TheaterTheme::VinylLounge,
                font_size: 24.0,
                centered: false,
                strict_clip: false,
                accent_bar_left: false,
                line_gap: 26.0,
            },
            popover_rect,
            view_state,
            assets,
            i18n,
            actions,
        );
    } else {
        // Lyrics OFF: Massive centered 12-inch vinyl turntable + bold album typography underneath!
        let meta_h = 104.0;
        let disc_diam = (inner.height() - meta_h - 36.0)
            .min(inner.width() - 60.0)
            .clamp(240.0, 440.0);
        let disc_center = vec2(inner.center().x, inner.min.y + disc_diam * 0.5 + 14.0);
        paint_hifi_turntable(
            ui,
            disc_center,
            disc_diam,
            cover_tex_id,
            cols,
            view_state.vinyl_angle,
            view_state.vinyl_arm_spring.value,
            &view_state.smoothed_spectrum,
            track,
            chrome_visibility,
            actions,
        );
        let meta_r = Rect::from_min_size(
            vec2(inner.center().x - 280.0, disc_center.y + disc_diam * 0.5 + 20.0),
            vec2(560.0_f32.min(inner.width()), meta_h),
        );
        ui.in_rect("vinyl_center_meta", meta_r, |ui| {
            ui.spacing = 6.0;
            let tr = ui.allocate(vec2(meta_r.width(), 32.0));
            let tl = ui.layout_text(
                &track.title,
                &TextStyle::new(26.0).weight(Weight::Bold).truncate(meta_r.width()).align(TextAlign::Center),
            );
            let op = ui.opacity;
            ui.painter().text_centered(tr, &tl, Color::WHITE.alpha(op), 1.0);
            let ar = ui.allocate(vec2(meta_r.width(), 22.0));
            let al = ui.layout_text(
                track.artist_name(),
                &TextStyle::new(16.0).weight(Weight::Semibold).truncate(meta_r.width()).align(TextAlign::Center),
            );
            ui.painter().text_centered(ar, &al, cols.artist_col.alpha(op), 1.0);
            let _ = (pal, images);
        });
    }
}

/// Renders a true 12-inch Hi-Fi analog turntable where the track's cover artwork IS the
/// circular center record label inside spinning grooves + strobe platter + metallic S-tonearm.
#[allow(clippy::too_many_arguments)]
fn paint_hifi_turntable(
    ui: &mut Ui,
    center: Vec2,
    diam: f32,
    cover_tex_id: Option<ImageId>,
    cols: &CoverColors,
    angle: f32,
    arm_engaged: f32,
    spectrum: &[f32; SPECTRUM_BANDS],
    track: &Track,
    chrome_visibility: f32,
    actions: &mut Vec<AppAction>,
) {
    let r = diam * 0.5;
    let platter_rect = Rect::from_center_size(center, Vec2::splat(diam + 18.0));
    let disc_rect = Rect::from_center_size(center, Vec2::splat(diam));
    let op = ui.opacity;

    {
        let mut p = ui.painter();
        // Brushed dark-aluminum platter rim & deep ambient cover glow
        p.shadow(
            platter_rect.translate(vec2(0.0, 14.0)),
            Corner::Capsule,
            46.0,
            Color::black(0.80 * op),
        );
        p.shadow(platter_rect, Corner::Capsule, 54.0, cols.orb_a.alpha(0.32 * op));
        p.fill(platter_rect, Corner::Capsule, rgba8(24, 24, 30, 246).fade(op));
        p.stroke(platter_rect, Corner::Capsule, 1.5, Color::white(0.14 * op));

        // Technics-style precision strobe dots orbiting the platter rim
        let dots = 48usize;
        let dot_r = r + 5.0;
        for i in 0..dots {
            let a = angle * 0.6 + (i as f32 / dots as f32) * std::f32::consts::TAU;
            let pos = center + vec2(a.cos(), a.sin()) * dot_r;
            let band = (i % SPECTRUM_BANDS).min(SPECTRUM_BANDS - 1);
            let glow = 0.22 + spectrum[band] * 0.55;
            p.fill(
                Rect::from_center_size(pos, Vec2::splat(2.4)),
                Corner::Capsule,
                cols.lyric_accent.alpha(glow * op),
            );
        }

        // Glossy black 12-inch vinyl LP surface
        p.fill(disc_rect, Corner::Capsule, rgba8(9, 9, 12, 255).fade(op));
        p.stroke(disc_rect, Corner::Capsule, 1.0, Color::white(0.10 * op));

        // 10 concentric precision micro-grooves
        for g in 1..=10 {
            let inset = g as f32 * (r * 0.056);
            let alpha = if g == 4 || g == 8 { 0.095 } else { 0.042 };
            p.stroke(disc_rect.shrink(inset), Corner::Capsule, 0.75, Color::white(alpha * op));
        }

        // Rotating 33⅓ RPM dual anisotropic vinyl specular reflections!
        let sheen_r = r * 0.72;
        p.arc(
            center,
            sheen_r,
            r * 0.24,
            angle,
            0.88,
            Color::white(0.0),
            cols.lyric_accent.alpha(0.20 * op),
        );
        p.arc(
            center,
            sheen_r,
            r * 0.24,
            angle + std::f32::consts::PI,
            0.88,
            Color::white(0.0),
            cols.lyric_accent.alpha(0.15 * op),
        );

        // Cover Artwork AS the circular center record label!
        let label_diam = diam * 0.42;
        let label_rect = Rect::from_center_size(center, Vec2::splat(label_diam));
        p.fill(label_rect.expand(4.0), Corner::Capsule, rgba8(16, 16, 20, 250).fade(op));
        if let Some(tex) = cover_tex_id {
            p.image(label_rect, label_diam * 0.5, tex, FULL_UV, Color::white(op));
        } else {
            p.fill(label_rect, Corner::Capsule, cols.orb_a.alpha(0.88 * op));
        }
        p.stroke(label_rect, Corner::Capsule, 1.6, cols.lyric_accent.alpha(0.60 * op));

        // Chrome center spindle hole
        p.fill(
            Rect::from_center_size(center, Vec2::splat(16.0)),
            Corner::Capsule,
            rgba8(18, 18, 22, 255).fade(op),
        );
        p.fill(
            Rect::from_center_size(center, Vec2::splat(8.0)),
            Corner::Capsule,
            rgba8(218, 222, 232, 235).fade(op),
        );

        // Articulated metallic S-tonearm (swings onto the groove when playing, parks at rest when paused!)
        let pivot = vec2(center.x + r * 0.88, center.y - r * 0.72);
        let rest_angle = 1.68_f32;
        let play_angle = 2.06_f32;
        let arm_a = rest_angle + (play_angle - rest_angle) * arm_engaged;
        let arm_len = r * 1.18;
        let elbow = pivot + vec2(arm_a.cos(), arm_a.sin()) * (arm_len * 0.62);
        let tip_a = arm_a + 0.24;
        let tip = elbow + vec2(tip_a.cos(), tip_a.sin()) * (arm_len * 0.44);
        let counterweight = pivot - vec2(arm_a.cos(), arm_a.sin()) * (r * 0.20);

        // Tonearm gimbal base
        p.fill(
            Rect::from_center_size(pivot, Vec2::splat(34.0)),
            Corner::Capsule,
            rgba8(32, 33, 40, 246).fade(op),
        );
        p.stroke(
            Rect::from_center_size(pivot, Vec2::splat(34.0)),
            Corner::Capsule,
            1.2,
            Color::white(0.20 * op),
        );
        // Counterweight + S-arm tube
        p.line(counterweight, pivot, 7.0, rgba8(164, 168, 180, 225).fade(op));
        p.line(pivot, elbow, 3.8, rgba8(218, 222, 234, 220).fade(op));
        p.line(elbow, tip, 3.4, rgba8(218, 222, 234, 220).fade(op));
        p.fill(
            Rect::from_center_size(pivot, Vec2::splat(14.0)),
            Corner::Capsule,
            rgba8(200, 204, 216, 240).fade(op),
        );
        // Headshell & glowing cover-colored stylus LED
        p.fill(
            Rect::from_center_size(tip, Vec2::splat(11.0)),
            Corner::Radius(3.0),
            rgba8(26, 26, 32, 250).fade(op),
        );
        p.shadow(
            Rect::from_center_size(tip, Vec2::splat(10.0)),
            Corner::Capsule,
            14.0,
            cols.lyric_accent.alpha((0.40 + 0.55 * arm_engaged) * op),
        );
        p.fill(
            Rect::from_center_size(tip, Vec2::splat(5.0)),
            Corner::Capsule,
            cols.lyric_accent.alpha(op),
        );
    }

    // Click on center label opens Track detail
    let label_hit = Rect::from_center_size(center, Vec2::splat(diam * 0.42));
    let resp = ui.interact(ui.make_id("vinyl_label_hit"), label_hit, Sense::Click);
    if resp.hovered && !is_zen_locked(chrome_visibility) {
        ui.ctx.set_cursor_pointer();
    }
    if resp.clicked && !is_zen_locked(chrome_visibility) {
        actions.push(AppAction::CloseLyricsMode);
        actions.push(AppAction::OpenTrack(track.clone()));
    }
}

// =================================================================================================
// 7. LAYOUT #6: AURA PULSE (Giant 360° 64-Ray Circular FFT Audio Orb + 3-Line Focus HUD!)
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_layout_aura_pulse(
    ui: &mut Ui,
    inner: Rect,
    wide: bool,
    track: &Track,
    ready_lyrics: Option<&TrackLyrics>,
    position_secs: f64,
    eff_track_dur: f64,
    cols: &CoverColors,
    now_time: f32,
    chrome_visibility: f32,
    is_liked: bool,
    is_reposted: bool,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let has_lyrics = ready_lyrics.is_some();
    let hud_h = if has_lyrics { 188.0 } else { 116.0 };
    let orb_zone_h = (inner.height() - hud_h - 10.0).max(200.0);
    let art_sz = (orb_zone_h * 0.56).min(inner.width() * 0.34).clamp(134.0, if has_lyrics { 206.0 } else { 256.0 });
    let orb_center = vec2(inner.center().x, inner.min.y + orb_zone_h * 0.48);
    let art_rect = Rect::from_center_size(orb_center, Vec2::splat(art_sz));

    // 64-ray 360° harmonic FFT visualizer + counter-rotating orbital energy arcs
    {
        let op = ui.opacity;
        let base_r = art_sz * 0.5 + 10.0;
        let max_ray = (art_sz * 0.34).clamp(38.0, 74.0);
        let mut p = ui.painter();

        // Outer concentric guide rings
        p.stroke(
            Rect::from_center_size(orb_center, Vec2::splat((base_r + max_ray * 0.55) * 2.0)),
            Corner::Capsule,
            0.9,
            cols.lyric_accent.alpha(0.12 * op),
        );
        p.arc(
            orb_center,
            base_r + max_ray * 0.72,
            2.0,
            now_time * 0.42,
            1.45,
            cols.spec_a.alpha(0.0),
            cols.spec_a.alpha(0.50 * op),
        );
        p.arc(
            orb_center,
            base_r + max_ray * 0.72,
            2.0,
            now_time * 0.42 + std::f32::consts::PI,
            1.45,
            cols.spec_b.alpha(0.0),
            cols.spec_b.alpha(0.50 * op),
        );
        p.arc(
            orb_center,
            base_r + max_ray * 0.35,
            1.3,
            -now_time * 0.28,
            1.9,
            cols.lyric_accent.alpha(0.0),
            cols.lyric_accent.alpha(0.26 * op),
        );

        let rays = 64usize;
        let half = rays / 2;
        for i in 0..rays {
            let ang = (i as f32 / rays as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let mir = if i < half { i } else { rays - 1 - i };
            let band = ((mir * (SPECTRUM_BANDS - 1)) / half.max(1)).min(SPECTRUM_BANDS - 1);
            let val = view_state.smoothed_spectrum[band].clamp(0.0, 1.0);
            let len = 5.0 + val * max_ray;
            let dir = vec2(ang.cos(), ang.sin());
            let ray_col = cols
                .spec_a
                .lerp(cols.spec_b, mir as f32 / half.max(1) as f32)
                .lerp(Color::WHITE, val * 0.38)
                .alpha((0.26 + val * 0.74) * op);
            p.line(orb_center + dir * base_r, orb_center + dir * (base_r + len), 2.8, ray_col);
        }
    }

    // Circular cover-art core
    let art_url = track.artwork_500();
    let mut clicked = false;
    ui.in_rect("aura_core_art", art_rect, |ui| {
        let (_, r) = paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(art_sz), art_sz * 0.5, pal);
        clicked = r.clicked;
    });
    {
        let op = ui.opacity;
        ui.painter()
            .stroke(art_rect, Corner::Capsule, 1.6, cols.lyric_accent.alpha(0.55 * op));
    }
    if clicked && !is_zen_locked(chrome_visibility) {
        actions.push(AppAction::CloseLyricsMode);
        actions.push(AppAction::OpenTrack(track.clone()));
    }

    // Compact centered title + artist right under the orb
    let meta_y = inner.min.y + orb_zone_h - 4.0;
    let meta_w = inner.width().min(620.0);
    let meta_r = Rect::from_min_size(vec2(inner.center().x - meta_w * 0.5, meta_y), vec2(meta_w, 48.0));
    ui.in_rect("aura_meta", meta_r, |ui| {
        ui.spacing = 2.0;
        let tr = ui.allocate(vec2(meta_w, 24.0));
        let tl = ui.layout_text(
            &track.title,
            &TextStyle::new(if has_lyrics { 18.0 } else { 24.0 })
                .weight(Weight::Bold)
                .truncate(meta_w)
                .align(TextAlign::Center),
        );
        let op = ui.opacity;
        ui.painter().text_centered(tr, &tl, Color::WHITE.alpha(op), 1.0);
        let sub_r = ui.allocate(vec2(meta_w, 22.0));
        ui.row_in_rect("aura_sub", sub_r, |ui| {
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
                    Vec2::splat(22.0),
                    13.0,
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
                    Vec2::splat(22.0),
                    12.5,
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
    });

    // Bottom HUD: Dedicated 3-Line Centered Focus Window (Prev / Active / Next) when Lyrics ON!
    if let Some(lyrics) = ready_lyrics {
        let hud_w = inner.width().min(860.0);
        let hud_rect = Rect::from_min_size(
            vec2(inner.center().x - hud_w * 0.5, meta_r.max.y + 8.0),
            vec2(hud_w, (inner.max.y - meta_r.max.y - 8.0).max(118.0)),
        );
        paint_three_line_focus_hud(
            ui,
            hud_rect,
            lyrics,
            position_secs,
            eff_track_dur,
            cols,
            if wide { 29.0 } else { 22.0 },
            assets,
            i18n,
        );
    } else {
        // Lyrics OFF: Full-width panoramic spectrum horizon underneath the circular orb!
        let h_rect = Rect {
            min: vec2(inner.min.x, (meta_r.max.y + 12.0).min(inner.max.y - 44.0)),
            max: vec2(inner.max.x, inner.max.y - 6.0),
        };
        let op = ui.opacity;
        let mut p = ui.painter();
        paint_horizon_spectrum(&mut p, h_rect, &view_state.smoothed_spectrum, cols, 0.85 * op);
    }
}

/// Dedicated 3-Line Centered Focus HUD (faded previous line, bright word-synced center line, next line).
#[allow(clippy::too_many_arguments)]
fn paint_three_line_focus_hud(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    actual_duration_secs: f64,
    cols: &CoverColors,
    font_size: f32,
    assets: &mut Assets,
    i18n: I18n,
) {
    if !lyrics.has_synced() {
        let txt = lyrics
            .plain
            .first()
            .map(String::as_str)
            .unwrap_or(i18n.t("Текст без синхронизации", "Unsynced lyrics"));
        let st = TextStyle::new(font_size * 0.72)
            .weight(Weight::Medium)
            .truncate(bounds.width() - 24.0)
            .align(TextAlign::Center);
        let layout = ui.layout_text(txt, &st);
        let op = ui.opacity;
        ui.painter()
            .text_centered(bounds, &layout, Color::WHITE.alpha(0.76 * op), 1.0);
        return;
    }

    let aligned_pos = lyrics.playback_to_lyric_time(position_secs + 0.07, actual_duration_secs);
    let flow = build_lyric_flow(lyrics);
    let active_idx = resolve_active_flow_index(&flow, &lyrics.synced, aligned_pos);
    let max_w = (bounds.width() - 32.0).max(200.0);
    let center_x = bounds.center().x;
    let op = ui.opacity;

    let side_style = TextStyle::new((font_size * 0.58).clamp(14.0, 18.0))
        .weight(Weight::Medium)
        .truncate(max_w)
        .align(TextAlign::Center);
    let active_style = TextStyle::new(font_size).weight(Weight::Bold);

    let prev_r = Rect::from_min_size(vec2(bounds.min.x + 16.0, bounds.min.y + 4.0), vec2(max_w, 26.0));
    let mid_y = bounds.min.y + 38.0;
    let next_r = Rect::from_min_size(vec2(bounds.min.x + 16.0, bounds.max.y - 30.0), vec2(max_w, 26.0));

    match active_idx.and_then(|i| flow.get(i)) {
        Some(LyricFlowItem::Line(li)) => {
            if *li > 0 {
                let pl = ui.layout_text(&lyrics.synced[*li - 1].text, &side_style);
                ui.painter()
                    .text_centered(prev_r, &pl, cols.lyric_accent.alpha(0.24 * op), 1.0);
            }
            let line = &lyrics.synced[*li];
            let (rows, _) = wrap_lyric_words(ui, &line.words, &active_style, max_w);
            paint_active_line_cover_colored_words(
                ui,
                bounds.expand(20.0),
                line,
                &rows,
                bounds.min.x,
                center_x,
                true,
                mid_y,
                &active_style,
                aligned_pos,
                1.0,
                cols.lyric_accent,
                cols.lyric_aura,
                op,
            );
            if let Some(nl_data) = lyrics.synced.get(*li + 1) {
                let nl = ui.layout_text(&nl_data.text, &side_style);
                ui.painter()
                    .text_centered(next_r, &nl, Color::WHITE.alpha(0.36 * op), 1.0);
            }
        }
        Some(LyricFlowItem::MusicPause { start, end }) => {
            let prog = if end.is_finite() {
                ((aligned_pos - start) / (end - start).max(0.5)).clamp(0.0, 1.0) as f32
            } else {
                0.5 + 0.5 * (ui.ctx.time as f32 * 0.7).sin()
            };
            let music_icon = assets.icon_id(ui.ctx, AppIcon::Music);
            paint_music_pause_notes(
                ui,
                bounds.expand(20.0),
                music_icon,
                center_x - 50.0,
                bounds.center().y,
                prog,
                ui.ctx.time as f32,
                cols.lyric_accent,
                cols.lyric_aura,
                op,
            );
            if let Some(nl_data) = lyrics.synced.iter().find(|l| l.time_secs >= aligned_pos) {
                let nl = ui.layout_text(&nl_data.text, &side_style);
                ui.painter()
                    .text_centered(next_r, &nl, Color::WHITE.alpha(0.34 * op), 1.0);
            }
        }
        None => {
            if let Some(first) = lyrics.synced.first() {
                let nl = ui.layout_text(&first.text, &side_style);
                ui.painter()
                    .text_centered(next_r, &nl, Color::WHITE.alpha(0.38 * op), 1.0);
            }
        }
    }
}

// =================================================================================================
// 8. LAYOUT #7: EDITORIAL POSTER (Flipped Swiss Magazine Spread: Left Lyrics | Right Poster Stack!)
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_layout_editorial_poster(
    ui: &mut Ui,
    inner: Rect,
    wide: bool,
    track: &Track,
    ready_lyrics: Option<&TrackLyrics>,
    position_secs: f64,
    eff_track_dur: f64,
    cols: &CoverColors,
    chrome_visibility: f32,
    is_liked: bool,
    is_reposted: bool,
    popover_rect: Option<Rect>,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    if wide {
        let gap = 42.0_f32;
        let right_w = (inner.width() * 0.35).clamp(270.0, 390.0);
        let left_w = (inner.width() - right_w - gap).max(320.0);
        let left_rect = Rect::from_min_size(inner.min, vec2(left_w, inner.height()));
        let right_rect = Rect::from_min_size(
            vec2(inner.max.x - right_w, inner.min.y),
            vec2(right_w, inner.height()),
        );

        // Vertical architectural hairline dividing the magazine spread
        {
            let div_x = inner.min.x + left_w + gap * 0.5;
            let op = ui.opacity;
            ui.painter().line(
                vec2(div_x, inner.min.y + 18.0),
                vec2(div_x, inner.max.y - 18.0),
                1.0,
                cols.lyric_accent.alpha(0.22 * op),
            );
        }

        // LEFT SPREAD: Giant editorial lyrics (with active vertical accent marker!) OR magazine cover typography
        if let Some(lyrics) = ready_lyrics {
            paint_lyrics_panel(
                ui,
                left_rect,
                lyrics,
                position_secs,
                eff_track_dur,
                cols,
                LyricRenderStyle {
                    theme: TheaterTheme::EditorialPoster,
                    font_size: 33.0,
                    centered: false,
                    strict_clip: false,
                    accent_bar_left: true,
                    line_gap: 34.0,
                },
                popover_rect,
                view_state,
                assets,
                i18n,
                actions,
            );
        } else {
            // Lyrics OFF: Bold Swiss asymmetric magazine title spread on the left!
            let ty_w = left_w.min(540.0);
            let title_style = TextStyle::new(44.0).weight(Weight::Bold).wrap(ty_w);
            let title_h = ui.layout_text(&track.title, &title_style).size.y.clamp(48.0, 180.0);
            let block_h = title_h + 124.0;
            let block_r = Rect::from_min_size(
                vec2(left_rect.min.x, left_rect.center().y - block_h * 0.5),
                vec2(ty_w, block_h),
            );
            ui.in_rect("ed_left_hero", block_r, |ui| {
                ui.spacing = 12.0;
                let rule = ui.allocate(vec2(64.0, 3.0));
                {
                    let op = ui.opacity;
                    ui.painter().fill(rule, Corner::Radius(0.0), cols.lyric_accent.alpha(0.92 * op));
                }
                let tr = ui.allocate(vec2(ty_w, title_h));
                let tl = ui.layout_text(&track.title, &title_style);
                {
                    let op = ui.opacity;
                    ui.painter().text(tr.min, &tl, Color::WHITE.alpha(op));
                }
                static_text(
                    ui,
                    track.artist_name(),
                    TextStyle::new(20.0).weight(Weight::Semibold).truncate(ty_w),
                    cols.artist_col,
                );
                let sr = ui.allocate(vec2(ty_w.min(360.0), 34.0));
                paint_clean_spectrum(ui, sr, &view_state.smoothed_spectrum, cols.spec_a, cols.spec_b, true);
            });
        }

        // RIGHT SPREAD: Crisp Swiss Gallery Poster Column (sharp matte frame + right-aligned metadata!)
        let art_sz = (right_w - 28.0).min(inner.height() * 0.46).clamp(170.0, 290.0);
        let poster_h = art_sz + 186.0;
        let poster_y = (right_rect.center().y - poster_h * 0.5).max(right_rect.min.y + 8.0);
        let poster_r = Rect::from_min_size(vec2(right_rect.min.x, poster_y), vec2(right_w, poster_h));

        ui.in_rect("ed_right_poster", poster_r, |ui| {
            ui.spacing = 12.0;
            // Right-pinned gallery-framed square cover print
            let art_row = ui.allocate(vec2(right_w, art_sz + 20.0));
            let art_rect = Rect::from_min_size(
                vec2(art_row.max.x - art_sz - 10.0, art_row.min.y + 10.0),
                Vec2::splat(art_sz),
            );
            {
                let op = ui.opacity;
                let matte = art_rect.expand(10.0);
                let mut p = ui.painter();
                p.shadow(matte.translate(vec2(0.0, 14.0)), Corner::Radius(2.0), 32.0, Color::black(0.75 * op));
                p.fill(matte, Corner::Radius(2.0), rgba8(12, 12, 16, 240).fade(op));
                p.stroke(matte, Corner::Radius(2.0), 1.0, cols.lyric_accent.alpha(0.32 * op));
            }
            let art_url = track.artwork_500();
            let mut clicked = false;
            ui.in_rect("ed_art_box", art_rect, |ui| {
                let (_, r) = paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(art_sz), 2.0, pal);
                clicked = r.clicked;
            });
            if clicked && !is_zen_locked(chrome_visibility) {
                actions.push(AppAction::CloseLyricsMode);
                actions.push(AppAction::OpenTrack(track.clone()));
            }

            // Right-aligned bold track title & artist
            let t_style = TextStyle::new(20.0)
                .weight(Weight::Bold)
                .truncate(right_w)
                .align(TextAlign::Right);
            let tr = ui.allocate(vec2(right_w, 26.0));
            let tl = ui.layout_text(&track.title, &t_style);
            {
                let op = ui.opacity;
                ui.painter().text(vec2(tr.max.x - tl.size.x, tr.min.y), &tl, Color::WHITE.alpha(op));
            }
            let a_style = TextStyle::new(14.5)
                .weight(Weight::Semibold)
                .truncate(right_w)
                .align(TextAlign::Right);
            let ar = ui.allocate(vec2(right_w, 20.0));
            let al = ui.layout_text(track.artist_name(), &a_style);
            {
                let op = ui.opacity;
                ui.painter().text(vec2(ar.max.x - al.size.x, ar.min.y), &al, cols.artist_col.alpha(op));
            }
            // Right-aligned accent bar
            let rule_row = ui.allocate(vec2(right_w, 4.0));
            {
                let op = ui.opacity;
                ui.painter().fill(
                    Rect::from_min_size(vec2(rule_row.max.x - 48.0, rule_row.min.y), vec2(48.0, 2.5)),
                    Corner::Radius(0.0),
                    cols.lyric_accent.alpha(0.75 * op),
                );
            }
            // Right-aligned like/repost + slim spectrum
            if chrome_visibility > 0.05 {
                let act_r = ui.allocate(vec2(right_w, 30.0));
                ui.row_in_rect("ed_acts", act_r, |ui| {
                    ui.spacing = 8.0;
                    ui.spacer();
                    if icon_button_png(
                        ui,
                        assets,
                        if is_liked { AppIcon::HeartFilled } else { AppIcon::Heart },
                        Vec2::splat(28.0),
                        14.5,
                        if is_liked { SC_ORANGE } else { rgba8(205, 205, 220, 195) },
                        SC_ORANGE,
                        rgba8(255, 255, 255, 16),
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
                        Vec2::splat(28.0),
                        14.0,
                        if is_reposted { SC_ORANGE } else { rgba8(205, 205, 220, 195) },
                        SC_ORANGE,
                        rgba8(255, 255, 255, 16),
                        true,
                    )
                    .clicked
                    {
                        actions.push(AppAction::ToggleRepostTrack(track.clone()));
                    }
                });
            }
            let sr = ui.allocate(vec2(right_w, 28.0));
            paint_clean_spectrum(ui, sr, &view_state.smoothed_spectrum, cols.spec_a, cols.spec_b, true);
        });
    } else {
        // Narrow fallback: compact header + left-accented editorial lyrics
        paint_layout_classic(
            ui,
            inner,
            false,
            track,
            ready_lyrics,
            false,
            position_secs,
            eff_track_dur,
            cols,
            chrome_visibility,
            is_liked,
            is_reposted,
            popover_rect,
            view_state,
            pal,
            i18n,
            assets,
            images,
            actions,
        );
    }
}

// =================================================================================================
// 9. LAYOUT #8: GLASS STAGE (visionOS Unified Floating Frosted Card over Blurred Cover World!)
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_layout_glass_stage(
    ui: &mut Ui,
    inner: Rect,
    wide: bool,
    track: &Track,
    ready_lyrics: Option<&TrackLyrics>,
    position_secs: f64,
    eff_track_dur: f64,
    cols: &CoverColors,
    chrome_visibility: f32,
    is_liked: bool,
    is_reposted: bool,
    popover_rect: Option<Rect>,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let has_lyrics = ready_lyrics.is_some();

    if has_lyrics && wide {
        // Single sculpted visionOS horizontal floating frosted glass showcase window!
        let card_w = (inner.width() * 0.88).clamp(680.0, 980.0);
        let card_h = (inner.height() * 0.84).clamp(400.0, 580.0);
        let card = Rect::from_center_size(inner.center(), vec2(card_w, card_h));

        {
            let op = ui.opacity;
            let mut p = ui.painter();
            p.shadow(
                card.translate(vec2(0.0, 18.0)),
                Corner::Radius(32.0),
                48.0,
                Color::black(0.62 * op),
            );
            p.blur(card, Corner::Radius(32.0), 30.0);
            p.gradient(
                card,
                Corner::Radius(32.0),
                Color::white(0.11 * op),
                rgba8(8, 8, 14, 178).fade(op),
                vec2(0.0, 1.0),
            );
            p.stroke(card, Corner::Radius(32.0), 1.2, Color::white(0.22 * op));
            p.stroke(card.shrink(1.0), Corner::Radius(31.0), 1.0, cols.lyric_accent.alpha(0.18 * op));
        }

        let pad = 26.0_f32;
        let left_w = (card_w * 0.37).clamp(240.0, 340.0);
        let left_r = Rect::from_min_size(
            vec2(card.min.x + pad, card.min.y + pad),
            vec2(left_w - pad, card_h - pad * 2.0),
        );
        // Subtle vertical glass hairline inside the unified card
        {
            let div_x = card.min.x + left_w + 10.0;
            let op = ui.opacity;
            ui.painter().line(
                vec2(div_x, card.min.y + 28.0),
                vec2(div_x, card.max.y - 28.0),
                1.0,
                Color::white(0.12 * op),
            );
        }

        // Left side inside card: crisp rounded artwork + centered track info + spectrum
        paint_classic_artwork_column(
            ui,
            left_r,
            track,
            cols,
            &view_state.smoothed_spectrum,
            is_liked,
            is_reposted,
            true,
            chrome_visibility,
            false,
            pal,
            assets,
            images,
            actions,
        );

        // Right side inside card: smoothly clipped synced lyrics
        let right_x = card.min.x + left_w + 26.0;
        let right_r = Rect {
            min: vec2(right_x, card.min.y + 18.0),
            max: vec2(card.max.x - 18.0, card.max.y - 18.0),
        };
        if let Some(lyrics) = ready_lyrics {
            paint_lyrics_panel(
                ui,
                right_r,
                lyrics,
                position_secs,
                eff_track_dur,
                cols,
                LyricRenderStyle {
                    theme: TheaterTheme::GlassStage,
                    font_size: 27.0,
                    centered: false,
                    strict_clip: true,
                    accent_bar_left: false,
                    line_gap: 26.0,
                },
                popover_rect,
                view_state,
                assets,
                i18n,
                actions,
            );
        }
    } else {
        // Lyrics OFF (or narrow): Sculpted vertical visionOS floating portrait album widget!
        let card_w = inner.width().min(390.0);
        let card_h = inner.height().min(520.0);
        let card = Rect::from_center_size(inner.center(), vec2(card_w, card_h));
        {
            let op = ui.opacity;
            let mut p = ui.painter();
            p.shadow(
                card.translate(vec2(0.0, 20.0)),
                Corner::Radius(32.0),
                48.0,
                Color::black(0.65 * op),
            );
            p.blur(card, Corner::Radius(32.0), 30.0);
            p.gradient(
                card,
                Corner::Radius(32.0),
                Color::white(0.12 * op),
                rgba8(8, 8, 14, 182).fade(op),
                vec2(0.0, 1.0),
            );
            p.stroke(card, Corner::Radius(32.0), 1.2, Color::white(0.24 * op));
        }
        paint_classic_artwork_column(
            ui,
            card.shrink(24.0),
            track,
            cols,
            &view_state.smoothed_spectrum,
            is_liked,
            is_reposted,
            true,
            chrome_visibility,
            false,
            pal,
            assets,
            images,
            actions,
        );
    }
}

// =================================================================================================
// 10. LAYOUT #9: SPOTLIGHT CENTER (Symmetrical Vertical Concert Hall: Top Pedestal + Centered Karaoke)
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_layout_spotlight_center(
    ui: &mut Ui,
    inner: Rect,
    wide: bool,
    track: &Track,
    ready_lyrics: Option<&TrackLyrics>,
    position_secs: f64,
    eff_track_dur: f64,
    cols: &CoverColors,
    chrome_visibility: f32,
    is_liked: bool,
    is_reposted: bool,
    popover_rect: Option<Rect>,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    if let Some(lyrics) = ready_lyrics {
        let top_h = (inner.height() * 0.30).clamp(170.0, 224.0);
        let ped_rect = Rect::from_min_size(inner.min, vec2(inner.width(), top_h));
        let lyr_w = inner.width().min(860.0);
        let lyr_rect = Rect::from_min_size(
            vec2(inner.center().x - lyr_w * 0.5, inner.min.y + top_h + 6.0),
            vec2(lyr_w, (inner.height() - top_h - 6.0).max(160.0)),
        );
        paint_spotlight_pedestal(
            ui,
            ped_rect,
            track,
            cols,
            &view_state.smoothed_spectrum,
            is_liked,
            is_reposted,
            chrome_visibility,
            pal,
            assets,
            images,
            actions,
        );
        paint_lyrics_panel(
            ui,
            lyr_rect,
            lyrics,
            position_secs,
            eff_track_dur,
            cols,
            LyricRenderStyle {
                theme: TheaterTheme::SpotlightCenter,
                font_size: if wide { 32.0 } else { 25.0 },
                centered: true,
                strict_clip: false,
                accent_bar_left: false,
                line_gap: 32.0,
            },
            popover_rect,
            view_state,
            assets,
            i18n,
            actions,
        );
    } else {
        // Lyrics OFF: Centered spotlight pedestal hero
        let cw = inner.width().min(480.0);
        paint_classic_artwork_column(
            ui,
            Rect::from_min_size(vec2(inner.center().x - cw * 0.5, inner.min.y), vec2(cw, inner.height())),
            track,
            cols,
            &view_state.smoothed_spectrum,
            is_liked,
            is_reposted,
            true,
            chrome_visibility,
            false,
            pal,
            assets,
            images,
            actions,
        );
    }
}

// =================================================================================================
// 11. THEATER SETTINGS POPOVER (Exact-Fit 3×3 Grid + Architectural Wireframe Previews)
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_theater_settings_popover(
    ctx: &mut Context,
    pop_rect: Rect,
    needs_scroll: bool,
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
    let pop_w = pop_rect.width();
    let pop_h = pop_rect.height();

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
                                .weight(if selected { Weight::Semibold } else { Weight::Medium })
                                .truncate(card_w - 14.0);
                            let label_layout = ui.layout_text(theme.label(i18n.lang), &label_style);
                            let op = ui.opacity;

                            {
                                let mut p = ui.painter();
                                p.fill(r, Corner::Radius(13.0), rgba8(10, 10, 15, 232).fade(op));
                                let preview_area = Rect {
                                    min: vec2(r.min.x + 6.0, r.min.y + 6.0),
                                    max: vec2(r.max.x - 6.0, r.max.y - 24.0),
                                };
                                paint_theme_wireframe_preview(
                                    &mut p,
                                    preview_area,
                                    theme,
                                    cols,
                                    selected || resp.hovered,
                                    op,
                                );
                                p.text(
                                    vec2(r.min.x + 9.0, r.max.y - 18.5),
                                    &label_layout,
                                    if selected || resp.hovered {
                                        Color::WHITE.alpha(op)
                                    } else {
                                        rgba8(208, 208, 224, 224).fade(op)
                                    },
                                );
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
                                    p.stroke(r, Corner::Radius(13.0), 1.6, SC_ORANGE.alpha(0.95 * op));
                                } else {
                                    let border_alpha = 0.13 + gel.hover * 0.25;
                                    p.stroke(r, Corner::Radius(13.0), 1.0, Color::white(border_alpha * op));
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

/// Draws a miniature architectural wireframe preview illustrating each of the 9 unique Theater layouts.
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
    let accent_hi = accent.alpha(0.90 * hi * op);
    let soft_fill = glow.alpha(0.26 * hi * op);

    p.fill(r, Corner::Radius(8.0), rgba8(4, 4, 8, 215).fade(op));
    let cx = r.center().x;
    let cy = r.center().y;

    match theme {
        TheaterTheme::Classic => {
            // Left square cover + right lyric lines
            let sq = Rect::from_min_size(vec2(r.min.x + 9.0, cy - 11.0), Vec2::splat(22.0));
            p.fill(sq, Corner::Radius(5.0), soft_fill);
            p.stroke(sq, Corner::Radius(5.0), 1.0, accent_hi);
            for (k, w) in [(0usize, 36.0_f32), (1, 44.0), (2, 30.0)] {
                let lr = Rect::from_min_size(vec2(r.min.x + 39.0, cy - 8.5 + k as f32 * 7.5), vec2(w, 2.8));
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::MinimalFocus => {
            // Pure black + tiny top-left thumb + huge bold hero lyrics
            p.fill(r, Corner::Radius(8.0), Color::black(0.96 * op));
            p.fill(Rect::from_min_size(vec2(r.min.x + 8.0, r.min.y + 5.0), Vec2::splat(8.0)), Corner::Radius(2.0), accent_hi);
            p.fill(Rect::from_min_size(vec2(r.min.x + 19.0, r.min.y + 8.0), vec2(26.0, 2.2)), Corner::Capsule, line_c);
            for (k, w) in [(0usize, 54.0_f32), (1, 72.0), (2, 44.0)] {
                let lr = Rect::from_min_size(
                    vec2(r.min.x + 10.0, r.min.y + 18.0 + k as f32 * 7.5),
                    vec2(w.min(r.width() - 20.0), if k == 1 { 4.2 } else { 2.8 }),
                );
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::FullBleed => {
            // Full-bleed cover gradient wash + top-left mini pill + centered floating lyrics
            p.gradient(r, Corner::Radius(8.0), glow.alpha(0.50 * hi * op), Color::black(0.82 * op), vec2(0.0, 1.0));
            p.fill(Rect::from_min_size(vec2(r.min.x + 6.0, r.min.y + 5.0), vec2(26.0, 7.0)), Corner::Capsule, Color::black(0.65 * op));
            for (k, w) in [(0usize, 44.0_f32), (1, 60.0), (2, 38.0)] {
                let lr = Rect::from_center_size(vec2(cx, cy + 1.0 + (k as f32 - 1.0) * 7.0), vec2(w, if k == 1 { 3.6 } else { 2.4 }));
                p.fill(lr, Corner::Capsule, if k == 1 { Color::WHITE.alpha(0.95 * op) } else { line_c });
            }
        }
        TheaterTheme::CinemaSubtitles => {
            // Top/bottom matte black letterbox + centered square poster + 2-line movie subtitles at bottom
            p.fill(Rect::from_min_size(r.min, vec2(r.width(), 6.0)), Corner::Radius(0.0), Color::black(0.95 * op));
            p.fill(Rect::from_min_size(vec2(r.min.x, r.max.y - 6.0), vec2(r.width(), 6.0)), Corner::Radius(0.0), Color::black(0.95 * op));
            let sq = Rect::from_center_size(vec2(cx, cy - 4.0), Vec2::splat(16.0));
            p.fill(sq, Corner::Radius(2.0), soft_fill);
            p.stroke(sq, Corner::Radius(2.0), 1.0, accent_hi);
            p.fill(Rect::from_center_size(vec2(cx, r.max.y - 11.5), vec2(54.0, 3.2)), Corner::Capsule, accent_hi);
            p.fill(Rect::from_center_size(vec2(cx, r.max.y - 7.5), vec2(34.0, 2.0)), Corner::Capsule, line_c);
        }
        TheaterTheme::VinylLounge => {
            // Big 12" black LP turntable on left (with cover center label + tonearm) + liner notes on right
            let disc = Rect::from_center_size(vec2(r.min.x + 24.0, cy), Vec2::splat(30.0));
            p.fill(disc, Corner::Capsule, rgba8(16, 16, 20, 250).fade(op));
            p.stroke(disc, Corner::Capsule, 1.0, Color::white(0.28 * hi * op));
            p.fill(Rect::from_center_size(disc.center(), Vec2::splat(12.0)), Corner::Capsule, accent_hi);
            p.line(vec2(disc.max.x + 1.0, disc.min.y + 3.0), vec2(disc.center().x + 8.0, disc.center().y + 6.0), 1.3, Color::white(0.70 * op));
            for (k, w) in [(0usize, 32.0_f32), (1, 40.0), (2, 26.0)] {
                let lr = Rect::from_min_size(vec2(r.min.x + 48.0, cy - 8.0 + k as f32 * 7.5), vec2(w, 2.6));
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::AuraPulse => {
            // Centered circular orb with 12 radial FFT rays + 3-line focus HUD below
            let oc = vec2(cx, r.min.y + 16.0);
            for i in 0..12 {
                let a = (i as f32 / 12.0) * std::f32::consts::TAU;
                let dir = vec2(a.cos(), a.sin());
                let len = if i % 2 == 0 { 5.0 } else { 3.0 };
                p.line(oc + dir * 7.0, oc + dir * (7.0 + len), 1.4, accent_hi);
            }
            p.fill(Rect::from_center_size(oc, Vec2::splat(12.0)), Corner::Capsule, soft_fill);
            p.stroke(Rect::from_center_size(oc, Vec2::splat(12.0)), Corner::Capsule, 1.0, accent_hi);
            p.fill(Rect::from_center_size(vec2(cx, r.max.y - 9.0), vec2(52.0, 3.2)), Corner::Capsule, accent_hi);
            p.fill(Rect::from_center_size(vec2(cx, r.max.y - 4.0), vec2(32.0, 2.0)), Corner::Capsule, line_c);
        }
        TheaterTheme::EditorialPoster => {
            // FLIPPED: Left lyrics with accent ribbon | hairline divider | Right sharp square cover
            p.fill(Rect::from_min_size(vec2(r.min.x + 8.0, cy - 2.0), vec2(2.4, 8.0)), Corner::Capsule, accent_hi);
            for (k, w) in [(0usize, 34.0_f32), (1, 42.0), (2, 28.0)] {
                let lr = Rect::from_min_size(vec2(r.min.x + 14.0, cy - 8.5 + k as f32 * 7.5), vec2(w, 2.8));
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
            p.line(vec2(r.max.x - 32.0, r.min.y + 6.0), vec2(r.max.x - 32.0, r.max.y - 6.0), 0.9, accent.alpha(0.32 * op));
            let sq = Rect::from_min_size(vec2(r.max.x - 26.0, cy - 11.0), Vec2::splat(19.0));
            p.fill(sq, Corner::Radius(1.5), soft_fill);
            p.stroke(sq, Corner::Radius(1.5), 1.0, accent_hi);
        }
        TheaterTheme::GlassStage => {
            // Vivid cover wash + centered floating frosted glass window card
            p.gradient(r, Corner::Radius(8.0), glow.alpha(0.42 * hi * op), cols.orb_b.alpha(0.35 * hi * op), vec2(1.0, 1.0));
            let card = r.shrink2(vec2(10.0, 6.0));
            p.fill(card, Corner::Radius(6.0), rgba8(10, 10, 16, 185).fade(op));
            p.stroke(card, Corner::Radius(6.0), 1.0, Color::white(0.36 * hi * op));
            let sq = Rect::from_min_size(vec2(card.min.x + 6.0, cy - 8.0), Vec2::splat(16.0));
            p.fill(sq, Corner::Radius(4.0), accent_hi);
            for (k, w) in [(0usize, 26.0_f32), (1, 34.0), (2, 22.0)] {
                let lr = Rect::from_min_size(vec2(card.min.x + 27.0, cy - 6.0 + k as f32 * 5.5), vec2(w, 2.2));
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
        TheaterTheme::SpotlightCenter => {
            // Centered top cover pedestal + centered karaoke lines underneath
            let sq = Rect::from_center_size(vec2(cx, r.min.y + 12.0), Vec2::splat(15.0));
            p.fill(sq, Corner::Radius(4.0), soft_fill);
            p.stroke(sq, Corner::Radius(4.0), 1.0, accent_hi);
            for (k, w) in [(0usize, 40.0_f32), (1, 54.0), (2, 32.0)] {
                let lr = Rect::from_center_size(vec2(cx, r.min.y + 25.0 + k as f32 * 6.0), vec2(w, if k == 1 { 3.2 } else { 2.2 }));
                p.fill(lr, Corner::Capsule, if k == 1 { accent_hi } else { line_c });
            }
        }
    }
}

// =================================================================================================
// 12. SHARED BUILDING BLOCKS (Classic Artwork Column, Spotlight Pedestal, Minimal Header, Spectrum)
// =================================================================================================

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
    let art_sz = (bounds.height() - 90.0).clamp(72.0, 122.0);
    let ped_w = bounds.width().min(620.0);
    let ped_rect = Rect::from_min_size(
        vec2(bounds.center().x - ped_w * 0.5, bounds.min.y),
        vec2(ped_w, bounds.height()),
    );
    ui.in_rect("theater_spotlight_ped", ped_rect, |ui| {
        ui.spacing = 6.0;
        let art_row = ui.allocate(vec2(ped_w, art_sz));
        let art_rect = Rect::from_center_size(art_row.center(), Vec2::splat(art_sz));
        {
            let op = ui.opacity;
            let mut p = ui.painter();
            p.shadow(
                Rect::from_center_size(vec2(art_rect.center().x, art_rect.max.y + 2.0), vec2(art_sz * 1.4, 18.0)),
                Corner::Capsule,
                30.0,
                cols.lyric_aura.alpha(0.44 * op),
            );
            p.shadow(art_rect.translate(vec2(0.0, 6.0)), Corner::Radius(14.0), 20.0, Color::black(0.65 * op));
        }
        let art_url = track.artwork_500();
        let mut clicked = false;
        ui.in_rect("spot_art", art_rect, |ui| {
            let (_, r) = paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(art_sz), 14.0, pal);
            clicked = r.clicked;
        });
        {
            let op = ui.opacity;
            ui.painter().stroke(art_rect, Corner::Radius(14.0), 1.0, cols.cover_rim.fade(op));
        }
        if clicked && !is_zen_locked(chrome_visibility) {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        let title_style = TextStyle::new(20.0)
            .weight(Weight::Bold)
            .truncate(ped_w.min(540.0))
            .align(TextAlign::Center);
        let title_row = ui.allocate(vec2(ped_w, 25.0));
        let title_layout = ui.layout_text(&track.title, &title_style);
        {
            let op = ui.opacity;
            ui.painter().text_centered(title_row, &title_layout, Color::WHITE.alpha(op), 1.0);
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

        let spec_row = ui.allocate(vec2(ped_w, 26.0));
        let spec_rect = Rect::from_center_size(spec_row.center(), vec2(ped_w.min(340.0), 24.0));
        paint_clean_spectrum(ui, spec_rect, spectrum, cols.spec_a, cols.spec_b, false);
    });
}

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
        ui.painter().line(
            vec2(bounds.min.x, bounds.max.y - 2.0),
            vec2(bounds.max.x, bounds.max.y - 2.0),
            1.0,
            cols.lyric_accent.alpha(0.14 * op),
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_classic_artwork_column(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    cols: &CoverColors,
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
    let text_align = if centered { TextAlign::Center } else { TextAlign::Left };
    let text_w = if centered {
        bounds.width().clamp(210.0, 440.0)
    } else {
        bounds.width().clamp(220.0, 360.0)
    };

    let title_style = TextStyle::new(if centered { 23.0 } else { 22.0 })
        .weight(Weight::Bold)
        .wrap(text_w)
        .align(text_align);
    let artist_style = TextStyle::new(15.0)
        .weight(Weight::Semibold)
        .wrap(text_w)
        .align(text_align);
    let title_h = ui.layout_text(&track.title, &title_style).size.y.clamp(26.0, 100.0);
    let artist_h = ui.layout_text(track.artist_name(), &artist_style).size.y.clamp(20.0, 44.0);

    let spec_h = if centered { 50.0 } else { 44.0 };
    let show_actions = chrome_visibility > 0.05;
    let actions_h = if show_actions { 34.0 } else { 0.0 };
    let extra_h = title_h + artist_h + actions_h + spec_h + 48.0 + if is_loading_lyrics { 22.0 } else { 0.0 };
    let art_sz = bounds
        .width()
        .min(bounds.height() - extra_h)
        .clamp(132.0, if centered { 330.0 } else { 300.0 });

    let block_w = text_w.max(art_sz);
    let block_h = art_sz + extra_h;
    let start_y = (bounds.center().y - block_h * 0.5).max(bounds.min.y + 4.0);
    let start_x = bounds.center().x - block_w * 0.5;
    let col_rect = Rect::from_min_size(vec2(start_x, start_y), vec2(block_w, block_h));

    ui.in_rect("lyrics_art_col", col_rect, |ui| {
        ui.spacing = 10.0;

        let art_row = ui.allocate(vec2(block_w, art_sz));
        let art_x = if centered {
            col_rect.center().x - art_sz * 0.5
        } else {
            col_rect.min.x
        };
        let art_rect = Rect::from_min_size(vec2(art_x, art_row.min.y), Vec2::splat(art_sz));
        {
            let op = ui.opacity;
            let mut p = ui.painter();
            p.shadow(art_rect.translate(vec2(0.0, 14.0)), Corner::Radius(18.0), 44.0, cols.lyric_aura.alpha(0.34 * op));
            p.shadow(art_rect.translate(vec2(0.0, 8.0)), Corner::Radius(18.0), 24.0, Color::black(0.68 * op));
        }

        let art_url = track.artwork_500();
        let mut art_clicked = false;
        ui.in_rect("lyrics_art_box", art_rect, |ui| {
            let (_, r) = paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(art_sz), 18.0, pal);
            art_clicked = r.clicked;
        });
        {
            let op = ui.opacity;
            ui.painter().stroke(art_rect, Corner::Radius(18.0), 1.1, cols.cover_rim.fade(op));
        }
        if art_clicked && !is_zen_locked(chrome_visibility) {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        ui.space(2.0);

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
            let op = ui.opacity;
            ui.painter().text(
                title_box.min,
                &title_layout,
                if title_resp.hovered && !is_zen_locked(chrome_visibility) {
                    cols.lyric_accent.alpha(op)
                } else {
                    Color::WHITE.alpha(op)
                },
            );
        }
        if title_resp.clicked && !is_zen_locked(chrome_visibility) {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        let artist_row = ui.allocate(vec2(block_w, artist_h));
        let artist_box = Rect::from_min_size(vec2(title_x, artist_row.min.y), vec2(text_w, artist_h));
        let artist_resp = ui.interact(ui.make_id("lyrics_track_artist"), artist_box, Sense::Click);
        if artist_resp.hovered && !is_zen_locked(chrome_visibility) {
            ui.ctx.set_cursor_pointer();
        }
        let artist_layout = ui.layout_text(track.artist_name(), &artist_style);
        {
            let op = ui.opacity;
            ui.painter().text(
                artist_box.min,
                &artist_layout,
                if artist_resp.hovered && !is_zen_locked(chrome_visibility) {
                    Color::WHITE.alpha(op)
                } else {
                    cols.artist_col.alpha(op)
                },
            );
        }
        if artist_resp.clicked && !is_zen_locked(chrome_visibility) {
            if let Some(ref u) = track.user {
                actions.push(AppAction::CloseLyricsMode);
                actions.push(AppAction::OpenUser(u.clone()));
            }
        }

        if show_actions {
            let actions_r = ui.allocate(vec2(block_w, 30.0));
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
                    if is_liked { AppIcon::HeartFilled } else { AppIcon::Heart },
                    Vec2::splat(30.0),
                    15.5,
                    if is_liked { SC_ORANGE } else { rgba8(200, 200, 214, 195) },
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
                    Vec2::splat(30.0),
                    14.5,
                    if is_reposted { SC_ORANGE } else { rgba8(200, 200, 214, 195) },
                    SC_ORANGE,
                    rgba8(255, 255, 255, 18),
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

        ui.space(2.0);
        let spec_w = if centered { art_sz.max(text_w * 0.85) } else { art_sz };
        let spec_row = ui.allocate(vec2(block_w, spec_h));
        let spec_x = if centered { col_rect.center().x - spec_w * 0.5 } else { art_rect.min.x };
        let spec_rect = Rect::from_min_size(vec2(spec_x, spec_row.min.y), vec2(spec_w, spec_h));
        paint_clean_spectrum(ui, spec_rect, spectrum, cols.spec_a, cols.spec_b, false);

        if is_loading_lyrics {
            ui.space(4.0);
            let spin_r = ui.allocate(vec2(block_w, 16.0));
            let spin_cx = if centered { spin_r.center().x } else { art_rect.min.x + 12.0 };
            let angle = (ui.ctx.time as f32 * 4.5) % std::f32::consts::TAU;
            let op = ui.opacity;
            ui.painter().arc(
                vec2(spin_cx, spin_r.center().y),
                6.5,
                2.0,
                angle,
                std::f32::consts::PI * 1.35,
                cols.lyric_accent.alpha(0.0),
                cols.lyric_accent.alpha(0.85 * op),
            );
            ui.ctx.request_repaint();
        }
    });
}

/// Clean mirrored capsule frequency visualizer painted in the active track's cover-art palette.
fn paint_clean_spectrum(
    ui: &mut Ui,
    bounds: Rect,
    spectrum: &[f32; SPECTRUM_BANDS],
    col_a: Color,
    col_b: Color,
    slim: bool,
) {
    let bars = if slim { 22usize } else { 20usize };
    let half = bars / 2;
    let gap = if slim { 3.5_f32 } else { 5.0_f32 };
    let bar_w = ((bounds.width() - gap * (bars - 1) as f32) / bars as f32).clamp(
        if slim { 2.0 } else { 3.0 },
        if slim { 4.2 } else { 7.5 },
    );
    let total_w = bars as f32 * bar_w + (bars - 1) as f32 * gap;
    let start_x = bounds.center().x - total_w * 0.5;
    let cy = bounds.center().y;
    let max_h = (bounds.height() - 4.0).max(12.0);
    let op = ui.opacity;
    let mut p = ui.painter();

    p.line(
        vec2(start_x, cy),
        vec2(start_x + total_w, cy),
        1.0,
        col_a.alpha(0.14 * op),
    );

    for i in 0..bars {
        let dist_from_center = if i < half {
            (half - 1 - i) as f32 / half.max(1) as f32
        } else {
            (i - half) as f32 / half.max(1) as f32
        };
        let band_idx = ((dist_from_center * (SPECTRUM_BANDS - 1) as f32).round() as usize)
            .min(SPECTRUM_BANDS - 1);
        let val = spectrum[band_idx].clamp(0.0, 1.0);
        let env = 1.0 - dist_from_center * 0.28;
        let bh = (3.0 + val * max_h * env).max(3.0);
        let x = start_x + i as f32 * (bar_w + gap);
        let bar_rect = Rect::from_min_size(vec2(x, cy - bh * 0.5), vec2(bar_w, bh));

        let grad_t = i as f32 / (bars - 1).max(1) as f32;
        let bar_col = col_a
            .lerp(col_b, grad_t)
            .lerp(Color::WHITE, val * 0.34)
            .alpha((0.30 + val * 0.70) * op);

        if val > 0.28 && !slim {
            p.shadow(bar_rect, Corner::Capsule, 12.0, bar_col.alpha(0.32 * val * op));
        }
        p.fill(bar_rect, Corner::Capsule, bar_col);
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
        let top_r = ui.allocate(vec2(bounds.width(), 80.0));
        ui.row_in_rect("lyrics_compact_row", top_r, |ui| {
            ui.spacing = 14.0;
            let art_url = track.artwork_200();
            let (_, r) = paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(76.0), 12.0, pal);
            if r.clicked && !is_zen_locked(chrome_visibility) {
                actions.push(AppAction::CloseLyricsMode);
                actions.push(AppAction::OpenTrack(track.clone()));
            }
            let text_w = (bounds.width() - 150.0).max(120.0);
            ui.vertical(text_w, |ui| {
                ui.spacing = 4.0;
                if clickable_text(
                    ui,
                    &track.title,
                    TextStyle::new(18.0).weight(Weight::Bold).wrap(text_w),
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
                    TextStyle::new(14.0).weight(Weight::Medium).truncate(text_w),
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
                    16.0,
                    if is_liked { SC_ORANGE } else { rgba8(200, 200, 214, 195) },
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
        let spec_r = ui.allocate(vec2(bounds.width().min(360.0), 30.0));
        paint_clean_spectrum(ui, spec_r, spectrum, cols.spec_a, cols.spec_b, false);
    });
}

// =================================================================================================
// 13. BULLETPROOF SYNCED & PLAIN LYRICS ENGINE
// =================================================================================================

#[allow(clippy::too_many_arguments)]
fn paint_lyrics_panel(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    actual_duration_secs: f64,
    cols: &CoverColors,
    style_cfg: LyricRenderStyle,
    popover_rect: Option<Rect>,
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
            cols,
            style_cfg,
            popover_rect,
            view_state,
            assets,
            actions,
        );
    } else if lyrics.has_plain() {
        paint_plain_lyrics_stream(
            ui,
            bounds,
            lyrics,
            cols,
            style_cfg,
            popover_rect,
            view_state,
            i18n,
        );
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
    let line_h = (style.size * 1.34).max(30.0);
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

#[derive(Debug, Clone, Copy, PartialEq)]
enum LyricFlowItem {
    Line(usize),
    MusicPause { start: f64, end: f64 },
}

fn build_lyric_flow(lyrics: &TrackLyrics) -> Vec<LyricFlowItem> {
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
    flow
}

/// Pure, deterministic lookup of the active flow item (lyric line or instrumental music-note break)
/// for any playback timestamp `aligned_lyric_pos`. Guaranteed never to drop sync mid-song.
fn resolve_active_flow_index(
    flow: &[LyricFlowItem],
    synced: &[LyricLine],
    aligned_lyric_pos: f64,
) -> Option<usize> {
    if flow.is_empty() || synced.is_empty() {
        return None;
    }

    for (fi, item) in flow.iter().enumerate() {
        match *item {
            LyricFlowItem::MusicPause { start, end } => {
                if aligned_lyric_pos >= start && aligned_lyric_pos < end {
                    return Some(fi);
                }
            }
            LyricFlowItem::Line(li) => {
                let line = &synced[li];
                let next_start = synced
                    .get(li + 1)
                    .map(|n| n.time_secs)
                    .unwrap_or(line.end_secs);
                let has_pause_after = synced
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
                    return Some(fi);
                }
            }
        }
    }

    // Fallback: if past the last line's end, return outro pause; otherwise latest started line.
    if let Some(last) = synced.last() {
        if aligned_lyric_pos >= last.end_secs {
            return Some(flow.len() - 1);
        }
    }
    let mut fallback_idx = None;
    for (fi, item) in flow.iter().enumerate() {
        if let LyricFlowItem::Line(li) = *item {
            if aligned_lyric_pos + 0.06 >= synced[li].time_secs {
                fallback_idx = Some(fi);
            }
        }
    }
    fallback_idx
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
    popover_rect: Option<Rect>,
    view_state: &mut LyricsViewState,
    assets: &mut Assets,
    actions: &mut Vec<AppAction>,
) {
    let aligned_lyric_pos =
        lyrics.playback_to_lyric_time(position_secs + 0.07, actual_duration_secs);
    let max_text_w = (bounds.width() - 48.0).max(200.0);

    let flow = build_lyric_flow(lyrics);
    let active_flow_idx = resolve_active_flow_index(&flow, &lyrics.synced, aligned_lyric_pos);

    let base_style = TextStyle::new(style_cfg.font_size).weight(Weight::Bold);
    let pad_top = bounds.height() * 0.35;
    let pad_bottom = bounds.height() * 0.50;
    let line_gap = style_cfg.line_gap;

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

    let auto_target = if let Some(idx) = active_flow_idx {
        let m = &measured[idx];
        (m.y + m.height * 0.5 - bounds.height() * 0.38).clamp(0.0, max_scroll)
    } else {
        0.0
    };

    // Detect ANY discontinuity (lyrics toggled OFF->ON, Theater Mode reopened, track/theme switch,
    // or container width jump) and IMMEDIATELY snap scroll back to the active playback line!
    let width_i32 = bounds.width().round() as i32;
    let was_hidden_or_skipped = ui.ctx.frame != view_state.last_synced_frame.wrapping_add(1);
    let theme_changed = view_state.last_synced_theme != Some(style_cfg.theme);
    let width_changed = (width_i32 - view_state.last_synced_width).abs() > 12;
    let must_snap =
        view_state.force_snap_scroll || was_hidden_or_skipped || theme_changed || width_changed;

    view_state.last_synced_frame = ui.ctx.frame;
    view_state.last_synced_theme = Some(style_cfg.theme);
    view_state.last_synced_width = width_i32;

    let pointer = ui.ctx.input.pointer;
    let pointer_on_popover = pointer
        .zip(popover_rect)
        .map(|(p, r)| r.contains(p))
        .unwrap_or(false);

    if must_snap {
        view_state.force_snap_scroll = false;
        view_state.manual_scroll_until = 0.0;
        view_state.scroll_spring = Spring::new(auto_target);
        view_state.scroll_y = auto_target;
        view_state.manual_scroll_target = auto_target;
    } else {
        // Silky spring-damped scrolling for BOTH manual wheel browsing AND automatic playback glide
        let pointer_in_bounds = pointer
            .map(|pos| bounds.contains(pos))
            .unwrap_or(false)
            && !pointer_on_popover;
        let was_browsing = ui.ctx.time < view_state.manual_scroll_until;
        if pointer_in_bounds && ui.ctx.input.scroll.y.abs() > 0.01 {
            if !was_browsing {
                view_state.manual_scroll_target = view_state.scroll_y;
            }
            view_state.manual_scroll_target = (view_state.manual_scroll_target
                - ui.ctx.input.scroll.y * 1.45)
                .clamp(0.0, max_scroll);
            view_state.manual_scroll_until = ui.ctx.time + 4.5;
            ui.ctx.request_repaint();
        }

        let browsing_manually = ui.ctx.time < view_state.manual_scroll_until;
        let (scroll_target, scroll_tuning) = if browsing_manually {
            (
                view_state.manual_scroll_target.clamp(0.0, max_scroll),
                Tuning::new(0.24, 0.94),
            )
        } else {
            (auto_target, Tuning::new(0.58, 0.96))
        };

        if view_state
            .scroll_spring
            .step(scroll_target, ui.ctx.tuning(scroll_tuning), ui.ctx.dt)
        {
            ui.ctx.request_repaint();
        }
        view_state.scroll_y = view_state.scroll_spring.value.clamp(0.0, max_scroll);
    }

    let browsing_manually = ui.ctx.time < view_state.manual_scroll_until;

    let clip_rect = if style_cfg.strict_clip {
        bounds
    } else {
        Rect {
            min: vec2(
                ui.ctx.screen.min.x,
                (bounds.min.y - 68.0).max(ui.ctx.screen.min.y),
            ),
            max: vec2(
                ui.ctx.screen.max.x,
                (bounds.max.y + 34.0).min(ui.ctx.screen.max.y),
            ),
        }
    };
    let hit_clip_rect = bounds;
    let fade_h = 84.0_f32.min(bounds.height() * 0.24);
    let base_x = bounds.min.x + if style_cfg.accent_bar_left { 28.0 } else { 20.0 };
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
                    let op = ui.opacity;
                    ui.ctx.painter(ui.layer, clip_rect).image(
                        ir,
                        0.0,
                        music_icon_id,
                        FULL_UV,
                        cols.lyric_accent.alpha(0.20 * edge_fade * op),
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
                if resp.hovered && !pointer_on_popover {
                    ui.ctx.set_cursor_pointer();
                }
                if resp.clicked && !pointer_on_popover {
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
                    resp.hovered && !pointer_on_popover,
                    Tuning::SNAP,
                );

                if hov_t > 0.02 && !is_active {
                    let op = ui.opacity;
                    ui.ctx.painter(ui.layer, clip_rect).fill(
                        line_rect,
                        Corner::Radius(14.0),
                        Color::white(0.06 * hov_t * edge_fade * op),
                    );
                }

                // Editorial theme active vertical accent ribbon tracing the live singing line
                if style_cfg.accent_bar_left && focus_t > 0.04 {
                    let op = ui.opacity;
                    let bar_h = (m.height * 0.86).max(24.0);
                    let bar_r = Rect::from_min_size(
                        vec2(bounds.min.x + 10.0, screen_y + (m.height - bar_h) * 0.5),
                        vec2(3.5, bar_h),
                    );
                    let mut p = ui.ctx.painter(ui.layer, clip_rect);
                    p.shadow(bar_r, Corner::Capsule, 12.0, cols.lyric_aura.alpha(0.42 * focus_t * edge_fade * op));
                    p.fill(bar_r, Corner::Capsule, cols.lyric_accent.alpha(0.92 * focus_t * edge_fade * op));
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
                                ui.ctx.painter(ui.layer, clip_rect).text_scaled(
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
                            ui.ctx.painter(ui.layer, clip_rect).text_scaled(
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
    let op = ui.opacity;
    ui.ctx
        .painter(ui.layer, bounds)
        .fill(thumb_r, Corner::Capsule, accent.alpha(0.42 * vis * op));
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

        p.shadow(r, Corner::Capsule, 16.0, aura.alpha(0.28 * energy * alpha_mul));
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
            p.text_scaled(vec2(wx, row_y - lift), &layout, col, line_scale, scale_origin);
        }
        row_y += row.height;
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_plain_lyrics_stream(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    cols: &CoverColors,
    style_cfg: LyricRenderStyle,
    popover_rect: Option<Rect>,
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
            i18n.t("Текст песни (без синхронизации по времени)", "Lyrics (unsynced)"),
            style_small_bold().align(if style_cfg.centered {
                TextAlign::Center
            } else {
                TextAlign::Left
            }),
            cols.artist_col,
        );
    });

    let body_rect = Rect {
        min: vec2(bounds.min.x, bounds.min.y + hdr_h + 6.0),
        max: bounds.max,
    };
    let max_w = (body_rect.width() - 36.0).max(200.0);
    let plain_style = TextStyle::new((style_cfg.font_size * 0.72).clamp(19.0, 24.0))
        .weight(Weight::Semibold)
        .wrap(max_w)
        .align(if style_cfg.centered {
            TextAlign::Center
        } else {
            TextAlign::Left
        });

    let mut measured_y: Vec<(f32, f32)> = Vec::with_capacity(lyrics.plain.len());
    let mut cursor_y = 18.0_f32;
    for line in &lyrics.plain {
        if line.is_empty() {
            measured_y.push((cursor_y, 16.0));
            cursor_y += 16.0;
        } else {
            let h = ui.ctx.text.layout(line, &plain_style).size.y.max(28.0);
            measured_y.push((cursor_y, h));
            cursor_y += h + 14.0;
        }
    }
    let total_h = cursor_y + 40.0;
    let max_scroll = (total_h - body_rect.height()).max(0.0);

    let pointer = ui.ctx.input.pointer;
    let on_pop = pointer
        .zip(popover_rect)
        .map(|(p, r)| r.contains(p))
        .unwrap_or(false);
    let pointer_in_body = pointer.map(|p| body_rect.contains(p)).unwrap_or(false) && !on_pop;
    let mut scrolled_now = false;
    if pointer_in_body && ui.ctx.input.scroll.y.abs() > 0.01 {
        view_state.plain_scroll_target =
            (view_state.plain_scroll_target - ui.ctx.input.scroll.y * 1.45).clamp(0.0, max_scroll);
        scrolled_now = true;
        ui.ctx.request_repaint();
    }
    view_state.plain_scroll_target = view_state.plain_scroll_target.clamp(0.0, max_scroll);
    if view_state.plain_scroll_spring.step(
        view_state.plain_scroll_target,
        ui.ctx.tuning(Tuning::new(0.24, 0.94)),
        ui.ctx.dt,
    ) {
        ui.ctx.request_repaint();
    }
    view_state.plain_scroll_y = view_state.plain_scroll_spring.value.clamp(0.0, max_scroll);

    let fade_h = 64.0_f32.min(body_rect.height() * 0.22);
    let text_x = body_rect.min.x + 16.0;
    for (line, &(y, h)) in lyrics.plain.iter().zip(measured_y.iter()) {
        if line.is_empty() {
            continue;
        }
        let screen_y = body_rect.min.y + y - view_state.plain_scroll_y;
        if screen_y + h < body_rect.min.y - 40.0 || screen_y > body_rect.max.y + 40.0 {
            continue;
        }
        let cy = screen_y + h * 0.5;
        let top_f = ((cy - body_rect.min.y) / fade_h).clamp(0.0, 1.0);
        let bot_f = ((body_rect.max.y - cy) / fade_h).clamp(0.0, 1.0);
        let ef = (top_f * bot_f).clamp(0.0, 1.0);
        let layout = ui.ctx.text.layout(line, &plain_style);
        let op = ui.opacity;
        ui.ctx.painter(ui.layer, body_rect).text(
            vec2(text_x, screen_y),
            &layout,
            rgba8(232, 232, 244, 224).fade(ef * op),
        );
    }

    paint_smooth_scrollbar_indicator(
        ui,
        body_rect,
        view_state.plain_scroll_y,
        max_scroll,
        total_h,
        scrolled_now || (view_state.plain_scroll_spring.velocity.abs() > 8.0),
        cols.lyric_accent,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_line(t: f64, end: f64, txt: &str) -> LyricLine {
        LyricLine {
            time_secs: t,
            end_secs: end,
            text: txt.to_string(),
            words: vec![LyricWord {
                text: txt.to_string(),
                start_secs: t,
                end_secs: end,
            }],
            has_exact_word_timings: false,
        }
    }

    #[test]
    fn active_flow_lookup_never_loses_sync_across_pauses_and_re_enables() {
        let lyrics = TrackLyrics {
            synced: vec![
                mk_line(5.0, 8.0, "Line one"),
                mk_line(9.0, 12.0, "Line two"),
                mk_line(18.0, 21.0, "Line three after break"),
            ],
            plain: Vec::new(),
            instrumental: false,
            original_duration_secs: Some(30.0),
            matched_title: "Test".into(),
            matched_artist: "Artist".into(),
        };
        let flow = build_lyric_flow(&lyrics);
        // [MusicPause(0..5), Line(0), Line(1), MusicPause(12..18), Line(2), MusicPause(21..inf)]
        assert_eq!(flow.len(), 6);
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 2.0), Some(0));
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 6.5), Some(1));
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 8.5), Some(1)); // short pause keeps Line 0
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 10.0), Some(2));
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 15.0), Some(3)); // long break -> notes
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 19.5), Some(4));
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 25.0), Some(5)); // outro -> notes
    }
}
