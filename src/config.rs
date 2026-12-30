use crate::vpn::{
    VlessNode, VlessSubscriptionInfo, parse_single_vless_uri, parse_vless_subscription_text,
};
use anyhow::{Result, anyhow};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    Ru,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioQuality {
    /// Automatic: picks Go+ HQ 256kbps AAC when available, otherwise best HLS/MP3.
    Auto,
    /// Prefer Go+ High Quality (256 kbps AAC / HQ).
    HighGoPlus,
    /// Standard Quality (160 kbps AAC / 128 kbps MP3).
    Standard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaveformStyle {
    Mirrored,
    ClassicBars,
}

/// Visual layout / presentation style for Theater Mode (all themes dynamically inherit colors
/// from the active track's cover artwork; persisted in `AppConfig`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TheaterTheme {
    /// 1. Classic split: rounded cover art + capsule spectrum on the left, synced lyrics on the right.
    #[default]
    #[serde(alias = "Adaptive")]
    Classic,
    /// 2. Pure OLED minimal: slim top track strip + oversized 36px full-width lyrics.
    #[serde(alias = "Obsidian")]
    MinimalFocus,
    /// 3. Full-bleed edge-to-edge cover art backdrop with floating top-left pill & centered lyrics.
    #[serde(alias = "PulseWave", alias = "CyberNeon")]
    FullBleed,
    /// 4. 2.39:1 widescreen letterbox cinema with centered hero artwork & 2-line movie subtitles.
    #[serde(alias = "CinemaStage", alias = "CrimsonVelvet")]
    CinemaSubtitles,
    /// 5. Dedicated 12-inch spinning vinyl turntable (cover = center label) + tonearm + liner notes.
    #[serde(alias = "VinylTurntable", alias = "WarmVinyl")]
    VinylLounge,
    /// 6. Giant 360-degree 64-ray circular FFT audio orb around cover + 3-line focus lyrics HUD.
    #[serde(alias = "OrbitalHalo", alias = "Aurora")]
    AuraPulse,
    /// 7. Flipped Swiss magazine spread: giant left lyrics with active marker bar + right poster stack.
    #[serde(alias = "EditorialSplit", alias = "SunsetEmber")]
    EditorialPoster,
    /// 8. visionOS floating frosted Liquid Glass card centered over lush GPU-blurred cover art.
    #[serde(alias = "GlassCard", alias = "AmethystMist")]
    GlassStage,
    /// 9. Symmetrical vertical concert hall: diagonal stage beams, top pedestal & centered karaoke.
    #[serde(alias = "DeepOcean")]
    SpotlightCenter,
}

impl TheaterTheme {
    pub const ALL: [Self; 9] = [
        Self::Classic,
        Self::MinimalFocus,
        Self::FullBleed,
        Self::CinemaSubtitles,
        Self::VinylLounge,
        Self::AuraPulse,
        Self::EditorialPoster,
        Self::GlassStage,
        Self::SpotlightCenter,
    ];

    pub fn label(self, lang: Language) -> &'static str {
        match (self, lang) {
            (Self::Classic, Language::Ru) => "Классика",
            (Self::Classic, Language::En) => "Classic",
            (Self::MinimalFocus, Language::Ru) => "Минимализм",
            (Self::MinimalFocus, Language::En) => "Minimal Focus",
            (Self::FullBleed, Language::Ru) => "Обложка",
            (Self::FullBleed, Language::En) => "Full Bleed",
            (Self::CinemaSubtitles, Language::Ru) => "Субтитры",
            (Self::CinemaSubtitles, Language::En) => "Subtitles",
            (Self::VinylLounge, Language::Ru) => "Винил",
            (Self::VinylLounge, Language::En) => "Vinyl Deck",
            (Self::AuraPulse, Language::Ru) => "Спектр",
            (Self::AuraPulse, Language::En) => "Aura Pulse",
            (Self::EditorialPoster, Language::Ru) => "Постер",
            (Self::EditorialPoster, Language::En) => "Editorial",
            (Self::GlassStage, Language::Ru) => "Карточка",
            (Self::GlassStage, Language::En) => "Glass Card",
            (Self::SpotlightCenter, Language::Ru) => "Концерт",
            (Self::SpotlightCenter, Language::En) => "Spotlight",
        }
    }
}

