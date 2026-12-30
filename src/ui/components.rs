use crate::assets::{Assets, FULL_UV, Icon as AppIcon};
use crate::audio::PlaybackStatus;
use crate::config::WaveformStyle;
use crate::i18n::{I18n, format_count, format_duration_ms, format_relative_time};
use crate::image_cache::ImageCache;
use crate::models::{Comment, HomeCardItem, Playlist, Track, User, WaveformData};
use crate::ui::actions::AppAction;
use crate::ui::theme::{
    FONT_SMALL, SC_DANGER, SC_ORANGE, SC_ORANGE_HOVER, SC_VERIFIED_BLUE, SoundCloudPalette,
    glass_card_material, hairline_divider, rgba8, style_body, style_body_bold, style_small,
    style_small_bold,
};
use crate::ui::waveform::show_waveform;
use rust_glass::geometry::lerp;
use rust_glass::paint::Feather;
use rust_glass::prelude::*;
use rust_glass::widgets::button::tinted;
use rust_glass::widgets::press::PressEffect;
use rust_glass::widgets::thumb::{
    FOLLOW, ThumbFlex, drag_target, load_thumb, store_thumb, thumb_glass, thumb_rect,
};
use std::collections::{HashMap, HashSet};

pub struct SharedUiContext<'a> {
    pub pal: &'a SoundCloudPalette,
    pub i18n: I18n,
    pub assets: &'a mut Assets,
    pub images: &'a mut ImageCache,
    pub waveforms: &'a HashMap<u64, WaveformData>,
    pub liked_tracks: &'a HashSet<u64>,
    pub reposted_tracks: &'a HashSet<u64>,
    pub following_users: &'a HashSet<u64>,
    pub unavailable_tracks: &'a HashMap<u64, String>,
    pub current_track_id: Option<u64>,
    pub active_playlist_key: Option<&'a str>,
    pub loading_playlist_key: Option<&'a str>,
    pub playback_status: &'a PlaybackStatus,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub audio_level: f32,
    pub waveform_style: WaveformStyle,
    pub is_authenticated: bool,
    pub current_user_id: Option<u64>,
    pub any_text_focused: &'a mut bool,
}

/// Returns a clear unavailable reason if this track is DRM-blocked (either recorded from
/// `PlaybackStatus::Unavailable` or statically detected via `audio::is_definitely_unavailable`).
pub fn track_unavailable_reason<'a>(track: &Track, ctx: &'a SharedUiContext<'_>) -> Option<&'a str> {
    if let Some(reason) = ctx.unavailable_tracks.get(&track.id) {
        return Some(reason.as_str());
    }
    crate::audio::is_definitely_unavailable(track, ctx.is_authenticated)
}

/// Clickable text link with guaranteed `Pointer` cursor on hover (never I-beam!).
pub fn clickable_text(
    ui: &mut Ui,
    text: &str,
    style: TextStyle,
    color: Color,
    hover_color: Option<Color>,
    underline_on_hover: bool,
) -> Response {
    let layout = ui.layout_text(text, &style);
    let r = ui.allocate_response(layout.size, Sense::Click);
    if r.hovered {
        ui.ctx.set_cursor_pointer();
    }
    let hov = ui
        .ctx
        .animate_bool(r.id.with("ct_hov"), r.hovered, Tuning::SNAP);
    let col = match hover_color {
        Some(hc) => color.lerp(hc, hov),
        None => color,
    };
    let mut p = ui.painter();
    p.text(r.rect.min, &layout, col);
    if underline_on_hover && hov > 0.02 {
        let w = r.rect.width() * hov;
        p.line(
            vec2(r.rect.min.x, r.rect.max.y + 1.0),
            vec2(r.rect.min.x + w, r.rect.max.y + 1.0),
            1.0,
            col.alpha(0.75 * hov),
        );
    }
    r
}

/// Static text label rendered cleanly with `Default` arrow cursor (never I-beam).
pub fn static_text(ui: &mut Ui, text: &str, style: TextStyle, color: Color) {
    let layout = ui.layout_text(text, &style);
    let r = ui.allocate(layout.size);
    ui.painter().text(r.min, &layout, color);
}

/// Native Liquid Glass action button using `rust_glass::PressEffect` + `Glass` material
/// (prominent `#FF5500` tinted glass, danger `#EF4444` tinted glass, or regular smoked glass),
/// crisp embedded 64x64 Lucide PNG icon, and guaranteed `Pointer` cursor.
#[allow(clippy::too_many_arguments)]
pub fn action_button(
    ui: &mut Ui,
    assets: &mut Assets,
    label: &str,
    icon: Option<AppIcon>,
    primary: bool,
    danger: bool,
    enabled: bool,
    pal: &SoundCloudPalette,
) -> Response {
    let style = style_body_bold();
    let layout = ui.layout_text(label, &style);
    let icon_w = if icon.is_some() { 16.0 } else { 0.0 };
    let gap = if icon.is_some() && !label.is_empty() {
        7.0
    } else {
        0.0
    };
    let pad_x = 15.0;
    let h = 34.0;
    let w = (layout.size.x + icon_w + gap + pad_x * 2.0).max(h);

    let r = ui.allocate_response_min(vec2(w, h), vec2(w.min(64.0), h), Sense::Click);
    if enabled && r.hovered {
        ui.ctx.set_cursor_pointer();
    }

    let gel = PressEffect::update(ui.ctx, &r, if enabled { 1.0 } else { 0.0 });
    let on_glass = ui.surface.is_glass();
    let fill = if !enabled {
        None
    } else if danger {
        Some(SC_DANGER)
    } else if primary {
        Some(SC_ORANGE)
    } else {
        None
    };

    let fg = if !enabled {
        pal.text_muted
    } else if fill.is_some() {
        Color::WHITE
    } else {
        pal.text_primary
    };

    let icon_id = icon.map(|ic| assets.icon_id(ui.ctx, ic));

    if !enabled {
        let mut p = ui.painter();
        p.fill(r.rect, Corner::Capsule, pal.surface_elevated.alpha(0.45));
        p.stroke(r.rect, Corner::Capsule, 1.0, pal.divider.fade(0.6));
    } else if on_glass {
        // Glass-on-glass rule from rust-glass Button: crisp smoked capsule fill + PressEffect swell + specular rim
        let base = fill.unwrap_or(if pal.is_dark {
            rgba8(24, 24, 32, 185)
        } else {
            rgba8(255, 255, 255, 190)
        });
        let lit = Color::white(0.06 * gel.hover + 0.10 * gel.amount.max(0.0));
        let mut p = ui.painter();
        p.fill(gel.rect, Corner::Capsule, base);
        p.fill(gel.rect, Corner::Capsule, lit);
        p.stroke(
            gel.rect,
            Corner::Capsule,
            1.0,
            if fill.is_some() {
                Color::white(0.20)
            } else {
                pal.divider
            },
        );
    } else {
        let mut m = ui.ctx.theme.regular;
        if let Some(c) = fill {
            m = tinted(m, c);
        }
        let mut g = Glass::new(gel.rect, Corner::Capsule, m);
        ui.ctx.prepare_glass(r.id, &mut g, false);
        gel.apply(&mut g);
        let mut p = ui.painter();
        p.glass(&g);
        if gel.hover > 0.01 {
            p.fill(
                gel.rect,
                Corner::Capsule,
                Color::white(if fill.is_some() { 0.08 } else { 0.04 } * gel.hover),
            );
        }
    }

    let c = gel.rect.center();
    let content_w = (icon_w + gap + layout.size.x) * gel.scale;
    let mut x = c.x - content_w * 0.5;
    let mut p = ui.painter();
    if let Some(id) = icon_id {
        let sz = 15.0 * gel.scale;
        let ir = Rect::from_center_size(vec2(x + icon_w * gel.scale * 0.5, c.y), Vec2::splat(sz));
        p.image(ir, 0.0, id, FULL_UV, fg);
        x += (icon_w + gap) * gel.scale;
    }
    if !label.is_empty() {
        let tr = Rect::from_center_size(vec2(x + layout.size.x * gel.scale * 0.5, c.y), layout.size);
        p.text_centered(tr, &layout, fg, gel.scale);
    }

    if enabled {
        r
    } else {
        Response {
            clicked: false,
            pressed: false,
            ..r
        }
    }
}

