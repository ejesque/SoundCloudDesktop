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
        let attack = 1.0 - (-dt * 24.0).exp();
        let release = 1.0 - (-dt * 7.8).exp();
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
/// - Continuous unbroken 360-degree liquid FFT frequency wave flowing around the cover artwork.
/// - Large smooth word-by-word blooming lyrics with automatic duration-ratio tempo sync for
///   slowed & sped-up uploads + dissolving mist scatter effect on finished lines.
/// - Smoothly auto-centers artwork + wrapped title + liquid wave when lyrics are unavailable.
/// - Zero floating top-right chrome: Eye (Hide UI), Fullscreen, and Collapse live cleanly in the
///   bottom player bar, which glides smoothly up from the bottom edge on hover in Zen mode.
#[allow(clippy::too_many_arguments)]
pub fn show_lyrics_overlay(
    ctx: &mut Context,
    presence: f32,
    navbar_visibility: f32,
    player_bar_visibility: f32,
    current_track: Option<&Track>,
    lyrics_state: Option<&LyricsLoadState>,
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

    let screen = ctx.screen;
    let top_inset = (NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 8.0) * navbar_visibility;
    let bot_inset = (PLAYER_BAR_HEIGHT + PLAYER_BAR_BOTTOM_MARGIN + 8.0) * navbar_visibility;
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

    // 2. Interactive Now Playing / Lyrics Stage (zero top-right pill!)
    let stage_rect = Rect {
        min: vec2(screen.min.x, top_y + slide_offset),
        max: vec2(screen.max.x, bot_y + slide_offset),
    };
    let stage_layer = ctx.layer(Id::new("sc_lyrics_stage_layer"), Order::Content);
    let mut ui = Ui::new(ctx, stage_layer, Id::new("sc_lyrics_stage_ui"), stage_rect);
    ui.opacity = presence;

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
    let wave_phase = if is_playing { now_time } else { 0.0 };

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
            wave_phase,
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
                    true,
                    view_state,
                    i18n,
                    actions,
                );
            }
        }
    } else if let Some(lyrics) = ready_lyrics {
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
            wave_phase,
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
            false,
            view_state,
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
            active_palette,
            &view_state.smoothed_spectrum,
            wave_phase,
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

    // Subtle hint line at very bottom center when Zen Hide-UI is active and player bar is hidden
    if navbar_visibility < 0.15 && player_bar_visibility < 0.15 {
        let hint_r = Rect::from_center_size(
            vec2(screen.center().x, screen.max.y - 8.0),
            vec2(46.0, 3.0),
        );
        let mut p = ctx.painter(stage_layer, screen);
        p.fill(hint_r, Corner::Capsule, Color::white(0.14 * presence));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_artwork_column(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    active_palette: Option<[Color; 3]>,
    spectrum: &[f32; SPECTRUM_BANDS],
    wave_phase: f32,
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

    let wave_margin = if centered { 44.0 } else { 34.0 };
    let show_actions = chrome_visibility > 0.05;
    let actions_h = if show_actions { 38.0 } else { 0.0 };
    let extra_h =
        wave_margin * 2.0 + title_h + artist_h + actions_h + 36.0 + if is_loading_lyrics { 26.0 } else { 0.0 };
    let max_art = if centered { 340.0 } else { 292.0 };
    let max_art_by_w = (bounds.width() - wave_margin * 2.0).max(140.0);
    let art_sz = max_art_by_w
        .min(bounds.height() - extra_h)
        .clamp(150.0, max_art);

    let block_w = text_w.max(art_sz + wave_margin * 2.0);
    let block_h = art_sz + extra_h;
    let start_y = (bounds.center().y - block_h * 0.5).max(bounds.min.y + 4.0);
    let start_x = bounds.center().x - block_w * 0.5;
    let col_rect = Rect::from_min_size(vec2(start_x, start_y), vec2(block_w, block_h));

    let glow_primary = active_palette.map(|p| p[0]).unwrap_or(SC_ORANGE);
    let glow_secondary = active_palette.map(|p| p[1]).unwrap_or(SC_ORANGE_HOVER);

    ui.in_rect("lyrics_art_col", col_rect, |ui| {
        ui.spacing = 10.0;

        // 1. Cover artwork surrounded by a continuous unbroken 360-degree liquid frequency wave!
        let art_stage_h = art_sz + wave_margin * 2.0;
        let art_row = ui.allocate(vec2(block_w, art_stage_h));
        let art_x = if centered {
            col_rect.center().x - art_sz * 0.5
        } else {
            col_rect.min.x + wave_margin
        };
        let art_rect = Rect::from_min_size(
            vec2(art_x, art_row.min.y + wave_margin),
            Vec2::splat(art_sz),
        );
        let art_corner = 20.0;

        paint_cover_continuous_wave_spectrum(
            ui,
            art_rect,
            art_corner,
            spectrum,
            wave_phase,
            glow_primary,
            glow_secondary,
            wave_margin - 4.0,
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

        // 2. Multi-line wrapped Track Title (never "..." truncated!)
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

        // 4. Compact Like & Repost buttons (hidden smoothly in Zen mode!)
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

    if s <= half_bx {
        return (vec2(rect.center().x - s, rect.max.y), vec2(0.0, 1.0));
    }
    s -= half_bx;

    if s <= arc_len && r > 0.0 {
        let a = std::f32::consts::FRAC_PI_2 + (s / arc_len) * std::f32::consts::FRAC_PI_2;
        let c = vec2(rect.min.x + r, rect.max.y - r);
        let n = vec2(a.cos(), a.sin());
        return (c + n * r, n);
    }
    s -= arc_len;

    if s <= straight_y {
        return (vec2(rect.min.x, rect.max.y - r - s), vec2(-1.0, 0.0));
    }
    s -= straight_y;

    if s <= arc_len && r > 0.0 {
        let a = std::f32::consts::PI + (s / arc_len) * std::f32::consts::FRAC_PI_2;
        let c = vec2(rect.min.x + r, rect.min.y + r);
        let n = vec2(a.cos(), a.sin());
        return (c + n * r, n);
    }
    s -= arc_len;

    if s <= straight_x {
        return (vec2(rect.min.x + r + s, rect.min.y), vec2(0.0, -1.0));
    }
    s -= straight_x;

    if s <= arc_len && r > 0.0 {
        let a = 1.5 * std::f32::consts::PI + (s / arc_len) * std::f32::consts::FRAC_PI_2;
        let c = vec2(rect.max.x - r, rect.min.y + r);
        let n = vec2(a.cos(), a.sin());
        return (c + n * r, n);
    }
    s -= arc_len;

    if s <= straight_y {
        return (vec2(rect.max.x, rect.min.y + r + s), vec2(1.0, 0.0));
    }
    s -= straight_y;

    if s <= arc_len && r > 0.0 {
        let a = (s / arc_len) * std::f32::consts::FRAC_PI_2;
        let c = vec2(rect.max.x - r, rect.max.y - r);
        let n = vec2(a.cos(), a.sin());
        return (c + n * r, n);
    }
    s -= arc_len;

    (
        vec2((rect.max.x - r - s).max(rect.center().x), rect.max.y),
        vec2(0.0, 1.0),
    )
}

/// Catmull-Rom cubic interpolation across `samples` at continuous position `pos`.
fn sample_catmull_rom(samples: &[f32], pos: f32) -> f32 {
    let n = samples.len();
    if n == 0 {
        return 0.0;
    }
    let clamped = pos.clamp(0.0, (n - 1) as f32);
    let i1 = clamped.floor() as usize;
    let t = clamped - i1 as f32;
    let i0 = i1.saturating_sub(1);
    let i2 = (i1 + 1).min(n - 1);
    let i3 = (i1 + 2).min(n - 1);

    let p0 = samples[i0];
    let p1 = samples[i1];
    let p2 = samples[i2];
    let p3 = samples[i3];

    let t2 = t * t;
    let t3 = t2 * t;
    let v = 0.5
        * ((2.0 * p1)
            + (-p0 + p2) * t
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
            + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
    v.clamp(0.0, 1.0)
}

/// Paints a continuous, unbroken, silky 360-degree liquid FFT frequency wave flowing seamlessly
/// around all four rounded edges & corners of `art_rect` (ZERO discrete sticks!).
/// Combines a glowing outer aura ribbon, a primary luminous crest wave, and an intertwined
/// harmonic echo wave for rich depth.
#[allow(clippy::too_many_arguments)]
fn paint_cover_continuous_wave_spectrum(
    ui: &mut Ui,
    art_rect: Rect,
    corner_radius: f32,
    spectrum: &[f32; SPECTRUM_BANDS],
    wave_phase: f32,
    accent_a: Color,
    accent_b: Color,
    max_wave_amp: f32,
) {
    let w = art_rect.width().max(2.0);
    let h = art_rect.height().max(2.0);
    let r = corner_radius.clamp(0.0, (w.min(h) * 0.5) - 0.5);
    let total_perim = 2.0 * (w - 2.0 * r) + 2.0 * (h - 2.0 * r) + std::f32::consts::TAU * r;
    if total_perim <= 10.0 {
        return;
    }

    // Two-pass gentle spatial smoothing across FFT bands for organic liquid peaks
    let mut smooth_a = [0.0_f32; SPECTRUM_BANDS];
    let mut smooth_b = [0.0_f32; SPECTRUM_BANDS];
    for i in 0..SPECTRUM_BANDS {
        let p = spectrum[i.saturating_sub(1)];
        let c = spectrum[i];
        let nx = spectrum[(i + 1).min(SPECTRUM_BANDS - 1)];
        smooth_a[i] = (p * 0.24 + c * 0.52 + nx * 0.24).clamp(0.0, 1.0);
    }
    for i in 0..SPECTRUM_BANDS {
        let p = smooth_a[i.saturating_sub(1)];
        let c = smooth_a[i];
        let nx = smooth_a[(i + 1).min(SPECTRUM_BANDS - 1)];
        smooth_b[i] = (p * 0.22 + c * 0.56 + nx * 0.22).clamp(0.0, 1.0);
    }

    const SAMPLES: usize = 192;
    let mut primary_pts = [Vec2::ZERO; SAMPLES];
    let mut echo_pts = [Vec2::ZERO; SAMPLES];
    let mut sample_vals = [0.0_f32; SAMPLES];
    let mut sample_t = [0.0_f32; SAMPLES];

    let max_amp = max_wave_amp.max(12.0);
    let base_gap = 6.5_f32;
    let active_energy: f32 =
        smooth_b.iter().copied().sum::<f32>() / SPECTRUM_BANDS as f32;

    for k in 0..SAMPLES {
        let u = k as f32 / SAMPLES as f32; // 0..1 clockwise from bottom-center
        let sym = if u <= 0.5 { u * 2.0 } else { (1.0 - u) * 2.0 }; // 0 (bottom) -> 1 (top)
        let band_pos = sym * (SPECTRUM_BANDS - 1) as f32;

        let raw_amp = sample_catmull_rom(&smooth_b, band_pos);
        // Gentle traveling harmonic ripple when audio is active so held notes flow like liquid silk
        let ripple = if active_energy > 0.015 {
            let w1 = (u * std::f32::consts::TAU * 6.0 - wave_phase * 2.6).sin() * 0.045;
            let w2 = (u * std::f32::consts::TAU * 10.0 + wave_phase * 1.9).cos() * 0.025;
            (w1 + w2) * (0.35 + raw_amp * 0.65)
        } else {
            0.0
        };
        let amp = (raw_amp + ripple).clamp(0.0, 1.0);

        // Secondary intertwined echo wave shifted slightly in frequency & phase
        let echo_pos = ((sym + 0.08).min(1.0)) * (SPECTRUM_BANDS - 1) as f32;
        let echo_raw = sample_catmull_rom(&smooth_b, echo_pos);
        let echo_ripple = if active_energy > 0.015 {
            (u * std::f32::consts::TAU * 8.0 + wave_phase * 2.2).sin() * 0.04 * (0.3 + echo_raw)
        } else {
            0.0
        };
        let echo_amp = (echo_raw * 0.62 + echo_ripple).clamp(0.0, 1.0);

        let (pt, normal) = rounded_rect_perimeter_point(art_rect, r, u * total_perim);
        primary_pts[k] = pt + normal * (base_gap + amp * max_amp);
        echo_pts[k] = pt + normal * (base_gap * 0.72 + echo_amp * max_amp * 0.82);
        sample_vals[k] = amp;
        sample_t[k] = sym;
    }

    let col_bass = accent_a.lerp(SC_ORANGE, 0.44);
    let col_high = accent_b.lerp(rgba8(255, 186, 136, 255), 0.48);

    let op = ui.opacity;
    let mut p = ui.painter();

    // Pass 1: Wide soft luminous aura ribbon behind the primary continuous wave
    for k in 0..SAMPLES {
        let next = (k + 1) % SAMPLES;
        let v = (sample_vals[k] + sample_vals[next]) * 0.5;
        let t = (sample_t[k] + sample_t[next]) * 0.5;
        let c = col_bass.lerp(col_high, t);
        p.line(
            primary_pts[k],
            primary_pts[next],
            14.0 + v * 6.0,
            c.alpha((0.06 + v * 0.16) * op),
        );
    }

    // Pass 2: Intertwined secondary harmonic echo wave (continuous closed loop)
    for k in 0..SAMPLES {
        let next = (k + 1) % SAMPLES;
        let v = (sample_vals[k] + sample_vals[next]) * 0.5;
        let t = (sample_t[k] + sample_t[next]) * 0.5;
        let c = col_high.lerp(col_bass, t);
        p.line(
            echo_pts[k],
            echo_pts[next],
            2.2,
            c.alpha((0.18 + v * 0.36) * op),
        );
    }

    // Pass 3: Mid silk ribbon + crisp luminous primary wave crest (100% continuous unbroken line!)
    for k in 0..SAMPLES {
        let next = (k + 1) % SAMPLES;
        let v = (sample_vals[k] + sample_vals[next]) * 0.5;
        let t = (sample_t[k] + sample_t[next]) * 0.5;
        let base_c = col_bass.lerp(col_high, t);
        let crest_c = base_c.lerp(Color::WHITE, (v * 0.55).clamp(0.0, 0.55));
        p.line(
            primary_pts[k],
            primary_pts[next],
            5.4,
            base_c.alpha((0.20 + v * 0.38) * op),
        );
        p.line(
            primary_pts[k],
            primary_pts[next],
            2.4,
            crest_c.alpha((0.46 + v * 0.54) * op),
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
    wave_phase: f32,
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
            paint_cover_continuous_wave_spectrum(
                ui, art_r, 12.0, spectrum, wave_phase, glow_a, glow_b, 12.0,
            );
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
    actual_duration_secs: f64,
    wide: bool,
    view_state: &mut LyricsViewState,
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
            wide,
            view_state,
            actions,
        );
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
    words: Vec<(usize, f32, f32)>,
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

#[allow(clippy::too_many_arguments)]
fn paint_synced_lyrics_stream(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    actual_duration_secs: f64,
    wide: bool,
    view_state: &mut LyricsViewState,
    actions: &mut Vec<AppAction>,
) {
    // Automatic duration-ratio speed synchronization:
    // Compares actual playing track duration against canonical studio duration from LRCLIB
    // so slowed, sped-up, and nightcore uploads automatically stay locked to the beat!
    let aligned_lyric_pos =
        lyrics.playback_to_lyric_time(position_secs + 0.07, actual_duration_secs);
    let max_text_w = (bounds.width() - 48.0).max(220.0);
    let active_idx = lyrics.active_line_index(aligned_lyric_pos);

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
            let seek_secs = lyrics.lyric_to_playback_time(line.time_secs, actual_duration_secs);
            actions.push(AppAction::Seek(seek_secs));
            view_state.manual_scroll_until = 0.0;
        }

        let is_active = active_idx == Some(i);
        let is_past = active_idx.map(|a| i < a).unwrap_or(false);
        let hov_t = ui
            .ctx
            .animate_bool(Id::new(("lyric_line_hov", i)), resp.hovered, Tuning::SNAP);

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
                aligned_lyric_pos,
                edge_fade * ui.opacity,
            );
        } else if is_past {
            let elapsed_done = (aligned_lyric_pos - line.end_secs).max(0.0) as f32;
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
            let dur = (word.end_secs - word.start_secs).max(0.24);
            let pre_lead = 0.14_f64;
            let raw_t = ((pos_secs - (word.start_secs - pre_lead)) / (dur + pre_lead)) as f32;
            let bloom = smoothstep01(raw_t);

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
