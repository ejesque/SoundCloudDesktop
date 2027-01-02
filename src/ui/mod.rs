pub mod actions;
pub mod components;
pub mod navbar;
pub mod player_bar;
pub mod theme;
pub mod views;
pub mod waveform;

use crate::api::endpoints::AudioEventContext;
use crate::api::{SoundCloudClient, generate_anonymous_id, generate_uuid_v4};
use crate::assets::{Assets, Icon as AppIcon};
use crate::audio::{AudioEngine, PlaybackStatus};
use crate::auth::{AuthEvent, InAppAuthSession};
use crate::broadcast::{BroadcastControlCommand, BroadcastStateInput, LocalBroadcastHandle};
use crate::config::{AppConfig, Language, ThemeMode};
use crate::discord_rpc::DiscordRpcHandle;
use crate::i18n::{I18n, format_relative_time};
use crate::image_cache::ImageCache;
use crate::lyrics::{self, LyricsLoadState, TrackLyrics};
use crate::models::*;
use crate::ui::actions::{AppAction, LibraryTab, ProfileTab, RepeatMode, Route};
use crate::ui::components::{
    SharedUiContext, action_button, clickable_text, playlist_active_key, static_text, text_field,
};
use crate::ui::navbar::{show_navbar, show_window_resize_handles};
use crate::ui::player_bar::show_player_bar;
use crate::ui::theme::{
    NAVBAR_HEIGHT, NAVBAR_TOP_MARGIN, PLAYER_BAR_BOTTOM_MARGIN, PLAYER_BAR_HEIGHT, SC_DANGER,
    SC_ORANGE, SC_ORANGE_HOVER, SC_SUCCESS, SoundCloudPalette, apply_glass_theme,
    hairline_divider, paint_ambient_backdrop, style_body, style_body_bold, style_display,
    style_heading, style_small, style_small_bold,
};
use crate::ui::views::feed::{FeedState, show_feed_view};
use crate::ui::views::home::{HomeState, show_home_view};
use crate::ui::views::library::{LibraryState, show_library_view};
use crate::ui::views::lyrics::{LyricsViewState, show_lyrics_overlay};
use crate::ui::views::playlist_detail::{PlaylistDetailState, show_playlist_detail_view};
use crate::ui::views::profile::{
    ProfileSidebarData, ProfileState, ProfileTabData, show_profile_view,
};
use crate::ui::views::queue_drawer::show_queue_drawer;
use crate::ui::views::search::{SearchState, show_search_view};
use crate::ui::views::settings::{SettingsState, show_settings_view};
use crate::ui::views::track_detail::{TrackDetailState, TrackSubView, show_track_detail_view};
use crate::updater::{self, UpdateState};
use crate::vpn::{VlessSubscriptionInfo, VpnStatus, XrayManager, fetch_vless_subscription};
use crossbeam_channel::{Receiver, Sender, unbounded};
use rand::Rng as _;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::Waker;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;

enum AsyncEvent {
    ClientIdReady(Result<String, String>),
    MeLoaded(Result<User, String>),
    SocialIdsLoaded {
        likes: HashSet<u64>,
        reposts: HashSet<u64>,
        following: HashSet<u64>,
    },
    HomeLoaded {
        recently_played: Vec<HomeCardItem>,
        mixed: Vec<MixedSelection>,
        suggested: Vec<User>,
        error: Option<String>,
    },
    FeedLoaded {
        append: bool,
        items: Vec<StreamItem>,
        next_href: Option<String>,
        error: Option<String>,
    },
    LibraryLoaded {
        likes: Vec<Track>,
        playlists: Vec<Playlist>,
        liked_playlists: Vec<Playlist>,
        stations: Vec<Playlist>,
        following: Vec<User>,
        history: Vec<Track>,
        error: Option<String>,
    },
    PlayHistorySynced {
        tracks: Vec<Track>,
        home_recently_played: Vec<HomeCardItem>,
    },
    SearchLoaded {
        append: bool,
        items: Vec<SearchResultItem>,
        next_href: Option<String>,
        error: Option<String>,
    },
    TrackDetailLoaded {
        track_id: u64,
        track: Option<Track>,
        comments: Vec<Comment>,
        related: Vec<Track>,
        playlists: Vec<Playlist>,
        playlists_next_href: Option<String>,
        albums: Vec<Playlist>,
        albums_next_href: Option<String>,
    },
    TrackPlaylistsMoreLoaded {
        track_id: u64,
        playlists: Vec<Playlist>,
        next_href: Option<String>,
    },
    TrackAlbumsMoreLoaded {
        track_id: u64,
        albums: Vec<Playlist>,
        next_href: Option<String>,
    },
    CommentPosted {
        track_id: u64,
        result: Result<Comment, String>,
    },
    ProfileUserLoaded {
        user_id: u64,
        user: Option<User>,
    },
    ProfileTabLoaded {
        user_id: u64,
        tab: ProfileTab,
        all_items: Vec<StreamItem>,
        tracks: Vec<Track>,
        playlists: Vec<Playlist>,
        reposts: Vec<StreamItem>,
        liked_tracks: Vec<Track>,
        followings: Vec<User>,
    },
    ProfileSidebarLoaded {
        user_id: u64,
        likes: Vec<Track>,
        followings: Vec<User>,
        web_profiles: Vec<WebProfile>,
        comments: Vec<Comment>,
    },
    LyricsLoaded {
        track_id: u64,
        result: Result<Option<TrackLyrics>, String>,
    },
    PlaylistLoaded {
        playlist_id: u64,
        urn: Option<String>,
        result: Result<Playlist, String>,
    },
    PlayPlaylistNowLoaded {
        playlist_key: String,
        result: Result<Playlist, String>,
    },
    WaveformLoaded {
        track_id: u64,
        data: WaveformData,
    },
    NotificationsLoaded(Result<Vec<NotificationActivity>, String>),
    AutoplayTracksLoaded(Vec<Track>),
    PlaylistCreated(Result<Playlist, String>),
    VlessSubFetched(Result<(String, VlessSubscriptionInfo), String>),
    VpnConnected(Result<u16, String>),
    XrayDownloaded(Result<(), String>),
    UpdateStateChanged(UpdateState),
    ToastMessage {
        msg: String,
        is_error: bool,
    },
}

pub struct SoundCloudApp {
    rt: Handle,
    client: SoundCloudClient,
    audio: AudioEngine,
    discord: DiscordRpcHandle,
    broadcast: LocalBroadcastHandle,
    broadcast_ctrl_rx: Receiver<BroadcastControlCommand>,
    broadcast_waker: std::sync::Arc<parking_lot::RwLock<Option<Waker>>>,
    last_broadcast_sync: Instant,
    last_broadcast_sig: (Option<u64>, &'static str, bool, u64),
    vpn: XrayManager,
    assets: Assets,
    images: ImageCache,
    waker: Option<Waker>,
    config: AppConfig,
    applied_theme: ThemeMode,
    applied_smooth_animations: bool,

    tx: Sender<AsyncEvent>,
    rx: Receiver<AsyncEvent>,

    // Navigation & View States
    route: Route,
    route_history: Vec<Route>,
    route_spring: Spring,
    subtab_spring: Spring,
    search_input: String,
    focus_search_requested: bool,
    in_app_auth: Option<InAppAuthSession>,
    in_app_auth_status: Option<String>,
    vpn_sub_input: String,
    vpn_fetching_sub: bool,
    any_text_focused_prev: bool,

    me: Option<User>,
    liked_tracks: HashSet<u64>,
    reposted_tracks: HashSet<u64>,
    following_users: HashSet<u64>,
    unavailable_tracks: HashMap<u64, String>,
    unavailable_notice: Option<(Track, String)>,

    home: HomeState,
    feed: FeedState,
    library: LibraryState,
    search: SearchState,
    track_detail: TrackDetailState,
    profile: ProfileState,
    profile_tab_cache: HashMap<(u64, ProfileTab), ProfileTabData>,
    profile_sidebar_cache: HashMap<u64, ProfileSidebarData>,
    playlist_detail: PlaylistDetailState,
    settings: SettingsState,
    notifications: Vec<NotificationActivity>,
    notifications_loading: bool,
    update_state: UpdateState,

    // Immersive Theater / Lyrics Mode ("Now Playing")
    lyrics_open: bool,
    lyrics_hide_ui: bool,
    theater_settings_open: bool,
    lyrics_spring: Spring,
    lyrics_chrome_spring: Spring,
    player_bar_reveal_spring: Spring,
    lyrics_cache: HashMap<u64, LyricsLoadState>,
    lyrics_view_state: LyricsViewState,

    // Playback & Queue
    queue: Vec<Track>,
    queue_index: Option<usize>,
    active_playlist_key: Option<String>,
    active_context_urn: Option<String>,
    play_queue_id: String,
    play_queue_source_id: String,
    active_play_page_name: Option<String>,
    active_play_page_urn: Option<String>,
    active_play_source: Option<String>,
    last_home_loaded_at: Option<Instant>,
    loading_playlist_key: Option<String>,
    play_session_seq: u64,
    play_started_reported_seq: u64,
    play_history_reported_seq: u64,
    last_checkpoint_secs: f64,
    shuffle: bool,
    repeat: RepeatMode,
    queue_drawer_open: bool,
    pending_seek_fraction: Option<(u64, f64)>,
    last_discord_track_id: Option<u64>,
    last_discord_playing: bool,
    last_playback_error: Option<String>,

    // Waveform cache
    waveforms: HashMap<u64, WaveformData>,
    waveforms_in_flight: HashSet<u64>,

    // Add-to-Playlist modal
    add_to_playlist_track: Option<Track>,
    modal_new_pl_title: String,

    // Floating Liquid Glass toasts anchored cleanly BELOW the top navbar
    toasts: Vec<AppToast>,
    next_toast_id: u64,
}

struct AppToast {
    id: u64,
    message: String,
    is_error: bool,
    created_at: f64,
}

impl SoundCloudApp {
    pub fn new(rt: Handle) -> Self {
        let mut config = AppConfig::load();
        if config.anonymous_id.trim().is_empty() {
            config.anonymous_id = generate_anonymous_id();
            config.save();
        }

        let initial_cid = if !config.manual_client_id.trim().is_empty() {
            config.manual_client_id.clone()
        } else {
            config.cached_client_id.clone()
        };

        let vpn = XrayManager::new();

        // If user enabled "Always connect on startup" for VLESS VPN and xray.exe + node exist,
        // connect Xray-core on an isolated free local port before creating the HTTP client.
        if config.vpn.auto_connect
            && XrayManager::is_xray_installed()
            && !config.vpn.nodes.is_empty()
        {
            let idx = config
                .vpn
                .selected_index
                .min(config.vpn.nodes.len() - 1);
            if let Err(e) = vpn.connect(&config.vpn.nodes[idx]) {
                tracing::warn!("Auto-connect VLESS failed: {}", e);
            }
        }

        let active_socks = vpn.active_socks_url();
        let client = SoundCloudClient::new(
            initial_cid,
            config.oauth_token.clone(),
            &config.proxy,
            active_socks.as_deref(),
        )
        .expect("Failed to initialize HTTP client");
        client.set_anonymous_id(config.anonymous_id.clone());

        let audio = AudioEngine::new(client.clone(), rt.clone(), config.volume, config.muted);
        audio.set_equalizer(config.equalizer.enabled, config.equalizer.bands_db);
        let discord = DiscordRpcHandle::spawn(config.discord_rpc.clone());
        let broadcast_waker: std::sync::Arc<parking_lot::RwLock<Option<Waker>>> =
            std::sync::Arc::new(parking_lot::RwLock::new(None));
        let (broadcast_ctrl_tx, broadcast_ctrl_rx) = unbounded();
        let wake_for_broadcast = {
            let bw = broadcast_waker.clone();
            std::sync::Arc::new(move || {
                if let Some(ref w) = *bw.read() {
                    w.wake();
                }
            })
        };
        let broadcast = LocalBroadcastHandle::new(
            rt.clone(),
            audio.shared_buffer(),
            config.local_broadcast.clone(),
            broadcast_ctrl_tx,
            wake_for_broadcast,
        );
        let initial_bc_port = config.local_broadcast.port;
        let images = ImageCache::new(client.clone(), rt.clone());
        let (tx, rx) = unbounded();

        Self {
            rt,
            client,
            audio,
            discord,
            broadcast,
            broadcast_ctrl_rx,
            broadcast_waker,
            last_broadcast_sync: Instant::now() - Duration::from_secs(10),
            last_broadcast_sig: (None, "idle", false, 0),
            vpn,
            assets: Assets::new(),
            images,
            waker: None,
            applied_theme: config.theme,
            applied_smooth_animations: config.smooth_animations,
            in_app_auth: None,
            in_app_auth_status: None,
            vpn_sub_input: config.vpn.subscription_url.clone(),
            vpn_fetching_sub: false,
            any_text_focused_prev: false,
            config,
            tx,
            rx,
            route: Route::Home,
            route_history: Vec::new(),
            route_spring: Spring::new(1.0),
            subtab_spring: Spring::new(1.0),
            search_input: String::new(),
            focus_search_requested: false,
            me: None,
            liked_tracks: HashSet::new(),
            reposted_tracks: HashSet::new(),
            following_users: HashSet::new(),
            unavailable_tracks: HashMap::new(),
            unavailable_notice: None,
            home: HomeState::default(),
            feed: FeedState::default(),
            library: LibraryState::default(),
            search: SearchState::default(),
            track_detail: TrackDetailState::default(),
            profile: ProfileState::default(),
            profile_tab_cache: HashMap::new(),
            profile_sidebar_cache: HashMap::new(),
            playlist_detail: PlaylistDetailState::default(),
            settings: SettingsState::new(initial_bc_port),
            notifications: Vec::new(),
            notifications_loading: false,
            update_state: UpdateState::Idle,
            lyrics_open: false,
            lyrics_hide_ui: false,
            theater_settings_open: false,
            lyrics_spring: Spring::new(0.0),
            lyrics_chrome_spring: Spring::new(1.0),
            player_bar_reveal_spring: Spring::new(1.0),
            lyrics_cache: HashMap::new(),
            lyrics_view_state: LyricsViewState::default(),
            queue: Vec::new(),
            queue_index: None,
            active_playlist_key: None,
            active_context_urn: None,
            play_queue_id: generate_uuid_v4(),
            play_queue_source_id: generate_uuid_v4(),
            active_play_page_name: Some("home".to_string()),
            active_play_page_urn: None,
            active_play_source: Some("home".to_string()),
            last_home_loaded_at: None,
            loading_playlist_key: None,
            play_session_seq: 0,
            play_started_reported_seq: 0,
            play_history_reported_seq: 0,
            last_checkpoint_secs: 0.0,
            shuffle: false,
            repeat: RepeatMode::Off,
            queue_drawer_open: false,
            pending_seek_fraction: None,
            last_discord_track_id: None,
            last_discord_playing: false,
            last_playback_error: None,
            waveforms: HashMap::new(),
            waveforms_in_flight: HashSet::new(),
            add_to_playlist_track: None,
            modal_new_pl_title: String::new(),
            toasts: Vec::new(),
            next_toast_id: 1,
        }
    }

    fn wake(waker: &Option<Waker>) {
        if let Some(w) = waker {
            w.wake();
        }
    }

    fn bootstrap(&mut self) {
        if self.config.vpn.auto_update_subscription
            && !self.config.vpn.subscription_url.trim().is_empty()
        {
            let sub_url = self.config.vpn.subscription_url.clone();
            self.spawn_fetch_vless_sub(sub_url);
        }
        if self.client.client_id().is_empty() {
            self.spawn_refresh_client_id();
        } else {
            let client = self.client.clone();
            self.rt.spawn(async move {
                if let Err(e) = client.sync_live_app_version().await {
                    tracing::debug!("Background app_version sync skipped: {}", e);
                }
            });
        }
        if self.client.is_authenticated() {
            self.spawn_load_me();
        }
        self.spawn_load_home();
        self.spawn_check_for_updates(true);
    }

    fn spawn_check_for_updates(&mut self, silent: bool) {
        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Downloading { .. }
        ) {
            return;
        }
        self.update_state = UpdateState::Checking;
        let proxy = self.config.proxy.clone();
        let socks = self.vpn.active_socks_url();
        let lang = self.config.language;
        let tx = self.tx.clone();
        let waker = self.waker.clone();

