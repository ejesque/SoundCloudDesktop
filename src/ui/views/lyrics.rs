use crate::assets::{Assets, FULL_UV, Icon as AppIcon};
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
            smoothed_spectrum: [0.0; SPECTRUM_BANDS],
        }
    }
}

impl LyricsViewState {
    pub fn reset_for_track(&mut self, track_id: Option<u64>) {
        if self.last_track_id != track_id {
            self.last_track_id = track_id;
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

/// Derives a luminous, high-contrast `(lyric_highlight_color, aura_glow_color, spectrum_primary, spectrum_secondary)`
/// purely from the active track's cover artwork palette.
/// - Vibrant covers produce vivid, legible pastel-luminous lyric highlights in the cover's exact hue.
/// - Monochrome / dark covers produce crisp pearl-white / silver-ice highlights (zero random orange!).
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
        // Monochrome / grayscale cover: crisp luminous silver-white instead of muddy gray or random orange
        let pearl = rgba8(244, 246, 255, 255);
        let mist = rgba8(180, 188, 214, 255);
        return (pearl, mist, rgba8(160, 168, 198, 255), pearl);
    }

    // Lift dark cover hues toward luminous readability while preserving hue identity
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

/// Full-viewport Apple-Music-style immersive Now Playing & Synced Lyrics Mode.
/// - Clean crisp FFT spectrum visualizer placed gracefully below the cover art & track title.
/// - Large smooth word-by-word blooming lyrics highlighted in the cover art's exact color.
/// - Animated 3-note musical interlude indicator (`♫ ♫ ♫`) during instrumental gaps & pauses.
/// - Letter-by-letter scatter + GPU blur dissolve fading completely to 0.0 on finished lines.
/// - Automatic duration-ratio tempo sync for slowed & sped-up tracks.
/// - Smoothly auto-centers artwork + wrapped title + clean spectrum when lyrics are unavailable.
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

    let (lyric_accent, lyric_aura, spec_a, spec_b) = derive_cover_colors(active_palette);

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
            .unwrap_or((rgba8(96, 108, 152, 255), rgba8(72, 62, 124, 255)));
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
            c1.alpha((0.26 + beat * 0.08) * presence),
        );
        p.shadow(
            Rect::from_center_size(orb2_c, Vec2::splat(r2)),
            Corner::Capsule,
            r2 * 0.72,
            c2.alpha((0.22 + beat * 0.06) * presence),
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

    if wide {
        let gap = (inner.width() * 0.05).clamp(28.0, 64.0);
        let split_left_w = (inner.width() * 0.37).clamp(290.0, 420.0);
        let center_w = inner.width().min(500.0);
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
            spec_a,
            spec_b,
            lyric_aura,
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
                    lyric_accent,
                    lyric_aura,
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
            spec_a,
            spec_b,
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
            lyric_accent,
            lyric_aura,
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
            spec_a,
            spec_b,
            lyric_aura,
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

    // Subtle home-bar hint at the very bottom center when Zen Hide-UI is active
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
    spec_a: Color,
    spec_b: Color,
    cover_glow: Color,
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
    let title_h = ui.layout_text(&track.title, &title_style).size.y.clamp(28.0, 108.0);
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

        // 1. Clean high-res cover artwork with subtle ambient shadow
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
            p.shadow(
                art_rect.translate(vec2(0.0, 14.0)),
                Corner::Radius(art_corner),
                42.0,
                cover_glow.alpha(0.34),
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
            p.stroke(
                art_rect,
                Corner::Radius(art_corner),
                1.0,
                Color::white(0.12),
            );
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

        // 5. Crisp, clean FFT Frequency Spectrum Visualizer colored purely by the cover art!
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
        paint_clean_spectrum(ui, spec_rect, spectrum, spec_a, spec_b);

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

/// Crisp GPU SDF capsule FFT frequency spectrum visualizer colored strictly from the cover art.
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

    // Gentle spatial blend so bands flow smoothly across bass -> mids -> treble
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
    spec_a: Color,
    spec_b: Color,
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
        let spec_r = ui.allocate(vec2(bounds.width(), 42.0));
        paint_clean_spectrum(ui, spec_r, spectrum, spec_a, spec_b);
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_lyrics_panel(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    actual_duration_secs: f64,
    lyric_accent: Color,
    lyric_aura: Color,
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
            lyric_accent,
            lyric_aura,
            wide,
            view_state,
            assets,
            actions,
        );
    } else if lyrics.has_plain() {
        paint_plain_lyrics_stream(ui, bounds, lyrics, i18n);
    }
}

fn style_lyric_base(wide: bool) -> TextStyle {
    TextStyle::new(if wide { 31.0 } else { 26.0 }).weight(Weight::Bold)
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

/// Deterministic pseudo-random pair in `[-1.0, 1.0]` for organic per-letter scatter motion.
fn letter_scatter_seed(line_idx: usize, word_idx: usize, char_idx: usize) -> (f32, f32) {
    let mut h = (line_idx as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((word_idx as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add((char_idx as u64).wrapping_mul(0x94D0_49BB_1331_11EB));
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
    lyric_accent: Color,
    lyric_aura: Color,
    wide: bool,
    view_state: &mut LyricsViewState,
    assets: &mut Assets,
    actions: &mut Vec<AppAction>,
) {
    // Automatic duration-ratio speed synchronization for slowed & sped-up uploads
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
    // Always append trailing outro Music Notes after the last sung line so finished songs
    // stay peacefully on the pulsing musical notes instead of jumping back to the top!
    if let Some(last) = lyrics.synced.last() {
        flow.push(LyricFlowItem::MusicPause {
            start: last.end_secs,
            end: f64::INFINITY,
        });
    }

    // Determine which flow entry is currently active (a sung line OR an instrumental pause/outro)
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
                // Active while within this line's vocal span (or until next line if no pause follows)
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
    // Safety net: if playback is past the last sung line, lock onto the trailing outro music notes
    if active_flow_idx.is_none() {
        if let Some(last) = lyrics.synced.last() {
            if aligned_lyric_pos >= last.end_secs && !flow.is_empty() {
                active_flow_idx = Some(flow.len() - 1);
            }
        }
    }

    // Single consistent layout font size prevents abrupt vertical reflow snaps when active line changes!
    // Active lines gently bloom upward in scale via smooth GPU `text_scaled` animation.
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
                // Reserve ~13% horizontal headroom so smooth active scaling never clips at right edge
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
        let target_scroll = if let Some(idx) = active_flow_idx {
            let m = &measured[idx];
            (m.y + m.height * 0.5 - bounds.height() * 0.38).clamp(0.0, max_scroll)
        } else {
            0.0
        };
        // Silky, unhurried Apple-Music-style scroll glide so the next line smoothly pulls into focus
        if view_state.scroll_spring.step(
            target_scroll,
            ui.ctx.tuning(Tuning::new(0.68, 0.96)),
            ui.ctx.dt,
        ) {
            ui.ctx.request_repaint();
        }
        view_state.scroll_y = view_state.scroll_spring.value.clamp(0.0, max_scroll);
    }

    // Never clip horizontally at the lyrics column seam so active word glow & drifting letters
    // glide freely without hitting an invisible vertical wall next to the cover artwork!
    let clip_rect = Rect {
        min: vec2(ui.ctx.screen.min.x, (bounds.min.y - 72.0).max(ui.ctx.screen.min.y)),
        max: vec2(ui.ctx.screen.max.x, (bounds.max.y + 36.0).min(ui.ctx.screen.max.y)),
    };
    let hit_clip_rect = bounds;
    let fade_h = 88.0_f32.min(bounds.height() * 0.24);
    let base_x = bounds.min.x + 20.0;
    let music_icon_id = assets.icon_id(ui.ctx, AppIcon::Music);
    let now_time = ui.ctx.time as f32;

    for (fi, (item, m)) in flow.iter().zip(measured.iter()).enumerate() {
        let screen_y = bounds.min.y + m.y - view_state.scroll_y;
        // Generous top cull margin so slowly drifting scattered letters fade smoothly to 0 without clipping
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
                        // Outro music notes pulse gently & continuously forever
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
                        lyric_accent,
                        lyric_aura,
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
                        lyric_accent.alpha(0.20 * edge_fade * ui.opacity),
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
                let hov_t = ui
                    .ctx
                    .animate_bool(Id::new(("lyric_line_hov", li)), resp.hovered, Tuning::SNAP);

                if hov_t > 0.02 && !is_active {
                    let mut p = ui.ctx.painter(ui.layer, clip_rect);
                    p.fill(
                        line_rect,
                        Corner::Radius(14.0),
                        Color::white(0.06 * hov_t * edge_fade * ui.opacity),
                    );
                }

                if is_active {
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
                        lyric_accent,
                        lyric_aura,
                        edge_fade * ui.opacity,
                    );
                } else if is_past {
                    // Finished lines scatter LETTER-BY-LETTER slowly & far, fading smoothly all the way to 0.0!
                    let elapsed_done = (aligned_lyric_pos - line.end_secs).max(0.0) as f32;
                    let flight_u = (elapsed_done / 4.2).clamp(0.0, 1.0);
                    // Gentle silky ease-out so letters keep drifting slowly without slamming to a halt
                    let raw_scatter = 1.0 - (1.0 - flight_u).powf(1.85);
                    let raw_vanish = smoothstep01((elapsed_done - 0.20) / 3.85);

                    let scatter = if browsing_manually {
                        raw_scatter * 0.08 * (1.0 - hov_t)
                    } else {
                        raw_scatter * (1.0 - hov_t * 0.96)
                    };
                    let visibility = if browsing_manually {
                        (0.46 + hov_t * 0.48).min(0.95)
                    } else {
                        ((1.0 - raw_vanish) * 0.78 + hov_t * 0.88).clamp(0.0, 0.95)
                    };

                    if visibility > 0.005 {
                        paint_letter_scattered_past_line(
                            ui,
                            clip_rect,
                            li,
                            line,
                            &m.rows,
                            base_x,
                            screen_y,
                            &base_style,
                            lyric_accent,
                            scatter,
                            visibility * edge_fade * ui.opacity,
                        );
                    }
                } else {
                    let dist = match active_flow_idx {
                        Some(a) => fi.saturating_sub(a),
                        None => fi + 1,
                    };
                    let base_alpha =
                        (0.40 - (dist.saturating_sub(1) as f32) * 0.055).clamp(0.14, 0.40);
                    let col = Color::WHITE
                        .alpha(((base_alpha + hov_t * 0.46).min(0.92)) * edge_fade * ui.opacity);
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
    let mut p = ui.ctx.painter(clip_rect_layer(ui), clip_rect);
    for idx in 0..3 {
        let phase = time_secs * 3.1 - idx as f32 * 0.85;
        let pulse = 0.5 + 0.5 * phase.sin();
        // Also gently light up notes 1 -> 2 -> 3 across the duration of the pause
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

#[inline]
fn clip_rect_layer(ui: &Ui) -> usize {
    ui.layer
}

/// Paints the active lyric line with ultra-smooth word-by-word blooming light
/// tinted directly in the cover artwork's luminous signature color!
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

/// Disperses every finished sung line **letter-by-letter** slowly & far outward and upward
/// with GPU per-glyph blur and smoothly fades alpha all the way down to `0.0`.
#[allow(clippy::too_many_arguments)]
fn paint_letter_scattered_past_line(
    ui: &mut Ui,
    clip_rect: Rect,
    line_idx: usize,
    line: &LyricLine,
    rows: &[WrappedRow],
    origin_x: f32,
    origin_y: f32,
    style: &TextStyle,
    lyric_accent: Color,
    scatter: f32,
    final_alpha: f32,
) {
    let mut row_y = origin_y;
    let blur_px = (scatter * 4.8).clamp(0.0, 5.0);
    let col = lyric_accent.lerp(Color::WHITE, 0.30).alpha(final_alpha);

    for row in rows {
        let half_row = (row.row_width * 0.5).max(1.0);
        for &(w_idx, x_off, _) in &row.words {
            let word = &line.words[w_idx];
            if scatter <= 0.01 {
                let layout = ui.ctx.text.layout(&word.text, style);
                let mut p = ui.ctx.painter(ui.layer, clip_rect);
                p.text(vec2(origin_x + x_off, row_y), &layout, col);
                continue;
            }

            let mut cx = x_off;
            for (ci, ch) in word.text.chars().enumerate() {
                let mut buf = [0u8; 4];
                let s = ch.encode_utf8(&mut buf);
                let ch_layout = ui.ctx.text.layout(s, style);
                let ch_w = ch_layout.size.x;

                let (sx, sy) = letter_scatter_seed(line_idx, w_idx, ci);
                let rel_x = ((cx + ch_w * 0.5) - half_row) / half_row;

                // Each individual letter drifts slowly & far outward/upward like weightless dust
                let drift_x = (rel_x * 115.0 + sx * 82.0) * scatter;
                let drift_y = -(26.0 + sy.abs() * 88.0 + sx.abs() * 24.0) * scatter;
                let pos = vec2(origin_x + cx + drift_x, row_y + drift_y);

                let mut p = ui.ctx.painter(ui.layer, clip_rect);
                if blur_px > 0.12 {
                    p.text_blurred(pos, &ch_layout, col, blur_px);
                } else {
                    p.text(pos, &ch_layout, col);
                }
                cx += ch_w;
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
