pub mod endpoints;
pub mod hls;

use crate::config::ProxyConfig;
use anyhow::{Context, Result, anyhow};
use base64::Engine as _;
use parking_lot::RwLock;
use rand::Rng as _;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue, ORIGIN, REFERER, USER_AGENT};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

pub const API_V2_BASE: &str = "https://api-v2.soundcloud.com";
pub const WEB_BASE: &str = "https://soundcloud.com";
pub const DEFAULT_APP_VERSION: &str = "1798453537";
pub const SC_WEB_CLIENT_APPLICATION_ID: u64 = 46941;
const EVENTGATEWAY_FALLBACK_URL: &str = "https://no9pldds1lmn3.soundcloud.com/me";

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

pub fn generate_anonymous_id() -> String {
    let mut rng = rand::rng();
    format!(
        "{}-{}-{}-{}",
        rng.random_range(100_000u32..1_000_000u32),
        rng.random_range(100_000u32..1_000_000u32),
        rng.random_range(100_000u32..1_000_000u32),
        rng.random_range(100_000u32..1_000_000u32),
    )
}

pub fn generate_uuid_v4() -> String {
    let mut b = [0u8; 16];
    rand::rng().fill(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

#[derive(Clone)]
pub struct SoundCloudClient {
    http: Arc<RwLock<reqwest::Client>>,
    client_id: Arc<RwLock<String>>,
    oauth_token: Arc<RwLock<String>>,
    app_version: Arc<RwLock<String>>,
    anonymous_id: Arc<RwLock<String>>,
    analytics_id: Arc<RwLock<Option<String>>>,
    session_id: Arc<String>,
}

impl SoundCloudClient {
    pub fn new(
        initial_client_id: String,
        oauth_token: String,
        proxy: &ProxyConfig,
        xray_socks_url: Option<&str>,
    ) -> Result<Self> {
        let http = Self::build_http_client(proxy, xray_socks_url)?;
        Ok(Self {
            http: Arc::new(RwLock::new(http)),
            client_id: Arc::new(RwLock::new(initial_client_id)),
            oauth_token: Arc::new(RwLock::new(oauth_token)),
            app_version: Arc::new(RwLock::new(DEFAULT_APP_VERSION.to_string())),
            anonymous_id: Arc::new(RwLock::new(generate_anonymous_id())),
            analytics_id: Arc::new(RwLock::new(None)),
            session_id: Arc::new(generate_uuid_v4()),
        })
    }

    pub fn build_http_client(
        proxy: &ProxyConfig,
        xray_socks_url: Option<&str>,
    ) -> Result<reqwest::Client> {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(BROWSER_UA));
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/json, text/javascript, */*; q=0.1"),
        );
        headers.insert(ORIGIN, HeaderValue::from_static(WEB_BASE));
        headers.insert(REFERER, HeaderValue::from_static("https://soundcloud.com/"));

        let mut builder = reqwest::Client::builder()
            .default_headers(headers)
            .cookie_store(true)
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(30))
            .pool_idle_timeout(Duration::from_secs(60));

        if let Some(socks) = xray_socks_url {
            let p = reqwest::Proxy::all(socks)
                .with_context(|| format!("Invalid Xray SOCKS URL: {}", socks))?;
            builder = builder.proxy(p);
        } else {
            let custom = proxy.custom_proxy_url.trim();
            if !custom.is_empty() {
                let p = reqwest::Proxy::all(custom)
                    .with_context(|| format!("Invalid proxy URL: {}", custom))?;
                builder = builder.proxy(p);
            } else if !proxy.use_system_proxy {
                builder = builder.no_proxy();
            }
        }

        builder.build().context("Failed to create HTTP client")
    }

    pub fn reconfigure_transport(
        &self,
        proxy: &ProxyConfig,
        xray_socks_url: Option<&str>,
    ) -> Result<()> {
        let new_http = Self::build_http_client(proxy, xray_socks_url)?;
        *self.http.write() = new_http;
        Ok(())
    }

    pub fn http(&self) -> reqwest::Client {
        self.http.read().clone()
    }

    pub fn set_oauth_token(&self, token: String) {
        let clean = token
            .trim()
            .trim_start_matches("OAuth ")
            .trim_start_matches("Bearer ")
            .trim_matches('"')
            .to_string();
        *self.oauth_token.write() = clean;
    }

    pub fn oauth_token(&self) -> String {
        self.oauth_token.read().clone()
    }

    pub fn is_authenticated(&self) -> bool {
        !self.oauth_token.read().trim().is_empty()
    }

    pub fn set_client_id(&self, cid: String) {
        *self.client_id.write() = cid.trim().to_string();
    }

    pub fn client_id(&self) -> String {
        self.client_id.read().clone()
    }

    pub fn app_version(&self) -> String {
        self.app_version.read().clone()
    }

    pub fn set_anonymous_id(&self, id: String) {
        let clean = id.trim();
        if !clean.is_empty() {
            *self.anonymous_id.write() = clean.to_string();
        }
    }

    pub fn anonymous_id(&self) -> String {
        self.anonymous_id.read().clone()
    }

    pub fn set_analytics_id(&self, id: Option<String>) {
        let clean = id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        *self.analytics_id.write() = clean;
    }

    pub fn analytics_id(&self) -> Option<String> {
        self.analytics_id.read().clone()
    }

    pub fn session_id(&self) -> &str {
        self.session_id.as_str()
    }

    /// Lightweight fetch of `https://soundcloud.com/` to keep `app_version` synced with live web.
    pub async fn sync_live_app_version(&self) -> Result<String> {
        let html = self
            .http()
            .get(WEB_BASE)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        if let Some(idx) = html.find("__sc_version=\"") {
            let rest = &html[idx + "__sc_version=\"".len()..];
            if let Some(end) = rest.find('"') {
                let ver = &rest[..end];
                if !ver.is_empty() && ver.chars().all(|c| c.is_ascii_alphanumeric()) {
                    *self.app_version.write() = ver.to_string();
                    tracing::info!("Synced live SoundCloud app_version={}", ver);
                    return Ok(ver.to_string());
                }
            }
        }
        Ok(self.app_version())
    }

    /// Ensures a valid public `client_id` is available by scraping official `soundcloud.com` JS bundles if needed.
    pub async fn ensure_client_id(&self) -> Result<String> {
        let current = self.client_id();
        if !current.is_empty() {
            return Ok(current);
        }
        self.refresh_client_id().await
    }

    /// Fetches `https://soundcloud.com` and discovers the active public `client_id` & `app_version`.
    pub async fn refresh_client_id(&self) -> Result<String> {
        let http = self.http();
        let html = http
            .get(WEB_BASE)
            .send()
            .await
            .context("Failed to connect to soundcloud.com (check VPN/Proxy in Settings)")?
            .error_for_status()
            .context("soundcloud.com returned error status")?
            .text()
            .await?;

        // Extract app_version if present: window.__sc_version="173..."
        if let Some(idx) = html.find("__sc_version=\"") {
            let rest = &html[idx + "__sc_version=\"".len()..];
            if let Some(end) = rest.find('"') {
                let ver = &rest[..end];
                if !ver.is_empty() && ver.chars().all(|c| c.is_ascii_alphanumeric()) {
                    *self.app_version.write() = ver.to_string();
                }
            }
        }

        // Collect all a-v2.sndcdn.com/assets/*.js script URLs
        let mut scripts = Vec::new();
        let mut cursor = html.as_str();
        while let Some(pos) = cursor.find("https://a-v2.sndcdn.com/assets/") {
            let sub = &cursor[pos..];
            if let Some(end) = sub.find('"') {
                let candidate = &sub[..end];
                if candidate.ends_with(".js") {
                    scripts.push(candidate.to_string());
                }
                cursor = &sub[end..];
            } else {
                break;
            }
        }

        // Scan scripts from the end (client_id is typically in the last couple of app bundles)
        for script_url in scripts.into_iter().rev().take(12) {
            if let Ok(resp) = http.get(&script_url).send().await {
                if let Ok(js) = resp.text().await {
                    if let Some(cid) = extract_client_id_from_js(&js) {
                        self.set_client_id(cid.clone());
                        return Ok(cid);
                    }
                }
            }
        }

        Err(anyhow!(
            "Could not discover SoundCloud client_id from soundcloud.com assets. You can enter a client_id manually in Settings."
        ))
    }

    /// Attaches OAuth header if user is logged in.
    pub fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let token = self.oauth_token();
        if !token.is_empty() {
            req.header(AUTHORIZATION, format!("OAuth {}", token))
        } else {
            req
        }
    }

    /// Performs an authenticated/public GET request to SoundCloud API v2 with automatic `client_id` injection & 401 refresh.
    pub async fn api_get_json<T: serde::de::DeserializeOwned>(
        &self,
        path_or_url: &str,
        extra_params: &[(&str, String)],
    ) -> Result<T> {
        let mut cid = self.ensure_client_id().await?;
        let mut attempt = 0;

        loop {
            attempt += 1;
            let mut url = if path_or_url.starts_with("http://") || path_or_url.starts_with("https://") {
                url::Url::parse(path_or_url)?
            } else {
                url::Url::parse(&format!("{}{}", API_V2_BASE, path_or_url))?
            };

            let has_client_id = url_has_param(&url, "client_id");
            let has_app_version = url_has_param(&url, "app_version");
            let has_app_locale = url_has_param(&url, "app_locale");

            {
                let mut pairs = url.query_pairs_mut();
                if !has_client_id {
                    pairs.append_pair("client_id", &cid);
                }
                if !has_app_version {
                    pairs.append_pair("app_version", &self.app_version());
                }
                if !has_app_locale {
                    pairs.append_pair("app_locale", "en");
                }
                for (k, v) in extra_params {
                    pairs.append_pair(k, v);
                }
            }

            let req = self.apply_auth(self.http().get(url.clone()));
            let resp = req
                .send()
                .await
                .with_context(|| format!("Network error requesting {}", path_or_url))?;

            let status = resp.status();
            if status == reqwest::StatusCode::UNAUTHORIZED && attempt == 1 {
                // Retry once after refreshing public client_id
                if let Ok(new_cid) = self.refresh_client_id().await {
                    cid = new_cid;
                    continue;
                }
            }

            if !status.is_success() {
                let body = resp.text().await.unwrap_or_default();
                let snippet: String = body.chars().take(240).collect();
                return Err(anyhow!("SoundCloud API {} ({}): {}", status, path_or_url, snippet));
            }

            let bytes = resp.bytes().await?;
            let parsed = serde_json::from_slice::<T>(&bytes)
                .with_context(|| format!("Failed to parse SoundCloud JSON from {}", path_or_url))?;
            return Ok(parsed);
        }
    }

    pub async fn api_put_empty(&self, path: &str) -> Result<()> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in required for this action"));
        }
        let cid = self.ensure_client_id().await?;
        let mut url = url::Url::parse(&format!("{}{}", API_V2_BASE, path))?;
        url.query_pairs_mut()
            .append_pair("client_id", &cid)
            .append_pair("app_version", &self.app_version());
        let resp = self.apply_auth(self.http().put(url)).send().await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("PUT {} failed ({}): {}", path, status, text));
        }
        Ok(())
    }

    pub async fn api_delete(&self, path: &str) -> Result<()> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in required for this action"));
        }
        let cid = self.ensure_client_id().await?;
        let mut url = url::Url::parse(&format!("{}{}", API_V2_BASE, path))?;
        url.query_pairs_mut()
            .append_pair("client_id", &cid)
            .append_pair("app_version", &self.app_version());
        let resp = self.apply_auth(self.http().delete(url)).send().await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("DELETE {} failed ({}): {}", path, status, text));
        }
        Ok(())
    }

    pub async fn api_post_json<B: serde::Serialize, T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in required for this action"));
        }
        let cid = self.ensure_client_id().await?;
        let mut url = url::Url::parse(&format!("{}{}", API_V2_BASE, path))?;
        url.query_pairs_mut()
            .append_pair("client_id", &cid)
            .append_pair("app_version", &self.app_version())
            .append_pair("app_locale", "en");
        let resp = self.apply_auth(self.http().post(url)).json(body).send().await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("POST {} failed ({}): {}", path, status, text));
        }
        Ok(resp.json().await?)
    }

    /// Sends an authenticated POST JSON payload to SoundCloud API v2 expecting any 2xx response
    /// (including `201 Created` and `204 No Content` with an empty body).
    pub async fn api_post_json_empty<B: serde::Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<reqwest::StatusCode> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in required for this action"));
        }
        let raw_json = serde_json::to_string(body)?;
        let mut cid = self.ensure_client_id().await?;
        for attempt in 1..=2 {
            let mut url = url::Url::parse(&format!("{}{}", API_V2_BASE, path))?;
            url.query_pairs_mut()
                .append_pair("client_id", &cid)
                .append_pair("app_version", &self.app_version())
                .append_pair("app_locale", "en");
            let resp = self
                .apply_auth(self.http().post(url))
                .header(CONTENT_TYPE, "application/json; charset=UTF-8")
                .body(raw_json.clone())
                .send()
                .await?;
            let status = resp.status();
            if (status == reqwest::StatusCode::UNAUTHORIZED
                || status == reqwest::StatusCode::FORBIDDEN)
                && attempt == 1
            {
                tracing::warn!(
                    "POST {} returned HTTP {} on attempt 1; refreshing client_id & app_version",
                    path,
                    status
                );
                if let Ok(new_cid) = self.refresh_client_id().await {
                    cid = new_cid;
                    continue;
                }
            }
            if !status.is_success() {
                let text = resp.text().await.unwrap_or_default();
                let snippet: String = text.chars().take(240).collect();
                return Err(anyhow!("POST {} failed ({}): {}", path, status, snippet));
            }
            return Ok(status);
        }
        Err(anyhow!("POST {} failed after retry", path))
    }

    /// Sends official playback telemetry events to SoundCloud's EventGateway endpoint
    /// (`POST https://api-v2.soundcloud.com/me`, matching the live `soundcloud.com` web client,
    /// with fallback to `https://no9pldds1lmn3.soundcloud.com/me`).
    pub async fn post_eventgateway_json<B: serde::Serialize>(&self, body: &B) -> Result<reqwest::StatusCode> {
        let raw_json = serde_json::to_string(body)?;
        let mut cid = self.ensure_client_id().await?;
        let app_ver = self.app_version();

        for attempt in 1..=2 {
            let mut url = url::Url::parse(&format!("{}/me", API_V2_BASE))?;
            url.query_pairs_mut()
                .append_pair("client_id", &cid)
                .append_pair("app_version", &app_ver)
                .append_pair("app_locale", "en");

            let resp = self
                .http()
                .post(url)
                .header(CONTENT_TYPE, "text/plain;charset=UTF-8")
                .body(raw_json.clone())
                .send()
                .await;

            match resp {
                Ok(r) => {
                    let status = r.status();
                    if status == reqwest::StatusCode::UNAUTHORIZED && attempt == 1 {
                        if let Ok(new_cid) = self.refresh_client_id().await {
                            cid = new_cid;
                            continue;
                        }
                    }
                    if status.is_success() {
                        return Ok(status);
                    }
                    let txt = r.text().await.unwrap_or_default();
                    let snippet: String = txt.chars().take(200).collect();
                    tracing::warn!(
                        "EventGateway POST /me returned {} ({}), trying fallback collector",
                        status,
                        snippet
                    );
                    break;
                }
                Err(e) => {
                    tracing::warn!("EventGateway POST /me network error: {}, trying fallback", e);
                    break;
                }
            }
        }

        // Fallback to SoundCloud's dedicated EventGateway tracking collector
        let mut fallback = url::Url::parse(EVENTGATEWAY_FALLBACK_URL)?;
        fallback
            .query_pairs_mut()
            .append_pair("client_id", &cid)
            .append_pair("app_version", &app_ver)
            .append_pair("app_locale", "en");
        let resp = self
            .http()
            .post(fallback)
            .header(CONTENT_TYPE, "text/plain;charset=UTF-8")
            .body(raw_json)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let txt = resp.text().await.unwrap_or_default();
            let snippet: String = txt.chars().take(200).collect();
            return Err(anyhow!("EventGateway POST returned {}: {}", status, snippet));
        }
        Ok(status)
    }

    pub async fn api_put_json<B: serde::Serialize, T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in required for this action"));
        }
        let cid = self.ensure_client_id().await?;
        let mut url = url::Url::parse(&format!("{}{}", API_V2_BASE, path))?;
        url.query_pairs_mut()
            .append_pair("client_id", &cid)
            .append_pair("app_version", &self.app_version());
        let resp = self.apply_auth(self.http().put(url)).json(body).send().await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("PUT {} failed ({}): {}", path, status, text));
        }
        Ok(resp.json().await?)
    }

    /// Official SoundCloud OAuth 2.1 PKCE helper for developer-registered apps.
    #[allow(dead_code)]
    pub fn generate_pkce_pair() -> (String, String) {
        let mut bytes = [0u8; 32];
        rand::rng().fill(&mut bytes);
        let verifier = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let digest = Sha256::digest(verifier.as_bytes());
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
        (verifier, challenge)
    }

    #[allow(dead_code)]
    pub fn build_official_oauth_url(
        oauth_client_id: &str,
        redirect_uri: &str,
        code_challenge: &str,
        state: &str,
    ) -> Result<String> {
        let mut url = url::Url::parse("https://secure.soundcloud.com/authorize")?;
        url.query_pairs_mut()
            .append_pair("client_id", oauth_client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("code_challenge", code_challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", state);
        Ok(url.to_string())
    }

    #[allow(dead_code)]
    pub async fn exchange_official_oauth_code_full(
        &self,
        oauth_client_id: &str,
        oauth_client_secret: &str,
        redirect_uri: &str,
        code_verifier: &str,
        code: &str,
    ) -> Result<OAuthTokenResponse> {
        let params = [
            ("grant_type", "authorization_code"),
            ("client_id", oauth_client_id),
            ("client_secret", oauth_client_secret),
            ("redirect_uri", redirect_uri),
            ("code_verifier", code_verifier),
            ("code", code),
        ];
        let resp = self
            .http()
            .post("https://secure.soundcloud.com/oauth/token")
            .form(&params)
            .send()
            .await?;
        if !resp.status().is_success() {
            let st = resp.status();
            let txt = resp.text().await.unwrap_or_default();
            return Err(anyhow!("OAuth 2.1 token exchange failed ({}): {}", st, txt));
        }
        Ok(resp.json().await?)
    }

    #[allow(dead_code)]
    pub async fn exchange_official_oauth_code(
        &self,
        oauth_client_id: &str,
        oauth_client_secret: &str,
        redirect_uri: &str,
        code_verifier: &str,
        code: &str,
    ) -> Result<String> {
        let tok = self
            .exchange_official_oauth_code_full(
                oauth_client_id,
                oauth_client_secret,
                redirect_uri,
                code_verifier,
                code,
            )
            .await?;
        Ok(tok.access_token)
    }

    #[allow(dead_code)]
    pub async fn refresh_official_oauth_token(
        &self,
        oauth_client_id: &str,
        oauth_client_secret: &str,
        refresh_token: &str,
    ) -> Result<OAuthTokenResponse> {
        let params = [
            ("grant_type", "refresh_token"),
            ("client_id", oauth_client_id),
            ("client_secret", oauth_client_secret),
            ("refresh_token", refresh_token),
        ];
        let resp = self
            .http()
            .post("https://secure.soundcloud.com/oauth/token")
            .form(&params)
            .send()
            .await?;
        if !resp.status().is_success() {
            let st = resp.status();
            let txt = resp.text().await.unwrap_or_default();
            return Err(anyhow!("OAuth 2.1 token refresh failed ({}): {}", st, txt));
        }
        Ok(resp.json().await?)
    }
}

#[derive(Debug, Clone, serde::Deserialize)]
#[allow(dead_code)]
pub struct OAuthTokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<u64>,
    pub token_type: Option<String>,
}

fn url_has_param(url: &url::Url, param: &str) -> bool {
    url.query_pairs().any(|(k, _)| k == param)
}

fn extract_client_id_from_js(js: &str) -> Option<String> {
    for pattern in ["client_id:\"", "client_id:'", "client_id="] {
        let mut slice = js;
        while let Some(pos) = slice.find(pattern) {
            let after = &slice[pos + pattern.len()..];
            let candidate: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if candidate.len() == 32 {
                return Some(candidate);
            }
            slice = after;
        }
    }
    None
}