        self.rt.spawn(async move {
            let i18n = I18n::new(lang);
            let http = match updater::build_updater_http_client(&proxy, socks.as_deref()) {
                Ok(c) => c,
                Err(e) => {
                    if silent {
                        let _ = tx.send(AsyncEvent::UpdateStateChanged(UpdateState::Idle));
                    } else {
                        let msg = e.to_string();
                        let _ = tx.send(AsyncEvent::UpdateStateChanged(UpdateState::Error(
                            msg.clone(),
                        )));
                        let _ = tx.send(AsyncEvent::ToastMessage { msg, is_error: true });
                    }
                    Self::wake(&waker);
                    return;
                }
            };

            match updater::check_latest_release(&http).await {
                Ok(Some(info)) => {
                    let ver = info.version.clone();
                    let _ = tx.send(AsyncEvent::UpdateStateChanged(UpdateState::Downloading {
                        version: ver.clone(),
                        progress: 0.0,
                    }));
                    Self::wake(&waker);

                    let mut last_sent = -1.0_f32;
                    let tx_prog = tx.clone();
                    let waker_prog = waker.clone();
                    let ver_prog = ver.clone();
                    match updater::download_installer(&http, &info, move |p| {
                        if (p - last_sent).abs() >= 0.02 || p >= 0.99 {
                            last_sent = p;
                            let _ = tx_prog.send(AsyncEvent::UpdateStateChanged(
                                UpdateState::Downloading {
                                    version: ver_prog.clone(),
                                    progress: p,
                                },
                            ));
                            Self::wake(&waker_prog);
                        }
                    })
                    .await
                    {
                        Ok(installer_path) => {
                            let _ = tx.send(AsyncEvent::UpdateStateChanged(
                                UpdateState::ReadyToInstall {
                                    version: ver.clone(),
                                    installer_path,
                                    release_url: info.release_url,
                                },
                            ));
                            let _ = tx.send(AsyncEvent::ToastMessage {
                                msg: format!(
                                    "{} v{} — {}",
                                    i18n.t("Готово обновление", "Update ready"),
                                    ver,
                                    i18n.t(
                                        "нажмите «Перезапустить и обновить»",
                                        "click «Restart to update»"
                                    )
                                ),
                                is_error: false,
                            });
                        }
                        Err(e) => {
                            tracing::warn!("Auto-update download failed: {}", e);
                            let msg = e.to_string();
                            let _ = tx.send(AsyncEvent::UpdateStateChanged(if silent {
                                UpdateState::Idle
                            } else {
                                UpdateState::Error(msg.clone())
                            }));
                            if !silent {
                                let _ = tx.send(AsyncEvent::ToastMessage { msg, is_error: true });
                            }
                        }
                    }
                }
                Ok(None) => {
                    let _ = tx.send(AsyncEvent::UpdateStateChanged(UpdateState::UpToDate));
                    if !silent {
                        let _ = tx.send(AsyncEvent::ToastMessage {
                            msg: i18n
                                .t("Установлена последняя версия", "You are on the latest version")
                                .to_string(),
                            is_error: false,
                        });
                    }
                }
                Err(e) => {
                    tracing::debug!("Update check error: {}", e);
                    if silent {
                        let _ = tx.send(AsyncEvent::UpdateStateChanged(UpdateState::Idle));
                    } else {
                        let msg = e.to_string();
                        let _ = tx.send(AsyncEvent::UpdateStateChanged(UpdateState::Error(
                            msg.clone(),
                        )));
                        let _ = tx.send(AsyncEvent::ToastMessage { msg, is_error: true });
                    }
                }
            }
            Self::wake(&waker);
        });
    }

    fn current_track(&self) -> Option<&Track> {
        self.queue_index.and_then(|idx| self.queue.get(idx))
    }

    fn localize_toast_message(lang: Language, raw: String) -> String {
        if lang == Language::Ru
            && raw.contains("Failed to connect to soundcloud.com")
        {
            return "Не удалось подключиться к soundcloud.com (проверьте VPN/прокси в Настройках)"
                .to_string();
        }
        raw
    }

