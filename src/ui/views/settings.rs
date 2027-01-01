use crate::assets::{Assets, Icon as AppIcon};
use crate::broadcast::BroadcastStatus;
use crate::config::{
    AppConfig, AudioQuality, EQ_BAND_COUNT, EQ_BAND_LABELS, EqualizerPreset, Language, ThemeMode,
    WaveformStyle,
};
use crate::discord_rpc::{DEFAULT_SOUNDCLOUD_CLIENT_ID, DiscordRpcStatus};
use crate::i18n::I18n;
use crate::image_cache::ImageCache;
use crate::models::User;
use crate::ui::actions::AppAction;
use crate::ui::components::{
    action_button, clickable_text, paint_artwork, show_glass_tab_bar, show_segmented, static_text,
    subtle_icon_action, text_field,
};
use crate::ui::theme::{
    SC_DANGER, SC_ORANGE, SC_ORANGE_HOVER, SC_SUCCESS, SoundCloudPalette, glass_card_material,
    hairline_divider, style_body, style_body_bold, style_display, style_heading, style_small,
    style_small_bold,
};
use crate::updater::{CURRENT_VERSION, GITHUB_RELEASES_URL, UpdateState};
use crate::vpn::vless::format_bytes_gb;
use crate::vpn::{VpnStatus, XrayManager};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::popup::popup_cover;

/// Strips Unicode regional-indicator flag glyphs (which render as tiny 2-letter fallback text on
/// Windows) so only our crisp FlagCDN PNG sits beside the server display name without mutating
/// `node.name` in `config.json`.
pub(crate) fn clean_server_display_label(label: &str) -> String {
    let stripped: String = label
        .chars()
        .filter(|&c| {
            !matches!(
                c,
                '\u{1F1E6}'..='\u{1F1FF}' | '\u{FE0E}' | '\u{FE0F}' | '\u{200D}'
            )
        })
        .collect();
    let mut out = String::with_capacity(stripped.len());
    let mut prev_space = true;
    for ch in stripped.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Account,
    Audio,
    Appearance,
    Proxy,
    Integrations,
}

#[derive(Default)]
pub struct SettingsState {
    pub active_tab: SettingsTab,
    pub tab_fade: f32,
    pub editing_vpn: bool,
    pub edit_vpn_title: String,
    pub edit_vpn_url: String,
    pub edit_vpn_raw: String,
    pub broadcast_port_input: String,
    pub xray_version: Option<String>,
}

