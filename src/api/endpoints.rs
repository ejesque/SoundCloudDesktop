use crate::api::SoundCloudClient;
use crate::models::*;
use anyhow::Result;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchCategory {
    Everything,
    Tracks,
    People,
    Playlists,
    Albums,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchTimeFilter {
    Any,
    LastHour,
    LastDay,
    LastWeek,
    LastMonth,
    LastYear,
}

impl SearchTimeFilter {
    pub fn api_value(self) -> Option<&'static str> {
        match self {
            Self::Any => None,
            Self::LastHour => Some("last_hour"),
            Self::LastDay => Some("last_day"),
            Self::LastWeek => Some("last_week"),
            Self::LastMonth => Some("last_month"),
            Self::LastYear => Some("last_year"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchDurationFilter {
    Any,
    Short,
    Medium,
    Long,
    Epic,
}

impl SearchDurationFilter {
    pub fn api_value(self) -> Option<&'static str> {
        match self {
            Self::Any => None,
            Self::Short => Some("short"),
            Self::Medium => Some("medium"),
            Self::Long => Some("long"),
            Self::Epic => Some("epic"),
        }
    }
}

impl SoundCloudClient {
    pub async fn get_me(&self) -> Result<User> {
        let user: User = self.api_get_json("/me", &[]).await?;
        self.set_analytics_id(user.analytics_id.clone());
        Ok(user)
    }

    /// Official SoundCloud Home feed (`mixed-selections`: "More of what you like", "Made for you",
    /// Daily Drops, Weekly Wave, Charts, Stations, etc.).
    ///
    /// Follows `next_href` for up to 3 pages (~40-60 shelves), fills under-populated shelves that
    /// expose `items.next_href`, and batch-hydrates any stub tracks across all shelves.
    pub async fn get_mixed_selections(&self) -> Result<CollectionResponse<MixedSelection>> {
        let mut all_shelves: Vec<MixedSelection> = Vec::new();
        let mut seen_keys: HashSet<String> = HashSet::new();
        let mut next_href: Option<String> = None;

        const MAX_PAGES: usize = 3;
        for page in 0..MAX_PAGES {
            let resp: CollectionResponse<MixedSelection> = if let Some(ref next) = next_href {
                match self.api_get_json(next, &[]).await {
                    Ok(r) => r,
                    Err(e) => {
                        tracing::debug!("Stopping mixed-selections pagination at page {}: {}", page, e);
                        break;
                    }
                }
            } else {
                self.api_get_json(
                    "/mixed-selections",
                    &[
                        ("variant_ids", String::new()),
                        ("linked_partitioning", "1".into()),
                        ("limit", "20".into()),
                    ],
                )
                .await?
            };

            for shelf in resp.collection {
                let key = shelf.shelf_key();
                if seen_keys.insert(key) {
                    all_shelves.push(shelf);
                }
            }

            next_href = resp.next_href.filter(|h| !h.trim().is_empty());
            if next_href.is_none() || all_shelves.len() >= 45 {
                break;
            }
        }

        // Best-effort: top up any half-empty shelf that has an `items.next_href` cursor.
        for shelf in &mut all_shelves {
            if shelf.items.collection.len() < 10 {
                if let Some(items_next) = shelf.items.next_href.clone().filter(|h| !h.trim().is_empty()) {
                    if let Ok(more) = self
                        .api_get_json::<CollectionResponse<serde_json::Value>>(&items_next, &[])
                        .await
                    {
                        shelf.items.collection.extend(more.collection);
                        shelf.items.next_href = more.next_href;
                    }
                }
            }
        }

        // Hydrate any stub track entries inside shelves (e.g. `{"kind":"track","id":123}` without title/user).
        let mut stub_ids: Vec<u64> = Vec::new();
        let mut stub_seen: HashSet<u64> = HashSet::new();
        for shelf in &all_shelves {
            for val in &shelf.items.collection {
                if let Some(id) = extract_stub_track_id(val) {
                    if stub_seen.insert(id) {
                        stub_ids.push(id);
                    }
                }
            }
        }

        if !stub_ids.is_empty() {
            if let Ok(hydrated) = self.get_tracks_by_ids(&stub_ids).await {
                let map: std::collections::HashMap<u64, serde_json::Value> = hydrated
                    .into_iter()
                    .filter_map(|t| {
                        let id = t.id;
                        serde_json::to_value(t).ok().map(|mut v| {
                            if let Some(obj) = v.as_object_mut() {
                                obj.entry("kind".to_string())
                                    .or_insert_with(|| serde_json::Value::String("track".to_string()));
                            }
                            (id, v)
                        })
                    })
                    .collect();
                for shelf in &mut all_shelves {
                    for val in &mut shelf.items.collection {
                        if let Some(id) = extract_stub_track_id(val) {
                            if let Some(full) = map.get(&id) {
                                *val = full.clone();
                            }
                        }
                    }
                }
            }
        }

        Ok(CollectionResponse {
            collection: all_shelves,
            next_href,
        })
    }

    /// Official SoundCloud System Playlist resolver (More of what you like, Made for you,
    /// Daily Drops, Weekly Wave, Stations, Trending playlists).
    ///
    /// Accepts raw URNs (`soundcloud:system-playlists:...`), URL-encoded URNs, full API URLs,
    /// or numeric playlist IDs (falling back cleanly to `/playlists/{id}` hydration).
    pub async fn get_system_playlist(&self, urn: &str) -> Result<Playlist> {
        let trimmed = urn.trim();

        // Handle pure numeric playlist IDs or `soundcloud:playlists:<id>` URNs via `/playlists/{id}`
        if let Some(numeric_id) = extract_numeric_playlist_id(trimmed) {
            return self.get_playlist(numeric_id).await;
        }

        let primary_path = normalize_system_playlist_path(trimmed, false);
        let mut playlist: Playlist = match self.api_get_json(&primary_path, &[]).await {
            Ok(pl) => pl,
            Err(first_err) => {
                // Retry with explicit percent-encoded colons if the raw path failed
                let encoded_path = normalize_system_playlist_path(trimmed, true);
                if encoded_path != primary_path {
                    self.api_get_json(&encoded_path, &[])
                        .await
                        .map_err(|_| first_err)?
                } else {
                    return Err(first_err);
                }
            }
        };

        if playlist.kind.is_none() {
            playlist.kind = Some("system-playlist".to_string());
        }
        if playlist.urn.is_none() && !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
            let clean_urn = trimmed
                .trim_start_matches("/system-playlists/")
                .trim_start_matches("system-playlists/")
                .trim_start_matches('/');
            if !clean_urn.is_empty() {
                playlist.urn = Some(clean_urn.to_string());
            }
        }

        self.hydrate_playlist_tracks(&mut playlist).await;
        Ok(playlist)
    }

    async fn hydrate_playlist_tracks(&self, playlist: &mut Playlist) {
        let stub_ids: Vec<u64> = playlist
            .tracks
            .iter()
            .filter(|t| t.is_stub() && t.id != 0)
            .map(|t| t.id)
            .collect();
        if stub_ids.is_empty() {
            return;
        }
        if let Ok(hydrated) = self.get_tracks_by_ids(&stub_ids).await {
            let map: std::collections::HashMap<u64, Track> =
                hydrated.into_iter().map(|t| (t.id, t)).collect();
            for t in &mut playlist.tracks {
                if t.is_stub() {
                    if let Some(full) = map.get(&t.id) {
                        *t = full.clone();
                    }
                }
            }
        }
    }

    /// Official SoundCloud "Artists you should follow" sidebar suggestions.
    pub async fn get_suggested_users(&self) -> Result<CollectionResponse<User>> {
        self.api_get_json(
            "/me/suggested/users",
            &[("limit", "6".to_string())],
        )
        .await
    }

    /// Official SoundCloud Library Stations.
    pub async fn get_my_stations(&self) -> Result<CollectionResponse<Playlist>> {
        self.api_get_json(
            "/me/stations",
            &[("limit", "25".to_string())],
        )
        .await
    }

    /// Official SoundCloud User Profile "All" tab (`/stream/users/{id}`).
    pub async fn get_user_all_stream(
        &self,
        user_id: u64,
        next_href: Option<&str>,
    ) -> Result<CollectionResponse<StreamItem>> {
        if let Some(next) = next_href {
            return self.api_get_json(next, &[]).await;
        }
        self.api_get_json(
            &format!("/stream/users/{}", user_id),
            &[
                ("limit", "25".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    /// Official SoundCloud Library liked & owned playlists/albums.
    pub async fn get_user_playlists_liked_and_owned(
        &self,
        user_id: u64,
    ) -> Result<CollectionResponse<LikeItem>> {
        self.api_get_json(
            &format!("/users/{}/playlists/liked_and_owned", user_id),
            &[
                ("limit", "50".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    pub async fn get_feed(
        &self,
        next_href: Option<&str>,
    ) -> Result<CollectionResponse<StreamItem>> {
        if let Some(next) = next_href {
            return self.api_get_json(next, &[]).await;
        }
        self.api_get_json(
            "/stream",
            &[
                ("limit", "25".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    pub async fn search(
        &self,
        category: SearchCategory,
        query: &str,
        time_filter: SearchTimeFilter,
        duration_filter: SearchDurationFilter,
        next_href: Option<&str>,
    ) -> Result<(Vec<SearchResultItem>, Option<String>)> {
        let raw: CollectionResponse<serde_json::Value> = if let Some(next) = next_href {
            self.api_get_json(next, &[]).await?
        } else {
            let path = match category {
                SearchCategory::Everything => "/search",
                SearchCategory::Tracks => "/search/tracks",
                SearchCategory::People => "/search/users",
                SearchCategory::Playlists => "/search/playlists_without_albums",
                SearchCategory::Albums => "/search/albums",
            };
            let mut params = vec![
                ("q", query.to_string()),
                ("limit", "24".to_string()),
                ("linked_partitioning", "1".to_string()),
            ];
            if let Some(t) = time_filter.api_value() {
                params.push(("filter.created_at", t.to_string()));
            }
            if let Some(d) = duration_filter.api_value() {
                params.push(("filter.duration", d.to_string()));
            }
            self.api_get_json(path, &params).await?
        };

        let mut items = Vec::with_capacity(raw.collection.len());
        for val in raw.collection {
            let kind = val
                .get("kind")
                .and_then(|k| k.as_str())
                .unwrap_or_default();
            match (category, kind) {
                (_, "track") | (SearchCategory::Tracks, _) => {
                    if let Ok(t) = serde_json::from_value::<Track>(val) {
                        if t.id != 0 {
                            items.push(SearchResultItem::Track(t));
                        }
                    }
                }
                (_, "user") | (SearchCategory::People, _) => {
                    if let Ok(u) = serde_json::from_value::<User>(val) {
                        if u.id != 0 {
                            items.push(SearchResultItem::User(u));
                        }
                    }
                }
                (_, "playlist") | (SearchCategory::Playlists | SearchCategory::Albums, _) => {
                    if let Ok(p) = serde_json::from_value::<Playlist>(val) {
                        if p.id != 0 {
                            items.push(SearchResultItem::Playlist(p));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok((items, raw.next_href))
    }

    pub async fn get_track(&self, track_id: u64) -> Result<Track> {
        self.api_get_json(&format!("/tracks/{}", track_id), &[])
            .await
    }

    pub async fn get_tracks_by_ids(&self, ids: &[u64]) -> Result<Vec<Track>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut all = Vec::new();
        for chunk in ids.chunks(50) {
            let joined = chunk
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let batch: Vec<Track> = self
                .api_get_json("/tracks", &[("ids", joined)])
                .await
                .unwrap_or_default();
            all.extend(batch);
        }
        Ok(all)
    }

    pub async fn get_track_comments(
        &self,
        track_id: u64,
        next_href: Option<&str>,
    ) -> Result<CollectionResponse<Comment>> {
        if let Some(next) = next_href {
            return self.api_get_json(next, &[]).await;
        }
        self.api_get_json(
            &format!("/tracks/{}/comments", track_id),
            &[
                ("sort", "newest".to_string()),
                ("limit", "60".to_string()),
                ("threaded", "0".to_string()),
                ("filter_replies", "0".to_string()),
            ],
        )
        .await
    }

    pub async fn post_comment(
        &self,
        track_id: u64,
        body: &str,
        timestamp_ms: u64,
    ) -> Result<Comment> {
        #[derive(serde::Serialize)]
        struct CommentBody<'a> {
            body: &'a str,
            timestamp: u64,
        }
        #[derive(serde::Serialize)]
        struct Payload<'a> {
            comment: CommentBody<'a>,
        }
        self.api_post_json(
            &format!("/tracks/{}/comments", track_id),
            &Payload {
                comment: CommentBody {
                    body,
                    timestamp: timestamp_ms,
                },
            },
        )
        .await
    }

    pub async fn get_related_tracks(
        &self,
        track_id: u64,
        limit: usize,
    ) -> Result<CollectionResponse<Track>> {
        self.api_get_json(
            &format!("/tracks/{}/related", track_id),
            &[("limit", limit.to_string())],
        )
        .await
    }

    /// Official SoundCloud "In playlists" endpoint (`tracks/:trackId/playlists_without_albums`)
    /// with `next_href` pagination and automatic fallback to `tracks/:trackId/playlists`.
    pub async fn get_track_playlists(
        &self,
        track_id: u64,
        limit: usize,
        next_href: Option<&str>,
    ) -> Result<CollectionResponse<Playlist>> {
        if let Some(next) = next_href {
            return self.api_get_json(next, &[]).await;
        }
        let primary = track_playlists_path(track_id, false);
        let params = [
            ("limit", limit.clamp(1, 50).to_string()),
            ("linked_partitioning", "1".to_string()),
        ];
        match self.api_get_json::<CollectionResponse<Playlist>>(&primary, &params).await {
            Ok(resp) => Ok(resp),
            Err(first_err) => {
                let fallback = format!("/tracks/{}/playlists", track_id);
                self.api_get_json::<CollectionResponse<Playlist>>(&fallback, &params)
                    .await
                    .map_err(|_| first_err)
            }
        }
    }

    /// Official SoundCloud "In albums" endpoint (`tracks/:trackId/albums`)
    /// with `next_href` pagination.
    pub async fn get_track_albums(
        &self,
        track_id: u64,
        limit: usize,
        next_href: Option<&str>,
    ) -> Result<CollectionResponse<Playlist>> {
        if let Some(next) = next_href {
            return self.api_get_json(next, &[]).await;
        }
        let path = track_playlists_path(track_id, true);
        self.api_get_json(
            &path,
            &[
                ("limit", limit.clamp(1, 50).to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    pub async fn get_waveform(&self, waveform_url: &str) -> Result<WaveformData> {
        let resp = self.http().get(waveform_url).send().await?.error_for_status()?;
        Ok(resp.json().await?)
    }

    pub async fn get_playlist(&self, playlist_id: u64) -> Result<Playlist> {
        let mut playlist: Playlist = self
            .api_get_json(&format!("/playlists/{}", playlist_id), &[("representation", "full".into())])
            .await?;

        // SoundCloud returns stub tracks (only `id`) after the first 5 tracks in large playlists.
        self.hydrate_playlist_tracks(&mut playlist).await;
        Ok(playlist)
    }

    pub async fn get_user(&self, user_id: u64) -> Result<User> {
        self.api_get_json(&format!("/users/{}", user_id), &[]).await
    }

    pub async fn get_user_tracks(
        &self,
        user_id: u64,
        popular: bool,
        next_href: Option<&str>,
    ) -> Result<CollectionResponse<Track>> {
        if let Some(next) = next_href {
            return self.api_get_json(next, &[]).await;
        }
        let path = if popular {
            format!("/users/{}/toptracks", user_id)
        } else {
            format!("/users/{}/tracks", user_id)
        };
        self.api_get_json(
            &path,
            &[
                ("limit", "25".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    pub async fn get_user_playlists(
        &self,
        user_id: u64,
        albums_only: bool,
        next_href: Option<&str>,
    ) -> Result<CollectionResponse<Playlist>> {
        if let Some(next) = next_href {
            return self.api_get_json(next, &[]).await;
        }
        let path = if albums_only {
            format!("/users/{}/albums", user_id)
        } else {
            format!("/users/{}/playlists_without_albums", user_id)
        };
        self.api_get_json(
            &path,
            &[
                ("limit", "25".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    pub async fn get_user_likes(
        &self,
        user_id: u64,
        next_href: Option<&str>,
    ) -> Result<CollectionResponse<LikeItem>> {
        if let Some(next) = next_href {
            return self.api_get_json(next, &[]).await;
        }
        self.api_get_json(
            &format!("/users/{}/track_likes", user_id),
            &[
                ("limit", "30".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    #[allow(dead_code)]
    pub async fn get_user_playlist_likes(
        &self,
        user_id: u64,
    ) -> Result<CollectionResponse<LikeItem>> {
        self.api_get_json(
            &format!("/users/{}/playlist_likes", user_id),
            &[
                ("limit", "30".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    pub async fn get_user_reposts(
        &self,
        user_id: u64,
        next_href: Option<&str>,
    ) -> Result<CollectionResponse<StreamItem>> {
        if let Some(next) = next_href {
            return self.api_get_json(next, &[]).await;
        }
        self.api_get_json(
            &format!("/stream/users/{}/reposts", user_id),
            &[
                ("limit", "25".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    pub async fn get_user_followings(
        &self,
        user_id: u64,
        next_href: Option<&str>,
    ) -> Result<CollectionResponse<User>> {
        if let Some(next) = next_href {
            return self.api_get_json(next, &[]).await;
        }
        self.api_get_json(
            &format!("/users/{}/followings", user_id),
            &[
                ("limit", "30".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    /// Official SoundCloud User Web Profiles (social/website links shown in the profile sidebar).
    pub async fn get_user_web_profiles(&self, user_id: u64) -> Result<Vec<WebProfile>> {
        let primary = format!("/users/soundcloud:users:{}/web-profiles", user_id);
        match self.api_get_json::<Vec<WebProfile>>(&primary, &[]).await {
            Ok(list) => Ok(list),
            Err(_) => {
                let fallback = format!("/users/{}/web-profiles", user_id);
                self.api_get_json::<Vec<WebProfile>>(&fallback, &[]).await
            }
        }
    }

    /// Recent comments authored by a SoundCloud user (displayed in the profile sidebar).
    pub async fn get_user_comments(&self, user_id: u64) -> Result<CollectionResponse<Comment>> {
        self.api_get_json(
            &format!("/users/{}/comments", user_id),
            &[
                ("limit", "8".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    pub async fn get_play_history(&self) -> Result<CollectionResponse<PlayHistoryItem>> {
        self.api_get_json(
            "/me/play-history/tracks",
            &[("limit", "30".to_string())],
        )
        .await
    }

    /// Reports a listened track to SoundCloud's official `playHistoryAdd` endpoint
    /// (`POST https://api-v2.soundcloud.com/me/play-history`) with the exact schema used by
    /// `soundcloud.com` (`{"track_urn":"soundcloud:tracks:<id>"}` plus optional `"context_urn"`).
    pub async fn record_play_history(
        &self,
        track: &Track,
        context_urn: Option<&str>,
    ) -> Result<()> {
        if !self.is_authenticated() || track.id == 0 {
            tracing::info!(
                "Skipping /me/play-history (auth={}, track_id={})",
                self.is_authenticated(),
                track.id
            );
            return Ok(());
        }
        let payload = build_play_history_payload(track, context_urn);
        match self.api_post_json_empty("/me/play-history", &payload).await {
            Ok(status) => {
                tracing::info!(
                    "SoundCloud /me/play-history accepted track {} (HTTP {})",
                    track.id,
                    status
                );
                Ok(())
            }
            Err(err) if payload.context_urn.is_some() => {
                tracing::warn!(
                    "POST /me/play-history with context_urn failed for track {} ({}); retrying track_urn only",
                    track.id,
                    err
                );
                let track_only = build_play_history_payload(track, None);
                let status = self
                    .api_post_json_empty("/me/play-history", &track_only)
                    .await?;
                tracing::info!(
                    "SoundCloud /me/play-history accepted track {} without context (HTTP {})",
                    track.id,
                    status
                );
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    /// Dispatches official SoundCloud EventGateway audio playback telemetry (`play`, `checkpoint`,
    /// `pause`) to `POST https://api-v2.soundcloud.com/me` using the exact `soundcloud.com`
    /// EventGateway v1.27.47 schema (including fresh `track_authorization`, `analytics_id`,
    /// `queue_id`, `queue_source_id`, `page_name`, `page_urn`, `source`, `in_playlist`,
    /// `playlist_position`, `pause_reason` (`track_finished`/`skip`/`pause`/`end_of_content`))
    /// so play counts, listening duration, and "More of what you like" recommendations update.
    #[allow(clippy::too_many_arguments)]
    pub async fn report_playback_event(
        &self,
        track: &Track,
        user_id: Option<u64>,
        action: &str,
        playhead_ms: u64,
        event_ctx: &AudioEventContext,
        trigger: &str,
        pause_reason: Option<&'static str>,
    ) -> Result<()> {
        if track.id == 0 {
            return Ok(());
        }
        // Always ensure `audio(play)` carries a valid SoundCloud `track_authorization`, `policy`,
        // `monetization_model`, and `user.id` (`track_owner`) — cached playlist/history tracks can
        // otherwise omit `track_authorization`, causing downstream play/ML counters to drop them.
        let hydrated_track;
        let eff_track = if action == "play"
            && (track.track_authorization.is_none()
                || track.policy.is_none()
                || track.user.as_ref().map(|u| u.id).unwrap_or(0) == 0)
        {
            match self.get_track(track.id).await {
                Ok(fresh) => {
                    hydrated_track = fresh;
                    &hydrated_track
                }
                Err(_) => track,
            }
        } else {
            track
        };

        let now = chrono::Utc::now();
        let now_ms = now.timestamp_millis().max(0) as u64;
        let sent_at = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let app_ver = self.app_version();
        let auth_token = self.oauth_token();
        let anon_id = self.anonymous_id();
        let analytics_id = self.analytics_id();
        let envelope = build_audio_event_payload(
            eff_track,
            user_id,
            action,
            playhead_ms,
            event_ctx,
            trigger,
            pause_reason,
            &anon_id,
            analytics_id.as_deref(),
            self.session_id(),
            &app_ver,
            now_ms,
            sent_at,
            (!auth_token.is_empty()).then_some(auth_token),
        );
        let has_track_auth = envelope
            .events
            .first()
            .and_then(|e| e.payload.track_authorization.as_ref())
            .is_some();
        let status = self.post_eventgateway_json(&envelope).await?;
        tracing::info!(
            "SoundCloud EventGateway audio({}) accepted for track {} at {}ms (user={:?}, track_auth={}, pause_reason={:?}, analytics_id={}, HTTP {})",
            action,
            eff_track.id,
            playhead_ms,
            user_id,
            has_track_auth,
            pause_reason,
            analytics_id.is_some(),
            status
        );
        Ok(())
    }

    /// Dispatches official SoundCloud EventGateway `audio_performance` (`v1.27.47`, `play_start`)
    /// matching `soundcloud.com` Maestro playback start telemetry.
    pub async fn report_audio_performance(
        &self,
        track: &Track,
        user_id: Option<u64>,
        latency_ms: u64,
    ) -> Result<()> {
        if track.id == 0 {
            return Ok(());
        }
        let now = chrono::Utc::now();
        let now_ms = now.timestamp_millis().max(0) as u64;
        let sent_at = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let app_ver = self.app_version();
        let auth_token = self.oauth_token();
        let anon_id = self.anonymous_id();
        let analytics_id = self.analytics_id();
        let is_hq = track.has_hq_transcoding();
        let (protocol, player_type, preset, bitrate, format) = track
            .media
            .as_ref()
            .and_then(|m| {
                m.transcodings
                    .iter()
                    .find(|t| !t.snipped)
                    .or_else(|| m.transcodings.first())
            })
            .map(|tc| {
                let raw_proto = tc.format.protocol.to_ascii_lowercase();
                let (proto, ptype) = if raw_proto == "progressive" || raw_proto == "http" {
                    ("http", "MaestroHTML5")
                } else if raw_proto.contains("encrypted") {
                    ("encrypted-hls", "MaestroHLSMSE")
                } else {
                    ("hls", "MaestroHLSMSE")
                };
                let br = if tc.preset.contains("256") || tc.quality.as_deref() == Some("hq") {
                    256u32
                } else if tc.preset.contains("160") {
                    160u32
                } else {
                    128u32
                };
                let fmt = if tc.format.mime_type.contains("mp4") || tc.preset.contains("aac") {
                    "aac"
                } else if tc.format.mime_type.contains("ogg") || tc.preset.contains("opus") {
                    "opus"
                } else {
                    "mp3"
                };
                let pr = (!tc.preset.trim().is_empty()).then(|| tc.preset.clone());
                (proto, ptype, pr, br, fmt)
            })
            .unwrap_or(("hls", "MaestroHLSMSE", None, 160, "aac"));

        let mut payload = serde_json::json!({
            "anonymous_id": anon_id,
            "session_id": self.session_id(),
            "client_id": super::SC_WEB_CLIENT_APPLICATION_ID,
            "ts": now_ms,
            "url": track.permalink_url.as_deref().unwrap_or("https://soundcloud.com/"),
            "app_version": app_ver,
            "type": "play_start",
            "latency": latency_ms,
            "protocol": protocol,
            "player_type": player_type,
            "host": "cf-hls-media.sndcdn.com",
            "bitrate": bitrate,
            "format": format,
            "preloaded": false,
            "app_state": "foreground",
            "track_urn": canonical_track_urn(track),
            "quality": if is_hq { "hq" } else { "sq" },
            "audio_quality_mode": if is_hq { "high" } else { "standard" },
            "entity_type": "track",
        });
        if let Some(obj) = payload.as_object_mut() {
            if let Some(uid) = user_id.filter(|&id| id != 0) {
                obj.insert(
                    "user".to_string(),
                    serde_json::Value::String(format!("soundcloud:users:{uid}")),
                );
            }
            if let Some(aid) = analytics_id.filter(|s| !s.is_empty()) {
                obj.insert("analytics_id".to_string(), serde_json::Value::String(aid));
            }
            if let Some(pr) = preset {
                obj.insert("preset".to_string(), serde_json::Value::String(pr));
            }
        }

        let mut envelope = serde_json::json!({
            "events": [{
                "event": "audio_performance",
                "version": "v1.27.47",
                "payload": payload,
            }],
            "sent_at": sent_at,
        });
        if !auth_token.is_empty() {
            if let Some(obj) = envelope.as_object_mut() {
                obj.insert(
                    "auth_token".to_string(),
                    serde_json::Value::String(auth_token),
                );
            }
        }

        let _ = self.post_eventgateway_json(&envelope).await?;
        Ok(())
    }

    /// Official SoundCloud Recently Played contexts (`/me/play-history/contexts`) returning
    /// recently played playlists, albums, system-playlists, stations, and profiles.
    #[allow(dead_code)]
    pub async fn get_recently_played_contexts(
        &self,
    ) -> Result<CollectionResponse<PlayHistoryContextItem>> {
        if !self.is_authenticated() {
            return Ok(CollectionResponse::default());
        }
        self.api_get_json(
            "/me/play-history/contexts",
            &[
                ("limit", "15".to_string()),
                ("linked_partitioning", "1".to_string()),
            ],
        )
        .await
    }

    /// Combined Recently Played row matching `soundcloud.com` Home: merges `/me/play-history/contexts`
    /// (playlists, albums, system playlists, stations) with `/me/play-history/tracks` in reverse
    /// chronological order without duplicates.
    #[allow(dead_code)]
    pub async fn get_recently_played_home(&self) -> Result<Vec<HomeCardItem>> {
        if !self.is_authenticated() {
            return Ok(Vec::new());
        }
        let (contexts_res, tracks_res) = tokio::join!(
            self.get_recently_played_contexts(),
            self.get_play_history(),
        );
        let contexts = contexts_res.map(|c| c.collection).unwrap_or_default();
        let tracks = tracks_res.map(|c| c.collection).unwrap_or_default();
        Ok(merge_recently_played_items(contexts, tracks, 20))
    }

    pub async fn get_notifications(&self) -> Result<CollectionResponse<NotificationActivity>> {
        self.api_get_json(
            "/me/activities/all/own",
            &[("limit", "30".to_string())],
        )
        .await
    }

    pub async fn get_my_like_ids(&self, user_id: u64) -> Result<HashSet<u64>> {
        #[derive(serde::Deserialize)]
        struct IdsResp {
            #[serde(default)]
            collection: Vec<u64>,
        }
        let resp: IdsResp = self
            .api_get_json(
                &format!("/users/{}/track_likes/ids", user_id),
                &[("limit", "5000".to_string())],
            )
            .await?;
        Ok(resp.collection.into_iter().collect())
    }

    pub async fn get_my_repost_ids(&self, user_id: u64) -> Result<HashSet<u64>> {
        #[derive(serde::Deserialize)]
        struct IdsResp {
            #[serde(default)]
            collection: Vec<u64>,
        }
        let resp: IdsResp = self
            .api_get_json(
                &format!("/users/{}/track_reposts/ids", user_id),
                &[("limit", "5000".to_string())],
            )
            .await?;
        Ok(resp.collection.into_iter().collect())
    }

    pub async fn get_my_following_ids(&self) -> Result<HashSet<u64>> {
        #[derive(serde::Deserialize)]
        struct IdsResp {
            #[serde(default)]
            collection: Vec<u64>,
        }
        let resp: IdsResp = self
            .api_get_json("/me/followings/ids", &[("limit", "5000".to_string())])
            .await?;
        Ok(resp.collection.into_iter().collect())
    }

    pub async fn set_track_like(&self, user_id: u64, track_id: u64, liked: bool) -> Result<()> {
        let path = format!("/users/{}/track_likes/{}", user_id, track_id);
        if liked {
            self.api_put_empty(&path).await
        } else {
            self.api_delete(&path).await
        }
    }

    pub async fn set_track_repost(
        &self,
        user_id: u64,
        track_id: u64,
        reposted: bool,
    ) -> Result<()> {
        // Official soundcloud.com uses `PUT/DELETE /me/track_reposts/:id` (`soundRepostsCreate`/`Delete`)
        let primary = format!("/me/track_reposts/{}", track_id);
        let res = if reposted {
            self.api_put_empty(&primary).await
        } else {
            self.api_delete(&primary).await
        };
        if res.is_ok() {
            return Ok(());
        }
        let fallback = format!("/users/{}/track_reposts/{}", user_id, track_id);
        if reposted {
            self.api_put_empty(&fallback).await
        } else {
            self.api_delete(&fallback).await
        }
    }

    pub async fn set_playlist_like(
        &self,
        user_id: u64,
        playlist_id: u64,
        liked: bool,
    ) -> Result<()> {
        let path = format!("/users/{}/playlist_likes/{}", user_id, playlist_id);
        if liked {
            self.api_put_empty(&path).await
        } else {
            self.api_delete(&path).await
        }
    }

    pub async fn set_follow(&self, target_user_id: u64, follow: bool) -> Result<()> {
        let path = format!("/me/followings/{}", target_user_id);
        if follow {
            self.api_put_empty(&path).await
        } else {
            self.api_delete(&path).await
        }
    }

    pub async fn create_playlist(
        &self,
        title: &str,
        is_public: bool,
        track_ids: &[u64],
    ) -> Result<Playlist> {
        #[derive(serde::Serialize)]
        struct Inner<'a> {
            title: &'a str,
            sharing: &'a str,
            tracks: &'a [u64],
        }
        #[derive(serde::Serialize)]
        struct Body<'a> {
            playlist: Inner<'a>,
        }
        self.api_post_json(
            "/playlists",
            &Body {
                playlist: Inner {
                    title,
                    sharing: if is_public { "public" } else { "private" },
                    tracks: track_ids,
                },
            },
        )
        .await
    }

    pub async fn update_playlist_tracks(
        &self,
        playlist_id: u64,
        track_ids: &[u64],
    ) -> Result<Playlist> {
        #[derive(serde::Serialize)]
        struct Inner<'a> {
            tracks: &'a [u64],
        }
        #[derive(serde::Serialize)]
        struct Body<'a> {
            playlist: Inner<'a>,
        }
        self.api_put_json(
            &format!("/playlists/{}", playlist_id),
            &Body {
                playlist: Inner { tracks: track_ids },
            },
        )
        .await
    }

    pub async fn delete_playlist(&self, playlist_id: u64) -> Result<()> {
        self.api_delete(&format!("/playlists/{}", playlist_id))
            .await
    }
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct PlayHistoryPostPayload {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_urn: Option<String>,
    pub track_urn: String,
}

pub(crate) fn canonical_track_urn(track: &Track) -> String {
    if track.id != 0 {
        return format!("soundcloud:tracks:{}", track.id);
    }
    track
        .urn
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| "soundcloud:tracks:0".to_string())
}

pub(crate) fn build_play_history_payload(
    track: &Track,
    context_urn: Option<&str>,
) -> PlayHistoryPostPayload {
    PlayHistoryPostPayload {
        context_urn: context_urn
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        track_urn: canonical_track_urn(track),
    }
}

/// Context metadata attached to every official SoundCloud EventGateway `audio` event.
#[derive(Debug, Clone, Default)]
pub struct AudioEventContext {
    pub context_urn: Option<String>,
    pub playlist_position: Option<usize>,
    pub queue_id: Option<String>,
    pub queue_source_id: Option<String>,
    pub page_name: Option<String>,
    pub page_urn: Option<String>,
    pub source: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct AudioTelemetryPayload {
    pub anonymous_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analytics_id: Option<String>,
    pub session_id: String,
    pub client_id: u64,
    pub ts: u64,
    pub url: String,
    pub app_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    pub action: String,
    pub track: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_owner: Option<String>,
    pub track_length: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_authorization: Option<String>,
    pub playhead_position: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_playlist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_position: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_source_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_urn: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub protocol: &'static str,
    pub player_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    pub quality: &'static str,
    pub audio_quality_mode: &'static str,
    pub app_state: &'static str,
    pub trigger: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monetization_model: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct AudioTelemetryEvent {
    pub event: &'static str,
    pub version: &'static str,
    pub payload: AudioTelemetryPayload,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct AudioTelemetryEnvelope {
    pub events: Vec<AudioTelemetryEvent>,
    pub sent_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_token: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_audio_event_payload(
    track: &Track,
    user_id: Option<u64>,
    action: &str,
    playhead_ms: u64,
    event_ctx: &AudioEventContext,
    trigger: &str,
    explicit_pause_reason: Option<&'static str>,
    anonymous_id: &str,
    analytics_id: Option<&str>,
    session_id: &str,
    app_version: &str,
    ts_ms: u64,
    sent_at: String,
    auth_token: Option<String>,
) -> AudioTelemetryEnvelope {
    let urn = canonical_track_urn(track);
    let is_hq = track.has_hq_transcoding();
    let quality = if is_hq { "hq" } else { "sq" };
    let audio_quality_mode = if is_hq { "high" } else { "standard" };
    let (protocol, player_type, preset) = track
        .media
        .as_ref()
        .and_then(|m| {
            m.transcodings
                .iter()
                .find(|t| !t.snipped)
                .or_else(|| m.transcodings.first())
        })
        .map(|tc| {
            let raw_proto = tc.format.protocol.to_ascii_lowercase();
            let (proto, ptype) = if raw_proto == "progressive" || raw_proto == "http" {
                ("http", "MaestroHTML5")
            } else if raw_proto.contains("encrypted") {
                ("encrypted-hls", "MaestroHLSMSE")
            } else {
                ("hls", "MaestroHLSMSE")
            };
            let pr = (!tc.preset.trim().is_empty()).then(|| tc.preset.clone());
            (proto, ptype, pr)
        })
        .unwrap_or(("hls", "MaestroHLSMSE", None));

    // Exact soundcloud.com `trackAudioEvent` behavior (`D = p.playlist ? M.getUrn() : null`,
    // `U = M ? M.getSoundIndex(p) : null`): regular playlists populate `in_playlist`, while
    // system playlists populate `playlist_position` + `source` + `page_urn`.
    let ctx_urn_trimmed = event_ctx
        .context_urn
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let in_playlist = ctx_urn_trimmed
        .filter(|s| s.starts_with("soundcloud:playlists:"))
        .map(str::to_string);
    let playlist_position = if ctx_urn_trimmed
        .map(|s| {
            s.starts_with("soundcloud:playlists:") || s.starts_with("soundcloud:system-playlists:")
        })
        .unwrap_or(false)
    {
        event_ctx.playlist_position
    } else {
        None
    };
    let track_owner = track
        .user
        .as_ref()
        .filter(|u| u.id != 0)
        .map(|u| format!("soundcloud:users:{}", u.id));
    let user = user_id
        .filter(|&id| id != 0)
        .map(|id| format!("soundcloud:users:{}", id));
    let page_url = track
        .permalink_url
        .as_deref()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or("https://soundcloud.com/")
        .to_string();
    let track_authorization = if action == "play" {
        track.track_authorization.clone()
    } else {
        None
    };
    // Exact soundcloud.com pause_reason helper: explicit reason (`track_finished`, `skip`,
    // `end_of_content`, `pause`), falling back to `pause` when userInitiated && action == "pause".
    let pause_reason = if action == "pause" {
        explicit_pause_reason.or_else(|| (trigger == "manual").then_some("pause"))
    } else {
        None
    };

    AudioTelemetryEnvelope {
        events: vec![AudioTelemetryEvent {
            event: "audio",
            version: "v1.27.47",
            payload: AudioTelemetryPayload {
                anonymous_id: anonymous_id.to_string(),
                analytics_id: analytics_id
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                session_id: session_id.to_string(),
                client_id: super::SC_WEB_CLIENT_APPLICATION_ID,
                ts: ts_ms,
                url: page_url,
                app_version: app_version.to_string(),
                user,
                action: action.to_string(),
                track: urn,
                track_owner,
                track_length: track.effective_duration_ms(),
                track_authorization,
                playhead_position: playhead_ms,
                in_playlist,
                playlist_position,
                queue_id: event_ctx.queue_id.clone(),
                queue_source_id: event_ctx.queue_source_id.clone(),
                page_name: event_ctx.page_name.clone(),
                page_urn: event_ctx.page_urn.clone(),
                source: event_ctx.source.clone(),
                protocol,
                player_type,
                preset,
                quality,
                audio_quality_mode,
                app_state: "foreground",
                trigger: trigger.to_string(),
                pause_reason,
                policy: track.policy.clone(),
                monetization_model: track.monetization_model.clone(),
            },
        }],
        sent_at,
        auth_token,
    }
}

/// Detects stub track objects inside `/mixed-selections` (`{"kind":"track","id":123}` without title/user).
fn extract_stub_track_id(val: &serde_json::Value) -> Option<u64> {
    let obj = val.as_object()?;
    let kind = obj
        .get("kind")
        .and_then(|v| v.as_str())
        .or_else(|| obj.get("type").and_then(|v| v.as_str()));
    if kind != Some("track") {
        return None;
    }
    let id = obj.get("id").and_then(|v| v.as_u64())?;
    if id == 0 {
        return None;
    }
    let title_empty = obj
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().is_empty())
        .unwrap_or(true);
    let user_missing = obj.get("user").map(|v| v.is_null()).unwrap_or(true);
    if title_empty && user_missing {
        Some(id)
    } else {
        None
    }
}

/// Extracts a numeric playlist ID if `raw` is a pure integer or `soundcloud:playlists:<id>`.
pub(crate) fn extract_numeric_playlist_id(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if let Ok(id) = trimmed.parse::<u64>() {
        if id != 0 {
            return Some(id);
        }
    }
    if let Some(rest) = trimmed.strip_prefix("soundcloud:playlists:") {
        if let Ok(id) = rest.parse::<u64>() {
            if id != 0 {
                return Some(id);
            }
        }
    }
    None
}

/// Normalizes a raw URN, percent-encoded URN, or full URL for `/system-playlists/{urn}`.
pub(crate) fn normalize_system_playlist_path(raw: &str, encode_colons: bool) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    let clean = trimmed
        .trim_start_matches("/system-playlists/")
        .trim_start_matches("system-playlists/")
        .trim_start_matches('/');
    let already_encoded = clean.contains("%3A") || clean.contains("%3a");
    let segment = if encode_colons && !already_encoded {
        clean
            .replace('%', "%25")
            .replace(':', "%3A")
            .replace(' ', "%20")
            .replace('#', "%23")
            .replace('?', "%3F")
    } else if !already_encoded {
        clean
            .replace(' ', "%20")
            .replace('#', "%23")
            .replace('?', "%3F")
    } else {
        clean.to_string()
    };
    format!("/system-playlists/{}", segment)
}

/// Merges `/me/play-history/contexts` and `/me/play-history/tracks` by `played_at` descending,
/// deduplicating playlists/tracks cleanly for Home's Recently Played row.
pub(crate) fn merge_recently_played_items(
    contexts: Vec<PlayHistoryContextItem>,
    tracks: Vec<PlayHistoryItem>,
    limit: usize,
) -> Vec<HomeCardItem> {
    let mut entries: Vec<(u64, usize, HomeCardItem)> = Vec::new();
    let mut seq = 0usize;

    for ctx in contexts {
        let ts = ctx.played_at.unwrap_or(0);
        if let Some(item) = ctx.to_home_item() {
            entries.push((ts, seq, item));
            seq += 1;
        }
    }
    for item in tracks {
        let ts = item.played_at.unwrap_or(0);
        if let Some(tr) = item.track {
            if tr.id != 0 || !tr.title.trim().is_empty() {
                entries.push((ts, seq, HomeCardItem::Track(tr)));
                seq += 1;
            }
        }
    }

    // Sort newest first; preserve original order when timestamps are equal or absent
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (_, _, item) in entries {
        if seen.insert(item.dedup_key()) {
            out.push(item);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_playlist_path_handles_raw_encoded_and_urls() {
        let raw = "soundcloud:system-playlists:personalized-tracks::12345";
        assert_eq!(
            normalize_system_playlist_path(raw, false),
            "/system-playlists/soundcloud:system-playlists:personalized-tracks::12345"
        );
        assert_eq!(
            normalize_system_playlist_path(raw, true),
            "/system-playlists/soundcloud%3Asystem-playlists%3Apersonalized-tracks%3A%3A12345"
        );
        let pre_encoded = "soundcloud%3Asystem-playlists%3Adaily-drops";
        assert_eq!(
            normalize_system_playlist_path(pre_encoded, true),
            "/system-playlists/soundcloud%3Asystem-playlists%3Adaily-drops"
        );
        let full = "https://api-v2.soundcloud.com/system-playlists/soundcloud:system-playlists:charts-top:all-music:us";
        assert_eq!(normalize_system_playlist_path(full, true), full);
        assert_eq!(extract_numeric_playlist_id("soundcloud:playlists:98765"), Some(98765));
        assert_eq!(extract_numeric_playlist_id("98765"), Some(98765));
        assert_eq!(extract_numeric_playlist_id(raw), None);
    }

    #[test]
    fn merge_recently_played_orders_by_timestamp_and_deduplicates() {
        let ctx_pl: PlayHistoryContextItem = serde_json::from_value(serde_json::json!({
            "played_at": 2000,
            "type": "system-playlist",
            "system-playlist": {
                "id": "soundcloud:system-playlists:daily-drops::user1",
                "title": "Daily Drops",
                "kind": "system-playlist"
            }
        }))
        .unwrap();

        let tr1: PlayHistoryItem = serde_json::from_value(serde_json::json!({
            "played_at": 3000,
            "track": { "id": 101, "title": "Newest Track" }
        }))
        .unwrap();

        let tr1_dup: PlayHistoryItem = serde_json::from_value(serde_json::json!({
            "played_at": 1000,
            "track": { "id": 101, "title": "Newest Track" }
        }))
        .unwrap();

        let tr2: PlayHistoryItem = serde_json::from_value(serde_json::json!({
            "played_at": 1500,
            "track": { "id": 202, "title": "Older Track" }
        }))
        .unwrap();

        let merged = merge_recently_played_items(vec![ctx_pl], vec![tr1, tr1_dup, tr2], 10);
        assert_eq!(merged.len(), 3);
        assert!(matches!(&merged[0], HomeCardItem::Track(t) if t.id == 101));
        assert!(matches!(&merged[1], HomeCardItem::Playlist(p) if p.title == "Daily Drops"));
        assert!(matches!(&merged[2], HomeCardItem::Track(t) if t.id == 202));
    }

    #[test]
    fn official_play_history_and_audio_telemetry_payloads_match_soundcloud_schema() {
        let track = Track {
            id: 987654321,
            duration: 185_000,
            permalink_url: Some("https://soundcloud.com/artist/song".to_string()),
            policy: Some("ALLOW".to_string()),
            monetization_model: Some("NOT_APPLICABLE".to_string()),
            track_authorization: Some("auth_token_123".to_string()),
            user: Some(User {
                id: 777,
                username: "artist".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };

        let ph = build_play_history_payload(&track, Some("soundcloud:playlists:555"));
        let ph_json = serde_json::to_value(&ph).unwrap();
        assert_eq!(ph_json["track_urn"], "soundcloud:tracks:987654321");
        assert_eq!(ph_json["context_urn"], "soundcloud:playlists:555");
        assert!(ph_json.get("played_at").is_none());

        let ph_no_ctx = build_play_history_payload(&track, None);
        let ph_no_ctx_json = serde_json::to_value(&ph_no_ctx).unwrap();
        assert_eq!(ph_no_ctx_json["track_urn"], "soundcloud:tracks:987654321");
        assert!(ph_no_ctx_json.get("context_urn").is_none());
        assert!(ph_no_ctx_json.get("played_at").is_none());

        let ev_ctx = AudioEventContext {
            context_urn: Some("soundcloud:system-playlists:personalized-tracks::4242".to_string()),
            playlist_position: Some(3),
            queue_id: Some("q-1111".to_string()),
            queue_source_id: Some("qs-2222".to_string()),
            page_name: Some("home".to_string()),
            page_urn: Some("soundcloud:system-playlists:personalized-tracks::4242".to_string()),
            source: Some("more-of-what-you-like".to_string()),
        };
        let ev = build_audio_event_payload(
            &track,
            Some(4242),
            "play",
            0,
            &ev_ctx,
            "manual",
            None,
            "111111-222222-333333-444444",
            Some("analytics-uuid-9999"),
            "11111111-2222-4333-8444-555555555555",
            "1798453537",
            1_735_000_000_000,
            "2026-12-29T15:38:00.000Z".to_string(),
            Some("oauth_tok".to_string()),
        );
        let ev_json = serde_json::to_value(&ev).unwrap();
        assert_eq!(ev_json["sent_at"], "2026-12-29T15:38:00.000Z");
        assert_eq!(ev_json["auth_token"], "oauth_tok");
        assert_eq!(ev_json["events"][0]["event"], "audio");
        assert_eq!(ev_json["events"][0]["version"], "v1.27.47");
        assert_eq!(ev_json["events"][0]["payload"]["client_id"], 46941);
        assert_eq!(
            ev_json["events"][0]["payload"]["analytics_id"],
            "analytics-uuid-9999"
        );
        assert_eq!(
            ev_json["events"][0]["payload"]["session_id"],
            "11111111-2222-4333-8444-555555555555"
        );
        assert_eq!(ev_json["events"][0]["payload"]["queue_id"], "q-1111");
        assert_eq!(ev_json["events"][0]["payload"]["queue_source_id"], "qs-2222");
        assert_eq!(ev_json["events"][0]["payload"]["page_name"], "home");
        assert_eq!(ev_json["events"][0]["payload"]["source"], "more-of-what-you-like");
        assert_eq!(ev_json["events"][0]["payload"]["playlist_position"], 3);
        assert_eq!(ev_json["events"][0]["payload"]["player_type"], "MaestroHLSMSE");
        assert_eq!(ev_json["events"][0]["payload"]["protocol"], "hls");
        assert_eq!(ev_json["events"][0]["payload"]["action"], "play");
        assert_eq!(ev_json["events"][0]["payload"]["track"], "soundcloud:tracks:987654321");
        assert_eq!(ev_json["events"][0]["payload"]["track_owner"], "soundcloud:users:777");
        assert_eq!(ev_json["events"][0]["payload"]["user"], "soundcloud:users:4242");
        assert!(
            ev_json["events"][0]["payload"].get("in_playlist").is_none(),
            "system playlists belong in source/page_urn, not in_playlist"
        );
        assert_eq!(ev_json["events"][0]["payload"]["playhead_position"], 0);
        assert_eq!(ev_json["events"][0]["payload"]["track_length"], 185_000);
        assert_eq!(ev_json["events"][0]["payload"]["track_authorization"], "auth_token_123");

        let pause_ev = build_audio_event_payload(
            &track,
            Some(4242),
            "pause",
            185_000,
            &AudioEventContext::default(),
            "auto",
            Some("track_finished"),
            "111111-222222-333333-444444",
            Some("analytics-uuid-9999"),
            "11111111-2222-4333-8444-555555555555",
            "1798453537",
            1_735_000_005_000,
            "2026-12-29T15:38:05.000Z".to_string(),
            None,
        );
        let pause_json = serde_json::to_value(&pause_ev).unwrap();
        assert!(pause_json["events"][0]["payload"].get("track_authorization").is_none());
        assert_eq!(
            pause_json["events"][0]["payload"]["pause_reason"],
            "track_finished"
        );
    }

    #[test]
    fn track_playlists_and_albums_paths_match_official_v2_endpoints() {
        assert_eq!(
            track_playlists_path(123456, false),
            "/tracks/123456/playlists_without_albums"
        );
        assert_eq!(track_playlists_path(123456, true), "/tracks/123456/albums");
    }
}

pub(crate) fn track_playlists_path(track_id: u64, albums_only: bool) -> String {
    if albums_only {
        format!("/tracks/{}/albums", track_id)
    } else {
        format!("/tracks/{}/playlists_without_albums", track_id)
    }
}
