use crate::assets::{FULL_UV, Icon as AppIcon};
use crate::audio::PlaybackStatus;
use crate::i18n::{format_count, format_relative_time};
use crate::models::{Comment, Playlist, StreamItem, Track, User, WebProfile};
use crate::ui::actions::{AppAction, ProfileTab, Route};
use crate::ui::components::{
    SharedUiContext, action_button, clickable_text, paint_artwork, paint_verified_badge,
    show_glass_tab_bar, show_square_playlist_card, show_stream_track_card, show_user_card,
    static_text,
};
use crate::ui::theme::{
    SC_ORANGE, SC_ORANGE_HOVER, glass_card_material, hairline_divider, rgba8, style_body,
    style_body_bold, style_display, style_heading, style_small, style_small_bold,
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
    pub liked_tracks: Vec<Track>,
    pub followings: Vec<User>,
}

#[derive(Clone, Default)]
pub struct ProfileSidebarData {
    pub likes: Vec<Track>,
    pub followings: Vec<User>,
    pub web_profiles: Vec<WebProfile>,
    pub comments: Vec<Comment>,
    pub loading: bool,
}

#[derive(Default)]
pub struct ProfileState {
    pub user_id: u64,
    pub user: Option<User>,
    pub tabs: HashMap<ProfileTab, ProfileTabData>,
    pub loading_tabs: HashSet<ProfileTab>,
    pub sidebar: ProfileSidebarData,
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
            ctx.i18n.t("Популярные", "Popular tracks"),
        ),
        (ProfileTab::Tracks, ctx.i18n.t("Треки", "Tracks")),
        (ProfileTab::Albums, ctx.i18n.t("Альбомы", "Albums")),
        (ProfileTab::Playlists, ctx.i18n.t("Плейлисты", "Playlists")),
        (ProfileTab::Reposts, ctx.i18n.t("Репосты", "Reposts")),
        (ProfileTab::Likes, ctx.i18n.t("Лайки", "Likes")),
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

    // Official SoundCloud 2-column profile body: left main content + right info/Likes/Following sidebar
    let show_sidebar = hero_w >= 820.0;
    if show_sidebar {
        let side_w = 300.0;
        let gap = 26.0;
        let main_w = (hero_w - side_w - gap).max(420.0);
        ui.columns_top(&[main_w, side_w], gap, |ui, col| {
            if col == 0 {
                let prev_opacity = ui.opacity;
                ui.opacity *= body_opacity;
                show_profile_tab_body(ui, active_tab, &user, state, main_w, ctx, actions);
                ui.opacity = prev_opacity;
            } else {
                show_profile_sidebar(ui, &user, &state.sidebar, side_w, ctx, actions);
            }
        });
    } else {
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
        show_profile_tab_body(ui, active_tab, &user, state, hero_w, ctx, actions);
        ui.opacity = prev_opacity;
    }
}

fn show_profile_tab_body(
    ui: &mut Ui,
    active_tab: ProfileTab,
    user: &User,
    state: &ProfileState,
    col_w: f32,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    if active_tab == ProfileTab::Following {
        let hdr_r = ui.allocate(vec2(col_w, 28.0));
        ui.row_in_rect("prof_following_hdr", hdr_r, |ui| {
            static_text(
                ui,
                ctx.i18n.t("Подписки", "Following"),
                style_heading(),
                ctx.pal.text_primary,
            );
            ui.spacer();
            if clickable_text(
                ui,
                ctx.i18n.t("← Все публикации", "← Back to All"),
                style_small_bold(),
                SC_ORANGE,
                Some(SC_ORANGE_HOVER),
                false,
            )
            .clicked
            {
                actions.push(AppAction::Navigate(Route::Profile(
                    user.id,
                    ProfileTab::All,
                )));
            }
        });
        ui.space(12.0);
    }

    let Some(tab_data) = state.tabs.get(&active_tab) else {
        if state.loading_tabs.contains(&active_tab) {
            ui.space(36.0);
            ui.horizontal_centered(|ui| {
                ui.spinner();
            });
        }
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
                let rep = if item.is_repost() { Some(user) } else { None };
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
            let cols = ((col_w / 190.0) as usize).clamp(2, 5);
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
                        Some(user),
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
        ProfileTab::Likes => {
            let q = tab_data.liked_tracks.clone();
            for tr in &tab_data.liked_tracks {
                show_stream_track_card(ui, tr, None, &[], ctx, Some(q.clone()), actions);
                ui.space(14.0);
            }
            if tab_data.liked_tracks.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Лайков пока нет", "No liked tracks yet"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            }
        }
        ProfileTab::Following => {
            let cols = ((col_w / 185.0) as usize).clamp(2, 4);
            for chunk in tab_data.followings.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing = 18.0;
                    for u in chunk {
                        show_user_card(ui, u, ctx, actions);
                    }
                });
                ui.space(16.0);
            }
            if tab_data.followings.is_empty() {
                static_text(
                    ui,
                    ctx.i18n.t("Подписок нет", "Not following anyone yet"),
                    style_body(),
                    ctx.pal.text_muted,
                );
            }
        }
    }
}