    fn push_toast(&mut self, ctx: &mut Context, message: impl Into<String>, is_error: bool) {
        let localized = Self::localize_toast_message(self.config.language, message.into());
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        self.toasts.push(AppToast {
            id,
            message: localized,
            is_error,
            created_at: ctx.time,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        ctx.request_repaint();
    }

    fn render_toasts(&mut self, ctx: &mut Context, pal: &SoundCloudPalette) {
        if self.toasts.is_empty() {
            return;
        }
        let now = ctx.time;
        const TOAST_LIFE: f64 = 3.4;
        const TOAST_FADE_END: f64 = 3.9;
        self.toasts.retain(|t| now - t.created_at < TOAST_FADE_END);
        if self.toasts.is_empty() {
            return;
        }

        let layer = ctx.layer(Id::new("sc_custom_toasts"), Order::Toast);
        let screen = ctx.screen;
        let mut y = NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 12.0;
        let mut next_wake: Option<f64> = None;

        for toast in &self.toasts {
            let age = (now - toast.created_at).max(0.0);
            let visible = age < TOAST_LIFE;
            if visible {
                let rem = (TOAST_LIFE - age).max(0.02);
                next_wake = Some(next_wake.map_or(rem, |prev| prev.min(rem)));
            }
            let alpha = ctx.animate_bool(
                Id::new(("sc_toast_vis", toast.id)),
                visible,
                if visible {
                    Tuning::new(0.44, 0.70)
                } else {
                    Tuning::new(0.28, 1.0)
                },
            );
            if alpha <= 0.01 {
                continue;
            }
            let max_text_w = (screen.width() - 120.0).clamp(200.0, 560.0);
            let layout = ctx
                .text
                .layout(&toast.message, &style_body_bold().truncate(max_text_w));
            let pill_w = layout.size.x + 22.0 + 36.0;
            let pill_h = 40.0;
            let slide_y = y - (1.0 - alpha) * 10.0;
            let r = Rect::from_center_size(
                vec2(screen.center().x, slide_y + pill_h * 0.5),
                vec2(pill_w, pill_h),
            );
            let mut glass = Glass::new(r, Corner::Capsule, ctx.theme.thick).presence(alpha);
            glass.material.shadow_radius = 18.0;
            glass.material.shadow_y = 6.0;
            let a = ctx.prepare_glass(Id::new(("sc_toast_g", toast.id)), &mut glass, false);
            let text_col = a.surface().text_color().fade(alpha);
            let icon_col = if toast.is_error {
                SC_DANGER.fade(alpha)
            } else {
                SC_SUCCESS.fade(alpha)
            };
            let icon = if toast.is_error {
                rust_glass::Icon::Warning
            } else {
                rust_glass::Icon::Check
            };
            let mut p = ctx.painter(layer, Rect::EVERYTHING);
            p.glass(&glass);
            if toast.is_error {
                p.stroke(r, Corner::Capsule, 1.0, SC_DANGER.alpha(0.35 * alpha));
            } else {
                p.stroke(r, Corner::Capsule, 1.0, pal.divider.fade(alpha));
            }
            let content_w = 22.0 + layout.size.x;
            let start_x = r.center().x - content_w * 0.5;
            p.icon(vec2(start_x + 8.0, r.center().y), 17.0, icon, icon_col);
            p.text(
                vec2(start_x + 22.0, r.center().y - layout.size.y * 0.5),
                &layout,
                text_col,
            );
            y += pill_h + 8.0;
        }

        if let Some(rem) = next_wake {
            ctx.request_repaint_after(Duration::from_secs_f64(rem));
        }
    }

    fn set_route(&mut self, next: Route, push_history: bool) {
        self.lyrics_open = false;
        self.lyrics_hide_ui = false;
        self.theater_settings_open = false;
        if self.route != next {
            let subtab_only = is_subtab_switch(&self.route, &next);
            if push_history {
                self.route_history.push(self.route.clone());
                if self.route_history.len() > 40 {
                    self.route_history.remove(0);
                }
            }
            self.route = next;
            if subtab_only {
                // Keep Hero Banner, Tab Bar, and Scroll Offset completely stationary;
                // animate ONLY a subtle fast fade on the inner tab body.
                if self.config.smooth_animations {
                    self.subtab_spring = Spring::new(0.0);
                } else {
                    self.subtab_spring = Spring::new(1.0);
                }
            } else {
                self.subtab_spring = Spring::new(1.0);
                if self.config.smooth_animations {
                    self.route_spring = Spring::new(0.0);
                } else {
                    self.route_spring = Spring::new(1.0);
                }
            }
        }
    }

    fn prepare_profile_for_user(&mut self, uid: u64, initial_user: Option<User>) {
        if self.profile.user_id != uid {
            let mut cached_tabs = HashMap::new();
            for ((cached_uid, cached_tab), data) in &self.profile_tab_cache {
                if *cached_uid == uid {
                    cached_tabs.insert(*cached_tab, data.clone());
                }
            }
            let cached_sidebar = self.profile_sidebar_cache.get(&uid).cloned();
            let need_sidebar = cached_sidebar.is_none();
            let mut sidebar = cached_sidebar.unwrap_or_default();
            if need_sidebar {
                sidebar.loading = true;
            }
            self.profile = ProfileState {
                user_id: uid,
                user: initial_user,
                tabs: cached_tabs,
                loading_tabs: HashSet::new(),
                sidebar,
            };
            self.spawn_load_profile_user(uid);
            if need_sidebar {
                self.spawn_load_profile_sidebar(uid);
            }
        } else if self.profile.user.is_none() && initial_user.is_some() {
            self.profile.user = initial_user;
        }
    }

    fn ensure_lyrics_loaded_for_current(&mut self, force: bool) {
        if !self.config.theater_show_lyrics {
            return;
        }
        let Some(track) = self.current_track().cloned() else {
            return;
        };
        let tid = track.id;
        if !force {
            if let Some(existing) = self.lyrics_cache.get(&tid) {
                if !matches!(existing, LyricsLoadState::Error(_)) {
                    return;
                }
            }
        }
        if self.lyrics_cache.len() > 80 {
            self.lyrics_cache.clear();
        }
        self.lyrics_cache.insert(tid, LyricsLoadState::Loading);

        let proxy = self.config.proxy.clone();
        let socks = self.vpn.active_socks_url();
        let tx = self.tx.clone();
        let waker = self.waker.clone();

        self.rt.spawn(async move {
            let result = match updater::build_updater_http_client(&proxy, socks.as_deref()) {
                Ok(http) => lyrics::fetch_lyrics_for_track(&http, &track)
                    .await
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(AsyncEvent::LyricsLoaded {
                track_id: tid,
                result,
            });
            Self::wake(&waker);
        });
    }

    fn ensure_profile_tab_loaded(&mut self, uid: u64, tab: ProfileTab) {
        if let Some(cached) = self.profile_tab_cache.get(&(uid, tab)).cloned() {
            self.profile.tabs.insert(tab, cached);
            self.profile.loading_tabs.remove(&tab);
            return;
        }
        if !self.profile.tabs.contains_key(&tab) && !self.profile.loading_tabs.contains(&tab) {
            self.profile.loading_tabs.insert(tab);
            self.spawn_load_profile_tab(uid, tab);
        }
    }

    fn poll_in_app_auth(&mut self, ctx: &mut Context) {
        let mut events = Vec::new();
        if let Some(ref session) = self.in_app_auth {
            while let Some(ev) = session.try_recv() {
                events.push(ev);
            }
        }
        if events.is_empty() {
            return;
        }
        let i18n = I18n::new(self.config.language);
        let mut clear_session = false;
        for ev in events {
            match ev {
                AuthEvent::Opened => {
                    self.in_app_auth_status = Some(
                        i18n.t(
                            "Окно входа SoundCloud открыто — завершите вход...",
                            "SoundCloud sign-in window is open — finish signing in...",
                        )
                        .to_string(),
                    );
                }
                AuthEvent::Succeeded { oauth_token } => {
                    clear_session = true;
                    self.config.oauth_token = oauth_token.clone();
                    self.config.save();
                    self.client.set_oauth_token(oauth_token);
                    self.images.on_network_changed();
                    self.spawn_load_me();
                    self.spawn_load_home();
                    crate::auth::bring_app_window_to_foreground();
                }
                AuthEvent::Cancelled => {
                    clear_session = true;
                    self.push_toast(
                        ctx,
                        i18n.t("Вход отменён", "Sign-in cancelled"),
                        false,
                    );
                }
                AuthEvent::Failed(err) => {
                    clear_session = true;
                    self.push_toast(
                        ctx,
                        format!(
                            "{}: {}",
                            i18n.t("Ошибка входа", "Sign-in failed"),
                            err
                        ),
                        true,
                    );
                }
            }
        }
        if clear_session {
            self.in_app_auth = None;
            self.in_app_auth_status = None;
        }
        ctx.request_repaint();
    }

    fn poll_async_events(&mut self, ctx: &mut Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AsyncEvent::ClientIdReady(res) => match res {
                    Ok(cid) => {
                        self.config.cached_client_id = cid;
                        self.config.save();
                        self.push_toast(
                            ctx,
                            I18n::new(self.config.language)
                                .t("SoundCloud Client ID обновлён", "SoundCloud Client ID refreshed"),
                            false,
                        );
                        if self.home.mixed_selections.is_empty() {
                            self.spawn_load_home();
                        }
                    }
                    Err(e) => {
                        self.push_toast(ctx, e, true);
                    }
                },
                AsyncEvent::MeLoaded(res) => match res {
                    Ok(user) => {
                        let uid = user.id;
                        let tier = user.subscription_label();
                        let name = user.display_name().to_string();
                        self.client.set_analytics_id(user.analytics_id.clone());
                        self.me = Some(user);
                        self.spawn_load_social_ids(uid);
                        self.spawn_load_library(uid);
                        self.spawn_load_feed(None);
                        self.spawn_load_notifications();
                        self.push_toast(
                            ctx,
                            format!(
                                "{} {} ({})",
                                I18n::new(self.config.language).t("Вход выполнен:", "Signed in:"),
                                name,
                                tier
                            ),
                            false,
                        );
                    }
                    Err(e) => {
                        self.me = None;
                        self.push_toast(
                            ctx,
                            format!(
                                "{}: {}",
                                I18n::new(self.config.language)
                                    .t("Ошибка авторизации", "Auth error"),
                                e
                            ),
                            true,
                        );
                    }
                },
                AsyncEvent::SocialIdsLoaded {
                    likes,
                    reposts,
                    following,
                } => {
                    self.liked_tracks = likes;
                    self.reposted_tracks = reposts;
                    self.following_users = following;
                }
                AsyncEvent::HomeLoaded {
                    recently_played,
                    mixed,
                    suggested,
                    error,
                } => {
                    self.home.loading = false;
                    self.home.error = error;
                    if !recently_played.is_empty() {
                        self.home.recently_played = recently_played;
                    }
                    if !mixed.is_empty() {
                        self.home.mixed_selections = mixed;
                        self.last_home_loaded_at = Some(Instant::now());
                    }
                    if !suggested.is_empty() {
                        self.home.suggested_users = suggested;
                    }
                }
                AsyncEvent::FeedLoaded {
                    append,
                    items,
                    next_href,
                    error,
                } => {
                    self.feed.loading = false;
                    self.feed.error = error;
                    if append {
                        self.feed.items.extend(items);
                    } else {
                        self.feed.items = items;
                    }
                    self.feed.next_href = next_href;
                }
                AsyncEvent::LibraryLoaded {
                    likes,
                    playlists,
                    liked_playlists,
                    stations,
                    following,
                    history,
                    error,
                } => {
                    self.library.loading = false;
                    self.library.error = error;
                    self.library.likes = likes;
                    self.library.playlists = playlists;
                    self.library.liked_playlists = liked_playlists;
                    self.library.stations = stations;
                    self.library.following = following;
                    self.library.history = history;
                }
                AsyncEvent::PlayHistorySynced {
                    tracks,
                    home_recently_played,
                } => {
                    if !tracks.is_empty() {
                        self.library.history = tracks;
                    }
                    if !home_recently_played.is_empty() {
                        self.home.recently_played = home_recently_played;
                    }
                }
                AsyncEvent::SearchLoaded {
                    append,
                    items,
                    next_href,
                    error,
                } => {
                    self.search.loading = false;
                    self.search.error = error;
                    if append {
                        self.search.results.extend(items);
                    } else {
                        self.search.results = items;
                    }
                    self.search.next_href = next_href;
                }
                AsyncEvent::TrackDetailLoaded {
                    track_id,
                    track,
                    comments,
                    related,
                    playlists,
                    playlists_next_href,
                    albums,
                    albums_next_href,
                } => {
                    if self.track_detail.track_id == track_id {
                        self.track_detail.loading = false;
                        if let Some(t) = track {
                            self.track_detail.track = Some(t);
                        }
                        self.track_detail.comments = comments;
                        self.track_detail.related = related;
                        self.track_detail.playlists.clear();
                        append_unique_playlists(&mut self.track_detail.playlists, playlists);
                        self.track_detail.playlists_next_href = playlists_next_href;
                        self.track_detail.loading_more_playlists = false;
                        self.track_detail.albums.clear();
                        append_unique_playlists(&mut self.track_detail.albums, albums);
                        self.track_detail.albums_next_href = albums_next_href;
                        self.track_detail.loading_more_albums = false;
                    }
                }
                AsyncEvent::TrackPlaylistsMoreLoaded {
                    track_id,
                    playlists,
                    next_href,
                } => {
                    if self.track_detail.track_id == track_id {
                        self.track_detail.loading_more_playlists = false;
                        append_unique_playlists(&mut self.track_detail.playlists, playlists);
                        self.track_detail.playlists_next_href = next_href;
                    }
                }
                AsyncEvent::TrackAlbumsMoreLoaded {
                    track_id,
                    albums,
                    next_href,
                } => {
                    if self.track_detail.track_id == track_id {
                        self.track_detail.loading_more_albums = false;
                        append_unique_playlists(&mut self.track_detail.albums, albums);
                        self.track_detail.albums_next_href = next_href;
                    }
                }
                AsyncEvent::CommentPosted { track_id, result } => {
                    self.track_detail.posting_comment = false;
                    match result {
                        Ok(comment) => {
                            if self.track_detail.track_id == track_id {
                                self.track_detail.comments.insert(0, comment);
                            }
                            self.push_toast(
                                ctx,
                                I18n::new(self.config.language)
                                    .t("Комментарий опубликован", "Comment posted"),
                                false,
                            );
                        }
                        Err(e) => self.push_toast(ctx, e, true),
                    }
                }
                AsyncEvent::ProfileUserLoaded { user_id, user } => {
                    if self.profile.user_id == user_id {
                        if let Some(u) = user {
                            self.profile.user = Some(u);
                        }
                    }
                }
                AsyncEvent::ProfileTabLoaded {
                    user_id,
                    tab,
                    all_items,
                    tracks,
                    playlists,
                    reposts,
                    liked_tracks,
                    followings,
                } => {
                    let data = ProfileTabData {
                        all_items,
                        tracks,
                        playlists,
                        reposts,
                        liked_tracks,
                        followings,
                    };
                    if self.profile_tab_cache.len() > 80 {
                        self.profile_tab_cache.clear();
                    }
                    self.profile_tab_cache.insert((user_id, tab), data.clone());
                    if self.profile.user_id == user_id {
                        self.profile.loading_tabs.remove(&tab);
                        self.profile.tabs.insert(tab, data);
                    }
                }
                AsyncEvent::ProfileSidebarLoaded {
                    user_id,
                    likes,
                    followings,
                    web_profiles,
                    comments,
                } => {
                    let sb = ProfileSidebarData {
                        likes: likes.clone(),
                        followings: followings.clone(),
                        web_profiles,
                        comments,
                        loading: false,
                    };
                    if self.profile_sidebar_cache.len() > 40 {
                        self.profile_sidebar_cache.clear();
                    }
                    self.profile_sidebar_cache.insert(user_id, sb.clone());

                    // Pre-warm Likes & Following tab caches so switching to them is instant
                    if !likes.is_empty()
                        && !self.profile_tab_cache.contains_key(&(user_id, ProfileTab::Likes))
                    {
                        let d = ProfileTabData {
                            liked_tracks: likes,
                            ..Default::default()
                        };
                        self.profile_tab_cache
                            .insert((user_id, ProfileTab::Likes), d.clone());
                        if self.profile.user_id == user_id {
                            self.profile.tabs.entry(ProfileTab::Likes).or_insert(d);
                        }
                    }
                    if !followings.is_empty()
                        && !self
                            .profile_tab_cache
                            .contains_key(&(user_id, ProfileTab::Following))
                    {
                        let d = ProfileTabData {
                            followings,
                            ..Default::default()
                        };
                        self.profile_tab_cache
                            .insert((user_id, ProfileTab::Following), d.clone());
                        if self.profile.user_id == user_id {
                            self.profile.tabs.entry(ProfileTab::Following).or_insert(d);
                        }
                    }

                    if self.profile.user_id == user_id {
                        self.profile.sidebar = sb;
                    }
                }
                AsyncEvent::LyricsLoaded { track_id, result } => {
                    let state = match result {
                        Ok(Some(tl)) => LyricsLoadState::Ready(tl),
                        Ok(None) => LyricsLoadState::NotFound,
                        Err(e) => LyricsLoadState::Error(e),
                    };
                    self.lyrics_cache.insert(track_id, state);
                    if self.current_track().map(|t| t.id) == Some(track_id) {
                        self.lyrics_view_state.force_resync_scroll();
                    }
                }
                AsyncEvent::PlaylistLoaded {
                    playlist_id,
                    urn,
                    result,
                } => {
                    let matches_id =
                        playlist_id != 0 && self.playlist_detail.playlist_id == playlist_id;
                    let matches_urn = urn.is_some() && self.playlist_detail.urn == urn;
                    if matches_id || matches_urn {
                        self.playlist_detail.loading = false;
                        match result {
                            Ok(pl) => self.playlist_detail.playlist = Some(pl),
                            Err(e) => self.push_toast(ctx, e, true),
                        }
                    }
                }
                AsyncEvent::PlayPlaylistNowLoaded {
                    playlist_key,
                    result,
                } => {
                    if self.loading_playlist_key.as_deref() == Some(playlist_key.as_str()) {
                        self.loading_playlist_key = None;
                    }
                    match result {
                        Ok(pl) => {
                            let ctx_urn = playlist_context_urn(&pl);
                            let playable: Vec<Track> =
                                pl.tracks.into_iter().filter(|t| !t.is_stub()).collect();
                            if !playable.is_empty() {
                                self.active_playlist_key = Some(playlist_key);
                                self.active_context_urn = ctx_urn;
                                self.capture_play_origin_from_route(true);
                                self.queue = playable;
                                self.play_queue_index(0);
                                ctx.request_repaint();
                            } else {
                                self.push_toast(
                                    ctx,
                                    I18n::new(self.config.language)
                                        .t("Плейлист пуст", "Playlist is empty"),
                                    false,
                                );
                            }
                        }
                        Err(e) => self.push_toast(ctx, e, true),
                    }
                }
                AsyncEvent::WaveformLoaded { track_id, data } => {
                    self.waveforms_in_flight.remove(&track_id);
                    self.waveforms.insert(track_id, data);
                }
                AsyncEvent::NotificationsLoaded(res) => {
                    self.notifications_loading = false;
                    if let Ok(list) = res {
                        self.notifications = list;
                    }
                }
                AsyncEvent::AutoplayTracksLoaded(tracks) => {
                    let existing: HashSet<u64> = self.queue.iter().map(|t| t.id).collect();
                    let new_tracks: Vec<Track> = tracks
                        .into_iter()
                        .filter(|t| {
                            !existing.contains(&t.id)
                                && !self.unavailable_tracks.contains_key(&t.id)
                        })
                        .take(10)
                        .collect();
                    if !new_tracks.is_empty() {
                        let start_idx = self.queue.len();
                        self.queue.extend(new_tracks);
                        self.play_queue_index(start_idx);
                    }
                }
                AsyncEvent::PlaylistCreated(res) => match res {
                    Ok(pl) => {
                        self.library.playlists.insert(0, pl.clone());
                        self.push_toast(
                            ctx,
                            format!(
                                "{} \"{}\"",
                                I18n::new(self.config.language)
                                    .t("Создан плейлист", "Created playlist"),
                                pl.title
                            ),
                            false,
                        );
                    }
                    Err(e) => self.push_toast(ctx, e, true),
                },
                AsyncEvent::VlessSubFetched(res) => {
                    self.vpn_fetching_sub = false;
                    match res {
                        Ok((url, info)) => {
                            let count = info.nodes.len();
                            self.config.vpn.apply_subscription(url.clone(), info);
                            self.vpn_sub_input = url;
                            self.config.save();
                            self.push_toast(
                                ctx,
                                format!(
                                    "{}: {}",
                                    I18n::new(self.config.language).t(
                                        "Подписка загружена, серверов",
                                        "Subscription loaded, servers"
                                    ),
                                    count
                                ),
                                false,
                            );
                        }
                        Err(e) => self.push_toast(ctx, e, true),
                    }
                }
                AsyncEvent::VpnConnected(res) => match res {
                    Ok(port) => {
                        let socks = format!("socks5h://127.0.0.1:{}", port);
                        if let Err(e) = self
                            .client
                            .reconfigure_transport(&self.config.proxy, Some(&socks))
                        {
                            self.push_toast(ctx, e.to_string(), true);
                        } else {
                            self.push_toast(
                                ctx,
                                format!(
                                    "{} (127.0.0.1:{})",
                                    I18n::new(self.config.language)
                                        .t("VLESS Xray подключён", "VLESS Xray connected"),
                                    port
                                ),
                                false,
                            );
                            self.images.on_network_changed();
                            if self.client.client_id().is_empty() {
                                self.spawn_refresh_client_id();
                            }
                            if self.client.is_authenticated() && self.me.is_none() {
                                self.spawn_load_me();
                            }
                            self.spawn_load_home();
                        }
                    }
                    Err(e) => self.push_toast(ctx, e, true),
                },
                AsyncEvent::XrayDownloaded(res) => match res {
                    Ok(()) => {
                        self.settings.xray_version = XrayManager::xray_version();
                        self.push_toast(
                            ctx,
                            I18n::new(self.config.language)
                                .t("Официальный Xray-core установлен", "Official Xray-core installed"),
                            false,
                        );
                    }
                    Err(e) => self.push_toast(ctx, e, true),
                },
                AsyncEvent::UpdateStateChanged(new_state) => {
                    self.update_state = new_state;
                }
                AsyncEvent::ToastMessage { msg, is_error } => {
                    self.push_toast(ctx, msg, is_error);
                }
            }
        }
    }

    fn handle_actions(&mut self, ctx: &mut Context, actions: Vec<AppAction>) {
        let i18n = I18n::new(self.config.language);
        for action in actions {
            match action {
                AppAction::Navigate(target) => {
                    self.set_route(target.clone(), true);
                    self.on_route_entered(&target);
                }
                AppAction::NavigateBack => {
                    if matches!(self.route, Route::TrackDetail(_))
                        && self.track_detail.subview != TrackSubView::Overview
                    {
                        self.track_detail.subview = TrackSubView::Overview;
                    } else if let Some(prev) = self.route_history.pop() {
                        self.set_route(prev.clone(), false);
                        self.on_route_entered(&prev);
                    }
                }
                AppAction::PlayTrack {
                    track,
                    context_queue,
                } => {
                    self.active_playlist_key = None;
                    self.active_context_urn = self.context_urn_for_current_route();
                    self.capture_play_origin_from_route(context_queue.is_some());
                    self.loading_playlist_key = None;
                    ctx.request_repaint();
                    if let Some(reason) = self
                        .unavailable_tracks
                        .get(&track.id)
                        .cloned()
                        .or_else(|| {
                            crate::audio::is_definitely_unavailable(
                                &track,
                                self.client.is_authenticated(),
                            )
                            .map(str::to_string)
                        })
                    {
                        self.unavailable_tracks.insert(track.id, reason.clone());
                        self.unavailable_notice = Some((track, reason));
                        continue;
                    }
                    if let Some(list) = context_queue {
                        if let Some(pos) = list.iter().position(|t| t.id == track.id) {
                            self.queue = list;
                            self.play_queue_index(pos);
                        } else {
                            let mut q = vec![track];
                            q.extend(list);
                            self.queue = q;
                            self.play_queue_index(0);
                        }
                    } else if let Some(pos) = self.queue.iter().position(|t| t.id == track.id) {
                        self.play_queue_index(pos);
                    } else {
                        self.queue.push(track);
                        let idx = self.queue.len() - 1;
                        self.play_queue_index(idx);
                    }
                }
                AppAction::PlayTrackAtFraction { track, fraction } => {
                    self.active_playlist_key = None;
                    self.active_context_urn = self.context_urn_for_current_route();
                    self.capture_play_origin_from_route(false);
                    self.loading_playlist_key = None;
                    ctx.request_repaint();
                    if let Some(reason) = self
                        .unavailable_tracks
                        .get(&track.id)
                        .cloned()
                        .or_else(|| {
                            crate::audio::is_definitely_unavailable(
                                &track,
                                self.client.is_authenticated(),
                            )
                            .map(str::to_string)
                        })
                    {
                        self.unavailable_tracks.insert(track.id, reason.clone());
                        self.unavailable_notice = Some((track, reason));
                        continue;
                    }
                    self.pending_seek_fraction = Some((track.id, fraction));
                    if let Some(pos) = self.queue.iter().position(|t| t.id == track.id) {
                        self.play_queue_index(pos);
                    } else {
                        self.queue.push(track);
                        let idx = self.queue.len() - 1;
                        self.play_queue_index(idx);
                    }
                }
                AppAction::TogglePlayPause => {
                    let snap = self.audio.snapshot();
                    if snap.status == PlaybackStatus::Idle {
                        if let Some(idx) = self.queue_index {
                            self.play_queue_index(idx);
                        } else if !self.queue.is_empty() {
                            self.play_queue_index(0);
                        }
                    } else {
                        let now_playing = self.audio.toggle_play_pause();
                        if let Some(tr) = self.current_track().cloned() {
                            self.spawn_report_playback_event(
                                tr,
                                if now_playing { "play" } else { "pause" },
                                (snap.position_secs * 1000.0) as u64,
                                "manual",
                                (!now_playing).then_some("pause"),
                            );
                        }
                        self.sync_discord_rpc(now_playing, snap.position_secs, snap.duration_secs);
                    }
                }
                AppAction::Seek(secs) => {
                    let prev_snap = self.audio.snapshot();
                    let was_playing = prev_snap.status == PlaybackStatus::Playing;
                    if was_playing && self.play_started_reported_seq == self.play_session_seq {
                        if let Some(tr) = self.current_track().cloned() {
                            self.spawn_report_playback_event(
                                tr.clone(),
                                "pause",
                                (prev_snap.position_secs * 1000.0) as u64,
                                "manual",
                                Some("pause"),
                            );
                            self.spawn_report_playback_event(
                                tr,
                                "play",
                                (secs * 1000.0) as u64,
                                "manual",
                                None,
                            );
                        }
                    }
                    self.audio.seek(secs);
                    self.last_checkpoint_secs = secs;
                    self.lyrics_view_state.force_resync_scroll();
                    let snap = self.audio.snapshot();
                    self.sync_discord_rpc(
                        snap.status == PlaybackStatus::Playing,
                        secs,
                        snap.duration_secs,
                    );
                }
                AppAction::NextTrack => self.advance_track(true),
                AppAction::PrevTrack => {
                    let snap = self.audio.snapshot();
                    if snap.position_secs > 3.5 {
                        self.audio.seek(0.0);
                    } else if let Some(idx) = self.queue_index {
                        if idx > 0 {
                            self.play_queue_index(idx - 1);
                        } else if self.repeat == RepeatMode::All && !self.queue.is_empty() {
                            self.play_queue_index(self.queue.len() - 1);
                        } else {
                            self.audio.seek(0.0);
                        }
                    }
                }
                AppAction::ToggleShuffle => {
                    self.shuffle = !self.shuffle;
                }
                AppAction::CycleRepeat => {
                    self.repeat = self.repeat.next();
                }
                AppAction::SetVolume(v) => {
                    self.config.volume = v.clamp(0.0, 1.0);
                    if self.config.volume > 0.01 && self.config.muted {
                        self.config.muted = false;
                        self.audio.set_muted(false);
                    }
                    self.audio.set_volume(self.config.volume);
                    self.config.save();
                }
                AppAction::ToggleMute => {
                    self.config.muted = !self.config.muted;
                    self.audio.set_muted(self.config.muted);
                    self.config.save();
                }
                AppAction::ToggleQueueDrawer => {
                    self.queue_drawer_open = !self.queue_drawer_open;
                }
                AppAction::ToggleLyricsMode => {
                    self.lyrics_open = !self.lyrics_open;
                    if self.lyrics_open {
                        self.lyrics_view_state.force_resync_scroll();
                        self.ensure_lyrics_loaded_for_current(false);
                    } else {
                        self.lyrics_hide_ui = false;
                        self.theater_settings_open = false;
                        if ctx.is_window_fullscreen() {
                            ctx.set_fullscreen_window(false);
                        }
                    }
                }
                AppAction::CloseLyricsMode => {
                    self.lyrics_open = false;
                    self.lyrics_hide_ui = false;
                    self.theater_settings_open = false;
                    if ctx.is_window_fullscreen() {
                        ctx.set_fullscreen_window(false);
                    }
                }
                AppAction::ToggleLyricsHideUi => {
                    if self.lyrics_open {
                        self.lyrics_hide_ui = !self.lyrics_hide_ui;
                        if self.lyrics_hide_ui {
                            self.theater_settings_open = false;
                        }
                    }
                }
                AppAction::ToggleTheaterSettings => {
                    if self.lyrics_open {
                        self.theater_settings_open = !self.theater_settings_open;
                    }
                }
                AppAction::CloseTheaterSettings => {
                    self.theater_settings_open = false;
                }
                AppAction::SetTheaterShowLyrics(enabled) => {
                    if self.config.theater_show_lyrics != enabled {
                        self.config.theater_show_lyrics = enabled;
                        self.config.save();
                        self.lyrics_view_state.force_resync_scroll();
                        if enabled && self.lyrics_open {
                            self.ensure_lyrics_loaded_for_current(false);
                        }
                    }
                }
                AppAction::ToggleFullscreen => {
                    ctx.toggle_fullscreen_window();
                }
                AppAction::RemoveSearchHistoryItem(query) => {
                    self.config.remove_search_history(&query);
                }
                AppAction::ClearSearchHistory => {
                    self.config.clear_search_history();
                }
                AppAction::AddToQueue(track) => {
                    let title = track.title.clone();
                    self.queue.push(track);
                    self.push_toast(
                        ctx,
                        format!(
                            "{} \"{}\"",
                            i18n.t("Добавлено в очередь:", "Added to queue:"),
                            title
                        ),
                        false,
                    );
                }
                AppAction::PlayQueueIndex(idx) => {
                    if idx < self.queue.len() {
                        self.play_queue_index(idx);
                    }
                }
                AppAction::RemoveQueueIndex(idx) => {
                    if idx < self.queue.len() {
                        self.queue.remove(idx);
                        if let Some(cur) = self.queue_index {
                            if idx < cur {
                                self.queue_index = Some(cur - 1);
                            } else if idx == cur {
                                if self.queue.is_empty() {
                                    self.queue_index = None;
                                    self.audio.stop();
                                    self.discord.clear();
                                } else {
                                    let next_i = cur.min(self.queue.len() - 1);
                                    self.play_queue_index(next_i);
                                }
                            }
                        }
                    }
                }
                AppAction::MoveQueueItem(from, to) => {
                    if from < self.queue.len() && to < self.queue.len() {
                        self.queue.swap(from, to);
                        if self.queue_index == Some(from) {
                            self.queue_index = Some(to);
                        } else if self.queue_index == Some(to) {
                            self.queue_index = Some(from);
                        }
                    }
                }
                AppAction::ClearQueue => {
                    self.queue.clear();
                    self.queue_index = None;
                    self.active_playlist_key = None;
                    self.loading_playlist_key = None;
                    self.audio.stop();
                    self.discord.clear();
                }
                AppAction::ToggleLikeTrack(track) => {
                    let Some(uid) = self.me.as_ref().map(|u| u.id) else {
                        self.push_toast(
                            ctx,
                            i18n.t("Войдите в аккаунт для лайков", "Sign in to like tracks"),
                            true,
                        );
                        continue;
                    };
                    let now_liked = !self.liked_tracks.contains(&track.id);
                    if now_liked {
                        self.liked_tracks.insert(track.id);
                        self.library.likes.insert(0, track.clone());
                    } else {
                        self.liked_tracks.remove(&track.id);
                        self.library.likes.retain(|t| t.id != track.id);
                    }
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    let waker = self.waker.clone();
                    let tid = track.id;
                    self.rt.spawn(async move {
                        if let Err(e) = client.set_track_like(uid, tid, now_liked).await {
                            let _ = tx.send(AsyncEvent::ToastMessage {
                                msg: e.to_string(),
                                is_error: true,
                            });
                            Self::wake(&waker);
                        }
                    });
                }
                AppAction::ToggleRepostTrack(track) => {
                    let Some(uid) = self.me.as_ref().map(|u| u.id) else {
                        self.push_toast(
                            ctx,
                            i18n.t("Войдите в аккаунт для репостов", "Sign in to repost tracks"),
                            true,
                        );
                        continue;
                    };
                    let now_rep = !self.reposted_tracks.contains(&track.id);
                    if now_rep {
                        self.reposted_tracks.insert(track.id);
                    } else {
                        self.reposted_tracks.remove(&track.id);
                    }
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    let waker = self.waker.clone();
                    let tid = track.id;
                    self.rt.spawn(async move {
                        if let Err(e) = client.set_track_repost(uid, tid, now_rep).await {
                            let _ = tx.send(AsyncEvent::ToastMessage {
                                msg: e.to_string(),
                                is_error: true,
                            });
                            Self::wake(&waker);
                        }
                    });
                }
                AppAction::ToggleLikePlaylist(pl) => {
                    let Some(uid) = self.me.as_ref().map(|u| u.id) else {
                        self.push_toast(
                            ctx,
                            i18n.t("Войдите в аккаунт", "Sign in required"),
                            true,
                        );
                        continue;
                    };
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    let waker = self.waker.clone();
                    let pid = pl.id;
                    let ok_msg = i18n
                        .t("Плейлист добавлен в лайки", "Playlist liked")
                        .to_string();
                    self.rt.spawn(async move {
                        match client.set_playlist_like(uid, pid, true).await {
                            Ok(()) => {
                                let _ = tx.send(AsyncEvent::ToastMessage {
                                    msg: ok_msg,
                                    is_error: false,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(AsyncEvent::ToastMessage {
                                    msg: e.to_string(),
                                    is_error: true,
                                });
                            }
                        }
                        Self::wake(&waker);
                    });
                }
                AppAction::ToggleFollowUser(user) => {
                    if !self.client.is_authenticated() {
                        self.push_toast(
                            ctx,
                            i18n.t("Войдите в аккаунт для подписок", "Sign in to follow artists"),
                            true,
                        );
                        continue;
                    }
                    let now_follow = !self.following_users.contains(&user.id);
                    if now_follow {
                        self.following_users.insert(user.id);
                    } else {
                        self.following_users.remove(&user.id);
                    }
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    let waker = self.waker.clone();
                    let target_id = user.id;
                    self.rt.spawn(async move {
                        if let Err(e) = client.set_follow(target_id, now_follow).await {
                            let _ = tx.send(AsyncEvent::ToastMessage {
                                msg: e.to_string(),
                                is_error: true,
                            });
                            Self::wake(&waker);
                        }
                    });
                }
                AppAction::OpenAddToPlaylist(track) => {
                    if !self.client.is_authenticated() {
                        self.push_toast(
                            ctx,
                            i18n.t(
                                "Войдите в аккаунт для управления плейлистами",
                                "Sign in to manage playlists",
                            ),
                            true,
                        );
                    } else {
                        self.add_to_playlist_track = Some(track);
                    }
                }
                AppAction::AddTrackToPlaylist {
                    playlist_id,
                    track_id,
                } => {
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    let waker = self.waker.clone();
                    let ok_msg = i18n
                        .t("Трек добавлен в плейлист", "Track added to playlist")
                        .to_string();
                    self.rt.spawn(async move {
                        match client.get_playlist(playlist_id).await {
                            Ok(pl) => {
                                let mut ids: Vec<u64> = pl
                                    .tracks
                                    .iter()
                                    .map(|t| t.id)
                                    .filter(|&id| id != 0)
                                    .collect();
                                if !ids.contains(&track_id) {
                                    ids.push(track_id);
                                }
                                match client.update_playlist_tracks(playlist_id, &ids).await {
                                    Ok(_) => {
                                        let _ = tx.send(AsyncEvent::ToastMessage {
                                            msg: ok_msg,
                                            is_error: false,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = tx.send(AsyncEvent::ToastMessage {
                                            msg: e.to_string(),
                                            is_error: true,
                                        });
                                    }
                                }
                            }
                            Err(e) => {
                                let _ = tx.send(AsyncEvent::ToastMessage {
                                    msg: e.to_string(),
                                    is_error: true,
                                });
                            }
                        }
                        Self::wake(&waker);
                    });
                }
                AppAction::CreatePlaylist {
                    title,
                    is_public,
                    initial_track,
                } => {
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    let waker = self.waker.clone();
                    self.rt.spawn(async move {
                        let ids: Vec<u64> = initial_track.into_iter().collect();
                        let res = client
                            .create_playlist(&title, is_public, &ids)
                            .await
                            .map_err(|e| e.to_string());
                        let _ = tx.send(AsyncEvent::PlaylistCreated(res));
                        Self::wake(&waker);
                    });
                }
                AppAction::DeletePlaylist(pid) => {
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    let waker = self.waker.clone();
                    self.library.playlists.retain(|p| p.id != pid);
                    self.route = Route::Library(LibraryTab::Playlists);
                    let ok_msg = i18n.t("Плейлист удалён", "Playlist deleted").to_string();
                    self.rt.spawn(async move {
                        match client.delete_playlist(pid).await {
                            Ok(()) => {
                                let _ = tx.send(AsyncEvent::ToastMessage {
                                    msg: ok_msg,
                                    is_error: false,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(AsyncEvent::ToastMessage {
                                    msg: e.to_string(),
                                    is_error: true,
                                });
                            }
                        }
                        Self::wake(&waker);
                    });
                }
                AppAction::PostComment {
                    track_id,
                    body,
                    timestamp_ms,
                } => {
                    self.track_detail.posting_comment = true;
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    let waker = self.waker.clone();
                    self.rt.spawn(async move {
                        let res = client
                            .post_comment(track_id, &body, timestamp_ms)
                            .await
                            .map_err(|e| e.to_string());
                        let _ = tx.send(AsyncEvent::CommentPosted {
                            track_id,
                            result: res,
                        });
                        Self::wake(&waker);
                    });
                }
                AppAction::SubmitSearch {
                    query,
                    category,
                    time,
                    duration,
                } => {
                    self.config.push_search_history(&query);
                    self.search_input = query.clone();
                    self.search.query = query;
                    self.search.category = category;
                    self.search.time_filter = time;
                    self.search.duration_filter = duration;
                    self.search.results.clear();
                    self.search.next_href = None;
                    self.set_route(Route::Search, true);
                    self.spawn_search(false);
                }
                AppAction::LoadMoreSearch => {
                    if self.search.next_href.is_some() && !self.search.loading {
                        self.spawn_search(true);
                    }
                }
                AppAction::LoadMoreFeed => {
                    if let Some(next) = self.feed.next_href.clone() {
                        if !self.feed.loading {
                            self.spawn_load_feed(Some(next));
                        }
                    }
                }
                AppAction::LoadMoreTrackPlaylists => {
                    if let Some(next) = self.track_detail.playlists_next_href.clone() {
                        if !self.track_detail.loading_more_playlists {
                            let tid = self.track_detail.track_id;
                            self.track_detail.loading_more_playlists = true;
                            let client = self.client.clone();
                            let tx = self.tx.clone();
                            let waker = self.waker.clone();
                            self.rt.spawn(async move {
                                let res = client.get_track_playlists(tid, 20, Some(&next)).await;
                                let (playlists, next_href) = match res {
                                    Ok(c) => (
                                        c.collection,
                                        c.next_href.filter(|h| !h.trim().is_empty()),
                                    ),
                                    Err(_) => (Vec::new(), None),
                                };
                                let _ = tx.send(AsyncEvent::TrackPlaylistsMoreLoaded {
                                    track_id: tid,
                                    playlists,
                                    next_href,
                                });
                                Self::wake(&waker);
                            });
                        }
                    }
                }
                AppAction::LoadMoreTrackAlbums => {
                    if let Some(next) = self.track_detail.albums_next_href.clone() {
                        if !self.track_detail.loading_more_albums {
                            let tid = self.track_detail.track_id;
                            self.track_detail.loading_more_albums = true;
                            let client = self.client.clone();
                            let tx = self.tx.clone();
                            let waker = self.waker.clone();
                            self.rt.spawn(async move {
                                let res = client.get_track_albums(tid, 12, Some(&next)).await;
                                let (albums, next_href) = match res {
                                    Ok(c) => (
                                        c.collection,
                                        c.next_href.filter(|h| !h.trim().is_empty()),
                                    ),
                                    Err(_) => (Vec::new(), None),
                                };
                                let _ = tx.send(AsyncEvent::TrackAlbumsMoreLoaded {
                                    track_id: tid,
                                    albums,
                                    next_href,
                                });
                                Self::wake(&waker);
                            });
                        }
                    }
                }
                AppAction::RefreshHome => {
                    self.images.on_network_changed();
                    self.spawn_load_home();
                }
                AppAction::RefreshFeed => {
                    self.images.on_network_changed();
                    self.spawn_load_feed(None);
                }
                AppAction::RefreshLibrary => {
                    self.images.on_network_changed();
                    if let Some(uid) = self.me.as_ref().map(|u| u.id) {
                        self.spawn_load_library(uid);
                    }
                }
                AppAction::RefreshNotifications => self.spawn_load_notifications(),
                AppAction::OpenTrack(track) => {
                    let tid = track.id;
                    self.track_detail = TrackDetailState {
                        track_id: tid,
                        track: Some(track),
                        loading: true,
                        ..Default::default()
                    };
                    self.set_route(Route::TrackDetail(tid), true);
                    self.spawn_load_track_detail(tid);
                }
                AppAction::OpenUser(user) => {
                    let uid = user.id;
                    self.prepare_profile_for_user(uid, Some(user));
                    self.set_route(Route::Profile(uid, ProfileTab::All), true);
                    self.ensure_profile_tab_loaded(uid, ProfileTab::All);
                }
                AppAction::OpenPlaylist(pl) => {
                    if pl.is_system_playlist() {
                        if let Some(urn) = pl.effective_urn().map(str::to_string) {
                            self.playlist_detail = PlaylistDetailState {
                                playlist_id: 0,
                                urn: Some(urn.clone()),
                                playlist: Some(pl),
                                loading: true,
                            };
                            self.set_route(Route::SystemPlaylist(urn.clone()), true);
                            self.spawn_load_system_playlist(urn);
                        }
                    } else {
                        let pid = pl.id;
                        self.playlist_detail = PlaylistDetailState {
                            playlist_id: pid,
                            urn: pl.urn.clone(),
                            playlist: Some(pl),
                            loading: true,
                        };
                        self.set_route(Route::PlaylistDetail(pid), true);
                        self.spawn_load_playlist(pid);
                    }
                }
                AppAction::PlayPlaylistImmediately(pl) => {
                    let key = playlist_active_key(&pl);
                    if self.active_playlist_key.as_deref() == Some(key.as_str())
                        && self.current_track().is_some()
                    {
                        let snap = self.audio.snapshot();
                        if snap.status == PlaybackStatus::Idle {
                            if let Some(idx) = self.queue_index {
                                self.play_queue_index(idx);
                            } else if !self.queue.is_empty() {
                                self.play_queue_index(0);
                            }
                        } else {
                            let now_playing = self.audio.toggle_play_pause();
                            self.sync_discord_rpc(now_playing, snap.position_secs, snap.duration_secs);
                        }
                        continue;
                    }

                    let playable: Vec<Track> = pl
                        .tracks
                        .iter()
                        .filter(|t| !t.is_stub())
                        .cloned()
                        .collect();
                    if !playable.is_empty() {
                        self.loading_playlist_key = None;
                        self.active_playlist_key = Some(key);
                        self.active_context_urn = playlist_context_urn(&pl);
                        self.queue = playable;
                        self.play_queue_index(0);
                        ctx.request_repaint();
                    } else if pl.is_system_playlist() {
                        if let Some(urn) = pl.effective_urn().map(str::to_string) {
                            self.loading_playlist_key = Some(key.clone());
                            ctx.request_repaint();
                            self.spawn_play_playlist_now_system(key, urn);
                        }
                    } else if pl.id != 0 {
                        self.loading_playlist_key = Some(key.clone());
                        ctx.request_repaint();
                        self.spawn_play_playlist_now_id(key, pl.id);
                    }
                }
                AppAction::RequestWaveform(track_id, url) => {
                    if !self.waveforms.contains_key(&track_id)
                        && !self.waveforms_in_flight.contains(&track_id)
                    {
                        self.waveforms_in_flight.insert(track_id);
                        let client = self.client.clone();
                        let tx = self.tx.clone();
                        let waker = self.waker.clone();
                        self.rt.spawn(async move {
                            if let Ok(data) = client.get_waveform(&url).await {
                                let _ = tx.send(AsyncEvent::WaveformLoaded { track_id, data });
                                Self::wake(&waker);
                            }
                        });
                    }
                }
                AppAction::StartInAppSignIn => {
                    if let Some(ref existing) = self.in_app_auth {
                        existing.focus();
                    } else {
                        let socks = self.vpn.active_socks_url();
                        match InAppAuthSession::start(
                            self.config.language,
                            &self.config.proxy,
                            socks.as_deref(),
                            self.waker.clone(),
                        ) {
                            Ok(session) => {
                                self.in_app_auth_status = Some(
                                    i18n.t(
                                        "Открытие окна входа SoundCloud...",
                                        "Opening SoundCloud sign-in window...",
                                    )
                                    .to_string(),
                                );
                                self.in_app_auth = Some(session);
                            }
                            Err(e) => {
                                self.push_toast(ctx, e.to_string(), true);
                            }
                        }
                    }
                }
                AppAction::FocusInAppSignIn => {
                    if let Some(ref session) = self.in_app_auth {
                        session.focus();
                    }
                }
                AppAction::CancelInAppSignIn => {
                    if let Some(session) = self.in_app_auth.take() {
                        session.cancel();
                    }
                    self.in_app_auth_status = None;
                }
                AppAction::ShowTrackUnavailable { track, reason } => {
                    // Silently mark unavailable without popping up an intrusive modal
                    self.unavailable_tracks.insert(track.id, reason);
                }
                AppAction::SignOut => {
                    if let Some(session) = self.in_app_auth.take() {
                        session.cancel();
                    }
                    self.in_app_auth_status = None;
                    self.config.oauth_token.clear();
                    self.config.save();
                    self.client.set_oauth_token(String::new());
                    self.me = None;
                    self.liked_tracks.clear();
                    self.reposted_tracks.clear();
                    self.following_users.clear();
                    self.unavailable_tracks.clear();
                    self.home.recently_played.clear();
                    self.feed = FeedState::default();
                    self.library = LibraryState::default();
                    self.profile_tab_cache.clear();
                    self.profile_sidebar_cache.clear();
                    self.push_toast(ctx, i18n.t("Вы вышли из аккаунта", "Signed out"), false);
                }
                AppAction::RefreshClientId => {
                    if !self.config.manual_client_id.trim().is_empty() {
                        self.client
                            .set_client_id(self.config.manual_client_id.clone());
                        self.push_toast(
                            ctx,
                            i18n.t("Применён ручной Client ID", "Applied manual Client ID"),
                            false,
                        );
                    } else {
                        self.spawn_refresh_client_id();
                    }
                }
                AppAction::ApplyProxyConfig => {
                    let socks = self.vpn.active_socks_url();
                    match self
                        .client
                        .reconfigure_transport(&self.config.proxy, socks.as_deref())
                    {
                        Ok(()) => {
                            self.images.on_network_changed();
                            self.push_toast(
                                ctx,
                                i18n.t("Настройки прокси применены", "Proxy settings applied"),
                                false,
                            );
                            if self.client.client_id().is_empty() {
                                self.spawn_refresh_client_id();
                            }
                            self.spawn_load_home();
                        }
                        Err(e) => self.push_toast(ctx, e.to_string(), true),
                    }
                }
                AppAction::FetchVlessSubscription(url) => {
                    self.spawn_fetch_vless_sub(url);
                }
                AppAction::RefreshVpnSubscription => {
                    let url = self.config.vpn.subscription_url.trim().to_string();
                    if !url.is_empty() {
                        self.spawn_fetch_vless_sub(url);
                    }
                }
                AppAction::SaveVpnSubscriptionEdit {
                    title,
                    url,
                    raw_nodes_override,
                } => {
                    let prev_url = self.config.vpn.subscription_url.clone();
                    if let Some(raw) = raw_nodes_override {
                        match self.config.vpn.replace_subscription_from_raw(
                            &raw,
                            Some(title),
                            Some(url.clone()),
                        ) {
                            Ok(count) => {
                                self.vpn_sub_input = self.config.vpn.subscription_url.clone();
                                self.config.save();
                                self.push_toast(
                                    ctx,
                                    format!(
                                        "{}: {}",
                                        i18n.t(
                                            "Подписка обновлена, серверов",
                                            "Subscription updated, servers"
                                        ),
                                        count
                                    ),
                                    false,
                                );
                            }
                            Err(e) => self.push_toast(ctx, e.to_string(), true),
                        }
                    } else {
                        self.config.vpn.update_subscription_meta(title, url.clone());
                        self.vpn_sub_input = self.config.vpn.subscription_url.clone();
                        self.config.save();
                        self.push_toast(
                            ctx,
                            i18n.t("Подписка сохранена", "Subscription saved"),
                            false,
                        );
                        if !url.trim().is_empty() && url.trim() != prev_url.trim() {
                            self.spawn_fetch_vless_sub(url.trim().to_string());
                        }
                    }
                }
                AppAction::DeleteVpnSubscription => {
                    self.vpn.disconnect();
                    let _ = self.client.reconfigure_transport(&self.config.proxy, None);
                    self.images.on_network_changed();
                    self.config.vpn.delete_subscription();
                    self.vpn_sub_input.clear();
                    self.config.save();
                    self.push_toast(
                        ctx,
                        i18n.t("VLESS подписка удалена", "VLESS subscription deleted"),
                        false,
                    );
                }
                AppAction::RemoveVpnNode(idx) => {
                    let was_selected = idx == self.config.vpn.selected_index;
                    if self.config.vpn.remove_node(idx).is_some() {
                        self.config.save();
                        if self.config.vpn.nodes.is_empty() {
                            self.vpn.disconnect();
                            let _ = self.client.reconfigure_transport(&self.config.proxy, None);
                        } else if was_selected
                            && matches!(self.vpn.status(), VpnStatus::Connected { .. })
                        {
                            self.spawn_connect_vpn();
                        }
                        self.push_toast(
                            ctx,
                            i18n.t("Сервер удалён", "Server removed"),
                            false,
                        );
                    }
                }
                AppAction::SelectVpnServer(idx) => {
                    if self.config.vpn.select_node(idx) {
                        self.config.save();
                        if matches!(self.vpn.status(), VpnStatus::Connected { .. }) {
                            self.spawn_connect_vpn();
                        }
                    }
                }
                AppAction::ConnectVpn => {
                    self.spawn_connect_vpn();
                }
                AppAction::DisconnectVpn => {
                    self.vpn.disconnect();
                    let _ = self.client.reconfigure_transport(&self.config.proxy, None);
                    self.images.on_network_changed();
                    self.push_toast(
                        ctx,
                        i18n.t("VLESS Xray отключён", "VLESS Xray disconnected"),
                        false,
                    );
                }
                AppAction::DownloadXrayCore => {
                    let vpn = self.vpn.clone();
                    let tx = self.tx.clone();
                    let waker = self.waker.clone();
                    self.rt.spawn(async move {
                        let res = vpn
                            .download_official_xray()
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string());
                        let _ = tx.send(AsyncEvent::XrayDownloaded(res));
                        Self::wake(&waker);
                    });
                }
                AppAction::CheckForUpdates => {
                    self.spawn_check_for_updates(false);
                }
                AppAction::RestartToUpdate => {
                    if let UpdateState::ReadyToInstall {
                        ref installer_path, ..
                    } = self.update_state
                    {
                        match updater::launch_installer_for_restart(installer_path) {
                            Ok(()) => {
                                self.audio.stop();
                                self.vpn.disconnect();
                                ctx.close_window();
                            }
                            Err(e) => self.push_toast(ctx, e.to_string(), true),
                        }
                    }
                }
                AppAction::UpdateDiscordConfig => {
                    self.discord.update_config(self.config.discord_rpc.clone());
                    if self.config.discord_rpc.enabled {
                        let snap = self.audio.snapshot();
                        self.sync_discord_rpc(
                            snap.status == PlaybackStatus::Playing,
                            snap.position_secs,
                            snap.duration_secs,
                        );
                    }
                }
                AppAction::UpdateLocalBroadcastConfig => {
                    self.broadcast
                        .apply_config(self.config.local_broadcast.clone());
                    if self.config.local_broadcast.enabled {
                        let snap = self.audio.snapshot();
                        self.sync_broadcast_state(&snap, true);
                    }
                }
                AppAction::UpdateEqualizer => {
                    self.audio
                        .set_equalizer(self.config.equalizer.enabled, self.config.equalizer.bands_db);
                }
                AppAction::ClearImageCache => {
                    let n = self.images.clear_cache(ctx);
                    self.push_toast(
                        ctx,
                        format!(
                            "{}: {}",
                            i18n.t("Очищено файлов кэша", "Cleared cached images"),
                            n
                        ),
                        false,
                    );
                }
                AppAction::OpenExternalUrl(url) => {
                    let _ = open::that(url);
                }
                AppAction::CopyToClipboard(text) => {
                    ctx.copy_text(text);
                    self.push_toast(
                        ctx,
                        i18n.t("Ссылка скопирована", "Link copied to clipboard"),
                        false,
                    );
                }
            }
        }
    }

    fn on_route_entered(&mut self, route: &Route) {
        match route {
            Route::Home => {
                let stale = self
                    .last_home_loaded_at
                    .map(|t| t.elapsed() >= Duration::from_secs(300))
                    .unwrap_or(true);
                if (self.home.mixed_selections.is_empty() || stale) && !self.home.loading {
                    self.spawn_load_home();
                }
            }
            Route::Feed => {
                if self.feed.items.is_empty()
                    && self.client.is_authenticated()
                    && !self.feed.loading
                {
                    self.spawn_load_feed(None);
                }
            }
            Route::Library(tab) => {
                if self.library.likes.is_empty() && !self.library.loading {
                    if let Some(uid) = self.me.as_ref().map(|u| u.id) {
                        self.spawn_load_library(uid);
                    }
                } else if *tab == LibraryTab::History && self.client.is_authenticated() {
                    self.spawn_refresh_play_history();
                }
            }
            Route::Profile(uid, tab) => {
                self.prepare_profile_for_user(*uid, None);
                self.ensure_profile_tab_loaded(*uid, *tab);
            }
            Route::TrackDetail(tid) => {
                if self.track_detail.track_id != *tid {
                    self.track_detail = TrackDetailState {
                        track_id: *tid,
                        loading: true,
                        ..Default::default()
                    };
                    self.spawn_load_track_detail(*tid);
                }
            }
            Route::PlaylistDetail(pid) => {
                if self.playlist_detail.playlist_id != *pid {
                    self.playlist_detail = PlaylistDetailState {
                        playlist_id: *pid,
                        urn: None,
                        playlist: None,
                        loading: true,
                    };
                    self.spawn_load_playlist(*pid);
                }
            }
            Route::SystemPlaylist(urn) => {
                if self.playlist_detail.urn.as_deref() != Some(urn.as_str()) {
                    self.playlist_detail = PlaylistDetailState {
                        playlist_id: 0,
                        urn: Some(urn.clone()),
                        playlist: None,
                        loading: true,
                    };
                    self.spawn_load_system_playlist(urn.clone());
                }
            }
            Route::Notifications => {
                if self.notifications.is_empty() && self.client.is_authenticated() {
                    self.spawn_load_notifications();
                }
            }
            _ => {}
        }
    }

    fn capture_play_origin_from_route(&mut self, new_queue: bool) {
        if new_queue {
            self.play_queue_id = generate_uuid_v4();
        }
        let (page_name, page_urn, source) = match &self.route {
            Route::Home => ("home", None, "home"),
            Route::Feed => ("stream", None, "stream"),
            Route::Library(tab) => {
                let src = match tab {
                    LibraryTab::History => "history",
                    LibraryTab::Likes => "likes",
                    _ => "library",
                };
                ("library", None, src)
            }
            Route::Search => ("search", None, "search"),
            Route::TrackDetail(tid) => (
                "track",
                (*tid != 0).then(|| format!("soundcloud:tracks:{tid}")),
                "track-page",
            ),
            Route::PlaylistDetail(pid) => (
                "playlist",
                (*pid != 0).then(|| format!("soundcloud:playlists:{pid}")),
                "playlist",
            ),
            Route::SystemPlaylist(urn) => {
                let src = if urn.contains("personalized-tracks") {
                    "more-of-what-you-like"
                } else {
                    "system-playlist"
                };
                (
                    "system-playlist",
                    (!urn.trim().is_empty()).then(|| urn.clone()),
                    src,
                )
            }
            Route::Profile(uid, _) => (
                "user-profile",
                (*uid != 0).then(|| format!("soundcloud:users:{uid}")),
                "user-profile",
            ),
            Route::Notifications => ("notifications", None, "notifications"),
            Route::Settings => ("settings", None, "settings"),
        };
        self.active_play_page_name = Some(page_name.to_string());
        self.active_play_page_urn = page_urn;
        self.active_play_source = Some(source.to_string());
    }

    /// Flushes a closing EventGateway `pause` event (and `/me/play-history` if >= 1s listened)
    /// for the currently playing track before switching/skipping to another track so SoundCloud's
    /// analytics and recommendation engine receives exact listen duration!
    fn flush_closing_pause_for_current(
        &mut self,
        trigger: &'static str,
        pause_reason: &'static str,
    ) {
        if self.play_session_seq == 0 {
            return;
        }
        let snap = self.audio.snapshot();
        if snap.status != PlaybackStatus::Playing {
            return;
        }
        let Some(prev_track) = self.current_track().cloned() else {
            return;
        };
        if self.play_history_reported_seq != self.play_session_seq && snap.position_secs >= 1.0 {
            self.play_history_reported_seq = self.play_session_seq;
            self.record_track_played_official(prev_track.clone());
        }
        if self.play_started_reported_seq == self.play_session_seq {
            self.play_started_reported_seq = 0;
            self.spawn_report_playback_event(
                prev_track,
                "pause",
                (snap.position_secs * 1000.0) as u64,
                trigger,
                Some(pause_reason),
            );
        }
    }

    fn play_queue_index(&mut self, idx: usize) {
        let Some(track) = self.queue.get(idx).cloned() else {
            return;
        };
        // Report exact closing playhead ("skip") for the outgoing track before replacing it
        self.flush_closing_pause_for_current("manual", "skip");

        self.queue_index = Some(idx);
        self.play_session_seq = self.play_session_seq.wrapping_add(1).max(1);
        self.play_queue_source_id = generate_uuid_v4();
        self.last_checkpoint_secs = 0.0;
        self.last_playback_error = None;
        self.audio.play_track(
            track.clone(),
            self.config.audio_quality,
            self.config.prefer_aes_hls_for_go_plus,
        );
        self.sync_discord_rpc(
            true,
            0.0,
            track.effective_duration_ms() as f64 / 1000.0,
        );
        if self.lyrics_open {
            self.ensure_lyrics_loaded_for_current(false);
        }
    }

    fn context_urn_for_current_route(&self) -> Option<String> {
        match &self.route {
            Route::PlaylistDetail(pid) if *pid != 0 => Some(format!("soundcloud:playlists:{pid}")),
            Route::SystemPlaylist(urn) if !urn.trim().is_empty() => Some(urn.clone()),
            Route::Profile(uid, _) if *uid != 0 => Some(format!("soundcloud:users:{uid}")),
            _ => None,
        }
    }

    fn spawn_refresh_play_history(&self) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let (tracks_res, home_res) =
                tokio::join!(client.get_play_history(), client.get_recently_played_home());
            let tracks: Vec<Track> = tracks_res
                .map(|c| c.collection.into_iter().filter_map(|i| i.track).collect())
                .unwrap_or_default();
            let home_recently_played = home_res.unwrap_or_default();
            if !tracks.is_empty() || !home_recently_played.is_empty() {
                let _ = tx.send(AsyncEvent::PlayHistorySynced {
                    tracks,
                    home_recently_played,
                });
                Self::wake(&waker);
            }
        });
    }

    fn record_track_played_official(&mut self, track: Track) {
        // Send official SoundCloud `POST /me/play-history` (`playHistoryAdd`) to SoundCloud's
        // servers, and ONLY update Library/Home history from SoundCloud's real server response
        // (`GET /me/play-history/tracks` + `GET /me/play-history/contexts`) once confirmed.
        let client = self.client.clone();
        let ctx_urn = self.active_context_urn.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();

        self.rt.spawn(async move {
            let history_ok = match client.record_play_history(&track, ctx_urn.as_deref()).await {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!(
                        "Failed to record SoundCloud /me/play-history for track {}: {}",
                        track.id,
                        e
                    );
                    false
                }
            };

            // Re-fetch authoritative server-side play history after SoundCloud confirms HTTP 2xx,
            // allowing SoundCloud's backend ~1s to index the new history entry (with one retry).
            if history_ok && client.is_authenticated() {
                for delay_ms in [1000u64, 2500u64] {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    let (tracks_res, home_res) = tokio::join!(
                        client.get_play_history(),
                        client.get_recently_played_home()
                    );
                    let tracks: Vec<Track> = tracks_res
                        .map(|c| c.collection.into_iter().filter_map(|i| i.track).collect())
                        .unwrap_or_default();
                    let home_recently_played = home_res.unwrap_or_default();
                    let top_matches = tracks.first().map(|t| t.id == track.id).unwrap_or(false);
                    tracing::info!(
                        "Re-fetched SoundCloud server play history after {}ms: {} tracks (top_id={:?}, expected={})",
                        delay_ms,
                        tracks.len(),
                        tracks.first().map(|t| t.id),
                        track.id
                    );
                    if !tracks.is_empty() || !home_recently_played.is_empty() {
                        let _ = tx.send(AsyncEvent::PlayHistorySynced {
                            tracks,
                            home_recently_played,
                        });
                        Self::wake(&waker);
                    }
                    if top_matches {
                        break;
                    }
                }
            }
        });
    }

    fn spawn_report_playback_event(
        &self,
        track: Track,
        action: &'static str,
        playhead_ms: u64,
        trigger: &'static str,
        pause_reason: Option<&'static str>,
    ) {
        let eff_track = self.audio.resolved_track(track.id).unwrap_or(track);
        let client = self.client.clone();
        let my_user_id = self.me.as_ref().map(|u| u.id);
        let event_ctx = AudioEventContext {
            context_urn: self.active_context_urn.clone(),
            playlist_position: self.queue_index,
            queue_id: Some(self.play_queue_id.clone()),
            queue_source_id: Some(self.play_queue_source_id.clone()),
            page_name: self.active_play_page_name.clone(),
            page_urn: self.active_play_page_urn.clone(),
            source: self.active_play_source.clone(),
        };
        self.rt.spawn(async move {
            if let Err(e) = client
                .report_playback_event(
                    &eff_track,
                    my_user_id,
                    action,
                    playhead_ms,
                    &event_ctx,
                    trigger,
                    pause_reason,
                )
                .await
            {
                tracing::warn!(
                    "Failed to send SoundCloud EventGateway {} event for track {}: {}",
                    action,
                    eff_track.id,
                    e
                );
            }
            if action == "play" && playhead_ms < 2000 {
                let _ = client
                    .report_audio_performance(&eff_track, my_user_id, 240)
                    .await;
            }
        });
    }

    fn advance_track(&mut self, manual_skip: bool) {
        if self.queue.is_empty() {
            return;
        }
        let cur = self.queue_index.unwrap_or(0);

        if !manual_skip
            && self.repeat == RepeatMode::One
            && self
                .queue
                .get(cur)
                .map(|t| !self.unavailable_tracks.contains_key(&t.id))
                .unwrap_or(false)
        {
            self.play_queue_index(cur);
            return;
        }

        if self.shuffle && self.queue.len() > 1 {
            let candidates: Vec<usize> = (0..self.queue.len())
                .filter(|&i| i != cur && !self.unavailable_tracks.contains_key(&self.queue[i].id))
                .collect();
            if !candidates.is_empty() {
                let pick = candidates[rand::rng().random_range(0..candidates.len())];
                self.play_queue_index(pick);
                return;
            }
        }

        if let Some(next_idx) = find_next_playable_index(
            &self.queue,
            cur,
            self.repeat == RepeatMode::All,
            &self.unavailable_tracks,
        ) {
            self.play_queue_index(next_idx);
            return;
        }

        if self.config.autoplay_related {
            if let Some(last_track) = self.queue.get(cur) {
                let tid = last_track.id;
                let client = self.client.clone();
                let tx = self.tx.clone();
                let waker = self.waker.clone();
                self.rt.spawn(async move {
                    if let Ok(rel) = client.get_related_tracks(tid, 12).await {
                        let _ = tx.send(AsyncEvent::AutoplayTracksLoaded(rel.collection));
                        Self::wake(&waker);
                    }
                });
                return;
            }
        }

        // Every remaining track in the queue is unavailable and autoplay is off — stop cleanly.
        self.audio.stop();
    }

    fn sync_discord_rpc(&mut self, is_playing: bool, pos_secs: f64, dur_secs: f64) {
        if let Some(track) = self.current_track().cloned() {
            self.last_discord_track_id = Some(track.id);
            self.last_discord_playing = is_playing;
            self.discord.set_track(track, is_playing, pos_secs, dur_secs);
        } else {
            self.last_discord_track_id = None;
            self.last_discord_playing = false;
            self.discord.clear();
        }
    }

    fn sync_broadcast_state(&mut self, snap: &crate::audio::AudioSnapshot, force: bool) {
        if !self.config.local_broadcast.enabled {
            return;
        }
        let status_label = match snap.status {
            PlaybackStatus::Idle => "idle",
            PlaybackStatus::Loading => "loading",
            PlaybackStatus::Playing => "playing",
            PlaybackStatus::Paused => "paused",
            PlaybackStatus::Unavailable { .. } => "unavailable",
            PlaybackStatus::Error(_) => "error",
        };
        let cur_track = self.current_track().cloned();
        let cur_id = cur_track.as_ref().map(|t| t.id);
        let pos_half_sec = (snap.position_secs * 2.0).floor().max(0.0) as u64;
        let sig = (cur_id, status_label, self.config.muted, pos_half_sec);
        let due = self.last_broadcast_sync.elapsed() >= Duration::from_millis(500);
        if !force && sig == self.last_broadcast_sig && !due {
            return;
        }
        self.last_broadcast_sig = sig;
        self.last_broadcast_sync = Instant::now();
        self.broadcast.update_state(&BroadcastStateInput {
            status_label,
            is_playing: snap.status == PlaybackStatus::Playing,
            position_secs: snap.position_secs,
            duration_secs: snap.duration_secs,
            volume: self.config.volume,
            muted: self.config.muted,
            audio_level: snap.audio_level,
            bass_level: snap.bass_level,
            beat_pulse: snap.beat_pulse,
            track: cur_track,
        });
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &Context, actions: &mut Vec<AppAction>) {
        // Silent Alt+Left back navigation (visual Back button removed from navbar)
        if ctx.input.modifiers.alt && !ctx.input.modifiers.ctrl && !ctx.input.modifiers.command {
            if ctx.input.key_once(Key::Left) {
                actions.push(AppAction::NavigateBack);
            }
            return;
        }
        // Ignore shortcuts if modifiers like Ctrl/Alt/Command are pressed
        if ctx.input.modifiers.ctrl || ctx.input.modifiers.alt || ctx.input.modifiers.command {
            return;
        }

        if ctx.input.key_once(Key::Escape) {
            if self.theater_settings_open {
                actions.push(AppAction::CloseTheaterSettings);
                return;
            } else if self.lyrics_hide_ui {
                actions.push(AppAction::ToggleLyricsHideUi);
                return;
            } else if ctx.is_window_fullscreen() {
                actions.push(AppAction::ToggleFullscreen);
                return;
            } else if self.lyrics_open {
                actions.push(AppAction::CloseLyricsMode);
                return;
            }
        }
        if self.lyrics_open && (ctx.input.key_once(Key::Char('h')) || ctx.input.key_once(Key::Char('р'))) {
            actions.push(AppAction::ToggleLyricsHideUi);
            return;
        }
        if self.lyrics_open && (ctx.input.key_once(Key::Char('f')) || ctx.input.key_once(Key::Char('а'))) {
            actions.push(AppAction::ToggleFullscreen);
            return;
        }
        if ctx.input.key_once(Key::Space) {
            actions.push(AppAction::TogglePlayPause);
        }
        if ctx.input.key_once(Key::Right) {
            if ctx.input.modifiers.shift {
                actions.push(AppAction::NextTrack);
            } else {
                let pos = self.audio.snapshot().position_secs;
                actions.push(AppAction::Seek(pos + 5.0));
            }
        }
        if ctx.input.key_once(Key::Left) {
            if ctx.input.modifiers.shift {
                actions.push(AppAction::PrevTrack);
            } else {
                let pos = self.audio.snapshot().position_secs;
                actions.push(AppAction::Seek((pos - 5.0).max(0.0)));
            }
        }
        if ctx.input.key_once(Key::Up) {
            actions.push(AppAction::SetVolume((self.config.volume + 0.05).min(1.0)));
        }
        if ctx.input.key_once(Key::Down) {
            actions.push(AppAction::SetVolume((self.config.volume - 0.05).max(0.0)));
        }
        if ctx.input.key_once(Key::Char('m')) || ctx.input.key_once(Key::Char('ь')) {
            actions.push(AppAction::ToggleMute);
        }
        if ctx.input.key_once(Key::Char('s')) || ctx.input.key_once(Key::Char('ы')) {
            actions.push(AppAction::ToggleShuffle);
        }
        if ctx.input.key_once(Key::Char('r')) || ctx.input.key_once(Key::Char('к')) {
            actions.push(AppAction::CycleRepeat);
        }
        if ctx.input.key_once(Key::Char('l')) || ctx.input.key_once(Key::Char('д')) {
            if let Some(tr) = self.current_track().cloned() {
                actions.push(AppAction::ToggleLikeTrack(tr));
            }
        }
        if ctx.input.key_once(Key::Char('/')) {
            self.focus_search_requested = true;
        }
    }

    // =========================================================================
    // Async Task Spawners
    // =========================================================================

    fn spawn_refresh_client_id(&self) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let res = client.refresh_client_id().await.map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::ClientIdReady(res));
            Self::wake(&waker);
        });
    }

    fn spawn_load_me(&self) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let res = client.get_me().await.map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::MeLoaded(res));
            Self::wake(&waker);
        });
    }

    fn spawn_load_social_ids(&self, uid: u64) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let (likes, reposts, following) = tokio::join!(
                client.get_my_like_ids(uid),
                client.get_my_repost_ids(uid),
                client.get_my_following_ids(),
            );
            let _ = tx.send(AsyncEvent::SocialIdsLoaded {
                likes: likes.unwrap_or_default(),
                reposts: reposts.unwrap_or_default(),
                following: following.unwrap_or_default(),
            });
            Self::wake(&waker);
        });
    }

    fn spawn_fetch_vless_sub(&mut self, url: String) {
        self.vpn_fetching_sub = true;
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let res = fetch_vless_subscription(&url)
                .await
                .map(|info| (url, info))
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::VlessSubFetched(res));
            Self::wake(&waker);
        });
    }

    fn spawn_connect_vpn(&self) {
        if self.config.vpn.nodes.is_empty() {
            return;
        }
        let idx = self
            .config
            .vpn
            .selected_index
            .min(self.config.vpn.nodes.len() - 1);
        let node = self.config.vpn.nodes[idx].clone();
        let vpn = self.vpn.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let res = tokio::task::spawn_blocking(move || vpn.connect(&node))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = tx.send(AsyncEvent::VpnConnected(res));
            Self::wake(&waker);
        });
    }

    fn spawn_load_home(&mut self) {
        self.home.loading = true;
        self.home.error = None;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        let is_auth = client.is_authenticated();
        self.rt.spawn(async move {
            let (mixed_res, recently_played, suggested) = tokio::join!(
                client.get_mixed_selections(),
                async {
                    if is_auth {
                        client
                            .get_recently_played_home()
                            .await
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    }
                },
                async {
                    if is_auth {
                        client
                            .get_suggested_users()
                            .await
                            .map(|r| r.collection)
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    }
                },
            );
            let (mixed, err) = match mixed_res {
                Ok(r) => (r.collection, None),
                Err(e) => (Vec::new(), Some(e.to_string())),
            };
            let _ = tx.send(AsyncEvent::HomeLoaded {
                recently_played,
                mixed,
                suggested,
                error: err,
            });
            Self::wake(&waker);
        });
    }

    fn spawn_load_feed(&mut self, next_href: Option<String>) {
        self.feed.loading = true;
        let append = next_href.is_some();
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            match client.get_feed(next_href.as_deref()).await {
                Ok(resp) => {
                    let _ = tx.send(AsyncEvent::FeedLoaded {
                        append,
                        items: resp.collection,
                        next_href: resp.next_href,
                        error: None,
                    });
                }
                Err(e) => {
                    let _ = tx.send(AsyncEvent::FeedLoaded {
                        append,
                        items: Vec::new(),
                        next_href: None,
                        error: Some(e.to_string()),
                    });
                }
            }
            Self::wake(&waker);
        });
    }

    fn spawn_load_library(&mut self, uid: u64) {
        self.library.loading = true;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let (likes_r, liked_and_owned_r, stations_r, follow_r, hist_r) = tokio::join!(
                client.get_user_likes(uid, None),
                client.get_user_playlists_liked_and_owned(uid),
                client.get_my_stations(),
                client.get_user_followings(uid, None),
                client.get_play_history(),
            );
            let likes = likes_r
                .map(|c| c.collection.into_iter().filter_map(|i| i.track).collect())
                .unwrap_or_default();
            let all_pls: Vec<Playlist> = liked_and_owned_r
                .map(|c| c.collection.into_iter().filter_map(|i| i.playlist).collect())
                .unwrap_or_default();
            let stations = stations_r.map(|c| c.collection).unwrap_or_default();
            let following = follow_r.map(|c| c.collection).unwrap_or_default();
            let history = hist_r
                .map(|c| c.collection.into_iter().filter_map(|i| i.track).collect())
                .unwrap_or_default();
            let _ = tx.send(AsyncEvent::LibraryLoaded {
                likes,
                playlists: all_pls,
                liked_playlists: Vec::new(),
                stations,
                following,
                history,
                error: None,
            });
            Self::wake(&waker);
        });
    }

    fn spawn_search(&mut self, append: bool) {
        self.search.loading = true;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        let query = self.search.query.clone();
        let cat = self.search.category;
        let tf = self.search.time_filter;
        let df = self.search.duration_filter;
        let next = if append {
            self.search.next_href.clone()
        } else {
            None
        };
        self.rt.spawn(async move {
            match client.search(cat, &query, tf, df, next.as_deref()).await {
                Ok((items, next_href)) => {
                    let _ = tx.send(AsyncEvent::SearchLoaded {
                        append,
                        items,
                        next_href,
                        error: None,
                    });
                }
                Err(e) => {
                    let _ = tx.send(AsyncEvent::SearchLoaded {
                        append,
                        items: Vec::new(),
                        next_href: None,
                        error: Some(e.to_string()),
                    });
                }
            }
            Self::wake(&waker);
        });
    }

    fn spawn_load_track_detail(&self, track_id: u64) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let (tr_r, cmts_r, rel_r, pl_r, alb_r) = tokio::join!(
                client.get_track(track_id),
                client.get_track_comments(track_id, None),
                client.get_related_tracks(track_id, 12),
                client.get_track_playlists(track_id, 20, None),
                client.get_track_albums(track_id, 10, None),
            );
            let (playlists, playlists_next_href) = match pl_r {
                Ok(c) => (c.collection, c.next_href.filter(|h| !h.trim().is_empty())),
                Err(_) => (Vec::new(), None),
            };
            let (albums, albums_next_href) = match alb_r {
                Ok(c) => (c.collection, c.next_href.filter(|h| !h.trim().is_empty())),
                Err(_) => (Vec::new(), None),
            };
            let _ = tx.send(AsyncEvent::TrackDetailLoaded {
                track_id,
                track: tr_r.ok(),
                comments: cmts_r.map(|c| c.collection).unwrap_or_default(),
                related: rel_r.map(|c| c.collection).unwrap_or_default(),
                playlists,
                playlists_next_href,
                albums,
                albums_next_href,
            });
            Self::wake(&waker);
        });
    }

    fn spawn_load_profile_user(&self, user_id: u64) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let user = client.get_user(user_id).await.ok();
            let _ = tx.send(AsyncEvent::ProfileUserLoaded { user_id, user });
            Self::wake(&waker);
        });
    }

    fn spawn_load_profile_tab(&self, user_id: u64, tab: ProfileTab) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let mut all_items = Vec::new();
            let mut tracks = Vec::new();
            let mut playlists = Vec::new();
            let mut reposts = Vec::new();
            let mut liked_tracks = Vec::new();
            let mut followings = Vec::new();

            match tab {
                ProfileTab::All => {
                    all_items = client
                        .get_user_all_stream(user_id, None)
                        .await
                        .map(|c| c.collection)
                        .unwrap_or_default();
                }
                ProfileTab::Popular => {
                    tracks = client
                        .get_user_tracks(user_id, true, None)
                        .await
                        .map(|c| c.collection)
                        .unwrap_or_default();
                }
                ProfileTab::Tracks => {
                    tracks = client
                        .get_user_tracks(user_id, false, None)
                        .await
                        .map(|c| c.collection)
                        .unwrap_or_default();
                }
                ProfileTab::Albums => {
                    playlists = client
                        .get_user_playlists(user_id, true, None)
                        .await
                        .map(|c| c.collection)
                        .unwrap_or_default();
                }
                ProfileTab::Playlists => {
                    playlists = client
                        .get_user_playlists(user_id, false, None)
                        .await
                        .map(|c| c.collection)
                        .unwrap_or_default();
                }
                ProfileTab::Reposts => {
                    reposts = client
                        .get_user_reposts(user_id, None)
                        .await
                        .map(|c| c.collection)
                        .unwrap_or_default();
                }
                ProfileTab::Likes => {
                    liked_tracks = client
                        .get_user_likes(user_id, None)
                        .await
                        .map(|c| c.collection.into_iter().filter_map(|i| i.track).collect())
                        .unwrap_or_default();
                }
                ProfileTab::Following => {
                    followings = client
                        .get_user_followings(user_id, None)
                        .await
                        .map(|c| c.collection)
                        .unwrap_or_default();
                }
            }

            let _ = tx.send(AsyncEvent::ProfileTabLoaded {
                user_id,
                tab,
                all_items,
                tracks,
                playlists,
                reposts,
                liked_tracks,
                followings,
            });
            Self::wake(&waker);
        });
    }

    fn spawn_load_profile_sidebar(&self, user_id: u64) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let (likes_r, follow_r, web_r, comments_r) = tokio::join!(
                client.get_user_likes(user_id, None),
                client.get_user_followings(user_id, None),
                client.get_user_web_profiles(user_id),
                client.get_user_comments(user_id),
            );
            let likes: Vec<Track> = likes_r
                .map(|c| c.collection.into_iter().filter_map(|i| i.track).collect())
                .unwrap_or_default();
            let followings: Vec<User> = follow_r.map(|c| c.collection).unwrap_or_default();
            let web_profiles: Vec<WebProfile> = web_r.unwrap_or_default();
            let comments: Vec<Comment> = comments_r.map(|c| c.collection).unwrap_or_default();
            let _ = tx.send(AsyncEvent::ProfileSidebarLoaded {
                user_id,
                likes,
                followings,
                web_profiles,
                comments,
            });
            Self::wake(&waker);
        });
    }

    fn spawn_load_playlist(&self, playlist_id: u64) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let result = client
                .get_playlist(playlist_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::PlaylistLoaded {
                playlist_id,
                urn: None,
                result,
            });
            Self::wake(&waker);
        });
    }

    fn spawn_load_system_playlist(&self, urn: String) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let result = client
                .get_system_playlist(&urn)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::PlaylistLoaded {
                playlist_id: 0,
                urn: Some(urn),
                result,
            });
            Self::wake(&waker);
        });
    }

    fn spawn_play_playlist_now_id(&self, playlist_key: String, playlist_id: u64) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let result = client
                .get_playlist(playlist_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::PlayPlaylistNowLoaded {
                playlist_key,
                result,
            });
            Self::wake(&waker);
        });
    }

    fn spawn_play_playlist_now_system(&self, playlist_key: String, urn: String) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let result = client
                .get_system_playlist(&urn)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::PlayPlaylistNowLoaded {
                playlist_key,
                result,
            });
            Self::wake(&waker);
        });
    }

    fn spawn_load_notifications(&mut self) {
        self.notifications_loading = true;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let res = client
                .get_notifications()
                .await
                .map(|c| c.collection)
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::NotificationsLoaded(res));
            Self::wake(&waker);
        });
    }
}

