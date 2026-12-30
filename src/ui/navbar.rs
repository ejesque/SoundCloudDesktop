use crate::api::endpoints::{SearchCategory, SearchDurationFilter, SearchTimeFilter};
use crate::assets::{Assets, FULL_UV, Icon as AppIcon};
use crate::i18n::I18n;
use crate::image_cache::ImageCache;
use crate::models::User;
use crate::ui::actions::{AppAction, LibraryTab, ProfileTab, Route};
use crate::ui::components::{
    action_button, icon_button_png, paint_artwork, paint_circle_spinner, show_glass_tab_bar,
};
use crate::updater::UpdateState;
use crate::ui::theme::{
    BAR_SIDE_MARGIN, NAVBAR_HEIGHT, NAVBAR_TOP_MARGIN, SC_DANGER, SC_ORANGE, SC_ORANGE_HOVER,
    SoundCloudPalette, floating_bar_material, rgba8, smoked_regular_material,
    smoked_thick_material, style_body, style_body_bold, style_small, style_small_bold,
};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::press::PressEffect;

/// Renders the floating smoked Liquid Glass Top Header Bar with:
/// - Frameless drag-to-move on empty bar space & double-click maximize
/// - Pure transparent official SoundCloud orange cloud logo (NO text wordmark, NO background box!)
/// - Animated Liquid Glass sliding-pill tab bar (`Главная` / `Лента` / `Медиатека`)
/// - Liquid Glass `TextEdit` search capsule with animated focus rim
/// - Native Liquid Glass `Button::prominent` for `Войти` (1-click browser sign-in)
/// - Liquid Glass icon buttons for Activity & Settings
/// - Custom dark frosted 3-button Liquid Glass window controls pill (`—  □  ×`) on top right
#[allow(clippy::too_many_arguments)]
pub fn show_navbar(
    ctx: &mut Context,
    current_route: &Route,
    search_input: &mut String,
    search_history: &[String],
    focus_search_requested: &mut bool,
    slide_visibility: f32,
    me: Option<&User>,
    browser_auth_active: bool,
    unread_notifications: usize,
    update_state: &UpdateState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    any_text_focused: &mut bool,
    actions: &mut Vec<AppAction>,
) {
    let vis = slide_visibility.clamp(0.0, 1.0);
    if vis <= 0.01 {
        return;
    }
    let screen = ctx.screen;
    let slide_y = -(1.0 - vis) * (NAVBAR_HEIGHT + NAVBAR_TOP_MARGIN + 22.0);
    let bar_rect = rect(
        BAR_SIDE_MARGIN,
        NAVBAR_TOP_MARGIN + slide_y,
        (screen.width() - BAR_SIDE_MARGIN * 2.0).max(320.0),
        NAVBAR_HEIGHT,
    );

    let material = floating_bar_material(pal.is_dark);
    let mut search_box_for_popup: Option<Rect> = None;
    let mut search_edit_id_out: Option<Id> = None;
    let mut search_is_focused_now = false;
    let mut search_closed_explicitly = false;
    let search_was_focused_prev: bool = ctx.get(Id::new("navbar_search_was_focused"));

    Panel::new("sc_floating_navbar", bar_rect)
        .corner(Corner::Radius(18.0))
        .material(material)
        .padding(0.0)
        .order(Order::Bar)
        .show(ctx, |ui| {
            ui.opacity = vis;
            // Lowest-priority interactive hit rect across the full header bar for frameless window drag
            let drag_resp = ui.interact(ui.make_id("window_drag_area"), bar_rect, Sense::Drag);
            if drag_resp.double_clicked {
                ui.ctx.toggle_maximize_window();
            } else if drag_resp.pressed {
                ui.ctx.start_window_drag();
            }

            let inner = bar_rect.shrink2(vec2(14.0, 0.0));
            let pill_w = 108.0;
            let pill_h = 32.0;
            let pill_rect = Rect::from_min_size(
                vec2(inner.max.x - pill_w, bar_rect.center().y - pill_h * 0.5),
                vec2(pill_w, pill_h),
            );

            // Single-line layout left of the window controls pill
            let row_rect = Rect {
                min: vec2(inner.min.x, bar_rect.min.y),
                max: vec2(pill_rect.min.x - 12.0, bar_rect.max.y),
            };

            // 1 & 2. Left cluster: Brand logo + Liquid Glass sliding-pill primary tabs
            let left_tabs_max_x = ui.row_in_rect("navbar_left", row_rect, |ui| {
                ui.spacing = 12.0;

                // Pure transparent official SoundCloud orange cloud logo (ZERO text, ZERO box!)
                let logo_h = 23.0;
                let logo_w = (logo_h * assets.logo_aspect_ratio()).round();
                let brand_resp = ui.allocate_response(vec2(logo_w + 6.0, 34.0), Sense::Click);
                if brand_resp.hovered {
                    ui.ctx.set_cursor_pointer();
                }
                let logo_hov = ui
                    .ctx
                    .animate_bool(brand_resp.id.with("lhov"), brand_resp.hovered, Tuning::PRESS);
                let scale = 1.0 + logo_hov * 0.06;
                let logo_rect = Rect::from_center_size(
                    brand_resp.rect.center(),
                    vec2(logo_w * scale, logo_h * scale),
                );
                assets.paint_logo(ui, logo_rect);
                if brand_resp.clicked {
                    actions.push(AppAction::Navigate(Route::Home));
                }

                // Animated Liquid Glass sliding-pill primary tabs (NO Back arrow!)
                let active_tab = match current_route {
                    Route::Home => Some(0),
                    Route::Feed => Some(1),
                    Route::Library(_) => Some(2),
                    _ => None,
                };
                let tabs = [
                    (Some(AppIcon::Home), i18n.t("Главная", "Home")),
                    (Some(AppIcon::FEED), i18n.t("Лента", "Feed")),
                    (Some(AppIcon::Library), i18n.t("Медиатека", "Library")),
                ];
                if let Some(idx) =
                    show_glass_tab_bar(ui, assets, "navbar_primary", &tabs, active_tab, pal)
                {
                    match idx {
                        0 => actions.push(AppAction::Navigate(Route::Home)),
                        1 => actions.push(AppAction::Navigate(Route::Feed)),
                        2 => actions.push(AppAction::Navigate(Route::Library(LibraryTab::Overview))),
                        _ => {}
                    }
                }

                ui.used().max.x
            });

            // 4. Right cluster: Update pill, Activity, Account & Settings flushed right next to window pill
            let mut right_controls_min_x = row_rect.max.x;
            ui.row_in_rect("navbar_right", row_rect, |ui| {
                ui.spacing = 12.0;
                ui.spacer();
                right_controls_min_x = ui.next_pos().x;

                match update_state {
                    UpdateState::ReadyToInstall { .. } => {
                        if action_button(
                            ui,
                            assets,
                            i18n.t("Перезапустить и обновить", "Restart to update"),
                            Some(AppIcon::RefreshCw),
                            true,
                            false,
                            true,
                            pal,
                        )
                        .clicked
                        {
                            actions.push(AppAction::RestartToUpdate);
                        }
                    }
                    UpdateState::Downloading { progress, .. } => {
                        let pct = (*progress * 100.0).clamp(0.0, 100.0).round() as u32;
                        let lbl = format!("{} {}%", i18n.t("Обновление", "Updating"), pct);
                        let layout = ui.layout_text(&lbl, &style_small_bold());
                        let pill_resp = ui.allocate_response(
                            vec2(layout.size.x + 36.0, 30.0),
                            Sense::Click,
                        );
                        if pill_resp.hovered {
                            ui.ctx.set_cursor_pointer();
                        }
                        {
                            let mut p = ui.painter();
                            p.fill(
                                pill_resp.rect,
                                Corner::Capsule,
                                if pal.is_dark {
                                    rgba8(255, 85, 0, 32)
                                } else {
                                    rgba8(255, 85, 0, 22)
                                },
                            );
                            p.stroke(
                                pill_resp.rect,
                                Corner::Capsule,
                                1.0,
                                SC_ORANGE.alpha(0.45),
                            );
                            p.text(
                                vec2(
                                    pill_resp.rect.min.x + 26.0,
                                    pill_resp.rect.center().y - layout.size.y * 0.5,
                                ),
                                &layout,
                                SC_ORANGE,
                            );
                        }
                        paint_circle_spinner(
                            ui,
                            vec2(pill_resp.rect.min.x + 14.0, pill_resp.rect.center().y),
                            5.5,
                            SC_ORANGE,
                        );
                        if pill_resp.clicked {
                            actions.push(AppAction::Navigate(Route::Settings));
                        }
                    }
                    _ => {}
                }

                if let Some(user) = me {
                    let notif_label = if unread_notifications > 0 {
                        format!("{}", unread_notifications)
                    } else {
                        String::new()
                    };
                    nav_icon_or_label(
                        ui,
                        assets,
                        AppIcon::Bell,
                        &notif_label,
                        matches!(current_route, Route::Notifications),
                        pal,
                        || actions.push(AppAction::Navigate(Route::Notifications)),
                    );

                    // Profile avatar + username + plain Go+ indicator
                    let avatar = user.avatar_high_res();
                    let (_, av_resp) = paint_artwork(
                        ui,
                        images,
                        avatar.as_deref(),
                        Vec2::splat(28.0),
                        14.0,
                        pal,
                    );
                    let uname_style = style_body_bold().truncate(110.0);
                    let uname_layout = ui.layout_text(user.display_name(), &uname_style);
                    let uname_resp =
                        ui.allocate_response(vec2(uname_layout.size.x, 28.0), Sense::Click);
                    if uname_resp.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    ui.painter().text(
                        vec2(
                            uname_resp.rect.min.x,
                            uname_resp.rect.center().y - uname_layout.size.y * 0.5,
                        ),
                        &uname_layout,
                        if uname_resp.hovered {
                            SC_ORANGE_HOVER
                        } else {
                            pal.navbar_text
                        },
                    );
                    if user.is_go_plus() {
                        let go_l = ui.layout_text(user.subscription_label(), &style_small_bold());
                        let gr = ui.allocate(vec2(go_l.size.x, 28.0));
                        ui.painter().text(
                            vec2(gr.min.x, gr.center().y - go_l.size.y * 0.5),
                            &go_l,
                            SC_ORANGE,
                        );
                    }
                    if av_resp.clicked || uname_resp.clicked {
                        actions.push(AppAction::Navigate(Route::Profile(
                            user.id,
                            ProfileTab::All,
                        )));
                    }
                } else {
                    // Native rust-glass Liquid Glass prominent Sign-In button (opens in-app SoundCloud sign-in!)
                    let label = if browser_auth_active {
                        i18n.t("Вход...", "Signing in...")
                    } else {
                        i18n.t("Войти", "Sign in")
                    };
                    let sign_resp = ui.add(Button::new(label).prominent());
                    if sign_resp.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    if sign_resp.clicked {
                        if browser_auth_active {
                            actions.push(AppAction::FocusInAppSignIn);
                        } else {
                            actions.push(AppAction::StartInAppSignIn);
                        }
                    }
                }

                // Settings Liquid Glass icon button
                let settings_active = matches!(current_route, Route::Settings);
                if icon_button_png(
                    ui,
                    assets,
                    AppIcon::Settings,
                    Vec2::splat(32.0),
                    17.0,
                    if settings_active {
                        SC_ORANGE
                    } else {
                        pal.navbar_muted
                    },
                    if settings_active {
                        SC_ORANGE
                    } else {
                        pal.navbar_text
                    },
                    pal.surface_hover,
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::Navigate(Route::Settings));
                }
            });

            // 3. Recessed Liquid Glass Search Capsule centered evenly between the left tab bar
            //    and right controls at ALL window sizes (both windowed and maximized/fullscreen)
            let safe_right_min_x = if right_controls_min_x > left_tabs_max_x + 40.0 {
                right_controls_min_x
            } else {
                row_rect.max.x
            };
            let search_min_x = left_tabs_max_x + 16.0;
            let search_max_x = (safe_right_min_x - 16.0).max(search_min_x + 80.0);
            let avail_search_w = (search_max_x - search_min_x).max(0.0);
            let desired_search_w = (bar_rect.width() * 0.28).clamp(200.0, 360.0);
            let search_w = desired_search_w.min(avail_search_w);
            if search_w >= 80.0 {
                let gap_center_x = (search_min_x + search_max_x) * 0.5;
                let clamped_x = (gap_center_x - search_w * 0.5)
                    .clamp(search_min_x, (search_max_x - search_w).max(search_min_x));
                let search_box = Rect::from_min_size(
                    vec2(clamped_x, bar_rect.center().y - 17.0),
                    vec2(search_w, 34.0),
                );
                search_box_for_popup = Some(search_box);
                let was_focused: bool = ui.ctx.get(Id::new("navbar_search_was_focused"));
                let search_hovered = ui
                    .ctx
                    .input
                    .pointer
                    .map(|pos| search_box.contains(pos))
                    .unwrap_or(false);
                let focus_t = ui.ctx.animate_bool(
                    Id::new("navbar_search_focus_anim"),
                    was_focused,
                    Tuning::SMOOTH,
                );
                let hover_t = ui.ctx.animate_bool(
                    Id::new("navbar_search_hover_anim"),
                    search_hovered && !was_focused,
                    Tuning::PRESS,
                );
                let search_icon_id = assets.icon_id(ui.ctx, AppIcon::Search);

                // Native rust-glass Liquid Glass capsule for the search bar!
                {
                    let mut m = if pal.is_dark {
                        smoked_regular_material()
                    } else {
                        Material::REGULAR
                    };
                    m.blur = if pal.is_dark {
                        9.0 + focus_t * 3.0
                    } else {
                        7.0 + focus_t * 2.5
                    };
                    m.refraction = 14.0 + focus_t * 4.5 + hover_t * 2.0;
                    m.rim = (m.rim + focus_t * 0.10 + hover_t * 0.05).min(0.45);
                    m.inner_glow = m.inner_glow + focus_t * 0.05;
                    m.shadow = 0.14 + focus_t * 0.12;
                    m.shadow_radius = 10.0 + focus_t * 6.0;
                    m.shadow_y = 3.0 + focus_t * 2.0;
                    if pal.is_dark {
                        m.tint = Some(rgba8(10, 10, 16, 138).lerp(rgba8(18, 16, 22, 168), focus_t));
                    } else {
                        m.tint = Some(rgba8(242, 242, 248, 155).lerp(rgba8(255, 255, 255, 198), focus_t));
                    }

                    let glass_rect = search_box.expand(focus_t * 0.8);
                    let mut g = Glass::new(glass_rect, Corner::Capsule, m).presence(vis);
                    let _ = ui.ctx.prepare_glass(Id::new("navbar_search_glass"), &mut g, false);
                    let mut p = ui.painter();
                    p.glass(&g);
                    if focus_t > 0.01 {
                        p.stroke(
                            glass_rect,
                            Corner::Capsule,
                            1.3,
                            SC_ORANGE.alpha(0.62 * focus_t),
                        );
                    }
                    let ic = Rect::from_center_size(
                        vec2(search_box.min.x + 16.0, search_box.center().y),
                        Vec2::splat(14.0),
                    );
                    p.image(
                        ic,
                        0.0,
                        search_icon_id,
                        FULL_UV,
                        pal.navbar_muted.lerp(SC_ORANGE, focus_t),
                    );
                }

                let clear_room = if search_input.is_empty() { 10.0 } else { 30.0 };
                let edit_rect = Rect {
                    min: vec2(search_box.min.x + 30.0, search_box.min.y),
                    max: vec2(search_box.max.x - clear_room, search_box.max.y),
                };
                let mut enter_pressed = false;
                let mut search_edit_id = None;
                ui.in_rect("navbar_search_edit", edit_rect, |ui| {
                    let resp = ui.add(
                        TextEdit::new(search_input)
                            .frameless()
                            .width(edit_rect.width().max(60.0))
                            .style(style_body())
                            .hint(i18n.t("Поиск треков и артистов", "Search tracks & artists")),
                    );
                    search_edit_id = Some(resp.id);
                    search_edit_id_out = Some(resp.id);
                    search_is_focused_now = resp.focused;
                    if resp.focused {
                        *any_text_focused = true;
                    }
                    if was_focused
                        && ui.ctx.input.key_once(Key::Enter)
                        && !search_input.trim().is_empty()
                    {
                        enter_pressed = true;
                    }
                    if was_focused && ui.ctx.input.key_once(Key::Escape) {
                        ui.ctx.set_focus(None);
                        search_is_focused_now = false;
                        search_closed_explicitly = true;
                    }
                    ui.ctx.set(Id::new("navbar_search_was_focused"), search_is_focused_now);
                });
                if *focus_search_requested {
                    if let Some(id) = search_edit_id {
                        ui.ctx.set_focus(Some(id));
                        ui.ctx.set(Id::new("navbar_search_was_focused"), true);
                        search_is_focused_now = true;
                    }
                    *focus_search_requested = false;
                }
                if enter_pressed {
                    let q = search_input.trim().to_string();
                    if !q.is_empty() {
                        ui.ctx.set_focus(None);
                        ui.ctx.set(Id::new("navbar_search_was_focused"), false);
                        search_is_focused_now = false;
                        search_closed_explicitly = true;
                        actions.push(AppAction::SubmitSearch {
                            query: q,
                            category: SearchCategory::Everything,
                            time: SearchTimeFilter::Any,
                            duration: SearchDurationFilter::Any,
                        });
                    }
                }
                if !search_input.is_empty() {
                    let clr_r = Rect::from_center_size(
                        vec2(search_box.max.x - 16.0, search_box.center().y),
                        Vec2::splat(20.0),
                    );
                    let clr_resp = ui.interact(ui.make_id("search_clear"), clr_r, Sense::Click);
                    if clr_resp.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    let x_id = assets.icon_id(ui.ctx, AppIcon::X);
                    let mut p = ui.painter();
                    let ir = Rect::from_center_size(clr_r.center(), Vec2::splat(12.0));
                    p.image(
                        ir,
                        0.0,
                        x_id,
                        FULL_UV,
                        if clr_resp.hovered {
                            pal.navbar_text
                        } else {
                            pal.navbar_muted
                        },
                    );
                    if clr_resp.clicked {
                        search_input.clear();
                    }
                }
            }

            // 5. Custom dark frosted 3-button Liquid Glass Window Controls pill (`— □ ×`)
            paint_window_controls_pill(ui, assets, pill_rect, pal);
        });

    // 6. Floating Liquid Glass Search History Dropdown directly beneath the Search capsule
    //    with full GPU Liquid Glass presence, scale, and slide enter/exit animation!
    if let Some(sb) = search_box_for_popup {
        let query_lower = search_input.trim().to_lowercase();
        let live_matches: Vec<String> = search_history
            .iter()
            .filter(|item| {
                query_lower.is_empty() || item.to_lowercase().contains(&query_lower)
            })
            .take(8)
            .cloned()
            .collect();

        let wants_popup = !live_matches.is_empty()
            && !search_closed_explicitly
            && (search_is_focused_now || search_was_focused_prev);

        // Remember the last displayed items while animating out so clearing/closing never snaps empty!
        let cache_id = Id::new("navbar_search_history_cached_items");
        let display_matches: Vec<String> = if !live_matches.is_empty() {
            ctx.set(cache_id, live_matches.clone());
            live_matches
        } else {
            ctx.get::<Vec<String>>(cache_id)
        };

        let popup_t = ctx.animate_bool(
            Id::new("navbar_search_history_popup_anim"),
            wants_popup,
            Tuning::new(0.26, 0.90),
        );
        let t = popup_t.clamp(0.0, 1.0);

        if t > 0.005 && !display_matches.is_empty() {
            let full_w = sb.width().max(268.0).min(ctx.screen.width() - 32.0);
            let row_h = 34.0;
            let header_h = 28.0;
            let pad = 10.0;
            let full_h = pad * 2.0 + header_h + display_matches.len() as f32 * row_h + 4.0;
            let base_x = (sb.center().x - full_w * 0.5)
                .clamp(16.0, (ctx.screen.max.x - full_w - 16.0).max(16.0));
            let base_y = sb.max.y + 8.0;

            // Smooth spring-eased morph out of (and back into) the Liquid Glass search bar
            let ease = t * t * (3.0 - 2.0 * t);
            let scale_x = 0.94 + 0.06 * ease;
            let scale_y = 0.86 + 0.14 * ease;
            let anim_w = full_w * scale_x;
            let anim_h = full_h * scale_y;
            let anim_x = base_x + (full_w - anim_w) * 0.5;
            let anim_y = base_y - (1.0 - ease) * 10.0;
            let anim_rect = Rect::from_min_size(vec2(anim_x, anim_y), vec2(anim_w, anim_h));
            let glass_presence = (ease * vis).clamp(0.0, 1.0);
            let content_opacity = (ease * ease * vis).clamp(0.0, 1.0);

            let mut keep_search_focus = false;
            let mut close_search_focus = false;

            let pop_id = Id::new("sc_search_history_popup");
            let pop_layer = ctx.layer(pop_id, Order::Popup);
            if wants_popup && t > 0.2 {
                ctx.interact(
                    pop_id.with("block"),
                    anim_rect,
                    Rect::EVERYTHING,
                    pop_layer,
                    Sense::Hover,
                );
            }

            let pop_mat = if pal.is_dark {
                smoked_thick_material()
            } else {
                Material::THICK
            };
            let corner = Corner::Radius(16.0);
            let mut g = Glass::new(anim_rect, corner, pop_mat).presence(glass_presence);
            let a = ctx.prepare_glass(pop_id, &mut g, false);
            ctx.painter(pop_layer, Rect::EVERYTHING).glass(&g);

            if content_opacity > 0.02 {
                let mut ui = Ui::new(ctx, pop_layer, pop_id, anim_rect.shrink(pad));
                ui.clip = anim_rect;
                ui.surface = a.surface();
                ui.opacity = content_opacity;
                ui.enabled = wants_popup;
                let w = ui.available_width().max(120.0);

                // Header: "Recent searches" + "Clear"
                let hdr_r = ui.allocate(vec2(w, header_h));
                ui.row_in_rect("sh_hdr", hdr_r, |ui| {
                    let title = ui.layout_text(
                        i18n.t("История поиска", "Recent searches"),
                        &style_small_bold(),
                    );
                    let tr = ui.allocate(vec2(title.size.x + 6.0, header_h));
                    ui.painter().text(
                        vec2(tr.min.x + 4.0, tr.center().y - title.size.y * 0.5),
                        &title,
                        pal.text_muted,
                    );
                    ui.spacer();
                    let clr_lbl = ui.layout_text(i18n.t("Очистить", "Clear"), &style_small());
                    let clr_r =
                        ui.allocate_response(vec2(clr_lbl.size.x + 12.0, 24.0), Sense::Click);
                    if clr_r.hovered && wants_popup {
                        ui.ctx.set_cursor_pointer();
                    }
                    ui.painter().text(
                        vec2(
                            clr_r.rect.center().x - clr_lbl.size.x * 0.5,
                            clr_r.rect.center().y - clr_lbl.size.y * 0.5,
                        ),
                        &clr_lbl,
                        if clr_r.hovered && wants_popup {
                            SC_ORANGE
                        } else {
                            pal.text_muted
                        },
                    );
                    if clr_r.clicked && wants_popup {
                        actions.push(AppAction::ClearSearchHistory);
                        close_search_focus = true;
                    }
                });

                ui.space(2.0);
                let search_ic = assets.icon_id(ui.ctx, AppIcon::Search);
                let x_ic = assets.icon_id(ui.ctx, AppIcon::X);

                for (idx, q) in display_matches.iter().enumerate() {
                    let row_rect = ui.allocate(vec2(w, row_h));
                    let del_rect = Rect::from_center_size(
                        vec2(row_rect.max.x - 16.0, row_rect.center().y),
                        Vec2::splat(24.0),
                    );
                    let click_rect = Rect {
                        min: row_rect.min,
                        max: vec2(del_rect.min.x - 4.0, row_rect.max.y),
                    };

                    let row_resp =
                        ui.interact(ui.make_id(("sh_row", idx)), click_rect, Sense::Click);
                    let del_resp =
                        ui.interact(ui.make_id(("sh_del", idx)), del_rect, Sense::Click);
                    if wants_popup && (row_resp.hovered || del_resp.hovered) {
                        ui.ctx.set_cursor_pointer();
                    }

                    let row_hov = ui.ctx.animate_bool(
                        ui.make_id(("sh_hov", idx)),
                        wants_popup && (row_resp.hovered || del_resp.hovered),
                        Tuning::SNAP,
                    );
                    let text_w = (click_rect.width() - 32.0).max(60.0);
                    let layout = ui.layout_text(q, &style_body().truncate(text_w));

                    {
                        let mut p = ui.painter();
                        if row_hov > 0.02 {
                            p.fill(
                                row_rect,
                                Corner::Radius(10.0),
                                pal.surface_hover.fade(0.85 * row_hov),
                            );
                        }
                        let ic_r = Rect::from_center_size(
                            vec2(row_rect.min.x + 15.0, row_rect.center().y),
                            Vec2::splat(13.0),
                        );
                        p.image(
                            ic_r,
                            0.0,
                            search_ic,
                            FULL_UV,
                            pal.text_muted.lerp(SC_ORANGE, row_hov),
                        );
                        p.text(
                            vec2(
                                row_rect.min.x + 30.0,
                                row_rect.center().y - layout.size.y * 0.5,
                            ),
                            &layout,
                            pal.text_secondary.lerp(pal.text_primary, row_hov),
                        );
                        let x_r = Rect::from_center_size(del_rect.center(), Vec2::splat(11.0));
                        p.image(
                            x_r,
                            0.0,
                            x_ic,
                            FULL_UV,
                            if del_resp.hovered && wants_popup {
                                SC_ORANGE
                            } else {
                                pal.text_muted.fade(0.55 + 0.45 * row_hov)
                            },
                        );
                    }

                    if wants_popup && del_resp.clicked {
                        actions.push(AppAction::RemoveSearchHistoryItem(q.clone()));
                        keep_search_focus = true;
                    } else if wants_popup && row_resp.clicked {
                        *search_input = q.clone();
                        close_search_focus = true;
                        actions.push(AppAction::SubmitSearch {
                            query: q.clone(),
                            category: SearchCategory::Everything,
                            time: SearchTimeFilter::Any,
                            duration: SearchDurationFilter::Any,
                        });
                    }
                }
            }

            if close_search_focus {
                ctx.set_focus(None);
                ctx.set(Id::new("navbar_search_was_focused"), false);
            } else if keep_search_focus {
                if let Some(id) = search_edit_id_out {
                    ctx.set_focus(Some(id));
                    ctx.set(Id::new("navbar_search_was_focused"), true);
                    *any_text_focused = true;
                }
            }
        }
    }
}