/// Official SoundCloud right-hand profile sidebar:
/// Stats (Followers / Following / Tracks), Bio & Web Links, Likes preview, Following preview, and Comments.
fn show_profile_sidebar(
    ui: &mut Ui,
    user: &User,
    sidebar: &ProfileSidebarData,
    side_w: f32,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    // 1. 3-column Stats row (matching soundcloud.com)
    let stat_w = (side_w - 16.0) / 3.0;
    let stats_r = ui.allocate(vec2(side_w, 46.0));
    ui.row_in_rect("prof_side_stats", stats_r, |ui| {
        ui.spacing = 8.0;
        let items: [(&str, u64, Option<ProfileTab>); 3] = [
            (
                ctx.i18n.t("Подписчики", "Followers"),
                user.followers_count.unwrap_or(0),
                None,
            ),
            (
                ctx.i18n.t("Подписки", "Following"),
                user.followings_count.unwrap_or(0),
                Some(ProfileTab::Following),
            ),
            (
                ctx.i18n.t("Треки", "Tracks"),
                user.track_count.unwrap_or(0),
                Some(ProfileTab::Tracks),
            ),
        ];
        for (idx, (label, count, target_tab)) in items.into_iter().enumerate() {
            let cell = ui.allocate_response(
                vec2(stat_w, 46.0),
                if target_tab.is_some() {
                    Sense::Click
                } else {
                    Sense::Hover
                },
            );
            if target_tab.is_some() && cell.hovered {
                ui.ctx.set_cursor_pointer();
            }
            let lbl_l = ui.layout_text(label, &style_small().truncate(stat_w - 4.0));
            let val_str = format_count(count);
            let val_l = ui.layout_text(&val_str, &style_heading());
            let mut p = ui.painter();
            if idx > 0 {
                p.line(
                    vec2(cell.rect.min.x - 4.0, cell.rect.min.y + 4.0),
                    vec2(cell.rect.min.x - 4.0, cell.rect.max.y - 4.0),
                    1.0,
                    ctx.pal.divider,
                );
            }
            p.text(
                vec2(cell.rect.min.x + 2.0, cell.rect.min.y + 2.0),
                &lbl_l,
                ctx.pal.text_muted,
            );
            p.text(
                vec2(cell.rect.min.x + 2.0, cell.rect.min.y + 20.0),
                &val_l,
                if target_tab.is_some() && cell.hovered {
                    SC_ORANGE
                } else {
                    ctx.pal.text_primary
                },
            );
            if cell.clicked {
                if let Some(tab) = target_tab {
                    actions.push(AppAction::Navigate(Route::Profile(user.id, tab)));
                }
            }
        }
    });

    ui.space(12.0);

    // 2. Bio / Description
    if let Some(ref desc) = user.description {
        let trimmed = desc.trim();
        if !trimmed.is_empty() {
            static_text(
                ui,
                trimmed,
                style_small().wrap(side_w),
                ctx.pal.text_secondary,
            );
            ui.space(12.0);
        }
    }

    // 3. Web Profiles / External Links
    if !sidebar.web_profiles.is_empty() {
        let link_ic = ctx.assets.icon_id(ui.ctx, AppIcon::ExternalLink);
        for (idx, wp) in sidebar.web_profiles.iter().take(6).enumerate() {
            let label = wp.display_label();
            let row = ui.allocate_response(vec2(side_w, 24.0), Sense::Click);
            if row.hovered {
                ui.ctx.set_cursor_pointer();
            }
            let layout = ui.layout_text(&label, &style_small().truncate(side_w - 22.0));
            let col = if row.hovered {
                SC_ORANGE
            } else {
                ctx.pal.text_secondary
            };
            {
                let mut p = ui.painter();
                let ir = Rect::from_center_size(
                    vec2(row.rect.min.x + 7.0, row.rect.center().y),
                    Vec2::splat(12.0),
                );
                p.image(ir, 0.0, link_ic, FULL_UV, col);
                p.text(
                    vec2(row.rect.min.x + 20.0, row.rect.center().y - layout.size.y * 0.5),
                    &layout,
                    col,
                );
            }
            if row.clicked && !wp.url.trim().is_empty() {
                actions.push(AppAction::OpenExternalUrl(wp.url.clone()));
            }
            let _ = idx;
        }
        ui.space(10.0);
    }

    // 4. Likes Section (just like soundcloud.com)
    let likes_count = user.likes_count.unwrap_or(sidebar.likes.len() as u64);
    if !sidebar.likes.is_empty() || likes_count > 0 {
        hairline_divider(ui, ctx.pal);
        ui.space(12.0);
        let likes_hdr = format!(
            "{} {}",
            format_count(likes_count),
            ctx.i18n.t("лайков", "likes")
        );
        sidebar_section_header(
            ui,
            ctx,
            AppIcon::Heart,
            &likes_hdr,
            Some(ctx.i18n.t("Смотреть все", "View all")),
            side_w,
            || {
                actions.push(AppAction::Navigate(Route::Profile(
                    user.id,
                    ProfileTab::Likes,
                )));
            },
        );
        ui.space(8.0);
        if sidebar.loading && sidebar.likes.is_empty() {
            ui.add(Spinner::new().size(16.0));
        } else {
            let queue_all = sidebar.likes.clone();
            for tr in sidebar.likes.iter().take(5) {
                sidebar_compact_track_row(ui, tr, &queue_all, side_w, ctx, actions);
                ui.space(6.0);
            }
        }
        ui.space(8.0);
    }

    // 5. Following Section
    let follow_count = user
        .followings_count
        .unwrap_or(sidebar.followings.len() as u64);
    if !sidebar.followings.is_empty() || follow_count > 0 {
        hairline_divider(ui, ctx.pal);
        ui.space(12.0);
        let follow_hdr = format!(
            "{} {}",
            format_count(follow_count),
            ctx.i18n.t("подписок", "following")
        );
        sidebar_section_header(
            ui,
            ctx,
            AppIcon::User,
            &follow_hdr,
            Some(ctx.i18n.t("Смотреть все", "View all")),
            side_w,
            || {
                actions.push(AppAction::Navigate(Route::Profile(
                    user.id,
                    ProfileTab::Following,
                )));
            },
        );
        ui.space(8.0);
        if sidebar.loading && sidebar.followings.is_empty() {
            ui.add(Spinner::new().size(16.0));
        } else {
            for u in sidebar.followings.iter().take(5) {
                sidebar_compact_user_row(ui, u, side_w, ctx, actions);
                ui.space(6.0);
            }
        }
        ui.space(8.0);
    }

    // 6. Recent Comments Section
    if !sidebar.comments.is_empty() {
        hairline_divider(ui, ctx.pal);
        ui.space(12.0);
        let cmt_hdr = format!(
            "{} {}",
            sidebar.comments.len(),
            ctx.i18n.t("комментариев", "comments")
        );
        sidebar_section_header(ui, ctx, AppIcon::Bell, &cmt_hdr, None, side_w, || {});
        ui.space(8.0);
        for c in sidebar.comments.iter().take(4) {
            if let Some(ref tr) = c.track {
                let hdr = format!("{} {}", ctx.i18n.t("к", "on"), tr.title);
                if clickable_text(
                    ui,
                    &hdr,
                    style_small_bold().truncate(side_w),
                    ctx.pal.text_secondary,
                    Some(SC_ORANGE),
                    false,
                )
                .clicked
                {
                    actions.push(AppAction::OpenTrack(tr.clone()));
                }
            }
            static_text(
                ui,
                &format!("«{}»", c.body.trim()),
                style_small().wrap(side_w),
                ctx.pal.text_primary,
            );
            if !c.created_at.is_empty() {
                static_text(
                    ui,
                    &format_relative_time(&c.created_at, ctx.i18n.lang),
                    style_small(),
                    ctx.pal.text_muted,
                );
            }
            ui.space(8.0);
        }
    }
}