impl Drop for SoundCloudApp {
    fn drop(&mut self) {
        self.flush_closing_pause_for_current("manual", "pause");
        self.audio.stop();
        if let Some(auth) = self.in_app_auth.take() {
            auth.cancel();
        }
        self.discord.shutdown();
        self.vpn.disconnect();
    }
}

fn playlist_context_urn(pl: &Playlist) -> Option<String> {
    if let Some(urn) = pl.effective_urn() {
        Some(urn.to_string())
    } else if pl.id != 0 {
        Some(format!("soundcloud:playlists:{}", pl.id))
    } else {
        None
    }
}

fn find_next_playable_index(
    queue: &[Track],
    current: usize,
    wrap_all: bool,
    unavailable: &HashMap<u64, String>,
) -> Option<usize> {
    if queue.is_empty() {
        return None;
    }
    for idx in (current + 1)..queue.len() {
        if !unavailable.contains_key(&queue[idx].id) {
            return Some(idx);
        }
    }
    if wrap_all {
        for idx in 0..current.min(queue.len()) {
            if !unavailable.contains_key(&queue[idx].id) {
                return Some(idx);
            }
        }
    }
    None
}

fn is_subtab_switch(from: &Route, to: &Route) -> bool {
    match (from, to) {
        (Route::Profile(u1, _), Route::Profile(u2, _)) => u1 == u2,
        (Route::Library(_), Route::Library(_)) => true,
        _ => false,
    }
}