fn paint_window_controls_pill(
    ui: &mut Ui,
    assets: &mut Assets,
    pill_rect: Rect,
    pal: &SoundCloudPalette,
) {
    // Translucent smoked capsule riding directly on top of the Liquid Glass navbar
    // (avoids spawning an expensive 2nd nested 6-mip GPU blur pass inside the navbar!).
    {
        let mut p = ui.painter();
        p.fill(
            pill_rect,
            Corner::Capsule,
            if pal.is_dark {
                rgba8(8, 8, 12, 138)
            } else {
                rgba8(245, 245, 248, 125)
            },
        );
        p.stroke(
            pill_rect,
            Corner::Capsule,
            1.0,
            if pal.is_dark {
                rgba8(255, 255, 255, 20)
            } else {
                rgba8(0, 0, 0, 22)
            },
        );
    }

    let is_max = ui.ctx.is_window_maximized();
    let seg_w = pill_rect.width() / 3.0;
    let controls = [
        (
            "win_min",
            AppIcon::MINIMIZE,
            false,
            Rect::from_min_size(pill_rect.min, vec2(seg_w, pill_rect.height())),
        ),
        (
            "win_max",
            if is_max {
                AppIcon::RESTORE
            } else {
                AppIcon::MAXIMIZE
            },
            false,
            Rect::from_min_size(
                vec2(pill_rect.min.x + seg_w, pill_rect.min.y),
                vec2(seg_w, pill_rect.height()),
            ),
        ),
        (
            "win_close",
            AppIcon::CLOSE,
            true,
            Rect::from_min_size(
                vec2(pill_rect.min.x + seg_w * 2.0, pill_rect.min.y),
                vec2(seg_w, pill_rect.height()),
            ),
        ),
    ];

    for (tag, icon, is_close, seg_rect) in controls {
        let id = ui.make_id(tag);
        let resp = ui.interact(id, seg_rect, Sense::Click);
        if resp.hovered {
            ui.ctx.set_cursor_pointer();
        }
        let gel = PressEffect::update(ui.ctx, &resp, 0.5);
        let hov = gel.hover;
        let icon_id = assets.icon_id(ui.ctx, icon);
        let base_fg = if pal.is_dark {
            rgba8(212, 212, 222, 220)
        } else {
            rgba8(52, 52, 60, 215)
        };
        let hov_fg = if is_close {
            Color::WHITE
        } else if pal.is_dark {
            Color::WHITE
        } else {
            Color::BLACK
        };
        let fg = base_fg.lerp(hov_fg, hov);
        let hover_bg = if is_close {
            SC_DANGER.alpha(0.88 * hov)
        } else if pal.is_dark {
            Color::white(0.12 * hov)
        } else {
            Color::black(0.08 * hov)
        };

        let mut p = ui.painter();
        if hov > 0.02 {
            p.fill(seg_rect.shrink(2.0), Corner::Capsule, hover_bg);
        }
        let icon_sz = if is_max && icon == AppIcon::RESTORE {
            13.0
        } else if icon == AppIcon::MAXIMIZE {
            12.5
        } else {
            14.0
        };
        let ir = Rect::from_center_size(seg_rect.center(), Vec2::splat(icon_sz * gel.scale));
        p.image(ir, 0.0, icon_id, FULL_UV, fg);

        if resp.clicked {
            match tag {
                "win_min" => ui.ctx.minimize_window(),
                "win_max" => ui.ctx.toggle_maximize_window(),
                "win_close" => ui.ctx.close_window(),
                _ => {}
            }
        }
    }
}

