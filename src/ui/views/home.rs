use crate::assets::Icon as AppIcon;
use crate::models::{HomeCardItem, MixedSelection, Track, User};
use crate::ui::actions::{AppAction, LibraryTab, Route};
use crate::ui::components::{
    SharedUiContext, action_button, clickable_text, paint_artwork, show_compact_track_row,
    show_home_card_item, show_horizontal_carousel, show_square_track_card, static_text,
};
use crate::ui::theme::{
    SC_ORANGE, SC_ORANGE_HOVER, glass_card_material, hairline_divider, style_body,
    style_body_bold, style_heading, style_small, style_small_bold,
};
use rust_glass::prelude::*;
use std::collections::HashSet;

/// Returns `true` if a `/mixed-selections` shelf represents "Recently Played", so we can
/// suppress duplicates when our dedicated Recently Played shelf is already shown on Home.
pub(crate) fn is_recently_played_shelf(sel: &MixedSelection) -> bool {
    let title_low = sel.title.trim().to_lowercase();
    if title_low == "recently played" || title_low == "недавно прослушано" {
        return true;
    }
    if sel
        .urn
        .as_deref()
        .map(|u| {
            let low = u.to_ascii_lowercase();
            low.contains("recently-played") || low.contains("recently_played")
        })
        .unwrap_or(false)
    {
        return true;
    }
    if sel
        .id
        .as_deref()
        .map(|id| {
            let low = id.to_ascii_lowercase();
            low.contains("recently-played") || low.contains("recently_played")
        })
        .unwrap_or(false)
    {
        return true;
    }
    false
}

/// Deduplicates `HomeCardItem` entries while preserving original order using `item.dedup_key()`.
pub(crate) fn dedup_home_items(items: Vec<HomeCardItem>) -> Vec<HomeCardItem> {
    let mut seen = HashSet::with_capacity(items.len());
    items
        .into_iter()
        .filter(|it| seen.insert(it.dedup_key()))
        .collect()
}

#[derive(Default)]
pub struct HomeState {
    pub loading: bool,
    pub error: Option<String>,
    /// Official SoundCloud Home "Recently Played" (contexts + tracks merged newest-first)
    pub recently_played: Vec<HomeCardItem>,
    /// Official SoundCloud Home rows from `/mixed-selections` (including "More of what you like", "Made for you", etc.)
    pub mixed_selections: Vec<MixedSelection>,
    /// Official SoundCloud "Artists you should follow" right sidebar
    pub suggested_users: Vec<User>,
}