fn route_scroll_id(route: &Route) -> &'static str {
    match route {
        Route::Home => "scroll_home",
        Route::Feed => "scroll_feed",
        Route::Library(_) => "scroll_library",
        Route::Search => "scroll_search",
        Route::TrackDetail(_) => "scroll_track_detail",
        Route::Profile(_, _) => "scroll_profile",
        Route::PlaylistDetail(_) | Route::SystemPlaylist(_) => "scroll_playlist",
        Route::Notifications => "scroll_notifications",
        Route::Settings => "scroll_settings",
    }
}

impl rust_glass::App for SoundCloudApp {
    fn setup(&mut self, ctx: &mut Context) {
        let waker = ctx.waker();
        self.waker = waker.clone();
        *self.broadcast_waker.write() = waker.clone();
        self.images.set_waker(waker);
        self.assets.preload_core(ctx);
        apply_glass_theme(ctx, self.config.theme, self.config.smooth_animations);
        self.bootstrap();
    }

    fn images_lost(&mut self, ctx: &mut Context) {
        self.assets.on_images_lost(ctx);
        self.images.on_images_lost();
    }

    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        // 1. Sync theme & animation preferences immediately when toggled in Settings
        if self.applied_theme != self.config.theme
            || self.applied_smooth_animations != self.config.smooth_animations
        {
            self.applied_theme = self.config.theme;
            self.applied_smooth_animations = self.config.smooth_animations;
            apply_glass_theme(ctx, self.config.theme, self.config.smooth_animations);
        }