fn nav_icon_or_label(
    ui: &mut Ui,
    assets: &mut Assets,
    icon: AppIcon,
    count_label: &str,
    active: bool,
    pal: &SoundCloudPalette,
    on_click: impl FnOnce(),
) {
    let layout = if count_label.is_empty() {
        None
    } else {
        Some(ui.layout_text(count_label, &style_small_bold()))
    };
    let w = if let Some(ref l) = layout {
        30.0 + l.size.x + 6.0
    } else {
        32.0
    };
    let resp = ui.allocate_response(vec2(w, 32.0), Sense::Click);
    if resp.hovered {
        ui.ctx.set_cursor_pointer();
    }
    let gel = PressEffect::update(ui.ctx, &resp, 0.8);
    let hov = gel.hover;
    let fg = if active {
        SC_ORANGE
    } else {
        pal.navbar_muted.lerp(pal.navbar_text, hov)
    };
    let icon_id = assets.icon_id(ui.ctx, icon);
    let mut p = ui.painter();
    if hov > 0.02 || active {
        let bg = if active {
            SC_ORANGE.alpha(0.16)
        } else {
            pal.surface_hover.fade(hov)
        };
        p.fill(gel.rect, Corner::Capsule, bg);
    }
    let icon_x = if layout.is_some() {
        gel.rect.min.x + 15.0
    } else {
        gel.rect.center().x
    };
    let ir = Rect::from_center_size(
        vec2(icon_x, gel.rect.center().y),
        Vec2::splat(16.0 * gel.scale),
    );
    p.image(ir, 0.0, icon_id, FULL_UV, fg);
    if let Some(l) = layout {
        p.text(
            vec2(icon_x + 12.0, gel.rect.center().y - l.size.y * 0.5),
            &l,
            SC_ORANGE,
        );
    }
    if resp.clicked {
        on_click();
    }
}