/// Liquid Glass icon-only button using `PressEffect` + glass capsule hover/press surface,
/// crisp embedded 64x64 Lucide PNG icon, and `Pointer` cursor.
#[allow(clippy::too_many_arguments)]
pub fn icon_button_png(
    ui: &mut Ui,
    assets: &mut Assets,
    icon: AppIcon,
    box_size: Vec2,
    icon_size: f32,
    tint: Color,
    hover_tint: Color,
    hover_bg: Color,
    enabled: bool,
) -> Response {
    let r = ui.allocate_response(box_size, Sense::Click);
    if enabled && r.hovered {
        ui.ctx.set_cursor_pointer();
    }
    let gel = PressEffect::update(ui.ctx, &r, if enabled { 0.85 } else { 0.0 });
    let hov = gel.hover;
    let icon_id = assets.icon_id(ui.ctx, icon);
    let fg = if enabled {
        tint.lerp(hover_tint, hov)
    } else {
        tint.fade(0.35)
    };

    if enabled && !ui.surface.is_glass() && (hov > 0.02 || gel.amount > 0.02) {
        let mut g = Glass::new(gel.rect, Corner::Capsule, ui.ctx.theme.regular)
            .presence((hov.max(gel.amount)).clamp(0.0, 1.0));
        ui.ctx.prepare_glass(r.id, &mut g, false);
        gel.apply(&mut g);
        ui.painter().glass(&g);
    } else if hov > 0.02 || gel.amount > 0.02 {
        let strength = hov.max(gel.amount.max(0.0));
        let mut p = ui.painter();
        p.fill(gel.rect, Corner::Capsule, hover_bg.fade(strength * 0.85));
        p.stroke(
            gel.rect,
            Corner::Capsule,
            1.0,
            Color::white(0.10 * strength),
        );
    }

    let ir = Rect::from_center_size(gel.rect.center(), Vec2::splat(icon_size * gel.scale));
    ui.painter().image(ir, 0.0, icon_id, FULL_UV, fg);

    if enabled {
        r
    } else {
        Response {
            clicked: false,
            pressed: false,
            ..r
        }
    }
}

/// Spacious, interactive Liquid Glass tab bar with real cursor-draggable magnifying glass lens
/// (`rust_glass::widgets::thumb`) and crisp embedded Lucide PNG icons.
/// Used for Top Navbar (`Главная` / `Лента` / `Медиатека`), Library sub-tabs, Profile sub-tabs,
/// and Settings sub-tabs.
pub fn show_glass_tab_bar(
    ui: &mut Ui,
    assets: &mut Assets,
    id_salt: &str,
    tabs: &[(Option<AppIcon>, &str)],
    active_index: Option<usize>,
    pal: &SoundCloudPalette,
) -> Option<usize> {
    if tabs.is_empty() {
        return None;
    }

    let n = tabs.len();
    let height = 38.0;
    let pad_x = 18.0;
    let icon_sz = 15.0;
    let icon_gap = 8.0;
    let bar_pad = 3.0;
    let tab_gap = 4.0;

    let quiet_st = style_body();
    let loud_st = style_body_bold();
    let mut layouts = Vec::with_capacity(n);
    let mut tab_widths = Vec::with_capacity(n);
    let mut total_w = bar_pad * 2.0;

    for (i, (icon, label)) in tabs.iter().enumerate() {
        let quiet = ui.layout_text(label, &quiet_st);
        let loud = ui.layout_text(label, &loud_st);
        let iw = if icon.is_some() {
            icon_sz + icon_gap
        } else {
            0.0
        };
        let w = loud.size.x + iw + pad_x * 2.0;
        total_w += w;
        if i + 1 < n {
            total_w += tab_gap;
        }
        layouts.push((quiet, loud));
        tab_widths.push(w);
    }

    let track_rect = ui.allocate(vec2(total_w, height));
    let bar_id = ui.make_id(("sc_glass_tabs_ic", id_salt));
    let r = ui.interact(bar_id, track_rect, Sense::Drag);
    if r.hovered || r.held {
        ui.ctx.set_cursor_pointer();
    }

    let mut tab_rects = Vec::with_capacity(n);
    let mut x = track_rect.min.x + bar_pad;
    for &w in &tab_widths {
        tab_rects.push(Rect::from_min_size(
            vec2(x, track_rect.min.y + bar_pad),
            vec2(w, height - bar_pad * 2.0),
        ));
        x += w + tab_gap;
    }

    let ox = track_rect.min.x;
    let first = tab_rects[0].center().x - ox;
    let last = tab_rects[n - 1].center().x - ox;
    let target_idx = active_index.unwrap_or(0).min(n - 1);
    let mut d = load_thumb(ui.ctx, bar_id, (first, last), n);

    // Initialize thumb cleanly on first frame or when waking up from an unselected bar
    if d.pos.value <= 0.001 && first > 0.0 {
        d.pos.value = tab_rects[target_idx].center().x - ox;
    }
    if r.pressed && active_index.is_none() {
        if let Some(pt) = r.pointer {
            d.pos.value = (pt.x - ox).clamp(first, last);
        }
    }

    let drag = drag_target(ui.ctx, bar_id, &r, ox, d.pos.value, first, last, 10.0);
    let nearest = |rx: f32| {
        (0..n)
            .min_by(|a, b| {
                let da = (tab_rects[*a].center().x - ox - rx).abs();
                let db = (tab_rects[*b].center().x - ox - rx).abs();
                da.total_cmp(&db)
            })
            .unwrap_or(0)
    };

    let mut selected_out = None;
    if r.released {
        let px = r.pointer.map_or(d.pos.value + ox, |pt| pt.x);
        let picked = if drag.moved {
            nearest(d.pos.value)
        } else {
            tab_rects
                .iter()
                .position(|c| px >= c.min.x && px <= c.max.x)
                .unwrap_or_else(|| nearest(px - ox))
        };
        if !drag.moved && active_index != Some(picked) && d.lift.value < 0.3 {
            d.lift.value = 0.30;
        }
        selected_out = Some(picked);
    }

    let effective_idx = selected_out.or(active_index);
    let pill_vis = ui.ctx.animate_bool(
        bar_id.with("pill_vis"),
        effective_idx.is_some() || r.held,
        Tuning::SMOOTH,
    );

    let rest_idx = effective_idx.unwrap_or(0).min(n - 1);
    let target = drag.target.unwrap_or(tab_rects[rest_idx].center().x - ox);
    let hover_cell = nearest(target);
    let cell_w = ui.ctx.animate(
        bar_id.with("tw"),
        tab_rects[hover_cell].width(),
        Tuning::SMOOTH,
    );
    let pill_h = (height - bar_pad * 2.0).max(20.0);
    let rest = vec2(cell_w, pill_h);
    let lifted = vec2(cell_w * 1.07 + 4.0, pill_h * 1.24);
    let follow = if drag.target.is_some() && !r.pressed {
        FOLLOW
    } else {
        Tuning::new(0.30, 0.82)
    };
    let flex = ThumbFlex::BLOB.liquid(ui.ctx.theme.lens.liquidity);
    let f = d.step_flex(ui.ctx, target, follow, r.held, rest, lifted, flex);
    store_thumb(ui.ctx, bar_id, d);

    let thumb = thumb_rect(ui.ctx, vec2(ox + d.pos.value, track_rect.center().y), &f);
    let lift = f.lift.clamp(0.0, 1.0);

    // Pure Liquid Glass track: when already sitting on a Liquid Glass bar (e.g. Navbar),
    // draw ZERO extra dark rounded box behind the tabs; on page content, use pure Liquid Glass.
    let on_glass = ui.surface.is_glass();
    if !on_glass {
        let mut g = Glass::new(track_rect, Corner::Capsule, ui.ctx.theme.regular);
        ui.ctx.prepare_glass(bar_id.with("well"), &mut g, false);
        ui.painter().glass(&g);
    }

    // Pre-fetch Lucide icon IDs before borrowing painter
    let icon_ids: Vec<Option<ImageId>> = tabs
        .iter()
        .map(|(ic, _)| ic.map(|icon| assets.icon_id(ui.ctx, icon)))
        .collect();

    let hover_tab_idx = if r.hovered && !r.held {
        r.pointer.and_then(|pt| {
            tab_rects
                .iter()
                .position(|tr| tr.contains(pt))
        })
    } else {
        None
    };

    let draw_tab = |p: &mut rust_glass::Painter,
                    i: usize,
                    inside_lens: bool,
                    scale: f32| {
        let tr = tab_rects[i];
        let (quiet_l, loud_l) = &layouts[i];
        let layout = if inside_lens { loud_l } else { quiet_l };
        let is_hov = hover_tab_idx == Some(i) && effective_idx != Some(i);
        let fg = if inside_lens {
            pal.navbar_text
        } else if is_hov {
            pal.navbar_text
        } else {
            pal.navbar_muted
        };
        let icon_col = if inside_lens { SC_ORANGE } else { fg };

        let iw = if icon_ids[i].is_some() {
            icon_sz + icon_gap
        } else {
            0.0
        };
        let content_w = (iw + layout.size.x) * scale;
        let mut cx = tr.center().x - content_w * 0.5;
        if let Some(img_id) = icon_ids[i] {
            let sz = icon_sz * scale;
            let ir = Rect::from_center_size(
                vec2(cx + sz * 0.5, tr.center().y),
                Vec2::splat(sz),
            );
            p.image(ir, 0.0, img_id, FULL_UV, icon_col);
            cx += iw * scale;
        }
        let text_r = Rect::from_center_size(
            vec2(cx + layout.size.x * scale * 0.5, tr.center().y),
            layout.size,
        );
        p.text_centered(text_r, layout, fg, scale);
    };

    if pill_vis > 0.01 {
        let mut glass = thumb_glass(ui.ctx, thumb, &f, Color::TRANSPARENT, 1.0);
        // Pure crystal-clear Liquid Glass lens: blur MUST stay 0.0 so the active tab text/icon
        // underneath the lens stays 100% razor-sharp while the curved rim refracts cleanly!
        glass.material.tint = None;
        glass.material.blur = 0.0;
        glass.material.refraction = lerp(6.0, glass.material.refraction * 0.90, lift);
        glass.material.depth = lerp(6.5, glass.material.depth * 0.78, lift);
        glass.material.outer_refraction = lerp(1.5, glass.material.outer_refraction, lift);
        glass.material.outer_depth = lerp(2.5, glass.material.outer_depth, lift);
        glass.material.dispersion = 0.012 * lift;
        let dark = if pal.is_dark { 1.0 } else { 0.0 };
        glass.material.rim = lerp(0.62, 0.30, dark);
        glass.material.rim_base = lerp(0.22, 0.11, dark);
        glass.material.rim_width = 0.72;
        glass.material.edge_sides = 0.0;
        glass.material.dark_edge = lerp(0.18, 0.10, lift);
        glass.material.inner_glow = lerp(0.14, 0.08, dark);
        glass.material.inner_shadow = 0.06 * lift;
        glass.material.shadow = lerp(0.14, 0.42, lift);
        glass.material.shadow_radius = lerp(10.0, 18.0, lift);
        glass.material.shadow_y = lerp(2.5, 5.5, lift);
        glass.material.shadow_tint = 0.18 * lift;
        glass.material.shadow_hollow = 0.0;
        glass.material.saturation = 1.08;
        glass.material.light_range.0 = 0.0;
        glass.material.dark_range.0 = 0.0;
        glass = glass.presence(pill_vis.clamp(0.0, 1.0));

        let grow = 1.0 + 0.09 * lift;

        let mut p = ui.painter();
        // Outside-lens tabs (quiet)
        let outside = p.add_mask(thumb, Corner::Capsule, true, Feather::default());
        p.with_mask(outside, |p| {
            for i in 0..n {
                draw_tab(p, i, false, 1.0);
            }
        });
        // Inside-lens tabs (bold + orange active icon + magnified through pure Liquid Glass!)
        let inside = p.add_mask(thumb, Corner::Capsule, false, Feather::default());
        p.with_mask(inside, |p| {
            for i in 0..n {
                draw_tab(p, i, true, grow);
            }
        });
        p.glass(&glass);
    } else {
        let mut p = ui.painter();
        for i in 0..n {
            draw_tab(&mut p, i, false, 1.0);
        }
    }

    selected_out
}

