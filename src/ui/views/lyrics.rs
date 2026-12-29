use crate::assets::{Assets, Icon as AppIcon};
use crate::audio::output::SPECTRUM_BANDS;
use crate::i18n::I18n;
use crate::image_cache::ImageCache;
use crate::lyrics::{LyricLine, LyricWord, LyricsLoadState, TrackLyrics};
use crate::models::Track;
use crate::ui::actions::AppAction;
use crate::ui::components::{clickable_text, icon_button_png, paint_artwork, static_text};
use crate::ui::theme::{
    NAVBAR_HEIGHT, NAVBAR_TOP_MARGIN, PLAYER_BAR_BOTTOM_MARGIN, PLAYER_BAR_HEIGHT, SC_ORANGE,
    SC_ORANGE_HOVER, SoundCloudPalette, rgba8, style_heading, style_small_bold,
};
use rust_glass::prelude::*;
use rust_glass::text::{TextAlign, Weight};

/// Persistent UI animation, scroll, and frequency-spectrum state for immersive Now Playing / Lyrics mode.
pub struct LyricsViewState {
    pub scroll_y: f32,
    pub scroll_spring: Spring,
    pub split_spring: Spring,
    pub manual_scroll_until: f64,
    pub last_track_id: Option<u64>,
    pub last_active_line: Option<usize>,
    pub smoothed_spectrum: [f32; SPECTRUM_BANDS],
}

impl Default for LyricsViewState {
    fn default() -> Self {
        Self {
            scroll_y: 0.0,
            scroll_spring: Spring::new(0.0),
            split_spring: Spring::new(0.0),
            manual_scroll_until: 0.0,
            last_track_id: None,
            last_active_line: None,
            smoothed_spectrum: [0.0; SPECTRUM_BANDS],
        }
    }
}