/// Invisible 5px edge & 10px corner frameless window resize handles (active only when restored).
pub fn show_window_resize_handles(ctx: &mut Context) {
    if ctx.is_window_maximized() || ctx.is_window_fullscreen() {
        return;
    }
    let s = ctx.screen;
    let edge = 5.0;
    let corner = 10.0;
    let layer = ctx.layer(Id::new("frameless_resize_handles"), Order::Tooltip);

    let zones: [(&str, ResizeDirection, Rect); 8] = [
        (
            "rz_nw",
            ResizeDirection::NorthWest,
            rect(s.min.x, s.min.y, corner, corner),
        ),
        (
            "rz_ne",
            ResizeDirection::NorthEast,
            rect(s.max.x - corner, s.min.y, corner, corner),
        ),
        (
            "rz_sw",
            ResizeDirection::SouthWest,
            rect(s.min.x, s.max.y - corner, corner, corner),
        ),
        (
            "rz_se",
            ResizeDirection::SouthEast,
            rect(s.max.x - corner, s.max.y - corner, corner, corner),
        ),
        (
            "rz_n",
            ResizeDirection::North,
            rect(
                s.min.x + corner,
                s.min.y,
                (s.width() - corner * 2.0).max(1.0),
                edge,
            ),
        ),
        (
            "rz_s",
            ResizeDirection::South,
            rect(
                s.min.x + corner,
                s.max.y - edge,
                (s.width() - corner * 2.0).max(1.0),
                edge,
            ),
        ),
        (
            "rz_w",
            ResizeDirection::West,
            rect(
                s.min.x,
                s.min.y + corner,
                edge,
                (s.height() - corner * 2.0).max(1.0),
            ),
        ),
        (
            "rz_e",
            ResizeDirection::East,
            rect(
                s.max.x - edge,
                s.min.y + corner,
                edge,
                (s.height() - corner * 2.0).max(1.0),
            ),
        ),
    ];

    for (tag, dir, zone) in zones {
        let resp = ctx.interact(Id::new(tag), zone, Rect::EVERYTHING, layer, Sense::Drag);
        if resp.hovered || resp.held {
            ctx.set_cursor(dir.cursor());
        }
        if resp.pressed {
            ctx.start_window_resize(dir);
        }
    }
}
