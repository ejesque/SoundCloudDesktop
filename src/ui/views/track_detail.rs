use crate::assets::Icon as AppIcon;
use crate::audio::PlaybackStatus;
use crate::i18n::{format_count, format_duration_ms, format_relative_time};
use crate::models::{Comment, Playlist, Track};
use crate::ui::actions::AppAction;
use crate::ui::components::{
    SharedUiContext, action_button, clickable_text, paint_artwork_with_offset,
    paint_lock_circle_btn, paint_play_circle_btn, paint_verified_badge, show_compact_playlist_row,
    show_compact_track_row, show_square_playlist_card, static_text, subtle_icon_action, text_field,
    track_unavailable_reason,
};
use crate::ui::theme::{
    SC_DANGER, SC_ORANGE, glass_card_material, hairline_divider, paint_gradient_hero, rgb8, rgba8,
    style_body, style_body_bold, style_display, style_heading, style_small, style_small_bold,
};
use crate::ui::waveform::show_waveform;
use rust_glass::input::Key;
use rust_glass::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackSubView {
    #[default]
    Overview,
    InPlaylists,
    InAlbums,
    RelatedTracks,
}

#[derive(Default)]
pub struct TrackDetailState {
    pub track_id: u64,
    pub track: Option<Track>,
    pub loading: bool,
    pub subview: TrackSubView,
    pub comments: Vec<Comment>,
    pub related: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub playlists_next_href: Option<String>,
    pub loading_more_playlists: bool,
    pub albums: Vec<Playlist>,
    pub albums_next_href: Option<String>,
    pub loading_more_albums: bool,
    pub comment_draft: String,
    pub posting_comment: bool,
}

