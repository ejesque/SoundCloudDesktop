use crate::assets::Icon as AppIcon;
use crate::audio::PlaybackStatus;
use crate::i18n::format_duration_ms;
use crate::models::Playlist;
use crate::ui::actions::AppAction;
use crate::ui::components::{
    SharedUiContext, action_button, clickable_text, paint_artwork, paint_play_circle_btn,
    playlist_active_key, show_compact_track_row, static_text,
};
use crate::ui::theme::{
    SC_DANGER, hairline_divider, paint_gradient_hero, rgb8, rgba8, style_body, style_body_bold,
    style_display,
};
use rand::seq::SliceRandom;
use rust_glass::prelude::*;

#[derive(Default)]
pub struct PlaylistDetailState {
    pub playlist_id: u64,
    pub urn: Option<String>,
    pub playlist: Option<Playlist>,
    pub loading: bool,
}

pub fn show_playlist_detail_view(
    ui: &mut Ui,
    state: &PlaylistDetailState,
    my_user_id: Option<u64>,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let Some(playlist) = state.playlist.clone() else {
        ui.space(56.0);
        ui.horizontal_centered(|ui| {
            ui.spinner();
        });
        return;
    };

    let art_url = playlist.artwork_500();
    let accent = art_url
        .as_deref()
        .and_then(|u| ctx.images.dominant_color(u))
        .unwrap_or(rgb8(66, 46, 36));

    let hero_w = ui.available_width().max(400.0);
    let hero_h = 232.0;
    let hero_rect = ui.allocate(vec2(hero_w, hero_h));
    {
        let mut p = ui.painter();
        paint_gradient_hero(&mut p, hero_rect, accent, ctx.pal.is_dark);
    }

    let playable_tracks: Vec<_> = playlist
        .tracks
        .iter()
        .filter(|t| !t.is_stub())
        .cloned()
        .collect();

    let inner = hero_rect.shrink(24.0);
    let left_w = (inner.width() - 216.0).max(200.0);
    ui.in_rect("pl_hero", inner, |ui| {
        ui.horizontal(|ui| {
            ui.spacing = 24.0;
            ui.vertical(left_w, |ui| {
                ui.spacing = 10.0;
                let top_r = ui.allocate(vec2(left_w, 64.0));
                ui.row_in_rect("pl_hero_hdr", top_r, |ui| {
                    ui.spacing = 14.0;
                    let pr = ui.allocate_response(Vec2::splat(56.0), Sense::Click);
                    if pr.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    let pl_key = playlist_active_key(&playlist);
                    let is_active_pl = ctx.active_playlist_key == Some(pl_key.as_str());
                    let is_playing_pl =
                        is_active_pl && *ctx.playback_status == PlaybackStatus::Playing;
                    let is_loading_pl = ctx.loading_playlist_key == Some(pl_key.as_str())
                        || (is_active_pl && *ctx.playback_status == PlaybackStatus::Loading);
                    paint_play_circle_btn(
                        ui,
                        ctx.assets,
                        pr.rect.center(),
                        27.0,
                        is_playing_pl,
                        is_loading_pl,
                        pr.hovered,
                    );
                    if pr.clicked {
                        if is_active_pl {
                            actions.push(AppAction::TogglePlayPause);
                        } else if let Some(first) = playable_tracks.first() {
                            actions.push(AppAction::PlayTrack {
                                track: first.clone(),
                                context_queue: Some(playable_tracks.clone()),
                            });
                        }
                    }

                    let tw = (left_w - 72.0).max(120.0);
                    ui.vertical(tw, |ui| {
                        ui.spacing = 4.0;
                        static_text(
                            ui,
                            playlist.display_title(),
                            style_display().truncate(tw),
                            Color::WHITE,
                        );
                        let sub_r = ui.allocate(vec2(tw, 20.0));
                        ui.row_in_rect("pl_hero_meta", sub_r, |ui| {
                            ui.spacing = 6.0;
                            if clickable_text(
                                ui,
                                playlist.creator_name(),
                                style_body(),
                                rgba8(232, 232, 238, 255),
                                Some(Color::WHITE),
                                true,
                            )
                            .clicked
                            {
                                if let Some(ref u) = playlist.user {
                                    actions.push(AppAction::OpenUser(u.clone()));
                                }
                            }
                            static_text(
                                ui,
                                &format!(
                                    "·  {} {}  ·  {}",
                                    playlist.count(),
                                    ctx.i18n.t("треков", "tracks"),
                                    format_duration_ms(playlist.duration)
                                ),
                                style_body(),
                                rgba8(198, 198, 210, 255),
                            );
                        });
                    });
                });

                ui.space(18.0);

                ui.horizontal(|ui| {
                    ui.spacing = 14.0;
                    if action_button(
                        ui,
                        ctx.assets,
                        ctx.i18n.t("Слушать", "Play all"),
                        Some(AppIcon::Play),
                        true,
                        false,
                        !playable_tracks.is_empty(),
                        ctx.pal,
                    )
                    .clicked
                    {
                        if let Some(first) = playable_tracks.first() {
                            actions.push(AppAction::PlayTrack {
                                track: first.clone(),
                                context_queue: Some(playable_tracks.clone()),
                            });
                        }
                    }

                    if clickable_text(
                        ui,
                        ctx.i18n.t("Перемешать", "Shuffle"),
                        style_body_bold(),
                        rgba8(232, 232, 238, 255),
                        Some(Color::WHITE),
                        true,
                    )
                    .clicked
                    {
                        let mut shuf = playable_tracks.clone();
                        shuf.shuffle(&mut rand::rng());
                        if let Some(first) = shuf.first().cloned() {
                            actions.push(AppAction::PlayTrack {
                                track: first,
                                context_queue: Some(shuf),
                            });
                        }
                    }

                    if !playlist.is_system_playlist()
                        && clickable_text(
                            ui,
                            ctx.i18n.t("В лайки", "Like"),
                            style_body_bold(),
                            rgba8(232, 232, 238, 255),
                            Some(Color::WHITE),
                            true,
                        )
                        .clicked
                    {
                        actions.push(AppAction::ToggleLikePlaylist(playlist.clone()));
                    }

                    let is_mine = my_user_id.is_some()
                        && !playlist.is_system_playlist()
                        && playlist.user.as_ref().map(|u| u.id) == my_user_id;
                    if is_mine
                        && clickable_text(
                            ui,
                            ctx.i18n.t("Удалить", "Delete"),
                            style_body_bold(),
                            SC_DANGER,
                            None,
                            true,
                        )
                        .clicked
                    {
                        actions.push(AppAction::DeletePlaylist(playlist.id));
                    }
                });
            });

            paint_artwork(
                ui,
                ctx.images,
                art_url.as_deref(),
                Vec2::splat(184.0),
                12.0,
                ctx.pal,
            );
        });
    });

    ui.space(16.0);

    if let Some(ref desc) = playlist.description {
        if !desc.trim().is_empty() {
            static_text(
                ui,
                desc,
                style_body().wrap(hero_w),
                ctx.pal.text_secondary,
            );
            ui.space(12.0);
        }
    }

    if state.loading {
        ui.spinner();
    }

    for (i, tr) in playable_tracks.iter().enumerate() {
        show_compact_track_row(
            ui,
            Some(i),
            tr,
            ctx,
            Some(playable_tracks.clone()),
            actions,
        );
        hairline_divider(ui, ctx.pal);
    }

    if playable_tracks.is_empty() && !state.loading {
        static_text(
            ui,
            ctx.i18n.t("Плейлист пуст", "Playlist is empty"),
            style_body(),
            ctx.pal.text_muted,
        );
    }
}