        // 2. Poll async API results, in-app sign-in dialog, & GPU image uploads
        self.poll_async_events(ctx);
        self.poll_in_app_auth(ctx);
        self.images.poll_uploads(ctx);

        // 3. Poll audio playback state
        let snap = self.audio.snapshot();

        // 1. Official EventGateway `play` event the moment playback actually starts (`AudioEventGenerator`)
        if snap.status == PlaybackStatus::Playing
            && self.play_session_seq != 0
            && self.play_started_reported_seq != self.play_session_seq
        {
            self.play_started_reported_seq = self.play_session_seq;
            self.last_checkpoint_secs = snap.position_secs;
            if let Some(track) = self.current_track().cloned() {
                self.spawn_report_playback_event(
                    track,
                    "play",
                    (snap.position_secs * 1000.0) as u64,
                    "manual",
                    None,
                );
            }
        }

        // 2. Official SoundCloud `POST /me/play-history` once actively played >= 1s
        // (matching soundcloud.com `waitForPlayThreshold` = 1000ms), strictly once per session.
        if snap.status == PlaybackStatus::Playing
            && self.play_session_seq != 0
            && self.play_history_reported_seq != self.play_session_seq
        {
            let threshold_secs = if snap.duration_secs > 0.2 && snap.duration_secs < 2.0 {
                (snap.duration_secs * 0.5).max(0.2)
            } else {
                1.0
            };
            if snap.position_secs >= threshold_secs {
                self.play_history_reported_seq = self.play_session_seq;
                if let Some(track) = self.current_track().cloned() {
                    self.record_track_played_official(track);
                }
            }
        }