pub fn show_track_detail_view(
    ui: &mut Ui,
    state: &mut TrackDetailState,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let Some(track) = state.track.clone() else {
        ui.space(56.0);
        ui.horizontal_centered(|ui| {
            ui.spinner();
        });
        return;
    };

    let is_active = ctx.current_track_id == Some(track.id);
    let is_playing = is_active && *ctx.playback_status == PlaybackStatus::Playing;
    let is_loading = is_active && *ctx.playback_status == PlaybackStatus::Loading;
    let is_liked = ctx.liked_tracks.contains(&track.id);
    let is_reposted = ctx.reposted_tracks.contains(&track.id);
    let unavailable = track_unavailable_reason(&track, ctx).map(str::to_string);
    let is_unavailable = unavailable.is_some();

    if !ctx.waveforms.contains_key(&track.id) {
        if let Some(ref wurl) = track.waveform_url {
            actions.push(AppAction::RequestWaveform(track.id, wurl.clone()));
        }
    }

    let art_url = track.artwork_500();
    let accent = art_url
        .as_deref()
        .and_then(|u| ctx.images.dominant_color(u))
        .unwrap_or(rgb8(76, 44, 30));

    let hero_w = ui.available_width().max(400.0);
    let hero_h = 282.0;
    let hero_rect = ui.allocate(vec2(hero_w, hero_h));
    {
        let mut p = ui.painter();
        paint_gradient_hero(&mut p, hero_rect, accent, ctx.pal.is_dark);
    }

    let inner = hero_rect.shrink(24.0);
    let left_w = (inner.width() - 258.0).max(200.0);
    ui.in_rect("track_hero", inner, |ui| {
        ui.horizontal(|ui| {
            ui.spacing = 24.0;
            ui.vertical(left_w, |ui| {
                ui.spacing = 10.0;
                let hdr_r = ui.allocate(vec2(left_w, 64.0));
                ui.row_in_rect("track_hero_hdr", hdr_r, |ui| {
                    ui.spacing = 14.0;
                    let pr = ui.allocate_response(Vec2::splat(58.0), Sense::Click);
                    if pr.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    if is_unavailable {
                        paint_lock_circle_btn(ui, ctx.assets, pr.rect.center(), 28.0, pr.hovered);
                    } else {
                        paint_play_circle_btn(
                            ui,
                            ctx.assets,
                            pr.rect.center(),
                            28.0,
                            is_playing,
                            is_loading,
                            pr.hovered,
                        );
                    }
                    if pr.clicked {
                        if let Some(ref reason) = unavailable {
                            actions.push(AppAction::ShowTrackUnavailable {
                                track: track.clone(),
                                reason: reason.clone(),
                            });
                        } else if is_active {
                            actions.push(AppAction::TogglePlayPause);
                        } else {
                            actions.push(AppAction::PlayTrack {
                                track: track.clone(),
                                context_queue: Some(state.related.clone()),
                            });
                        }
                    }

                    let tw = (left_w - 74.0).max(120.0);
                    ui.vertical(tw, |ui| {
                        ui.spacing = 4.0;
                        static_text(
                            ui,
                            &track.title,
                            style_display().truncate(tw),
                            if is_unavailable {
                                rgba8(210, 210, 220, 200)
                            } else {
                                Color::WHITE
                            },
                        );
                        let sub_r = ui.allocate(vec2(tw, 20.0));
                        ui.row_in_rect("track_hero_sub", sub_r, |ui| {
                            ui.spacing = 6.0;
                            if clickable_text(
                                ui,
                                track.artist_name(),
                                style_body(),
                                rgba8(232, 232, 238, 255),
                                Some(Color::WHITE),
                                true,
                            )
                            .clicked
                            {
                                if let Some(ref u) = track.user {
                                    actions.push(AppAction::OpenUser(u.clone()));
                                }
                            }
                            if track.user.as_ref().map(|u| u.is_verified()).unwrap_or(false) {
                                let vr = ui.allocate(Vec2::splat(14.0));
                                paint_verified_badge(ui, ctx.assets, vr.center(), 6.0);
                            }
                            if is_unavailable {
                                let lr = ui.allocate(Vec2::splat(14.0));
                                ctx.assets.paint_icon(ui, lr, AppIcon::LOCK, SC_DANGER);
                                static_text(
                                    ui,
                                    ctx.i18n.t("Недоступно (DRM)", "Unavailable (DRM)"),
                                    style_body_bold(),
                                    SC_DANGER,
                                );
                            } else if track.is_go_plus_track() {
                                static_text(ui, "· Go+", style_body_bold(), SC_ORANGE);
                            }
                            if !is_unavailable {
                                if let Some(ref genre) = track.genre {
                                    if !genre.trim().is_empty() {
                                        static_text(
                                            ui,
                                            &format!("· {genre}"),
                                            style_body(),
                                            rgba8(198, 198, 210, 255),
                                        );
                                    }
                                }
                            }
                        });
                    });
                });

                ui.space(34.0);

                let dur_secs = if is_active && ctx.duration_secs > 1.0 {
                    ctx.duration_secs
                } else {
                    track.effective_duration_ms() as f64 / 1000.0
                };
                let progress = if is_active && dur_secs > 0.1 {
                    ctx.position_secs / dur_secs
                } else {
                    0.0
                };

                let wf_resp = show_waveform(
                    ui,
                    track.id,
                    ctx.waveforms.get(&track.id),
                    progress,
                    dur_secs,
                    is_active,
                    is_playing,
                    ctx.audio_level,
                    112.0,
                    ctx.waveform_style,
                    ctx.pal,
                    &state.comments,
                    true,
                );
                if let Some(frac) = wf_resp.seek_fraction {
                    if let Some(ref reason) = unavailable {
                        actions.push(AppAction::ShowTrackUnavailable {
                            track: track.clone(),
                            reason: reason.clone(),
                        });
                    } else if is_active {
                        actions.push(AppAction::Seek(frac * dur_secs));
                    } else {
                        actions.push(AppAction::PlayTrackAtFraction {
                            track: track.clone(),
                            fraction: frac,
                        });
                    }
                }
            });

            paint_artwork_with_offset(
                ui,
                ctx.images,
                art_url.as_deref(),
                Vec2::splat(234.0),
                12.0,
                ctx.pal,
                Vec2::ZERO,
                if is_unavailable { 0.58 } else { 1.0 },
            );
        });
    });

    ui.space(16.0);

    // Clear smoked Liquid Glass banner when track is Go+ DRM protected
    if let Some(ref reason) = unavailable {
        ui.glass_panel(glass_card_material(ctx.pal.is_dark), |ui| {
            let bw = ui.available_width();
            let row_r = ui.allocate(vec2(bw, 36.0));
            ui.row_in_rect("track_drm_banner", row_r, |ui| {
                ui.spacing = 10.0;
                let lr = ui.allocate(Vec2::splat(18.0));
                ctx.assets.paint_icon(ui, lr, AppIcon::LOCK, SC_DANGER);
                let msg_w = (bw - 240.0).max(160.0);
                static_text(
                    ui,
                    reason,
                    style_body().truncate(msg_w),
                    ctx.pal.text_primary,
                );
                ui.spacer();
                if let Some(ref link) = track.permalink_url {
                    if action_button(
                        ui,
                        ctx.assets,
                        ctx.i18n.t("Открыть в браузере", "Open in browser"),
                        Some(AppIcon::ExternalLink),
                        true,
                        false,
                        true,
                        ctx.pal,
                    )
                    .clicked
                    {
                        actions.push(AppAction::OpenExternalUrl(link.clone()));
                    }
                }
            });
        });
        ui.space(14.0);
    }

    // Comment composer
    if ctx.is_authenticated {
        let ts_ms = if is_active {
            (ctx.position_secs * 1000.0) as u64
        } else {
            0
        };
        let comp_r = ui.allocate(vec2(hero_w, 38.0));
        ui.row_in_rect("track_comment_row", comp_r, |ui| {
            ui.spacing = 12.0;
            let was_foc: bool = ui.ctx.get(Id::new("comment_was_focused"));
            let hint = format!(
                "{} ({})",
                ctx.i18n.t("Комментарий на таймкоде", "Write a comment at"),
                format_duration_ms(ts_ms)
            );
            let field_w = (hero_w - 140.0).max(220.0);
            let edit_resp = text_field(
                ui,
                &mut state.comment_draft,
                &hint,
                field_w,
                false,
                ctx.i18n,
                ctx.any_text_focused,
            );
            let submit_by_enter = was_foc
                && ui.ctx.input.key_once(Key::Enter)
                && !state.posting_comment
                && !state.comment_draft.trim().is_empty();
            ui.ctx.set(Id::new("comment_was_focused"), edit_resp.focused);

            let clicked_post = action_button(
                ui,
                ctx.assets,
                ctx.i18n.t("Отправить", "Post"),
                None,
                true,
                false,
                !state.posting_comment && !state.comment_draft.trim().is_empty(),
                ctx.pal,
            )
            .clicked;

            if submit_by_enter || clicked_post {
                let body = state.comment_draft.trim().to_string();
                if !body.is_empty() {
                    state.comment_draft.clear();
                    actions.push(AppAction::PostComment {
                        track_id: track.id,
                        body,
                        timestamp_ms: ts_ms,
                    });
                }
            }
        });
        ui.space(12.0);
    }

    // Borderless Lucide action toolbar + stats
    let act_r = ui.allocate(vec2(hero_w, 28.0));
    ui.row_in_rect("track_actions_row", act_r, |ui| {
        ui.spacing = 16.0;

        if subtle_icon_action(
            ui,
            ctx.assets,
            if is_liked {
                AppIcon::HeartFilled
            } else {
                AppIcon::Heart
            },
            if is_liked {
                ctx.i18n.t("В любимых", "Liked")
            } else {
                ctx.i18n.t("Нравится", "Like")
            },
            is_liked,
            ctx.pal,
        ) {
            actions.push(AppAction::ToggleLikeTrack(track.clone()));
        }

        if subtle_icon_action(
            ui,
            ctx.assets,
            AppIcon::REPOST,
            if is_reposted {
                ctx.i18n.t("Репостнуто", "Reposted")
            } else {
                ctx.i18n.t("Репост", "Repost")
            },
            is_reposted,
            ctx.pal,
        ) {
            actions.push(AppAction::ToggleRepostTrack(track.clone()));
        }

        if subtle_icon_action(
            ui,
            ctx.assets,
            AppIcon::QUEUE,
            ctx.i18n.t("В очередь", "Add to queue"),
            false,
            ctx.pal,
        ) {
            actions.push(AppAction::AddToQueue(track.clone()));
        }

        if subtle_icon_action(
            ui,
            ctx.assets,
            AppIcon::Plus,
            ctx.i18n.t("В плейлист", "Add to playlist"),
            false,
            ctx.pal,
        ) {
            actions.push(AppAction::OpenAddToPlaylist(track.clone()));
        }

        if let Some(ref link) = track.permalink_url {
            if subtle_icon_action(
                ui,
                ctx.assets,
                AppIcon::ExternalLink,
                ctx.i18n.t("В браузере", "Open in browser"),
                false,
                ctx.pal,
            ) {
                actions.push(AppAction::OpenExternalUrl(link.clone()));
            }
        }

        ui.spacer();

        if let Some(c) = track.playback_count {
            let r = ui.allocate(Vec2::splat(13.0));
            ctx.assets
                .paint_icon(ui, r, AppIcon::Play, ctx.pal.text_muted);
            static_text(ui, &format_count(c), style_small(), ctx.pal.text_muted);
        }
        if let Some(c) = track.likes_count {
            let r = ui.allocate(Vec2::splat(13.0));
            ctx.assets
                .paint_icon(ui, r, AppIcon::Heart, ctx.pal.text_muted);
            static_text(ui, &format_count(c), style_small(), ctx.pal.text_muted);
        }
        if let Some(c) = track.reposts_count {
            let r = ui.allocate(Vec2::splat(13.0));
            ctx.assets
                .paint_icon(ui, r, AppIcon::REPOST, ctx.pal.text_muted);
            static_text(ui, &format_count(c), style_small(), ctx.pal.text_muted);
        }
    });

    ui.space(12.0);
    hairline_divider(ui, ctx.pal);
    ui.space(18.0);

    // Full subviews ("In playlists", "In albums", "Related tracks") — mirrors official
    // soundcloud.com/<artist>/<track>/sets, /albums, and /recommended pages.
    if state.subview != TrackSubView::Overview {
        show_track_subview(ui, state, hero_w, ctx, actions);
        return;
    }

    // Two-column editorial layout: Left (Description + Comments) | Right (Related, In albums, In playlists)
    let col_left_w = (hero_w * 0.58).max(320.0);
    let col_right_w = (hero_w - col_left_w - 28.0).max(260.0);

    ui.columns_top(&[col_left_w, col_right_w], 28.0, |ui, col| {
        if col == 0 {
            ui.spacing = 8.0;

            if let Some(ref desc) = track.description {
                if !desc.trim().is_empty() {
                    static_text(
                        ui,
                        desc,
                        style_body().wrap(col_left_w),
                        ctx.pal.text_secondary,
                    );
                    ui.space(8.0);
                }
            }

            let tags = track.tags();
            if !tags.is_empty() {
                let tag_line = tags
                    .iter()
                    .take(10)
                    .map(|t| format!("#{t}"))
                    .collect::<Vec<_>>()
                    .join("   ");
                static_text(
                    ui,
                    &tag_line,
                    style_small().wrap(col_left_w),
                    ctx.pal.text_muted,
                );
                ui.space(10.0);
            }

            static_text(
                ui,
                &format!(
                    "{} ({})",
                    ctx.i18n.t("Комментарии", "Comments"),
                    state.comments.len()
                ),
                style_heading(),
                ctx.pal.text_primary,
            );
            ui.space(4.0);

            if state.comments.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Пока нет комментариев", "No comments yet"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            } else {
                for c in &state.comments {
                    ui.horizontal(|ui| {
                        ui.spacing = 10.0;
                        let av = c.user.as_ref().and_then(|u| u.avatar_high_res());
                        let (_, av_r) = paint_artwork_with_offset(
                            ui,
                            ctx.images,
                            av.as_deref(),
                            Vec2::splat(36.0),
                            18.0,
                            ctx.pal,
                            Vec2::ZERO,
                            1.0,
                        );
                        if av_r.clicked {
                            if let Some(ref u) = c.user {
                                actions.push(AppAction::OpenUser(u.clone()));
                            }
                        }

                        let body_w = (col_left_w - 48.0).max(160.0);
                        ui.vertical(body_w, |ui| {
                            ui.spacing = 2.0;
                            let mh = ui.allocate(vec2(body_w, 18.0));
                            ui.row_in_rect(ui.make_id(("cmt_m", c.id)), mh, |ui| {
                                ui.spacing = 6.0;
                                let uname = c
                                    .user
                                    .as_ref()
                                    .map(|u| u.display_name())
                                    .unwrap_or("User");
                                if clickable_text(
                                    ui,
                                    uname,
                                    style_small_bold(),
                                    ctx.pal.text_primary,
                                    Some(SC_ORANGE),
                                    true,
                                )
                                .clicked
                                {
                                    if let Some(ref u) = c.user {
                                        actions.push(AppAction::OpenUser(u.clone()));
                                    }
                                }
                                if let Some(ts) = c.timestamp {
                                    if clickable_text(
                                        ui,
                                        &format!("· {}", format_duration_ms(ts)),
                                        style_small(),
                                        SC_ORANGE,
                                        None,
                                        true,
                                    )
                                    .clicked
                                        && is_active
                                    {
                                        actions.push(AppAction::Seek(ts as f64 / 1000.0));
                                    }
                                }
                                ui.spacer();
                                static_text(
                                    ui,
                                    &format_relative_time(&c.created_at, ctx.i18n.lang),
                                    style_small(),
                                    ctx.pal.text_muted,
                                );
                            });

                            static_text(
                                ui,
                                &c.body,
                                style_body().wrap(body_w),
                                ctx.pal.text_primary,
                            );
                        });
                    });
                    ui.space(6.0);
                    hairline_divider(ui, ctx.pal);
                    ui.space(6.0);
                }
            }
        } else {
            ui.spacing = 6.0;

            // 1. Related tracks (official sidebar top section — 3 preview rows + "View all")
            if show_sidebar_section_header(
                ui,
                "sb_rel_hdr",
                col_right_w,
                ctx.i18n.t("Похожие треки", "Related tracks"),
                state.related.len() > 3,
                ctx,
            ) {
                state.subview = TrackSubView::RelatedTracks;
            }
            hairline_divider(ui, ctx.pal);
            if state.related.is_empty() {
                if state.loading {
                    ui.space(6.0);
                    ui.horizontal_centered(|ui| {
                        ui.spinner();
                    });
                } else {
                    static_text(
                        ui,
                        ctx.i18n.t("Нет похожих треков", "No related tracks"),
                        style_small(),
                        ctx.pal.text_muted,
                    );
                }
            } else {
                let rel_q = state.related.clone();
                for tr in state.related.iter().take(3) {
                    show_compact_track_row(ui, None, tr, ctx, Some(rel_q.clone()), actions);
                }
            }

            // 2. In albums (official sidebar middle section — only shown when track belongs to albums)
            if !state.albums.is_empty() {
                ui.space(18.0);
                if show_sidebar_section_header(
                    ui,
                    "sb_alb_hdr",
                    col_right_w,
                    ctx.i18n.t("В альбомах", "In albums"),
                    state.albums.len() > 3 || state.albums_next_href.is_some(),
                    ctx,
                ) {
                    state.subview = TrackSubView::InAlbums;
                }
                hairline_divider(ui, ctx.pal);
                for album in state.albums.iter().take(3) {
                    show_compact_playlist_row(ui, album, ctx, actions);
                }
            }

            // 3. In playlists (official sidebar section — up to 5 preview rows + "View all")
            ui.space(18.0);
            if show_sidebar_section_header(
                ui,
                "sb_pl_hdr",
                col_right_w,
                ctx.i18n.t("В плейлистах", "In playlists"),
                !state.playlists.is_empty(),
                ctx,
            ) {
                state.subview = TrackSubView::InPlaylists;
            }
            hairline_divider(ui, ctx.pal);
            if state.playlists.is_empty() {
                if state.loading {
                    ui.space(6.0);
                    ui.horizontal_centered(|ui| {
                        ui.spinner();
                    });
                } else {
                    static_text(
                        ui,
                        ctx.i18n.t(
                            "Пока не добавлен в публичные плейлисты",
                            "Not in any public playlists yet",
                        ),
                        style_small(),
                        ctx.pal.text_muted,
                    );
                }
            } else {
                for pl in state.playlists.iter().take(5) {
                    show_compact_playlist_row(ui, pl, ctx, actions);
                }
            }
        }
    });
}

