use serde::{Deserialize, Deserializer, Serialize};

fn deserialize_opt_string_or_u64<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<serde_json::Value>::deserialize(deserializer)?;
    match opt {
        Some(serde_json::Value::String(s)) => {
            let trimmed = s.trim();
            Ok((!trimmed.is_empty()).then(|| trimmed.to_string()))
        }
        Some(serde_json::Value::Number(n)) => Ok(Some(n.to_string())),
        _ => Ok(None),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    pub id: u64,
    pub urn: Option<String>,
    #[serde(deserialize_with = "deserialize_opt_string_or_u64")]
    pub analytics_id: Option<String>,
    pub username: String,
    pub full_name: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub permalink: Option<String>,
    pub permalink_url: Option<String>,
    pub avatar_url: Option<String>,
    pub description: Option<String>,
    pub city: Option<String>,
    pub country_code: Option<String>,
    pub followers_count: Option<u64>,
    pub followings_count: Option<u64>,
    pub track_count: Option<u64>,
    pub playlist_count: Option<u64>,
    pub likes_count: Option<u64>,
    pub playlist_likes_count: Option<u64>,
    pub reposts_count: Option<u64>,
    pub verified: Option<bool>,
    pub badges: Option<UserBadges>,
    pub visuals: Option<UserVisuals>,
    pub creator_subscriptions: Option<Vec<CreatorSubscription>>,
    pub consumer_subscription: Option<ConsumerSubscription>,
}

impl User {
    pub fn display_name(&self) -> &str {
        if !self.username.is_empty() {
            &self.username
        } else if let Some(ref full) = self.full_name {
            full
        } else {
            "Unknown Artist"
        }
    }

    pub fn avatar_high_res(&self) -> Option<String> {
        self.avatar_url
            .as_deref()
            .map(|u| u.replace("-large.", "-t500x500."))
    }

    pub fn banner_url(&self) -> Option<String> {
        self.visuals
            .as_ref()
            .and_then(|v| v.visuals.as_ref())
            .and_then(|list| list.first())
            .and_then(|item| item.visual_url.clone())
    }

    pub fn is_verified(&self) -> bool {
        self.verified.unwrap_or(false)
            || self
                .badges
                .as_ref()
                .map(|b| b.verified)
                .unwrap_or(false)
    }

    pub fn is_go_plus(&self) -> bool {
        if let Some(ref sub) = self.consumer_subscription {
            if let Some(ref p) = sub.product {
                let id = p.id.to_lowercase();
                if id.contains("go") || id.contains("high-tier") || id.contains("mid-tier") {
                    return true;
                }
            }
        }
        false
    }