impl LyricsViewState {
    pub fn reset_for_track(&mut self, track_id: Option<u64>) {
        if self.last_track_id != track_id {
            self.last_track_id = track_id;
            self.last_active_line = None;
            self.scroll_y = 0.0;
            self.scroll_spring = Spring::new(0.0);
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

/// Full-viewport Apple-Music-style immersive Now Playing & Synced Lyrics Mode.
/// - Radial 56-ray FFT frequency spectrum radiating smoothly around the entire cover artwork border.
/// - Large smooth word-by-word blooming lyrics with a mist/dissolve scatter effect on finished lines.
/// - Smoothly auto-centers artwork + wrapped title + radial spectrum when lyrics are unavailable.
/// - Built-in Zen Hide-UI toggle (hides navbar, player bar & chrome) + true OS borderless Fullscreen toggle.
#[allow(clippy::too_many_arguments)]
pub fn show_lyrics_overlay(
    ctx: &mut Context,
    presence: f32,
    ui_hidden: bool,
    chrome_visibility: f32,
    current_track: Option<&Track>,
    lyrics_state: Option<&LyricsLoadState>,
    position_secs: f64,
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

    let screen = ctx.screen;
    // Smoothly expand stage to full edge-to-edge screen when UI chrome is hidden!
    let top_inset = (NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 8.0) * chrome_visibility;
    let bot_inset = (PLAYER_BAR_HEIGHT + PLAYER_BAR_BOTTOM_MARGIN + 8.0) * chrome_visibility;
    let top_y = screen.min.y + top_inset;
    let bot_y = (screen.max.y - bot_inset).max(top_y + 200.0);
    let slide_offset = (1.0 - presence) * 26.0;

    // 1. Full-screen atmospheric obsidian & living cover-art backdrop
    let bg_layer = ctx.layer(Id::new("sc_lyrics_backdrop_layer"), Order::Content);
    let now_time = ctx.time as f32;
    {
        let mut p = ctx.painter(bg_layer, screen);
        let veil = if pal.is_dark {
            rgba8(3, 3, 6, 246).fade(presence)
        } else {
            rgba8(12, 12, 18, 240).fade(presence)
        };
        p.fill(screen, 0.0, veil);

        let (c1, c2) = active_palette
            .map(|p| (p[0], p[1]))
            .unwrap_or((SC_ORANGE, rgba8(102, 54, 168, 255)));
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

        let w = screen.width();
        let h = screen.height();
        let orb1_c = vec2(
            screen.min.x + w * (0.24 + 0.08 * (t * 0.21).sin()),
            screen.min.y + h * (0.42 + 0.09 * (t * 0.17).cos()),
        );
        let orb2_c = vec2(
            screen.min.x + w * (0.76 + 0.08 * (t * 0.19 + 2.1).cos()),
            screen.min.y + h * (0.58 + 0.10 * (t * 0.15 + 1.1).sin()),
        );
        let r1 = (w.min(h) * (0.48 + beat * 0.07)).clamp(240.0, 620.0);
        let r2 = (w.min(h) * (0.45 + beat * 0.06)).clamp(220.0, 560.0);

        p.shadow(
            Rect::from_center_size(orb1_c, Vec2::splat(r1)),
            Corner::Capsule,
            r1 * 0.72,
            c1.alpha((0.28 + beat * 0.09) * presence),
        );
        p.shadow(
            Rect::from_center_size(orb2_c, Vec2::splat(r2)),
            Corner::Capsule,
            r2 * 0.72,
            c2.alpha((0.23 + beat * 0.07) * presence),
        );
    }

    // 2. Interactive Now Playing / Lyrics Stage
    let stage_rect = Rect {
        min: vec2(screen.min.x, top_y + slide_offset),
        max: vec2(screen.max.x, bot_y + slide_offset),
    };
    let stage_layer = ctx.layer(Id::new("sc_lyrics_stage_layer"), Order::Content);
    let mut ui = Ui::new(ctx, stage_layer, Id::new("sc_lyrics_stage_ui"), stage_rect);
    ui.opacity = presence;

    // 3. Top-right sleek floating pill: [Hide UI] [Fullscreen] [Close]
    //    In Zen Hide-UI mode it ghosts down to 0.07 and wakes smoothly when mouse approaches top-right!
    let ctrl_w = 114.0;
    let ctrl_h = 36.0;
    let ctrl_rect = Rect::from_min_size(
        vec2(stage_rect.max.x - ctrl_w - 18.0, stage_rect.min.y + 14.0),
        vec2(ctrl_w, ctrl_h),
    );
    let corner_hot_zone = ctrl_rect.expand(44.0);
    let pointer_near_controls = ui
        .ctx
        .input
        .pointer
        .map(|pos| corner_hot_zone.contains(pos))
        .unwrap_or(false);
    let ctrl_vis = ui.ctx.animate_bool(
        Id::new("lyrics_ctrl_pill_vis"),
        !ui_hidden || pointer_near_controls,
        Tuning::SMOOTH,
    );
    let ctrl_alpha = if ui_hidden {
        (0.07 + 0.93 * ctrl_vis) * presence
    } else {
        presence
    };
    let is_fullscreen = ui.ctx.is_window_fullscreen();

    {
        let mut p = ui.painter();
        p.fill(
            ctrl_rect,
            Corner::Capsule,
            rgba8(10, 10, 16, 168).alpha(ctrl_alpha * 0.72),
        );
        p.stroke(
            ctrl_rect,
            Corner::Capsule,
            1.0,
            rgba8(255, 255, 255, 28).alpha(ctrl_alpha),
        );
    }

    let prev_stage_op = ui.opacity;
    ui.opacity = ctrl_alpha;
    ui.row_in_rect("lyrics_top_right_controls", ctrl_rect.shrink2(vec2(5.0, 2.0)), |ui| {
        ui.spacing = 4.0;

        // Hide/Show all UI (Zen Mode)
        if icon_button_png(
            ui,
            assets,
            if ui_hidden {
                AppIcon::Eye
            } else {
                AppIcon::EyeOff
            },
            Vec2::splat(32.0),
            16.0,
            if ui_hidden {
                SC_ORANGE
            } else {
                rgba8(210, 210, 224, 215)
            },
            Color::WHITE,
            rgba8(255, 255, 255, 24),
            true,
        )
        .clicked
        {
            actions.push(AppAction::ToggleLyricsHideUi);
        }

        // True borderless OS Fullscreen toggle
        if icon_button_png(
            ui,
            assets,
            if is_fullscreen {
                AppIcon::Minimize2
            } else {
                AppIcon::Lyrics
            },
            Vec2::splat(32.0),
            15.0,
            if is_fullscreen {
                SC_ORANGE
            } else {
                rgba8(210, 210, 224, 215)
            },
            Color::WHITE,
            rgba8(255, 255, 255, 24),
            true,
        )
        .clicked
        {
            actions.push(AppAction::ToggleFullscreen);
        }

        // Close Now Playing mode
        if icon_button_png(
            ui,
            assets,
            AppIcon::CLOSE,
            Vec2::splat(32.0),
            15.0,
            rgba8(210, 210, 224, 215),
            Color::WHITE,
            rgba8(255, 255, 255, 24),
            true,
        )
        .clicked
        {
            actions.push(AppAction::CloseLyricsMode);
        }
    });
    ui.opacity = prev_stage_op;

    let Some(track) = current_track else {
        let empty_r = Rect::from_center_size(stage_rect.center(), vec2(380.0, 90.0));
        ui.in_rect("lyrics_empty_track", empty_r, |ui| {
            ui.horizontal_centered(|ui| {
                static_text(
                    ui,
                    i18n.t(
                        "Включите любой трек, чтобы открыть полноэкранный режим",
                        "Play any track to open Now Playing mode",
                    ),
                    style_heading().wrap(360.0).align(TextAlign::Center),
                    rgba8(215, 215, 228, 220),
                );
            });
        });
        return;
    };

    let pad_x = (stage_rect.width() * 0.055).clamp(28.0, 88.0);
    let inner = Rect {
        min: vec2(stage_rect.min.x + pad_x, stage_rect.min.y + 18.0),
        max: vec2(stage_rect.max.x - pad_x, stage_rect.max.y - 16.0),
    };
    let wide = inner.width() >= 760.0;

    let ready_lyrics = match lyrics_state {
        Some(LyricsLoadState::Ready(l)) if l.has_synced() || l.has_plain() => Some(l),
        _ => None,
    };
    let is_loading = matches!(lyrics_state, None | Some(LyricsLoadState::Loading));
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
        let split_left_w = (inner.width() * 0.38).clamp(300.0, 440.0);
        let center_w = inner.width().min(540.0);
        let col_w = center_w + (split_left_w - center_w) * split_t;
        let center_x = inner.center().x - col_w * 0.5;
        let split_x = inner.min.x;
        let cur_x = center_x + (split_x - center_x) * split_t;

        let art_col_rect = Rect::from_min_size(vec2(cur_x, inner.min.y), vec2(col_w, inner.height()));
        let centered_mode = split_t < 0.45;

        paint_artwork_column(
            &mut ui,
            art_col_rect,
            track,
            active_palette,
            &view_state.smoothed_spectrum,
            is_liked,
            is_reposted,
            centered_mode,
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
                ui.opacity *= split_t;
                paint_lyrics_panel(
                    &mut ui,
                    right_rect,
                    lyrics,
                    position_secs,
                    true,
                    view_state,
                    i18n,
                    actions,
                );
            }
        }
    } else if let Some(lyrics) = ready_lyrics {
        // Narrow window with lyrics: compact header + big lyrics stream below
        let top_h = 112.0;
        let top_rect = Rect::from_min_size(inner.min, vec2(inner.width(), top_h));
        let bot_rect = Rect::from_min_size(
            vec2(inner.min.x, inner.min.y + top_h + 12.0),
            vec2(inner.width(), (inner.height() - top_h - 12.0).max(160.0)),
        );
        paint_compact_header(
            &mut ui,
            top_rect,
            track,
            active_palette,
            &view_state.smoothed_spectrum,
            is_liked,
            chrome_visibility,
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
            false,
            view_state,
            i18n,
            actions,
        );
    } else {
        // Narrow window without lyrics: everything centered cleanly!
        let center_w = inner.width().min(440.0);
        let art_col_rect = Rect::from_min_size(
            vec2(inner.center().x - center_w * 0.5, inner.min.y),
            vec2(center_w, inner.height()),
        );
        paint_artwork_column(
            &mut ui,
            art_col_rect,
            track,
            active_palette,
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

#[allow(clippy::too_many_arguments)]
fn paint_artwork_column(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    active_palette: Option<[Color; 3]>,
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
        bounds.width().clamp(260.0, 480.0)
    } else {
        bounds.width().clamp(240.0, 380.0)
    };

    // Multi-line wrapped Track Title & Artist (never "..." truncated!)
    let title_style = TextStyle::new(if centered { 25.0 } else { 22.0 })
        .weight(Weight::Bold)
        .wrap(text_w)
        .align(text_align);
    let artist_style = TextStyle::new(if centered { 16.0 } else { 15.0 })
        .weight(Weight::Semibold)
        .wrap(text_w)
        .align(text_align);
    let title_h = ui.layout_text(&track.title, &title_style).size.y.clamp(28.0, 108.0);
    let artist_h = ui
        .layout_text(track.artist_name(), &artist_style)
        .size
        .y
        .clamp(20.0, 48.0);

    // Reserve clean breathing room around the artwork so the 360-degree radial spectrum rays
    // radiate freely around all 4 edges without colliding with the title below!
    let ray_margin = if centered { 42.0 } else { 32.0 };
    let show_actions = chrome_visibility > 0.05;
    let actions_h = if show_actions { 38.0 } else { 0.0 };
    let extra_h =
        ray_margin * 2.0 + title_h + artist_h + actions_h + 36.0 + if is_loading_lyrics { 26.0 } else { 0.0 };
    let max_art = if centered { 340.0 } else { 292.0 };
    let max_art_by_w = (bounds.width() - ray_margin * 2.0).max(140.0);
    let art_sz = max_art_by_w
        .min(bounds.height() - extra_h)
        .clamp(150.0, max_art);

    let block_w = text_w.max(art_sz + ray_margin * 2.0);
    let block_h = art_sz + extra_h;
    let start_y = (bounds.center().y - block_h * 0.5).max(bounds.min.y + 4.0);
    let start_x = bounds.center().x - block_w * 0.5;
    let col_rect = Rect::from_min_size(vec2(start_x, start_y), vec2(block_w, block_h));

    let glow_primary = active_palette.map(|p| p[0]).unwrap_or(SC_ORANGE);
    let glow_secondary = active_palette.map(|p| p[1]).unwrap_or(SC_ORANGE_HOVER);

    ui.in_rect("lyrics_art_col", col_rect, |ui| {
        ui.spacing = 10.0;

        // 1. Cover artwork surrounded by a 360-degree live radial FFT frequency spectrum!
        let art_stage_h = art_sz + ray_margin * 2.0;
        let art_row = ui.allocate(vec2(block_w, art_stage_h));
        let art_x = if centered {
            col_rect.center().x - art_sz * 0.5
        } else {
            col_rect.min.x + ray_margin
        };
        let art_rect = Rect::from_min_size(
            vec2(art_x, art_row.min.y + ray_margin),
            Vec2::splat(art_sz),
        );
        let art_corner = 20.0;

        // Paint the living radial frequency rays hugging the rounded cover border FIRST (behind artwork bevel)
        paint_cover_perimeter_spectrum(
            ui,
            art_rect,
            art_corner,
            spectrum,
            glow_primary,
            glow_secondary,
            ray_margin - 4.0,
        );

        {
            let mut p = ui.painter();
            p.shadow(
                art_rect.translate(vec2(0.0, 12.0)),
                Corner::Radius(art_corner),
                36.0,
                glow_primary.alpha(0.32),
            );
            p.shadow(
                art_rect.translate(vec2(0.0, 8.0)),
                Corner::Radius(art_corner),
                22.0,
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
            p.stroke(
                art_rect,
                Corner::Radius(art_corner),
                1.0,
                Color::white(0.14),
            );
        }
        if art_clicked && !is_zen_locked(chrome_visibility) {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        // 2. Wrapped Track Title (multi-line, centered or aligned with artwork left edge)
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
                    SC_ORANGE_HOVER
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
                    rgba8(204, 204, 222, 220)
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
            let actions_r = ui.allocate(vec2(block_w, 34.0));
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

                if icon_button_png(
                    ui,
                    assets,
                    AppIcon::REPOST,
                    Vec2::splat(32.0),
                    16.0,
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

        // 5. Discreet tiny spinner ONLY while fetching lyrics
        if is_loading_lyrics {
            let sp_row = ui.allocate(vec2(block_w, 22.0));
            ui.row_in_rect("lyrics_subtle_loading", sp_row, |ui| {
                if centered {
                    ui.spacer();
                }
                ui.add(Spinner::new().size(15.0));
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

/// Computes an exact point and smooth outward unit normal at arc-length `dist` along the
/// rounded-rectangle perimeter of `rect` (corner radius `r`), starting from the bottom-center
/// and moving clockwise (`0..total_perimeter`).
fn rounded_rect_perimeter_point(rect: Rect, r: f32, dist: f32) -> (Vec2, Vec2) {
    let w = rect.width().max(2.0);
    let h = rect.height().max(2.0);
    let r = r.clamp(0.0, (w.min(h) * 0.5) - 0.5);
    let straight_x = (w - 2.0 * r).max(0.0);
    let straight_y = (h - 2.0 * r).max(0.0);
    let arc_len = std::f32::consts::FRAC_PI_2 * r;
    let total = 2.0 * straight_x + 2.0 * straight_y + 4.0 * arc_len;
    if total <= 1e-4 {
        return (rect.center(), vec2(0.0, -1.0));
    }
    let mut s = dist.rem_euclid(total);
    let half_bx = straight_x * 0.5;

    // 1. Bottom-left half (from bottom-center moving left)
    if s <= half_bx {
        return (vec2(rect.center().x - s, rect.max.y), vec2(0.0, 1.0));
    }
    s -= half_bx;

    // 2. Bottom-left corner arc (angle pi/2 -> pi)
    if s <= arc_len && r > 0.0 {
        let a = std::f32::consts::FRAC_PI_2 + (s / arc_len) * std::f32::consts::FRAC_PI_2;
        let c = vec2(rect.min.x + r, rect.max.y - r);
        let n = vec2(a.cos(), a.sin());
        return (c + n * r, n);
    }
    s -= arc_len;

    // 3. Left edge moving upward
    if s <= straight_y {
        return (vec2(rect.min.x, rect.max.y - r - s), vec2(-1.0, 0.0));
    }
    s -= straight_y;

    // 4. Top-left corner arc (angle pi -> 3pi/2)
    if s <= arc_len && r > 0.0 {
        let a = std::f32::consts::PI + (s / arc_len) * std::f32::consts::FRAC_PI_2;
        let c = vec2(rect.min.x + r, rect.min.y + r);
        let n = vec2(a.cos(), a.sin());
        return (c + n * r, n);
    }
    s -= arc_len;

    // 5. Top edge moving right
    if s <= straight_x {
        return (vec2(rect.min.x + r + s, rect.min.y), vec2(0.0, -1.0));
    }
    s -= straight_x;

    // 6. Top-right corner arc (angle 3pi/2 -> 2pi)
    if s <= arc_len && r > 0.0 {
        let a = 1.5 * std::f32::consts::PI + (s / arc_len) * std::f32::consts::FRAC_PI_2;
        let c = vec2(rect.max.x - r, rect.min.y + r);
        let n = vec2(a.cos(), a.sin());
        return (c + n * r, n);
    }
    s -= arc_len;

    // 7. Right edge moving downward
    if s <= straight_y {
        return (vec2(rect.max.x, rect.min.y + r + s), vec2(1.0, 0.0));
    }
    s -= straight_y;

    // 8. Bottom-right corner arc (angle 0 -> pi/2)
    if s <= arc_len && r > 0.0 {
        let a = (s / arc_len) * std::f32::consts::FRAC_PI_2;
        let c = vec2(rect.max.x - r, rect.max.y - r);
        let n = vec2(a.cos(), a.sin());
        return (c + n * r, n);
    }
    s -= arc_len;

    // 9. Bottom-right half back to bottom-center
    (
        vec2((rect.max.x - r - s).max(rect.center().x), rect.max.y),
        vec2(0.0, 1.0),
    )
}

/// Paints a symmetric 56-ray live FFT frequency spectrum radiating smoothly outward around
/// all 4 rounded edges & corners of `art_rect`. Low bass anchors the bottom edge, mids ripple
/// along the left & right edges, and crisp highs crown the top edge.
fn paint_cover_perimeter_spectrum(
    ui: &mut Ui,
    art_rect: Rect,
    corner_radius: f32,
    spectrum: &[f32; SPECTRUM_BANDS],
    accent_a: Color,
    accent_b: Color,
    max_ray_len: f32,
) {
    let w = art_rect.width().max(2.0);
    let h = art_rect.height().max(2.0);
    let r = corner_radius.clamp(0.0, (w.min(h) * 0.5) - 0.5);
    let total_perim = 2.0 * (w - 2.0 * r) + 2.0 * (h - 2.0 * r) + std::f32::consts::TAU * r;
    if total_perim <= 10.0 {
        return;
    }

    // 3-tap spatial smoothing so neighboring rays flow organically around the border
    let mut wave = [0.0_f32; SPECTRUM_BANDS];
    for i in 0..SPECTRUM_BANDS {
        let prev = if i > 0 { spectrum[i - 1] } else { spectrum[i] };
        let next = if i + 1 < SPECTRUM_BANDS {
            spectrum[i + 1]
        } else {
            spectrum[i]
        };
        wave[i] = (prev * 0.18 + spectrum[i] * 0.64 + next * 0.18).clamp(0.0, 1.0);
    }

    let ray_count = SPECTRUM_BANDS * 2; // 56 symmetric rays wrapping full 360° perimeter
    let half = SPECTRUM_BANDS;
    let step = total_perim / ray_count as f32;
    let ray_w = (step * 0.34).clamp(2.6, 5.2);
    let base_gap = 6.0_f32;

    let col_bass = accent_a.lerp(SC_ORANGE, 0.45);
    let col_high = accent_b.lerp(rgba8(255, 186, 136, 255), 0.48);

    let op = ui.opacity;
    let mut p = ui.painter();

    for i in 0..ray_count {
        // Mirror bands symmetrically around the vertical axis:
        // bottom-center = bass (band 0), left & right sides = mids, top-center = treble (band 27)
        let band_idx = if i < half {
            i
        } else {
            (ray_count - 1 - i).min(half - 1)
        };
        let val = wave[band_idx];
        let band_t = band_idx as f32 / (half - 1).max(1) as f32;

        let dist = (i as f32 + 0.5) * step;
        let (pt, normal) = rounded_rect_perimeter_point(art_rect, r, dist);
        let len = (3.0 + val * max_ray_len.max(12.0)).max(3.0);
        let from = pt + normal * base_gap;
        let to = pt + normal * (base_gap + len);

        let base_col = col_bass.lerp(col_high, band_t);
        let lit_col = base_col.lerp(Color::WHITE, (val * 0.48).clamp(0.0, 0.48));

        // Soft outer luminous halo on active frequency spikes
        if val > 0.22 {
            p.line(
                from,
                to + normal * 2.0,
                ray_w * 2.4,
                base_col.alpha((val - 0.16) * 0.24 * op),
            );
        }

        p.line(
            from,
            to,
            ray_w,
            lit_col.alpha((0.28 + val * 0.72) * op),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_compact_header(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    active_palette: Option<[Color; 3]>,
    spectrum: &[f32; SPECTRUM_BANDS],
    is_liked: bool,
    chrome_visibility: f32,
    pal: &SoundCloudPalette,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let glow_a = active_palette.map(|p| p[0]).unwrap_or(SC_ORANGE);
    let glow_b = active_palette.map(|p| p[1]).unwrap_or(SC_ORANGE_HOVER);

    ui.in_rect("lyrics_compact_hdr", bounds, |ui| {
        let row_r = ui.allocate(vec2(bounds.width(), 104.0));
        ui.row_in_rect("lyrics_compact_row", row_r, |ui| {
            ui.spacing = 18.0;
            let art_slot = ui.allocate(Vec2::splat(96.0));
            let art_r = Rect::from_center_size(art_slot.center(), Vec2::splat(72.0));
            paint_cover_perimeter_spectrum(ui, art_r, 12.0, spectrum, glow_a, glow_b, 11.0);
            let art_url = track.artwork_200();
            ui.in_rect("lyrics_compact_art", art_r, |ui| {
                paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(72.0), 12.0, pal);
            });
            let tw = (bounds.width() - 176.0).max(120.0);
            ui.vertical(tw, |ui| {
                ui.spacing = 4.0;
                if clickable_text(
                    ui,
                    &track.title,
                    TextStyle::new(18.0).weight(Weight::Bold).wrap(tw),
                    Color::WHITE,
                    Some(SC_ORANGE_HOVER),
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
                    rgba8(204, 204, 218, 220),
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
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_lyrics_panel(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    wide: bool,
    view_state: &mut LyricsViewState,
    i18n: I18n,
    actions: &mut Vec<AppAction>,
) {
    if lyrics.has_synced() {
        paint_synced_lyrics_stream(ui, bounds, lyrics, position_secs, wide, view_state, actions);
    } else if lyrics.has_plain() {
        paint_plain_lyrics_stream(ui, bounds, lyrics, i18n);
    }
}

fn style_lyric_active(wide: bool) -> TextStyle {
    TextStyle::new(if wide { 36.0 } else { 30.0 }).weight(Weight::Bold)
}

fn style_lyric_inactive(wide: bool) -> TextStyle {
    TextStyle::new(if wide { 27.0 } else { 23.0 }).weight(Weight::Semibold)
}

struct WrappedRow {
    words: Vec<(usize, f32, f32)>, // (word_index, x_offset, width)
    row_width: f32,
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
            let rw = (x - space_w).max(1.0);
            rows.push(WrappedRow {
                words: std::mem::take(&mut cur_row),
                row_width: rw,
                height: line_h,
            });
            x = 0.0;
        }
        cur_row.push((idx, x, w));
        x += w + space_w;
    }
    if !cur_row.is_empty() {
        let rw = (x - space_w).max(1.0);
        rows.push(WrappedRow {
            words: cur_row,
            row_width: rw,
            height: line_h,
        });
    }
    let total_h = (rows.len().max(1) as f32) * line_h;
    (rows, total_h)
}

/// Deterministic pseudo-random pair in `[-1.0, 1.0]` for organic word-scatter motion.
fn word_scatter_seed(line_idx: usize, word_idx: usize) -> (f32, f32) {
    let mut h = (line_idx as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((word_idx as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    let a = ((h & 0xFFFF) as f32 / 32767.5) - 1.0;
    let b = (((h >> 16) & 0xFFFF) as f32 / 32767.5) - 1.0;
    (a, b)
}

#[inline]
fn smoothstep01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn paint_synced_lyrics_stream(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    wide: bool,
    view_state: &mut LyricsViewState,
    actions: &mut Vec<AppAction>,
) {
    // Natural vocal lead (+0.07s) for automatic WASAPI output latency alignment
    let aligned_pos = position_secs + 0.07;
    let max_text_w = (bounds.width() - 48.0).max(220.0);
    let active_idx = lyrics.active_line_index(aligned_pos);

    let active_style = style_lyric_active(wide);
    let inactive_style = style_lyric_inactive(wide);
    let pad_top = bounds.height() * 0.36;
    let pad_bottom = bounds.height() * 0.48;
    let line_gap = 28.0_f32;

    struct MeasuredLine {
        y: f32,
        height: f32,
        rows: Vec<WrappedRow>,
    }

    let mut measured: Vec<MeasuredLine> = Vec::with_capacity(lyrics.synced.len());
    let mut cursor_y = pad_top;
    for (i, line) in lyrics.synced.iter().enumerate() {
        let is_active = active_idx == Some(i);
        let style = if is_active {
            &active_style
        } else {
            &inactive_style
        };
        let (rows, h) = wrap_lyric_words(ui, &line.words, style, max_text_w);
        measured.push(MeasuredLine {
            y: cursor_y,
            height: h,
            rows,
        });
        cursor_y += h + line_gap;
    }
    let total_content_h = cursor_y + pad_bottom;
    let max_scroll = (total_content_h - bounds.height()).max(0.0);

    // Mouse wheel manual browsing pauses auto-follow & gently pulls scattered past words back together
    let pointer_in_bounds = ui
        .ctx
        .input
        .pointer
        .map(|pos| bounds.contains(pos))
        .unwrap_or(false);
    if pointer_in_bounds && ui.ctx.input.scroll.y.abs() > 0.01 {
        let next_y = (view_state.scroll_y - ui.ctx.input.scroll.y * 1.15).clamp(0.0, max_scroll);
        view_state.scroll_y = next_y;
        view_state.scroll_spring = Spring::new(next_y);
        view_state.manual_scroll_until = ui.ctx.time + 4.0;
    }

    let browsing_manually = ui.ctx.time < view_state.manual_scroll_until;
    if !browsing_manually {
        let target_scroll = if let Some(idx) = active_idx {
            let m = &measured[idx];
            (m.y + m.height * 0.5 - bounds.height() * 0.38).clamp(0.0, max_scroll)
        } else {
            0.0
        };
        if view_state.scroll_spring.step(
            target_scroll,
            ui.ctx.tuning(Tuning::new(0.50, 0.92)),
            ui.ctx.dt,
        ) {
            ui.ctx.request_repaint();
        }
        view_state.scroll_y = view_state.scroll_spring.value.clamp(0.0, max_scroll);
    }
    view_state.last_active_line = active_idx;

    let clip_rect = bounds;
    let fade_h = 84.0_f32.min(bounds.height() * 0.24);
    let base_x = bounds.min.x + 20.0;

    for (i, (line, m)) in lyrics.synced.iter().zip(measured.iter()).enumerate() {
        let screen_y = bounds.min.y + m.y - view_state.scroll_y;
        if screen_y + m.height < bounds.min.y - 70.0 || screen_y > bounds.max.y + 50.0 {
            continue;
        }

        let line_rect = Rect::from_min_size(
            vec2(base_x - 8.0, screen_y - 4.0),
            vec2(max_text_w + 16.0, m.height + 8.0),
        );
        let resp = ui.ctx.interact(
            Id::new(("lyric_line_hit", i)),
            line_rect,
            clip_rect,
            ui.layer,
            Sense::Click,
        );
        if resp.hovered {
            ui.ctx.set_cursor_pointer();
        }
        if resp.clicked {
            actions.push(AppAction::Seek(line.time_secs.max(0.0)));
            view_state.manual_scroll_until = 0.0;
        }

        let is_active = active_idx == Some(i);
        let is_past = active_idx.map(|a| i < a).unwrap_or(false);
        let hov_t = ui
            .ctx
            .animate_bool(Id::new(("lyric_line_hov", i)), resp.hovered, Tuning::SNAP);

        // Soft vertical edge fade near top & bottom of lyrics viewport
        let line_center_y = screen_y + m.height * 0.5;
        let top_fade = ((line_center_y - bounds.min.y) / fade_h).clamp(0.0, 1.0);
        let bot_fade = ((bounds.max.y - line_center_y) / fade_h).clamp(0.0, 1.0);
        let edge_fade = (top_fade * bot_fade).clamp(0.0, 1.0);

        if hov_t > 0.02 && !is_active {
            let mut p = ui.ctx.painter(ui.layer, clip_rect);
            p.fill(
                line_rect,
                Corner::Radius(14.0),
                Color::white(0.06 * hov_t * edge_fade * ui.opacity),
            );
        }

        if is_active {
            paint_active_line_smooth_words(
                ui,
                clip_rect,
                line,
                &m.rows,
                base_x,
                screen_y,
                &active_style,
                aligned_pos,
                edge_fade * ui.opacity,
            );
        } else if is_past {
            // Finished sung lines smoothly scatter apart & vaporize into soft glowing mist,
            // pulling gracefully back together if hovered or manually scrolled!
            let elapsed_done = (aligned_pos - line.end_secs).max(0.0) as f32;
            let raw_scatter = smoothstep01((elapsed_done + 0.15) / 1.55);
            let calm_factor = if browsing_manually { 0.18 } else { 1.0 };
            let scatter = raw_scatter * calm_factor * (1.0 - hov_t * 0.92);

            paint_scattered_past_line(
                ui,
                clip_rect,
                i,
                line,
                &m.rows,
                base_x,
                screen_y,
                &inactive_style,
                scatter,
                hov_t,
                edge_fade * ui.opacity,
            );
        } else {
            // Upcoming lines: calm atmospheric depth fade
            let dist = match active_idx {
                Some(a) => i.saturating_sub(a),
                None => i + 1,
            };
            let base_alpha = (0.44 - (dist.saturating_sub(1) as f32) * 0.06).clamp(0.16, 0.44);
            let col = Color::WHITE
                .alpha(((base_alpha + hov_t * 0.42).min(0.92)) * edge_fade * ui.opacity);
            let mut row_y = screen_y;
            for row in &m.rows {
                for &(w_idx, x_off, _) in &row.words {
                    let word = &line.words[w_idx];
                    let layout = ui.ctx.text.layout(&word.text, &inactive_style);
                    let mut p = ui.ctx.painter(ui.layer, clip_rect);
                    p.text(vec2(base_x + x_off, row_y), &layout, col);
                }
                row_y += row.height;
            }
        }
    }
}

/// Paints the currently playing lyric line with ultra-smooth whole-word blooming light
/// (no choppy letter splitting — every word glides smoothly into bright luminous focus).
#[allow(clippy::too_many_arguments)]
fn paint_active_line_smooth_words(
    ui: &mut Ui,
    clip_rect: Rect,
    line: &LyricLine,
    rows: &[WrappedRow],
    origin_x: f32,
    origin_y: f32,
    style: &TextStyle,
    pos_secs: f64,
    alpha_mul: f32,
) {
    let mut row_y = origin_y;
    for row in rows {
        for &(w_idx, x_off, word_w) in &row.words {
            let word = &line.words[w_idx];
            // Generous silky bloom window so every word glides smoothly from dim -> full bright white
            let dur = (word.end_secs - word.start_secs).max(0.24);
            let pre_lead = 0.14_f64;
            let raw_t = ((pos_secs - (word.start_secs - pre_lead)) / (dur + pre_lead)) as f32;
            let bloom = smoothstep01(raw_t);

            // Soft active peak curve (peaks right as this word is being sung, settles gently after)
            let is_singing_pulse = if raw_t > 0.0 && raw_t < 1.35 {
                ((raw_t / 1.35).clamp(0.0, 1.0) * std::f32::consts::PI).sin()
            } else {
                0.0
            };

            let wx = origin_x + x_off;
            let lift = is_singing_pulse * 2.8 + bloom * 0.8;
            let layout = ui.ctx.text.layout(&word.text, style);

            let dim_col = Color::WHITE.alpha(0.26 * alpha_mul);
            let bright_col = Color::WHITE.alpha(alpha_mul);
            let col = dim_col.lerp(bright_col, bloom);

            let mut p = ui.ctx.painter(ui.layer, clip_rect);
            if is_singing_pulse > 0.04 {
                let glow_r = Rect::from_min_size(
                    vec2(wx - 6.0, row_y - lift + 3.0),
                    vec2(word_w + 12.0, style.size * 1.02),
                );
                p.shadow(
                    glow_r,
                    Corner::Capsule,
                    22.0,
                    SC_ORANGE
                        .lerp(Color::WHITE, 0.45)
                        .alpha(0.20 * is_singing_pulse * alpha_mul),
                );
            }
            p.text(vec2(wx, row_y - lift), &layout, col);
        }
        row_y += row.height;
    }
}

/// Smoothly disperses already-sung words outward & upward like weightless embers/mist
/// using `rust-glass`'s native GPU per-glyph blur (`text_blurred`), while snapping back cleanly on hover.
#[allow(clippy::too_many_arguments)]
fn paint_scattered_past_line(
    ui: &mut Ui,
    clip_rect: Rect,
    line_idx: usize,
    line: &LyricLine,
    rows: &[WrappedRow],
    origin_x: f32,
    origin_y: f32,
    style: &TextStyle,
    scatter: f32,
    hov_t: f32,
    alpha_mul: f32,
) {
    let mut row_y = origin_y;
    for row in rows {
        let half_row = (row.row_width * 0.5).max(1.0);
        for &(w_idx, x_off, word_w) in &row.words {
            let word = &line.words[w_idx];
            let (sx, sy) = word_scatter_seed(line_idx, w_idx);
            let word_center_rel = ((x_off + word_w * 0.5) - half_row) / half_row;

            // Fan outward left/right from the row's center + buoyant upward drift
            let drift_x = (word_center_rel * 42.0 + sx * 24.0) * scatter;
            let drift_y = -(8.0 + (sy.abs() * 24.0 + 6.0)) * scatter;

            let blur_px = (scatter * 3.4).clamp(0.0, 3.6);
            let base_alpha = (0.58 * (1.0 - scatter * 0.78)).clamp(0.11, 0.58);
            let final_alpha = ((base_alpha + hov_t * 0.68).min(0.92)) * alpha_mul;

            let layout = ui.ctx.text.layout(&word.text, style);
            let pos = vec2(origin_x + x_off + drift_x, row_y + drift_y);
            let col = Color::WHITE.alpha(final_alpha);

            let mut p = ui.ctx.painter(ui.layer, clip_rect);
            if blur_px > 0.12 {
                p.text_blurred(pos, &layout, col, blur_px);
            } else {
                p.text(pos, &layout, col);
            }
        }
        row_y += row.height;
    }
}

fn paint_plain_lyrics_stream(ui: &mut Ui, bounds: Rect, lyrics: &TrackLyrics, i18n: I18n) {
    ui.in_rect("lyrics_plain_wrap", bounds, |ui| {
        static_text(
            ui,
            i18n.t(
                "Текст песни (без синхронизации по времени)",
                "Lyrics (unsynced)",
            ),
            style_small_bold(),
            rgba8(186, 186, 202, 200),
        );
        ui.space(12.0);
        let w = (bounds.width() - 24.0).max(200.0);
        ScrollArea::new()
            .id("lyrics_plain_scroll")
            .height((bounds.height() - 36.0).max(120.0))
            .fade(24.0, 24.0)
            .show(ui, |ui| {
                ui.spacing = 12.0;
                for line in &lyrics.plain {
                    if line.trim().is_empty() {
                        ui.space(14.0);
                    } else {
                        static_text(
                            ui,
                            line,
                            TextStyle::new(24.0).weight(Weight::Medium).wrap(w),
                            rgba8(236, 236, 246, 232),
                        );
                    }
                }
                ui.space(44.0);
            });
    });
}