/// Paints a silky-smooth GPU-rendered rotating loading arc inside buttons/cards.
pub fn paint_circle_spinner(ui: &mut Ui, center: Vec2, radius: f32, color: Color) {
    let angle = (ui.ctx.time as f32) * 5.6;
    let stroke_w = (radius * 0.24).clamp(1.8, 3.2);
    let mut p = ui.painter();
    p.arc(
        center,
        radius,
        stroke_w,
        0.0,
        std::f32::consts::TAU,
        color.alpha(0.22),
        color.alpha(0.22),
    );
    p.arc(
        center,
        radius,
        stroke_w,
        angle,
        std::f32::consts::TAU * 0.72,
        color.alpha(0.18),
        color,
    );
    ui.ctx
        .request_repaint_after(std::time::Duration::from_millis(25));
}

/// Paints a signature SoundCloud orange Play/Pause/Loading circle using crisp PNGs & GPU spinner.
pub fn paint_play_circle_btn(
    ui: &mut Ui,
    assets: &mut Assets,
    center: Vec2,
    radius: f32,
    is_playing: bool,
    is_loading: bool,
    hovered: bool,
) {
    let icon = if is_playing {
        AppIcon::Pause
    } else {
        AppIcon::Play
    };
    let icon_id = assets.icon_id(ui.ctx, icon);
    let bg = if hovered { SC_ORANGE_HOVER } else { SC_ORANGE };
    let r = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    {
        let mut p = ui.painter();
        p.shadow(
            r.translate(vec2(0.0, 2.0)),
            Corner::Capsule,
            10.0,
            Color::black(0.42),
        );
        p.fill(r, Corner::Capsule, bg);
        if !is_loading {
            let icon_sz = radius * 0.92;
            let ir = Rect::from_center_size(center, Vec2::splat(icon_sz));
            p.image(ir, 0.0, icon_id, FULL_UV, Color::WHITE);
        }
    }
    if is_loading {
        paint_circle_spinner(ui, center, (radius * 0.46).max(6.0), Color::WHITE);
    }
}

/// Paints a dark smoked Lock circle for DRM-protected unavailable Go+ tracks.
pub fn paint_lock_circle_btn(
    ui: &mut Ui,
    assets: &mut Assets,
    center: Vec2,
    radius: f32,
    hovered: bool,
) {
    let icon_id = assets.icon_id(ui.ctx, AppIcon::LOCK);
    let r = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    let bg = if hovered {
        rgba8(24, 24, 32, 232)
    } else {
        rgba8(12, 12, 16, 214)
    };
    let mut p = ui.painter();
    p.shadow(
        r.translate(vec2(0.0, 2.0)),
        Corner::Capsule,
        8.0,
        Color::black(0.45),
    );
    p.fill(r, Corner::Capsule, bg);
    p.stroke(
        r,
        Corner::Capsule,
        1.0,
        if hovered {
            SC_ORANGE.alpha(0.65)
        } else {
            rgba8(255, 255, 255, 42)
        },
    );
    let ir = Rect::from_center_size(center, Vec2::splat(radius * 0.96));
    p.image(
        ir,
        0.0,
        icon_id,
        FULL_UV,
        if hovered { SC_ORANGE } else { rgba8(225, 225, 235, 235) },
    );
}

/// Crisp SoundCloud verified checkmark badge using Lucide `Icon::Check`.
pub fn paint_verified_badge(ui: &mut Ui, assets: &mut Assets, center: Vec2, radius: f32) {
    let icon_id = assets.icon_id(ui.ctx, AppIcon::Check);
    let r = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    let mut p = ui.painter();
    p.fill(r, Corner::Capsule, SC_VERIFIED_BLUE);
    let ir = Rect::from_center_size(center, Vec2::splat(radius * 1.3));
    p.image(ir, 0.0, icon_id, FULL_UV, Color::WHITE);
}

/// Spring-animated segmented control backed by `rust_glass::Segmented`.
pub fn show_segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut idx = options
        .iter()
        .position(|(v, _)| *v == *current)
        .unwrap_or(0);
    let labels: Vec<&str> = options.iter().map(|(_, l)| *l).collect();
    let resp = ui.add(Segmented::new(&mut idx, &labels).fit());
    if resp.hovered {
        ui.ctx.set_cursor_pointer();
    }
    if resp.changed && idx < options.len() {
        *current = options[idx].0;
        return true;
    }
    false
}

/// Styled Liquid Glass `TextEdit` that tracks focus for global shortcut suppression AND attaches
/// a right-click Paste / Copy / Clear Liquid Glass context menu.
#[allow(clippy::too_many_arguments)]
pub fn text_field(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    width: f32,
    password: bool,
    i18n: I18n,
    any_text_focused: &mut bool,
) -> Response {
    let mut edit = TextEdit::new(text)
        .hint(hint)
        .width(width)
        .style(style_body());
    if password {
        edit = edit.password();
    }
    let resp = ui.add(edit);
    if resp.focused {
        *any_text_focused = true;
    }

    // Right-click context menu for Paste / Copy / Clear
    let paste_lbl = i18n.t("Вставить", "Paste");
    let copy_lbl = i18n.t("Копировать", "Copy");
    let clear_lbl = i18n.t("Очистить", "Clear");
    let mut close_menu = false;
    ContextMenu::new(&resp).show(ui.ctx, |ui| {
        if ui
            .add(MenuItem::new(paste_lbl).icon(rust_glass::Icon::Copy))
            .clicked
        {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                if let Ok(clip) = cb.get_text() {
                    let clean: String = clip.chars().filter(|c| !c.is_control()).collect();
                    text.push_str(&clean);
                }
            }
            close_menu = true;
        }
        if !password && !text.is_empty() {
            if ui
                .add(MenuItem::new(copy_lbl).icon(rust_glass::Icon::Copy))
                .clicked
            {
                ui.ctx.copy_text(text.clone());
                close_menu = true;
            }
        }
        if !text.is_empty() {
            ui.separator();
            if ui
                .add(
                    MenuItem::new(clear_lbl)
                        .icon(rust_glass::Icon::Trash)
                        .destructive(),
                )
                .clicked
            {
                text.clear();
                close_menu = true;
            }
        }
    });
    if close_menu {
        ContextMenu::close(ui.ctx, &resp);
    }

    resp
}

/// Pure edge-to-edge artwork tile with smooth fade-in and `Pointer` cursor (zero overlay stickers).
pub fn paint_artwork(
    ui: &mut Ui,
    images: &mut ImageCache,
    url: Option<&str>,
    size: Vec2,
    corner: f32,
    pal: &SoundCloudPalette,
) -> (Rect, Response) {
    paint_artwork_with_offset(ui, images, url, size, corner, pal, Vec2::ZERO, 1.0)
}

