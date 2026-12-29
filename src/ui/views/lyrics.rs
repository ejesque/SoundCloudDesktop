use crate::assets::{Assets, Icon as AppIcon};
use crate::i18n::I18n;
use crate::image_cache::ImageCache;
use crate::lyrics::{LyricLine, LyricWord, LyricsLoadState, TrackLyrics};
use crate::models::Track;
use crate::ui::actions::AppAction;
use crate::ui::components::{action_button, clickable_text, icon_button_png, paint_artwork, static_text};
use crate::ui::theme::{
    NAVBAR_HEIGHT, NAVBAR_TOP_MARGIN, PLAYER_BAR_BOTTOM_MARGIN, PLAYER_BAR_HEIGHT, SC_ORANGE,
    SC_ORANGE_HOVER, SoundCloudPalette, rgba8, style_body, style_display,
    style_heading, style_small, style_small_bold,
};
use rust_glass::prelude::*;
use rust_glass::text::Weight;

/// Persistent UI animation & scroll state for the immersive Lyrics mode.
pub struct LyricsViewState {
    pub scroll_y: f32,
    pub scroll_spring: Spring,
    pub manual_scroll_until: f64,
    pub last_track_id: Option<u64>,
    pub last_active_line: Option<usize>,
}

impl Default for LyricsViewState {
    fn default() -> Self {
        Self {
            scroll_y: 0.0,
            scroll_spring: Spring::new(0.0),
            manual_scroll_until: 0.0,
            last_track_id: None,
            last_active_line: None,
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
}

/// Full-viewport Apple-Music-style immersive Lyrics Mode ("Now Playing").
/// Renders smoothly between the floating top navbar and floating bottom player bar so
/// play/pause, scrubbing, volume, and window controls remain instantly usable.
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
    reactive_bg: bool,
    active_palette: Option<[Color; 3]>,
    is_liked: bool,
    is_reposted: bool,
    offset_secs: f64,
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

    let screen = ctx.screen;
    let top_y = NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 8.0;
    let bot_y = (screen.max.y - PLAYER_BAR_HEIGHT - PLAYER_BAR_BOTTOM_MARGIN - 8.0).max(top_y + 200.0);
    let slide_offset = (1.0 - presence) * 28.0;

    // 1. Full-screen atmospheric obsidian & living cover-art backdrop on Order::Content
    //    (sits above main scroll region and cleanly BELOW floating top navbar & bottom player bar)
    let bg_layer = ctx.layer(Id::new("sc_lyrics_backdrop_layer"), Order::Content);
    let now_time = ctx.time as f32;
    {
        let mut p = ctx.painter(bg_layer, screen);
        let veil = if pal.is_dark {
            rgba8(4, 4, 7, 242).fade(presence)
        } else {
            rgba8(14, 14, 20, 236).fade(presence)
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

    // 2. Interactive Lyrics Stage inside the viewport between navbar & player bar
    let stage_rect = Rect {
        min: vec2(screen.min.x, top_y + slide_offset),
        max: vec2(screen.max.x, bot_y + slide_offset),
    };
    let stage_layer = ctx.layer(Id::new("sc_lyrics_stage_layer"), Order::Content);
    let mut ui = Ui::new(ctx, stage_layer, Id::new("sc_lyrics_stage_ui"), stage_rect);
    ui.opacity = presence;

    // Subtle close button anchored top-right inside the Lyrics stage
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
        let empty_r = Rect::from_center_size(stage_rect.center(), vec2(360.0, 90.0));
        ui.in_rect("lyrics_empty_track", empty_r, |ui| {
            ui.horizontal_centered(|ui| {
                static_text(
                    ui,
                    i18n.t(
                        "Включите любой трек, чтобы открыть режим текста",
                        "Play any track to open Lyrics mode",
                    ),
                    style_heading(),
                    rgba8(215, 215, 228, 220),
                );
            });
        });
        return;
    };

    let pad_x = (stage_rect.width() * 0.06).clamp(28.0, 88.0);
    let inner = Rect {
        min: vec2(stage_rect.min.x + pad_x, stage_rect.min.y + 20.0),
        max: vec2(stage_rect.max.x - pad_x, stage_rect.max.y - 18.0),
    };
    let wide = inner.width() >= 760.0;

    if wide {
        let gap = (inner.width() * 0.05).clamp(28.0, 64.0);
        let left_w = (inner.width() * 0.37).clamp(280.0, 420.0);
        let right_w = (inner.width() - left_w - gap).max(320.0);

        let left_rect = Rect::from_min_size(inner.min, vec2(left_w, inner.height()));
        let right_rect = Rect::from_min_size(
            vec2(inner.min.x + left_w + gap, inner.min.y),
            vec2(right_w, inner.height()),
        );

        paint_left_artwork_column(
            &mut ui,
            left_rect,
            track,
            active_palette,
            is_liked,
            is_reposted,
            offset_secs,
            pal,
            i18n,
            assets,
            images,
            actions,
        );

        paint_right_lyrics_column(
            &mut ui,
            right_rect,
            lyrics_state,
            position_secs + offset_secs,
            offset_secs,
            is_playing,
            view_state,
            pal,
            i18n,
            assets,
            actions,
        );
    } else {
        // Compact stacked layout for narrow windows
        let top_h = 128.0;
        let top_rect = Rect::from_min_size(inner.min, vec2(inner.width(), top_h));
        let bot_rect = Rect::from_min_size(
            vec2(inner.min.x, inner.min.y + top_h + 14.0),
            vec2(inner.width(), (inner.height() - top_h - 14.0).max(160.0)),
        );
        paint_compact_header(&mut ui, top_rect, track, is_liked, offset_secs, pal, assets, images, actions);
        paint_right_lyrics_column(
            &mut ui,
            bot_rect,
            lyrics_state,
            position_secs + offset_secs,
            offset_secs,
            is_playing,
            view_state,
            pal,
            i18n,
            assets,
            actions,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_left_artwork_column(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    active_palette: Option<[Color; 3]>,
    is_liked: bool,
    is_reposted: bool,
    offset_secs: f64,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let art_sz = (bounds.width().min(bounds.height() - 175.0)).clamp(200.0, 336.0);
    let block_h = art_sz + 132.0;
    let start_y = (bounds.center().y - block_h * 0.5).max(bounds.min.y + 8.0);
    let art_x = bounds.center().x - art_sz * 0.5;
    let col_rect = Rect::from_min_size(vec2(art_x, start_y), vec2(art_sz, block_h));

    let glow_col = active_palette.map(|p| p[0]).unwrap_or(SC_ORANGE);

    ui.in_rect("lyrics_left_col", col_rect, |ui| {
        ui.spacing = 12.0;
        let art_rect = Rect::from_min_size(ui.next_pos(), Vec2::splat(art_sz));
        {
            let mut p = ui.painter();
            p.shadow(
                art_rect.translate(vec2(0.0, 14.0)),
                Corner::Radius(20.0),
                44.0,
                glow_col.alpha(0.32),
            );
            p.shadow(
                art_rect.translate(vec2(0.0, 10.0)),
                Corner::Radius(18.0),
                26.0,
                Color::black(0.65),
            );
        }
        let art_url = track.artwork_500();
        let (_, art_resp) =
            paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(art_sz), 18.0, pal);
        if art_resp.clicked {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        ui.space(6.0);

        if clickable_text(
            ui,
            &track.title,
            TextStyle::new(22.0).weight(Weight::Bold).truncate(art_sz),
            Color::WHITE,
            Some(SC_ORANGE_HOVER),
            false,
        )
        .clicked
        {
            actions.push(AppAction::CloseLyricsMode);
            actions.push(AppAction::OpenTrack(track.clone()));
        }

        if clickable_text(
            ui,
            track.artist_name(),
            TextStyle::new(15.0).weight(Weight::Semibold).truncate(art_sz),
            rgba8(206, 206, 222, 220),
            Some(Color::WHITE),
            true,
        )
        .clicked
        {
            if let Some(ref u) = track.user {
                actions.push(AppAction::CloseLyricsMode);
                actions.push(AppAction::OpenUser(u.clone()));
            }
        }

        ui.space(4.0);

        // Action row: Like + Repost + Sync Offset fine-tune pill
        let bar_r = ui.allocate(vec2(art_sz, 34.0));
        ui.row_in_rect("lyrics_left_actions", bar_r, |ui| {
            ui.spacing = 8.0;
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

            ui.spacer();
            paint_sync_offset_pill(ui, offset_secs, i18n, actions);
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_compact_header(
    ui: &mut Ui,
    bounds: Rect,
    track: &Track,
    is_liked: bool,
    offset_secs: f64,
    pal: &SoundCloudPalette,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    ui.in_rect("lyrics_compact_hdr", bounds, |ui| {
        let row_r = ui.allocate(vec2(bounds.width(), 96.0));
        ui.row_in_rect("lyrics_compact_row", row_r, |ui| {
            ui.spacing = 14.0;
            let art_url = track.artwork_200();
            paint_artwork(ui, images, art_url.as_deref(), Vec2::splat(88.0), 12.0, pal);
            let tw = (bounds.width() - 220.0).max(120.0);
            ui.vertical(tw, |ui| {
                ui.spacing = 4.0;
                static_text(ui, &track.title, style_heading().truncate(tw), Color::WHITE);
                static_text(
                    ui,
                    track.artist_name(),
                    style_body().truncate(tw),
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
            let _ = offset_secs;
        });
    });
}

fn paint_sync_offset_pill(
    ui: &mut Ui,
    offset_secs: f64,
    _i18n: I18n,
    actions: &mut Vec<AppAction>,
) {
    let pill_w = 112.0;
    let pill_h = 28.0;
    let pill_r = ui.allocate(vec2(pill_w, pill_h));
    {
        let mut p = ui.painter();
        p.fill(pill_r, Corner::Capsule, rgba8(255, 255, 255, 16));
        p.stroke(pill_r, Corner::Capsule, 1.0, rgba8(255, 255, 255, 26));
    }
    let minus_r = Rect::from_min_size(pill_r.min, vec2(30.0, pill_h));
    let mid_r = Rect::from_min_size(vec2(pill_r.min.x + 30.0, pill_r.min.y), vec2(52.0, pill_h));
    let plus_r = Rect::from_min_size(vec2(pill_r.min.x + 82.0, pill_r.min.y), vec2(30.0, pill_h));

    let m_resp = ui.interact(ui.make_id("lyr_off_minus"), minus_r, Sense::Click);
    let c_resp = ui.interact(ui.make_id("lyr_off_reset"), mid_r, Sense::Click);
    let p_resp = ui.interact(ui.make_id("lyr_off_plus"), plus_r, Sense::Click);
    if m_resp.hovered || c_resp.hovered || p_resp.hovered {
        ui.ctx.set_cursor_pointer();
    }

    let lbl = if offset_secs.abs() < 0.05 {
        "0.0s".to_string()
    } else {
        format!("{:+.1}s", offset_secs)
    };
    let ml = ui.layout_text("−", &style_small_bold());
    let cl = ui.layout_text(&lbl, &style_small_bold());
    let pl = ui.layout_text("+", &style_small_bold());
    {
        let mut p = ui.painter();
        p.text_centered(
            minus_r,
            &ml,
            if m_resp.hovered {
                SC_ORANGE
            } else {
                rgba8(220, 220, 232, 220)
            },
            1.0,
        );
        p.text_centered(
            mid_r,
            &cl,
            if offset_secs.abs() >= 0.05 {
                SC_ORANGE
            } else {
                rgba8(186, 186, 202, 210)
            },
            1.0,
        );
        p.text_centered(
            plus_r,
            &pl,
            if p_resp.hovered {
                SC_ORANGE
            } else {
                rgba8(220, 220, 232, 220)
            },
            1.0,
        );
    }

    if m_resp.clicked {
        actions.push(AppAction::AdjustLyricsOffset(-0.5));
    }
    if p_resp.clicked {
        actions.push(AppAction::AdjustLyricsOffset(0.5));
    }
    if c_resp.clicked && offset_secs.abs() >= 0.05 {
        actions.push(AppAction::AdjustLyricsOffset(-offset_secs));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_right_lyrics_column(
    ui: &mut Ui,
    bounds: Rect,
    lyrics_state: Option<&LyricsLoadState>,
    effective_pos_secs: f64,
    offset_secs: f64,
    _is_playing: bool,
    view_state: &mut LyricsViewState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    actions: &mut Vec<AppAction>,
) {
    match lyrics_state {
        None | Some(LyricsLoadState::Loading) => {
            let center_box = Rect::from_center_size(bounds.center(), vec2(260.0, 80.0));
            ui.in_rect("lyrics_loading", center_box, |ui| {
                ui.spacing = 12.0;
                ui.horizontal_centered(|ui| {
                    ui.add(Spinner::new().size(28.0));
                });
                ui.horizontal_centered(|ui| {
                    static_text(
                        ui,
                        i18n.t("Поиск текста песни...", "Finding synced lyrics..."),
                        style_body(),
                        rgba8(204, 204, 218, 210),
                    );
                });
            });
        }
        Some(LyricsLoadState::NotFound) => {
            let center_box = Rect::from_center_size(bounds.center(), vec2(360.0, 120.0));
            ui.in_rect("lyrics_not_found", center_box, |ui| {
                ui.spacing = 12.0;
                ui.horizontal_centered(|ui| {
                    static_text(
                        ui,
                        i18n.t(
                            "Текст для этого трека не найден",
                            "Lyrics not available for this track",
                        ),
                        style_heading(),
                        rgba8(224, 224, 236, 220),
                    );
                });
                ui.horizontal_centered(|ui| {
                    if action_button(
                        ui,
                        assets,
                        i18n.t("Попробовать снова", "Try again"),
                        Some(AppIcon::RefreshCw),
                        false,
                        false,
                        true,
                        pal,
                    )
                    .clicked
                    {
                        actions.push(AppAction::RetryLyrics);
                    }
                });
            });
        }
        Some(LyricsLoadState::Error(err)) => {
            let center_box = Rect::from_center_size(bounds.center(), vec2(400.0, 140.0));
            ui.in_rect("lyrics_error", center_box, |ui| {
                ui.spacing = 10.0;
                ui.horizontal_centered(|ui| {
                    static_text(
                        ui,
                        i18n.t("Не удалось загрузить текст", "Failed to load lyrics"),
                        style_heading(),
                        Color::WHITE,
                    );
                });
                ui.horizontal_centered(|ui| {
                    static_text(
                        ui,
                        err,
                        style_small().wrap(360.0),
                        rgba8(200, 200, 214, 190),
                    );
                });
                ui.horizontal_centered(|ui| {
                    if action_button(
                        ui,
                        assets,
                        i18n.t("Повторить", "Retry"),
                        Some(AppIcon::RefreshCw),
                        true,
                        false,
                        true,
                        pal,
                    )
                    .clicked
                    {
                        actions.push(AppAction::RetryLyrics);
                    }
                });
            });
        }
        Some(LyricsLoadState::Ready(lyrics)) => {
            if lyrics.has_synced() {
                paint_synced_lyrics_stream(
                    ui,
                    bounds,
                    lyrics,
                    effective_pos_secs,
                    offset_secs,
                    view_state,
                    actions,
                );
            } else if lyrics.instrumental {
                let center_box = Rect::from_center_size(bounds.center(), vec2(320.0, 72.0));
                ui.in_rect("lyrics_instrumental", center_box, |ui| {
                    ui.horizontal_centered(|ui| {
                        static_text(
                            ui,
                            i18n.t("Инструментальный трек", "Instrumental track"),
                            style_display(),
                            rgba8(220, 220, 232, 210),
                        );
                    });
                });
            } else if lyrics.has_plain() {
                paint_plain_lyrics_stream(ui, bounds, lyrics, i18n);
            } else {
                let center_box = Rect::from_center_size(bounds.center(), vec2(340.0, 72.0));
                ui.in_rect("lyrics_empty_ready", center_box, |ui| {
                    ui.horizontal_centered(|ui| {
                        static_text(
                            ui,
                            i18n.t("Текст не найден", "No lyrics found"),
                            style_heading(),
                            rgba8(210, 210, 224, 210),
                        );
                    });
                });
            }
        }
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
    effective_pos_secs: f64,
    offset_secs: f64,
    view_state: &mut LyricsViewState,
    actions: &mut Vec<AppAction>,
) {
    let max_text_w = (bounds.width() - 36.0).max(220.0);
    let active_idx = lyrics.active_line_index(effective_pos_secs);

    // Measure every line's vertical position & height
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

    // Handle mouse wheel manual browsing (pauses auto-follow for 4 seconds)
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

    // Smoothly spring-center the active line at ~36% from the top of the lyrics viewport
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

    // Render visible lines clipped strictly to `bounds` with smooth top/bottom atmospheric edge fade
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
            let seek_target = (line.time_secs - offset_secs).max(0.0);
            actions.push(AppAction::Seek(seek_target));
            view_state.manual_scroll_until = 0.0;
        }

        let is_active = active_idx == Some(i);
        let active_t = ui
            .ctx
            .animate_bool(Id::new(("lyric_line_act", i)), is_active, Tuning::SMOOTH);
        let hov_t = ui
            .ctx
            .animate_bool(Id::new(("lyric_line_hov", i)), resp.hovered, Tuning::SNAP);

        // Edge vertical fade near top & bottom of the viewport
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
                effective_pos_secs,
                edge_fade * ui.opacity,
            );
        } else {
            let col = Color::WHITE.alpha(((base_alpha + hov_t * 0.38).min(0.92)) * edge_fade * ui.opacity);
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

/// Paints the currently playing lyric line with smooth word-by-word AND letter-by-letter
/// real-time highlight progression and a subtle warm glow on the active word.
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
            // Subtle floating lift on the currently sung word (~1.5px peak)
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
                // Soft warm glow behind the actively singing word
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

                // Letter-by-letter smooth opacity & warm highlight sweep across the word's characters!
                let chars: Vec<char> = word.text.chars().collect();
                let n = chars.len().max(1) as f32;
                let mut cx = wx;
                for (ci, ch) in chars.iter().enumerate() {
                    let mut buf = [0u8; 4];
                    let s = ch.encode_utf8(&mut buf);
                    let char_layout = ui.ctx.text.layout(s, style);
                    let char_t = ((prog * n - ci as f32) / 0.85).clamp(0.0, 1.0);
                    // Smoothstep ease per character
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
                            TextStyle::new(21.0)
                                .weight(Weight::Medium)
                                .wrap(w),
                            rgba8(236, 236, 246, 232),
                        );
                    }
                }
                ui.space(40.0);
            });
    });
}
