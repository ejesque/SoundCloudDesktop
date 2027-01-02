use crate::assets::{Assets, FULL_UV, Icon as AppIcon};
use crate::audio::output::SPECTRUM_BANDS;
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
use rust_glass::prelude::*;
use rust_glass::text::{TextAlign, Weight};

/// Persistent UI animation, smooth scroll, and frequency-spectrum state for Theater Mode.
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
    pub force_snap_scroll: bool,
    pub last_synced_frame: u64,
    pub last_synced_width: i32,
    pub last_track_id: Option<u64>,
    pub smooth_pos: f64,
    pub smooth_pos_valid: bool,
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
            force_snap_scroll: true,
            last_synced_frame: 0,
            last_synced_width: 0,
            last_track_id: None,
            smooth_pos: 0.0,
            smooth_pos_valid: false,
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
            self.smooth_pos = 0.0;
            self.smooth_pos_valid = false;
        }
    }

    /// Snaps synced lyrics immediately to the active playback timestamp on the next frame
    /// (used when toggling lyrics ON, reopening Theater Mode, seeking, or finishing lyrics load).
    pub fn force_resync_scroll(&mut self) {
        self.manual_scroll_until = 0.0;
        self.force_snap_scroll = true;
        self.smooth_pos_valid = false;
    }

    /// Smoothly interpolates the audio clock between WASAPI render chunks at native monitor FPS
    /// so word-by-word highlights glide with zero chunk-staircase jitter and instant seek snapping.
    fn update_smooth_clock(&mut self, reported_pos: f64, is_playing: bool, dt: f32) -> f64 {
        let dt = (dt as f64).clamp(0.0, 0.05);
        if !self.smooth_pos_valid || !is_playing || (reported_pos - self.smooth_pos).abs() > 0.30 {
            self.smooth_pos = reported_pos.max(0.0);
            self.smooth_pos_valid = true;
        } else {
            self.smooth_pos += dt;
            let k = 1.0 - (-12.0 * dt).exp();
            self.smooth_pos = (self.smooth_pos + (reported_pos - self.smooth_pos) * k).max(0.0);
        }
        self.smooth_pos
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

#[inline]
fn is_zen_locked(chrome_visibility: f32) -> bool {
    chrome_visibility < 0.25
}

fn compute_settings_popover_rect(screen: Rect, vis: f32) -> Rect {
    let pop_w = 310.0_f32.min(screen.width() - 32.0);
    // Exact fit with ui.spacing = 0.0: Top pad (16) + Header (28) + Div (17) + Toggle (32) + Bottom pad (16) = 109px
    let pop_h = 114.0_f32;
    let slide_y = (1.0 - vis) * 14.0;
    let pop_x = (screen.max.x - BAR_SIDE_MARGIN - pop_w).max(16.0);
    let pop_y = (screen.max.y - PLAYER_BAR_HEIGHT - PLAYER_BAR_BOTTOM_MARGIN - pop_h - 14.0
        + slide_y)
        .max(NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 12.0);
    Rect::from_min_size(vec2(pop_x, pop_y), vec2(pop_w, pop_h))
}

/// Renders the clean immersive Theater Mode overlay with cover-art ambient lighting,
/// mirrored FFT spectrum, word-synced lyrics, and a compact settings popover for toggling lyrics.
#[allow(clippy::too_many_arguments)]
pub fn show_lyrics_overlay(
    ctx: &mut Context,
    presence: f32,
    navbar_visibility: f32,
    _player_bar_visibility: f32,
    current_track: Option<&Track>,
    lyrics_state: Option<&LyricsLoadState>,
    show_lyrics_enabled: bool,
    settings_open: bool,
    position_secs: f64,
    actual_duration_secs: f64,
    leading_silence_secs: f64,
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
    let smooth_pos = view_state.update_smooth_clock(position_secs, is_playing, ctx.dt);
    view_state.update_spectrum(spectrum, is_playing, ctx.dt);

    // Step compact Theater Settings popover spring up front for exact occlusion checking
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
    let settings_pop_rect = compute_settings_popover_rect(screen, settings_vis);
    let active_popover_rect = if settings_vis > 0.02 {
        Some(settings_pop_rect)
    } else {
        None
    };

    let cols = derive_cover_colors(active_palette, pal.is_dark);

    let top_inset = (NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 8.0) * navbar_visibility;
    let bot_inset = (PLAYER_BAR_HEIGHT + PLAYER_BAR_BOTTOM_MARGIN + 8.0) * navbar_visibility;
    let top_y = screen.min.y + top_inset;
    let bot_y = (screen.max.y - bot_inset).max(top_y + 200.0);
    let slide_offset = (1.0 - presence) * 26.0;

    // 1. Clean cover-art-colored OLED ambient backdrop
    let bg_layer = ctx.layer(Id::new("sc_lyrics_backdrop_layer"), Order::Content);
    let now_time = ctx.time as f32;
    {
        let mut p = ctx.painter(bg_layer, screen);
        let w = screen.width();
        let h = screen.height();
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

        let split_target = if ready_lyrics.is_some() && wide {
            1.0
        } else {
            0.0
        };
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
            let art_col_rect =
                Rect::from_min_size(vec2(cur_x, inner.min.y), vec2(col_w, inner.height()));

            paint_artwork_column(
                &mut ui,
                art_col_rect,
                track,
                &cols,
                &view_state.smoothed_spectrum,
                is_liked,
                is_reposted,
                split_t < 0.45,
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
                        smooth_pos,
                        eff_track_dur,
                        leading_silence_secs,
                        &cols,
                        31.0,
                        active_popover_rect,
                        view_state,
                        assets,
                        i18n,
                        actions,
                    );
                }
            }
        } else if let Some(lyrics) = ready_lyrics {
            let top_h = 142.0;
            paint_compact_header(
                &mut ui,
                Rect::from_min_size(inner.min, vec2(inner.width(), top_h)),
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
                Rect::from_min_size(
                    vec2(inner.min.x, inner.min.y + top_h + 10.0),
                    vec2(inner.width(), (inner.height() - top_h - 10.0).max(160.0)),
                ),
                lyrics,
                smooth_pos,
                eff_track_dur,
                leading_silence_secs,
                &cols,
                25.0,
                active_popover_rect,
                view_state,
                assets,
                i18n,
                actions,
            );
        } else {
            let cw = inner.width().min(460.0);
            paint_artwork_column(
                &mut ui,
                Rect::from_min_size(
                    vec2(inner.center().x - cw * 0.5, inner.min.y),
                    vec2(cw, inner.height()),
                ),
                track,
                &cols,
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

    // 3. Compact Floating Liquid Glass Theater Settings Popover (Lyrics toggle)
    if settings_vis > 0.02 {
        paint_theater_settings_popover(
            ctx,
            settings_pop_rect,
            settings_vis,
            show_lyrics_enabled,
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
    pop_rect: Rect,
    vis: f32,
    show_lyrics_enabled: bool,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    actions: &mut Vec<AppAction>,
) {
    let screen = ctx.screen;
    let pop_w = pop_rect.width();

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
        .corner(Corner::Radius(20.0))
        .material(material)
        .padding(16.0)
        .order(Order::Bar)
        .show(ctx, |ui| {
            ui.opacity = vis;
            ui.spacing = 0.0;
            let content_w = (pop_w - 32.0).max(200.0);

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
        });
}

#[allow(clippy::too_many_arguments)]
fn paint_artwork_column(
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
    let text_align = if centered {
        TextAlign::Center
    } else {
        TextAlign::Left
    };
    let text_w = if centered {
        bounds.width().clamp(220.0, 440.0)
    } else {
        bounds.width().clamp(220.0, 360.0)
    };

    let title_style = TextStyle::new(if centered { 24.0 } else { 22.0 })
        .weight(Weight::Bold)
        .wrap(text_w)
        .align(text_align);
    let artist_style = TextStyle::new(15.0)
        .weight(Weight::Semibold)
        .wrap(text_w)
        .align(text_align);
    let title_h = ui
        .layout_text(&track.title, &title_style)
        .size
        .y
        .clamp(26.0, 108.0);
    let artist_h = ui
        .layout_text(track.artist_name(), &artist_style)
        .size
        .y
        .clamp(20.0, 44.0);

    let spec_h = if centered { 54.0 } else { 44.0 };
    let show_actions = chrome_visibility > 0.05;
    let actions_h = if show_actions { 34.0 } else { 0.0 };
    let extra_h = title_h
        + artist_h
        + actions_h
        + spec_h
        + 48.0
        + if is_loading_lyrics { 22.0 } else { 0.0 };
    let art_sz = bounds
        .width()
        .min(bounds.height() - extra_h)
        .clamp(140.0, if centered { 340.0 } else { 300.0 });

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
            p.shadow(
                art_rect.translate(vec2(0.0, 14.0)),
                Corner::Radius(18.0),
                44.0,
                cols.lyric_aura.alpha(0.34 * op),
            );
            p.shadow(
                art_rect.translate(vec2(0.0, 8.0)),
                Corner::Radius(18.0),
                24.0,
                Color::black(0.68 * op),
            );
        }

        let art_url = track.artwork_500();
        let mut art_clicked = false;
        ui.in_rect("lyrics_art_box", art_rect, |ui| {
            let (_, r) = paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(art_sz), 18.0, pal);
            art_clicked = r.clicked;
        });
        {
            let op = ui.opacity;
            ui.painter()
                .stroke(art_rect, Corner::Radius(18.0), 1.1, cols.cover_rim.fade(op));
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
        let artist_box =
            Rect::from_min_size(vec2(title_x, artist_row.min.y), vec2(text_w, artist_h));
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
                    if is_liked {
                        AppIcon::HeartFilled
                    } else {
                        AppIcon::Heart
                    },
                    Vec2::splat(30.0),
                    15.5,
                    if is_liked {
                        SC_ORANGE
                    } else {
                        rgba8(200, 200, 214, 195)
                    },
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
                    if is_reposted {
                        SC_ORANGE
                    } else {
                        rgba8(200, 200, 214, 195)
                    },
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
        let spec_w = if centered {
            art_sz.max(text_w * 0.85)
        } else {
            art_sz
        };
        let spec_row = ui.allocate(vec2(block_w, spec_h));
        let spec_x = if centered {
            col_rect.center().x - spec_w * 0.5
        } else {
            art_rect.min.x
        };
        let spec_rect = Rect::from_min_size(vec2(spec_x, spec_row.min.y), vec2(spec_w, spec_h));
        paint_clean_spectrum(ui, spec_rect, spectrum, cols.spec_a, cols.spec_b);

        if is_loading_lyrics {
            ui.space(4.0);
            let spin_r = ui.allocate(vec2(block_w, 16.0));
            let spin_cx = if centered {
                spin_r.center().x
            } else {
                art_rect.min.x + 12.0
            };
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

fn paint_clean_spectrum(
    ui: &mut Ui,
    bounds: Rect,
    spectrum: &[f32; SPECTRUM_BANDS],
    col_a: Color,
    col_b: Color,
) {
    let bars = 20usize;
    let half = bars / 2;
    let gap = 5.0_f32;
    let bar_w = ((bounds.width() - gap * (bars - 1) as f32) / bars as f32).clamp(3.0, 7.5);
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

        if val > 0.28 {
            p.shadow(
                bar_rect,
                Corner::Capsule,
                12.0,
                bar_col.alpha(0.32 * val * op),
            );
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
                    if is_liked {
                        AppIcon::HeartFilled
                    } else {
                        AppIcon::Heart
                    },
                    Vec2::splat(32.0),
                    16.0,
                    if is_liked {
                        SC_ORANGE
                    } else {
                        rgba8(200, 200, 214, 195)
                    },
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
        paint_clean_spectrum(ui, spec_r, spectrum, cols.spec_a, cols.spec_b);
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_lyrics_panel(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    actual_duration_secs: f64,
    leading_silence_secs: f64,
    cols: &CoverColors,
    font_size: f32,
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
            leading_silence_secs,
            cols,
            font_size,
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
            font_size,
            popover_rect,
            view_state,
            i18n,
        );
    }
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
    let line_h = (style.size * 1.34).max(30.0);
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
                if aligned_lyric_pos + 0.02 >= line.time_secs && aligned_lyric_pos < line_window_end
                {
                    return Some(fi);
                }
            }
        }
    }

    if let Some(last) = synced.last() {
        if aligned_lyric_pos >= last.end_secs {
            return Some(flow.len() - 1);
        }
    }
    let mut fallback_idx = None;
    for (fi, item) in flow.iter().enumerate() {
        if let LyricFlowItem::Line(li) = *item {
            if aligned_lyric_pos + 0.02 >= synced[li].time_secs {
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
    leading_silence_secs: f64,
    cols: &CoverColors,
    font_size: f32,
    popover_rect: Option<Rect>,
    view_state: &mut LyricsViewState,
    assets: &mut Assets,
    actions: &mut Vec<AppAction>,
) {
    // Speaker-aligned time (no stacked +130ms early lead; auto-compensates SoundCloud silence padding)
    let aligned_lyric_pos =
        lyrics.playback_to_lyric_time(position_secs, actual_duration_secs, leading_silence_secs);
    let max_text_w = (bounds.width() - 48.0).max(200.0);

    let flow = build_lyric_flow(lyrics);
    let active_flow_idx = resolve_active_flow_index(&flow, &lyrics.synced, aligned_lyric_pos);

    let base_style = TextStyle::new(font_size).weight(Weight::Bold);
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

    let auto_target = if let Some(idx) = active_flow_idx {
        let m = &measured[idx];
        (m.y + m.height * 0.5 - bounds.height() * 0.38).clamp(0.0, max_scroll)
    } else {
        0.0
    };

    // Snap immediately whenever lyrics reappear after being toggled off/closed or resized
    let width_i32 = bounds.width().round() as i32;
    let was_hidden_or_skipped = ui.ctx.frame != view_state.last_synced_frame.wrapping_add(1);
    let width_changed = (width_i32 - view_state.last_synced_width).abs() > 12;
    let must_snap = view_state.force_snap_scroll || was_hidden_or_skipped || width_changed;

    view_state.last_synced_frame = ui.ctx.frame;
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

    let clip_rect = Rect {
        min: vec2(
            ui.ctx.screen.min.x,
            (bounds.min.y - 68.0).max(ui.ctx.screen.min.y),
        ),
        max: vec2(
            ui.ctx.screen.max.x,
            (bounds.max.y + 34.0).min(ui.ctx.screen.max.y),
        ),
    };
    let hit_clip_rect = bounds;
    let fade_h = 84.0_f32.min(bounds.height() * 0.24);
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
                        cols.lyric_accent,
                        cols.lyric_aura,
                        pause_vis * edge_fade * ui.opacity,
                    );
                } else if !is_past && end.is_finite() {
                    let ir = Rect::from_center_size(vec2(base_x + 12.0, line_center_y), Vec2::splat(16.0));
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
                    let seek_secs = lyrics.lyric_to_playback_time(
                        line.time_secs,
                        actual_duration_secs,
                        leading_silence_secs,
                    );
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

                if is_active {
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
                        let scale_origin = vec2(base_x, screen_y + m.height * 0.5);
                        let col = cols
                            .lyric_accent
                            .lerp(Color::WHITE, 0.30)
                            .alpha(visibility * edge_fade * ui.opacity);
                        let mut row_y = screen_y;
                        for row in &m.rows {
                            for &(w_idx, x_off, _) in &row.words {
                                let word = &line.words[w_idx];
                                let layout = ui.ctx.text.layout(&word.text, &base_style);
                                ui.ctx.painter(ui.layer, clip_rect).text_scaled(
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
                    let col = Color::WHITE.alpha(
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
                            ui.ctx.painter(ui.layer, clip_rect).text_scaled(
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
    font_size: f32,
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
            style_small_bold(),
            cols.artist_col,
        );
    });

    let body_rect = Rect {
        min: vec2(bounds.min.x, bounds.min.y + hdr_h + 6.0),
        max: bounds.max,
    };
    let max_w = (body_rect.width() - 36.0).max(200.0);
    let plain_style = TextStyle::new((font_size * 0.72).clamp(19.0, 24.0))
        .weight(Weight::Semibold)
        .wrap(max_w);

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
        assert_eq!(flow.len(), 6);
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 2.0), Some(0));
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 6.5), Some(1));
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 8.5), Some(1));
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 10.0), Some(2));
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 15.0), Some(3));
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 19.5), Some(4));
        assert_eq!(resolve_active_flow_index(&flow, &lyrics.synced, 25.0), Some(5));
    }
}