pub const EQ_BAND_COUNT: usize = 8;
pub const EQ_FREQUENCIES_HZ: [f32; EQ_BAND_COUNT] =
    [60.0, 150.0, 400.0, 1000.0, 2400.0, 6000.0, 12000.0, 16000.0];
pub const EQ_BAND_LABELS: [&str; EQ_BAND_COUNT] =
    ["60", "150", "400", "1K", "2.4K", "6K", "12K", "16K"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EqualizerPreset {
    #[default]
    Flat,
    BassBoost,
    Electronic,
    HipHop,
    Vocal,
    Rock,
    Acoustic,
    LateNight,
    Custom,
}

impl EqualizerPreset {
    pub const BUILTIN: [Self; 8] = [
        Self::Flat,
        Self::BassBoost,
        Self::Electronic,
        Self::HipHop,
        Self::Vocal,
        Self::Rock,
        Self::Acoustic,
        Self::LateNight,
    ];

    pub fn gains_db(self) -> Option<[f32; EQ_BAND_COUNT]> {
        match self {
            Self::Flat => Some([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            Self::BassBoost => Some([6.0, 4.5, 2.0, 0.0, -0.5, 0.0, 1.0, 1.5]),
            Self::Electronic => Some([4.5, 3.5, 0.5, -1.0, 1.5, 3.5, 4.0, 3.0]),
            Self::HipHop => Some([5.5, 4.0, 1.5, -0.5, 0.5, 1.5, 2.0, 1.0]),
            Self::Vocal => Some([-2.0, -1.0, 1.5, 4.0, 4.5, 2.5, 0.5, -0.5]),
            Self::Rock => Some([3.5, 2.0, -1.0, 0.5, 2.5, 4.0, 3.5, 2.0]),
            Self::Acoustic => Some([1.5, 2.0, 1.5, 1.0, 2.0, 2.5, 2.0, 1.0]),
            Self::LateNight => Some([3.0, 2.0, 0.0, 1.0, 0.5, -1.0, -2.5, -3.5]),
            Self::Custom => None,
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match (self, lang) {
            (Self::Flat, Language::Ru) => "Ровный",
            (Self::Flat, Language::En) => "Flat",
            (Self::BassBoost, Language::Ru) => "Бас",
            (Self::BassBoost, Language::En) => "Bass Boost",
            (Self::Electronic, Language::Ru) => "Электроника",
            (Self::Electronic, Language::En) => "Electronic",
            (Self::HipHop, Language::Ru) => "Хип-хоп",
            (Self::HipHop, Language::En) => "Hip-Hop",
            (Self::Vocal, Language::Ru) => "Вокал",
            (Self::Vocal, Language::En) => "Vocal",
            (Self::Rock, Language::Ru) => "Рок",
            (Self::Rock, Language::En) => "Rock",
            (Self::Acoustic, Language::Ru) => "Акустика",
            (Self::Acoustic, Language::En) => "Acoustic",
            (Self::LateNight, Language::Ru) => "Ночной",
            (Self::LateNight, Language::En) => "Late Night",
            (Self::Custom, Language::Ru) => "Свой",
            (Self::Custom, Language::En) => "Custom",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EqualizerConfig {
    pub enabled: bool,
    pub preset: EqualizerPreset,
    pub bands_db: [f32; EQ_BAND_COUNT],
}

impl Default for EqualizerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: EqualizerPreset::Flat,
            bands_db: [0.0; EQ_BAND_COUNT],
        }
    }
}

impl EqualizerConfig {
    pub fn apply_preset(&mut self, preset: EqualizerPreset) {
        self.preset = preset;
        if let Some(gains) = preset.gains_db() {
            self.bands_db = gains;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscordRpcConfig {
    pub enabled: bool,
    pub hide_track_details: bool,
    pub show_timestamps: bool,
    pub show_artwork: bool,
    pub show_when_paused: bool,
    pub client_id: String,
}

impl Default for DiscordRpcConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hide_track_details: false,
            show_timestamps: true,
            show_artwork: true,
            show_when_paused: true,
            // Verified live SoundCloud Discord Application ID (can be overridden by user in Settings)
            client_id: crate::discord_rpc::DEFAULT_SOUNDCLOUD_CLIENT_ID.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyConfig {
    pub use_system_proxy: bool,
    pub custom_proxy_url: String,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            use_system_proxy: true,
            custom_proxy_url: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VpnConfig {
    pub subscription_url: String,
    pub subscription_title: String,
    pub upload_bytes: Option<u64>,
    pub download_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub expire_timestamp: Option<i64>,
    pub nodes: Vec<VlessNode>,
    pub selected_index: usize,
    pub auto_connect: bool,
    pub auto_update_subscription: bool,
}

impl Default for VpnConfig {
    fn default() -> Self {
        Self {
            subscription_url: String::new(),
            subscription_title: String::new(),
            upload_bytes: None,
            download_bytes: None,
            total_bytes: None,
            expire_timestamp: None,
            nodes: Vec::new(),
            selected_index: 0,
            // Bundled xray.exe is present by default, but VPN stays OFF unless explicitly enabled.
            auto_connect: false,
            auto_update_subscription: false,
        }
    }
}

#[allow(dead_code)]
impl VpnConfig {
    pub fn has_subscription(&self) -> bool {
        !self.subscription_url.trim().is_empty() || !self.nodes.is_empty()
    }

    pub fn selected_node(&self) -> Option<&VlessNode> {
        if self.nodes.is_empty() {
            return None;
        }
        let idx = self.selected_index.min(self.nodes.len() - 1);
        self.nodes.get(idx)
    }

    pub fn selected_node_mut(&mut self) -> Option<&mut VlessNode> {
        if self.nodes.is_empty() {
            return None;
        }
        let idx = self.selected_index.min(self.nodes.len() - 1);
        self.selected_index = idx;
        self.nodes.get_mut(idx)
    }

    pub fn select_node(&mut self, index: usize) -> bool {
        if index < self.nodes.len() {
            self.selected_index = index;
            true
        } else {
            false
        }
    }

    /// Updates subscription display title and/or URL without wiping nodes.
    pub fn update_subscription_meta(
        &mut self,
        title: impl Into<String>,
        url: impl Into<String>,
    ) {
        self.subscription_title = title.into().trim().to_string();
        self.subscription_url = url.into().trim().to_string();
    }

    pub fn set_subscription_title(&mut self, title: impl Into<String>) {
        self.subscription_title = title.into().trim().to_string();
    }

    pub fn set_subscription_url(&mut self, url: impl Into<String>) {
        self.subscription_url = url.into().trim().to_string();
    }

    /// Replaces the active subscription with freshly fetched data, preserving the previously
    /// selected server when a matching node still exists.
    pub fn apply_subscription(&mut self, url: String, info: VlessSubscriptionInfo) {
        let prev_key = self.selected_node().map(|n| {
            (
                n.raw_uri.clone(),
                n.name.clone(),
                n.host.clone(),
                n.port,
            )
        });

        self.subscription_url = url.trim().to_string();
        if !info.title.trim().is_empty() {
            self.subscription_title = info.title.trim().to_string();
        }
        self.upload_bytes = info.upload_bytes;
        self.download_bytes = info.download_bytes;
        self.total_bytes = info.total_bytes;
        self.expire_timestamp = info.expire_timestamp;
        self.nodes = info.nodes;

        if self.nodes.is_empty() {
            self.selected_index = 0;
        } else if let Some((prev_uri, prev_name, prev_host, prev_port)) = prev_key {
            self.selected_index = self
                .nodes
                .iter()
                .position(|n| {
                    (!prev_uri.is_empty() && n.raw_uri == prev_uri)
                        || (n.name == prev_name && n.host == prev_host && n.port == prev_port)
                })
                .unwrap_or(0);
        } else if self.selected_index >= self.nodes.len() {
            self.selected_index = 0;
        }
    }

    /// Parses raw `vless://` link(s) or a Base64-encoded subscription text and replaces the current
    /// node list (optionally updating title/url). Returns the number of parsed nodes.
    pub fn replace_subscription_from_raw(
        &mut self,
        raw_input: &str,
        title: Option<String>,
        url: Option<String>,
    ) -> Result<usize> {
        let nodes = parse_vless_subscription_text(raw_input);
        if nodes.is_empty() {
            return Err(anyhow!("No valid vless:// servers found in input"));
        }
        let count = nodes.len();
        let resolved_title = title
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                if !self.subscription_title.trim().is_empty() {
                    self.subscription_title.clone()
                } else {
                    nodes[0].name.clone()
                }
            });
        let resolved_url = url
            .map(|u| u.trim().to_string())
            .unwrap_or_else(|| self.subscription_url.clone());

        self.apply_subscription(
            resolved_url,
            VlessSubscriptionInfo {
                title: resolved_title,
                nodes,
                ..Default::default()
            },
        );
        Ok(count)
    }

    /// Appends a single `VlessNode` and returns its index.
    pub fn add_node(&mut self, mut node: VlessNode) -> usize {
        if node.raw_uri.trim().is_empty() {
            node.raw_uri = node.to_vless_uri();
        }
        self.nodes.push(node);
        let idx = self.nodes.len() - 1;
        if self.nodes.len() == 1 {
            self.selected_index = 0;
        }
        idx
    }

    /// Parses a single `vless://` URI, appends it, and returns its index.
    pub fn add_node_from_uri(&mut self, uri: &str) -> Result<usize> {
        let node = parse_single_vless_uri(uri)
            .ok_or_else(|| anyhow!("Could not parse vless:// URI"))?;
        Ok(self.add_node(node))
    }

    /// Replaces an individual node at `index`, keeping its `raw_uri` synchronized.
    pub fn update_node(&mut self, index: usize, mut node: VlessNode) -> Result<()> {
        let slot = self
            .nodes
            .get_mut(index)
            .ok_or_else(|| anyhow!("VPN node index {} out of range", index))?;
        node.raw_uri = node.to_vless_uri();
        *slot = node;
        Ok(())
    }

    /// Parses a raw `vless://` URI and replaces the node at `index`.
    pub fn update_node_from_uri(&mut self, index: usize, uri: &str) -> Result<()> {
        let node = parse_single_vless_uri(uri)
            .ok_or_else(|| anyhow!("Could not parse vless:// URI"))?;
        let slot = self
            .nodes
            .get_mut(index)
            .ok_or_else(|| anyhow!("VPN node index {} out of range", index))?;
        *slot = node;
        Ok(())
    }

    /// Renames a single node at `index` and refreshes its `raw_uri` fragment.
    pub fn rename_node(&mut self, index: usize, new_name: impl Into<String>) -> Result<()> {
        let slot = self
            .nodes
            .get_mut(index)
            .ok_or_else(|| anyhow!("VPN node index {} out of range", index))?;
        slot.name = new_name.into().trim().to_string();
        slot.raw_uri = slot.to_vless_uri();
        Ok(())
    }

    /// Removes the node at `index`, keeping `selected_index` valid.
    pub fn remove_node(&mut self, index: usize) -> Option<VlessNode> {
        if index >= self.nodes.len() {
            return None;
        }
        let removed = self.nodes.remove(index);
        if self.nodes.is_empty() {
            self.selected_index = 0;
        } else if index < self.selected_index {
            self.selected_index -= 1;
        } else if self.selected_index >= self.nodes.len() {
            self.selected_index = self.nodes.len() - 1;
        }
        Some(removed)
    }

    /// Completely clears/deletes the saved subscription, all nodes, traffic stats,
    /// and disables `auto_connect` / `auto_update_subscription`.
    pub fn clear_subscription(&mut self) {
        self.subscription_url.clear();
        self.subscription_title.clear();
        self.upload_bytes = None;
        self.download_bytes = None;
        self.total_bytes = None;
        self.expire_timestamp = None;
        self.nodes.clear();
        self.selected_index = 0;
        self.auto_connect = false;
        self.auto_update_subscription = false;
    }

    /// Alias for `clear_subscription`.
    pub fn delete_subscription(&mut self) {
        self.clear_subscription();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub oauth_token: String,
    pub manual_client_id: String,
    pub cached_client_id: String,
    pub oauth_client_id: String,
    pub oauth_client_secret: String,
    pub theme: ThemeMode,
    pub language: Language,
    pub audio_quality: AudioQuality,
    pub prefer_aes_hls_for_go_plus: bool,
    pub autoplay_related: bool,
    pub smooth_animations: bool,
    pub reactive_background: bool,
    pub theater_show_lyrics: bool,
    pub theater_theme: TheaterTheme,
    pub waveform_style: WaveformStyle,
    pub volume: f32,
    pub muted: bool,
    pub equalizer: EqualizerConfig,
    pub include_reposts_in_feed: bool,
    pub discord_rpc: DiscordRpcConfig,
    pub proxy: ProxyConfig,
    pub vpn: VpnConfig,
    pub search_history: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            oauth_token: String::new(),
            manual_client_id: String::new(),
            cached_client_id: String::new(),
            oauth_client_id: String::new(),
            oauth_client_secret: String::new(),
            theme: ThemeMode::Dark,
            language: Language::En,
            audio_quality: AudioQuality::Auto,
            prefer_aes_hls_for_go_plus: true,
            autoplay_related: true,
            smooth_animations: true,
            reactive_background: true,
            theater_show_lyrics: true,
            theater_theme: TheaterTheme::Classic,
            waveform_style: WaveformStyle::Mirrored,
            volume: 0.8,
            muted: false,
            equalizer: EqualizerConfig::default(),
            include_reposts_in_feed: true,
            discord_rpc: DiscordRpcConfig::default(),
            proxy: ProxyConfig::default(),
            vpn: VpnConfig::default(),
            search_history: Vec::new(),
        }
    }
}

impl AppConfig {
    pub fn config_dir() -> PathBuf {
        if let Ok(custom) = std::env::var("SOUNDCLOUD_CONFIG_DIR") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        if let Some(proj) = ProjectDirs::from("com", "SoundCloudDesktop", "soundcloud-rs") {
            proj.config_dir().to_path_buf()
        } else {
            PathBuf::from(".soundcloud-rs")
        }
    }

    pub fn cache_dir() -> PathBuf {
        if let Some(proj) = ProjectDirs::from("com", "SoundCloudDesktop", "soundcloud-rs") {
            proj.cache_dir().to_path_buf()
        } else {
            PathBuf::from(".soundcloud-rs-cache")
        }
    }

    pub fn image_cache_dir() -> PathBuf {
        Self::cache_dir().join("images")
    }

    /// Encrypted hardware-bound DPAPI vault path (`config.scv`).
    #[allow(dead_code)]
    pub fn vault_path() -> PathBuf {
        Self::config_dir().join("config.scv")
    }

    /// Legacy plaintext config path (automatically migrated into encrypted `config.scv` and wiped).
    #[allow(dead_code)]
    pub fn legacy_config_path() -> PathBuf {
        Self::config_dir().join("config.json")
    }

    pub fn load() -> Self {
        let dir = Self::config_dir();
        if dir.join("config.scv").exists() || dir.join("config.json").exists() {
            return Self::load_from_dir(&dir);
        }
        // Seamless migration from earlier `SoundCloudNative` folder when using default config dir
        if std::env::var("SOUNDCLOUD_CONFIG_DIR")
            .ok()
            .map(|v| v.trim().is_empty())
            .unwrap_or(true)
        {
            if let Some(legacy_proj) = ProjectDirs::from("com", "SoundCloudNative", "soundcloud-rs")
            {
                let legacy_dir = legacy_proj.config_dir();
                if legacy_dir.join("config.scv").exists() || legacy_dir.join("config.json").exists()
                {
                    let cfg = Self::load_from_dir(legacy_dir);
                    let _ = cfg.save_to_dir(&dir);
                    return cfg;
                }
            }
        }
        Self::default()
    }

    pub fn load_from_dir(dir: &std::path::Path) -> Self {
        let vault = dir.join("config.scv");
        if let Ok(sealed) = std::fs::read(&vault) {
            match crate::secure_store::decrypt_for_this_pc(&sealed) {
                Ok(plain) => {
                    if let Ok(mut cfg) = serde_json::from_slice::<Self>(&plain) {
                        cfg.discord_rpc.client_id =
                            crate::discord_rpc::resolve_client_id(&cfg.discord_rpc.client_id)
                                .to_string();
                        return cfg;
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        "Could not decrypt hardware-bound config vault (copied from another PC or corrupted): {}",
                        e
                    );
                    return Self::default();
                }
            }
        }

        // Seamless one-time migration from legacy plaintext config.json -> hardware-encrypted config.scv
        let legacy = dir.join("config.json");
        if let Ok(bytes) = std::fs::read(&legacy) {
            if let Ok(mut cfg) = serde_json::from_slice::<Self>(&bytes) {
                cfg.discord_rpc.client_id =
                    crate::discord_rpc::resolve_client_id(&cfg.discord_rpc.client_id).to_string();
                if cfg.save_to_dir(dir).is_ok() {
                    // Securely scrub and remove legacy plaintext file once encrypted vault is persisted
                    let zeros = vec![0u8; bytes.len()];
                    let _ = std::fs::write(&legacy, zeros);
                    let _ = std::fs::remove_file(&legacy);
                    tracing::info!(
                        "Migrated legacy config.json to hardware-bound DPAPI vault ({})",
                        vault.display()
                    );
                }
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        if let Err(e) = self.save_to_dir(&Self::config_dir()) {
            tracing::error!("Failed to save encrypted config vault: {}", e);
        }
    }

    pub fn save_to_dir(&self, dir: &std::path::Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let json = serde_json::to_vec(self)?;
        let sealed = crate::secure_store::encrypt_for_this_pc(&json)?;
        let vault = dir.join("config.scv");
        let tmp = dir.join("config.scv.tmp");
        std::fs::write(&tmp, &sealed)?;
        std::fs::rename(&tmp, &vault)?;
        Ok(())
    }

    pub fn push_search_history(&mut self, query: &str) {
        let q = query.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.search_history.retain(|x| !x.eq_ignore_ascii_case(&q));
        self.search_history.insert(0, q);
        self.search_history.truncate(20);
        self.save();
    }

    pub fn remove_search_history(&mut self, query: &str) {
        let before = self.search_history.len();
        self.search_history.retain(|x| !x.eq_ignore_ascii_case(query));
        if self.search_history.len() != before {
            self.save();
        }
    }

    pub fn clear_search_history(&mut self) {
        if !self.search_history.is_empty() {
            self.search_history.clear();
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PBK: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    #[test]
    fn vpn_config_defaults_auto_connect_off_and_supports_full_crud() {
        let mut cfg = VpnConfig::default();
        assert!(!cfg.auto_connect);
        assert!(!cfg.auto_update_subscription);
        assert!(!cfg.has_subscription());
        assert!(cfg.selected_node().is_none());

        let raw = format!(
            "vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?security=reality&sni=example.com&fp=chrome&pbk={0}&sid=a1b2&type=tcp#DE1\nvless://22222222-2222-3333-4444-555555555555@5.6.7.8:443?security=reality&sni=example.com&fp=firefox&pbk={0}&sid=c3d4&type=tcp#NL1\n",
            PBK
        );
        let count = cfg
            .replace_subscription_from_raw(
                &raw,
                Some("My Sub".to_string()),
                Some("https://sub.example.com/vless".to_string()),
            )
            .expect("replace from raw");
        assert_eq!(count, 2);
        assert!(cfg.has_subscription());
        assert_eq!(cfg.subscription_title, "My Sub");
        assert_eq!(cfg.subscription_url, "https://sub.example.com/vless");
        assert!(cfg.select_node(1));
        assert_eq!(cfg.selected_node().unwrap().name, "NL1");

        // Update title & URL
        cfg.update_subscription_meta("Renamed Sub", "https://new.example.com/sub");
        assert_eq!(cfg.subscription_title, "Renamed Sub");
        assert_eq!(cfg.subscription_url, "https://new.example.com/sub");
        cfg.set_subscription_title("Title 2");
        cfg.set_subscription_url("https://sub2.example.com/vless");
        assert_eq!(cfg.subscription_title, "Title 2");
        assert_eq!(cfg.subscription_url, "https://sub2.example.com/vless");

        // Selected node mut + update_node
        cfg.selected_node_mut().unwrap().sni = "cdn.example.com".to_string();
        let mut edited = cfg.nodes[1].clone();
        edited.port = 8443;
        cfg.update_node(1, edited).unwrap();
        assert_eq!(cfg.nodes[1].port, 8443);
        assert_eq!(cfg.nodes[1].sni, "cdn.example.com");

        // Rename individual node
        cfg.rename_node(1, "🇳🇱 Amsterdam").unwrap();
        assert_eq!(cfg.nodes[1].name, "🇳🇱 Amsterdam");
        assert_eq!(cfg.nodes[1].country_code(), Some("nl"));

        // Edit node from raw URI
        let new_uri = format!(
            "vless://33333333-2222-3333-4444-555555555555@9.9.9.9:8443?security=reality&sni=www.apple.com&fp=safari&pbk={}&sid=1122&type=tcp#US%20West",
            PBK
        );
        cfg.update_node_from_uri(0, &new_uri).unwrap();
        assert_eq!(cfg.nodes[0].host, "9.9.9.9");
        assert_eq!(cfg.nodes[0].port, 8443);
        assert_eq!(cfg.nodes[0].country_code(), Some("us"));

        // Add & remove node preserving valid selection
        let idx = cfg.add_node_from_uri(&new_uri).unwrap();
        assert_eq!(idx, 2);
        assert_eq!(cfg.nodes.len(), 3);
        cfg.select_node(2);
        assert!(cfg.remove_node(0).is_some());
        assert_eq!(cfg.selected_index, 1);

        // Delete / clear subscription completely
        cfg.auto_connect = true;
        cfg.auto_update_subscription = true;
        cfg.delete_subscription();
        assert!(!cfg.has_subscription());
        assert!(cfg.nodes.is_empty());
        assert_eq!(cfg.selected_index, 0);
        assert!(!cfg.auto_connect);
        assert!(!cfg.auto_update_subscription);
    }

    #[test]
    fn app_config_defaults_reactive_background_on() {
        let cfg = AppConfig::default();
        assert!(cfg.reactive_background);
        assert!(cfg.theater_show_lyrics);
        assert_eq!(cfg.theater_theme, TheaterTheme::Classic);
        assert_eq!(TheaterTheme::ALL.len(), 9);
        for theme in TheaterTheme::ALL {
            assert!(!theme.label(Language::Ru).is_empty());
            assert!(!theme.label(Language::En).is_empty());
        }
        // Legacy v0.1.18 theme names deserialize seamlessly via serde aliases
        let legacy: TheaterTheme = serde_json::from_str("\"Aurora\"").unwrap();
        assert_eq!(legacy, TheaterTheme::AuraPulse);
        let legacy_v19: TheaterTheme = serde_json::from_str("\"VinylTurntable\"").unwrap();
        assert_eq!(legacy_v19, TheaterTheme::VinylLounge);
    }

    #[test]
    fn encrypted_vault_migrates_legacy_json_and_hides_secrets_on_disk() {
        let tmp = std::env::temp_dir().join(format!(
            "sc_vault_test_{}_{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::create_dir_all(&tmp).unwrap();

        let mut legacy = AppConfig::default();
        legacy.oauth_token = "2-111111-super-secret-oauth-token".to_string();
        legacy.vpn.subscription_url = "https://secret-vpn.example.com/sub/xyz".to_string();
        let legacy_path = tmp.join("config.json");
        std::fs::write(&legacy_path, serde_json::to_vec(&legacy).unwrap()).unwrap();

        // Loading migrates legacy config.json -> hardware-encrypted config.scv and removes config.json
        let loaded = AppConfig::load_from_dir(&tmp);
        assert_eq!(loaded.oauth_token, "2-111111-super-secret-oauth-token");
        assert_eq!(
            loaded.vpn.subscription_url,
            "https://secret-vpn.example.com/sub/xyz"
        );
        assert!(!legacy_path.exists(), "legacy plaintext config.json must be removed");
        let vault_path = tmp.join("config.scv");
        assert!(vault_path.exists(), "encrypted vault config.scv must exist");

        let raw_vault = std::fs::read(&vault_path).unwrap();
        assert!(raw_vault.starts_with(b"SCV1"));
        assert!(!raw_vault.windows(18).any(|w| w == b"super-secret-oauth"));
        assert!(!raw_vault.windows(10).any(|w| w == b"secret-vpn"));

        // Second load reads directly from encrypted vault
        let loaded2 = AppConfig::load_from_dir(&tmp);
        assert_eq!(loaded2.oauth_token, "2-111111-super-secret-oauth-token");
        assert_eq!(
            loaded2.vpn.subscription_url,
            "https://secret-vpn.example.com/sub/xyz"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
