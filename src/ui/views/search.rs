use crate::api::endpoints::{SearchCategory, SearchDurationFilter, SearchTimeFilter};
use crate::models::{SearchResultItem, Track};
use crate::ui::actions::AppAction;
use crate::ui::components::{
    SharedUiContext, action_button, clickable_text, show_square_playlist_card,
    show_stream_track_card, show_user_card, static_text,
};
use crate::ui::theme::{
    SC_ORANGE, SC_ORANGE_HOVER, SoundCloudPalette, hairline_divider, style_body, style_body_bold,
    style_display, style_small, style_small_bold,
};
use rust_glass::prelude::*;

pub struct SearchState {
    pub query: String,
    pub category: SearchCategory,
    pub time_filter: SearchTimeFilter,
    pub duration_filter: SearchDurationFilter,
    pub loading: bool,
    pub error: Option<String>,
    pub results: Vec<SearchResultItem>,
    pub next_href: Option<String>,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            query: String::new(),
            category: SearchCategory::Everything,
            time_filter: SearchTimeFilter::Any,
            duration_filter: SearchDurationFilter::Any,
            loading: false,
            error: None,
            results: Vec::new(),
            next_href: None,
        }
    }
}

pub fn show_search_view(
    ui: &mut Ui,
    state: &mut SearchState,
    history: &[String],
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let title = if state.query.is_empty() {
        ctx.i18n.t("Поиск", "Search").to_string()
    } else {
        format!(
            "{} «{}»",
            ctx.i18n.t("Результаты по запросу", "Results for"),
            state.query
        )
    };
    static_text(ui, &title, style_display(), ctx.pal.text_primary);
    ui.space(10.0);
    hairline_divider(ui, ctx.pal);
    ui.space(16.0);

    if state.query.is_empty() && !history.is_empty() {
        static_text(
            ui,
            ctx.i18n.t("Недавние запросы", "Recent searches"),
            style_body_bold(),
            ctx.pal.text_secondary,
        );
        ui.space(8.0);
        ui.horizontal(|ui| {
            ui.spacing = 14.0;
            for q in history {
                if clickable_text(
                    ui,
                    q,
                    style_body(),
                    ctx.pal.text_primary,
                    Some(SC_ORANGE),
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::SubmitSearch {
                        query: q.clone(),
                        category: state.category,
                        time: state.time_filter,
                        duration: state.duration_filter,
                    });
                }
            }
        });
        ui.space(18.0);
    }

    let total_w = ui.available_width();
    let side_w = 192.0;
    let res_w = (total_w - side_w - 24.0).max(320.0);

    ui.columns_top(&[side_w, res_w], 24.0, |ui, col| {
        if col == 0 {
            // Left filter sidebar (flush at top!)
            ui.spacing = 4.0;

            let cats = [
                (SearchCategory::Everything, ctx.i18n.t("Всё", "Everything")),
                (SearchCategory::Tracks, ctx.i18n.t("Треки", "Tracks")),
                (SearchCategory::People, ctx.i18n.t("Исполнители", "People")),
                (SearchCategory::Playlists, ctx.i18n.t("Плейлисты", "Playlists")),
                (SearchCategory::Albums, ctx.i18n.t("Альбомы", "Albums")),
            ];
            for (cat, label) in cats {
                let active = state.category == cat;
                if sidebar_nav_item(ui, label, active, ctx.pal) && !active {
                    state.category = cat;
                    if !state.query.is_empty() {
                        actions.push(AppAction::SubmitSearch {
                            query: state.query.clone(),
                            category: state.category,
                            time: state.time_filter,
                            duration: state.duration_filter,
                        });
                    }
                }
            }

            ui.space(12.0);
            hairline_divider(ui, ctx.pal);
            ui.space(10.0);

            static_text(
                ui,
                ctx.i18n.t("Дата добавления", "Added"),
                style_small_bold(),
                ctx.pal.text_muted,
            );
            ui.space(4.0);
            let times = [
                (SearchTimeFilter::Any, ctx.i18n.t("Любое время", "Any time")),
                (SearchTimeFilter::LastHour, ctx.i18n.t("За час", "Past hour")),
                (SearchTimeFilter::LastDay, ctx.i18n.t("За день", "Past day")),
                (SearchTimeFilter::LastWeek, ctx.i18n.t("За неделю", "Past week")),
                (SearchTimeFilter::LastMonth, ctx.i18n.t("За месяц", "Past month")),
                (SearchTimeFilter::LastYear, ctx.i18n.t("За год", "Past year")),
            ];
            for (tf, label) in times {
                let active = state.time_filter == tf;
                if sidebar_filter_item(ui, label, active, ctx.pal) && !active {
                    state.time_filter = tf;
                    if !state.query.is_empty() {
                        actions.push(AppAction::SubmitSearch {
                            query: state.query.clone(),
                            category: state.category,
                            time: state.time_filter,
                            duration: state.duration_filter,
                        });
                    }
                }
            }

            ui.space(12.0);
            static_text(
                ui,
                ctx.i18n.t("Длительность", "Length"),
                style_small_bold(),
                ctx.pal.text_muted,
            );
            ui.space(4.0);
            let durs = [
                (SearchDurationFilter::Any, ctx.i18n.t("Любая", "Any length")),
                (SearchDurationFilter::Short, ctx.i18n.t("До 2 мин", "Under 2 min")),
                (
                    SearchDurationFilter::Medium,
                    ctx.i18n.t("От 2 до 10 мин", "2 to 10 min"),
                ),
                (
                    SearchDurationFilter::Long,
                    ctx.i18n.t("От 10 до 30 мин", "10 to 30 min"),
                ),
                (SearchDurationFilter::Epic, ctx.i18n.t("Более 30 мин", "Over 30 min")),
            ];
            for (df, label) in durs {
                let active = state.duration_filter == df;
                if sidebar_filter_item(ui, label, active, ctx.pal) && !active {
                    state.duration_filter = df;
                    if !state.query.is_empty() {
                        actions.push(AppAction::SubmitSearch {
                            query: state.query.clone(),
                            category: state.category,
                            time: state.time_filter,
                            duration: state.duration_filter,
                        });
                    }
                }
            }
        } else {
            // Results column (flush at top!)
            if state.loading && state.results.is_empty() {
                ui.space(48.0);
                ui.horizontal_centered(|ui| {
                    ui.spinner();
                });
                return;
            }

            if let Some(ref err) = state.error {
                static_text(ui, err, style_body().wrap(res_w), SC_ORANGE);
                ui.space(10.0);
            }

            let all_tracks: Vec<Track> = state
                .results
                .iter()
                .filter_map(|r| match r {
                    SearchResultItem::Track(t) => Some(t.clone()),
                    _ => None,
                })
                .collect();

            if state.category == SearchCategory::People {
                let users: Vec<_> = state
                    .results
                    .iter()
                    .filter_map(|it| match it {
                        SearchResultItem::User(u) => Some(u),
                        _ => None,
                    })
                    .collect();
                let cols = ((res_w / 190.0) as usize).clamp(2, 5);
                for chunk in users.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing = 18.0;
                        for u in chunk {
                            show_user_card(ui, u, ctx, actions);
                        }
                    });
                    ui.space(16.0);
                }
            } else if matches!(
                state.category,
                SearchCategory::Playlists | SearchCategory::Albums
            ) {
                let pls: Vec<_> = state
                    .results
                    .iter()
                    .filter_map(|it| match it {
                        SearchResultItem::Playlist(p) => Some(p),
                        _ => None,
                    })
                    .collect();
                let cols = ((res_w / 190.0) as usize).clamp(2, 5);
                for chunk in pls.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing = 18.0;
                        for p in chunk {
                            show_square_playlist_card(ui, p, ctx, actions);
                        }
                    });
                    ui.space(18.0);
                }
            } else {
                for item in &state.results {
                    match item {
                        SearchResultItem::Track(t) => {
                            show_stream_track_card(
                                ui,
                                t,
                                None,
                                &[],
                                ctx,
                                Some(all_tracks.clone()),
                                actions,
                            );
                            ui.space(14.0);
                        }
                        SearchResultItem::User(u) => {
                            show_user_card(ui, u, ctx, actions);
                            ui.space(14.0);
                        }
                        SearchResultItem::Playlist(p) => {
                            show_square_playlist_card(ui, p, ctx, actions);
                            ui.space(14.0);
                            hairline_divider(ui, ctx.pal);
                            ui.space(14.0);
                        }
                    }
                }
            }

            if state.next_href.is_some() {
                ui.space(8.0);
                ui.horizontal_centered(|ui| {
                    if state.loading {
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
                        actions.push(AppAction::LoadMoreSearch);
                    }
                });
            }
        }
    });
}