/// Artwork tile supporting smooth hover lift (`offset`) and dimmed opacity (for DRM tracks).
#[allow(clippy::too_many_arguments)]
pub fn paint_artwork_with_offset(
    ui: &mut Ui,
    images: &mut ImageCache,
    url: Option<&str>,
    size: Vec2,
    corner: f32,
    pal: &SoundCloudPalette,
    offset: Vec2,
    opacity: f32,
) -> (Rect, Response) {
    let resp = ui.allocate_response(size, Sense::Click);
    if resp.hovered {
        ui.ctx.set_cursor_pointer();
    }
    let r = resp.rect.translate(offset);
    let tex_info = url.and_then(|u| images.get_or_load(u).map(|t| (t.id, t.loaded_at)));

    if let Some((img_id, loaded_at)) = tex_info {
        let age = ((ui.ctx.time - loaded_at) as f32).clamp(0.0, 0.22);
        let alpha = (age / 0.22).clamp(0.0, 1.0);
        if alpha < 0.999 {
            ui.ctx.request_repaint();
        }
        let mut p = ui.painter();
        p.fill(r, corner, pal.surface_elevated);
        p.image(r, corner, img_id, FULL_UV, Color::WHITE.alpha(alpha * opacity));
    } else {
        let monogram = ui.layout_text(
            "SC",
            &TextStyle::new((r.width() * 0.22).clamp(FONT_SMALL, 24.0)).weight(Weight::Semibold),
        );
        let mut p = ui.painter();
        p.fill(r, corner, pal.surface_elevated);
        p.text_centered(r, &monogram, pal.text_muted.fade(0.55 * opacity), 1.0);
    }

    (r, resp)
}

/// Renders any `HomeCardItem` (`Playlist`, `Track`, or `User`) cleanly for Home shelves & Recently Played.
pub fn show_home_card_item(
    ui: &mut Ui,
    item: &HomeCardItem,
    ctx: &mut SharedUiContext<'_>,
    context_tracks: Option<Vec<Track>>,
    actions: &mut Vec<AppAction>,
) {
    match item {
        HomeCardItem::Playlist(pl) => show_square_playlist_card(ui, pl, ctx, actions),
        HomeCardItem::Track(tr) => show_square_track_card(ui, tr, ctx, context_tracks, actions),
        HomeCardItem::User(u) => show_user_card(ui, u, ctx, actions),
    }
}

/// Editorial SoundCloud Stream Track Item: zero nested card cages, crisp hairline rhythm,
/// plain typographic metadata, GPU waveform, smooth hover, DRM lock state, and Liquid Glass actions.
pub fn show_stream_track_card(
    ui: &mut Ui,
    track: &Track,
    reposted_by: Option<&User>,
    comments: &[Comment],
    ctx: &mut SharedUiContext<'_>,
    context_queue: Option<Vec<Track>>,
    actions: &mut Vec<AppAction>,
) {
    let is_active = ctx.current_track_id == Some(track.id);
    let is_playing = is_active && *ctx.playback_status == PlaybackStatus::Playing;
    let is_loading = is_active && *ctx.playback_status == PlaybackStatus::Loading;
    let is_liked = ctx.liked_tracks.contains(&track.id);
    let is_reposted = ctx.reposted_tracks.contains(&track.id);
    let unavailable = track_unavailable_reason(track, ctx).map(str::to_string);
    let is_unavailable = unavailable.is_some();

    if !ctx.waveforms.contains_key(&track.id) {
        if let Some(ref wurl) = track.waveform_url {
            actions.push(AppAction::RequestWaveform(track.id, wurl.clone()));
        }
    }

    if let Some(rep_user) = reposted_by {
        ui.horizontal(|ui| {
            ui.spacing = 6.0;
            let ic_r = ui.allocate(Vec2::splat(14.0));
            ctx.assets
                .paint_icon(ui, ic_r, AppIcon::REPOST, ctx.pal.text_muted);
            let txt = format!(
                "{} {}",
                rep_user.display_name(),
                ctx.i18n.t("сделал репост", "reposted")
            );
            if clickable_text(
                ui,
                &txt,
                style_small(),
                ctx.pal.text_muted,
                Some(ctx.pal.text_primary),
                true,
            )
            .clicked
            {
                actions.push(AppAction::OpenUser(rep_user.clone()));
            }
        });
        ui.space(4.0);
    }

    let total_w = ui.available_width().max(320.0);
    let art_sz = 140.0;
    let gap = 16.0;
    let right_w = (total_w - art_sz - gap).max(180.0);

    ui.horizontal(|ui| {
        ui.spacing = gap;

        // Left: Pure 140x140 artwork with animated hover play/lock overlay
        ui.vertical(art_sz, |ui| {
            let art_url = track.artwork_500();
            let art_opacity = if is_unavailable { 0.56 } else { 1.0 };
            let (art_rect, art_resp) = paint_artwork_with_offset(
                ui,
                ctx.images,
                art_url.as_deref(),
                Vec2::splat(art_sz),
                10.0,
                ctx.pal,
                Vec2::ZERO,
                art_opacity,
            );
            let hov_t = ui.ctx.animate_bool(
                art_resp.id.with("hov"),
                art_resp.hovered || is_active || is_unavailable,
                Tuning::SNAP,
            );
            if is_unavailable {
                ui.painter().fill(art_rect, 10.0, Color::black(0.32));
                paint_lock_circle_btn(
                    ui,
                    ctx.assets,
                    art_rect.center(),
                    21.0 + if art_resp.hovered { 1.5 } else { 0.0 },
                    art_resp.hovered,
                );
            } else if hov_t > 0.02 {
                let scrim = Color::black(if art_resp.hovered {
                    0.44 * hov_t
                } else {
                    0.22 * hov_t
                });
                ui.painter().fill(art_rect, 10.0, scrim);
                paint_play_circle_btn(
                    ui,
                    ctx.assets,
                    art_rect.center(),
                    18.0 + hov_t * 6.5,
                    is_playing,
                    is_loading,
                    art_resp.hovered,
                );
            }
            if art_resp.clicked {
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
                        context_queue: context_queue.clone(),
                    });
                }
            }
        });

        // Right: Header + Waveform + Action Strip
        ui.vertical(right_w, |ui| {
            ui.spacing = 6.0;

            // Header row: Play/Lock circle + Artist/Title + Right-aligned timestamp/duration
            let header_r = ui.allocate(vec2(right_w, 42.0));
            ui.row_in_rect(ui.make_id(("tr_hdr", track.id)), header_r, |ui| {
                ui.spacing = 10.0;
                let play_resp = ui.allocate_response(Vec2::splat(38.0), Sense::Click);
                if play_resp.hovered {
                    ui.ctx.set_cursor_pointer();
                }
                if is_unavailable {
                    paint_lock_circle_btn(
                        ui,
                        ctx.assets,
                        play_resp.rect.center(),
                        18.5,
                        play_resp.hovered,
                    );
                } else {
                    let phov = ui.ctx.animate_bool(
                        play_resp.id.with("ph"),
                        play_resp.hovered,
                        Tuning::PRESS,
                    );
                    paint_play_circle_btn(
                        ui,
                        ctx.assets,
                        play_resp.rect.center(),
                        18.0 + phov * 1.4,
                        is_playing,
                        is_loading,
                        play_resp.hovered,
                    );
                }
                if play_resp.clicked {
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
                            context_queue: context_queue.clone(),
                        });
                    }
                }

                let meta_w = (right_w - 38.0 - 10.0 - 130.0).max(120.0);
                ui.vertical(meta_w, |ui| {
                    ui.spacing = 2.0;
                    let sub_r = ui.allocate(vec2(meta_w, 17.0));
                    ui.row_in_rect(ui.make_id(("tr_sub", track.id)), sub_r, |ui| {
                        ui.spacing = 6.0;
                        if clickable_text(
                            ui,
                            track.artist_name(),
                            style_small(),
                            ctx.pal.text_secondary,
                            Some(ctx.pal.text_primary),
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
                            let lr = ui.allocate(Vec2::splat(13.0));
                            ctx.assets.paint_icon(ui, lr, AppIcon::LOCK, SC_DANGER);
                            static_text(
                                ui,
                                ctx.i18n.t("Недоступно (DRM)", "Unavailable (DRM)"),
                                style_small_bold(),
                                SC_DANGER,
                            );
                        } else if track.is_go_plus_track() {
                            let go_lbl = if track.is_snipped_only() && !ctx.is_authenticated {
                                "· Go+ preview"
                            } else {
                                "· Go+"
                            };
                            static_text(ui, go_lbl, style_small_bold(), SC_ORANGE);
                        }
                        if !is_unavailable {
                            if let Some(ref genre) = track.genre {
                                if !genre.trim().is_empty() {
                                    static_text(
                                        ui,
                                        &format!("· {}", genre),
                                        style_small().truncate((meta_w * 0.35).max(50.0)),
                                        ctx.pal.text_muted,
                                    );
                                }
                            }
                        }
                    });

                    let title_col = if is_unavailable {
                        ctx.pal.text_muted
                    } else if is_active {
                        SC_ORANGE
                    } else {
                        ctx.pal.text_primary
                    };
                    if clickable_text(
                        ui,
                        &track.title,
                        style_body_bold().truncate(meta_w),
                        title_col,
                        Some(SC_ORANGE_HOVER),
                        false,
                    )
                    .clicked
                    {
                        actions.push(AppAction::OpenTrack(track.clone()));
                    }
                });

                ui.spacer();

                let mut time_parts = Vec::new();
                if let Some(ref created) = track.created_at {
                    time_parts.push(format_relative_time(created, ctx.i18n.lang));
                }
                time_parts.push(format_duration_ms(track.effective_duration_ms()));
                static_text(
                    ui,
                    &time_parts.join(" · "),
                    style_small(),
                    ctx.pal.text_muted,
                );
            });

            // Waveform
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
                58.0,
                ctx.waveform_style,
                ctx.pal,
                comments,
                false,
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

            // Borderless Lucide action strip
            let act_r = ui.allocate(vec2(right_w, 26.0));
            ui.row_in_rect(ui.make_id(("tr_act", track.id)), act_r, |ui| {
                ui.spacing = 14.0;

                let like_txt = track
                    .likes_count
                    .map(format_count)
                    .unwrap_or_else(|| ctx.i18n.t("Нравится", "Like").to_string());
                if subtle_icon_action(
                    ui,
                    ctx.assets,
                    if is_liked {
                        AppIcon::HeartFilled
                    } else {
                        AppIcon::Heart
                    },
                    &like_txt,
                    is_liked,
                    ctx.pal,
                ) {
                    actions.push(AppAction::ToggleLikeTrack(track.clone()));
                }

                let rep_txt = track
                    .reposts_count
                    .map(format_count)
                    .unwrap_or_else(|| ctx.i18n.t("Репост", "Repost").to_string());
                if subtle_icon_action(
                    ui,
                    ctx.assets,
                    AppIcon::REPOST,
                    &rep_txt,
                    is_reposted,
                    ctx.pal,
                ) {
                    actions.push(AppAction::ToggleRepostTrack(track.clone()));
                }

                if subtle_icon_action(
                    ui,
                    ctx.assets,
                    AppIcon::QUEUE,
                    ctx.i18n.t("В очередь", "Queue"),
                    false,
                    ctx.pal,
                ) {
                    actions.push(AppAction::AddToQueue(track.clone()));
                }

                if subtle_icon_action(
                    ui,
                    ctx.assets,
                    AppIcon::Plus,
                    ctx.i18n.t("В плейлист", "Playlist"),
                    false,
                    ctx.pal,
                ) {
                    actions.push(AppAction::OpenAddToPlaylist(track.clone()));
                }

                if let Some(ref link) = track.permalink_url {
                    if is_unavailable {
                        if subtle_icon_action(
                            ui,
                            ctx.assets,
                            AppIcon::ExternalLink,
                            ctx.i18n.t("Открыть в браузере", "Open in browser"),
                            true,
                            ctx.pal,
                        ) {
                            actions.push(AppAction::OpenExternalUrl(link.clone()));
                        }
                    } else if subtle_icon_action(
                        ui,
                        ctx.assets,
                        AppIcon::Share2,
                        ctx.i18n.t("Ссылка", "Share"),
                        false,
                        ctx.pal,
                    ) {
                        actions.push(AppAction::CopyToClipboard(link.clone()));
                    }
                }

                ui.spacer();

                if let Some(plays) = track.playback_count {
                    let pr = ui.allocate(Vec2::splat(13.0));
                    ctx.assets
                        .paint_icon(ui, pr, AppIcon::Play, ctx.pal.text_muted);
                    static_text(ui, &format_count(plays), style_small(), ctx.pal.text_muted);
                }
                if let Some(comments_cnt) = track.comment_count {
                    let clbl = format!(
                        "{} {}",
                        format_count(comments_cnt),
                        ctx.i18n.t("комм.", "comments")
                    );
                    if clickable_text(
                        ui,
                        &clbl,
                        style_small(),
                        ctx.pal.text_muted,
                        Some(ctx.pal.text_primary),
                        true,
                    )
                    .clicked
                    {
                        actions.push(AppAction::OpenTrack(track.clone()));
                    }
                }
            });
        });
    });

    ui.space(12.0);
    hairline_divider(ui, ctx.pal);
}