fn show_sidebar_section_header(
    ui: &mut Ui,
    id_salt: &str,
    width: f32,
    title: &str,
    show_view_all: bool,
    ctx: &SharedUiContext<'_>,
) -> bool {
    let mut clicked_view_all = false;
    let hdr_r = ui.allocate(vec2(width, 24.0));
    ui.row_in_rect(id_salt, hdr_r, |ui| {
        static_text(ui, title, style_heading(), ctx.pal.text_primary);
        ui.spacer();
        if show_view_all
            && clickable_text(
                ui,
                ctx.i18n.t("Смотреть все", "View all"),
                style_small(),
                ctx.pal.text_muted,
                Some(ctx.pal.text_primary),
                true,
            )
            .clicked
        {
            clicked_view_all = true;
        }
    });
    clicked_view_all
}

fn show_track_subview(
    ui: &mut Ui,
    state: &mut TrackDetailState,
    width: f32,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let (heading, count_label) = match state.subview {
        TrackSubView::InPlaylists => {
            let plus = if state.playlists_next_href.is_some() {
                "+"
            } else {
                ""
            };
            (
                ctx.i18n.t("В плейлистах", "In playlists"),
                format!("{}{}", state.playlists.len(), plus),
            )
        }
        TrackSubView::InAlbums => {
            let plus = if state.albums_next_href.is_some() {
                "+"
            } else {
                ""
            };
            (
                ctx.i18n.t("В альбомах", "In albums"),
                format!("{}{}", state.albums.len(), plus),
            )
        }
        TrackSubView::RelatedTracks => (
            ctx.i18n.t("Похожие треки", "Related tracks"),
            state.related.len().to_string(),
        ),
        TrackSubView::Overview => return,
    };

    let hdr_r = ui.allocate(vec2(width, 36.0));
    ui.row_in_rect("track_subview_hdr", hdr_r, |ui| {
        ui.spacing = 14.0;
        if action_button(
            ui,
            ctx.assets,
            ctx.i18n.t("К треку", "Back to track"),
            Some(AppIcon::ArrowLeft),
            false,
            false,
            true,
            ctx.pal,
        )
        .clicked
        {
            state.subview = TrackSubView::Overview;
        }
        static_text(
            ui,
            &format!("{heading} ({count_label})"),
            style_heading(),
            ctx.pal.text_primary,
        );
    });

    ui.space(16.0);

    match state.subview {
        TrackSubView::InPlaylists => {
            if state.playlists.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t(
                        "Пока не добавлен в публичные плейлисты",
                        "Not in any public playlists yet",
                    ),
                    style_body(),
                    ctx.pal.text_muted,
                );
            } else {
                let cols = ((width / 190.0) as usize).clamp(2, 6);
                for chunk in state.playlists.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing = 18.0;
                        for pl in chunk {
                            show_square_playlist_card(ui, pl, ctx, actions);
                        }
                    });
                    ui.space(18.0);
                }

                if state.playlists_next_href.is_some() {
                    ui.space(6.0);
                    ui.horizontal_centered(|ui| {
                        if state.loading_more_playlists {
                            ui.spinner();
                        } else if action_button(
                            ui,
                            ctx.assets,
                            ctx.i18n.t("Загрузить ещё", "Load more"),
                            None,
                            false,
                            false,
                            true,
                            ctx.pal,
                        )
                        .clicked
                        {
                            actions.push(AppAction::LoadMoreTrackPlaylists);
                        }
                    });
                }
            }
        }
        TrackSubView::InAlbums => {
            if state.albums.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Нет альбомов", "Not in any albums"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            } else {
                let cols = ((width / 190.0) as usize).clamp(2, 6);
                for chunk in state.albums.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing = 18.0;
                        for alb in chunk {
                            show_square_playlist_card(ui, alb, ctx, actions);
                        }
                    });
                    ui.space(18.0);
                }

                if state.albums_next_href.is_some() {
                    ui.space(6.0);
                    ui.horizontal_centered(|ui| {
                        if state.loading_more_albums {
                            ui.spinner();
                        } else if action_button(
                            ui,
                            ctx.assets,
                            ctx.i18n.t("Загрузить ещё", "Load more"),
                            None,
                            false,
                            false,
                            true,
                            ctx.pal,
                        )
                        .clicked
                        {
                            actions.push(AppAction::LoadMoreTrackAlbums);
                        }
                    });
                }
            }
        }
        TrackSubView::RelatedTracks => {
            if state.related.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Нет похожих треков", "No related tracks"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            } else {
                let rel_q = state.related.clone();
                for tr in &state.related {
                    show_compact_track_row(ui, None, tr, ctx, Some(rel_q.clone()), actions);
                }
            }
        }
        TrackSubView::Overview => {}
    }
}
