use crate::assets::Icon as AppIcon;
use crate::i18n::format_count;
use crate::models::{Playlist, StreamItem, Track, User};
use crate::ui::actions::{AppAction, ProfileTab, Route};
use crate::ui::components::{
    SharedUiContext, action_button, paint_artwork, paint_verified_badge, show_glass_tab_bar,
    show_square_playlist_card, show_stream_track_card, static_text,
};
use crate::ui::theme::{
    SC_ORANGE, glass_card_material, hairline_divider, rgba8, style_body, style_body_bold,
    style_display, style_small,
};
use rust_glass::prelude::*;
use std::collections::{HashMap, HashSet};

/// Standard SoundCloud profile banner aspect ratio (1240×260).
const SC_BANNER_ASPECT: f32 = 1240.0 / 260.0;

/// Computes centered aspect-fill UV coordinates so a banner image fills `target_w x target_h`
/// cleanly with zero stretching.
pub(crate) fn aspect_fill_uv(tex_aspect: f32, target_w: f32, target_h: f32) -> Rect {
    let target_aspect = (target_w / target_h.max(1.0)).max(0.01);
    if target_aspect > tex_aspect {
        let v_span = (tex_aspect / target_aspect).clamp(0.05, 1.0);
        let pad = (1.0 - v_span) * 0.5;
        Rect {
            min: vec2(0.0, pad),
            max: vec2(1.0, 1.0 - pad),
        }
    } else {
        let u_span = (target_aspect / tex_aspect).clamp(0.05, 1.0);
        let pad = (1.0 - u_span) * 0.5;
        Rect {
            min: vec2(pad, 0.0),
            max: vec2(1.0 - pad, 1.0),
        }
    }
}

#[derive(Clone, Default)]
pub struct ProfileTabData {
    pub all_items: Vec<StreamItem>,
    pub tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub reposts: Vec<StreamItem>,
}

#[derive(Default)]
pub struct ProfileState {
    pub user_id: u64,
    pub user: Option<User>,
    pub tabs: HashMap<ProfileTab, ProfileTabData>,
    pub loading_tabs: HashSet<ProfileTab>,
}