/// Compact track row used in Playlists, History, Home Sidebar, and Related tracks.
pub fn show_compact_track_row(
    ui: &mut Ui,
    index: Option<usize>,
    track: &Track,
    ctx: &mut SharedUiContext<'_>,
    context_queue: Option<Vec<Track>>,
    actions: &mut Vec<AppAction>,
) {
    let is_active = ctx.current_track_id == Some(track.id);
    let is_playing = is_active && *ctx.playback_status == PlaybackStatus::Playing;
    let is_loading = is_active && *ctx.playback_status == PlaybackStatus::Loading;
    let is_liked = ctx.liked_tracks.contains(&track.id);
    let unavailable = track_unavailable_reason(track, ctx).map(str::to_string);
    let is_unavailable = unavailable.is_some();

    let row_w = ui.available_width().max(200.0);
    let row_rect = ui.allocate(vec2(row_w, 54.0));
    let row_id = ui.make_id(("compact_tr", track.id, index));
    let row_hovered = ui
        .ctx
        .input
        .pointer
        .map(|pt| row_rect.contains(pt))
        .unwrap_or(false);
    let row_hov = ui
        .ctx
        .animate_bool(row_id.with("rhov"), row_hovered, Tuning::SNAP);

    if is_active {
        ui.painter()
            .fill(row_rect, 10.0, SC_ORANGE.alpha(0.14));
    } else if row_hov > 0.02 {
        ui.painter().fill(
            row_rect,
            10.0,
            if ctx.pal.is_dark {
                Color::white(0.05 * row_hov)
            } else {
                Color::black(0.04 * row_hov)
            },
        );
    }

    let inner = row_rect.shrink2(vec2(8.0, 5.0));
    ui.row_in_rect(row_id, inner, |ui| {
        ui.spacing = 10.0;

        if let Some(idx) = index {
            let nr = ui.allocate(vec2(24.0, 42.0));
            let l = ui.layout_text(&(idx + 1).to_string(), &style_small());
            ui.painter().text_centered(
                nr,
                &l,
                if is_active {
                    SC_ORANGE
                } else {
                    ctx.pal.text_muted
                },
                1.0,
            );
        }

        let art_url = track.artwork_200();
        let (art_rect, art_resp) = paint_artwork_with_offset(
            ui,
            ctx.images,
            art_url.as_deref(),
            Vec2::splat(42.0),
            7.0,
            ctx.pal,
            Vec2::ZERO,
            if is_unavailable { 0.52 } else { 1.0 },
        );
        let hov = ui.ctx.animate_bool(
            art_resp.id.with("chov"),
            art_resp.hovered || row_hovered || is_active,
            Tuning::SNAP,
        );
        if is_unavailable {
            ui.painter().fill(art_rect, 7.0, Color::black(0.36));
            paint_lock_circle_btn(ui, ctx.assets, art_rect.center(), 13.0, art_resp.hovered);
        } else if hov > 0.02 {
            ui.painter().fill(art_rect, 7.0, Color::black(0.45 * hov));
            paint_play_circle_btn(
                ui,
                ctx.assets,
                art_rect.center(),
                10.0 + hov * 3.2,
                is_playing,
                is_loading,
                art_resp.hovered,
            );
        }
        if art_resp.clicked {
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
                    context_queue: context_queue.clone(),
                });
            }
        }

        let fixed_right = 114.0;
        let fixed_left = 42.0 + 10.0 + if index.is_some() { 34.0 } else { 0.0 };
        let text_w = (inner.width() - fixed_left - fixed_right).max(80.0);

        ui.vertical(text_w, |ui| {
            ui.spacing = 2.0;
            let title_resp = clickable_text(
                ui,
                &track.title,
                style_body_bold().truncate(text_w),
                if is_unavailable {
                    ctx.pal.text_muted
                } else if is_active {
                    SC_ORANGE
                } else {
                    ctx.pal.text_primary
                },
                Some(SC_ORANGE_HOVER),
                false,
            );
            if title_resp.double_clicked {
                if let Some(ref reason) = unavailable {
                    actions.push(AppAction::ShowTrackUnavailable {
                        track: track.clone(),
                        reason: reason.clone(),
                    });
                } else {
                    actions.push(AppAction::PlayTrack {
                        track: track.clone(),
                        context_queue: context_queue.clone(),
                    });
                }
            } else if title_resp.clicked {
                actions.push(AppAction::OpenTrack(track.clone()));
            }

            if is_unavailable {
                let sub_r = ui.allocate(vec2(text_w, 17.0));
                ui.row_in_rect(row_id.with("unav_sub"), sub_r, |ui| {
                    ui.spacing = 5.0;
                    let lr = ui.allocate(Vec2::splat(12.0));
                    ctx.assets.paint_icon(ui, lr, AppIcon::LOCK, SC_DANGER);
                    static_text(
                        ui,
                        &format!(
                            "{} · {}",
                            ctx.i18n.t("Недоступно (DRM)", "Unavailable (DRM)"),
                            track.artist_name()
                        ),
                        style_small().truncate((text_w - 18.0).max(40.0)),
                        SC_DANGER.lerp(ctx.pal.text_muted, 0.3),
                    );
                });
            } else {
                let artist_lbl = if track.is_go_plus_track() {
                    format!("{} · Go+", track.artist_name())
                } else {
                    track.artist_name().to_string()
                };
                if clickable_text(
                    ui,
                    &artist_lbl,
                    style_small().truncate(text_w),
                    ctx.pal.text_secondary,
                    Some(ctx.pal.text_primary),
                    true,
                )
                .clicked
                {
                    if let Some(ref u) = track.user {
                        actions.push(AppAction::OpenUser(u.clone()));
                    }
                }
            }
        });

        ui.spacer();

        if icon_button_png(
            ui,
            ctx.assets,
            if is_liked {
                AppIcon::HeartFilled
            } else {
                AppIcon::Heart
            },
            Vec2::splat(26.0),
            14.0,
            if is_liked {
                SC_ORANGE
            } else {
                ctx.pal.text_muted
            },
            SC_ORANGE,
            ctx.pal.surface_hover,
            true,
        )
        .clicked
        {
            actions.push(AppAction::ToggleLikeTrack(track.clone()));
        }

        if icon_button_png(
            ui,
            ctx.assets,
            AppIcon::Plus,
            Vec2::splat(26.0),
            14.0,
            ctx.pal.text_muted,
            ctx.pal.text_primary,
            ctx.pal.surface_hover,
            true,
        )
        .clicked
        {
            actions.push(AppAction::AddToQueue(track.clone()));
        }

        static_text(
            ui,
            &format_duration_ms(track.effective_duration_ms()),
            style_small(),
            ctx.pal.text_muted,
        );
    });
}