        // 3. Official EventGateway `checkpoint` every 30s while playing (`audioCheckpointInterval: 30000`)
        if snap.status == PlaybackStatus::Playing
            && self.play_session_seq != 0
            && self.play_started_reported_seq == self.play_session_seq
            && snap.position_secs - self.last_checkpoint_secs >= 30.0
        {
            self.last_checkpoint_secs = snap.position_secs;
            if let Some(track) = self.current_track().cloned() {
                self.spawn_report_playback_event(
                    track,
                    "checkpoint",
                    (snap.position_secs * 1000.0) as u64,
                    "auto",
                    None,
                );
            }
        }

        if snap.track_finished {
            if let Some(track) = self.current_track().cloned() {
                if self.play_session_seq != 0
                    && self.play_history_reported_seq != self.play_session_seq
                {
                    self.play_history_reported_seq = self.play_session_seq;
                    self.record_track_played_official(track.clone());
                }
                // Clear session flag first so `advance_track` -> `play_queue_index` NEVER emits a duplicate pause!
                self.play_started_reported_seq = 0;
                // Official `AudioEventGenerator` emits `pause` with `pause_reason: "track_finished"`
                // (or `"end_of_content"` if this was the last track and autoplay is off).
                let has_more = self.repeat != RepeatMode::Off
                    || self.config.autoplay_related
                    || self
                        .queue_index
                        .map(|i| i + 1 < self.queue.len())
                        .unwrap_or(false);
                self.spawn_report_playback_event(
                    track,
                    "pause",
                    (snap.duration_secs * 1000.0) as u64,
                    "auto",
                    Some(if has_more {
                        "track_finished"
                    } else {
                        "end_of_content"
                    }),
                );
            }
            self.advance_track(false);
        }

        // Apply deferred waveform click-to-seek once track starts playing
        if let Some((tid, frac)) = self.pending_seek_fraction {
            if self.current_track().map(|t| t.id) == Some(tid)
                && snap.status == PlaybackStatus::Playing
                && snap.duration_secs > 1.0
            {
                self.pending_seek_fraction = None;
                self.audio.seek(frac * snap.duration_secs);
            }
        }

        // Handle DRM-protected / unavailable streams silently (no popup) by auto-skipping to next track,
        // and surface only real transient playback errors cleanly.
        match snap.status {
            PlaybackStatus::Unavailable {
                ref reason,
                permalink_url: _,
            } => {
                if let Some(track) = self.current_track().cloned() {
                    self.unavailable_tracks.insert(track.id, reason.clone());
                    let key = format!("unav:{}:{}", track.id, reason);
                    if self.last_playback_error.as_deref() != Some(key.as_str()) {
                        self.last_playback_error = Some(key);
                        tracing::info!(
                            "Auto-skipping DRM/unavailable track {} ({})",
                            track.id,
                            track.title
                        );
                        self.advance_track(true);
                    }
                }
            }
            PlaybackStatus::Error(ref err_msg) => {
                if self.last_playback_error.as_deref() != Some(err_msg.as_str()) {
                    self.last_playback_error = Some(err_msg.clone());
                    self.push_toast(ctx, err_msg.clone(), true);
                }
            }
            _ => {}
        }

        // Keep Discord Rich Presence synced on status transitions
        let cur_id = self.current_track().map(|t| t.id);
        let is_playing = snap.status == PlaybackStatus::Playing;
        if cur_id != self.last_discord_track_id || is_playing != self.last_discord_playing {
            if snap.status != PlaybackStatus::Loading {
                self.sync_discord_rpc(is_playing, snap.position_secs, snap.duration_secs);
            }
        }
        self.sync_broadcast_state(&snap, false);

        let pal = SoundCloudPalette::for_mode(self.config.theme);
        let i18n = I18n::new(self.config.language);
        let cur_track_clone = self.current_track().cloned();
        let cur_tid = cur_track_clone.as_ref().map(|t| t.id);
        let cur_liked = cur_tid
            .map(|id| self.liked_tracks.contains(&id))
            .unwrap_or(false);

        // 4. Paint living beat-reactive ambient cover-art backdrop on OLED canvas
        let active_palette = cur_track_clone.as_ref().and_then(|t| {
            t.artwork_500()
                .and_then(|u| self.images.palette_colors(&u))
                .or_else(|| {
                    t.artwork_200().and_then(|u| {
                        self.images.get_or_load(&u);
                        self.images.palette_colors(&u)
                    })
                })
        });
        paint_ambient_backdrop(
            ctx,
            &pal,
            active_palette,
            self.config.reactive_background,
            is_playing,
            snap.bass_level,
            snap.beat_pulse,
        );

        let mut actions: Vec<AppAction> = Vec::new();
        while let Ok(cmd) = self.broadcast_ctrl_rx.try_recv() {
            match cmd {
                BroadcastControlCommand::Play => {
                    if snap.status == PlaybackStatus::Paused {
                        actions.push(AppAction::TogglePlayPause);
                    }
                }
                BroadcastControlCommand::Pause => {
                    if snap.status == PlaybackStatus::Playing {
                        actions.push(AppAction::TogglePlayPause);
                    }
                }
                BroadcastControlCommand::Toggle => actions.push(AppAction::TogglePlayPause),
                BroadcastControlCommand::Next => actions.push(AppAction::NextTrack),
                BroadcastControlCommand::Prev => actions.push(AppAction::PrevTrack),
            }
        }
        let mut any_text_focused = false;

        // 5. Main Scrollable Content Region with smooth view cross-fade + 12px slide-up transition!
        //    (Sub-tab switches in Profile & Library keep the full page stationary and only fade inner body.)
        let lyrics_target = if self.lyrics_open { 1.0 } else { 0.0 };
        let zen_active = self.lyrics_open && self.lyrics_hide_ui;
        let chrome_target = if zen_active { 0.0 } else { 1.0 };

        // In Zen Hide-UI mode, slide the bottom player bar smoothly UP from the bottom edge
        // whenever the user moves the pointer near the bottom (or opens the queue drawer / holds slider)!
        let cur_bar_vis = self.player_bar_reveal_spring.value;
        let bottom_hot_h = if cur_bar_vis > 0.35 {
            PLAYER_BAR_HEIGHT + PLAYER_BAR_BOTTOM_MARGIN + 34.0
        } else {
            64.0
        };
        let pointer_at_bottom = ctx
            .input
            .pointer
            .map(|pos| pos.y >= ctx.screen.max.y - bottom_hot_h)
            .unwrap_or(false);
        let player_bar_target = if !zen_active
            || pointer_at_bottom
            || self.queue_drawer_open
            || self.theater_settings_open
            || (cur_bar_vis > 0.35 && ctx.input.down)
        {
            1.0
        } else {
            0.0
        };

        if self.config.smooth_animations {
            if self
                .lyrics_spring
                .step(lyrics_target, ctx.tuning(Tuning::new(0.32, 0.90)), ctx.dt)
            {
                ctx.request_repaint();
            }
            if self.lyrics_chrome_spring.step(
                chrome_target,
                ctx.tuning(Tuning::new(0.28, 0.92)),
                ctx.dt,
            ) {
                ctx.request_repaint();
            }
            if self.player_bar_reveal_spring.step(
                player_bar_target,
                ctx.tuning(Tuning::new(0.30, 0.90)),
                ctx.dt,
            ) {
                ctx.request_repaint();
            }
        } else {
            self.lyrics_spring = Spring::new(lyrics_target);
            self.lyrics_chrome_spring = Spring::new(chrome_target);
            self.player_bar_reveal_spring = Spring::new(player_bar_target);
        }
        let lyrics_presence = self.lyrics_spring.value.clamp(0.0, 1.0);
        let chrome_visibility = self.lyrics_chrome_spring.value.clamp(0.0, 1.0);
        let player_bar_visibility = self.player_bar_reveal_spring.value.clamp(0.0, 1.0);

