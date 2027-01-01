use crate::api::endpoints::{SearchCategory, SearchDurationFilter, SearchTimeFilter};
use crate::models::{Playlist, Track, User};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Home,
    Feed,
    Library(LibraryTab),
    Search,
    TrackDetail(u64),
    Profile(u64, ProfileTab),
    PlaylistDetail(u64),
    SystemPlaylist(String),
    Notifications,
    Settings,
}

/// Exact SoundCloud Library tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryTab {
    Overview,
    Likes,
    Playlists,
    Albums,
    Stations,
    Following,
    History,
}

/// Exact SoundCloud Profile tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileTab {
    All,
    Popular,
    Tracks,
    Albums,
    Playlists,
    Reposts,
    Likes,
    Following,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

#[derive(Debug, Clone)]
pub enum AppAction {
    Navigate(Route),
    NavigateBack,
    PlayTrack {
        track: Track,
        context_queue: Option<Vec<Track>>,
    },
    PlayTrackAtFraction {
        track: Track,
        fraction: f64,
    },
    TogglePlayPause,
    Seek(f64),
    NextTrack,
    PrevTrack,
    ToggleShuffle,
    CycleRepeat,
    SetVolume(f32),
    ToggleMute,
    ToggleQueueDrawer,
    ToggleLyricsMode,
    CloseLyricsMode,
    ToggleLyricsHideUi,
    ToggleTheaterSettings,
    CloseTheaterSettings,
    SetTheaterShowLyrics(bool),
    ToggleFullscreen,
    AddToQueue(Track),
    PlayQueueIndex(usize),
    RemoveQueueIndex(usize),
    MoveQueueItem(usize, usize),
    ClearQueue,
    ToggleLikeTrack(Track),
    ToggleRepostTrack(Track),
    ToggleLikePlaylist(Playlist),
    ToggleFollowUser(User),
    OpenAddToPlaylist(Track),
    AddTrackToPlaylist {
        playlist_id: u64,
        track_id: u64,
    },
    CreatePlaylist {
        title: String,
        is_public: bool,
        initial_track: Option<u64>,
    },
    DeletePlaylist(u64),
    PostComment {
        track_id: u64,
        body: String,
        timestamp_ms: u64,
    },
    SubmitSearch {
        query: String,
        category: SearchCategory,
        time: SearchTimeFilter,
        duration: SearchDurationFilter,
    },
    RemoveSearchHistoryItem(String),
    ClearSearchHistory,
    LoadMoreSearch,
    LoadMoreFeed,
    LoadMoreTrackPlaylists,
    LoadMoreTrackAlbums,
    RefreshHome,
    RefreshFeed,
    RefreshLibrary,
    RefreshNotifications,
    OpenTrack(Track),
    OpenUser(User),
    OpenPlaylist(Playlist),
    PlayPlaylistImmediately(Playlist),
    RequestWaveform(u64, String),
    StartInAppSignIn,
    FocusInAppSignIn,
    CancelInAppSignIn,
    SignOut,
    ShowTrackUnavailable {
        track: Track,
        reason: String,
    },
    RefreshClientId,
    ApplyProxyConfig,
    UpdateDiscordConfig,
    UpdateLocalBroadcastConfig,
    UpdateEqualizer,
    // VLESS / Xray-core VPN actions
    FetchVlessSubscription(String),
    RefreshVpnSubscription,
    SaveVpnSubscriptionEdit {
        title: String,
        url: String,
        raw_nodes_override: Option<String>,
    },
    DeleteVpnSubscription,
    RemoveVpnNode(usize),
    SelectVpnServer(usize),
    ConnectVpn,
    DisconnectVpn,
    DownloadXrayCore,
    CheckForUpdates,
    RestartToUpdate,
    ClearImageCache,
    OpenExternalUrl(String),
    CopyToClipboard(String),
}
