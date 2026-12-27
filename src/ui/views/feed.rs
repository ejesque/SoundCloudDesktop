use crate::assets::Icon as AppIcon;
use crate::models::{StreamItem, Track};
use crate::ui::actions::{AppAction, Route};
use crate::ui::components::{
    SharedUiContext, action_button, show_square_playlist_card, show_stream_track_card, static_text,
};
use crate::ui::theme::{
    SC_ORANGE, glass_card_material, hairline_divider, style_body, style_display, style_heading,
    style_small,
};
use rust_glass::prelude::*;

#[derive(Default)]
pub struct FeedState {
    pub loading: bool,
    pub error: Option<String>,
    pub items: Vec<StreamItem>,
    pub next_href: Option<String>,
}

pub fn show_feed_view(
    ui: &mut Ui,
    state: &FeedState,
    include_reposts: &mut bool,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let w = ui.available_width();
    let hdr = ui.allocate(vec2(w, 40.0));
    ui.row_in_rect("feed_hdr", hdr, |ui| {
        ui.spacing = 14.0;
        static_text(
            ui,
            ctx.i18n.t("Лента подписок", "Following feed"),
            style_display(),
            ctx.pal.text_primary,
        );
        ui.spacer();
        ui.add(
            Toggle::new(include_reposts)
                .label(ctx.i18n.t("Показывать репосты", "Include reposts"))
                .tint(SC_ORANGE)
                .scale(0.84),
        );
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
            actions.push(AppAction::RefreshFeed);
        }
    });

    ui.space(10.0);
    hairline_divider(ui, ctx.pal);
    ui.space(18.0);

    if !ctx.is_authenticated {
        ui.vertical(w.min(640.0), |ui| {
            ui.glass_panel(glass_card_material(ctx.pal.is_dark), |ui| {
                ui.spacing = 10.0;
                static_text(
                    ui,
                    ctx.i18n.t(
                        "Свежие релизы от артистов, на которых вы подписаны",
                        "Hear new releases from artists you follow",
                    ),
                    style_heading(),
                    ctx.pal.text_primary,
                );
                static_text(
                    ui,
                    ctx.i18n.t(
                        "Войдите в аккаунт SoundCloud через браузер, чтобы открыть ленту и воспроизведение треков Go+.",
                        "Sign in to your SoundCloud account via browser to unlock your feed and Go+ track playback.",
                    ),
                    style_body().wrap((w.min(640.0) - 44.0).max(220.0)),
                    ctx.pal.text_secondary,
                );
                ui.space(4.0);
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

    if state.loading && state.items.is_empty() {
        ui.space(48.0);
        ui.horizontal_centered(|ui| {
            ui.spinner();
        });
        return;
    }

    if let Some(ref err) = state.error {
        static_text(ui, err, style_small().wrap(w), SC_ORANGE);
        ui.space(12.0);
    }

    let feed_tracks: Vec<Track> = state
        .items
        .iter()
        .filter(|it| *include_reposts || !it.is_repost())
        .filter_map(|it| it.track.clone())
        .collect();

    for item in &state.items {
        if !*include_reposts && item.is_repost() {
            continue;
        }
        let reposter = if item.is_repost() {
            item.user.as_ref()
        } else {
            None
        };
        if let Some(ref track) = item.track {
            show_stream_track_card(
                ui,
                track,
                reposter,
                &[],
                ctx,
                Some(feed_tracks.clone()),
                actions,
            );
            ui.space(14.0);
        } else if let Some(ref pl) = item.playlist {
            show_square_playlist_card(ui, pl, ctx, actions);
            ui.space(14.0);
            hairline_divider(ui, ctx.pal);
            ui.space(14.0);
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
                actions.push(AppAction::LoadMoreFeed);
            }
        });
    }
}