/// Compact SoundCloud sidebar playlist / album row (used in Track Detail "In playlists" & "In albums"):
/// - Clicking the orange play circle starts/toggles playlist playback immediately without navigating.
/// - Clicking the playlist title or artwork outside the play circle opens Playlist Detail.
/// - Clicking the creator name opens their profile.
pub fn show_compact_playlist_row(
    ui: &mut Ui,
    playlist: &Playlist,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let pl_key = playlist_active_key(playlist);
    let is_active_pl = ctx.active_playlist_key == Some(pl_key.as_str());
    let is_loading_pl = ctx.loading_playlist_key == Some(pl_key.as_str())
        || (is_active_pl && *ctx.playback_status == PlaybackStatus::Loading);
    let is_playing_pl = is_active_pl && *ctx.playback_status == PlaybackStatus::Playing;

    let row_w = ui.available_width().max(200.0);
    let row_rect = ui.allocate(vec2(row_w, 56.0));
    let row_id = ui.make_id(("compact_pl", &pl_key));
    let row_hovered = ui
        .ctx
        .input
        .pointer
        .map(|pt| row_rect.contains(pt))
        .unwrap_or(false);
    let row_hov = ui
        .ctx
        .animate_bool(row_id.with("rhov"), row_hovered, Tuning::SNAP);

    if is_active_pl {
        ui.painter()
            .fill(row_rect, 10.0, SC_ORANGE.alpha(0.14));
    } else if row_hov > 0.02 {
        ui.painter().fill(
            row_rect,
            10.0,
            if ctx.pal.is_dark {
                Color::white(0.05 * row_hov)
            } else {
                Color::black(0.04 * row_hov)
            },
        );
    }

    let inner = row_rect.shrink2(vec2(8.0, 6.0));
    ui.row_in_rect(row_id, inner, |ui| {
        ui.spacing = 10.0;

        let art_url = playlist.artwork_200();
        let (art_rect, art_resp) = paint_artwork_with_offset(
            ui,
            ctx.images,
            art_url.as_deref(),
            Vec2::splat(44.0),
            7.0,
            ctx.pal,
            Vec2::ZERO,
            1.0,
        );
        let hov = ui.ctx.animate_bool(
            art_resp.id.with("phov"),
            art_resp.hovered || row_hovered || is_active_pl || is_loading_pl,
            Tuning::SNAP,
        );
        let play_center = art_rect.center();
        let play_radius = 10.5 + hov * 3.0;
        let pointer_on_play_btn = art_resp.hovered
            && ui
                .ctx
                .input
                .pointer
                .map(|pt| (pt - play_center).length() <= play_radius)
                .unwrap_or(false);

        if hov > 0.02 {
            ui.painter().fill(art_rect, 7.0, Color::black(0.42 * hov));
            paint_play_circle_btn(
                ui,
                ctx.assets,
                play_center,
                play_radius + if pointer_on_play_btn { 1.0 } else { 0.0 },
                is_playing_pl,
                is_loading_pl,
                pointer_on_play_btn,
            );
        }
        if art_resp.clicked {
            let clicked_play = art_resp
                .pointer
                .or(ui.ctx.input.pointer)
                .map(|pt| (pt - play_center).length() <= play_radius)
                .unwrap_or(false);
            if clicked_play {
                if is_active_pl {
                    actions.push(AppAction::TogglePlayPause);
                } else {
                    actions.push(AppAction::PlayPlaylistImmediately(playlist.clone()));
                }
            } else {
                actions.push(AppAction::OpenPlaylist(playlist.clone()));
            }
        }

        let likes = playlist.likes_count.unwrap_or(0);
        let right_stat_w = if likes > 0 { 66.0 } else { 58.0 };
        let text_w = (inner.width() - 44.0 - 10.0 - right_stat_w - 8.0).max(80.0);

        ui.vertical(text_w, |ui| {
            ui.spacing = 2.0;

            if clickable_text(
                ui,
                playlist.display_title(),
                style_body_bold().truncate(text_w),
                if is_active_pl {
                    SC_ORANGE
                } else {
                    ctx.pal.text_primary
                },
                Some(SC_ORANGE_HOVER),
                false,
            )
            .clicked
            {
                actions.push(AppAction::OpenPlaylist(playlist.clone()));
            }

            let meta_r = ui.allocate(vec2(text_w, 17.0));
            ui.row_in_rect(row_id.with("meta"), meta_r, |ui| {
                ui.spacing = 5.0;
                let creator_max_w = if playlist.count() > 0 {
                    (text_w * 0.62).max(52.0)
                } else {
                    text_w
                };
                if clickable_text(
                    ui,
                    playlist.creator_name(),
                    style_small().truncate(creator_max_w),
                    ctx.pal.text_secondary,
                    Some(ctx.pal.text_primary),
                    true,
                )
                .clicked
                {
                    if let Some(ref u) = playlist.user {
                        actions.push(AppAction::OpenUser(u.clone()));
                    }
                }
                if playlist.count() > 0 {
                    static_text(
                        ui,
                        &format!(
                            "· {} {}",
                            playlist.count(),
                            ctx.i18n.t("тр.", "tracks")
                        ),
                        style_small().truncate((text_w - creator_max_w - 6.0).max(36.0)),
                        ctx.pal.text_muted,
                    );
                }
            });
        });

        ui.spacer();

        if likes > 0 {
            let hr = ui.allocate(Vec2::splat(12.0));
            ctx.assets
                .paint_icon(ui, hr, AppIcon::Heart, ctx.pal.text_muted);
            static_text(ui, &format_count(likes), style_small(), ctx.pal.text_muted);
        } else if let Some(reposts) = playlist.reposts_count.filter(|&c| c > 0) {
            let rr = ui.allocate(Vec2::splat(12.0));
            ctx.assets
                .paint_icon(ui, rr, AppIcon::REPOST, ctx.pal.text_muted);
            static_text(
                ui,
                &format_count(reposts),
                style_small(),
                ctx.pal.text_muted,
            );
        }
    });
}

