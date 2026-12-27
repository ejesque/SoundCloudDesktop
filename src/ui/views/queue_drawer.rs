use crate::assets::{Assets, Icon as AppIcon};
use crate::i18n::{I18n, format_duration_ms};
use crate::image_cache::ImageCache;
use crate::models::Track;
use crate::ui::actions::AppAction;
use crate::ui::components::{clickable_text, icon_button_png, paint_artwork, static_text};
use crate::ui::theme::{
    BAR_SIDE_MARGIN, NAVBAR_HEIGHT, NAVBAR_TOP_MARGIN, PLAYER_BAR_BOTTOM_MARGIN, PLAYER_BAR_HEIGHT,
    SC_ORANGE, SC_ORANGE_HOVER, SoundCloudPalette, hairline_divider, style_body, style_heading,
    style_small, style_small_bold,
};
use rust_glass::prelude::*;

/// Smoothly animated Floating Smoked Liquid Glass "Next Up" Queue Drawer that slides in/out
/// along the right edge cleanly between the floating navbar and floating player bar.
/// Call every frame so closing animates smoothly and stops repainting (0% CPU) once settled!
#[allow(clippy::too_many_arguments)]
pub fn show_queue_drawer(
    ctx: &mut Context,
    open: bool,
    queue: &[Track],
    current_index: Option<usize>,
    autoplay_related: &mut bool,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let open_t = ctx.animate_bool(
        Id::new("sc_queue_drawer_slide"),
        open,
        if open {
            Tuning::new(0.28, 0.86)
        } else {
            Tuning::new(0.22, 0.96)
        },
    );
    let k = open_t.clamp(0.0, 1.0);
    if k <= 0.005 && !open {
        return;
    }

    let screen = ctx.screen;
    let drawer_w = 352.0;
    let top = NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 10.0;
    let bottom = screen.max.y - PLAYER_BAR_HEIGHT - PLAYER_BAR_BOTTOM_MARGIN - 10.0;
    let slide_x = (1.0 - k) * (drawer_w + BAR_SIDE_MARGIN + 24.0);
    let drawer_rect = Rect {
        min: vec2(screen.max.x - drawer_w - BAR_SIDE_MARGIN + slide_x, top),
        max: vec2(
            screen.max.x - BAR_SIDE_MARGIN + slide_x,
            bottom.max(top + 160.0),
        ),
    };

    let thick = ctx.theme.thick;
    Panel::new("sc_queue_drawer", drawer_rect)
        .corner(Corner::Radius(20.0))
        .material(thick)
        .padding(16.0)
        .order(Order::Bar)
        .show(ctx, |ui| {
            ui.opacity = k;
            ui.enabled = open;
            let inner_w = ui.available_width();
            let hdr_r = ui.allocate(vec2(inner_w, 30.0));
            ui.row_in_rect("queue_hdr", hdr_r, |ui| {
                ui.spacing = 10.0;
                static_text(
                    ui,
                    i18n.t("Очередь", "Next up"),
                    style_heading(),
                    pal.text_primary,
                );
                ui.spacer();
                if !queue.is_empty()
                    && clickable_text(
                        ui,
                        i18n.t("Очистить", "Clear"),
                        style_small(),
                        pal.text_secondary,
                        Some(SC_ORANGE),
                        true,
                    )
                    .clicked
                {
                    actions.push(AppAction::ClearQueue);
                }
                if icon_button_png(
                    ui,
                    assets,
                    AppIcon::CLOSE,
                    Vec2::splat(26.0),
                    14.0,
                    pal.text_muted,
                    pal.text_primary,
                    pal.surface_hover,
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleQueueDrawer);
                }
            });

            ui.space(8.0);
            ui.add(
                Toggle::new(autoplay_related)
                    .label(i18n.t("Автоподбор похожих треков", "Autoplay related tracks"))
                    .tint(SC_ORANGE)
                    .scale(0.84),
            );
            ui.space(6.0);
            hairline_divider(ui, pal);
            ui.space(6.0);

            ScrollArea::new().id("queue_scroll").show(ui, |ui| {
                if queue.is_empty() {
                    ui.space(32.0);
                    ui.horizontal_centered(|ui| {
                        static_text(
                            ui,
                            i18n.t("Очередь пуста", "Queue is empty"),
                            style_body(),
                            pal.text_muted,
                        );
                    });
                    return;
                }

                for (i, tr) in queue.iter().enumerate() {
                    let is_cur = current_index == Some(i);
                    let row_w = ui.available_width();
                    let row_r = ui.allocate(vec2(row_w, 50.0));
                    if is_cur {
                        ui.painter().fill(row_r, 10.0, SC_ORANGE.alpha(0.16));
                    }
                    ui.row_in_rect(
                        ui.make_id(("q_row", i, tr.id)),
                        row_r.shrink2(vec2(6.0, 4.0)),
                        |ui| {
                            ui.spacing = 8.0;
                            let art = tr.artwork_200();
                            let (_, ar) = paint_artwork(
                                ui,
                                images,
                                art.as_deref(),
                                Vec2::splat(36.0),
                                6.0,
                                pal,
                            );
                            if ar.clicked {
                                actions.push(AppAction::PlayQueueIndex(i));
                            }

                            let tw = (row_w - 134.0).max(90.0);
                            ui.vertical(tw, |ui| {
                                ui.spacing = 1.0;
                                if clickable_text(
                                    ui,
                                    &tr.title,
                                    style_small_bold().truncate(tw),
                                    if is_cur { SC_ORANGE } else { pal.text_primary },
                                    Some(SC_ORANGE_HOVER),
                                    false,
                                )
                                .clicked
                                {
                                    actions.push(AppAction::PlayQueueIndex(i));
                                }
                                static_text(
                                    ui,
                                    &format!(
                                        "{} · {}",
                                        tr.artist_name(),
                                        format_duration_ms(tr.effective_duration_ms())
                                    ),
                                    style_small().truncate(tw),
                                    pal.text_muted,
                                );
                            });

                            ui.spacer();

                            if i > 0
                                && clickable_text(
                                    ui,
                                    "↑",
                                    style_small(),
                                    pal.text_muted,
                                    Some(pal.text_primary),
                                    false,
                                )
                                .clicked
                            {
                                actions.push(AppAction::MoveQueueItem(i, i - 1));
                            }
                            if i + 1 < queue.len()
                                && clickable_text(
                                    ui,
                                    "↓",
                                    style_small(),
                                    pal.text_muted,
                                    Some(pal.text_primary),
                                    false,
                                )
                                .clicked
                            {
                                actions.push(AppAction::MoveQueueItem(i, i + 1));
                            }
                            if icon_button_png(
                                ui,
                                assets,
                                AppIcon::CLOSE,
                                Vec2::splat(22.0),
                                12.0,
                                pal.text_muted,
                                pal.text_primary,
                                pal.surface_hover,
                                true,
                            )
                            .clicked
                            {
                                actions.push(AppAction::RemoveQueueIndex(i));
                            }
                        },
                    );
                }
            });
        });
}