pub fn show_profile_view(
    ui: &mut Ui,
    active_tab: ProfileTab,
    state: &ProfileState,
    body_opacity: f32,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let Some(user) = state.user.clone() else {
        ui.space(56.0);
        ui.horizontal_centered(|ui| {
            ui.spinner();
        });
        return;
    };

    let is_own_profile = ctx.current_user_id == Some(user.id);
    let is_following = ctx.following_users.contains(&user.id);
    let av_url = user.avatar_high_res();
    let banner_tex = user
        .banner_url()
        .as_deref()
        .and_then(|u| ctx.images.get_or_load(u).map(|t| (t.id, t.loaded_at)));
    let has_banner = banner_tex.is_some();

    let hero_w = ui.available_width().max(400.0);
    let hero_h = 204.0;
    let hero_rect = ui.allocate(vec2(hero_w, hero_h));

    if let Some((banner_id, loaded_at)) = banner_tex {
        let age = ((ui.ctx.time - loaded_at) as f32).clamp(0.0, 0.22);
        let alpha = (age / 0.22).clamp(0.0, 1.0);
        if alpha < 0.999 {
            ui.ctx.request_repaint();
        }
        let uv = aspect_fill_uv(SC_BANNER_ASPECT, hero_rect.width(), hero_rect.height());
        let mut p = ui.painter();
        p.fill(hero_rect, 16.0, ctx.pal.surface_elevated);
        p.image(hero_rect, 16.0, banner_id, uv, Color::WHITE.alpha(alpha));
        p.gradient(
            hero_rect,
            16.0,
            Color::black(0.32),
            Color::black(0.72),
            vec2(0.0, 1.0),
        );
        p.stroke(hero_rect, 16.0, 1.0, Color::white(0.09));
    } else {
        // Refined dark OLED smoked Liquid Glass card (neutral frosted glass in Light mode) —
        // never tinted by avatar dominant color!
        let mut g = Glass::new(
            hero_rect,
            Corner::Radius(16.0),
            glass_card_material(ctx.pal.is_dark),
        );
        ui.ctx
            .prepare_glass(Id::new(("prof_hero_glass", user.id)), &mut g, false);
        let mut p = ui.painter();
        p.glass(&g);
        if ctx.pal.is_dark {
            p.gradient(
                hero_rect,
                16.0,
                Color::white(0.03),
                Color::black(0.18),
                vec2(0.0, 1.0),
            );
        } else {
            p.gradient(
                hero_rect,
                16.0,
                Color::white(0.12),
                Color::black(0.03),
                vec2(0.0, 1.0),
            );
        }
        p.stroke(hero_rect, 16.0, 1.0, ctx.pal.divider);
    }

    let name_color = if has_banner {
        Color::WHITE
    } else {
        ctx.pal.text_primary
    };
    let meta_color = if has_banner {
        rgba8(224, 224, 234, 255)
    } else {
        ctx.pal.text_secondary
    };

    let inner = hero_rect.shrink(24.0);
    ui.in_rect("prof_hero", inner, |ui| {
        ui.horizontal(|ui| {
            ui.spacing = 22.0;
            paint_artwork(
                ui,
                ctx.images,
                av_url.as_deref(),
                Vec2::splat(148.0),
                74.0,
                ctx.pal,
            );

            let info_w = (inner.width() - 180.0).max(200.0);
            ui.vertical(info_w, |ui| {
                ui.spacing = 8.0;
                ui.space(if is_own_profile { 30.0 } else { 12.0 });
                let name_r = ui.allocate(vec2(info_w, 36.0));
                ui.row_in_rect("prof_name_row", name_r, |ui| {
                    ui.spacing = 8.0;
                    static_text(
                        ui,
                        user.display_name(),
                        style_display().truncate(info_w - 80.0),
                        name_color,
                    );
                    if user.is_verified() {
                        let vr = ui.allocate(Vec2::splat(18.0));
                        paint_verified_badge(ui, ctx.assets, vr.center(), 8.0);
                    }
                    if user.is_go_plus() {
                        static_text(ui, user.subscription_label(), style_body_bold(), SC_ORANGE);
                    }
                });

                let mut meta_parts = Vec::new();
                if let Some(ref city) = user.city {
                    if !city.trim().is_empty() {
                        let loc = match user.country_code.as_deref() {
                            Some(cc) if !cc.is_empty() => format!("{city}, {cc}"),
                            _ => city.clone(),
                        };
                        meta_parts.push(loc);
                    }
                }
                meta_parts.push(format!(
                    "{} {}",
                    format_count(user.followers_count.unwrap_or(0)),
                    ctx.i18n.t("подписчиков", "followers")
                ));
                meta_parts.push(format!(
                    "{} {}",
                    format_count(user.track_count.unwrap_or(0)),
                    ctx.i18n.t("треков", "tracks")
                ));
                static_text(ui, &meta_parts.join("  ·  "), style_body(), meta_color);

                if !is_own_profile {
                    ui.space(4.0);
                    if action_button(
                        ui,
                        ctx.assets,
                        if is_following {
                            ctx.i18n.t("Вы подписаны", "Following")
                        } else {
                            ctx.i18n.t("Подписаться", "Follow")
                        },
                        None,
                        !is_following,
                        false,
                        true,
                        ctx.pal,
                    )
                    .clicked
                    {
                        actions.push(AppAction::ToggleFollowUser(user.clone()));
                    }
                }
            });
        });
    });

    ui.space(16.0);

    // Animated Liquid Glass sliding-pill Profile sub-tabs
    let tab_defs = [
        (ProfileTab::All, ctx.i18n.t("Все", "All")),
        (
            ProfileTab::Popular,
            ctx.i18n.t("Популярные треки", "Popular tracks"),
        ),
        (ProfileTab::Tracks, ctx.i18n.t("Треки", "Tracks")),
        (ProfileTab::Albums, ctx.i18n.t("Альбомы", "Albums")),
        (ProfileTab::Playlists, ctx.i18n.t("Плейлисты", "Playlists")),
        (ProfileTab::Reposts, ctx.i18n.t("Репосты", "Reposts")),
    ];
    let tab_items: Vec<(Option<AppIcon>, &str)> =
        tab_defs.iter().map(|(_, lbl)| (None, *lbl)).collect();
    let active_idx = tab_defs.iter().position(|(t, _)| *t == active_tab);

    if let Some(clicked_idx) = show_glass_tab_bar(
        ui,
        ctx.assets,
        "profile_sub_tabs",
        &tab_items,
        active_idx,
        ctx.pal,
    ) {
        let target = tab_defs[clicked_idx].0;
        if target != active_tab {
            actions.push(AppAction::Navigate(Route::Profile(user.id, target)));
        }
    }

    ui.space(10.0);
    hairline_divider(ui, ctx.pal);
    ui.space(16.0);

    let prev_opacity = ui.opacity;
    ui.opacity *= body_opacity;

    if let Some(ref desc) = user.description {
        if !desc.trim().is_empty() {
            static_text(
                ui,
                desc,
                style_small().wrap(hero_w),
                ctx.pal.text_secondary,
            );
            ui.space(14.0);
        }
    }

    let Some(tab_data) = state.tabs.get(&active_tab) else {
        if state.loading_tabs.contains(&active_tab) {
            ui.space(36.0);
            ui.horizontal_centered(|ui| {
                ui.spinner();
            });
        }
        ui.opacity = prev_opacity;
        return;
    };

    match active_tab {
        ProfileTab::All => {
            let q: Vec<Track> = tab_data
                .all_items
                .iter()
                .filter_map(|r| r.track.clone())
                .collect();
            for item in &tab_data.all_items {
                let rep = if item.is_repost() { Some(&user) } else { None };
                if let Some(ref tr) = item.track {
                    show_stream_track_card(ui, tr, rep, &[], ctx, Some(q.clone()), actions);
                    ui.space(14.0);
                } else if let Some(ref pl) = item.playlist {
                    show_square_playlist_card(ui, pl, ctx, actions);
                    ui.space(14.0);
                    hairline_divider(ui, ctx.pal);
                    ui.space(14.0);
                }
            }
            if tab_data.all_items.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Публикаций нет", "Nothing here yet"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            }
        }
        ProfileTab::Popular | ProfileTab::Tracks => {
            let q = tab_data.tracks.clone();
            for tr in &tab_data.tracks {
                show_stream_track_card(ui, tr, None, &[], ctx, Some(q.clone()), actions);
                ui.space(14.0);
            }
            if tab_data.tracks.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Треков не найдено", "No tracks found"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            }
        }
        ProfileTab::Albums | ProfileTab::Playlists => {
            let cols = ((hero_w / 190.0) as usize).clamp(2, 6);
            for chunk in tab_data.playlists.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing = 18.0;
                    for pl in chunk {
                        show_square_playlist_card(ui, pl, ctx, actions);
                    }
                });
                ui.space(18.0);
            }
            if tab_data.playlists.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Ничего не найдено", "Nothing found"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            }
        }
        ProfileTab::Reposts => {
            let q: Vec<Track> = tab_data
                .reposts
                .iter()
                .filter_map(|r| r.track.clone())
                .collect();
            for item in &tab_data.reposts {
                if let Some(ref tr) = item.track {
                    show_stream_track_card(
                        ui,
                        tr,
                        Some(&user),
                        &[],
                        ctx,
                        Some(q.clone()),
                        actions,
                    );
                    ui.space(14.0);
                }
            }
            if tab_data.reposts.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Репостов пока нет", "No reposts yet"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            }
        }
    }

    ui.opacity = prev_opacity;
}

#[cfg(test)]
mod tests {
    use super::{SC_BANNER_ASPECT, aspect_fill_uv};

    #[test]
    fn banner_aspect_fill_uv_crops_symmetrically_without_stretching() {
        let wide = aspect_fill_uv(SC_BANNER_ASPECT, 1200.0, 204.0);
        assert_eq!(wide.min.x, 0.0);
        assert_eq!(wide.max.x, 1.0);
        assert!(wide.min.y > 0.0 && wide.max.y < 1.0);
        assert!(((wide.min.y + wide.max.y) - 1.0).abs() < 1e-5);

        let narrow = aspect_fill_uv(SC_BANNER_ASPECT, 600.0, 204.0);
        assert_eq!(narrow.min.y, 0.0);
        assert_eq!(narrow.max.y, 1.0);
        assert!(narrow.min.x > 0.0 && narrow.max.x < 1.0);
        assert!(((narrow.min.x + narrow.max.x) - 1.0).abs() < 1e-5);
    }
}