impl SettingsState {
    pub fn new(broadcast_port: u16) -> Self {
        Self {
            active_tab: SettingsTab::Account,
            tab_fade: 1.0,
            broadcast_port_input: broadcast_port.to_string(),
            xray_version: XrayManager::xray_version(),
            ..Default::default()
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show_settings_view(
    ui: &mut Ui,
    state: &mut SettingsState,
    config: &mut AppConfig,
    in_app_auth_active: bool,
    in_app_auth_status: Option<&str>,
    vpn_sub_input: &mut String,
    vpn_fetching_sub: bool,
    vpn_status: &VpnStatus,
    me: Option<&User>,
    active_client_id: &str,
    discord_status: &DiscordRpcStatus,
    broadcast_status: &BroadcastStatus,
    update_state: &UpdateState,
    pal: &SoundCloudPalette,
    i18n: I18n,
    assets: &mut Assets,
    images: &mut ImageCache,
    any_text_focused: &mut bool,
    actions: &mut Vec<AppAction>,
) {
    static_text(
        ui,
        i18n.t("Настройки", "Settings"),
        style_display(),
        pal.text_primary,
    );
    ui.space(14.0);

    // Cursor-draggable Liquid Glass Settings Tabs (Proxy second-to-last!)
    let tab_defs = [
        (
            SettingsTab::Account,
            Some(AppIcon::User),
            i18n.t("Аккаунт", "Account"),
        ),
        (
            SettingsTab::Audio,
            Some(AppIcon::Volume2),
            i18n.t("Звук", "Audio"),
        ),
        (
            SettingsTab::Appearance,
            Some(AppIcon::Settings),
            i18n.t("Внешний вид", "Appearance"),
        ),
        (
            SettingsTab::Proxy,
            Some(AppIcon::Shield),
            i18n.t("Прокси", "Proxy"),
        ),
        (
            SettingsTab::Integrations,
            Some(AppIcon::Globe),
            i18n.t("Интеграции", "Integrations"),
        ),
    ];
    let tab_items: Vec<(Option<AppIcon>, &str)> = tab_defs
        .iter()
        .map(|(_, ic, lbl)| (*ic, *lbl))
        .collect();
    let active_idx = tab_defs.iter().position(|(t, _, _)| *t == state.active_tab);
    if let Some(clicked_idx) = show_glass_tab_bar(
        ui,
        assets,
        "settings_sub_tabs",
        &tab_items,
        active_idx,
        pal,
    ) {
        let target = tab_defs[clicked_idx].0;
        if target != state.active_tab {
            state.active_tab = target;
            state.tab_fade = 0.0;
        }
    }

    ui.space(12.0);
    hairline_divider(ui, pal);
    ui.space(20.0);

    if state.tab_fade < 1.0 {
        state.tab_fade = (state.tab_fade + ui.ctx.dt * 7.5).min(1.0);
        if state.tab_fade < 0.999 {
            ui.ctx.request_repaint();
        }
    }
    let prev_opacity = ui.opacity;
    ui.opacity *= 0.25 + 0.75 * state.tab_fade;

    let col_w = ui.available_width().min(620.0);
    let dropdown_id = Id::new("vless_server_dropdown");
    let mut dropdown_anchor: Option<Rect> = None;

    ui.vertical(col_w, |ui| {
        ui.spacing = 6.0;

        match state.active_tab {
        SettingsTab::Account => {
        // =====================================================================
        // 1. Account & Go+ Subscription (1-Click Browser Sign-In + Manual Fallback)
        // =====================================================================
        section_heading(
            ui,
            pal,
            i18n.t(
                "Аккаунт SoundCloud и подписка Go+",
                "SoundCloud account and Go+",
            ),
        );

        if let Some(user) = me {
            ui.glass_panel(glass_card_material(pal.is_dark), |ui| {
                let card_w = ui.available_width();
                let row_r = ui.allocate(vec2(card_w, 60.0));
                ui.row_in_rect("settings_me_row", row_r, |ui| {
                    ui.spacing = 14.0;
                    let av = user.avatar_high_res();
                    paint_artwork(ui, images, av.as_deref(), Vec2::splat(56.0), 28.0, pal);

                    let info_w = (card_w - 56.0 - 120.0).max(160.0);
                    ui.vertical(info_w, |ui| {
                        ui.spacing = 3.0;
                        ui.horizontal(|ui| {
                            ui.spacing = 8.0;
                            static_text(ui, user.display_name(), style_heading(), pal.text_primary);
                            static_text(
                                ui,
                                &format!("· {}", user.subscription_label()),
                                style_body_bold(),
                                if user.is_go_plus() {
                                    SC_ORANGE
                                } else {
                                    pal.text_secondary
                                },
                            );
                        });
                        static_text(
                            ui,
                            if user.is_go_plus() {
                                i18n.t(
                                    "Подписка активна. Приоритет Go+ HQ 256k AAC и AES-128 HLS включён.",
                                    "Subscription active. Go+ HQ 256k AAC and AES-128 HLS enabled.",
                                )
                            } else {
                                i18n.t(
                                    "Авторизован через OAuth сессию SoundCloud.",
                                    "Signed in with your SoundCloud OAuth session.",
                                )
                            },
                            style_small(),
                            SC_SUCCESS,
                        );
                    });

                    ui.spacer();

                    if action_button(
                        ui,
                        assets,
                        i18n.t("Выйти", "Sign out"),
                        None,
                        false,
                        true,
                        true,
                        pal,
                    )
                    .clicked
                    {
                        actions.push(AppAction::SignOut);
                    }
                });
            });
            ui.space(10.0);
        } else {
            // Native in-app SoundCloud Sign-In card (ZERO local web server, ZERO manual cookie copy!)
            ui.glass_panel(glass_card_material(pal.is_dark), |ui| {
                ui.spacing = 10.0;
                if in_app_auth_active {
                    let bw = ui.available_width();
                    let row_r = ui.allocate(vec2(bw, 36.0));
                    ui.row_in_rect("inapp_auth_wait", row_r, |ui| {
                        ui.spacing = 12.0;
                        ui.spinner();
                        let status = in_app_auth_status.unwrap_or_else(|| {
                            i18n.t(
                                "Окно входа SoundCloud открыто...",
                                "SoundCloud sign-in window is open...",
                            )
                        });
                        static_text(
                            ui,
                            status,
                            style_body_bold().truncate((bw - 260.0).max(160.0)),
                            pal.text_primary,
                        );
                        ui.spacer();
                        if action_button(
                            ui,
                            assets,
                            i18n.t("Показать окно", "Focus window"),
                            Some(AppIcon::ExternalLink),
                            false,
                            false,
                            true,
                            pal,
                        )
                        .clicked
                        {
                            actions.push(AppAction::FocusInAppSignIn);
                        }
                        if action_button(
                            ui,
                            assets,
                            i18n.t("Отмена", "Cancel"),
                            Some(AppIcon::CLOSE),
                            false,
                            true,
                            true,
                            pal,
                        )
                        .clicked
                        {
                            actions.push(AppAction::CancelInAppSignIn);
                        }
                    });
                } else {
                    ui.styled_text(
                        i18n.t(
                            "Войдите в свой аккаунт SoundCloud прямо внутри приложения — сессия автоматически сохранится в зашифрованном хранилище Windows DPAPI и разблокирует ленту, лайки и треки Go+.",
                            "Sign in to your SoundCloud account directly inside the app — your session is saved automatically into the Windows DPAPI encrypted vault, unlocking your feed, likes, and Go+ tracks.",
                        ),
                        style_body(),
                        pal.text_secondary,
                    );
                    ui.horizontal(|ui| {
                        ui.spacing = 12.0;
                        if action_button(
                            ui,
                            assets,
                            i18n.t("Войти в SoundCloud", "Sign in to SoundCloud"),
                            Some(AppIcon::User),
                            true,
                            false,
                            true,
                            pal,
                        )
                        .clicked
                        {
                            actions.push(AppAction::StartInAppSignIn);
                        }
                    });
                }
            });
            ui.space(8.0);
        }

        ui.space(8.0);
        ui.horizontal(|ui| {
            ui.spacing = 12.0;
            static_text(
                ui,
                &format!(
                    "Client ID: {}",
                    if active_client_id.is_empty() {
                        i18n.t("не получен", "not fetched")
                    } else {
                        active_client_id
                    }
                ),
                style_small(),
                pal.text_muted,
            );
            if clickable_text(
                ui,
                i18n.t("Обновить", "Refresh"),
                style_small_bold(),
                SC_ORANGE,
                Some(SC_ORANGE_HOVER),
                true,
            )
            .clicked
            {
                actions.push(AppAction::RefreshClientId);
            }
        });

        ui.space(4.0);
        ui.horizontal(|ui| {
            ui.spacing = 10.0;
            static_text(
                ui,
                i18n.t(
                    "Свой Client ID (опционально)",
                    "Manual Client ID (optional)",
                ),
                style_small(),
                pal.text_secondary,
            );
            let cid_resp = text_field(
                ui,
                &mut config.manual_client_id,
                "client_id",
                260.0,
                false,
                i18n,
                any_text_focused,
            );
            if cid_resp.changed {
                config.save();
            }
        });

        section_spacer(ui, pal);

        // =====================================================================
        // Application Auto-Updater (GitHub Releases)
        // =====================================================================
        section_heading(
            ui,
            pal,
            i18n.t("Обновления приложения", "Application updates"),
        );

        ui.glass_panel(glass_card_material(pal.is_dark), |ui| {
            ui.spacing = 10.0;
            let card_w = ui.available_width();
            let top_r = ui.allocate(vec2(card_w, 26.0));
            ui.row_in_rect("updater_hdr_row", top_r, |ui| {
                ui.spacing = 8.0;
                static_text(
                    ui,
                    &format!("SoundCloudDesktop v{}", CURRENT_VERSION),
                    style_body_bold(),
                    pal.text_primary,
                );
                ui.spacer();
                let (status_txt, status_col) = match update_state {
                    UpdateState::Idle => (
                        i18n.t("Автопроверка при запуске", "Checks automatically on startup")
                            .to_string(),
                        pal.text_muted,
                    ),
                    UpdateState::Checking => (
                        i18n.t("Проверка обновлений...", "Checking for updates...").to_string(),
                        SC_ORANGE,
                    ),
                    UpdateState::UpToDate => (
                        i18n.t("Установлена последняя версия", "Up to date").to_string(),
                        SC_SUCCESS,
                    ),
                    UpdateState::Downloading { version, progress } => (
                        format!(
                            "{} v{} — {}%",
                            i18n.t("Загрузка", "Downloading"),
                            version,
                            (*progress * 100.0).clamp(0.0, 100.0).round() as u32
                        ),
                        SC_ORANGE,
                    ),
                    UpdateState::ReadyToInstall { version, .. } => (
                        format!(
                            "{} v{}",
                            i18n.t("Готово к установке:", "Ready to install:"),
                            version
                        ),
                        SC_SUCCESS,
                    ),
                    UpdateState::Error(_) => (
                        i18n.t("Ошибка проверки", "Update check failed").to_string(),
                        SC_DANGER,
                    ),
                };
                static_text(ui, &status_txt, style_small_bold(), status_col);
            });

            if let UpdateState::Downloading { progress, .. } = update_state {
                ui.add(ProgressBar::new(*progress).tint(SC_ORANGE));
            } else if let UpdateState::Error(err) = update_state {
                ui.styled_text(err, style_small(), SC_DANGER);
            } else if let UpdateState::ReadyToInstall { version, .. } = update_state {
                ui.styled_text(
                    &format!(
                        "{} v{}. {}",
                        i18n.t("Скачано обновление", "Downloaded update"),
                        version,
                        i18n.t(
                            "Нажмите кнопку ниже — клиент обновится и перезапустится автоматически.",
                            "Click below to apply the update silently and relaunch automatically."
                        )
                    ),
                    style_small(),
                    pal.text_secondary,
                );
            }

            ui.horizontal(|ui| {
                ui.spacing = 12.0;
                match update_state {
                    UpdateState::ReadyToInstall { release_url, .. } => {
                        if action_button(
                            ui,
                            assets,
                            i18n.t("Перезапустить для обновления", "Restart to update"),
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
                        if subtle_icon_action(
                            ui,
                            assets,
                            AppIcon::ExternalLink,
                            i18n.t("Список изменений", "Release notes"),
                            false,
                            pal,
                        ) {
                            actions.push(AppAction::OpenExternalUrl(release_url.clone()));
                        }
                    }
                    _ => {
                        let busy = matches!(
                            update_state,
                            UpdateState::Checking | UpdateState::Downloading { .. }
                        );
                        if action_button(
                            ui,
                            assets,
                            if busy {
                                i18n.t("Проверка...", "Checking...")
                            } else {
                                i18n.t("Проверить обновления", "Check for updates")
                            },
                            Some(AppIcon::RefreshCw),
                            false,
                            false,
                            !busy,
                            pal,
                        )
                        .clicked
                        {
                            actions.push(AppAction::CheckForUpdates);
                        }
                        if subtle_icon_action(
                            ui,
                            assets,
                            AppIcon::ExternalLink,
                            "GitHub Releases",
                            false,
                            pal,
                        ) {
                            actions.push(AppAction::OpenExternalUrl(
                                GITHUB_RELEASES_URL.to_string(),
                            ));
                        }
                    }
                }
            });
        });
        } // end SettingsTab::Account

        SettingsTab::Proxy => {
        // =====================================================================
        // 2. Dark Smoked Liquid Glass VLESS Proxy (Xray-core) Card
        // =====================================================================
        section_heading(
            ui,
            pal,
            i18n.t("VLESS VPN (Xray-core)", "VLESS VPN (Xray-core)"),
        );

        if !config.vpn.has_subscription() {
            ui.styled_text(
                i18n.t(
                    "Вставьте ссылку на VLESS подписку или vless:// конфиг. Встроенное ядро Xray запускается на изолированном локальном порту только для SoundCloud и остаётся выключенным по умолчанию.",
                    "Paste a VLESS subscription URL or vless:// link. Bundled Xray-core runs on an isolated local port strictly for SoundCloud and stays off by default.",
                ),
                style_small(),
                pal.text_secondary,
            );
            ui.space(8.0);

            ui.horizontal(|ui| {
                ui.spacing = 10.0;
                let sub_resp = text_field(
                    ui,
                    vpn_sub_input,
                    "https://... / vless://...",
                    (col_w - 140.0).clamp(240.0, 500.0),
                    false,
                    i18n,
                    any_text_focused,
                );
                let wf_id = sub_resp.id.with("wf");
                let was_focused: bool = ui.ctx.get(wf_id);
                ui.ctx.set(wf_id, sub_resp.focused);
                let enter_load = was_focused
                    && ui.ctx.input.key_once(Key::Enter)
                    && !vpn_fetching_sub
                    && !vpn_sub_input.trim().is_empty();

                let load_clicked = action_button(
                    ui,
                    assets,
                    if vpn_fetching_sub {
                        i18n.t("Загрузка...", "Loading...")
                    } else {
                        i18n.t("Загрузить", "Load")
                    },
                    Some(AppIcon::RefreshCw),
                    true,
                    false,
                    !vpn_fetching_sub && !vpn_sub_input.trim().is_empty(),
                    pal,
                )
                .clicked;

                if load_clicked || enter_load {
                    let url = vpn_sub_input.trim().to_string();
                    if !url.is_empty() {
                        actions.push(AppAction::FetchVlessSubscription(url));
                    }
                }
            });

            ui.space(12.0);
        }

        let xray_installed = XrayManager::is_xray_installed();
        let is_connected = matches!(vpn_status, VpnStatus::Connected { .. });
        let is_busy = matches!(
            vpn_status,
            VpnStatus::Connecting | VpnStatus::DownloadingCore
        );

        ui.glass_panel(glass_card_material(pal.is_dark), |ui| {
            ui.spacing = 10.0;
            let card_w = ui.available_width();

            // Header row: Shield icon + Subscription title + Xray version + Live status
            let hdr_r = ui.allocate(vec2(card_w, 26.0));
            ui.row_in_rect("vpn_card_hdr", hdr_r, |ui| {
                ui.spacing = 8.0;
                let shield_tint = if is_connected {
                    SC_SUCCESS
                } else if is_busy {
                    SC_ORANGE
                } else {
                    pal.text_secondary
                };
                let ic_r = ui.allocate(Vec2::splat(17.0));
                assets.paint_icon(ui, ic_r, AppIcon::Shield, shield_tint);

                let title = if !config.vpn.subscription_title.is_empty() {
                    config.vpn.subscription_title.as_str()
                } else if config.vpn.nodes.is_empty() {
                    i18n.t("Подписка не добавлена", "No subscription loaded")
                } else {
                    "VLESS"
                };
                static_text(
                    ui,
                    title,
                    style_body_bold().truncate((card_w * 0.42).max(120.0)),
                    pal.text_primary,
                );

                if let Some(ref ver) = state.xray_version {
                    let short_ver: String =
                        ver.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
                    if !short_ver.is_empty() {
                        static_text(
                            ui,
                            &format!("· {}", short_ver),
                            style_small(),
                            pal.text_muted,
                        );
                    }
                }

                ui.spacer();

                let (st_text, st_col) = match vpn_status {
                    VpnStatus::Connected { port, .. } => (
                        format!(
                            "{} · 127.0.0.1:{}",
                            i18n.t("Подключено", "Connected"),
                            port
                        ),
                        SC_SUCCESS,
                    ),
                    VpnStatus::Connecting => (
                        i18n.t("Подключение...", "Connecting...").to_string(),
                        SC_ORANGE,
                    ),
                    VpnStatus::DownloadingCore => (
                        i18n.t("Скачивание Xray-core...", "Downloading Xray-core...")
                            .to_string(),
                        SC_ORANGE,
                    ),
                    VpnStatus::Disconnected => (
                        i18n.t("Отключено", "Disconnected").to_string(),
                        pal.text_muted,
                    ),
                    VpnStatus::Error(_) => (
                        i18n.t("Ошибка подключения", "Connection error").to_string(),
                        SC_DANGER,
                    ),
                };
                static_text(ui, &st_text, style_small_bold(), st_col);
            });

            if let VpnStatus::Error(err_msg) = vpn_status {
                ui.styled_text(err_msg, style_small(), SC_DANGER);
            }

            if config.vpn.has_subscription() {
                let mut info_parts = Vec::new();
                if !config.vpn.nodes.is_empty() {
                    info_parts.push(format!(
                        "{}: {}",
                        i18n.t("Серверов", "Servers"),
                        config.vpn.nodes.len()
                    ));
                }
                if let Some(total) = config.vpn.total_bytes {
                    if total > 0 {
                        let used = config.vpn.upload_bytes.unwrap_or(0)
                            + config.vpn.download_bytes.unwrap_or(0);
                        info_parts.push(format!(
                            "{}: {} / {}",
                            i18n.t("Трафик", "Traffic"),
                            format_bytes_gb(used),
                            format_bytes_gb(total)
                        ));
                    }
                }
                if let Some(exp) = config.vpn.expire_timestamp {
                    if exp > 0 {
                        if let Some(dt) = chrono::DateTime::from_timestamp(exp, 0) {
                            info_parts.push(format!(
                                "{} {}",
                                i18n.t("До", "Expires"),
                                dt.format("%d.%m.%Y")
                            ));
                        }
                    }
                }

                let meta_r = ui.allocate(vec2(card_w, 24.0));
                ui.row_in_rect("vpn_meta_crud_row", meta_r, |ui| {
                    ui.spacing = 12.0;
                    if !info_parts.is_empty() {
                        static_text(
                            ui,
                            &info_parts.join("  ·  "),
                            style_small(),
                            pal.text_secondary,
                        );
                    }
                    ui.spacer();

                    if subtle_icon_action(
                        ui,
                        assets,
                        AppIcon::EDIT,
                        i18n.t("Изменить", "Edit"),
                        state.editing_vpn,
                        pal,
                    ) {
                        state.editing_vpn = !state.editing_vpn;
                        if state.editing_vpn {
                            state.edit_vpn_title = config.vpn.subscription_title.clone();
                            state.edit_vpn_url = config.vpn.subscription_url.clone();
                            state.edit_vpn_raw.clear();
                        }
                    }

                    if !config.vpn.subscription_url.trim().is_empty()
                        && subtle_icon_action(
                            ui,
                            assets,
                            AppIcon::RefreshCw,
                            i18n.t("Обновить", "Refresh"),
                            vpn_fetching_sub,
                            pal,
                        )
                        && !vpn_fetching_sub
                    {
                        actions.push(AppAction::RefreshVpnSubscription);
                    }

                    let del_r = ui.allocate_response(vec2(78.0, 24.0), Sense::Click);
                    if del_r.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    let del_col = if del_r.hovered {
                        SC_DANGER
                    } else {
                        pal.text_secondary
                    };
                    let del_lbl = ui.layout_text(i18n.t("Удалить", "Delete"), &style_small());
                    let del_ic_id = assets.icon_id(ui.ctx, AppIcon::DELETE);
                    {
                        let mut p = ui.painter();
                        let ir = Rect::from_center_size(
                            vec2(del_r.rect.min.x + 8.0, del_r.rect.center().y),
                            Vec2::splat(14.0),
                        );
                        p.image(ir, 0.0, del_ic_id, crate::assets::FULL_UV, del_col);
                        p.text(
                            vec2(
                                del_r.rect.min.x + 20.0,
                                del_r.rect.center().y - del_lbl.size.y * 0.5,
                            ),
                            &del_lbl,
                            del_col,
                        );
                    }
                    if del_r.clicked {
                        state.editing_vpn = false;
                        ui.ctx.set_popup(dropdown_id, false);
                        actions.push(AppAction::DeleteVpnSubscription);
                    }
                });
            }

            if state.editing_vpn {
                hairline_divider(ui, pal);
                ui.space(2.0);

                let field_w = (card_w - 16.0).min(540.0);
                static_text(
                    ui,
                    i18n.t("Название подписки", "Subscription name"),
                    style_small_bold(),
                    pal.text_secondary,
                );
                text_field(
                    ui,
                    &mut state.edit_vpn_title,
                    i18n.t("Моя VLESS подписка", "My VLESS subscription"),
                    field_w,
                    false,
                    i18n,
                    any_text_focused,
                );

                static_text(
                    ui,
                    i18n.t("URL подписки", "Subscription URL"),
                    style_small_bold(),
                    pal.text_secondary,
                );
                text_field(
                    ui,
                    &mut state.edit_vpn_url,
                    "https://...",
                    field_w,
                    false,
                    i18n,
                    any_text_focused,
                );

                static_text(
                    ui,
                    i18n.t(
                        "Заменить серверы из vless:// ссылок (необязательно)",
                        "Replace servers from raw vless:// links (optional)",
                    ),
                    style_small_bold(),
                    pal.text_secondary,
                );
                let raw_resp = ui.add(
                    TextEdit::new(&mut state.edit_vpn_raw)
                        .rows(3)
                        .width(field_w)
                        .style(style_small())
                        .hint("vless://uuid@host:443?...#DE Frankfurt"),
                );
                if raw_resp.focused {
                    *any_text_focused = true;
                }
                let mut close_raw_menu = false;
                ContextMenu::new(&raw_resp).show(ui.ctx, |ui| {
                    if ui
                        .add(
                            MenuItem::new(i18n.t("Вставить", "Paste"))
                                .icon(rust_glass::Icon::Copy),
                        )
                        .clicked
                    {
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            if let Ok(clip) = cb.get_text() {
                                state.edit_vpn_raw.push_str(&clip);
                            }
                        }
                        close_raw_menu = true;
                    }
                    if !state.edit_vpn_raw.is_empty()
                        && ui
                            .add(
                                MenuItem::new(i18n.t("Очистить", "Clear"))
                                    .icon(rust_glass::Icon::Trash)
                                    .destructive(),
                            )
                            .clicked
                    {
                        state.edit_vpn_raw.clear();
                        close_raw_menu = true;
                    }
                });
                if close_raw_menu {
                    ContextMenu::close(ui.ctx, &raw_resp);
                }

                ui.horizontal(|ui| {
                    ui.spacing = 10.0;
                    if action_button(
                        ui,
                        assets,
                        i18n.t("Сохранить", "Save"),
                        Some(AppIcon::Check),
                        true,
                        false,
                        true,
                        pal,
                    )
                    .clicked
                    {
                        let raw_override = if state.edit_vpn_raw.trim().is_empty() {
                            None
                        } else {
                            Some(state.edit_vpn_raw.clone())
                        };
                        actions.push(AppAction::SaveVpnSubscriptionEdit {
                            title: state.edit_vpn_title.clone(),
                            url: state.edit_vpn_url.clone(),
                            raw_nodes_override: raw_override,
                        });
                        state.editing_vpn = false;
                        state.edit_vpn_raw.clear();
                    }
                    if action_button(
                        ui,
                        assets,
                        i18n.t("Отмена", "Cancel"),
                        None,
                        false,
                        false,
                        true,
                        pal,
                    )
                    .clicked
                    {
                        state.editing_vpn = false;
                    }
                });
                hairline_divider(ui, pal);
            }

            // Server selector (with FlagCDN country flag!) + Connect / Disconnect Liquid Glass button
            ui.horizontal(|ui| {
                ui.spacing = 10.0;

                if !config.vpn.nodes.is_empty() {
                    let sel_idx = config.vpn.selected_index.min(config.vpn.nodes.len() - 1);
                    let sel_node = &config.vpn.nodes[sel_idx];
                    let sel_cc = sel_node.country_code();
                    let sel_label = clean_server_display_label(&sel_node.display_label());

                    let trigger_w = (card_w - 170.0).clamp(240.0, 420.0);
                    let trigger_resp =
                        ui.allocate_response(vec2(trigger_w, 36.0), Sense::Click);
                    if trigger_resp.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    let tr_r = trigger_resp.rect;
                    let is_open = ui.ctx.popup_open(dropdown_id);
                    let lifted = (1.0 - popup_cover(ui.ctx, dropdown_id)).clamp(0.0, 1.0);
                    let hov = ui.ctx.animate_bool(
                        trigger_resp.id.with("hov"),
                        trigger_resp.hovered && !is_open,
                        Tuning::SNAP,
                    );

                    let bg = pal
                        .surface_elevated
                        .lerp(pal.surface_hover, hov)
                        .fade(lifted);
                    let border = pal.divider.fade(lifted);
                    let lbl_layout = ui.layout_text(
                        &sel_label,
                        &style_body().truncate((trigger_w - 66.0).max(80.0)),
                    );
                    let (flag_id, flag_nat) = assets.flag_entry(ui.ctx, sel_cc);
                    let flag_box = Rect::from_center_size(
                        vec2(tr_r.min.x + 21.0, tr_r.center().y),
                        vec2(22.0, 15.0),
                    );
                    let flag_rect = crate::assets::fit_aspect_rect(flag_box, flag_nat);

                    if lifted > 0.01 {
                        let mut p = ui.painter();
                        p.fill(tr_r, Corner::Capsule, bg);
                        p.stroke(tr_r, Corner::Capsule, 1.0, border);
                        p.image(
                            flag_rect,
                            2.5,
                            flag_id,
                            crate::assets::FULL_UV,
                            Color::WHITE.fade(lifted),
                        );
                        p.text(
                            vec2(
                                tr_r.min.x + 40.0,
                                tr_r.center().y - lbl_layout.size.y * 0.5,
                            ),
                            &lbl_layout,
                            pal.text_primary.fade(lifted),
                        );
                        p.icon(
                            vec2(tr_r.max.x - 16.0, tr_r.center().y),
                            14.0,
                            rust_glass::Icon::ChevronsUpDown,
                            pal.text_secondary.fade(lifted),
                        );
                    }

                    if trigger_resp.clicked && !is_open {
                        ui.ctx.set_popup(dropdown_id, true);
                    }
                    dropdown_anchor = Some(tr_r);

                    if xray_installed {
                        let btn_label = if is_connected {
                            i18n.t("Отключить", "Disconnect")
                        } else {
                            i18n.t("Подключить", "Connect")
                        };
                        if action_button(
                            ui,
                            assets,
                            btn_label,
                            Some(AppIcon::Power),
                            !is_connected,
                            is_connected,
                            !is_busy,
                            pal,
                        )
                        .clicked
                        {
                            if is_connected {
                                actions.push(AppAction::DisconnectVpn);
                            } else {
                                actions.push(AppAction::ConnectVpn);
                            }
                        }
                    }
                }

                if !xray_installed {
                    if action_button(
                        ui,
                        assets,
                        i18n.t(
                            "Скачать официальный Xray-core",
                            "Download official Xray-core",
                        ),
                        Some(AppIcon::Globe),
                        true,
                        false,
                        !is_busy,
                        pal,
                    )
                    .clicked
                    {
                        actions.push(AppAction::DownloadXrayCore);
                    }
                }
            });

            // Auto-connect & Auto-update native Liquid Glass Toggles (compact comfortable width)
            let mut vpn_cfg_changed = false;
            let toggle_w = ui.available_width().min(480.0);
            ui.vertical(toggle_w, |ui| {
                ui.spacing = 6.0;
                vpn_cfg_changed |= ui
                    .add(
                        Toggle::new(&mut config.vpn.auto_connect)
                            .label(i18n.t("Всегда включать при запуске", "Always connect on startup"))
                            .tint(SC_ORANGE)
                            .scale(0.86),
                    )
                    .changed;
                vpn_cfg_changed |= ui
                    .add(
                        Toggle::new(&mut config.vpn.auto_update_subscription)
                            .label(i18n.t("Автообновлять подписку", "Auto-update subscription"))
                            .tint(SC_ORANGE)
                            .scale(0.86),
                    )
                    .changed;
            });
            if vpn_cfg_changed {
                config.save();
            }
        });

        // Liquid Glass Server Selector Popup with high-res FlagCDN country flags!
        if let Some(anchor) = dropdown_anchor {
            if !config.vpn.nodes.is_empty() {
                let sel_idx = config.vpn.selected_index.min(config.vpn.nodes.len() - 1);
                let popup_w = anchor.width().max(380.0).min(460.0);
                let list_h = (config.vpn.nodes.len() as f32 * 38.0).min(304.0).max(40.0);

                popup_from(
                    ui.ctx,
                    dropdown_id,
                    PopupFrom::Fill {
                        rect: anchor,
                        corner: Corner::Capsule,
                    },
                    popup_w,
                    |ui| {
                        ScrollArea::new()
                            .id("vpn_nodes_dropdown_scroll")
                            .height(list_h)
                            .show(ui, |ui| {
                                ui.spacing = 2.0;
                                let row_w = ui.available_width();
                                for (idx, node) in config.vpn.nodes.iter().enumerate() {
                                    let is_sel = idx == sel_idx;
                                    let row_r = ui.allocate(vec2(row_w, 36.0));
                                    let select_r = Rect {
                                        min: row_r.min,
                                        max: vec2(row_r.max.x - 32.0, row_r.max.y),
                                    };
                                    let del_r = Rect {
                                        min: vec2(row_r.max.x - 30.0, row_r.min.y + 4.0),
                                        max: vec2(row_r.max.x - 2.0, row_r.max.y - 4.0),
                                    };

                                    let sel_resp = ui.interact(
                                        ui.make_id(("vpn_node_sel", idx)),
                                        select_r,
                                        Sense::Click,
                                    );
                                    let del_resp = ui.interact(
                                        ui.make_id(("vpn_node_del", idx)),
                                        del_r,
                                        Sense::Click,
                                    );
                                    if sel_resp.hovered || del_resp.hovered {
                                        ui.ctx.set_cursor_pointer();
                                    }

                                    let row_bg = if is_sel {
                                        SC_ORANGE.alpha(if pal.is_dark { 0.24 } else { 0.16 })
                                    } else if sel_resp.hovered {
                                        pal.surface_hover
                                    } else {
                                        Color::TRANSPARENT
                                    };

                                    let (flag_id, flag_nat) =
                                        assets.flag_entry(ui.ctx, node.country_code());
                                    let flag_box = Rect::from_center_size(
                                        vec2(row_r.min.x + 19.0, row_r.center().y),
                                        vec2(22.0, 15.0),
                                    );
                                    let flag_rect =
                                        crate::assets::fit_aspect_rect(flag_box, flag_nat);
                                    let check_id = assets.icon_id(ui.ctx, AppIcon::Check);
                                    let del_id = assets.icon_id(ui.ctx, AppIcon::DELETE);
                                    let text_max = (select_r.width() - 62.0).max(80.0);
                                    let lbl_st = if is_sel {
                                        style_body_bold().truncate(text_max)
                                    } else {
                                        style_body().truncate(text_max)
                                    };
                                    let clean_lbl =
                                        clean_server_display_label(&node.display_label());
                                    let lbl = ui.layout_text(&clean_lbl, &lbl_st);

                                    let sel_accent = if pal.is_dark {
                                        Color::rgb(1.0, 0.52, 0.22)
                                    } else {
                                        SC_ORANGE
                                    };
                                    let trash_tint = if del_resp.hovered {
                                        SC_DANGER
                                    } else if is_sel {
                                        pal.text_primary.fade(0.82)
                                    } else {
                                        pal.text_secondary
                                    };

                                    {
                                        let mut p = ui.painter();
                                        if row_bg.a > 0.001 {
                                            p.fill(row_r, 8.0, row_bg);
                                        }
                                        if is_sel {
                                            p.stroke(row_r, 8.0, 1.0, SC_ORANGE.alpha(0.45));
                                        }
                                        p.image(
                                            flag_rect,
                                            2.5,
                                            flag_id,
                                            crate::assets::FULL_UV,
                                            Color::WHITE,
                                        );
                                        p.text(
                                            vec2(
                                                row_r.min.x + 38.0,
                                                row_r.center().y - lbl.size.y * 0.5,
                                            ),
                                            &lbl,
                                            if is_sel {
                                                if pal.is_dark {
                                                    Color::WHITE
                                                } else {
                                                    SC_ORANGE
                                                }
                                            } else {
                                                pal.text_primary
                                            },
                                        );
                                        if is_sel {
                                            let cr = Rect::from_center_size(
                                                vec2(select_r.max.x - 10.0, row_r.center().y),
                                                Vec2::splat(15.0),
                                            );
                                            p.image(
                                                cr,
                                                0.0,
                                                check_id,
                                                crate::assets::FULL_UV,
                                                sel_accent,
                                            );
                                        }
                                        if del_resp.hovered {
                                            p.fill(del_r, 6.0, SC_DANGER.alpha(0.22));
                                        }
                                        let dr = Rect::from_center_size(
                                            del_r.center(),
                                            Vec2::splat(14.0),
                                        );
                                        p.image(
                                            dr,
                                            0.0,
                                            del_id,
                                            crate::assets::FULL_UV,
                                            trash_tint,
                                        );
                                    }

                                    if sel_resp.clicked {
                                        if !is_sel {
                                            actions.push(AppAction::SelectVpnServer(idx));
                                        }
                                        ui.ctx.set_popup(dropdown_id, false);
                                    } else if del_resp.clicked {
                                        actions.push(AppAction::RemoveVpnNode(idx));
                                    }
                                }
                            });
                    },
                );
            }
        }

        section_spacer(ui, pal);

        // Fallback Proxy (when VLESS is off)
        section_heading(ui, pal, i18n.t("Системный и ручной прокси", "System and manual proxy"));

        let mut sys_proxy_changed = false;
        ui.vertical(col_w.min(480.0), |ui| {
            sys_proxy_changed = ui
                .add(
                    Toggle::new(&mut config.proxy.use_system_proxy)
                        .label(i18n.t(
                            "Использовать системный прокси Windows (если VLESS выключен)",
                            "Use Windows system proxy (when VLESS is off)",
                        ))
                        .tint(SC_ORANGE)
                        .scale(0.86),
                )
                .changed;
        });
        if sys_proxy_changed {
            config.save();
        }
        ui.space(6.0);
        ui.horizontal(|ui| {
            ui.spacing = 10.0;
            text_field(
                ui,
                &mut config.proxy.custom_proxy_url,
                "socks5://127.0.0.1:1080 / http://127.0.0.1:7890",
                340.0,
                false,
                i18n,
                any_text_focused,
            );
            if action_button(
                ui,
                assets,
                i18n.t("Применить", "Apply"),
                Some(AppIcon::Check),
                true,
                false,
                true,
                pal,
            )
            .clicked
            {
                config.save();
                actions.push(AppAction::ApplyProxyConfig);
            }
        });
        } // end SettingsTab::Proxy

        SettingsTab::Audio => {
        // =====================================================================
        // 3. Audio & Go+ Streaming
        // =====================================================================
        section_heading(
            ui,
            pal,
            i18n.t("Звук и потоки Go+", "Audio and Go+ streaming"),
        );

        ui.horizontal(|ui| {
            ui.spacing = 12.0;
            static_text(
                ui,
                i18n.t("Качество потока", "Stream quality"),
                style_body(),
                pal.text_secondary,
            );
            if show_segmented(
                ui,
                &mut config.audio_quality,
                &[
                    (AudioQuality::Auto, i18n.t("Авто", "Auto")),
                    (
                        AudioQuality::HighGoPlus,
                        i18n.t("Go+ HQ 256k", "Go+ HQ 256k"),
                    ),
                    (AudioQuality::Standard, i18n.t("Стандарт", "Standard")),
                ],
            ) {
                config.save();
            }
        });

        ui.space(8.0);
        let mut audio_toggles_changed = false;
        ui.vertical(col_w.min(540.0), |ui| {
            ui.spacing = 6.0;
            audio_toggles_changed |= ui
                .add(
                    Toggle::new(&mut config.prefer_aes_hls_for_go_plus)
                        .label(i18n.t(
                            "Нативная расшифровка AES-128 Encrypted-HLS для треков Go+",
                            "AES-128 Encrypted-HLS decryption for Go+ protected tracks",
                        ))
                        .tint(SC_ORANGE)
                        .scale(0.88),
                )
                .changed;
            audio_toggles_changed |= ui
                .add(
                    Toggle::new(&mut config.autoplay_related)
                        .label(i18n.t(
                            "Подбирать похожие треки после окончания очереди",
                            "Autoplay related tracks when queue finishes",
                        ))
                        .tint(SC_ORANGE)
                        .scale(0.88),
                )
                .changed;
        });
        if audio_toggles_changed {
            config.save();
        }

        section_spacer(ui, pal);

        // =====================================================================
        // 3b. 8-Band Parametric Audio Equalizer with Presets
        // =====================================================================
        let mut eq_changed = false;
        let eq_hdr_r = ui.allocate(vec2(col_w, 30.0));
        ui.row_in_rect("eq_hdr_row", eq_hdr_r, |ui| {
            ui.spacing = 10.0;
            static_text(
                ui,
                i18n.t("Эквалайзер (8 полос)", "Equalizer (8-band)"),
                style_heading(),
                pal.text_primary,
            );
            if config.equalizer.preset == EqualizerPreset::Custom {
                static_text(
                    ui,
                    &format!("· {}", EqualizerPreset::Custom.label(i18n.lang)),
                    style_small_bold(),
                    SC_ORANGE,
                );
            }
            ui.spacer();
            if config.equalizer.preset != EqualizerPreset::Flat
                || config.equalizer.bands_db.iter().any(|g| g.abs() > 0.05)
            {
                if clickable_text(
                    ui,
                    i18n.t("Сбросить", "Reset"),
                    style_small_bold(),
                    pal.text_secondary,
                    Some(SC_ORANGE),
                    true,
                )
                .clicked
                {
                    config.equalizer.apply_preset(EqualizerPreset::Flat);
                    eq_changed = true;
                }
            }
            let eq_toggle = ui.add(
                Toggle::new(&mut config.equalizer.enabled)
                    .tint(SC_ORANGE)
                    .scale(0.86),
            );
            if eq_toggle.changed {
                eq_changed = true;
            }
        });
        ui.space(8.0);

        // 2 rows x 4 preset Liquid Glass buttons (crisp, zero crowding!)
        for row_presets in EqualizerPreset::BUILTIN.chunks(4) {
            ui.horizontal(|ui| {
                ui.spacing = 8.0;
                for &preset in row_presets {
                    let selected = config.equalizer.preset == preset && config.equalizer.enabled;
                    let btn = if selected {
                        Button::new(preset.label(i18n.lang)).prominent().small()
                    } else {
                        Button::new(preset.label(i18n.lang)).small()
                    };
                    let resp = ui.add(btn);
                    if resp.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    if resp.clicked {
                        config.equalizer.apply_preset(preset);
                        if preset != EqualizerPreset::Flat {
                            config.equalizer.enabled = true;
                        }
                        eq_changed = true;
                    }
                }
            });
            ui.space(6.0);
        }

        ui.space(4.0);

        // Smoked Liquid Glass 8-Band Interactive Vertical EQ Graph & Sliders
        ui.glass_panel(glass_card_material(pal.is_dark), |ui| {
            let panel_w = ui.available_width();
            let graph_h = 186.0;
            let eq_rect = ui.allocate(vec2(panel_w, graph_h));

            let pad_left = 36.0;
            let pad_right = 14.0;
            let top_label_h = 20.0;
            let bot_label_h = 22.0;
            let track_top = eq_rect.min.y + top_label_h + 6.0;
            let track_bot = eq_rect.max.y - bot_label_h - 6.0;
            let track_h = (track_bot - track_top).max(60.0);
            let zero_y = track_top + track_h * 0.5;
            let plot_w = (eq_rect.width() - pad_left - pad_right).max(120.0);
            let step_x = plot_w / (EQ_BAND_COUNT as f32);

            let active = config.equalizer.enabled;
            let active_orange = if active {
                SC_ORANGE
            } else {
                pal.text_muted.alpha(0.55)
            };

            // 1. Horizontal dB guide lines (+12, 0, -12)
            let guides = [("+12", track_top, 0.08), ("0 dB", zero_y, 0.18), ("-12", track_bot, 0.08)];
            for (lbl, gy, alpha) in guides {
                let gl = ui.layout_text(lbl, &style_small());
                let mut p = ui.painter();
                p.line(
                    vec2(eq_rect.min.x + pad_left, gy),
                    vec2(eq_rect.max.x - pad_right, gy),
                    1.0,
                    if pal.is_dark {
                        Color::white(alpha)
                    } else {
                        Color::black(alpha)
                    },
                );
                p.text(
                    vec2(eq_rect.min.x + 2.0, gy - gl.size.y * 0.5),
                    &gl,
                    pal.text_muted,
                );
            }

            // 2. Handle interaction for all 8 vertical bands first so the connecting curve is 100% live
            let mut centers = [Vec2::ZERO; EQ_BAND_COUNT];
            let mut hovered_band: Option<usize> = None;
            for i in 0..EQ_BAND_COUNT {
                let cx = eq_rect.min.x + pad_left + step_x * (i as f32 + 0.5);
                let hit_r = Rect::from_min_size(
                    vec2(cx - step_x * 0.45, track_top - 10.0),
                    vec2(step_x * 0.90, track_h + 20.0),
                );
                let resp = ui.interact(ui.make_id(("eq_band_slider", i)), hit_r, Sense::Drag);
                if resp.hovered || resp.held {
                    hovered_band = Some(i);
                    ui.ctx.set_cursor_pointer();
                }
                if resp.double_clicked {
                    config.equalizer.bands_db[i] = 0.0;
                    config.equalizer.preset = EqualizerPreset::Custom;
                    config.equalizer.enabled = true;
                    eq_changed = true;
                } else if resp.held {
                    if let Some(ptr) = resp.pointer {
                        let norm = ((zero_y - ptr.y) / (track_h * 0.5)).clamp(-1.0, 1.0);
                        // Snap to 0.5 dB increments for crisp tactile control
                        let snapped = (norm * 24.0).round() * 0.5;
                        if (config.equalizer.bands_db[i] - snapped).abs() > 0.01 {
                            config.equalizer.bands_db[i] = snapped;
                            config.equalizer.preset = EqualizerPreset::Custom;
                            config.equalizer.enabled = true;
                            eq_changed = true;
                        }
                    }
                }
                let g = config.equalizer.bands_db[i].clamp(-12.0, 12.0);
                let knob_y = zero_y - (g / 12.0) * (track_h * 0.5);
                centers[i] = vec2(cx, knob_y);
            }

            // 3. Smooth response curve connecting the 8 EQ points
            {
                let mut p = ui.painter();
                for i in 0..(EQ_BAND_COUNT - 1) {
                    let a = centers[i];
                    let b = centers[i + 1];
                    // 4-step smooth cosine interpolation between adjacent bands
                    let mut prev = a;
                    for s in 1..=4 {
                        let t = s as f32 / 4.0;
                        let mu = (1.0 - (t * std::f32::consts::PI).cos()) * 0.5;
                        let pt = vec2(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * mu);
                        p.line(prev, pt, 2.0, active_orange.alpha(0.62));
                        prev = pt;
                    }
                }
            }

            // 4. Vertical rails, active orange fills, Liquid Glass-style glowing knobs, dB & Hz labels
            for i in 0..EQ_BAND_COUNT {
                let c = centers[i];
                let g = config.equalizer.bands_db[i].clamp(-12.0, 12.0);
                let is_hov = hovered_band == Some(i);
                let rail_r = Rect::from_min_size(vec2(c.x - 2.0, track_top), vec2(4.0, track_h));
                let fill_top = c.y.min(zero_y);
                let fill_bot = c.y.max(zero_y);
                let fill_r = Rect::from_min_size(
                    vec2(c.x - 2.0, fill_top),
                    vec2(4.0, (fill_bot - fill_top).max(1.0)),
                );

                let db_txt = if g > 0.05 {
                    format!("+{:.1}", g)
                } else if g < -0.05 {
                    format!("{:.1}", g)
                } else {
                    "0.0".to_string()
                };
                let db_layout = ui.layout_text(&db_txt, &style_small());
                let hz_layout = ui.layout_text(EQ_BAND_LABELS[i], &style_small_bold());

                let mut p = ui.painter();
                p.fill(
                    rail_r,
                    Corner::Capsule,
                    if pal.is_dark {
                        Color::white(0.10)
                    } else {
                        Color::black(0.10)
                    },
                );
                if g.abs() > 0.05 {
                    p.fill(fill_r, Corner::Capsule, active_orange);
                }

                let knob_d = if is_hov { 15.0 } else { 13.0 };
                let knob_r = Rect::from_center_size(c, Vec2::splat(knob_d));
                if active {
                    p.shadow(knob_r, Corner::Capsule, 6.0, SC_ORANGE.alpha(if is_hov { 0.55 } else { 0.28 }));
                }
                p.fill(
                    knob_r,
                    Corner::Capsule,
                    if is_hov && active {
                        SC_ORANGE
                    } else if active {
                        Color::WHITE
                    } else {
                        pal.text_muted
                    },
                );
                p.stroke(knob_r, Corner::Capsule, 1.5, active_orange);

                // Top dB readout & bottom frequency label
                p.text(
                    vec2(c.x - db_layout.size.x * 0.5, eq_rect.min.y + 2.0),
                    &db_layout,
                    if is_hov || (active && g.abs() > 0.05) {
                        SC_ORANGE
                    } else {
                        pal.text_muted
                    },
                );
                p.text(
                    vec2(
                        c.x - hz_layout.size.x * 0.5,
                        eq_rect.max.y - hz_layout.size.y - 2.0,
                    ),
                    &hz_layout,
                    if is_hov {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    },
                );
            }
        });

        if eq_changed {
            config.save();
            actions.push(AppAction::UpdateEqualizer);
        }

        section_spacer(ui, pal);

        section_heading(ui, pal, i18n.t("Кэш медиафайлов", "Media cache"));
        ui.horizontal(|ui| {
            ui.spacing = 10.0;
            if action_button(
                ui,
                assets,
                i18n.t("Очистить кэш обложек", "Clear artwork cache"),
                Some(AppIcon::DELETE),
                false,
                false,
                true,
                pal,
            )
            .clicked
            {
                actions.push(AppAction::ClearImageCache);
            }
        });
        } // end SettingsTab::Audio

        SettingsTab::Integrations => {
        // =====================================================================
        // 4. Discord Rich Presence (with Liquid Glass master Toggle!)
        // =====================================================================
        let rpc_hdr_r = ui.allocate(vec2(col_w, 28.0));
        ui.row_in_rect("discord_hdr_row", rpc_hdr_r, |ui| {
            static_text(ui, "Discord Rich Presence", style_heading(), pal.text_primary);
            ui.spacer();
            let (status_txt, status_col) = match discord_status {
                DiscordRpcStatus::Connected => (i18n.t("Подключено", "Connected"), SC_SUCCESS),
                DiscordRpcStatus::Disconnected => (
                    i18n.t("Discord не запущен", "Discord not running"),
                    pal.text_muted,
                ),
                DiscordRpcStatus::Disabled => (i18n.t("Выключено", "Disabled"), pal.text_muted),
                DiscordRpcStatus::Error(_) => (i18n.t("Ошибка IPC", "IPC error"), SC_DANGER),
            };
            static_text(ui, status_txt, style_small_bold(), status_col);
        });
        if let DiscordRpcStatus::Error(err_msg) = discord_status {
            static_text(ui, err_msg, style_small().wrap(col_w), SC_DANGER);
        }
        ui.space(6.0);

        let mut rpc_changed = false;
        ui.vertical(col_w.min(480.0), |ui| {
            ui.spacing = 6.0;
            rpc_changed |= ui
                .add(
                    Toggle::new(&mut config.discord_rpc.enabled)
                        .label(i18n.t(
                            "Показывать текущий трек в статусе Discord",
                            "Show currently playing track in Discord status",
                        ))
                        .tint(SC_ORANGE)
                        .scale(0.90),
                )
                .changed;

            let prev_enabled = ui.enabled;
            ui.enabled = config.discord_rpc.enabled;
            rpc_changed |= ui
                .add(
                    Toggle::new(&mut config.discord_rpc.hide_track_details)
                        .label(i18n.t(
                            "Скрыть трек (показывать только SoundCloud)",
                            "Hide track (show only Listening to SoundCloud)",
                        ))
                        .tint(SC_ORANGE)
                        .scale(0.84),
                )
                .changed;

            ui.enabled = config.discord_rpc.enabled && !config.discord_rpc.hide_track_details;
            rpc_changed |= ui
                .add(
                    Toggle::new(&mut config.discord_rpc.show_timestamps)
                        .label(i18n.t("Показывать таймер прослушивания", "Show elapsed time"))
                        .tint(SC_ORANGE)
                        .scale(0.84),
                )
                .changed;
            rpc_changed |= ui
                .add(
                    Toggle::new(&mut config.discord_rpc.show_artwork)
                        .label(i18n.t("Показывать обложку трека", "Show track artwork"))
                        .tint(SC_ORANGE)
                        .scale(0.84),
                )
                .changed;
            ui.enabled = config.discord_rpc.enabled;
            rpc_changed |= ui
                .add(
                    Toggle::new(&mut config.discord_rpc.show_when_paused)
                        .label(i18n.t("Сохранять статус на паузе", "Keep status while paused"))
                        .tint(SC_ORANGE)
                        .scale(0.84),
                )
                .changed;
            ui.enabled = prev_enabled;
        });
        let prev_enabled = ui.enabled;
        ui.enabled = config.discord_rpc.enabled;
        ui.space(6.0);
        ui.horizontal(|ui| {
            ui.spacing = 10.0;
            static_text(ui, "Application ID", style_small(), pal.text_secondary);
            let app_id_resp = text_field(
                ui,
                &mut config.discord_rpc.client_id,
                DEFAULT_SOUNDCLOUD_CLIENT_ID,
                230.0,
                false,
                i18n,
                any_text_focused,
            );
            if app_id_resp.changed {
                rpc_changed = true;
            }
        });
        ui.enabled = prev_enabled;

        if rpc_changed {
            config.save();
            actions.push(AppAction::UpdateDiscordConfig);
        }

        section_spacer(ui, pal);

        // =====================================================================
        // 5. Local Broadcast API & Live Audio Stream (127.0.0.1 — Game Radio / Mods / OBS)
        // =====================================================================
        let bc_hdr_r = ui.allocate(vec2(col_w, 28.0));
        ui.row_in_rect("broadcast_hdr_row", bc_hdr_r, |ui| {
            static_text(
                ui,
                i18n.t(
                    "Локальная трансляция (API и аудиопоток)",
                    "Local Broadcast (API & Audio Stream)",
                ),
                style_heading(),
                pal.text_primary,
            );
            ui.spacer();
            let (st_txt, st_col) = match broadcast_status {
                BroadcastStatus::Running {
                    port,
                    sample_rate,
                    listeners,
                } => {
                    let khz = *sample_rate as f32 / 1000.0;
                    let txt = if *listeners > 0 {
                        format!(
                            "127.0.0.1:{port} · {khz:.1} kHz · {listeners} {}",
                            i18n.t("подкл.", "live")
                        )
                    } else {
                        format!("127.0.0.1:{port} · {khz:.1} kHz")
                    };
                    (txt, SC_SUCCESS)
                }
                BroadcastStatus::Disabled => (
                    i18n.t("Выключено", "Disabled").to_string(),
                    pal.text_muted,
                ),
                BroadcastStatus::Error(_) => (
                    i18n.t("Ошибка порта", "Port error").to_string(),
                    SC_DANGER,
                ),
            };
            static_text(ui, &st_txt, style_small_bold(), st_col);
        });
        if let BroadcastStatus::Error(err_msg) = broadcast_status {
            static_text(ui, err_msg, style_small().wrap(col_w), SC_DANGER);
        }
        static_text(
            ui,
            i18n.t(
                "Отдаёт метаданные трека (JSON/SSE) и живой стерео-аудиопоток (WAV/PCM) другим локальным процессам — например, для кастомной радиостанции в играх или оверлеев. Аудио идёт в полной громкости даже при включённом Mute (M).",
                "Exposes current track metadata (JSON/SSE) and a live stereo audio stream (WAV/PCM) to local processes — e.g. custom in-game radio stations or overlays. Streams at full volume even when locally muted (M).",
            ),
            style_small().wrap(col_w),
            pal.text_secondary,
        );
        ui.space(8.0);

        let mut bc_changed = false;
        ui.vertical(col_w.min(540.0), |ui| {
            ui.spacing = 6.0;
            bc_changed |= ui
                .add(
                    Toggle::new(&mut config.local_broadcast.enabled)
                        .label(i18n.t(
                            "Включить локальную трансляцию (только 127.0.0.1)",
                            "Enable local broadcast server (127.0.0.1 only)",
                        ))
                        .tint(SC_ORANGE)
                        .scale(0.90),
                )
                .changed;

            let prev_en = ui.enabled;
            ui.enabled = config.local_broadcast.enabled;
            bc_changed |= ui
                .add(
                    Toggle::new(&mut config.local_broadcast.allow_control)
                        .label(i18n.t(
                            "Разрешить управление воспроизведением (POST /control)",
                            "Allow playback control from local apps (POST /control)",
                        ))
                        .tint(SC_ORANGE)
                        .scale(0.84),
                )
                .changed;
            ui.enabled = prev_en;
        });

        ui.space(6.0);
        ui.horizontal(|ui| {
            ui.spacing = 10.0;
            static_text(ui, i18n.t("Порт", "Port"), style_small(), pal.text_secondary);
            if state.broadcast_port_input.is_empty() {
                state.broadcast_port_input = config.local_broadcast.port.to_string();
            }
            let port_resp = text_field(
                ui,
                &mut state.broadcast_port_input,
                "18765",
                110.0,
                false,
                i18n,
                any_text_focused,
            );
            let parsed_port = state
                .broadcast_port_input
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|&p| p >= 1024);
            let can_apply = parsed_port
                .map(|p| p != config.local_broadcast.port)
                .unwrap_or(false);
            let enter_apply = port_resp.focused && ui.ctx.input.key_once(Key::Enter) && can_apply;
            if enter_apply
                || action_button(
                    ui,
                    assets,
                    i18n.t("Применить", "Apply"),
                    None,
                    false,
                    false,
                    can_apply,
                    pal,
                )
                .clicked
            {
                if let Some(p) = parsed_port {
                    config.local_broadcast.port = p;
                    state.broadcast_port_input = p.to_string();
                    bc_changed = true;
                }
            }
            if parsed_port.is_none() {
                static_text(
                    ui,
                    i18n.t("Порт 1024–65535", "Port 1024–65535"),
                    style_small(),
                    SC_DANGER,
                );
            }
        });

        if bc_changed {
            config.save();
            actions.push(AppAction::UpdateLocalBroadcastConfig);
        }

        if config.local_broadcast.enabled {
            ui.space(10.0);
            let active_port = match broadcast_status {
                BroadcastStatus::Running { port, .. } => *port,
                _ => config.local_broadcast.port,
            };
            ui.glass_panel(glass_card_material(pal.is_dark), |ui| {
                ui.spacing = 6.0;
                let card_w = ui.available_width();
                let endpoints: [(&str, String); 4] = [
                    (
                        i18n.t("Трек (JSON)", "Metadata (JSON)"),
                        format!("http://127.0.0.1:{active_port}/now-playing"),
                    ),
                    (
                        i18n.t("События (SSE)", "Live Events (SSE)"),
                        format!("http://127.0.0.1:{active_port}/events"),
                    ),
                    (
                        i18n.t("Аудиопоток (WAV)", "Audio Stream (WAV)"),
                        format!("http://127.0.0.1:{active_port}/audio.wav"),
                    ),
                    (
                        i18n.t("Сырой PCM (s16le)", "Raw PCM (s16le)"),
                        format!("http://127.0.0.1:{active_port}/audio.pcm"),
                    ),
                ];
                for (idx, (label, url)) in endpoints.iter().enumerate() {
                    let row_r = ui.allocate(vec2(card_w, 26.0));
                    ui.row_in_rect(("bc_ep_row", idx), row_r, |ui| {
                        ui.spacing = 10.0;
                        let lbl_r = ui.allocate(vec2(142.0, 20.0));
                        ui.row_in_rect(("bc_ep_lbl", idx), lbl_r, |ui| {
                            static_text(ui, label, style_small_bold(), pal.text_primary);
                        });
                        static_text(
                            ui,
                            url,
                            style_small().truncate((card_w - 250.0).max(120.0)),
                            pal.text_secondary,
                        );
                        ui.spacer();
                        if subtle_icon_action(
                            ui,
                            assets,
                            AppIcon::Copy,
                            i18n.t("Копировать", "Copy"),
                            false,
                            pal,
                        ) {
                            actions.push(AppAction::CopyToClipboard(url.clone()));
                        }
                    });
                }
            });
        }

        section_spacer(ui, pal);

        section_heading(
            ui,
            pal,
            i18n.t("Горячие клавиши", "Keyboard shortcuts"),
        );
        ui.styled_text(
            i18n.t(
                "Space: пауза и старт  ·  Стрелки влево/вправо: перемотка 5 с  ·  Shift + стрелки: предыдущий и следующий трек\nAlt + стрелка влево: назад  ·  Стрелки вверх/вниз: громкость  ·  M: без звука  ·  L: лайк  ·  S: перемешать  ·  R: повтор  ·  /: поиск",
                "Space: play/pause  ·  Left/Right: seek 5s  ·  Shift + Left/Right: previous/next track\nAlt + Left: back  ·  Up/Down: volume  ·  M: mute  ·  L: like  ·  S: shuffle  ·  R: repeat  ·  /: search",
            ),
            style_small(),
            pal.text_secondary,
        );
        } // end SettingsTab::Integrations

        SettingsTab::Appearance => {
        // =====================================================================
        // 5. Appearance & Language
        // =====================================================================
        section_heading(
            ui,
            pal,
            i18n.t("Внешний вид и язык", "Appearance and language"),
        );

        let mut ui_changed = false;
        ui.horizontal(|ui| {
            ui.spacing = 14.0;
            static_text(
                ui,
                i18n.t("Оформление", "Theme"),
                style_body(),
                pal.text_secondary,
            );
            ui_changed |= show_segmented(
                ui,
                &mut config.theme,
                &[
                    (ThemeMode::Dark, i18n.t("Тёмная OLED", "OLED Dark")),
                    (ThemeMode::Light, i18n.t("Светлая", "Light")),
                ],
            );
        });
        ui.space(6.0);
        ui.horizontal(|ui| {
            ui.spacing = 14.0;
            static_text(
                ui,
                i18n.t("Язык интерфейса", "Language"),
                style_body(),
                pal.text_secondary,
            );
            ui_changed |= show_segmented(
                ui,
                &mut config.language,
                &[(Language::Ru, "Русский"), (Language::En, "English")],
            );
        });
        ui.space(6.0);
        ui.horizontal(|ui| {
            ui.spacing = 14.0;
            static_text(
                ui,
                i18n.t("Звуковая волна", "Waveform"),
                style_body(),
                pal.text_secondary,
            );
            ui_changed |= show_segmented(
                ui,
                &mut config.waveform_style,
                &[
                    (WaveformStyle::Mirrored, i18n.t("Зеркальная", "Mirrored")),
                    (
                        WaveformStyle::ClassicBars,
                        i18n.t("Верхние полосы", "Bars only"),
                    ),
                ],
            );
        });
        ui.space(8.0);
        ui.vertical(col_w.min(460.0), |ui| {
            ui.spacing = 6.0;
            ui_changed |= ui
                .add(
                    Toggle::new(&mut config.smooth_animations)
                        .label(i18n.t(
                            "Плавные Liquid Glass анимации",
                            "Smooth Liquid Glass animations",
                        ))
                        .tint(SC_ORANGE)
                        .scale(0.86),
                )
                .changed;
            ui_changed |= ui
                .add(
                    Toggle::new(&mut config.reactive_background)
                        .label(i18n.t(
                            "Живой фон в ритм музыки",
                            "Beat-reactive ambient background",
                        ))
                        .tint(SC_ORANGE)
                        .scale(0.86),
                )
                .changed;
        });
        if ui_changed {
            config.save();
        }
        } // end SettingsTab::Appearance
        } // end match state.active_tab
    });

    ui.opacity = prev_opacity;
}

fn section_heading(ui: &mut Ui, pal: &SoundCloudPalette, title: &str) {
    static_text(ui, title, style_heading(), pal.text_primary);
    ui.space(6.0);
}

fn section_spacer(ui: &mut Ui, pal: &SoundCloudPalette) {
    ui.space(18.0);
    hairline_divider(ui, pal);
    ui.space(18.0);
}

#[cfg(test)]
mod tests {
    use super::clean_server_display_label;

    #[test]
    fn strips_unicode_flag_glyphs_without_losing_name() {
        assert_eq!(
            clean_server_display_label("🇳🇱 Нидерланды · Reality"),
            "Нидерланды · Reality"
        );
        assert_eq!(
            clean_server_display_label("🇩🇪  Frankfurt 01 (TLS)"),
            "Frankfurt 01 (TLS)"
        );
        assert_eq!(
            clean_server_display_label("US West · Reality"),
            "US West · Reality"
        );
    }
}