    pub fn subscription_label(&self) -> &'static str {
        if let Some(ref sub) = self.consumer_subscription {
            if let Some(ref p) = sub.product {
                let id = p.id.to_lowercase();
                if id.contains("high") || id.contains("plus") {
                    return "Go+";
                } else if id.contains("mid") || id.contains("go") {
                    return "Go";
                }
            }
        }
        if let Some(ref subs) = self.creator_subscriptions {
            for s in subs {
                if let Some(ref p) = s.product {
                    let id = p.id.to_lowercase();
                    if id.contains("pro") || id.contains("unlimited") || id.contains("artist") {
                        return "Next Pro";
                    }
                }
            }
        }
        "Free"
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UserBadges {
    pub pro: bool,
    pub pro_unlimited: bool,
    pub verified: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UserVisuals {
    pub visuals: Option<Vec<VisualEntry>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualEntry {
    pub visual_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CreatorSubscription {
    pub product: Option<SubscriptionProduct>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ConsumerSubscription {
    pub product: Option<SubscriptionProduct>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SubscriptionProduct {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: u64,
    pub urn: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub genre: Option<String>,
    pub tag_list: Option<String>,
    pub created_at: Option<String>,
    pub duration: u64,
    pub full_duration: Option<u64>,
    pub artwork_url: Option<String>,
    pub waveform_url: Option<String>,
    pub permalink_url: Option<String>,
    pub playback_count: Option<u64>,
    pub likes_count: Option<u64>,
    pub reposts_count: Option<u64>,
    pub comment_count: Option<u64>,
    pub streamable: Option<bool>,
    pub policy: Option<String>,
    pub monetization_model: Option<String>,
    pub track_authorization: Option<String>,
    pub media: Option<TrackMedia>,
    pub user: Option<User>,
    pub publisher_metadata: Option<PublisherMetadata>,
}

impl Track {
    pub fn artist_name(&self) -> &str {
        if let Some(ref pm) = self.publisher_metadata {
            if let Some(ref artist) = pm.artist {
                if !artist.trim().is_empty() {
                    return artist.as_str();
                }
            }
        }
        self.user
            .as_ref()
            .map(|u| u.display_name())
            .unwrap_or("Unknown Artist")
    }

    pub fn effective_duration_ms(&self) -> u64 {
        self.full_duration.unwrap_or(self.duration).max(self.duration)
    }

    pub fn is_go_plus_track(&self) -> bool {
        matches!(
            self.policy.as_deref(),
            Some("SNIP") | Some("SUB_HIGH_TIER") | Some("SUB_MID_TIER")
        ) || matches!(
            self.monetization_model.as_deref(),
            Some("SUB_HIGH_TIER") | Some("SUB_MID_TIER")
        )
    }

    pub fn is_snipped_only(&self) -> bool {
        let Some(ref media) = self.media else {
            return matches!(self.policy.as_deref(), Some("SNIP"));
        };
        if media.transcodings.is_empty() {
            return matches!(self.policy.as_deref(), Some("SNIP"));
        }
        media.transcodings.iter().all(|t| t.snipped)
    }

    #[allow(dead_code)]
    pub fn has_hq_transcoding(&self) -> bool {
        self.media
            .as_ref()
            .map(|m| {
                m.transcodings
                    .iter()
                    .any(|t| !t.snipped && t.quality.as_deref() == Some("hq"))
            })
            .unwrap_or(false)
    }

    pub fn artwork_500(&self) -> Option<String> {
        self.artwork_url
            .as_deref()
            .or_else(|| self.user.as_ref().and_then(|u| u.avatar_url.as_deref()))
            .map(|u| u.replace("-large.", "-t500x500."))
    }

    pub fn artwork_200(&self) -> Option<String> {
        self.artwork_url
            .as_deref()
            .or_else(|| self.user.as_ref().and_then(|u| u.avatar_url.as_deref()))
            .map(|u| u.replace("-large.", "-t200x200."))
    }

    pub fn tags(&self) -> Vec<String> {
        let Some(ref raw) = self.tag_list else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut in_quotes = false;
        let mut buf = String::new();
        for ch in raw.chars() {
            match ch {
                '"' => {
                    in_quotes = !in_quotes;
                    if !in_quotes && !buf.trim().is_empty() {
                        out.push(buf.trim().to_string());
                        buf.clear();
                    }
                }
                ' ' if !in_quotes => {
                    if !buf.trim().is_empty() {
                        out.push(buf.trim().to_string());
                        buf.clear();
                    }
                }
                _ => buf.push(ch),
            }
        }
        if !buf.trim().is_empty() {
            out.push(buf.trim().to_string());
        }
        out
    }

    pub fn is_stub(&self) -> bool {
        self.title.is_empty() && self.user.is_none()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PublisherMetadata {
    pub artist: Option<String>,
    pub album_title: Option<String>,
    pub release_title: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackMedia {
    pub transcodings: Vec<Transcoding>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Transcoding {
    pub url: String,
    pub preset: String,
    pub duration: u64,
    pub snipped: bool,
    pub format: TranscodingFormat,
    pub quality: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TranscodingFormat {
    pub protocol: String,
    pub mime_type: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Playlist {
    pub id: u64,
    pub urn: Option<String>,
    pub uri: Option<String>,
    pub kind: Option<String>,
    pub title: String,
    pub short_title: Option<String>,
    pub description: Option<String>,
    pub short_description: Option<String>,
    pub genre: Option<String>,
    pub created_at: Option<String>,
    pub last_updated: Option<String>,
    pub duration: u64,
    pub track_count: Option<u64>,
    pub likes_count: Option<u64>,
    pub reposts_count: Option<u64>,
    pub is_album: Option<bool>,
    pub set_type: Option<String>,
    pub artwork_url: Option<String>,
    pub calculated_artwork_url: Option<String>,
    pub permalink_url: Option<String>,
    pub sharing: Option<String>,
    pub user: Option<User>,
    pub made_for: Option<User>,
    pub tracks: Vec<Track>,
}

/// Wire helper so SoundCloud `system-playlist` objects — whose `"id"` field is a STRING URN
/// like `"soundcloud:system-playlists:personalized-tracks::..."` instead of a `u64` — deserialize
/// cleanly into `Playlist` (setting `id = 0` and preserving the URN in `urn`) instead of failing.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct PlaylistWire {
    id: Option<serde_json::Value>,
    urn: Option<String>,
    uri: Option<String>,
    kind: Option<String>,
    title: Option<String>,
    short_title: Option<String>,
    description: Option<String>,
    short_description: Option<String>,
    genre: Option<String>,
    created_at: Option<String>,
    last_updated: Option<String>,
    duration: Option<u64>,
    track_count: Option<u64>,
    likes_count: Option<u64>,
    reposts_count: Option<u64>,
    is_album: Option<bool>,
    set_type: Option<String>,
    artwork_url: Option<String>,
    calculated_artwork_url: Option<String>,
    permalink_url: Option<String>,
    sharing: Option<String>,
    user: Option<User>,
    made_for: Option<User>,
    tracks: Option<Vec<Track>>,
}

impl<'de> Deserialize<'de> for Playlist {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = PlaylistWire::deserialize(deserializer)?;

        let mut id: u64 = 0;
        let mut urn = raw.urn.filter(|s| !s.trim().is_empty());

        match raw.id {
            Some(serde_json::Value::Number(n)) => {
                id = n.as_u64().unwrap_or(0);
            }
            Some(serde_json::Value::String(s)) => {
                let trimmed = s.trim();
                if let Ok(parsed) = trimmed.parse::<u64>() {
                    id = parsed;
                } else if !trimmed.is_empty() && urn.is_none() {
                    urn = Some(trimmed.to_string());
                }
            }
            _ => {}
        }

        // If `urn` is still missing on a system-playlist, recover it from `uri` if present.
        if urn.is_none() {
            if let Some(ref uri) = raw.uri {
                if let Some(pos) = uri.find("/system-playlists/") {
                    let tail = uri[pos + "/system-playlists/".len()..].trim_matches('/');
                    let tail = tail.split('?').next().unwrap_or(tail);
                    if !tail.is_empty() {
                        urn = Some(tail.to_string());
                    }
                }
            }
        }

        let short_title = raw.short_title.filter(|s| !s.trim().is_empty());
        let title = raw
            .title
            .filter(|s| !s.trim().is_empty())
            .or_else(|| short_title.clone())
            .unwrap_or_default();

        Ok(Self {
            id,
            urn,
            uri: raw.uri,
            kind: raw.kind,
            title,
            short_title,
            description: raw.description.or_else(|| raw.short_description.clone()),
            short_description: raw.short_description,
            genre: raw.genre,
            created_at: raw.created_at,
            last_updated: raw.last_updated,
            duration: raw.duration.unwrap_or(0),
            track_count: raw.track_count,
            likes_count: raw.likes_count,
            reposts_count: raw.reposts_count,
            is_album: raw.is_album,
            set_type: raw.set_type,
            artwork_url: raw.artwork_url.filter(|s| !s.trim().is_empty()),
            calculated_artwork_url: raw
                .calculated_artwork_url
                .filter(|s| !s.trim().is_empty()),
            permalink_url: raw.permalink_url,
            sharing: raw.sharing,
            user: raw.user,
            made_for: raw.made_for,
            tracks: raw.tracks.unwrap_or_default(),
        })
    }
}

impl Playlist {
    pub fn display_title(&self) -> &str {
        if !self.title.trim().is_empty() {
            &self.title
        } else if let Some(ref short) = self.short_title {
            if !short.trim().is_empty() {
                return short.as_str();
            }
            "Playlist"
        } else {
            "Playlist"
        }
    }

    pub fn is_system_playlist(&self) -> bool {
        matches!(
            self.kind.as_deref(),
            Some("system-playlist") | Some("station")
        ) || self
            .urn
            .as_deref()
            .map(|u| u.contains("system-playlists") || u.contains("stations"))
            .unwrap_or(false)
            || (self.id == 0 && self.urn.is_some())
    }

    pub fn effective_urn(&self) -> Option<&str> {
        self.urn.as_deref().filter(|s| !s.trim().is_empty())
    }

    pub fn artwork_500(&self) -> Option<String> {
        self.artwork_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.calculated_artwork_url
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                self.tracks.iter().find_map(|t| {
                    t.artwork_url
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .or_else(|| {
                            t.user
                                .as_ref()
                                .and_then(|u| u.avatar_url.as_deref())
                                .filter(|s| !s.trim().is_empty())
                        })
                })
            })
            .or_else(|| {
                self.user
                    .as_ref()
                    .and_then(|u| u.avatar_url.as_deref())
                    .filter(|s| !s.trim().is_empty())
            })
            .map(|u| u.replace("-large.", "-t500x500."))
    }

    #[allow(dead_code)]
    pub fn artwork_200(&self) -> Option<String> {
        self.artwork_500()
            .map(|u| u.replace("-t500x500.", "-t200x200."))
    }

    pub fn creator_name(&self) -> &str {
        self.user
            .as_ref()
            .map(|u| u.display_name())
            .unwrap_or("SoundCloud")
    }

    pub fn count(&self) -> usize {
        self.track_count
            .map(|c| c as usize)
            .unwrap_or_else(|| self.tracks.len())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WebProfile {
    pub url: String,
    pub title: Option<String>,
    pub service: Option<String>,
    pub network: Option<String>,
}

impl WebProfile {
    pub fn display_label(&self) -> String {
        if let Some(ref title) = self.title {
            if !title.trim().is_empty() {
                return title.trim().to_string();
            }
        }
        if let Some(ref svc) = self.service.as_ref().or(self.network.as_ref()) {
            let trimmed = svc.trim();
            if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("personal") {
                let mut chars = trimmed.chars();
                if let Some(first) = chars.next() {
                    return format!("{}{}", first.to_uppercase(), chars.as_str());
                }
            }
        }
        self.url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("www.")
            .trim_end_matches('/')
            .to_string()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Comment {
    pub id: u64,
    pub body: String,
    pub created_at: String,
    pub timestamp: Option<u64>,
    pub track_id: Option<u64>,
    pub user_id: Option<u64>,
    pub user: Option<User>,
    pub track: Option<Track>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WaveformData {
    pub width: usize,
    pub height: usize,
    pub samples: Vec<u16>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectionResponse<T> {
    pub collection: Vec<T>,
    pub next_href: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamItem {
    #[serde(rename = "type")]
    pub kind: String,
    pub created_at: Option<String>,
    pub user: Option<User>,
    pub track: Option<Track>,
    pub playlist: Option<Playlist>,
}

impl StreamItem {
    pub fn is_repost(&self) -> bool {
        self.kind.contains("repost")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LikeItem {
    pub created_at: Option<String>,
    pub track: Option<Track>,
    pub playlist: Option<Playlist>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayHistoryItem {
    pub played_at: Option<u64>,
    pub track: Option<Track>,
}

/// Entry returned by `/me/play-history/contexts` (playlists, albums, system-playlists, stations, users).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayHistoryContextItem {
    pub played_at: Option<u64>,
    pub created_at: Option<String>,
    pub urn: Option<String>,
    pub context_urn: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub context_type: Option<String>,
    pub playlist: Option<Playlist>,
    #[serde(rename = "system-playlist")]
    pub system_playlist: Option<Playlist>,
    pub track: Option<Track>,
    pub user: Option<User>,
    pub context: Option<serde_json::Value>,
}

impl PlayHistoryContextItem {
    /// Extracts the primary playable/browsable Home card item from this play-history context entry.
    pub fn to_home_item(&self) -> Option<HomeCardItem> {
        if let Some(mut pl) = self.system_playlist.clone() {
            if pl.kind.is_none() {
                pl.kind = Some("system-playlist".to_string());
            }
            if pl.urn.is_none() {
                pl.urn = self.context_urn.clone().or_else(|| self.urn.clone());
            }
            return Some(HomeCardItem::Playlist(pl));
        }
        if let Some(mut pl) = self.playlist.clone() {
            if pl.kind.is_none() {
                pl.kind = self
                    .context_type
                    .clone()
                    .or_else(|| self.kind.clone())
                    .or_else(|| Some("playlist".to_string()));
            }
            if pl.urn.is_none() {
                pl.urn = self.context_urn.clone().or_else(|| self.urn.clone());
            }
            return Some(HomeCardItem::Playlist(pl));
        }
        if let Some(ref ctx_val) = self.context {
            if let Some(mut item) = parse_home_card_value(
                ctx_val,
                self.context_type.as_deref().or(self.kind.as_deref()),
                "play-history-context",
            ) {
                if let HomeCardItem::Playlist(ref mut pl) = item {
                    if pl.urn.is_none() {
                        pl.urn = self.context_urn.clone().or_else(|| self.urn.clone());
                    }
                }
                return Some(item);
            }
        }
        if let Some(tr) = self.track.clone() {
            if tr.id != 0 || !tr.title.is_empty() {
                return Some(HomeCardItem::Track(tr));
            }
        }
        if let Some(u) = self.user.clone() {
            if u.id != 0 || !u.username.is_empty() {
                return Some(HomeCardItem::User(u));
            }
        }
        None
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartItem {
    pub score: Option<f64>,
    pub track: Option<Track>,
}

/// Strongly-typed item parsed from a SoundCloud Home `/mixed-selections` shelf or Recently Played context.
#[derive(Debug, Clone)]
pub enum HomeCardItem {
    Playlist(Playlist),
    Track(Track),
    User(User),
}

impl HomeCardItem {
    /// Stable deduplication key across tracks, playlists, system-playlists, and users.
    pub fn dedup_key(&self) -> String {
        match self {
            Self::Playlist(pl) => {
                if let Some(urn) = pl.effective_urn() {
                    format!("pl:urn:{}", urn)
                } else if pl.id != 0 {
                    format!("pl:id:{}", pl.id)
                } else {
                    format!("pl:title:{}", pl.display_title())
                }
            }
            Self::Track(tr) => format!("tr:{}", tr.id),
            Self::User(u) => format!("u:{}", u.id),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MixedSelection {
    pub id: Option<String>,
    pub urn: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub style: Option<String>,
    pub tracking_feature_name: Option<String>,
    pub items: MixedSelectionItems,
}

impl MixedSelection {
    /// Robustly parses ALL item kinds in this Home shelf (`playlist`, `system-playlist`, `track`,
    /// `station`, `user`, including nested wrapper envelopes) with zero silent drops.
    #[allow(dead_code)]
    pub fn parse_items(&self) -> Vec<HomeCardItem> {
        let mut out = Vec::with_capacity(self.items.collection.len());
        for raw in &self.items.collection {
            if let Some(item) = parse_home_card_value(raw, None, &self.title) {
                out.push(item);
            }
        }
        out
    }

    /// Stable identifier for deduplicating shelves across paginated `/mixed-selections` responses.
    pub fn shelf_key(&self) -> String {
        if let Some(ref urn) = self.urn {
            if !urn.trim().is_empty() {
                return format!("urn:{}", urn.trim());
            }
        }
        if let Some(ref id) = self.id {
            if !id.trim().is_empty() {
                return format!("id:{}", id.trim());
            }
        }
        format!("title:{}", self.title.trim().to_lowercase())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MixedSelectionItems {
    pub collection: Vec<serde_json::Value>,
    pub next_href: Option<String>,
}

/// Parses a single JSON value from `/mixed-selections` or `/me/play-history/contexts` into a
/// `HomeCardItem`. Handles flat objects AND nested wrapper objects (e.g. `{"system-playlist": {...}}`).
pub(crate) fn parse_home_card_value(
    raw: &serde_json::Value,
    hint_kind: Option<&str>,
    context_label: &str,
) -> Option<HomeCardItem> {
    let obj = raw.as_object()?;

    // Unwrap common SoundCloud envelope wrappers if present
    let outer_kind = obj
        .get("kind")
        .and_then(|v| v.as_str())
        .or_else(|| obj.get("type").and_then(|v| v.as_str()))
        .or(hint_kind);
    let outer_urn = obj
        .get("urn")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let outer_title = obj
        .get("title")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());

    let (target, effective_kind): (&serde_json::Value, Option<&str>) =
        if let Some(inner) = obj.get("system-playlist").filter(|v| v.is_object()) {
            (inner, Some("system-playlist"))
        } else if let Some(inner) = obj.get("playlist").filter(|v| v.is_object()) {
            (inner, outer_kind.or(Some("playlist")))
        } else if let Some(inner) = obj.get("station").filter(|v| v.is_object()) {
            (inner, Some("station"))
        } else if let Some(inner) = obj.get("track").filter(|v| v.is_object()) {
            (inner, Some("track"))
        } else if let Some(inner) = obj.get("user").filter(|v| v.is_object())
            && !obj.contains_key("title")
            && !obj.contains_key("tracks")
            && !obj.contains_key("media")
            && !obj.contains_key("duration")
        {
            (inner, Some("user"))
        } else {
            (raw, outer_kind)
        };

    let target_obj = target.as_object()?;
    let inner_kind = target_obj
        .get("kind")
        .and_then(|v| v.as_str())
        .or_else(|| target_obj.get("type").and_then(|v| v.as_str()))
        .or(effective_kind);

    let urn_hint = target_obj
        .get("urn")
        .and_then(|v| v.as_str())
        .or_else(|| target_obj.get("id").and_then(|v| v.as_str()))
        .or(outer_urn)
        .unwrap_or("");

    let is_playlist_like = matches!(
        inner_kind,
        Some("playlist")
            | Some("system-playlist")
            | Some("station")
            | Some("playlist-without-tracks")
            | Some("album")
            | Some("user_station")
    ) || urn_hint.contains("system-playlists")
        || urn_hint.contains(":playlists:")
        || urn_hint.contains(":stations:");

    if is_playlist_like {
        match serde_json::from_value::<Playlist>(target.clone()) {
            Ok(mut pl) => {
                if pl.kind.is_none() {
                    pl.kind = inner_kind
                        .map(|k| k.to_string())
                        .or_else(|| Some("playlist".to_string()));
                }
                if pl.urn.is_none() {
                    pl.urn = outer_urn.map(|s| s.to_string());
                }
                if pl.title.trim().is_empty() {
                    if let Some(t) = outer_title {
                        pl.title = t.to_string();
                    }
                }
                if pl.id != 0 || pl.urn.is_some() || !pl.title.trim().is_empty() {
                    return Some(HomeCardItem::Playlist(pl));
                }
            }
            Err(e) => {
                tracing::debug!(
                    "Failed to deserialize playlist item in '{}': {} (kind={:?})",
                    context_label,
                    e,
                    inner_kind
                );
            }
        }
    }

    if inner_kind == Some("track") {
        match serde_json::from_value::<Track>(target.clone()) {
            Ok(tr) if tr.id != 0 || !tr.title.trim().is_empty() => {
                return Some(HomeCardItem::Track(tr));
            }
            Ok(_) => {}
            Err(e) => {
                tracing::debug!(
                    "Failed to deserialize track item in '{}': {}",
                    context_label,
                    e
                );
            }
        }
    }

    if inner_kind == Some("user") {
        match serde_json::from_value::<User>(target.clone()) {
            Ok(u) if u.id != 0 || !u.username.trim().is_empty() => {
                return Some(HomeCardItem::User(u));
            }
            Ok(_) => {}
            Err(e) => {
                tracing::debug!(
                    "Failed to deserialize user item in '{}': {}",
                    context_label,
                    e
                );
            }
        }
    }

    // Structural fallback when `kind`/`type` is omitted or non-standard
    if target_obj.contains_key("tracks")
        || target_obj.contains_key("track_count")
        || target_obj.contains_key("calculated_artwork_url")
        || target_obj.contains_key("made_for")
    {
        if let Ok(mut pl) = serde_json::from_value::<Playlist>(target.clone()) {
            if pl.kind.is_none() {
                pl.kind = Some(
                    if pl.is_system_playlist() {
                        "system-playlist"
                    } else {
                        "playlist"
                    }
                    .to_string(),
                );
            }
            if pl.id != 0 || pl.urn.is_some() || !pl.title.trim().is_empty() {
                return Some(HomeCardItem::Playlist(pl));
            }
        }
    } else if target_obj.contains_key("media")
        || target_obj.contains_key("waveform_url")
        || (target_obj.contains_key("duration") && target_obj.contains_key("title"))
    {
        if let Ok(tr) = serde_json::from_value::<Track>(target.clone()) {
            if tr.id != 0 || !tr.title.trim().is_empty() {
                return Some(HomeCardItem::Track(tr));
            }
        }
    } else if target_obj.contains_key("username") || target_obj.contains_key("avatar_url") {
        if let Ok(u) = serde_json::from_value::<User>(target.clone()) {
            if u.id != 0 || !u.username.trim().is_empty() {
                return Some(HomeCardItem::User(u));
            }
        }
    }

    let keys: Vec<&str> = target_obj.keys().map(|k| k.as_str()).take(10).collect();
    tracing::debug!(
        "Unrecognized Home selection item in '{}': kind={:?}, keys={:?}",
        context_label,
        inner_kind,
        keys
    );
    None
}

#[derive(Debug, Clone)]
pub enum SearchResultItem {
    Track(Track),
    User(User),
    Playlist(Playlist),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationActivity {
    #[serde(rename = "type")]
    pub kind: String,
    pub created_at: Option<String>,
    pub user: Option<User>,
    pub track: Option<Track>,
    pub playlist: Option<Playlist>,
    pub comment: Option<Comment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamQualityBadge {
    GoPlusHq256,
    AesEncryptedHls,
    HlsAac160,
    HlsStandard,
    ProgressiveMp3,
    Preview30s,
    DrmBlocked,
}

impl StreamQualityBadge {
    pub fn label(&self) -> &'static str {
        match self {
            Self::GoPlusHq256 => "Go+ HQ 256k",
            Self::AesEncryptedHls => "Go+ AES-HLS",
            Self::HlsAac160 => "AAC 160k",
            Self::HlsStandard => "HLS",
            Self::ProgressiveMp3 => "MP3 128k",
            Self::Preview30s => "30s Preview",
            Self::DrmBlocked => "Widevine DRM",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_playlist_with_string_urn_id_and_calculated_artwork_deserializes_cleanly() {
        let json = serde_json::json!({
            "id": "soundcloud:system-playlists:personalized-tracks::123456789",
            "kind": "system-playlist",
            "title": "More of what you like",
            "short_title": "More you like",
            "description": "Based on your listening history",
            "artwork_url": null,
            "calculated_artwork_url": "https://i1.sndcdn.com/artworks-personalized-mosaic-large.jpg",
            "last_updated": "2026-12-26T18:00:00Z",
            "made_for": {
                "id": 42,
                "username": "listener"
            },
            "track_count": 30,
            "tracks": [
                {
                    "id": 999001,
                    "title": "Sample Track",
                    "artwork_url": "https://i1.sndcdn.com/artworks-track-large.jpg"
                }
            ]
        });

        let pl: Playlist = serde_json::from_value(json).expect("system-playlist must deserialize");
        assert_eq!(pl.id, 0);
        assert_eq!(
            pl.urn.as_deref(),
            Some("soundcloud:system-playlists:personalized-tracks::123456789")
        );
        assert!(pl.is_system_playlist());
        assert_eq!(pl.display_title(), "More of what you like");
        assert_eq!(pl.short_title.as_deref(), Some("More you like"));
        assert_eq!(pl.last_updated.as_deref(), Some("2026-12-26T18:00:00Z"));
        assert_eq!(pl.made_for.as_ref().map(|u| u.id), Some(42));
        // artwork_url is null -> must pick calculated_artwork_url upgraded to -t500x500.
        assert_eq!(
            pl.artwork_500().as_deref(),
            Some("https://i1.sndcdn.com/artworks-personalized-mosaic-t500x500.jpg")
        );
    }

    #[test]
    fn regular_numeric_playlist_and_artwork_fallback_order_work() {
        let json = serde_json::json!({
            "id": 778899,
            "kind": "playlist",
            "title": "Late Night Drive",
            "artwork_url": null,
            "calculated_artwork_url": null,
            "user": {
                "id": 10,
                "username": "DJTest",
                "avatar_url": "https://i1.sndcdn.com/avatars-dj-large.jpg"
            },
            "tracks": [
                { "id": 1, "title": "No art track", "artwork_url": null },
                { "id": 2, "title": "Second track", "artwork_url": "https://i1.sndcdn.com/artworks-tr2-large.jpg" }
            ]
        });

        let pl: Playlist = serde_json::from_value(json).expect("numeric playlist must deserialize");
        assert_eq!(pl.id, 778899);
        assert!(!pl.is_system_playlist());
        assert_eq!(
            pl.artwork_500().as_deref(),
            Some("https://i1.sndcdn.com/artworks-tr2-t500x500.jpg")
        );

        // When tracks have no artwork, falls back to user avatar
        let no_track_art: Playlist = serde_json::from_value(serde_json::json!({
            "id": 55,
            "title": "Avatar Fallback",
            "user": { "id": 10, "username": "DJTest", "avatar_url": "https://i1.sndcdn.com/avatars-dj-large.jpg" },
            "tracks": []
        }))
        .unwrap();
        assert_eq!(
            no_track_art.artwork_500().as_deref(),
            Some("https://i1.sndcdn.com/avatars-dj-t500x500.jpg")
        );
    }

    #[test]
    fn mixed_selection_parse_items_handles_all_kinds_with_zero_silent_drops() {
        let sel: MixedSelection = serde_json::from_value(serde_json::json!({
            "urn": "soundcloud:selections:made-for-you",
            "title": "Made for you",
            "description": "Personalized mixes updated daily",
            "items": {
                "collection": [
                    {
                        "id": "soundcloud:system-playlists:daily-drops::user1",
                        "kind": "system-playlist",
                        "title": "Daily Drops",
                        "calculated_artwork_url": "https://i1.sndcdn.com/artworks-dd-large.jpg"
                    },
                    {
                        "type": "system-playlist",
                        "urn": "soundcloud:system-playlists:weekly-wave::user1",
                        "system-playlist": {
                            "id": "weekly-wave",
                            "kind": "system-playlist",
                            "title": "Weekly Wave"
                        }
                    },
                    {
                        "id": 123456,
                        "kind": "playlist",
                        "title": "User Curated Mix"
                    },
                    {
                        "id": 654321,
                        "kind": "track",
                        "title": "Hot Track"
                    },
                    {
                        "id": "soundcloud:stations:track-station:999",
                        "kind": "station",
                        "title": "Artist Radio"
                    },
                    {
                        "id": 888,
                        "kind": "user",
                        "username": "FeaturedArtist"
                    }
                ],
                "next_href": "https://api-v2.soundcloud.com/mixed-selections?offset=10"
            }
        }))
        .expect("mixed selection must deserialize");

        assert!(sel.items.next_href.is_some());
        let parsed = sel.parse_items();
        assert_eq!(parsed.len(), 6, "Every single valid item kind must be parsed!");
        assert!(matches!(&parsed[0], HomeCardItem::Playlist(p) if p.title == "Daily Drops" && p.is_system_playlist()));
        assert!(matches!(&parsed[1], HomeCardItem::Playlist(p) if p.title == "Weekly Wave"));
        assert!(matches!(&parsed[2], HomeCardItem::Playlist(p) if p.id == 123456));
        assert!(matches!(&parsed[3], HomeCardItem::Track(t) if t.id == 654321));
        assert!(matches!(&parsed[4], HomeCardItem::Playlist(p) if p.title == "Artist Radio" && p.is_system_playlist()));
        assert!(matches!(&parsed[5], HomeCardItem::User(u) if u.username == "FeaturedArtist"));
    }
}