fn sidebar_nav_item(ui: &mut Ui, label: &str, active: bool, pal: &SoundCloudPalette) -> bool {
    let r = ui.allocate_response(vec2(186.0, 34.0), Sense::Click);
    if r.hovered {
        ui.ctx.set_cursor_pointer();
    }
    let hov = ui
        .ctx
        .animate_bool(r.id.with("snav_hov"), r.hovered && !active, Tuning::SNAP);
    let act_t = ui
        .ctx
        .animate_bool(r.id.with("snav_act"), active, Tuning::SMOOTH);
    let style = if active {
        style_body_bold()
    } else {
        style_body()
    };
    let fg = if active {
        pal.text_primary
    } else {
        pal.text_secondary.lerp(pal.text_primary, hov)
    };
    let layout = ui.layout_text(label, &style);
    let mut p = ui.painter();
    if act_t > 0.02 {
        p.fill(r.rect, Corner::Capsule, SC_ORANGE.alpha(0.15 * act_t));
        p.stroke(r.rect, Corner::Capsule, 1.0, SC_ORANGE.alpha(0.35 * act_t));
    } else if hov > 0.02 {
        p.fill(r.rect, Corner::Capsule, pal.surface_hover.fade(0.65 * hov));
    }
    p.text(
        vec2(r.rect.min.x + 14.0, r.rect.center().y - layout.size.y * 0.5),
        &layout,
        fg,
    );
    r.clicked
}

fn sidebar_filter_item(ui: &mut Ui, label: &str, active: bool, pal: &SoundCloudPalette) -> bool {
    clickable_text(
        ui,
        label,
        if active {
            style_small_bold()
        } else {
            style_small()
        },
        if active {
            SC_ORANGE
        } else {
            pal.text_secondary
        },
        Some(if active {
            SC_ORANGE_HOVER
        } else {
            pal.text_primary
        }),
        false,
    )
    .clicked
}