        if self.route_spring.step(1.0, ctx.tuning(Tuning::new(0.24, 0.92)), ctx.dt) {
            ctx.request_repaint();
        }
        if self.subtab_spring.step(1.0, ctx.tuning(Tuning::new(0.16, 1.0)), ctx.dt) {
            ctx.request_repaint();
        }
        let route_t = if self.config.smooth_animations {
            self.route_spring.value.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let subtab_opacity = if self.config.smooth_animations {
            (0.20 + 0.80 * self.subtab_spring.value.clamp(0.0, 1.0)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let slide_y = (1.0 - route_t) * 12.0;

        let content_top = NAVBAR_TOP_MARGIN + 8.0;
        let content_bottom = (ctx.screen.max.y - PLAYER_BAR_BOTTOM_MARGIN - 8.0)
            .max(content_top + 120.0);
        let content_rect = Rect {
            min: vec2(ctx.screen.min.x, content_top),
            max: vec2(ctx.screen.max.x, content_bottom),
        };
        let scroll_top_inset =
            (NAVBAR_TOP_MARGIN + NAVBAR_HEIGHT + 16.0 - content_top).max(0.0) + slide_y;
        let scroll_bottom_inset = (PLAYER_BAR_HEIGHT + PLAYER_BAR_BOTTOM_MARGIN + 22.0
            - (ctx.screen.max.y - content_bottom))
            .max(0.0);
        let scroll_id = route_scroll_id(&self.route);
        let is_auth = self.client.is_authenticated();
        let my_user_id = self.me.as_ref().map(|u| u.id);

        if lyrics_presence < 0.995 {
        region(ctx, "sc_main_region", content_rect, |ui| {
            ui.opacity = route_t;
            ScrollArea::new()
                .id(scroll_id)
                .insets(scroll_top_inset, scroll_bottom_inset)
                .fade(22.0, 22.0)
                .show(ui, |ui| {
                    ui.padded(vec2(24.0, 0.0), |ui| {
                        ui.with_max_width(1220.0, |ui| match self.route.clone() {
                            Route::Home => {
                                let mut shared = SharedUiContext {
                                    pal: &pal,
                                    i18n,
                                    assets: &mut self.assets,
                                    images: &mut self.images,
                                    waveforms: &self.waveforms,
                                    liked_tracks: &self.liked_tracks,
                                    reposted_tracks: &self.reposted_tracks,
                                    following_users: &self.following_users,
                                    unavailable_tracks: &self.unavailable_tracks,
                                    current_track_id: cur_tid,
                                    active_playlist_key: self.active_playlist_key.as_deref(),
                                    loading_playlist_key: self.loading_playlist_key.as_deref(),
                                    playback_status: &snap.status,
                                    position_secs: snap.position_secs,
                                    duration_secs: snap.duration_secs,
                                    audio_level: snap.audio_level,
                                    waveform_style: self.config.waveform_style,
                                    is_authenticated: is_auth,
                                    current_user_id: my_user_id,
                                    any_text_focused: &mut any_text_focused,
                                };
                                show_home_view(
                                    ui,
                                    &self.home,
                                    &self.library.history,
                                    &self.library.likes,
                                    &mut shared,
                                    &mut actions,
                                );
                            }
                            Route::Feed => {
                                let mut shared = SharedUiContext {
                                    pal: &pal,
                                    i18n,
                                    assets: &mut self.assets,
                                    images: &mut self.images,
                                    waveforms: &self.waveforms,
                                    liked_tracks: &self.liked_tracks,
                                    reposted_tracks: &self.reposted_tracks,
                                    following_users: &self.following_users,
                                    unavailable_tracks: &self.unavailable_tracks,
                                    current_track_id: cur_tid,
                                    active_playlist_key: self.active_playlist_key.as_deref(),
                                    loading_playlist_key: self.loading_playlist_key.as_deref(),
                                    playback_status: &snap.status,
                                    position_secs: snap.position_secs,
                                    duration_secs: snap.duration_secs,
                                    audio_level: snap.audio_level,
                                    waveform_style: self.config.waveform_style,
                                    is_authenticated: is_auth,
                                    current_user_id: my_user_id,
                                    any_text_focused: &mut any_text_focused,
                                };
                                show_feed_view(
                                    ui,
                                    &self.feed,
                                    &mut self.config.include_reposts_in_feed,
                                    &mut shared,
                                    &mut actions,
                                );
                            }
                            Route::Library(tab) => {
                                let mut shared = SharedUiContext {
                                    pal: &pal,
                                    i18n,
                                    assets: &mut self.assets,
                                    images: &mut self.images,
                                    waveforms: &self.waveforms,
                                    liked_tracks: &self.liked_tracks,
                                    reposted_tracks: &self.reposted_tracks,
                                    following_users: &self.following_users,
                                    unavailable_tracks: &self.unavailable_tracks,
                                    current_track_id: cur_tid,
                                    active_playlist_key: self.active_playlist_key.as_deref(),
                                    loading_playlist_key: self.loading_playlist_key.as_deref(),
                                    playback_status: &snap.status,
                                    position_secs: snap.position_secs,
                                    duration_secs: snap.duration_secs,
                                    audio_level: snap.audio_level,
                                    waveform_style: self.config.waveform_style,
                                    is_authenticated: is_auth,
                                    current_user_id: my_user_id,
                                    any_text_focused: &mut any_text_focused,
                                };
                                show_library_view(
                                    ui,
                                    tab,
                                    &mut self.library,
                                    subtab_opacity,
                                    &mut shared,
                                    &mut actions,
                                );
                            }
                            Route::Search => {
                                let mut shared = SharedUiContext {
                                    pal: &pal,
                                    i18n,
                                    assets: &mut self.assets,
                                    images: &mut self.images,
                                    waveforms: &self.waveforms,
                                    liked_tracks: &self.liked_tracks,
                                    reposted_tracks: &self.reposted_tracks,
                                    following_users: &self.following_users,
                                    unavailable_tracks: &self.unavailable_tracks,
                                    current_track_id: cur_tid,
                                    active_playlist_key: self.active_playlist_key.as_deref(),
                                    loading_playlist_key: self.loading_playlist_key.as_deref(),
                                    playback_status: &snap.status,
                                    position_secs: snap.position_secs,
                                    duration_secs: snap.duration_secs,
                                    audio_level: snap.audio_level,
                                    waveform_style: self.config.waveform_style,
                                    is_authenticated: is_auth,
                                    current_user_id: my_user_id,
                                    any_text_focused: &mut any_text_focused,
                                };
                                show_search_view(
                                    ui,
                                    &mut self.search,
                                    &self.config.search_history,
                                    &mut shared,
                                    &mut actions,
                                );
                            }
                            Route::TrackDetail(_) => {
                                let mut shared = SharedUiContext {
                                    pal: &pal,
                                    i18n,
                                    assets: &mut self.assets,
                                    images: &mut self.images,
                                    waveforms: &self.waveforms,
                                    liked_tracks: &self.liked_tracks,
                                    reposted_tracks: &self.reposted_tracks,
                                    following_users: &self.following_users,
                                    unavailable_tracks: &self.unavailable_tracks,
                                    current_track_id: cur_tid,
                                    active_playlist_key: self.active_playlist_key.as_deref(),
                                    loading_playlist_key: self.loading_playlist_key.as_deref(),
                                    playback_status: &snap.status,
                                    position_secs: snap.position_secs,
                                    duration_secs: snap.duration_secs,
                                    audio_level: snap.audio_level,
                                    waveform_style: self.config.waveform_style,
                                    is_authenticated: is_auth,
                                    current_user_id: my_user_id,
                                    any_text_focused: &mut any_text_focused,
                                };
                                show_track_detail_view(
                                    ui,
                                    &mut self.track_detail,
                                    &mut shared,
                                    &mut actions,
                                );
                            }
                            Route::Profile(_, tab) => {
                                let mut shared = SharedUiContext {
                                    pal: &pal,
                                    i18n,
                                    assets: &mut self.assets,
                                    images: &mut self.images,
                                    waveforms: &self.waveforms,
                                    liked_tracks: &self.liked_tracks,
                                    reposted_tracks: &self.reposted_tracks,
                                    following_users: &self.following_users,
                                    unavailable_tracks: &self.unavailable_tracks,
                                    current_track_id: cur_tid,
                                    active_playlist_key: self.active_playlist_key.as_deref(),
                                    loading_playlist_key: self.loading_playlist_key.as_deref(),
                                    playback_status: &snap.status,
                                    position_secs: snap.position_secs,
                                    duration_secs: snap.duration_secs,
                                    audio_level: snap.audio_level,
                                    waveform_style: self.config.waveform_style,
                                    is_authenticated: is_auth,
                                    current_user_id: my_user_id,
                                    any_text_focused: &mut any_text_focused,
                                };
                                show_profile_view(
                                    ui,
                                    tab,
                                    &self.profile,
                                    subtab_opacity,
                                    &mut shared,
                                    &mut actions,
                                );
                            }
                            Route::PlaylistDetail(_) | Route::SystemPlaylist(_) => {
                                let my_id = self.me.as_ref().map(|u| u.id);
                                let mut shared = SharedUiContext {
                                    pal: &pal,
                                    i18n,
                                    assets: &mut self.assets,
                                    images: &mut self.images,
                                    waveforms: &self.waveforms,
                                    liked_tracks: &self.liked_tracks,
                                    reposted_tracks: &self.reposted_tracks,
                                    following_users: &self.following_users,
                                    unavailable_tracks: &self.unavailable_tracks,
                                    current_track_id: cur_tid,
                                    active_playlist_key: self.active_playlist_key.as_deref(),
                                    loading_playlist_key: self.loading_playlist_key.as_deref(),
                                    playback_status: &snap.status,
                                    position_secs: snap.position_secs,
                                    duration_secs: snap.duration_secs,
                                    audio_level: snap.audio_level,
                                    waveform_style: self.config.waveform_style,
                                    is_authenticated: is_auth,
                                    current_user_id: my_user_id,
                                    any_text_focused: &mut any_text_focused,
                                };
                                show_playlist_detail_view(
                                    ui,
                                    &self.playlist_detail,
                                    my_id,
                                    &mut shared,
                                    &mut actions,
                                );
                            }
                            Route::Notifications => {
                                let w = ui.available_width();
                                let hdr_r = ui.allocate(vec2(w, 38.0));
                                ui.row_in_rect("notif_hdr", hdr_r, |ui| {
                                    static_text(
                                        ui,
                                        i18n.t("События", "Activity"),
                                        style_display(),
                                        pal.text_primary,
                                    );
                                    ui.spacer();
                                    if action_button(
                                        ui,
                                        &mut self.assets,
                                        i18n.t("Обновить", "Refresh"),
                                        Some(AppIcon::RefreshCw),
                                        false,
                                        false,
                                        !self.notifications_loading,
                                        &pal,
                                    )
                                    .clicked
                                    {
                                        actions.push(AppAction::RefreshNotifications);
                                    }
                                });
                                ui.space(10.0);
                                hairline_divider(ui, &pal);
                                ui.space(16.0);
                                if self.notifications_loading {
                                    ui.add(Spinner::new().size(24.0));
                                } else if self.notifications.is_empty() {
                                    static_text(
                                        ui,
                                        i18n.t("Событий пока нет", "No activity yet"),
                                        style_body(),
                                        pal.text_muted,
                                    );
                                } else {
                                    for (idx, n) in self.notifications.iter().enumerate() {
                                        let row_r = ui.allocate(vec2(w, 30.0));
                                        ui.row_in_rect(("notif_row", idx), row_r, |ui| {
                                            ui.spacing = 10.0;
                                            let ic_r = ui.allocate(Vec2::splat(15.0));
                                            self.assets.paint_icon(
                                                ui,
                                                ic_r,
                                                AppIcon::Bell,
                                                SC_ORANGE,
                                            );
                                            static_text(ui, &n.kind, style_small_bold(), SC_ORANGE);
                                            if let Some(ref u) = n.user {
                                                if clickable_text(
                                                    ui,
                                                    u.display_name(),
                                                    style_body_bold(),
                                                    pal.text_primary,
                                                    Some(SC_ORANGE_HOVER),
                                                    true,
                                                )
                                                .clicked
                                                {
                                                    actions.push(AppAction::OpenUser(u.clone()));
                                                }
                                            }
                                            if let Some(ref tr) = n.track {
                                                if clickable_text(
                                                    ui,
                                                    &tr.title,
                                                    style_body(),
                                                    pal.text_primary,
                                                    Some(SC_ORANGE),
                                                    true,
                                                )
                                                .clicked
                                                {
                                                    actions.push(AppAction::OpenTrack(tr.clone()));
                                                }
                                            }
                                            ui.spacer();
                                            if let Some(ref created) = n.created_at {
                                                static_text(
                                                    ui,
                                                    &format_relative_time(created, i18n.lang),
                                                    style_small(),
                                                    pal.text_muted,
                                                );
                                            }
                                        });
                                        ui.space(6.0);
                                        hairline_divider(ui, &pal);
                                        ui.space(6.0);
                                    }
                                }
                            }
                            Route::Settings => {
                                let active_cid = self.client.client_id();
                                let rpc_status = self.discord.status();
                                let bc_status = self.broadcast.status();
                                let vpn_status = self.vpn.status();
                                show_settings_view(
                                    ui,
                                    &mut self.settings,
                                    &mut self.config,
                                    self.in_app_auth.is_some(),
                                    self.in_app_auth_status.as_deref(),
                                    &mut self.vpn_sub_input,
                                    self.vpn_fetching_sub,
                                    &vpn_status,
                                    self.me.as_ref(),
                                    &active_cid,
                                    &rpc_status,
                                    &bc_status,
                                    &self.update_state,
                                    &pal,
                                    i18n,
                                    &mut self.assets,
                                    &mut self.images,
                                    &mut any_text_focused,
                                    &mut actions,
                                );
                            }
                        });
                        ui.space(24.0);
                    });
                });
        });
        }

        // 5b. Full-viewport Apple-Music-style Immersive Now Playing / Lyrics Mode
        if lyrics_presence > 0.01 {
            let cur_reposted = cur_tid
                .map(|id| self.reposted_tracks.contains(&id))
                .unwrap_or(false);
            let cur_lyrics = cur_tid.and_then(|id| self.lyrics_cache.get(&id));
            let spectrum = self.audio.spectrum_bands();
            show_lyrics_overlay(
                ctx,
                lyrics_presence,
                chrome_visibility,
                player_bar_visibility,
                cur_track_clone.as_ref(),
                cur_lyrics,
                self.config.theater_show_lyrics,
                self.theater_settings_open,
                snap.position_secs,
                snap.duration_secs,
                snap.leading_silence_secs,
                is_playing,
                snap.bass_level,
                snap.beat_pulse,
                &spectrum,
                self.config.reactive_background,
                active_palette,
                cur_liked,
                cur_reposted,
                &mut self.lyrics_view_state,
                &pal,
                i18n,
                &mut self.assets,
                &mut self.images,
                &mut actions,
            );
        }

        // 6. Floating Top Header Bar (glides smoothly UP off-screen in Zen Hide-UI mode!)
        show_navbar(
            ctx,
            &self.route,
            &mut self.search_input,
            &self.config.search_history,
            &mut self.focus_search_requested,
            chrome_visibility,
            self.me.as_ref(),
            self.in_app_auth.is_some(),
            self.notifications.len(),
            &self.update_state,
            &pal,
            i18n,
            &mut self.assets,
            &mut self.images,
            &mut any_text_focused,
            &mut actions,
        );

        // 7. Floating Bottom Player Bar (glides smoothly up from the bottom on hover in Zen mode!)
        show_player_bar(
            ctx,
            cur_track_clone.as_ref(),
            &snap,
            self.loading_playlist_key.is_some(),
            cur_liked,
            self.shuffle,
            self.repeat,
            self.config.volume,
            self.config.muted,
            self.lyrics_open,
            self.lyrics_hide_ui,
            self.theater_settings_open,
            player_bar_visibility,
            self.queue_drawer_open,
            self.queue.len(),
            &pal,
            i18n,
            &mut self.assets,
            &mut self.images,
            &mut actions,
        );

        // 8. Smoothly Animated Floating Liquid Glass "Next Up" Queue Drawer (called every frame!)
        show_queue_drawer(
            ctx,
            self.queue_drawer_open,
            &self.queue,
            self.queue_index,
            &mut self.config.autoplay_related,
            &pal,
            i18n,
            &mut self.assets,
            &mut self.images,
            &mut actions,
        );

        // 9. Add-to-Playlist Liquid Glass Modal (called every frame for smooth spring close!)
        let mut modal_open = self.add_to_playlist_track.is_some();
        let target_track_opt = self.add_to_playlist_track.clone();
        modal(
            ctx,
            Id::new("sc_add_to_playlist_modal"),
            &mut modal_open,
            400.0,
            |ui| {
                ui.spacing = 10.0;
                let w = ui.available_width();
                let hdr_r = ui.allocate(vec2(w, 28.0));
                ui.row_in_rect("modal_pl_hdr", hdr_r, |ui| {
                    static_text(
                        ui,
                        i18n.t("Добавить в плейлист", "Add to playlist"),
                        style_heading(),
                        pal.text_primary,
                    );
                    ui.spacer();
                    let close_r = ui.allocate_response(Vec2::splat(26.0), Sense::Click);
                    if close_r.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    let cid = self.assets.icon_id(ui.ctx, AppIcon::CLOSE);
                    let mut p = ui.painter();
                    if close_r.hovered {
                        p.fill(close_r.rect, Corner::Capsule, pal.surface_hover);
                    }
                    p.image(
                        Rect::from_center_size(close_r.rect.center(), Vec2::splat(14.0)),
                        0.0,
                        cid,
                        crate::assets::FULL_UV,
                        pal.text_secondary,
                    );
                    if close_r.clicked {
                        self.add_to_playlist_track = None;
                    }
                });

                if let Some(target_track) = target_track_opt {
                    static_text(
                        ui,
                        &target_track.title,
                        style_body_bold().truncate(w),
                        SC_ORANGE,
                    );
                    hairline_divider(ui, &pal);

                    if self.library.playlists.is_empty() {
                        static_text(
                            ui,
                            i18n.t("У вас пока нет плейлистов", "No playlists yet"),
                            style_body(),
                            pal.text_muted,
                        );
                    } else {
                        let list_h = (self.library.playlists.len() as f32 * 38.0).min(220.0);
                        ScrollArea::new()
                            .id("modal_playlists_scroll")
                            .height(list_h)
                            .show(ui, |ui| {
                                ui.spacing = 4.0;
                                let rw = ui.available_width();
                                for pl in &self.library.playlists {
                                    let r = ui.allocate(vec2(rw, 34.0));
                                    ui.row_in_rect(("mpl_row", pl.id), r, |ui| {
                                        static_text(
                                            ui,
                                            &pl.title,
                                            style_body().truncate((rw - 92.0).max(80.0)),
                                            pal.text_primary,
                                        );
                                        ui.spacer();
                                        if clickable_text(
                                            ui,
                                            i18n.t("Добавить", "Add"),
                                            style_body_bold(),
                                            SC_ORANGE,
                                            Some(SC_ORANGE_HOVER),
                                            true,
                                        )
                                        .clicked
                                        {
                                            actions.push(AppAction::AddTrackToPlaylist {
                                                playlist_id: pl.id,
                                                track_id: target_track.id,
                                            });
                                            self.add_to_playlist_track = None;
                                        }
                                    });
                                }
                            });
                    }

                    hairline_divider(ui, &pal);
                    ui.horizontal(|ui| {
                        ui.spacing = 8.0;
                        text_field(
                            ui,
                            &mut self.modal_new_pl_title,
                            i18n.t("Новый плейлист...", "New playlist title..."),
                            (w - 110.0).max(140.0),
                            false,
                            i18n,
                            &mut any_text_focused,
                        );
                        if action_button(
                            ui,
                            &mut self.assets,
                            i18n.t("Создать", "Create"),
                            Some(AppIcon::Plus),
                            true,
                            false,
                            !self.modal_new_pl_title.trim().is_empty(),
                            &pal,
                        )
                        .clicked
                        {
                            let title = self.modal_new_pl_title.trim().to_string();
                            if !title.is_empty() {
                                actions.push(AppAction::CreatePlaylist {
                                    title,
                                    is_public: true,
                                    initial_track: Some(target_track.id),
                                });
                                self.modal_new_pl_title.clear();
                                self.add_to_playlist_track = None;
                            }
                        }
                    });
                }
            },
        );
        if !modal_open {
            self.add_to_playlist_track = None;
        }

        // 9b. Go+ DRM Unavailable Track Friendly Liquid Glass Modal (smooth fade + scale!)
        let mut unav_open = self.unavailable_notice.is_some();
        let unav_payload = self.unavailable_notice.clone();
        modal(
            ctx,
            Id::new("sc_unavailable_track_modal"),
            &mut unav_open,
            440.0,
            |ui| {
                ui.spacing = 12.0;
                let w = ui.available_width();
                let hdr_r = ui.allocate(vec2(w, 28.0));
                ui.row_in_rect("unav_modal_hdr", hdr_r, |ui| {
                    ui.spacing = 8.0;
                    let lr = ui.allocate(Vec2::splat(18.0));
                    self.assets.paint_icon(ui, lr, AppIcon::LOCK, SC_DANGER);
                    static_text(
                        ui,
                        i18n.t("Трек недоступен (DRM)", "Track unavailable (DRM)"),
                        style_heading(),
                        pal.text_primary,
                    );
                    ui.spacer();
                    let close_r = ui.allocate_response(Vec2::splat(26.0), Sense::Click);
                    if close_r.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    let cid = self.assets.icon_id(ui.ctx, AppIcon::CLOSE);
                    let mut p = ui.painter();
                    if close_r.hovered {
                        p.fill(close_r.rect, Corner::Capsule, pal.surface_hover);
                    }
                    p.image(
                        Rect::from_center_size(close_r.rect.center(), Vec2::splat(14.0)),
                        0.0,
                        cid,
                        crate::assets::FULL_UV,
                        pal.text_secondary,
                    );
                    if close_r.clicked {
                        self.unavailable_notice = None;
                    }
                });

                if let Some((ref tr, ref reason)) = unav_payload {
                    static_text(
                        ui,
                        &format!("{} — {}", tr.artist_name(), tr.title),
                        style_body_bold().truncate(w),
                        SC_ORANGE,
                    );
                    hairline_divider(ui, &pal);
                    static_text(
                        ui,
                        reason,
                        style_body().wrap(w),
                        pal.text_secondary,
                    );
                    ui.space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing = 10.0;
                        if let Some(ref link) = tr.permalink_url {
                            if action_button(
                                ui,
                                &mut self.assets,
                                i18n.t("Открыть в браузере", "Open in browser"),
                                Some(AppIcon::ExternalLink),
                                true,
                                false,
                                true,
                                &pal,
                            )
                            .clicked
                            {
                                actions.push(AppAction::OpenExternalUrl(link.clone()));
                                self.unavailable_notice = None;
                            }
                        }
                        if action_button(
                            ui,
                            &mut self.assets,
                            i18n.t("Закрыть", "Close"),
                            None,
                            false,
                            false,
                            true,
                            &pal,
                        )
                        .clicked
                        {
                            self.unavailable_notice = None;
                        }
                    });
                }
            },
        );
        if !unav_open {
            self.unavailable_notice = None;
        }

        // 10. Custom Liquid Glass Toasts positioned cleanly below the floating top navbar
        self.render_toasts(ctx, &pal);

        // 11. Frameless Window Edge & Corner Resize Handles (when not maximized)
        show_window_resize_handles(ctx);

        // 12. Global Keyboard Shortcuts (never hijacking TextEdit input or modal dialogs)
        if !self.any_text_focused_prev
            && !any_text_focused
            && self.add_to_playlist_track.is_none()
            && self.unavailable_notice.is_none()
        {
            self.handle_keyboard_shortcuts(ctx, &mut actions);
        }
        self.any_text_focused_prev = any_text_focused;

        // 13. Execute queued UI actions
        if !actions.is_empty() {
            self.handle_actions(ctx, actions);
        }

        // 14. Smart adaptive repaint cadence:
        //     - Occluded/minimized: 0% GPU (handled by rust-glass host)
        //     - Playing in background (unfocused): 2 Hz (500ms) for track-end & Discord RPC (~0% GPU)
        //     - Focused with active loading spinner: 40 FPS (25ms)
        //     - Focused playing with visible waveform: 40 FPS (25ms)
        //     - Focused playing with ambient backdrop on: 30 FPS (33ms)
        //     - Focused playing on static pages (ambient off): 4 Hz (250ms) for 1s timer & quantized scrub
        //     - Idle / paused: 0 Hz (0% CPU, 0% GPU)
        let focused = ctx.is_window_focused();
        let needs_spinner = snap.status == PlaybackStatus::Loading
            || self.loading_playlist_key.is_some()
            || matches!(self.update_state, UpdateState::Downloading { .. })
            || (matches!(self.route, Route::TrackDetail(_))
                && (self.track_detail.loading
                    || self.track_detail.loading_more_playlists
                    || self.track_detail.loading_more_albums));
        let has_live_waveform = matches!(
            self.route,
            Route::Feed | Route::Search | Route::TrackDetail(_) | Route::Profile(_, _)
        );
        let has_live_lyrics = self.lyrics_open || lyrics_presence > 0.01;

        if needs_spinner && focused {
            ctx.request_repaint();
        } else if is_playing {
            if !focused {
                ctx.request_repaint_after(Duration::from_secs(1));
            } else if has_live_lyrics || has_live_waveform || self.config.reactive_background {
                // Full native monitor refresh rate while actively viewing/listening
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        } else if self.in_app_auth.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{find_next_playable_index, is_subtab_switch};
    use crate::models::Track;
    use crate::ui::actions::{LibraryTab, ProfileTab, Route};
    use std::collections::HashMap;

    #[test]
    fn find_next_playable_index_skips_drm_unavailable_tracks_without_looping() {
        let q = vec![
            Track { id: 1, ..Default::default() },
            Track { id: 2, ..Default::default() },
            Track { id: 3, ..Default::default() },
        ];
        let mut unav = HashMap::new();
        unav.insert(2, "DRM".to_string());

        assert_eq!(find_next_playable_index(&q, 0, false, &unav), Some(2));

        unav.insert(3, "DRM".to_string());
        assert_eq!(find_next_playable_index(&q, 0, false, &unav), None);
        assert_eq!(find_next_playable_index(&q, 1, true, &unav), Some(0));

        unav.insert(1, "DRM".to_string());
        assert_eq!(find_next_playable_index(&q, 0, true, &unav), None);
    }

    #[test]
    fn subtab_switch_matches_same_profile_or_library_tabs_only() {
        assert!(is_subtab_switch(
            &Route::Profile(42, ProfileTab::All),
            &Route::Profile(42, ProfileTab::Tracks)
        ));
        assert!(!is_subtab_switch(
            &Route::Profile(42, ProfileTab::All),
            &Route::Profile(99, ProfileTab::All)
        ));
        assert!(is_subtab_switch(
            &Route::Library(LibraryTab::Overview),
            &Route::Library(LibraryTab::Likes)
        ));
        assert!(!is_subtab_switch(
            &Route::Home,
            &Route::Library(LibraryTab::Overview)
        ));
    }

    #[test]
    fn append_unique_playlists_preserves_order_and_deduplicates_by_id() {
        let mut dst = vec![
            crate::models::Playlist {
                id: 10,
                title: "First".into(),
                ..Default::default()
            },
            crate::models::Playlist {
                id: 20,
                title: "Second".into(),
                ..Default::default()
            },
        ];
        let incoming = vec![
            crate::models::Playlist {
                id: 20,
                title: "Second dup".into(),
                ..Default::default()
            },
            crate::models::Playlist {
                id: 30,
                title: "Third".into(),
                ..Default::default()
            },
        ];
        super::append_unique_playlists(&mut dst, incoming);
        let ids: Vec<u64> = dst.iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![10, 20, 30]);
    }
}

fn append_unique_playlists(dst: &mut Vec<Playlist>, incoming: Vec<Playlist>) {
    let mut seen: HashSet<String> = dst.iter().map(playlist_active_key).collect();
    for pl in incoming {
        if pl.id == 0 && pl.effective_urn().is_none() {
            continue;
        }
        if seen.insert(playlist_active_key(&pl)) {
            dst.push(pl);
        }
    }
}