/// Square track tile with smooth hover lift, shadow bloom, smooth play/lock overlay, and DRM state.
pub fn show_square_track_card(
    ui: &mut Ui,
    track: &Track,
    ctx: &mut SharedUiContext<'_>,
    context_queue: Option<Vec<Track>>,
    actions: &mut Vec<AppAction>,
) {
    let is_active = ctx.current_track_id == Some(track.id);
    let is_playing = is_active && *ctx.playback_status == PlaybackStatus::Playing;
    let is_loading = is_active && *ctx.playback_status == PlaybackStatus::Loading;
    let unavailable = track_unavailable_reason(track, ctx).map(str::to_string);
    let is_unavailable = unavailable.is_some();
    let card_w = 172.0;

    ui.vertical(card_w, |ui| {
        ui.spacing = 6.0;
        let card_id = ui.make_id(("sq_tr_card", track.id));
        let prev_hov: bool = ui.ctx.get(card_id.with("h"));
        let hov_t = ui.ctx.animate_bool(
            card_id.with("lift"),
            prev_hov || is_active,
            Tuning::SMOOTH,
        );
        let lift_y = -3.5 * if prev_hov { hov_t } else { 0.0 };

        let art_url = track.artwork_500();
        let (art_rect, art_resp) = paint_artwork_with_offset(
            ui,
            ctx.images,
            art_url.as_deref(),
            Vec2::splat(card_w),
            12.0,
            ctx.pal,
            vec2(0.0, lift_y),
            if is_unavailable { 0.56 } else { 1.0 },
        );
        ui.ctx.set(card_id.with("h"), art_resp.hovered);

        if hov_t > 0.02 && prev_hov {
            ui.painter().shadow(
                art_rect.translate(vec2(0.0, 6.0)),
                12.0,
                16.0,
                Color::black(0.36 * hov_t),
            );
        }

        if is_unavailable {
            ui.painter().fill(art_rect, 12.0, Color::black(0.34));
            paint_lock_circle_btn(
                ui,
                ctx.assets,
                art_rect.center(),
                22.0 + if art_resp.hovered { 2.0 } else { 0.0 },
                art_resp.hovered,
            );
        } else if hov_t > 0.02 {
            ui.painter().fill(
                art_rect,
                12.0,
                Color::black(if art_resp.hovered {
                    0.42 * hov_t
                } else {
                    0.22 * hov_t
                }),
            );
            paint_play_circle_btn(
                ui,
                ctx.assets,
                art_rect.center(),
                18.0 + hov_t * 8.5,
                is_playing,
                is_loading,
                art_resp.hovered,
            );
        }
        if art_resp.clicked {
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
                    context_queue,
                });
            }
        }

        if clickable_text(
            ui,
            &track.title,
            style_body_bold().truncate(card_w),
            if is_unavailable {
                ctx.pal.text_muted
            } else if is_active {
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

        if is_unavailable {
            let sr = ui.allocate(vec2(card_w, 17.0));
            ui.row_in_rect(card_id.with("unav"), sr, |ui| {
                ui.spacing = 4.0;
                let lr = ui.allocate(Vec2::splat(12.0));
                ctx.assets.paint_icon(ui, lr, AppIcon::LOCK, SC_DANGER);
                static_text(
                    ui,
                    ctx.i18n.t("Недоступно (DRM)", "Unavailable (DRM)"),
                    style_small().truncate(card_w - 18.0),
                    SC_DANGER,
                );
            });
        } else {
            let sub = if track.is_go_plus_track() {
                format!("{} · Go+", track.artist_name())
            } else {
                track.artist_name().to_string()
            };
            if clickable_text(
                ui,
                &sub,
                style_small().truncate(card_w),
                ctx.pal.text_secondary,
                Some(ctx.pal.text_primary),
                true,
            )
            .clicked
            {
                if let Some(ref u) = track.user {
                    actions.push(AppAction::OpenUser(u.clone()));
                }
            }
        }
    });
}

/// Canonical key identifying a playlist / album / system-playlist across cards and playback.
pub fn playlist_active_key(playlist: &Playlist) -> String {
    if let Some(urn) = playlist.effective_urn() {
        format!("urn:{urn}")
    } else if playlist.id != 0 {
        format!("id:{}", playlist.id)
    } else {
        format!("title:{}", playlist.display_title())
    }
}

#[derive(Clone, Copy, Default)]
struct CarouselScrollState {
    target_x: f32,
    content_w: f32,
}

/// Smoothly spring-animated SoundCloud-style horizontal card carousel with:
/// - Per-carousel target scroll offset animated via `ui.ctx.animate`
/// - Circular Liquid Glass `<` and `>` arrow buttons at left/right edges when overflow exists
///   (clicking scrolls smoothly by ~3–4 cards)
/// - Native `Shift + Mouse Wheel` and horizontal trackpad/wheel scrolling on hover
/// - Dynamic soft edge feathering on sides with hidden overflow
pub fn show_horizontal_carousel(
    ui: &mut Ui,
    id_source: impl std::hash::Hash,
    height: f32,
    pal: &SoundCloudPalette,
    content: impl FnOnce(&mut Ui),
) {
    let carousel_id = ui.make_id(("sc_h_carousel", id_source));
    let view_w = ui.available_width().max(120.0);
    let view = ui.allocate(vec2(view_w, height));

    let mut state: CarouselScrollState = ui.ctx.get(carousel_id);
    let max_scroll = (state.content_w - view_w).max(0.0);
    state.target_x = state.target_x.clamp(0.0, max_scroll);

    // Support Shift + Mouse Wheel (converted to `scroll.x` by rust-glass) & horizontal wheel/swipe
    let wheel = ui.scroll_wheel(carousel_id.with("wheel"), view, true, false);
    if wheel.x.abs() > 0.01 && max_scroll > 0.5 {
        state.target_x = (state.target_x - wheel.x).clamp(0.0, max_scroll);
        ui.ctx.request_repaint();
    }

    let anim_x = ui.ctx.animate(
        carousel_id.with("anim_x"),
        state.target_x,
        Tuning::new(0.28, 0.90),
    );
    let shown_x = (anim_x * ui.ctx.pixels_per_point).round() / ui.ctx.pixels_per_point;

    // Clipped & edge-feathered horizontal card strip
    let (old_clip, old_mask) = (ui.clip, ui.mask);
    let sides = Rect {
        min: vec2(view.min.x, view.min.y - 18.0),
        max: vec2(view.max.x, view.max.y + 18.0),
    };
    ui.clip = ui.clip.intersect(sides);
    let left_fade = if max_scroll > 1.0 {
        (anim_x / 24.0).clamp(0.0, 1.0) * 28.0
    } else {
        0.0
    };
    let right_fade = if max_scroll > 1.0 {
        ((max_scroll - anim_x) / 24.0).clamp(0.0, 1.0) * 28.0
    } else {
        0.0
    };
    if left_fade > 0.5 || right_fade > 0.5 {
        ui.mask = ui.painter().add_mask(
            sides,
            0.0,
            false,
            rust_glass::paint::Feather {
                left: left_fade,
                right: right_fade,
                top: 0.0,
                bottom: 0.0,
            },
        );
    }

    let body = Rect {
        min: vec2(view.min.x - shown_x, view.min.y),
        max: vec2(view.min.x - shown_x + 1.0e5, view.max.y),
    };
    let measured_w = ui.row_in_rect(carousel_id.with("row"), body, |ui| {
        ui.spacing = 16.0;
        content(ui);
        ui.used().width()
    });
    ui.clip = old_clip;
    ui.mask = old_mask;

    if (measured_w - state.content_w).abs() > 0.5 {
        state.content_w = measured_w;
        ui.ctx.request_repaint();
    }

    let max_scroll = (state.content_w - view_w).max(0.0);
    state.target_x = state.target_x.clamp(0.0, max_scroll);

    let can_left = state.target_x > 4.0;
    let can_right = max_scroll > 4.0 && state.target_x < max_scroll - 4.0;
    let left_vis = ui
        .ctx
        .animate_bool(carousel_id.with("l_vis"), can_left, Tuning::SMOOTH);
    let right_vis = ui
        .ctx
        .animate_bool(carousel_id.with("r_vis"), can_right, Tuning::SMOOTH);

    // Step by ~3–4 cards cleanly (172px card + 16px gap = 188px stride)
    let card_stride = 188.0;
    let cards_per_step = ((view_w / card_stride).floor().max(2.0) - 1.0).clamp(2.0, 4.0);
    let step = cards_per_step * card_stride;
    let arrow_y = view.min.y + 86.0;
    let btn_sz = Vec2::splat(38.0);

    if left_vis > 0.02 {
        let btn_rect = Rect::from_center_size(vec2(view.min.x + 21.0, arrow_y), btn_sz);
        if carousel_arrow_button(
            ui,
            carousel_id.with("btn_left"),
            btn_rect,
            rust_glass::Icon::ChevronLeft,
            left_vis,
            pal,
        ) {
            state.target_x = (state.target_x - step).max(0.0);
            ui.ctx.request_repaint();
        }
    }

    if right_vis > 0.02 {
        let btn_rect = Rect::from_center_size(vec2(view.max.x - 21.0, arrow_y), btn_sz);
        if carousel_arrow_button(
            ui,
            carousel_id.with("btn_right"),
            btn_rect,
            rust_glass::Icon::ChevronRight,
            right_vis,
            pal,
        ) {
            state.target_x = (state.target_x + step).min(max_scroll);
            ui.ctx.request_repaint();
        }
    }

    ui.ctx.set(carousel_id, state);
}

