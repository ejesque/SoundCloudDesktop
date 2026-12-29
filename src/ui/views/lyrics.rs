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

/// Persistent UI animation, scroll, and frequency-spectrum state for the immersive Now Playing / Lyrics mode.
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
        let attack = 1.0 - (-dt * 28.0).exp();
        let release = 1.0 - (-dt * 9.0).exp();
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
/// - When synced or plain lyrics are available, smoothly splits into cover + live frequency
///   spectrum wave on the left and real-time word/letter highlighted lyrics on the right.
/// - When lyrics are loading, instrumental, or unavailable, smoothly centers the cover art,
///   wrapped track title, artist, and wide live frequency spectrum visualizer dead-center.
#[allow(clippy::too_many_arguments)]
pub fn show_lyrics_overlay(
    ctx: &mut Context,
    presence: f32,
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
    let top_y = NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 8.0;
    let bot_y =
        (screen.max.y - PLAYER_BAR_HEIGHT - PLAYER_BAR_BOTTOM_MARGIN - 8.0).max(top_y + 200.0);
    let slide_offset = (1.0 - presence) * 26.0;

    // 1. Full-screen atmospheric obsidian & living cover-art backdrop on Order::Content
    //    (sits above main scroll region and cleanly BELOW floating top navbar & bottom player bar)
    let bg_layer = ctx.layer(Id::new("sc_lyrics_backdrop_layer"), Order::Content);
    let now_time = ctx.time as f32;
    {
        let mut p = ctx.painter(bg_layer, screen);
        let veil = if pal.is_dark {
            rgba8(4, 4, 7, 244).fade(presence)
        } else {
            rgba8(14, 14, 20, 238).fade(presence)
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
        let r1 = (w.min(h) * (0.46 + beat * 0.06)).clamp(220.0, 560.0);
        let r2 = (w.min(h) * (0.44 + beat * 0.05)).clamp(200.0, 520.0);

        p.shadow(
            Rect::from_center_size(orb1_c, Vec2::splat(r1)),
            Corner::Capsule,
            r1 * 0.72,
            c1.alpha((0.26 + beat * 0.09) * presence),
        );
        p.shadow(
            Rect::from_center_size(orb2_c, Vec2::splat(r2)),
            Corner::Capsule,
            r2 * 0.72,
            c2.alpha((0.22 + beat * 0.07) * presence),
        );
    }

    // 2. Interactive Now Playing / Lyrics Stage between navbar & player bar
    let stage_rect = Rect {
        min: vec2(screen.min.x, top_y + slide_offset),
        max: vec2(screen.max.x, bot_y + slide_offset),
    };
    let stage_layer = ctx.layer(Id::new("sc_lyrics_stage_layer"), Order::Content);
    let mut ui = Ui::new(ctx, stage_layer, Id::new("sc_lyrics_stage_ui"), stage_rect);
    ui.opacity = presence;

    // Subtle close button anchored top-right inside the stage
    let close_rect = Rect::from_min_size(
        vec2(stage_rect.max.x - 54.0, stage_rect.min.y + 12.0),
        Vec2::splat(34.0),
    );
    ui.in_rect("lyrics_close_btn_wrap", close_rect, |ui| {
        if icon_button_png(
            ui,
            assets,
            AppIcon::CLOSE,
            Vec2::splat(34.0),
            16.0,
            rgba8(200, 200, 214, 210),
            Color::WHITE,
            rgba8(255, 255, 255, 24),
            true,
        )
        .clicked
        {
            actions.push(AppAction::CloseLyricsMode);
        }
    });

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

    let pad_x = (stage_rect.width() * 0.055).clamp(28.0, 84.0);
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

        paint_artwork_and_spectrum_column(
            &mut ui,
            art_col_rect,
            track,
            active_palette,
            &view_state.smoothed_spectrum,
            is_liked,
            is_reposted,
            centered_mode,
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
                    view_state,
                    i18n,
                    actions,
                );
            }
        }
    } else if let Some(lyrics) = ready_lyrics {
        // Narrow window with lyrics: compact header + spectrum + lyrics stream below
        let top_h = 152.0;
        let top_rect = Rect::from_min_size(inner.min, vec2(inner.width(), top_h));
        let bot_rect = Rect::from_min_size(
            vec2(inner.min.x, inner.min.y + top_h + 10.0),
            vec2(inner.width(), (inner.height() - top_h - 10.0).max(160.0)),
        );
        paint_compact_header(
            &mut ui,
            top_rect,
            track,
            active_palette,
            &view_state.smoothed_spectrum,
            is_liked,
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
        paint_artwork_and_spectrum_column(
            &mut ui,
            art_col_rect,
            track,
            active_palette,
            &view_state.smoothed_spectrum,
            is_liked,
            is_reposted,
            true,
            is_loading,
            pal,
            assets,
            images,
            actions,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_artwork_and_spectrum_column(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    active_palette: Option<[Color; 3]>,
    spectrum: &[f32; SPECTRUM_BANDS],
    is_liked: bool,
    is_reposted: bool,
    centered: bool,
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

    // Pre-measure wrapped Track Title & Artist so long titles wrap cleanly across multiple lines
    // without EVER truncating with "..." or colliding with the spectrum wave!
    let title_style = TextStyle::new(if centered { 24.0 } else { 21.0 })
        .weight(Weight::Bold)
        .wrap(text_w)
        .align(text_align);
    let artist_style = TextStyle::new(if centered { 16.0 } else { 15.0 })
        .weight(Weight::Semibold)
        .wrap(text_w)
        .align(text_align);
    let title_h = ui.layout_text(&track.title, &title_style).size.y.clamp(26.0, 96.0);
    let artist_h = ui
        .layout_text(track.artist_name(), &artist_style)
        .size
        .y
        .clamp(20.0, 48.0);

    let wave_h = if centered { 70.0 } else { 52.0 };
    let extra_h = title_h + artist_h + wave_h + 78.0 + if is_loading_lyrics { 28.0 } else { 0.0 };
    let max_art = if centered { 340.0 } else { 300.0 };
    let art_sz = (bounds.width().min(bounds.height() - extra_h)).clamp(160.0, max_art);

    let block_w = text_w.max(art_sz);
    let block_h = art_sz + extra_h;
    let start_y = (bounds.center().y - block_h * 0.5).max(bounds.min.y + 4.0);
    let start_x = bounds.center().x - block_w * 0.5;
    let col_rect = Rect::from_min_size(vec2(start_x, start_y), vec2(block_w, block_h));

    let glow_primary = active_palette.map(|p| p[0]).unwrap_or(SC_ORANGE);
    let glow_secondary = active_palette.map(|p| p[1]).unwrap_or(SC_ORANGE_HOVER);

    ui.in_rect("lyrics_art_col", col_rect, |ui| {
        ui.spacing = 10.0;

        // 1. Cover artwork (centered inside block when centered, left-aligned when split)
        let art_x = if centered {
            col_rect.center().x - art_sz * 0.5
        } else {
            col_rect.min.x
        };
        let art_row = ui.allocate(vec2(block_w, art_sz));
        let art_rect = Rect::from_min_size(vec2(art_x, art_row.min.y), Vec2::splat(art_sz));
        {
            let mut p = ui.painter();
            p.shadow(
                art_rect.translate(vec2(0.0, 14.0)),
                Corner::Radius(20.0),
                44.0,
                glow_primary.alpha(0.34),
            );
            p.shadow(
                art_rect.translate(vec2(0.0, 10.0)),
                Corner::Radius(18.0),
                26.0,
                Color::black(0.65),
            );
        }
        let art_url = track.artwork_500();
        let mut art_clicked = false;
        ui.in_rect("lyrics_art_box", art_rect, |ui| {
            let (_, art_resp) =
                paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(art_sz), 18.0, pal);
            art_clicked = art_resp.clicked;
        });
        if art_clicked {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        ui.space(4.0);

        // 2. Wrapped Track Title (full text, multi-line wrap, NEVER truncated with "...")
        let title_x = if centered {
            col_rect.center().x - text_w * 0.5
        } else {
            col_rect.min.x
        };
        let title_row = ui.allocate(vec2(block_w, title_h));
        let title_box = Rect::from_min_size(vec2(title_x, title_row.min.y), vec2(text_w, title_h));
        let title_resp = ui.interact(ui.make_id("lyrics_track_title"), title_box, Sense::Click);
        if title_resp.hovered {
            ui.ctx.set_cursor_pointer();
        }
        let title_layout = ui.layout_text(&track.title, &title_style);
        {
            let mut p = ui.painter();
            p.text(
                title_box.min,
                &title_layout,
                if title_resp.hovered {
                    SC_ORANGE_HOVER
                } else {
                    Color::WHITE
                },
            );
        }
        if title_resp.clicked {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        // 3. Artist Name (also wraps cleanly)
        let artist_row = ui.allocate(vec2(block_w, artist_h));
        let artist_box =
            Rect::from_min_size(vec2(title_x, artist_row.min.y), vec2(text_w, artist_h));
        let artist_resp = ui.interact(ui.make_id("lyrics_track_artist"), artist_box, Sense::Click);
        if artist_resp.hovered {
            ui.ctx.set_cursor_pointer();
        }
        let artist_layout = ui.layout_text(track.artist_name(), &artist_style);
        {
            let mut p = ui.painter();
            p.text(
                artist_box.min,
                &artist_layout,
                if artist_resp.hovered {
                    Color::WHITE
                } else {
                    rgba8(204, 204, 222, 220)
                },
            );
        }
        if artist_resp.clicked {
            if let Some(ref u) = track.user {
                actions.push(AppAction::CloseLyricsMode);
                actions.push(AppAction::OpenUser(u.clone()));
            }
        }

        // 4. Compact Like & Repost icons (no manual +/- offset buttons!)
        let actions_r = ui.allocate(vec2(block_w, 34.0));
        ui.row_in_rect("lyrics_art_actions", actions_r, |ui| {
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

        ui.space(2.0);

        // 5. Live Frequency Spectrum Visualizer Wave (reacts to real FFT audio bands!)
        let wave_w = if centered {
            block_w.clamp(280.0, 440.0)
        } else {
            art_sz.max(240.0).min(block_w)
        };
        let wave_row = ui.allocate(vec2(block_w, wave_h));
        let wave_x = if centered {
            col_rect.center().x - wave_w * 0.5
        } else {
            col_rect.min.x
        };
        let wave_rect = Rect::from_min_size(vec2(wave_x, wave_row.min.y), vec2(wave_w, wave_h));
        paint_spectrum_wave(ui, wave_rect, spectrum, glow_primary, glow_secondary);

        // 6. Discreet tiny spinner ONLY while fetching lyrics (vanishes cleanly if unavailable)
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

/// Paints a smooth, frequency-reactive audio spectrum wave (28 logarithmic FFT bands)
/// with subtle cover-colored glow and soft mirrored lower reflection.
fn paint_spectrum_wave(
    ui: &mut Ui,
    bounds: Rect,
    spectrum: &[f32; SPECTRUM_BANDS],
    accent_a: Color,
    accent_b: Color,
) {
    let n = SPECTRUM_BANDS;
    let gap = 3.5_f32;
    let total_gap = gap * (n - 1) as f32;
    let bar_w = ((bounds.width() - total_gap) / n as f32).clamp(3.0, 12.0);
    let used_w = bar_w * n as f32 + total_gap;
    let start_x = bounds.center().x - used_w * 0.5;
    // Slight asymmetric split: 70% upward jump, 30% soft lower reflection
    let axis_y = bounds.min.y + bounds.height() * 0.68;
    let max_up = (axis_y - bounds.min.y - 4.0).max(12.0);
    let max_down = (bounds.max.y - axis_y - 3.0).max(6.0);

    // 3-tap spatial smoothing so neighboring frequency bars flow like a living wave
    let mut wave = [0.0_f32; SPECTRUM_BANDS];
    for i in 0..n {
        let prev = if i > 0 { spectrum[i - 1] } else { spectrum[i] };
        let next = if i + 1 < n { spectrum[i + 1] } else { spectrum[i] };
        wave[i] = (prev * 0.16 + spectrum[i] * 0.68 + next * 0.16).clamp(0.0, 1.0);
    }

    // Blend cover palette subtly with warm SoundCloud energy so monochrome covers still glow vividly
    let left_col = accent_a.lerp(SC_ORANGE, 0.42);
    let right_col = accent_b.lerp(rgba8(255, 168, 118, 255), 0.46);

    let op = ui.opacity;
    let mut p = ui.painter();

    // Subtle hairline axis glow
    p.line(
        vec2(start_x, axis_y),
        vec2(start_x + used_w, axis_y),
        1.0,
        Color::white(0.08 * op),
    );

    for (i, &val) in wave.iter().enumerate() {
        let t = i as f32 / (n - 1).max(1) as f32;
        let x = start_x + i as f32 * (bar_w + gap);

        let up_h = (3.5 + val * max_up).max(3.5);
        let down_h = (2.0 + val * max_down).max(2.0);

        let base_col = left_col.lerp(right_col, t);
        let peak_col = base_col.lerp(Color::WHITE, (val * 0.45).clamp(0.0, 0.45));
        let alpha = (0.38 + val * 0.62) * op;

        let up_rect = Rect::from_min_size(vec2(x, axis_y - up_h), vec2(bar_w, up_h));
        let down_rect = Rect::from_min_size(vec2(x, axis_y + 1.0), vec2(bar_w, down_h));

        if val > 0.28 {
            p.shadow(
                up_rect,
                Corner::Capsule,
                10.0,
                base_col.alpha((val - 0.22) * 0.32 * op),
            );
        }

        p.fill(up_rect, Corner::Capsule, peak_col.alpha(alpha));
        p.fill(
            down_rect,
            Corner::Capsule,
            base_col.alpha((0.12 + val * 0.24) * op),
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
    pal: &SoundCloudPalette,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let glow_a = active_palette.map(|p| p[0]).unwrap_or(SC_ORANGE);
    let glow_b = active_palette.map(|p| p[1]).unwrap_or(SC_ORANGE_HOVER);

    ui.in_rect("lyrics_compact_hdr", bounds, |ui| {
        ui.spacing = 8.0;
        let row_r = ui.allocate(vec2(bounds.width(), 92.0));
        ui.row_in_rect("lyrics_compact_row", row_r, |ui| {
            ui.spacing = 14.0;
            let art_url = track.artwork_200();
            paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(82.0), 12.0, pal);
            let tw = (bounds.width() - 160.0).max(120.0);
            ui.vertical(tw, |ui| {
                ui.spacing = 4.0;
                if clickable_text(
                    ui,
                    &track.title,
                    TextStyle::new(17.0).weight(Weight::Bold).wrap(tw),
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
        });

        let wave_r = ui.allocate(vec2(bounds.width(), 44.0));
        paint_spectrum_wave(ui, wave_r, spectrum, glow_a, glow_b);
    });
}

fn paint_lyrics_panel(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    view_state: &mut LyricsViewState,
    i18n: I18n,
    actions: &mut Vec<AppAction>,
) {
    if lyrics.has_synced() {
        paint_synced_lyrics_stream(ui, bounds, lyrics, position_secs, view_state, actions);
    } else if lyrics.has_plain() {
        paint_plain_lyrics_stream(ui, bounds, lyrics, i18n);
    }
}

fn style_lyric_active() -> TextStyle {
    TextStyle::new(28.0).weight(Weight::Bold)
}

fn style_lyric_inactive() -> TextStyle {
    TextStyle::new(23.0).weight(Weight::Semibold)
}

struct WrappedRow {
    words: Vec<(usize, f32, f32)>, // (word_index, x_offset, width)
    height: f32,
}

fn wrap_lyric_words(
    ui: &mut Ui,
    words: &[LyricWord],
    style: &TextStyle,
    max_w: f32,
) -> (Vec<WrappedRow>, f32) {
    let space_w = ui.layout_text(" ", style).size.x.max(6.5);
    let line_h = (style.size * 1.38).max(28.0);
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

fn paint_synced_lyrics_stream(
    ui: &mut Ui,
    bounds: Rect,
    lyrics: &TrackLyrics,
    position_secs: f64,
    view_state: &mut LyricsViewState,
    actions: &mut Vec<AppAction>,
) {
    // Auto-aligned playback time (tiny +0.06s natural vocal lead compensating WASAPI output latency)
    let aligned_pos = position_secs + 0.06;
    let max_text_w = (bounds.width() - 36.0).max(220.0);
    let active_idx = lyrics.active_line_index(aligned_pos);

    let active_style = style_lyric_active();
    let inactive_style = style_lyric_inactive();
    let pad_top = bounds.height() * 0.34;
    let pad_bottom = bounds.height() * 0.45;
    let line_gap = 22.0_f32;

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

    // Mouse wheel browsing temporarily pauses auto-follow for 4 seconds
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

    // Smoothly spring-center active line at ~36% from the top of the lyrics viewport
    let auto_follow = ui.ctx.time >= view_state.manual_scroll_until;
    if auto_follow {
        let target_scroll = if let Some(idx) = active_idx {
            let m = &measured[idx];
            (m.y + m.height * 0.5 - bounds.height() * 0.36).clamp(0.0, max_scroll)
        } else {
            0.0
        };
        if view_state.scroll_spring.step(
            target_scroll,
            ui.ctx.tuning(Tuning::new(0.46, 0.92)),
            ui.ctx.dt,
        ) {
            ui.ctx.request_repaint();
        }
        view_state.scroll_y = view_state.scroll_spring.value.clamp(0.0, max_scroll);
    }
    view_state.last_active_line = active_idx;

    let clip_rect = bounds;
    let fade_h = 74.0_f32.min(bounds.height() * 0.22);

    for (i, (line, m)) in lyrics.synced.iter().zip(measured.iter()).enumerate() {
        let screen_y = bounds.min.y + m.y - view_state.scroll_y;
        if screen_y + m.height < bounds.min.y - 30.0 || screen_y > bounds.max.y + 30.0 {
            continue;
        }

        let line_rect = Rect::from_min_size(
            vec2(bounds.min.x + 8.0, screen_y - 4.0),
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
        let active_t = ui
            .ctx
            .animate_bool(Id::new(("lyric_line_act", i)), is_active, Tuning::SMOOTH);
        let hov_t = ui
            .ctx
            .animate_bool(Id::new(("lyric_line_hov", i)), resp.hovered, Tuning::SNAP);

        let line_center_y = screen_y + m.height * 0.5;
        let top_fade = ((line_center_y - bounds.min.y) / fade_h).clamp(0.0, 1.0);
        let bot_fade = ((bounds.max.y - line_center_y) / fade_h).clamp(0.0, 1.0);
        let edge_fade = (top_fade * bot_fade).clamp(0.0, 1.0);

        let dist = match active_idx {
            Some(a) => (i as isize - a as isize).unsigned_abs(),
            None => i,
        };
        let is_past = active_idx.map(|a| i < a).unwrap_or(false);
        let base_alpha = if is_active {
            1.0
        } else if is_past {
            (0.28 - (dist.saturating_sub(1) as f32) * 0.04).clamp(0.14, 0.28)
        } else {
            (0.46 - (dist.saturating_sub(1) as f32) * 0.06).clamp(0.18, 0.46)
        };

        if hov_t > 0.02 && !is_active {
            let mut p = ui.ctx.painter(ui.layer, clip_rect);
            p.fill(
                line_rect,
                Corner::Radius(12.0),
                Color::white(0.06 * hov_t * edge_fade * ui.opacity),
            );
        }

        if is_active || active_t > 0.25 {
            paint_active_line_word_by_word(
                ui,
                clip_rect,
                line,
                &m.rows,
                bounds.min.x + 14.0,
                screen_y,
                &active_style,
                aligned_pos,
                edge_fade * ui.opacity,
            );
        } else {
            let col = Color::WHITE
                .alpha(((base_alpha + hov_t * 0.38).min(0.92)) * edge_fade * ui.opacity);
            let mut row_y = screen_y;
            for row in &m.rows {
                for &(w_idx, x_off, _) in &row.words {
                    let word = &line.words[w_idx];
                    let layout = ui.ctx.text.layout(&word.text, &inactive_style);
                    let mut p = ui.ctx.painter(ui.layer, clip_rect);
                    p.text(vec2(bounds.min.x + 14.0 + x_off, row_y), &layout, col);
                }
                row_y += row.height;
            }
        }
    }
}

/// Paints the active lyric line with smooth word-by-word AND letter-by-letter real-time highlight.
#[allow(clippy::too_many_arguments)]
fn paint_active_line_word_by_word(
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
            let prog = word.progress_at(pos_secs);
            let wx = origin_x + x_off;
            let lift = if prog > 0.0 && prog < 1.0 {
                (prog * std::f32::consts::PI).sin() * 1.6
            } else {
                0.0
            };

            if prog >= 0.999 {
                let layout = ui.ctx.text.layout(&word.text, style);
                let mut p = ui.ctx.painter(ui.layer, clip_rect);
                p.text(
                    vec2(wx, row_y - lift),
                    &layout,
                    Color::WHITE.alpha(alpha_mul),
                );
            } else if prog <= 0.001 {
                let layout = ui.ctx.text.layout(&word.text, style);
                let mut p = ui.ctx.painter(ui.layer, clip_rect);
                p.text(
                    vec2(wx, row_y),
                    &layout,
                    Color::WHITE.alpha(0.36 * alpha_mul),
                );
            } else {
                let glow_r = Rect::from_min_size(
                    vec2(wx - 4.0, row_y - lift + 2.0),
                    vec2(word_w + 8.0, style.size * 1.05),
                );
                {
                    let mut p = ui.ctx.painter(ui.layer, clip_rect);
                    p.shadow(
                        glow_r,
                        Corner::Capsule,
                        18.0,
                        SC_ORANGE.alpha(0.18 * (prog * std::f32::consts::PI).sin() * alpha_mul),
                    );
                }

                let chars: Vec<char> = word.text.chars().collect();
                let n = chars.len().max(1) as f32;
                let mut cx = wx;
                for (ci, ch) in chars.iter().enumerate() {
                    let mut buf = [0u8; 4];
                    let s = ch.encode_utf8(&mut buf);
                    let char_layout = ui.ctx.text.layout(s, style);
                    let char_t = ((prog * n - ci as f32) / 0.85).clamp(0.0, 1.0);
                    let eased = char_t * char_t * (3.0 - 2.0 * char_t);
                    let base_col = Color::WHITE.alpha(0.36 * alpha_mul);
                    let lit_col = rgba8(255, 246, 238, 255).alpha(alpha_mul);
                    let col = base_col.lerp(lit_col, eased);
                    {
                        let mut p = ui.ctx.painter(ui.layer, clip_rect);
                        p.text(vec2(cx, row_y - lift * eased), &char_layout, col);
                    }
                    cx += char_layout.size.x;
                }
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
                ui.spacing = 10.0;
                for line in &lyrics.plain {
                    if line.trim().is_empty() {
                        ui.space(12.0);
                    } else {
                        static_text(
                            ui,
                            line,
                            TextStyle::new(21.0).weight(Weight::Medium).wrap(w),
                            rgba8(236, 236, 246, 232),
                        );
                    }
                }
                ui.space(40.0);
            });
    });
}