/// Faithful SoundCloud Home view: renders Recently Played contexts & tracks,
/// ALL `/mixed-selections` shelves via `sel.parse_items()` (including `system-playlist`s like
/// "More of what you like" and "Made for you"), and the right-hand SoundCloud sidebar.
pub fn show_home_view(
    ui: &mut Ui,
    state: &HomeState,
    recent_history: &[Track],
    recent_likes: &[Track],
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    if state.loading
        && state.mixed_selections.is_empty()
        && state.recently_played.is_empty()
        && recent_history.is_empty()
    {
        ui.space(72.0);
        ui.horizontal_centered(|ui| {
            ui.spinner();
            ui.space(8.0);
            static_text(
                ui,
                ctx.i18n.t("Загрузка SoundCloud...", "Loading SoundCloud..."),
                style_body(),
                ctx.pal.text_secondary,
            );
        });
        return;
    }

    if let Some(ref err) = state.error {
        if state.mixed_selections.is_empty() && state.recently_played.is_empty() {
            let err_card_w = ui.available_width().min(620.0);
            ui.vertical(err_card_w, |ui| {
                ui.glass_panel(glass_card_material(ctx.pal.is_dark), |ui| {
                    ui.spacing = 8.0;
                    static_text(
                        ui,
                        ctx.i18n
                            .t("Нет соединения с SoundCloud", "Unable to reach SoundCloud"),
                        style_heading(),
                        ctx.pal.text_primary,
                    );
                    static_text(
                        ui,
                        err,
                        style_small().wrap((err_card_w - 44.0).max(200.0)),
                        ctx.pal.text_secondary,
                    );
                    ui.space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing = 12.0;
                        if action_button(
                            ui,
                            ctx.assets,
                            ctx.i18n.t(
                                "Открыть настройки VPN и аккаунта",
                                "Open VPN and account settings",
                            ),
                            Some(AppIcon::Settings),
                            true,
                            false,
                            true,
                            ctx.pal,
                        )
                        .clicked
                        {
                            actions.push(AppAction::Navigate(Route::Settings));
                        }
                        if action_button(
                            ui,
                            ctx.assets,
                            ctx.i18n.t("Повторить", "Retry"),
                            Some(AppIcon::RefreshCw),
                            false,
                            false,
                            true,
                            ctx.pal,
                        )
                        .clicked
                        {
                            actions.push(AppAction::RefreshHome);
                        }
                    });
                });
            });
            return;
        }
    }

    let has_sidebar = ctx.is_authenticated
        && (!state.suggested_users.is_empty()
            || !recent_likes.is_empty()
            || !recent_history.is_empty());

    let total_w = ui.available_width();
    let sidebar_w = if has_sidebar && total_w > 940.0 {
        304.0
    } else {
        0.0
    };
    let main_w = if sidebar_w > 0.0 {
        (total_w - sidebar_w - 28.0).max(480.0)
    } else {
        total_w
    };

    let render_main = |ui: &mut Ui, ctx: &mut SharedUiContext<'_>, actions: &mut Vec<AppAction>| {
        ui.spacing = 0.0;

        // 1. Recently Played shelf (rich contexts + tracks from `get_recently_played_home()`)
        let has_recent_shelf = !state.recently_played.is_empty() || !recent_history.is_empty();
        if has_recent_shelf {
            let hdr_r = ui.allocate(vec2(main_w, 30.0));
            ui.row_in_rect("home_recent_hdr", hdr_r, |ui| {
                static_text(
                    ui,
                    ctx.i18n.t("Недавно прослушано", "Recently Played"),
                    style_heading(),
                    ctx.pal.text_primary,
                );
                ui.spacer();
                if clickable_text(
                    ui,
                    ctx.i18n.t("Показать все", "View all"),
                    style_small(),
                    ctx.pal.text_secondary,
                    Some(SC_ORANGE),
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::Navigate(Route::Library(LibraryTab::History)));
                }
            });
            ui.space(12.0);

            if !state.recently_played.is_empty() {
                let deduped_recent = dedup_home_items(state.recently_played.clone());
                let recent_tracks: Vec<Track> = deduped_recent
                    .iter()
                    .filter_map(|it| match it {
                        HomeCardItem::Track(t) => Some(t.clone()),
                        _ => None,
                    })
                    .collect();
                let ctx_q = if recent_tracks.is_empty() {
                    None
                } else {
                    Some(recent_tracks)
                };
                let pal = *ctx.pal;
                show_horizontal_carousel(ui, "home_recent_played", 238.0, &pal, |ui| {
                    for item in deduped_recent.iter().take(20) {
                        show_home_card_item(ui, item, ctx, ctx_q.clone(), actions);
                    }
                });
            } else {
                let hist_q = recent_history.to_vec();
                let pal = *ctx.pal;
                show_horizontal_carousel(ui, "home_recent_played", 238.0, &pal, |ui| {
                    for tr in recent_history.iter().take(20) {
                        show_square_track_card(ui, tr, ctx, Some(hist_q.clone()), actions);
                    }
                });
            }

            ui.space(22.0);
            hairline_divider(ui, ctx.pal);
            ui.space(20.0);
        }

        // 2. Official SoundCloud `/mixed-selections` shelves via `sel.parse_items()`
        let mut rendered_shelves = 0usize;
        for (idx, sel) in state.mixed_selections.iter().enumerate() {
            if has_recent_shelf && is_recently_played_shelf(sel) {
                continue;
            }
            let parsed_items = dedup_home_items(sel.parse_items());
            if parsed_items.is_empty() {
                continue;
            }
            let shelf_tracks: Vec<Track> = parsed_items
                .iter()
                .filter_map(|it| match it {
                    HomeCardItem::Track(t) => Some(t.clone()),
                    _ => None,
                })
                .collect();
            let shelf_q = if shelf_tracks.is_empty() {
                None
            } else {
                Some(shelf_tracks)
            };

            let hdr_r = ui.allocate(vec2(main_w, 28.0));
            ui.row_in_rect(ui.make_id(("sc_mixed_hdr", idx)), hdr_r, |ui| {
                static_text(ui, &sel.title, style_heading(), ctx.pal.text_primary);
                ui.spacer();
                if rendered_shelves == 0 {
                    if clickable_text(
                        ui,
                        ctx.i18n.t("Обновить", "Refresh"),
                        style_small(),
                        ctx.pal.text_secondary,
                        Some(SC_ORANGE),
                        true,
                    )
                    .clicked
                    {
                        actions.push(AppAction::RefreshHome);
                    }
                }
            });
            rendered_shelves += 1;
            if let Some(ref desc) = sel.description {
                if !desc.trim().is_empty() {
                    ui.space(3.0);
                    static_text(
                        ui,
                        desc,
                        style_small().wrap(main_w),
                        ctx.pal.text_secondary,
                    );
                }
            }
            ui.space(12.0);

            let pal = *ctx.pal;
            let shelf_key = sel.shelf_key();
            show_horizontal_carousel(ui, ("sc_mixed_sel", idx, shelf_key), 238.0, &pal, |ui| {
                for item in &parsed_items {
                    show_home_card_item(ui, item, ctx, shelf_q.clone(), actions);
                }
            });

            ui.space(22.0);
            hairline_divider(ui, ctx.pal);
            ui.space(20.0);
        }
    };

    if sidebar_w > 0.0 {
        ui.columns_top(&[main_w, sidebar_w], 28.0, |ui, col| {
            if col == 0 {
                render_main(ui, ctx, actions);
            } else {
                // Authentic SoundCloud Right Sidebar: flush at top!
                ui.spacing = 6.0;

                if !state.suggested_users.is_empty() {
                    static_text(
                        ui,
                        ctx.i18n.t(
                            "Артисты, на которых стоит подписаться",
                            "Artists you should follow",
                        ),
                        style_body_bold(),
                        ctx.pal.text_secondary,
                    );
                    hairline_divider(ui, ctx.pal);
                    ui.space(4.0);

                    for u in state.suggested_users.iter().take(4) {
                        let is_f = ctx.following_users.contains(&u.id);
                        let row_r = ui.allocate(vec2(sidebar_w, 46.0));
                        ui.row_in_rect(ui.make_id(("sug_u", u.id)), row_r, |ui| {
                            ui.spacing = 10.0;
                            let av = u.avatar_high_res();
                            let (_, ar) = paint_artwork(
                                ui,
                                ctx.images,
                                av.as_deref(),
                                Vec2::splat(40.0),
                                20.0,
                                ctx.pal,
                            );
                            if ar.clicked {
                                actions.push(AppAction::OpenUser(u.clone()));
                            }
                            if clickable_text(
                                ui,
                                u.display_name(),
                                style_small_bold().truncate(146.0),
                                ctx.pal.text_primary,
                                Some(SC_ORANGE_HOVER),
                                false,
                            )
                            .clicked
                            {
                                actions.push(AppAction::OpenUser(u.clone()));
                            }
                            ui.spacer();
                            let lbl = if is_f {
                                ctx.i18n.t("Подписаны", "Following")
                            } else {
                                ctx.i18n.t("Подписаться", "Follow")
                            };
                            if clickable_text(
                                ui,
                                lbl,
                                style_small_bold(),
                                if is_f { ctx.pal.text_muted } else { SC_ORANGE },
                                Some(SC_ORANGE_HOVER),
                                true,
                            )
                            .clicked
                            {
                                actions.push(AppAction::ToggleFollowUser(u.clone()));
                            }
                        });
                    }
                    ui.space(16.0);
                }

                if !recent_likes.is_empty() {
                    let hdr_r = ui.allocate(vec2(sidebar_w, 24.0));
                    ui.row_in_rect("side_likes_hdr", hdr_r, |ui| {
                        static_text(
                            ui,
                            ctx.i18n.t("Лайки", "Likes"),
                            style_body_bold(),
                            ctx.pal.text_secondary,
                        );
                        ui.spacer();
                        if clickable_text(
                            ui,
                            ctx.i18n.t("Все", "View all"),
                            style_small(),
                            ctx.pal.text_muted,
                            Some(SC_ORANGE),
                            true,
                        )
                        .clicked
                        {
                            actions.push(AppAction::Navigate(Route::Library(LibraryTab::Likes)));
                        }
                    });
                    hairline_divider(ui, ctx.pal);
                    let likes_q = recent_likes.to_vec();
                    for tr in recent_likes.iter().take(4) {
                        show_compact_track_row(ui, None, tr, ctx, Some(likes_q.clone()), actions);
                    }
                    ui.space(16.0);
                }

                if !recent_history.is_empty() {
                    let hdr_r = ui.allocate(vec2(sidebar_w, 24.0));
                    ui.row_in_rect("side_hist_hdr", hdr_r, |ui| {
                        static_text(
                            ui,
                            ctx.i18n.t("История прослушиваний", "Listening history"),
                            style_body_bold(),
                            ctx.pal.text_secondary,
                        );
                        ui.spacer();
                        if clickable_text(
                            ui,
                            ctx.i18n.t("Все", "View all"),
                            style_small(),
                            ctx.pal.text_muted,
                            Some(SC_ORANGE),
                            true,
                        )
                        .clicked
                        {
                            actions.push(AppAction::Navigate(Route::Library(LibraryTab::History)));
                        }
                    });
                    hairline_divider(ui, ctx.pal);
                    let hist_q = recent_history.to_vec();
                    for tr in recent_history.iter().take(4) {
                        show_compact_track_row(ui, None, tr, ctx, Some(hist_q.clone()), actions);
                    }
                }
            }
        });
    } else {
        ui.vertical(main_w, |ui| render_main(ui, ctx, actions));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Playlist;

    #[test]
    fn detects_duplicate_recently_played_shelves_by_title_urn_and_id() {
        let by_title = MixedSelection {
            title: "Recently played".into(),
            ..Default::default()
        };
        assert!(is_recently_played_shelf(&by_title));

        let by_urn = MixedSelection {
            title: "Jump back in".into(),
            urn: Some("soundcloud:selections:recently-played-v2".into()),
            ..Default::default()
        };
        assert!(is_recently_played_shelf(&by_urn));

        let by_id = MixedSelection {
            title: "Custom".into(),
            id: Some("recently-played".into()),
            ..Default::default()
        };
        assert!(is_recently_played_shelf(&by_id));

        let normal = MixedSelection {
            title: "More of what you like".into(),
            urn: Some("soundcloud:selections:more-of-what-you-like".into()),
            ..Default::default()
        };
        assert!(!is_recently_played_shelf(&normal));
    }

    #[test]
    fn deduplicates_shelf_items_preserving_order() {
        let p1 = HomeCardItem::Playlist(Playlist {
            id: 10,
            title: "Mix A".into(),
            ..Default::default()
        });
        let p1_dup = HomeCardItem::Playlist(Playlist {
            id: 10,
            title: "Mix A".into(),
            ..Default::default()
        });
        let t1 = HomeCardItem::Track(Track {
            id: 99,
            title: "Track 99".into(),
            ..Default::default()
        });
        let t1_dup = HomeCardItem::Track(Track {
            id: 99,
            title: "Track 99".into(),
            ..Default::default()
        });
        let deduped = dedup_home_items(vec![p1, p1_dup, t1, t1_dup]);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].dedup_key(), "pl:id:10");
        assert_eq!(deduped[1].dedup_key(), "tr:99");
    }
}
