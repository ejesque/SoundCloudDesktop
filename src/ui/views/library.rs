use crate::assets::Icon as AppIcon;
use crate::models::{Playlist, Track, User};
use crate::ui::actions::{AppAction, LibraryTab, Route};
use crate::ui::components::{
    SharedUiContext, action_button, clickable_text, show_compact_track_row, show_glass_tab_bar,
    show_horizontal_carousel, show_square_playlist_card, show_square_track_card,
    show_stream_track_card, show_user_card, static_text, text_field,
};
use crate::ui::theme::{
    SC_ORANGE, glass_card_material, hairline_divider, style_body, style_body_bold, style_display,
    style_heading, style_small,
};
use rust_glass::prelude::*;
use std::collections::HashSet;

#[derive(Default)]
pub struct LibraryState {
    pub loading: bool,
    pub error: Option<String>,
    pub filter_text: String,
    pub likes: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub liked_playlists: Vec<Playlist>,
    pub stations: Vec<Playlist>,
    pub following: Vec<User>,
    pub history: Vec<Track>,
    pub new_playlist_title: String,
    pub new_playlist_public: bool,
    pub show_create_playlist: bool,
}

pub fn show_library_view(
    ui: &mut Ui,
    active_tab: LibraryTab,
    state: &mut LibraryState,
    body_opacity: f32,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let w = ui.available_width();
    let hdr = ui.allocate(vec2(w, 40.0));
    ui.row_in_rect("lib_hdr", hdr, |ui| {
        ui.spacing = 12.0;
        static_text(
            ui,
            ctx.i18n.t("Медиатека", "Library"),
            style_display(),
            ctx.pal.text_primary,
        );
        ui.spacer();
        text_field(
            ui,
            &mut state.filter_text,
            ctx.i18n.t("Фильтр", "Filter"),
            200.0,
            false,
            ctx.i18n,
            ctx.any_text_focused,
        );
        if ctx.is_authenticated
            && action_button(
                ui,
                ctx.assets,
                ctx.i18n.t("Новый плейлист", "New playlist"),
                Some(AppIcon::Plus),
                true,
                false,
                true,
                ctx.pal,
            )
            .clicked
        {
            state.show_create_playlist = !state.show_create_playlist;
        }
    });

    ui.space(12.0);

    // Animated Liquid Glass sliding-pill Library sub-tabs
    let tab_defs = [
        (LibraryTab::Overview, ctx.i18n.t("Обзор", "Overview")),
        (LibraryTab::Likes, ctx.i18n.t("Лайки", "Likes")),
        (LibraryTab::Playlists, ctx.i18n.t("Плейлисты", "Playlists")),
        (LibraryTab::Albums, ctx.i18n.t("Альбомы", "Albums")),
        (LibraryTab::Stations, ctx.i18n.t("Станции", "Stations")),
        (LibraryTab::Following, ctx.i18n.t("Подписки", "Following")),
        (LibraryTab::History, ctx.i18n.t("История", "History")),
    ];
    let tab_items: Vec<(Option<AppIcon>, &str)> =
        tab_defs.iter().map(|(_, lbl)| (None, *lbl)).collect();
    let active_idx = tab_defs.iter().position(|(t, _)| *t == active_tab);

    let tab_r = ui.allocate(vec2(w, 36.0));
    ui.row_in_rect("lib_tabs", tab_r, |ui| {
        ui.spacing = 12.0;
        if let Some(clicked_idx) = show_glass_tab_bar(
            ui,
            ctx.assets,
            "library_sub_tabs",
            &tab_items,
            active_idx,
            ctx.pal,
        ) {
            let target = tab_defs[clicked_idx].0;
            if target != active_tab {
                actions.push(AppAction::Navigate(Route::Library(target)));
            }
        }
        ui.spacer();
        if action_button(
            ui,
            ctx.assets,
            ctx.i18n.t("Обновить", "Refresh"),
            Some(AppIcon::RefreshCw),
            false,
            false,
            !state.loading,
            ctx.pal,
        )
        .clicked
        {
            actions.push(AppAction::RefreshLibrary);
        }
    });

    ui.space(10.0);
    hairline_divider(ui, ctx.pal);
    ui.space(18.0);

    if !ctx.is_authenticated {
        ui.vertical(w.min(640.0), |ui| {
            ui.glass_panel(glass_card_material(ctx.pal.is_dark), |ui| {
                ui.spacing = 12.0;
                static_text(
                    ui,
                    ctx.i18n.t(
                        "Ваши лайки, плейлисты, станции и история прослушиваний",
                        "Your likes, playlists, stations, and listening history",
                    ),
                    style_heading(),
                    ctx.pal.text_primary,
                );
                if action_button(
                    ui,
                    ctx.assets,
                    ctx.i18n.t("Войти через браузер", "Sign in with browser"),
                    Some(AppIcon::User),
                    true,
                    false,
                    true,
                    ctx.pal,
                )
                .clicked
                {
                    actions.push(AppAction::Navigate(Route::Settings));
                    actions.push(AppAction::StartBrowserSignIn);
                }
            });
        });
        return;
    }

    if state.show_create_playlist {
        ui.glass_panel(glass_card_material(ctx.pal.is_dark), |ui| {
            ui.horizontal(|ui| {
                ui.spacing = 12.0;
                static_text(
                    ui,
                    ctx.i18n.t("Новый плейлист", "New playlist"),
                    style_body_bold(),
                    ctx.pal.text_primary,
                );
                text_field(
                    ui,
                    &mut state.new_playlist_title,
                    ctx.i18n.t("Название плейлиста", "Playlist title"),
                    260.0,
                    false,
                    ctx.i18n,
                    ctx.any_text_focused,
                );
                ui.add(
                    Toggle::new(&mut state.new_playlist_public)
                        .label(ctx.i18n.t("Публичный", "Public"))
                        .tint(SC_ORANGE)
                        .scale(0.84),
                );
                if action_button(
                    ui,
                    ctx.assets,
                    ctx.i18n.t("Создать", "Create"),
                    Some(AppIcon::Check),
                    true,
                    false,
                    !state.new_playlist_title.trim().is_empty(),
                    ctx.pal,
                )
                .clicked
                {
                    let title = state.new_playlist_title.trim().to_string();
                    if !title.is_empty() {
                        actions.push(AppAction::CreatePlaylist {
                            title,
                            is_public: state.new_playlist_public,
                            initial_track: None,
                        });
                        state.new_playlist_title.clear();
                        state.show_create_playlist = false;
                    }
                }
            });
        });
        ui.space(16.0);
    }

    if state.loading && state.likes.is_empty() && state.playlists.is_empty() {
        ui.space(48.0);
        ui.horizontal_centered(|ui| {
            ui.spinner();
        });
        return;
    }

    let filter = state.filter_text.trim().to_lowercase();
    let prev_opacity = ui.opacity;
    ui.opacity *= body_opacity;

    match active_tab {
        LibraryTab::Overview => {
            if !state.history.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Недавно прослушано", "Recently played"),
                    style_heading(),
                    ctx.pal.text_primary,
                );
                ui.space(10.0);
                let hist = state.history.clone();
                let pal = *ctx.pal;
                show_horizontal_carousel(ui, "lib_recent", 238.0, &pal, |ui| {
                    for tr in state.history.iter().take(20) {
                        show_square_track_card(ui, tr, ctx, Some(hist.clone()), actions);
                    }
                });
                ui.space(22.0);
            }

            if !state.likes.is_empty() {
                let lh = ui.allocate(vec2(w, 28.0));
                ui.row_in_rect("lib_ov_likes_h", lh, |ui| {
                    static_text(
                        ui,
                        ctx.i18n.t("Лайки", "Likes"),
                        style_heading(),
                        ctx.pal.text_primary,
                    );
                    ui.spacer();
                    if clickable_text(
                        ui,
                        ctx.i18n.t("Показать все", "View all"),
                        style_small(),
                        SC_ORANGE,
                        None,
                        true,
                    )
                    .clicked
                    {
                        actions.push(AppAction::Navigate(Route::Library(LibraryTab::Likes)));
                    }
                });
                ui.space(10.0);
                let likes_q = state.likes.clone();
                let pal = *ctx.pal;
                show_horizontal_carousel(ui, "lib_likes_row", 238.0, &pal, |ui| {
                    for tr in state.likes.iter().take(20) {
                        show_square_track_card(ui, tr, ctx, Some(likes_q.clone()), actions);
                    }
                });
                ui.space(22.0);
            }

            if !state.playlists.is_empty() || !state.liked_playlists.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Плейлисты", "Playlists"),
                    style_heading(),
                    ctx.pal.text_primary,
                );
                ui.space(10.0);
                let pal = *ctx.pal;
                show_horizontal_carousel(ui, "lib_pl_row", 238.0, &pal, |ui| {
                    for pl in state
                        .playlists
                        .iter()
                        .chain(state.liked_playlists.iter())
                        .take(20)
                    {
                        show_square_playlist_card(ui, pl, ctx, actions);
                    }
                });
                ui.space(22.0);
            }

            if !state.stations.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Станции", "Stations"),
                    style_heading(),
                    ctx.pal.text_primary,
                );
                ui.space(10.0);
                let pal = *ctx.pal;
                show_horizontal_carousel(ui, "lib_st_row", 238.0, &pal, |ui| {
                    for st in state.stations.iter().take(20) {
                        show_square_playlist_card(ui, st, ctx, actions);
                    }
                });
            }
        }
        LibraryTab::Likes => {
            let filtered: Vec<Track> = state
                .likes
                .iter()
                .filter(|t| {
                    filter.is_empty()
                        || t.title.to_lowercase().contains(&filter)
                        || t.artist_name().to_lowercase().contains(&filter)
                })
                .cloned()
                .collect();
            for tr in &filtered {
                show_stream_track_card(ui, tr, None, &[], ctx, Some(filtered.clone()), actions);
                ui.space(14.0);
            }
            if filtered.is_empty() {
                static_text(
                    ui,
                    ctx.i18n
                        .t("Пока нет понравившихся треков", "No liked tracks yet"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            }
        }
        LibraryTab::Playlists => {
            let mut seen = HashSet::new();
            let all_pls: Vec<&Playlist> = state
                .playlists
                .iter()
                .chain(state.liked_playlists.iter())
                .filter(|p| !p.is_album.unwrap_or(false))
                .filter(|p| seen.insert(p.id))
                .filter(|p| {
                    filter.is_empty() || p.display_title().to_lowercase().contains(&filter)
                })
                .collect();
            show_playlist_grid(ui, &all_pls, ctx, actions);
            if all_pls.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Нет плейлистов", "No playlists yet"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            }
        }
        LibraryTab::Albums => {
            let mut seen = HashSet::new();
            let albums: Vec<&Playlist> = state
                .playlists
                .iter()
                .chain(state.liked_playlists.iter())
                .filter(|p| p.is_album.unwrap_or(false))
                .filter(|p| seen.insert(p.id))
                .filter(|p| {
                    filter.is_empty() || p.display_title().to_lowercase().contains(&filter)
                })
                .collect();
            if albums.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Нет сохранённых альбомов", "No saved albums"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            } else {
                show_playlist_grid(ui, &albums, ctx, actions);
            }
        }
        LibraryTab::Stations => {
            let stations: Vec<&Playlist> = state
                .stations
                .iter()
                .filter(|p| {
                    filter.is_empty() || p.display_title().to_lowercase().contains(&filter)
                })
                .collect();
            if stations.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Нет сохранённых станций", "No saved stations"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            } else {
                show_playlist_grid(ui, &stations, ctx, actions);
            }
        }
        LibraryTab::Following => {
            let users: Vec<&User> = state
                .following
                .iter()
                .filter(|u| {
                    filter.is_empty() || u.display_name().to_lowercase().contains(&filter)
                })
                .collect();
            let cols = ((ui.available_width() / 190.0) as usize).clamp(2, 6);
            for chunk in users.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing = 18.0;
                    for u in chunk {
                        show_user_card(ui, u, ctx, actions);
                    }
                });
                ui.space(16.0);
            }
            if users.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Нет подписок", "Not following anyone yet"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            }
        }
        LibraryTab::History => {
            let filtered: Vec<Track> = state
                .history
                .iter()
                .filter(|t| {
                    filter.is_empty()
                        || t.title.to_lowercase().contains(&filter)
                        || t.artist_name().to_lowercase().contains(&filter)
                })
                .cloned()
                .collect();
            for (i, tr) in filtered.iter().enumerate() {
                show_compact_track_row(ui, Some(i), tr, ctx, Some(filtered.clone()), actions);
                hairline_divider(ui, ctx.pal);
            }
            if filtered.is_empty() {
                static_text(
                    ui,
                    ctx.i18n
                        .t("История прослушиваний пуста", "No listening history yet"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            }
        }
    }

    ui.opacity = prev_opacity;
}

fn show_playlist_grid(
    ui: &mut Ui,
    items: &[&Playlist],
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let cols = ((ui.available_width() / 190.0) as usize).clamp(2, 6);
    for chunk in items.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing = 18.0;
            for pl in chunk {
                show_square_playlist_card(ui, pl, ctx, actions);
            }
        });
        ui.space(18.0);
    }
}
