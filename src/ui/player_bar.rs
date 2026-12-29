use crate::assets::{Assets, FULL_UV, Icon as AppIcon};
use crate::audio::{AudioSnapshot, PlaybackStatus};
use crate::i18n::{I18n, format_duration_secs};
use crate::image_cache::ImageCache;
use crate::models::{StreamQualityBadge, Track};
use crate::ui::actions::{AppAction, RepeatMode};
use crate::ui::components::{
    clickable_text, icon_button_png, paint_artwork, paint_circle_spinner, static_text,
};
use crate::ui::theme::{
    BAR_SIDE_MARGIN, PLAYER_BAR_BOTTOM_MARGIN, PLAYER_BAR_HEIGHT, SC_DANGER, SC_ORANGE,
    SC_ORANGE_HOVER, SoundCloudPalette, floating_bar_material, rgba8, style_body_bold, style_small,
    style_small_bold,
};
use rust_glass::prelude::*;
use rust_glass::widgets::press::PressEffect;

/// Floating Dark Smoked Liquid Glass Bottom Player Bar with a balanced responsive 3-zone layout
/// across every window size (compact 960px -> 1280px -> 1920px+ fullscreen):
/// - Left zone: Crisp Lucide PNG transport controls (`PressEffect` elastic swell + smooth GPU loading arc)
/// - Center zone: Symmetrically centered dark OLED recessed contrast trough (`#040406` @ 90%) shielding
///   the `#FF5500` Liquid Glass `Slider` & timestamps from bright covers scrolling behind
/// - Right zone: Flush-right Volume Liquid Glass Slider + Active track artwork/metadata + Like + Queue
#[allow(clippy::too_many_arguments)]
pub fn show_player_bar(
    ctx: &mut Context,
    current_track: Option<&Track>,
    audio: &AudioSnapshot,
    playlist_loading: bool,
    is_liked: bool,
    shuffle: bool,
    repeat: RepeatMode,
    volume: f32,
    muted: bool,
    lyrics_open: bool,
    lyrics_hide_ui: bool,
    theater_settings_open: bool,
    slide_visibility: f32,
    queue_open: bool,
    queue_len: usize,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    actions: &mut Vec<AppAction>,
) {
    let vis = slide_visibility.clamp(0.0, 1.0);
    if vis <= 0.01 {
        return;
    }
    let screen = ctx.screen;
    let slide_y = (1.0 - vis) * (PLAYER_BAR_HEIGHT + PLAYER_BAR_BOTTOM_MARGIN + 26.0);
    let bar_rect = rect(
        BAR_SIDE_MARGIN,
        screen.max.y - PLAYER_BAR_HEIGHT - PLAYER_BAR_BOTTOM_MARGIN + slide_y,
        (screen.width() - BAR_SIDE_MARGIN * 2.0).max(320.0),
        PLAYER_BAR_HEIGHT,
    );

    let is_playing = audio.status == PlaybackStatus::Playing;
    let is_loading = audio.status == PlaybackStatus::Loading || playlist_loading;
    let material = floating_bar_material(pal.is_dark);

    Panel::new("sc_floating_player_bar", bar_rect)
        .corner(Corner::Radius(20.0))
        .material(material)
        .padding(0.0)
        .order(Order::Bar)
        .show(ctx, |ui| {
            ui.opacity = vis;
            let inner = bar_rect.shrink2(vec2(16.0, 0.0));

            // 1. Left zone: Transport Controls anchored to the left edge
            let left_max_x = ui.row_in_rect("player_bar_left", inner, |ui| {
                ui.spacing = 8.0;

                if icon_button_png(
                    ui,
                    assets,
                    AppIcon::SkipBack,
                    Vec2::splat(30.0),
                    17.0,
                    pal.text_primary,
                    SC_ORANGE,
                    pal.surface_hover,
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::PrevTrack);
                }

                // Prominent exact SoundCloud orange circular Play/Pause/Loading button
                let play_resp = ui.allocate_response(Vec2::splat(40.0), Sense::Click);
                if play_resp.hovered {
                    ui.ctx.set_cursor_pointer();
                }
                let gel = PressEffect::update(ui.ctx, &play_resp, 1.0);
                let circle_r = (18.0 + gel.hover * 1.4) * gel.scale;
                let circle_rect =
                    Rect::from_center_size(gel.rect.center(), Vec2::splat(circle_r * 2.0));
                let play_bg = SC_ORANGE.lerp(SC_ORANGE_HOVER, gel.hover);
                let play_icon = if is_playing {
                    AppIcon::Pause
                } else {
                    AppIcon::Play
                };
                let play_icon_id = assets.icon_id(ui.ctx, play_icon);
                {
                    let mut p = ui.painter();
                    p.shadow(
                        circle_rect.translate(vec2(0.0, 2.0)),
                        Corner::Capsule,
                        10.0,
                        SC_ORANGE.alpha(0.38),
                    );
                    p.fill(circle_rect, Corner::Capsule, play_bg);
                    p.stroke(circle_rect, Corner::Capsule, 1.0, Color::white(0.18));
                    if !is_loading {
                        let ir = Rect::from_center_size(
                            gel.rect.center(),
                            Vec2::splat(17.0 * gel.scale),
                        );
                        p.image(ir, 0.0, play_icon_id, FULL_UV, Color::WHITE);
                    }
                }
                if is_loading {
                    paint_circle_spinner(ui, gel.rect.center(), 8.5 * gel.scale, Color::WHITE);
                }
                if play_resp.clicked && !is_loading {
                    actions.push(AppAction::TogglePlayPause);
                }

                if icon_button_png(
                    ui,
                    assets,
                    AppIcon::SkipForward,
                    Vec2::splat(30.0),
                    17.0,
                    pal.text_primary,
                    SC_ORANGE,
                    pal.surface_hover,
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::NextTrack);
                }

                if icon_button_png(
                    ui,
                    assets,
                    AppIcon::Shuffle,
                    Vec2::splat(28.0),
                    15.0,
                    if shuffle { SC_ORANGE } else { pal.text_muted },
                    if shuffle { SC_ORANGE } else { pal.text_primary },
                    pal.surface_hover,
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleShuffle);
                }

                let repeat_icon = if repeat == RepeatMode::One {
                    AppIcon::Repeat1
                } else {
                    AppIcon::Repeat
                };
                if icon_button_png(
                    ui,
                    assets,
                    repeat_icon,
                    Vec2::splat(28.0),
                    15.0,
                    if repeat != RepeatMode::Off {
                        SC_ORANGE
                    } else {
                        pal.text_muted
                    },
                    if repeat != RepeatMode::Off {
                        SC_ORANGE
                    } else {
                        pal.text_primary
                    },
                    pal.surface_hover,
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::CycleRepeat);
                }

                ui.used().max.x
            });

            // 2. Right zone: Volume + Active Track Info + Like + Queue anchored cleanly to right edge
            let info_w = ((inner.width() - 900.0) * 0.14 + 178.0).clamp(164.0, 260.0);
            let mut right_min_x = inner.max.x;
            ui.row_in_rect("player_bar_right", inner, |ui| {
                ui.spacing = 8.0;
                ui.spacer();
                right_min_x = ui.next_pos().x;

                // Volume icon + Native Liquid Glass Slider (LENS glass thumb)
                let vol_icon = if muted || volume <= 0.01 {
                    AppIcon::VolumeX
                } else if volume < 0.5 {
                    AppIcon::Volume1
                } else {
                    AppIcon::Volume2
                };
                if icon_button_png(
                    ui,
                    assets,
                    vol_icon,
                    Vec2::splat(28.0),
                    16.0,
                    pal.text_primary,
                    SC_ORANGE,
                    pal.surface_hover,
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleMute);
                }

                let mut eff_vol = if muted { 0.0 } else { volume.clamp(0.0, 1.0) };
                let vol_slider = ui.add(
                    Slider::new(&mut eff_vol, 0.0..=1.0)
                        .width(86.0)
                        .scale(0.62)
                        .tint(SC_ORANGE)
                        .track_color(if pal.is_dark {
                            rgba8(255, 255, 255, 30)
                        } else {
                            rgba8(0, 0, 0, 24)
                        }),
                );
                if vol_slider.hovered || vol_slider.held {
                    ui.ctx.set_cursor_pointer();
                }
                if vol_slider.changed {
                    actions.push(AppAction::SetVolume(eff_vol));
                }

                ui.space(6.0);

                // Active Track Artwork + Title + Artist + Quality text
                if let Some(track) = current_track {
                    let art = track.artwork_200();
                    let (_, art_resp) =
                        paint_artwork(ui, images, art.as_deref(), Vec2::splat(42.0), 8.0, pal);
                    if art_resp.clicked {
                        actions.push(AppAction::OpenTrack(track.clone()));
                    }

                    ui.vertical(info_w, |ui| {
                        ui.spacing = 2.0;
                        if clickable_text(
                            ui,
                            &track.title,
                            style_body_bold().truncate(info_w),
                            pal.text_primary,
                            Some(SC_ORANGE_HOVER),
                            false,
                        )
                        .clicked
                        {
                            actions.push(AppAction::OpenTrack(track.clone()));
                        }

                        let sub_r = ui.allocate(vec2(info_w, 17.0));
                        ui.row_in_rect("player_track_sub", sub_r, |ui| {
                            ui.spacing = 4.0;
                            let artist_max = if audio.quality_badge.is_some() {
                                info_w * 0.56
                            } else {
                                info_w
                            };
                            if clickable_text(
                                ui,
                                track.artist_name(),
                                style_small().truncate(artist_max),
                                pal.text_secondary,
                                Some(pal.text_primary),
                                true,
                            )
                            .clicked
                            {
                                if let Some(ref u) = track.user {
                                    actions.push(AppAction::OpenUser(u.clone()));
                                }
                            }
                            if let Some(ref badge) = audio.quality_badge {
                                let col = match badge {
                                    StreamQualityBadge::DrmBlocked => SC_DANGER,
                                    StreamQualityBadge::GoPlusHq256
                                    | StreamQualityBadge::AesEncryptedHls => SC_ORANGE,
                                    _ => pal.text_muted,
                                };
                                static_text(
                                    ui,
                                    &format!("· {}", badge.label()),
                                    style_small_bold().truncate(info_w * 0.42),
                                    col,
                                );
                            }
                        });
                    });

                    if icon_button_png(
                        ui,
                        assets,
                        if is_liked {
                            AppIcon::HeartFilled
                        } else {
                            AppIcon::Heart
                        },
                        Vec2::splat(30.0),
                        16.0,
                        if is_liked { SC_ORANGE } else { pal.text_muted },
                        SC_ORANGE,
                        pal.surface_hover,
                        true,
                    )
                    .clicked
                    {
                        actions.push(AppAction::ToggleLikeTrack(track.clone()));
                    }
                } else {
                    static_text(
                        ui,
                        i18n.t("Ничего не играет", "Not playing"),
                        style_small(),
                        pal.text_muted,
                    );
                }

                // Now Playing / Theater controls live cleanly right in the bottom player bar:
                // When Theater Mode is open: [Theater Settings] [Hide UI (Eye)] [True OS Fullscreen] [Collapse]
                // When browsing normally: single clean [Expand] icon button
                if lyrics_open {
                    if icon_button_png(
                        ui,
                        assets,
                        AppIcon::Settings,
                        Vec2::splat(30.0),
                        16.0,
                        if theater_settings_open {
                            SC_ORANGE
                        } else {
                            pal.text_secondary
                        },
                        if theater_settings_open {
                            SC_ORANGE
                        } else {
                            pal.text_primary
                        },
                        if theater_settings_open {
                            SC_ORANGE.alpha(0.18)
                        } else {
                            pal.surface_hover
                        },
                        true,
                    )
                    .clicked
                    {
                        actions.push(AppAction::ToggleTheaterSettings);
                    }

                    if icon_button_png(
                        ui,
                        assets,
                        if lyrics_hide_ui {
                            AppIcon::Eye
                        } else {
                            AppIcon::EyeOff
                        },
                        Vec2::splat(30.0),
                        16.0,
                        if lyrics_hide_ui {
                            SC_ORANGE
                        } else {
                            pal.text_secondary
                        },
                        if lyrics_hide_ui {
                            SC_ORANGE
                        } else {
                            pal.text_primary
                        },
                        if lyrics_hide_ui {
                            SC_ORANGE.alpha(0.18)
                        } else {
                            pal.surface_hover
                        },
                        true,
                    )
                    .clicked
                    {
                        actions.push(AppAction::ToggleLyricsHideUi);
                    }

                    let is_fs = ui.ctx.is_window_fullscreen();
                    if icon_button_png(
                        ui,
                        assets,
                        if is_fs {
                            AppIcon::FullscreenExit
                        } else {
                            AppIcon::Fullscreen
                        },
                        Vec2::splat(30.0),
                        16.0,
                        if is_fs {
                            SC_ORANGE
                        } else {
                            pal.text_secondary
                        },
                        if is_fs {
                            SC_ORANGE
                        } else {
                            pal.text_primary
                        },
                        if is_fs {
                            SC_ORANGE.alpha(0.18)
                        } else {
                            pal.surface_hover
                        },
                        true,
                    )
                    .clicked
                    {
                        actions.push(AppAction::ToggleFullscreen);
                    }
                }

                // Expand / Collapse Now Playing & Lyrics mode icon button
                if icon_button_png(
                    ui,
                    assets,
                    if lyrics_open {
                        AppIcon::Minimize2
                    } else {
                        AppIcon::Lyrics
                    },
                    Vec2::splat(30.0),
                    15.5,
                    if lyrics_open {
                        SC_ORANGE
                    } else {
                        pal.text_secondary
                    },
                    if lyrics_open {
                        SC_ORANGE
                    } else {
                        pal.text_primary
                    },
                    if lyrics_open {
                        SC_ORANGE.alpha(0.18)
                    } else {
                        pal.surface_hover
                    },
                    true,
                )
                .clicked
                {
                    actions.push(AppAction::ToggleLyricsMode);
                }

                // Queue toggle pill
                let q_str = format!("{}", queue_len);
                let q_layout = ui.layout_text(&q_str, &style_small_bold());
                let q_resp =
                    ui.allocate_response(vec2(30.0 + q_layout.size.x + 8.0, 30.0), Sense::Click);
                if q_resp.hovered {
                    ui.ctx.set_cursor_pointer();
                }
                let q_gel = PressEffect::update(ui.ctx, &q_resp, 0.8);
                let q_hov = q_gel.hover;
                let q_col = if queue_open {
                    SC_ORANGE
                } else {
                    pal.text_secondary.lerp(pal.text_primary, q_hov)
                };
                let q_icon_id = assets.icon_id(ui.ctx, AppIcon::QUEUE);
                {
                    let mut p = ui.painter();
                    if q_hov > 0.02 || queue_open {
                        let bg = if queue_open {
                            SC_ORANGE.alpha(0.18)
                        } else {
                            pal.surface_hover.fade(q_hov)
                        };
                        p.fill(q_gel.rect, Corner::Capsule, bg);
                        if queue_open {
                            p.stroke(q_gel.rect, Corner::Capsule, 1.0, SC_ORANGE.alpha(0.38));
                        }
                    }
                    let ir = Rect::from_center_size(
                        vec2(q_gel.rect.min.x + 15.0, q_gel.rect.center().y),
                        Vec2::splat(16.0 * q_gel.scale),
                    );
                    p.image(ir, 0.0, q_icon_id, FULL_UV, q_col);
                    p.text(
                        vec2(
                            q_gel.rect.min.x + 28.0,
                            q_gel.rect.center().y - q_layout.size.y * 0.5,
                        ),
                        &q_layout,
                        q_col,
                    );
                }
                if q_resp.clicked {
                    actions.push(AppAction::ToggleQueueDrawer);
                }
            });

            // 3. Center zone: Translucent Smoked Glass Capsule + Native Liquid Glass Slider
            // Sits directly over the already-blurred Liquid Glass bottom bar (eliminating a
            // redundant 2nd nested 6-mip GPU blur pass while keeping true translucent glass look
            // and crisp orange contrast over bright artwork!).
            let center_min_x = left_max_x + 16.0;
            let center_max_x = (right_min_x - 16.0).max(center_min_x + 160.0);
            let avail_center_w = (center_max_x - center_min_x).max(160.0);
            let desired_trough_w = (inner.width() * 0.42).clamp(240.0, 680.0);
            let trough_w = desired_trough_w.min(avail_center_w);
            let trough_h = 34.0;
            let gap_center_x = (center_min_x + center_max_x) * 0.5;
            let clamped_x =
                (gap_center_x - trough_w * 0.5).clamp(center_min_x, (center_max_x - trough_w).max(center_min_x));
            let trough_rect = Rect::from_min_size(
                vec2(clamped_x, bar_rect.center().y - trough_h * 0.5),
                vec2(trough_w, trough_h),
            );

            let trough_tint = if pal.is_dark {
                rgba8(5, 5, 9, 148)
            } else {
                rgba8(16, 16, 22, 118)
            };
            let trough_border = if pal.is_dark {
                rgba8(255, 255, 255, 22)
            } else {
                rgba8(0, 0, 0, 26)
            };

            let has_dur = audio.duration_secs > 0.1;
            let raw_frac = if has_dur {
                (audio.position_secs / audio.duration_secs).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };

            let drag_state_id = Id::new("sc_player_scrub_drag");
            let time_pad = 12.0;
            let pos_str_tmp = format_duration_secs(audio.position_secs);
            let dur_str = format_duration_secs(audio.duration_secs);
            let dur_layout = ui.layout_text(&dur_str, &style_small());
            let mut scrub_frac = raw_frac;
            let mut pos_str = pos_str_tmp;
            if let Some(dragged) = ui.ctx.try_get::<Option<f32>>(drag_state_id).flatten() {
                scrub_frac = dragged;
                let disp = if has_dur {
                    scrub_frac as f64 * audio.duration_secs
                } else {
                    audio.position_secs
                };
                pos_str = format_duration_secs(disp);
            }
            let pos_layout = ui.layout_text(&pos_str, &style_small_bold());

            {
                let mut p = ui.painter();
                p.fill(trough_rect, Corner::Capsule, trough_tint);
                p.stroke(trough_rect, Corner::Capsule, 1.0, trough_border);
            }

            let left_time_w = pos_layout.size.x.max(34.0);
            let right_time_w = dur_layout.size.x.max(34.0);
            let slider_x0 = trough_rect.min.x + time_pad + left_time_w + 8.0;
            let slider_x1 = trough_rect.max.x - time_pad - right_time_w - 8.0;
            let slider_w = (slider_x1 - slider_x0).max(80.0);

            {
                let mut p = ui.painter();
                let pos_pt = vec2(
                    trough_rect.min.x + time_pad,
                    trough_rect.center().y - pos_layout.size.y * 0.5,
                );
                p.text(pos_pt + vec2(0.0, 1.0), &pos_layout, Color::black(0.65));
                p.text(pos_pt, &pos_layout, SC_ORANGE);

                let dur_pt = vec2(
                    trough_rect.max.x - time_pad - dur_layout.size.x,
                    trough_rect.center().y - dur_layout.size.y * 0.5,
                );
                p.text(dur_pt + vec2(0.0, 1.0), &dur_layout, Color::black(0.65));
                p.text(dur_pt, &dur_layout, rgba8(216, 216, 226, 235));
            }

            let slider_scale = 0.58;
            let slider_rect = Rect::from_min_size(
                vec2(slider_x0, trough_rect.min.y + 1.0),
                vec2(slider_w, trough_h - 2.0),
            );
            if has_dur {
                let past = 7.0 * slider_scale;
                let track_h = 6.0 * slider_scale;
                let track_w = (slider_w - 2.0 * past).max(1.0);
                let buf_frac = (audio.buffered_secs / audio.duration_secs).clamp(0.0, 1.0) as f32;
                let rail_min_x = slider_rect.min.x + past;
                let cy = slider_rect.center().y;
                let full_rail = Rect::from_min_size(
                    vec2(rail_min_x, cy - track_h * 0.5),
                    vec2(track_w, track_h),
                );
                let mut p = ui.painter();
                p.shadow(
                    full_rail.translate(vec2(0.0, 1.0)),
                    Corner::Capsule,
                    4.0,
                    Color::black(0.55),
                );
                if buf_frac > 0.01 {
                    let buf_r = Rect::from_min_size(
                        vec2(rail_min_x, cy - track_h * 0.5),
                        vec2(track_w * buf_frac, track_h),
                    );
                    p.fill(buf_r, Corner::Capsule, rgba8(255, 255, 255, 52));
                }
            }

            let mut scrub_resp_out: Option<Response> = None;
            ui.in_rect("player_scrub_slider", slider_rect, |ui| {
                let r = ui.add(
                    Slider::new(&mut scrub_frac, 0.0..=1.0)
                        .width(slider_w)
                        .scale(slider_scale)
                        .tint(SC_ORANGE)
                        .track_color(rgba8(255, 255, 255, 32))
                        .thumb_color(Color::WHITE),
                );
                if r.hovered || r.held {
                    ui.ctx.set_cursor_pointer();
                }
                scrub_resp_out = Some(r);
            });

            if let Some(sr) = scrub_resp_out {
                if has_dur {
                    if sr.held {
                        ui.ctx.set(drag_state_id, Some(scrub_frac));
                        if sr.changed {
                            actions.push(AppAction::Seek(scrub_frac as f64 * audio.duration_secs));
                        }
                    } else {
                        let was_dragging =
                            ui.ctx.try_get::<Option<f32>>(drag_state_id).flatten().is_some();
                        if was_dragging {
                            ui.ctx.set(drag_state_id, Option::<f32>::None);
                            actions.push(AppAction::Seek(scrub_frac as f64 * audio.duration_secs));
                        } else if sr.changed {
                            actions.push(AppAction::Seek(scrub_frac as f64 * audio.duration_secs));
                        }
                    }
                } else {
                    ui.ctx.set(drag_state_id, Option::<f32>::None);
                }

                // Hover timestamp readout pill above the slider
                let hov_alpha = ui.ctx.animate_bool(
                    Id::new("sc_scrub_tip_hov"),
                    (sr.hovered || sr.held) && has_dur,
                    Tuning::SNAP,
                );
                if hov_alpha > 0.02 && has_dur {
                    if let Some(pos) = sr.pointer {
                        let hfrac = ((pos.x - sr.rect.min.x) / sr.rect.width().max(1.0))
                            .clamp(0.0, 1.0) as f64;
                        let lbl = format_duration_secs(hfrac * audio.duration_secs);
                        let tip = ui.layout_text(&lbl, &style_small_bold());
                        let tw = (tip.size.x + 14.0).max(48.0);
                        let tx = pos
                            .x
                            .clamp(trough_rect.min.x + tw * 0.5, trough_rect.max.x - tw * 0.5);
                        let tr = Rect::from_center_size(
                            vec2(tx, trough_rect.min.y - 12.0 + (1.0 - hov_alpha) * 4.0),
                            vec2(tw, 22.0),
                        );
                        let mut p = ui.painter();
                        p.fill(tr, Corner::Capsule, rgba8(6, 6, 10, 240).fade(hov_alpha));
                        p.stroke(
                            tr,
                            Corner::Capsule,
                            1.0,
                            rgba8(255, 255, 255, 24).fade(hov_alpha),
                        );
                        p.text_centered(tr, &tip, Color::WHITE.fade(hov_alpha), 1.0);
                    }
                }
            }
        });
}