fn sidebar_section_header(
    ui: &mut Ui,
    ctx: &mut SharedUiContext<'_>,
    icon: AppIcon,
    title: &str,
    action_label: Option<&str>,
    width: f32,
    on_action: impl FnOnce(),
) {
    let hdr_r = ui.allocate(vec2(width, 22.0));
    ui.row_in_rect(("prof_sh", title), hdr_r, |ui| {
        ui.spacing = 6.0;
        let ic_r = ui.allocate(Vec2::splat(14.0));
        ctx.assets
            .paint_icon(ui, ic_r, icon, ctx.pal.text_muted);
        static_text(ui, title, style_small_bold(), ctx.pal.text_secondary);
        ui.spacer();
        if let Some(lbl) = action_label {
            if clickable_text(
                ui,
                lbl,
                style_small(),
                ctx.pal.text_muted,
                Some(SC_ORANGE),
                false,
            )
            .clicked
            {
                on_action();
            }
        }
    });
}

fn sidebar_compact_track_row(
    ui: &mut Ui,
    track: &Track,
    context_queue: &[Track],
    width: f32,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let is_current = ctx.current_track_id == Some(track.id);
    let is_playing = is_current && *ctx.playback_status == PlaybackStatus::Playing;
    let row_r = ui.allocate(vec2(width, 46.0));

    ui.row_in_rect(("prof_like_row", track.id), row_r, |ui| {
        ui.spacing = 10.0;
        let art = track.artwork_200();
        let (art_rect, art_resp) =
            paint_artwork(ui, ctx.images, art.as_deref(), Vec2::splat(40.0), 6.0, ctx.pal);
        if art_resp.hovered {
            ui.ctx.set_cursor_pointer();
        }
        let show_overlay = art_resp.hovered || is_current;
        if show_overlay {
            let ic = if is_playing {
                AppIcon::Pause
            } else {
                AppIcon::Play
            };
            let ic_id = ctx.assets.icon_id(ui.ctx, ic);
            let mut p = ui.painter();
            p.fill(art_rect, 6.0, Color::black(0.45));
            let circle = Rect::from_center_size(art_rect.center(), Vec2::splat(24.0));
            p.fill(circle, Corner::Capsule, SC_ORANGE);
            p.image(
                Rect::from_center_size(art_rect.center(), Vec2::splat(11.0)),
                0.0,
                ic_id,
                FULL_UV,
                Color::WHITE,
            );
        }
        if art_resp.clicked {
            if is_current {
                actions.push(AppAction::TogglePlayPause);
            } else {
                actions.push(AppAction::PlayTrack {
                    track: track.clone(),
                    context_queue: Some(context_queue.to_vec()),
                });
            }
        }

        let text_w = (width - 54.0).max(120.0);
        ui.vertical(text_w, |ui| {
            ui.spacing = 2.0;
            if clickable_text(
                ui,
                track.artist_name(),
                style_small().truncate(text_w),
                ctx.pal.text_muted,
                Some(ctx.pal.text_primary),
                false,
            )
            .clicked
            {
                if let Some(ref u) = track.user {
                    actions.push(AppAction::OpenUser(u.clone()));
                }
            }
            if clickable_text(
                ui,
                &track.title,
                style_body_bold().truncate(text_w),
                if is_current {
                    SC_ORANGE
                } else {
                    ctx.pal.text_primary
                },
                Some(SC_ORANGE_HOVER),
                false,
            )
            .clicked
            {
                actions.push(AppAction::OpenTrack(track.clone()));
            }
        });
    });
}

fn sidebar_compact_user_row(
    ui: &mut Ui,
    user: &User,
    width: f32,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let row_r = ui.allocate(vec2(width, 44.0));
    ui.row_in_rect(("prof_fol_row", user.id), row_r, |ui| {
        ui.spacing = 10.0;
        let av = user.avatar_high_res();
        let (_, av_resp) =
            paint_artwork(ui, ctx.images, av.as_deref(), Vec2::splat(38.0), 19.0, ctx.pal);
        if av_resp.clicked {
            actions.push(AppAction::OpenUser(user.clone()));
        }
        let text_w = (width - 52.0).max(120.0);
        ui.vertical(text_w, |ui| {
            ui.spacing = 2.0;
            if clickable_text(
                ui,
                user.display_name(),
                style_body_bold().truncate(text_w),
                ctx.pal.text_primary,
                Some(SC_ORANGE_HOVER),
                false,
            )
            .clicked
            {
                actions.push(AppAction::OpenUser(user.clone()));
            }
            let meta = format!(
                "{} {}",
                format_count(user.followers_count.unwrap_or(0)),
                ctx.i18n.t("подписчиков", "followers")
            );
            static_text(ui, &meta, style_small().truncate(text_w), ctx.pal.text_muted);
        });
    });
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