fn carousel_arrow_button(
    ui: &mut Ui,
    id: Id,
    rect_area: Rect,
    icon: rust_glass::Icon,
    vis: f32,
    pal: &SoundCloudPalette,
) -> bool {
    let interactive = vis > 0.20;
    let (draw_rect, scale, hov, clicked) = if interactive {
        let resp = ui.interact(id, rect_area, Sense::Click);
        if resp.hovered {
            ui.ctx.set_cursor_pointer();
        }
        let gel = PressEffect::update(ui.ctx, &resp, 0.85);
        let mut g = Glass::new(gel.rect, Corner::Capsule, ui.ctx.theme.thick)
            .presence(vis.clamp(0.0, 1.0));
        ui.ctx.prepare_glass(id.with("g"), &mut g, false);
        gel.apply(&mut g);
        ui.painter().glass(&g);
        (gel.rect, gel.scale, gel.hover, resp.clicked)
    } else {
        let mut g = Glass::new(rect_area, Corner::Capsule, ui.ctx.theme.thick)
            .presence(vis.clamp(0.0, 1.0));
        ui.ctx.prepare_glass(id.with("g"), &mut g, false);
        ui.painter().glass(&g);
        (rect_area, 1.0, 0.0, false)
    };

    let rim_col = if pal.is_dark {
        rgba8(255, 255, 255, 42)
            .lerp(SC_ORANGE.alpha(0.75), hov)
            .fade(vis)
    } else {
        rgba8(0, 0, 0, 28)
            .lerp(SC_ORANGE.alpha(0.75), hov)
            .fade(vis)
    };
    let fg = pal.text_primary.lerp(SC_ORANGE, hov).fade(vis);

    let mut p = ui.painter();
    p.stroke(draw_rect, Corner::Capsule, 1.0, rim_col);
    p.icon_with_stroke(draw_rect.center(), 18.0 * scale, icon, fg, 2.2);

    clicked
}

/// Square playlist / album / system-playlist tile with smooth hover lift & separated hit-testing:
/// - Clicking strictly on the center orange Play/Pause circle starts/toggles playback immediately
///   WITHOUT navigating away.
/// - Clicking anywhere else on the card (artwork outside circle or title) opens Playlist Detail
///   WITHOUT starting playback.
pub fn show_square_playlist_card(
    ui: &mut Ui,
    playlist: &Playlist,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let card_w = 172.0;
    let pl_key = playlist_active_key(playlist);
    let is_active_pl = ctx.active_playlist_key == Some(pl_key.as_str());
    let is_loading_pl = ctx.loading_playlist_key == Some(pl_key.as_str())
        || (is_active_pl && *ctx.playback_status == PlaybackStatus::Loading);
    let is_playing_pl = is_active_pl && *ctx.playback_status == PlaybackStatus::Playing;

    ui.vertical(card_w, |ui| {
        ui.spacing = 6.0;
        let card_id = ui.make_id(("sq_pl_card", &pl_key));
        let prev_hov: bool = ui.ctx.get(card_id.with("h"));
        let hov_t = ui.ctx.animate_bool(
            card_id.with("lift"),
            prev_hov || is_active_pl || is_loading_pl,
            Tuning::SMOOTH,
        );
        let lift_y = -3.5 * if prev_hov { hov_t } else { 0.0 };

        let art_url = playlist.artwork_500();
        let (art_rect, art_resp) = paint_artwork_with_offset(
            ui,
            ctx.images,
            art_url.as_deref(),
            Vec2::splat(card_w),
            12.0,
            ctx.pal,
            vec2(0.0, lift_y),
            1.0,
        );
        ui.ctx.set(card_id.with("h"), art_resp.hovered);

        let play_center = art_rect.center();
        let play_radius = 18.0 + hov_t * 8.0;
        let pointer_on_play_btn = art_resp.hovered
            && ui
                .ctx
                .input
                .pointer
                .map(|pt| (pt - play_center).length() <= play_radius)
                .unwrap_or(false);

        if hov_t > 0.02 {
            if prev_hov {
                ui.painter().shadow(
                    art_rect.translate(vec2(0.0, 6.0)),
                    12.0,
                    16.0,
                    Color::black(0.36 * hov_t),
                );
            }
            ui.painter().fill(
                art_rect,
                12.0,
                Color::black(if art_resp.hovered {
                    0.38 * hov_t
                } else {
                    0.22 * hov_t
                }),
            );
            let draw_radius = play_radius + if pointer_on_play_btn { 1.5 } else { 0.0 };
            paint_play_circle_btn(
                ui,
                ctx.assets,
                play_center,
                draw_radius,
                is_playing_pl,
                is_loading_pl,
                pointer_on_play_btn,
            );
        }
        if art_resp.clicked {
            let clicked_play_circle = art_resp
                .pointer
                .or(ui.ctx.input.pointer)
                .map(|pt| (pt - play_center).length() <= play_radius)
                .unwrap_or(false);
            if clicked_play_circle {
                if is_active_pl {
                    actions.push(AppAction::TogglePlayPause);
                } else {
                    actions.push(AppAction::PlayPlaylistImmediately(playlist.clone()));
                }
            } else {
                actions.push(AppAction::OpenPlaylist(playlist.clone()));
            }
        }

        if clickable_text(
            ui,
            playlist.display_title(),
            style_body_bold().truncate(card_w),
            if is_active_pl {
                SC_ORANGE
            } else {
                ctx.pal.text_primary
            },
            Some(SC_ORANGE_HOVER),
            false,
        )
        .clicked
        {
            actions.push(AppAction::OpenPlaylist(playlist.clone()));
        }

        let sub = if playlist.count() > 0 {
            format!(
                "{} · {} {}",
                playlist.creator_name(),
                playlist.count(),
                ctx.i18n.t("тр.", "tracks")
            )
        } else {
            playlist.creator_name().to_string()
        };
        static_text(
            ui,
            &sub,
            style_small().truncate(card_w),
            ctx.pal.text_secondary,
        );
    });
}

/// Smoked Liquid Glass artist tile with circular avatar, smooth hover lift & Follow action.
pub fn show_user_card(
    ui: &mut Ui,
    user: &User,
    ctx: &mut SharedUiContext<'_>,
    actions: &mut Vec<AppAction>,
) {
    let is_following = ctx.following_users.contains(&user.id);
    let card_w = 172.0;
    let card_id = ui.make_id(("user_card", user.id));
    let card_rect = ui.allocate(vec2(card_w, 224.0));
    let hovered = ui
        .ctx
        .input
        .pointer
        .map(|p| card_rect.contains(p))
        .unwrap_or(false);
    let hov_t = ui
        .ctx
        .animate_bool(card_id.with("lift"), hovered, Tuning::SMOOTH);
    let lifted_rect = card_rect.translate(vec2(0.0, -3.0 * hov_t));

    let mut g = Glass::new(lifted_rect, 16.0, glass_card_material(ctx.pal.is_dark));
    ui.ctx.prepare_glass(card_id.with("g"), &mut g, false);
    ui.painter().glass(&g);

    ui.in_rect(card_id, lifted_rect.shrink(14.0), |ui| {
        ui.align = Align::Center;
        ui.spacing = 6.0;

        let avatar = user.avatar_high_res();
        let (_, av_resp) = paint_artwork(
            ui,
            ctx.images,
            avatar.as_deref(),
            Vec2::splat(96.0),
            48.0,
            ctx.pal,
        );
        if av_resp.clicked {
            actions.push(AppAction::OpenUser(user.clone()));
        }

        if clickable_text(
            ui,
            user.display_name(),
            style_body_bold().truncate(card_w - 28.0),
            ctx.pal.text_primary,
            Some(SC_ORANGE_HOVER),
            false,
        )
        .clicked
        {
            actions.push(AppAction::OpenUser(user.clone()));
        }

        let followers = format!(
            "{} {}",
            format_count(user.followers_count.unwrap_or(0)),
            ctx.i18n.t("подписч.", "followers")
        );
        static_text(ui, &followers, style_small(), ctx.pal.text_muted);

        let btn_label = if is_following {
            ctx.i18n.t("Вы подписаны", "Following")
        } else {
            ctx.i18n.t("Подписаться", "Follow")
        };
        if action_button(
            ui,
            ctx.assets,
            btn_label,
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
    });
}

/// Borderless Lucide action button with smooth spring hover capsule & `Pointer` cursor.
pub fn subtle_icon_action(
    ui: &mut Ui,
    assets: &mut Assets,
    icon: AppIcon,
    label: &str,
    active: bool,
    pal: &SoundCloudPalette,
) -> bool {
    let style = style_small();
    let layout = ui.layout_text(label, &style);
    let w = 14.0 + 5.0 + layout.size.x + 8.0;
    let r = ui.allocate_response(vec2(w, 26.0), Sense::Click);
    if r.hovered {
        ui.ctx.set_cursor_pointer();
    }
    let hov = ui
        .ctx
        .animate_bool(r.id.with("shov"), r.hovered, Tuning::SNAP);
    let fg = if active {
        SC_ORANGE
    } else {
        pal.text_secondary.lerp(pal.text_primary, hov)
    };
    let icon_id = assets.icon_id(ui.ctx, icon);
    let mut p = ui.painter();
    if hov > 0.02 {
        p.fill(
            r.rect,
            Corner::Capsule,
            if pal.is_dark {
                Color::white(0.08 * hov)
            } else {
                Color::black(0.06 * hov)
            },
        );
    }
    let ir = Rect::from_center_size(
        vec2(r.rect.min.x + 11.0, r.rect.center().y),
        Vec2::splat(14.0),
    );
    p.image(ir, 0.0, icon_id, FULL_UV, fg);
    p.text(
        vec2(r.rect.min.x + 22.0, r.rect.center().y - layout.size.y * 0.5),
        &layout,
        fg,
    );
    r.clicked
}
