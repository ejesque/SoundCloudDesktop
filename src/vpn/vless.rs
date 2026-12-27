use anyhow::{Context, Result, anyhow};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct VlessNode {
    pub name: String,
    pub uuid: String,
    pub host: String,
    pub port: u16,
    pub encryption: String,
    pub flow: String,
    pub security: String,
    pub sni: String,
    pub fp: String,
    pub pbk: String,
    pub sid: String,
    pub spx: String,
    /// Post-quantum REALITY ML-DSA-65 verification key (`pqv` / `mldsa65Verify`).
    pub pqv: String,
    pub alpn: String,
    /// Kept for backwards compatibility when reading old config.json; NEVER emitted in Xray v26+.
    pub allow_insecure: bool,
    /// Xray v26+ TLS certificate SHA-256 pinning (`pcs` / `pinnedPeerCertSha256`).
    pub pcs: String,
    /// Xray v26+ TLS peer cert verification name (`vcn` / `verifyPeerCertByName`).
    pub vcn: String,
    pub network: String,
    pub path: String,
    pub ws_host: String,
    pub service_name: String,
    /// gRPC authority header (`authority`).
    pub authority: String,
    /// Mode for gRPC (`gun`/`multi`) or XHTTP (`auto`/`packet-up`/`stream-up`/`stream-one`).
    pub grpc_mode: String,
    pub header_type: String,
    /// Optional raw JSON string for XHTTP `extra` settings.
    pub extra: String,
    pub raw_uri: String,
}

#[allow(dead_code)]
impl VlessNode {
    pub fn display_label(&self) -> String {
        let sec = if self.security.trim().is_empty() {
            "none"
        } else {
            self.security.trim()
        };
        let net = if self.network.trim().is_empty() {
            "tcp"
        } else {
            self.network.trim()
        };
        let trimmed_name = self.name.trim();
        if !trimmed_name.is_empty() {
            format!("{} ({} / {})", trimmed_name, sec, net)
        } else {
            format!("{}:{} ({} / {})", self.clean_host(), self.port, sec, net)
        }
    }

    /// Returns the host address without surrounding IPv6 square brackets or whitespace.
    pub fn clean_host(&self) -> &str {
        strip_ipv6_brackets(self.host.trim())
    }

    /// Detects the ISO 3166-1 alpha-2 country code (e.g. `"de"`, `"nl"`, `"us"`) from this node's name.
    pub fn country_code(&self) -> Option<&'static str> {
        extract_country_code(&self.name)
    }

    /// Validates that required fields are present and well-formed before starting Xray-core.
    pub fn validate(&self) -> Result<()> {
        if self.uuid.trim().is_empty() {
            return Err(anyhow!("VLESS node UUID/id is empty"));
        }
        if self.clean_host().is_empty() {
            return Err(anyhow!("VLESS node host address is empty"));
        }
        if self.port == 0 {
            return Err(anyhow!("VLESS node port cannot be 0"));
        }
        if self.security.trim().eq_ignore_ascii_case("reality") {
            let pbk = normalize_reality_public_key(&self.pbk);
            if pbk.is_empty() {
                return Err(anyhow!("VLESS REALITY node is missing publicKey (pbk)"));
            }
            let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(&pbk)
                .map_err(|_| anyhow!("Invalid REALITY publicKey (pbk): not valid base64url"))?;
            if decoded.len() != 32 {
                return Err(anyhow!(
                    "Invalid REALITY publicKey (pbk): expected 32 bytes, got {}",
                    decoded.len()
                ));
            }
        }
        Ok(())
    }

    /// Updates this node in-place by parsing a raw `vless://` URI.
    pub fn update_from_uri(&mut self, uri: &str) -> Result<()> {
        let parsed = parse_single_vless_uri(uri)
            .ok_or_else(|| anyhow!("Invalid vless:// URI"))?;
        *self = parsed;
        Ok(())
    }

    /// Serializes this node back into a canonical `vless://` URI string.
    pub fn to_vless_uri(&self) -> String {
        let host = self.clean_host();
        let host_part = if host.contains(':') {
            format!("[{}]", host)
        } else {
            host.to_string()
        };

        let mut params: Vec<(&str, String)> = Vec::new();
        let enc = if self.encryption.trim().is_empty() {
            "none".to_string()
        } else {
            self.encryption.trim().to_string()
        };
        params.push(("encryption", enc));

        if !self.flow.trim().is_empty() {
            params.push(("flow", self.flow.trim().to_string()));
        }
        let sec = if self.security.trim().is_empty() {
            "none".to_string()
        } else {
            self.security.trim().to_string()
        };
        params.push(("security", sec));

        if !self.sni.trim().is_empty() {
            params.push(("sni", self.sni.trim().to_string()));
        }
        if !self.fp.trim().is_empty() {
            params.push(("fp", self.fp.trim().to_string()));
        }
        if !self.pbk.trim().is_empty() {
            params.push(("pbk", normalize_reality_public_key(&self.pbk)));
        }
        if !self.sid.trim().is_empty() {
            params.push(("sid", self.sid.trim().to_string()));
        }
        if !self.spx.trim().is_empty() {
            params.push(("spx", self.spx.trim().to_string()));
        }
        if !self.pqv.trim().is_empty() {
            params.push(("pqv", self.pqv.trim().to_string()));
        }
        if !self.alpn.trim().is_empty() {
            params.push(("alpn", self.alpn.trim().to_string()));
        }
        if !self.pcs.trim().is_empty() {
            params.push(("pcs", self.pcs.trim().to_string()));
        }
        if !self.vcn.trim().is_empty() {
            params.push(("vcn", self.vcn.trim().to_string()));
        }
        let net = if self.network.trim().is_empty() {
            "tcp".to_string()
        } else {
            self.network.trim().to_string()
        };
        params.push(("type", net));

        if !self.path.trim().is_empty() {
            params.push(("path", self.path.trim().to_string()));
        }
        if !self.ws_host.trim().is_empty() {
            params.push(("host", self.ws_host.trim().to_string()));
        }
        if !self.service_name.trim().is_empty() {
            params.push(("serviceName", self.service_name.trim().to_string()));
        }
        if !self.authority.trim().is_empty() {
            params.push(("authority", self.authority.trim().to_string()));
        }
        if !self.grpc_mode.trim().is_empty() {
            params.push(("mode", self.grpc_mode.trim().to_string()));
        }
        if !self.header_type.trim().is_empty() {
            params.push(("headerType", self.header_type.trim().to_string()));
        }
        if !self.extra.trim().is_empty() {
            params.push(("extra", self.extra.trim().to_string()));
        }

        let query = params
            .into_iter()
            .map(|(k, v)| format!("{}={}", k, percent_encode_component(&v)))
            .collect::<Vec<_>>()
            .join("&");

        let mut uri = format!(
            "vless://{}@{}:{}?{}",
            percent_encode_component(self.uuid.trim()),
            host_part,
            self.port,
            query
        );
        if !self.name.trim().is_empty() {
            uri.push('#');
            uri.push_str(&percent_encode_component(self.name.trim()));
        }
        uri
    }

    /// Generates an official Xray-core v26+ JSON config listening ONLY on `127.0.0.1:<local_socks_port>`.
    ///
    /// Uses Xray-core v26 flat VLESS outbound `settings` (`address`, `port`, `id`, `encryption`, `flow`
    /// directly under `settings`, because `settings.vnext` was removed in Xray v26), omits the removed
    /// `allowInsecure` flag, migrates removed `h2`/`http` transport to `xhttp` (`stream-one`), validates
    /// uTLS fingerprints, normalizes REALITY `publicKey`/`shortId`/`spiderX`, strips IPv6 brackets, and
    /// only emits `flow` when compatible with raw TCP + TLS/REALITY.
    pub fn to_xray_config(&self, local_socks_port: u16) -> Value {
        let host = self.clean_host();
        let net_raw = self.network.trim().to_ascii_lowercase();
        let migrated_from_h2 = matches!(net_raw.as_str(), "h2" | "http");
        let network = match net_raw.as_str() {
            "" | "tcp" | "raw" => "raw",
            "ws" | "websocket" => "ws",
            "grpc" => "grpc",
            "httpupgrade" => "httpupgrade",
            "xhttp" | "splithttp" | "h2" | "http" => "xhttp",
            "kcp" | "mkcp" => "kcp",
            _ => "raw",
        };

        let security = match self.security.trim().to_ascii_lowercase().as_str() {
            "reality" => "reality",
            "tls" | "xtls" => "tls",
            _ => "none",
        };

        let encryption = {
            let e = self.encryption.trim();
            if e.is_empty() { "none" } else { e }
        };

        // Xray-core v26+ flat VLESS outbound settings (settings.vnext was removed in v26)
        let mut settings = serde_json::Map::new();
        settings.insert("address".into(), json!(host));
        settings.insert("port".into(), json!(self.port));
        settings.insert("id".into(), json!(self.uuid.trim()));
        settings.insert("encryption".into(), json!(encryption));

        // XTLS Vision flow is ONLY valid over raw TCP + TLS or REALITY, and only supported flows are accepted.
        if network == "raw" && matches!(security, "reality" | "tls") {
            if let Some(valid_flow) = sanitize_vless_flow(&self.flow) {
                settings.insert("flow".into(), json!(valid_flow));
            }
        }

        let mut stream_settings = serde_json::Map::new();
        stream_settings.insert("network".into(), json!(network));
        stream_settings.insert("security".into(), json!(security));

        let fallback_sni = if !self.sni.trim().is_empty() {
            self.sni.trim()
        } else if !self.ws_host.trim().is_empty() {
            self.ws_host.trim()
        } else {
            host
        };

        if security == "reality" {
            let mut reality = serde_json::Map::new();
            let fp = sanitize_utls_fingerprint(&self.fp).unwrap_or("chrome");
            reality.insert("fingerprint".into(), json!(fp));
            reality.insert("serverName".into(), json!(fallback_sni));
            reality.insert(
                "publicKey".into(),
                json!(normalize_reality_public_key(&self.pbk)),
            );
            reality.insert("shortId".into(), json!(sanitize_short_id(&self.sid)));
            if let Some(spx) = normalize_spider_x(&self.spx) {
                reality.insert("spiderX".into(), json!(spx));
            }
            if !self.pqv.trim().is_empty() {
                reality.insert("mldsa65Verify".into(), json!(self.pqv.trim()));
            }
            stream_settings.insert("realitySettings".into(), Value::Object(reality));
        } else if security == "tls" {
            let mut tls = serde_json::Map::new();
            tls.insert("serverName".into(), json!(fallback_sni));
            // Note: `allowInsecure` was removed in Xray-core v26 and triggers exit 23 when true.
            if let Some(fp) = sanitize_utls_fingerprint(&self.fp) {
                tls.insert("fingerprint".into(), json!(fp));
            }
            if !self.alpn.trim().is_empty() {
                let decoded_alpn = maybe_percent_decode(&self.alpn);
                let alpns: Vec<String> = decoded_alpn
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if !alpns.is_empty() {
                    tls.insert("alpn".into(), json!(alpns));
                }
            }
            if !self.pcs.trim().is_empty() {
                tls.insert("pinnedPeerCertSha256".into(), json!(self.pcs.trim()));
            }
            if !self.vcn.trim().is_empty() {
                tls.insert("verifyPeerCertByName".into(), json!(self.vcn.trim()));
            }
            stream_settings.insert("tlsSettings".into(), Value::Object(tls));
        }

        match network {
            "ws" => {
                let mut ws = serde_json::Map::new();
                ws.insert("path".into(), json!(normalize_http_path(&self.path)));
                if !self.ws_host.trim().is_empty() {
                    // Independent `host` field replaces deprecated `headers.Host` in Xray v26.
                    ws.insert("host".into(), json!(self.ws_host.trim()));
                }
                stream_settings.insert("wsSettings".into(), Value::Object(ws));
            }
            "grpc" => {
                let mut grpc = serde_json::Map::new();
                let svc = if !self.service_name.trim().is_empty() {
                    maybe_percent_decode(self.service_name.trim())
                } else {
                    maybe_percent_decode(self.path.trim())
                        .trim_start_matches('/')
                        .to_string()
                };
                grpc.insert("serviceName".into(), json!(svc));
                let auth = if !self.authority.trim().is_empty() {
                    self.authority.trim()
                } else {
                    self.ws_host.trim()
                };
                if !auth.is_empty() {
                    grpc.insert("authority".into(), json!(auth));
                }
                if self.grpc_mode.trim().eq_ignore_ascii_case("multi") {
                    grpc.insert("multiMode".into(), json!(true));
                }
                stream_settings.insert("grpcSettings".into(), Value::Object(grpc));
            }
            "httpupgrade" => {
                let mut hu = serde_json::Map::new();
                hu.insert("path".into(), json!(normalize_http_path(&self.path)));
                if !self.ws_host.trim().is_empty() {
                    hu.insert("host".into(), json!(self.ws_host.trim()));
                }
                stream_settings.insert("httpupgradeSettings".into(), Value::Object(hu));
            }
            "xhttp" => {
                let mut xh = serde_json::Map::new();
                xh.insert("path".into(), json!(normalize_http_path(&self.path)));
                if !self.ws_host.trim().is_empty() {
                    xh.insert("host".into(), json!(self.ws_host.trim()));
                }
                if let Some(mode) = sanitize_xhttp_mode(&self.grpc_mode) {
                    xh.insert("mode".into(), json!(mode));
                } else if migrated_from_h2 {
                    xh.insert("mode".into(), json!("stream-one"));
                }
                if !self.extra.trim().is_empty() {
                    let decoded_extra = maybe_percent_decode(self.extra.trim());
                    if let Ok(extra_val) = serde_json::from_str::<Value>(&decoded_extra) {
                        if extra_val.is_object() {
                            xh.insert("extra".into(), extra_val);
                        }
                    }
                }
                stream_settings.insert("xhttpSettings".into(), Value::Object(xh));
            }
            "raw" if self.header_type.trim().eq_ignore_ascii_case("http") => {
                let mut hdr = serde_json::Map::new();
                hdr.insert("type".into(), json!("http"));
                if !self.ws_host.trim().is_empty() || !self.path.trim().is_empty() {
                    let path = normalize_http_path(&self.path);
                    let mut req = json!({ "path": [path] });
                    if !self.ws_host.trim().is_empty() {
                        req["headers"] = json!({ "Host": [self.ws_host.trim()] });
                    }
                    hdr.insert("request".into(), req);
                }
                stream_settings.insert("rawSettings".into(), json!({ "header": Value::Object(hdr) }));
            }
            _ => {}
        }

        json!({
            "log": {
                "loglevel": "warning"
            },
            "inbounds": [
                {
                    "tag": "socks-in",
                    "listen": "127.0.0.1",
                    "port": local_socks_port,
                    "protocol": "socks",
                    "settings": {
                        "auth": "noauth",
                        "udp": true
                    }
                }
            ],
            "outbounds": [
                {
                    "tag": "proxy",
                    "protocol": "vless",
                    "settings": Value::Object(settings),
                    "streamSettings": Value::Object(stream_settings)
                },
                {
                    "tag": "direct",
                    "protocol": "freedom"
                }
            ]
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VlessSubscriptionInfo {
    pub title: String,
    pub upload_bytes: Option<u64>,
    pub download_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub expire_timestamp: Option<i64>,
    pub nodes: Vec<VlessNode>,
}

/// Fetches a VLESS subscription URL (or parses pasted `vless://` link(s) or base64 directly).
pub async fn fetch_vless_subscription(input: &str) -> Result<VlessSubscriptionInfo> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Empty VLESS link or subscription URL"));
    }

    // Direct vless:// URI(s) pasted instead of an HTTP subscription URL
    if trimmed.starts_with("vless://") {
        let nodes = parse_vless_links(trimmed);
        if nodes.is_empty() {
            return Err(anyhow!("Could not parse VLESS URI"));
        }
        return Ok(VlessSubscriptionInfo {
            title: nodes[0].name.clone(),
            nodes,
            ..Default::default()
        });
    }

    // Check if the user pasted a raw base64-encoded list of vless:// URIs
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        let nodes = parse_vless_subscription_text(trimmed);
        if !nodes.is_empty() {
            return Ok(VlessSubscriptionInfo {
                title: nodes[0].name.clone(),
                nodes,
                ..Default::default()
            });
        }
        return Err(anyhow!(
            "Input must be an http(s):// subscription URL, vless:// URI, or Base64 VLESS list"
        ));
    }

    let client = reqwest::Client::builder()
        .user_agent("v2rayN/7.10")
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(20))
        .build()?;

    let resp = client
        .get(trimmed)
        .send()
        .await
        .context("Failed to fetch VLESS subscription URL")?;

    if !resp.status().is_success() {
        return Err(anyhow!("Subscription server returned HTTP {}", resp.status()));
    }

    let mut info = VlessSubscriptionInfo::default();

    // Parse standard `profile-title` header (plain or base64:...)
    if let Some(val) = resp
        .headers()
        .get("profile-title")
        .and_then(|v| v.to_str().ok())
    {
        if let Some(b64) = val.strip_prefix("base64:") {
            if let Some(decoded) = decode_base64_flexible(b64) {
                info.title = decoded.trim().to_string();
            }
        } else {
            info.title = percent_decode(val).trim().to_string();
        }
    }

    // Parse standard `subscription-userinfo` header: upload=..; download=..; total=..; expire=..
    if let Some(val) = resp
        .headers()
        .get("subscription-userinfo")
        .and_then(|v| v.to_str().ok())
    {
        for part in val.split(';') {
            let mut kv = part.trim().splitn(2, '=');
            let k = kv.next().unwrap_or("").trim().to_lowercase();
            let v = kv.next().unwrap_or("").trim();
            match k.as_str() {
                "upload" => info.upload_bytes = v.parse::<u64>().ok(),
                "download" => info.download_bytes = v.parse::<u64>().ok(),
                "total" => info.total_bytes = v.parse::<u64>().ok(),
                "expire" => info.expire_timestamp = v.parse::<i64>().ok(),
                _ => {}
            }
        }
    }

    let body = resp.text().await?;
    let nodes = parse_vless_subscription_text(&body);

    if nodes.is_empty() {
        return Err(anyhow!(
            "No vless:// servers found in subscription response"
        ));
    }

    if info.title.is_empty() {
        if let Ok(u) = url::Url::parse(trimmed) {
            info.title = u.host_str().unwrap_or("VLESS Subscription").to_string();
        }
    }
    info.nodes = nodes;
    Ok(info)
}

/// Parses plain newline-separated `vless://` links OR a Base64-encoded subscription body.
pub fn parse_vless_subscription_text(text: &str) -> Vec<VlessNode> {
    let direct = parse_vless_links(text);
    if !direct.is_empty() {
        return direct;
    }
    if let Some(decoded) = decode_base64_flexible(text) {
        return parse_vless_links(&decoded);
    }
    Vec::new()
}

pub fn parse_vless_links(text: &str) -> Vec<VlessNode> {
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("vless://") {
            if let Some(node) = parse_single_vless_uri(l) {
                out.push(node);
            }
        }
    }
    out
}

pub fn parse_single_vless_uri(uri: &str) -> Option<VlessNode> {
    let trimmed = uri.trim();
    let parsed = url::Url::parse(trimmed).ok()?;
    if parsed.scheme() != "vless" {
        return None;
    }
    let uuid = percent_decode(parsed.username()).trim().to_string();
    let host = strip_ipv6_brackets(parsed.host_str()?).to_string();
    let port = parsed.port().unwrap_or(443);
    if uuid.is_empty() || host.is_empty() {
        return None;
    }

    // Parse query pairs directly from raw query so `+` inside Base64 values (`pbk`) is not corrupted
    // into a space by form-urlencoded decoding.
    let params = parse_query_params_preserve_plus(parsed.query().unwrap_or(""));

    let name = parsed
        .fragment()
        .map(|f| percent_decode(f).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{}:{}", host, port));

    let allow_insecure = params
        .get("allowinsecure")
        .or_else(|| params.get("insecure"))
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let pbk = params
        .get("pbk")
        .or_else(|| params.get("publickey"))
        .or_else(|| params.get("password"))
        .map(|s| normalize_reality_public_key(s))
        .unwrap_or_default();

    Some(VlessNode {
        name,
        uuid,
        host,
        port,
        encryption: params
            .get("encryption")
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "none".into()),
        flow: params.get("flow").cloned().unwrap_or_default(),
        security: params
            .get("security")
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "none".into()),
        sni: params
            .get("sni")
            .or_else(|| params.get("servername"))
            .cloned()
            .unwrap_or_default(),
        fp: params
            .get("fp")
            .or_else(|| params.get("fingerprint"))
            .cloned()
            .unwrap_or_default(),
        pbk,
        sid: params
            .get("sid")
            .or_else(|| params.get("shortid"))
            .cloned()
            .unwrap_or_default(),
        spx: params
            .get("spx")
            .or_else(|| params.get("spiderx"))
            .cloned()
            .unwrap_or_default(),
        pqv: params
            .get("pqv")
            .or_else(|| params.get("mldsa65verify"))
            .cloned()
            .unwrap_or_default(),
        alpn: params.get("alpn").cloned().unwrap_or_default(),
        allow_insecure,
        pcs: params
            .get("pcs")
            .or_else(|| params.get("pinnedpeercertsha256"))
            .cloned()
            .unwrap_or_default(),
        vcn: params
            .get("vcn")
            .or_else(|| params.get("verifypeercertbyname"))
            .cloned()
            .unwrap_or_default(),
        network: params
            .get("type")
            .or_else(|| params.get("net"))
            .or_else(|| params.get("network"))
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "tcp".into()),
        path: params.get("path").cloned().unwrap_or_default(),
        ws_host: params.get("host").cloned().unwrap_or_default(),
        service_name: params
            .get("servicename")
            .cloned()
            .unwrap_or_default(),
        authority: params.get("authority").cloned().unwrap_or_default(),
        grpc_mode: params.get("mode").cloned().unwrap_or_default(),
        header_type: params
            .get("headertype")
            .cloned()
            .unwrap_or_default(),
        extra: params.get("extra").cloned().unwrap_or_default(),
        raw_uri: trimmed.to_string(),
    })
}

/// Detects an ISO 3166-1 alpha-2 country code from a VPN server name.
///
/// Supports:
/// - Unicode regional indicator flag emojis (e.g. `🇩🇪` -> `"de"`, `🇳🇱` -> `"nl"`, `🇬🇧` -> `"gb"`)
/// - English and Russian country names & major VPN datacenter city names
/// - Standalone ISO-2 / ISO-3 country codes (e.g. `DE1`, `[NL]`, `US-West`, `UK2`, `FI_01`)
#[allow(dead_code)]
pub fn extract_country_code(server_name: &str) -> Option<&'static str> {
    if server_name.trim().is_empty() {
        return None;
    }

    // 1. Check Unicode Regional Indicator flag emoji pairs (U+1F1E6..=U+1F1FF)
    let chars: Vec<char> = server_name.chars().collect();
    for win in chars.windows(2) {
        if let (Some(a), Some(b)) = (regional_indicator_to_ascii(win[0]), regional_indicator_to_ascii(win[1])) {
            let pair = [a, b];
            if let Ok(s) = std::str::from_utf8(&pair) {
                if let Some(code) = normalize_supported_country_code(s) {
                    return Some(code);
                }
            }
        }
    }

    // 2. Check English & Russian country names and major VPN cities (case-insensitive)
    let lower = server_name.to_lowercase();
    if let Some(code) = match_country_by_name(&lower) {
        return Some(code);
    }

    // 3. Check standalone ISO-2 / ISO-3 tokens (including `<cc><digits>` like `DE1`, `NL02`, `US-1`)
    if let Some(code) = match_country_by_tokens(server_name) {
        return Some(code);
    }

    None
}

#[allow(dead_code)]
fn regional_indicator_to_ascii(c: char) -> Option<u8> {
    let cp = c as u32;
    if (0x1F1E6..=0x1F1FF).contains(&cp) {
        Some(b'a' + (cp - 0x1F1E6) as u8)
    } else {
        None
    }
}

#[allow(dead_code)]
fn normalize_supported_country_code(code: &str) -> Option<&'static str> {
    match code.to_ascii_lowercase().as_str() {
        "de" => Some("de"),
        "us" => Some("us"),
        "nl" => Some("nl"),
        "fi" => Some("fi"),
        "se" => Some("se"),
        "gb" | "uk" => Some("gb"),
        "fr" => Some("fr"),
        "tr" => Some("tr"),
        "pl" => Some("pl"),
        "jp" => Some("jp"),
        "sg" => Some("sg"),
        "kz" => Some("kz"),
        "ua" => Some("ua"),
        "ee" => Some("ee"),
        "lv" => Some("lv"),
        "lt" => Some("lt"),
        "ch" => Some("ch"),
        "at" => Some("at"),
        "ca" => Some("ca"),
        "hk" => Some("hk"),
        "ru" => Some("ru"),
        "es" => Some("es"),
        "it" => Some("it"),
        "cz" => Some("cz"),
        "no" => Some("no"),
        "ro" => Some("ro"),
        "bg" => Some("bg"),
        "ie" => Some("ie"),
        "md" => Some("md"),
        "am" => Some("am"),
        "ge" => Some("ge"),
        "ae" => Some("ae"),
        "kr" => Some("kr"),
        "au" => Some("au"),
        "br" => Some("br"),
        "dk" => Some("dk"),
        "be" => Some("be"),
        "pt" => Some("pt"),
        "hu" => Some("hu"),
        "sk" => Some("sk"),
        "rs" => Some("rs"),
        "il" => Some("il"),
        "in" => Some("in"),
        "mx" => Some("mx"),
        "tw" => Some("tw"),
        _ => None,
    }
}

#[allow(dead_code)]
fn match_country_by_name(lower: &str) -> Option<&'static str> {
    // Ordered carefully so longer / more specific names (e.g. Australia before Austria,
    // Switzerland before Sweden) match without ambiguity.
    const NAME_RULES: &[(&str, &[&str])] = &[
        // Australia MUST come before Austria (`австрал` vs `австр`)
        (
            "au",
            &["australia", "sydney", "melbourne", "австрал", "сидней", "мельбурн"],
        ),
        (
            "at",
            &["austria", "vienna", "wien", "австри", "вена", "вене"],
        ),
        // Switzerland before Sweden
        (
            "ch",
            &[
                "switzerland",
                "swiss",
                "zurich",
                "zürich",
                "geneva",
                "швейцар",
                "цюрих",
                "женев",
            ],
        ),
        (
            "se",
            &["sweden", "stockholm", "gothenburg", "швец", "стокгольм"],
        ),
        (
            "de",
            &[
                "germany",
                "deutschland",
                "frankfurt",
                "berlin",
                "munich",
                "münchen",
                "nuremberg",
                "falkenstein",
                "герман",
                "франкфурт",
                "берлин",
                "мюнхен",
                "нюрнберг",
                "немецк",
            ],
        ),
        (
            "nl",
            &[
                "netherlands",
                "netherland",
                "holland",
                "amsterdam",
                "rotterdam",
                "нидерланд",
                "голланд",
                "амстердам",
                "роттердам",
            ],
        ),
        (
            "us",
            &[
                "united states",
                "america",
                "new york",
                "los angeles",
                "san jose",
                "san francisco",
                "miami",
                "dallas",
                "seattle",
                "chicago",
                "ashburn",
                "atlanta",
                "phoenix",
                "сша",
                "америк",
                "штаты",
                "нью-йорк",
                "нью йорк",
                "майами",
                "даллас",
                "чикаго",
                "сиэтл",
                "лос-анджелес",
            ],
        ),
        (
            "gb",
            &[
                "united kingdom",
                "great britain",
                "britain",
                "england",
                "london",
                "manchester",
                "великобритан",
                "британ",
                "англи",
                "лондон",
                "манчестер",
            ],
        ),
        (
            "fi",
            &["finland", "helsinki", "espoo", "финлянд", "хельсинк", "финка"],
        ),
        (
            "fr",
            &[
                "france",
                "paris",
                "marseille",
                "strasbourg",
                "lyon",
                "франц",
                "париж",
                "марсел",
                "страсбург",
            ],
        ),
        (
            "tr",
            &[
                "turkey",
                "turkiye",
                "türkiye",
                "istanbul",
                "ankara",
                "izmir",
                "турц",
                "стамбул",
                "анкар",
            ],
        ),
        (
            "pl",
            &[
                "poland",
                "warsaw",
                "warszawa",
                "krakow",
                "gdansk",
                "польш",
                "варшав",
                "краков",
                "гданьск",
            ],
        ),
        (
            "jp",
            &["japan", "tokyo", "osaka", "япон", "токио", "осак"],
        ),
        ("sg", &["singapore", "сингапур"]),
        (
            "kz",
            &["kazakhstan", "almaty", "astana", "казахстан", "алмат", "астан"],
        ),
        (
            "ua",
            &["ukraine", "kyiv", "kiev", "украин", "киев"],
        ),
        ("ee", &["estonia", "tallinn", "эстон", "таллин"]),
        ("lv", &["latvia", "riga", "латв", "рига"]),
        ("lt", &["lithuania", "vilnius", "литв", "вильнюс"]),
        (
            "ca",
            &[
                "canada",
                "toronto",
                "montreal",
                "vancouver",
                "канад",
                "торонто",
                "монреал",
                "ванкувер",
            ],
        ),
        ("hk", &["hong kong", "hongkong", "гонконг"]),
        (
            "ru",
            &[
                "russia",
                "moscow",
                "saint petersburg",
                "petersburg",
                "novosibirsk",
                "росси",
                "москв",
                "петербург",
                "питер",
                "новосибирск",
            ],
        ),
        (
            "es",
            &["spain", "madrid", "barcelona", "испан", "мадрид", "барселон"],
        ),
        ("it", &["italy", "milan", "milano", "palermo", "итал", "милан"]),
        ("cz", &["czech", "czechia", "prague", "praha", "чехи", "праг"]),
        ("no", &["norway", "oslo", "норвег", "осло"]),
        ("ro", &["romania", "bucharest", "румын", "бухарест"]),
        ("bg", &["bulgaria", "sofia", "болгар", "софи"]),
        ("ie", &["ireland", "dublin", "ирланд", "дублин"]),
        (
            "md",
            &["moldova", "chisinau", "молдов", "молдав", "кишин"],
        ),
        ("am", &["armenia", "yerevan", "армен", "ереван"]),
        ("ge", &["georgia", "tbilisi", "груз", "тбилис"]),
        (
            "ae",
            &[
                "united arab emirates",
                "emirates",
                "dubai",
                "abu dhabi",
                "оаэ",
                "эмират",
                "дубай",
                "дубаи",
                "абу-даби",
            ],
        ),
        (
            "kr",
            &["south korea", "korea", "seoul", "коре", "сеул"],
        ),
        (
            "br",
            &["brazil", "brasil", "sao paulo", "são paulo", "бразил", "сан-паулу"],
        ),
        (
            "dk",
            &[
                "denmark",
                "copenhagen",
                "дания",
                "дании",
                "данию",
                "датск",
                "копенгаген",
            ],
        ),
        ("be", &["belgium", "brussels", "бельг", "брюссел"]),
        ("pt", &["portugal", "lisbon", "португал", "лиссабон"]),
        ("hu", &["hungary", "budapest", "венгр", "будапешт"]),
        ("sk", &["slovakia", "bratislava", "словак", "братислав"]),
        ("rs", &["serbia", "belgrade", "серб", "белград"]),
        (
            "il",
            &["israel", "tel aviv", "tel-aviv", "израил", "тель-авив", "тель авив"],
        ),
        (
            "in",
            &["mumbai", "bangalore", "bengaluru", "delhi", "индия", "индии", "индию", "мумбаи"],
        ),
        ("mx", &["mexico", "мексик", "мехико"]),
        ("tw", &["taiwan", "taipei", "тайван", "тайбэ"]),
    ];

    for (code, patterns) in NAME_RULES {
        for pat in *patterns {
            if lower.contains(pat) {
                return Some(code);
            }
        }
    }

    // Word-boundary checks for short English/Russian words that could collide inside longer words
    for tok in lower.split(|c: char| !c.is_alphanumeric()) {
        match tok {
            "india" => return Some("in"),
            "rome" | "рим" => return Some("it"),
            "usa" => return Some("us"),
            "uae" => return Some("ae"),
            _ => {}
        }
    }

    None
}

#[allow(dead_code)]
fn match_country_by_tokens(server_name: &str) -> Option<&'static str> {
    // 2-letter ISO codes that collide with common lowercase English words must appear in UPPERCASE.
    const CASE_SENSITIVE_ISO2: &[&str] = &["in", "no", "at", "it", "be", "am"];

    // 3-letter ISO / common VPN abbreviations
    const ISO3_MAP: &[(&str, &str)] = &[
        ("usa", "us"),
        ("gbr", "gb"),
        ("eng", "gb"),
        ("deu", "de"),
        ("ger", "de"),
        ("nld", "nl"),
        ("fin", "fi"),
        ("swe", "se"),
        ("fra", "fr"),
        ("tur", "tr"),
        ("pol", "pl"),
        ("jpn", "jp"),
        ("sgp", "sg"),
        ("kaz", "kz"),
        ("ukr", "ua"),
        ("est", "ee"),
        ("lva", "lv"),
        ("ltu", "lt"),
        ("che", "ch"),
        ("aut", "at"),
        ("can", "ca"),
        ("hkg", "hk"),
        ("rus", "ru"),
        ("esp", "es"),
        ("ita", "it"),
        ("cze", "cz"),
        ("nor", "no"),
        ("rou", "ro"),
        ("bgr", "bg"),
        ("irl", "ie"),
        ("mda", "md"),
        ("arm", "am"),
        ("geo", "ge"),
        ("are", "ae"),
        ("uae", "ae"),
        ("kor", "kr"),
        ("aus", "au"),
        ("bra", "br"),
        ("dnk", "dk"),
        ("bel", "be"),
        ("prt", "pt"),
        ("hun", "hu"),
        ("svk", "sk"),
        ("srb", "rs"),
        ("isr", "il"),
        ("ind", "in"),
        ("mex", "mx"),
        ("twn", "tw"),
    ];

    for raw_tok in server_name.split(|c: char| !c.is_ascii_alphanumeric()) {
        if raw_tok.is_empty() {
            continue;
        }
        // Strip trailing ASCII digits so `DE1`, `NL02`, `US3`, `UK01` match their letter prefix.
        let alpha_part = raw_tok.trim_end_matches(|c: char| c.is_ascii_digit());
        if alpha_part.len() == 2 && alpha_part.chars().all(|c| c.is_ascii_alphabetic()) {
            let lower = alpha_part.to_ascii_lowercase();
            if CASE_SENSITIVE_ISO2.contains(&lower.as_str()) {
                let is_all_upper = alpha_part.chars().all(|c| c.is_ascii_uppercase());
                if !is_all_upper {
                    continue;
                }
            }
            if let Some(code) = normalize_supported_country_code(&lower) {
                return Some(code);
            }
        } else if alpha_part.len() == 3 && alpha_part.chars().all(|c| c.is_ascii_alphabetic()) {
            let lower = alpha_part.to_ascii_lowercase();
            for (iso3, iso2) in ISO3_MAP {
                if lower == *iso3 {
                    return Some(iso2);
                }
            }
        }
    }

    None
}

fn strip_ipv6_brackets(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
}

fn sanitize_vless_flow(flow: &str) -> Option<&'static str> {
    match flow.trim().to_ascii_lowercase().as_str() {
        "xtls-rprx-vision" => Some("xtls-rprx-vision"),
        "xtls-rprx-vision-udp443" => Some("xtls-rprx-vision-udp443"),
        _ => None,
    }
}

fn sanitize_utls_fingerprint(fp: &str) -> Option<&'static str> {
    match fp.trim().to_ascii_lowercase().as_str() {
        "chrome" | "chrome_auto" => Some("chrome"),
        "firefox" | "firefox_auto" => Some("firefox"),
        "safari" | "safari_auto" => Some("safari"),
        "ios" | "ios_auto" => Some("ios"),
        "android" | "android_auto" => Some("android"),
        "edge" | "edge_auto" => Some("edge"),
        "360" => Some("360"),
        "qq" => Some("qq"),
        "random" => Some("random"),
        "randomized" => Some("randomized"),
        "randomizednoalpn" => Some("randomizednoalpn"),
        "hellorandomizedalpn" => Some("hellorandomizedalpn"),
        _ => None,
    }
}

fn sanitize_xhttp_mode(mode: &str) -> Option<&'static str> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "auto" => Some("auto"),
        "packet-up" => Some("packet-up"),
        "stream-up" => Some("stream-up"),
        "stream-one" => Some("stream-one"),
        _ => None,
    }
}

/// Normalizes a REALITY X25519 public key into unpadded URL-safe Base64 (`RawURLEncoding`),
/// repairing standard Base64 (`+`/`/`/`=`) and `+`-decoded-as-space artifacts.
fn normalize_reality_public_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let decoded = maybe_percent_decode(trimmed);
    decoded
        .trim()
        .replace(' ', "-")
        .replace('+', "-")
        .replace('/', "_")
        .trim_end_matches('=')
        .to_string()
}

/// Sanitizes REALITY `shortId` so Xray never exits with code 23 on malformed values:
/// accepts empty string or even-length hex up to 16 chars (8 bytes).
fn sanitize_short_id(raw: &str) -> String {
    let mut s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("null") {
        return String::new();
    }
    if let Some(stripped) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        s = stripped;
    }
    if !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return String::new();
    }
    let mut hex = s.to_ascii_lowercase();
    if hex.len() > 16 {
        hex.truncate(16);
    }
    if hex.len() % 2 == 1 {
        hex.insert(0, '0');
    }
    hex
}

/// Normalizes REALITY `spiderX`: handles URL-encoded `%2F` / double-encoded `%252F`
/// and guarantees a leading `'/'` when non-empty (required by Xray-core).
fn normalize_spider_x(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let decoded = maybe_percent_decode(trimmed);
    let clean = decoded.trim();
    if clean.is_empty() {
        return None;
    }
    if clean.starts_with('/') {
        Some(clean.to_string())
    } else {
        Some(format!("/{}", clean))
    }
}

fn normalize_http_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "/".to_string();
    }
    let decoded = maybe_percent_decode(trimmed);
    let clean = decoded.trim();
    if clean.is_empty() {
        "/".to_string()
    } else if clean.starts_with('/') {
        clean.to_string()
    } else {
        format!("/{}", clean)
    }
}

fn parse_query_params_preserve_plus(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        let key = percent_decode(k).trim().to_ascii_lowercase();
        let val = percent_decode(v).trim().to_string();
        if !key.is_empty() {
            map.insert(key, val);
        }
    }
    map
}

fn decode_base64_flexible(input: &str) -> Option<String> {
    let clean: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.is_empty() {
        return None;
    }
    let engines = [
        base64::engine::general_purpose::STANDARD,
        base64::engine::general_purpose::STANDARD_NO_PAD,
        base64::engine::general_purpose::URL_SAFE,
        base64::engine::general_purpose::URL_SAFE_NO_PAD,
    ];
    for eng in engines {
        if let Ok(bytes) = eng.decode(&clean) {
            if let Ok(s) = String::from_utf8(bytes) {
                return Some(s);
            }
        }
    }
    let padded = match clean.len() % 4 {
        2 => format!("{}==", clean),
        3 => format!("{}=", clean),
        _ => clean,
    };
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&padded) {
        if let Ok(s) = String::from_utf8(bytes) {
            return Some(s);
        }
    }
    None
}

fn maybe_percent_decode(raw: &str) -> String {
    if raw.contains('%') {
        percent_decode(raw)
    } else {
        raw.to_string()
    }
}

/// Percent-decodes `%XX` sequences while preserving literal `+` characters (RFC 3986).
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[allow(dead_code)]
fn percent_encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.as_bytes() {
        let is_unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub fn format_bytes_gb(bytes: u64) -> String {
    let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 1.0 {
        format!("{:.2} GB", gb)
    } else {
        let mb = bytes as f64 / (1024.0 * 1024.0);
        format!("{:.1} MB", mb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vpn::XrayManager;

    const VALID_PBK: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    #[test]
    fn parses_vless_reality_uri_and_generates_xray_v26_flat_json() {
        let uri = format!(
            "vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.microsoft.com&fp=chrome&pbk={}&sid=a1b2&spx=%2F&type=tcp#Germany%20NL",
            VALID_PBK
        );
        let node = parse_single_vless_uri(&uri).expect("should parse reality URI");
        assert_eq!(node.name, "Germany NL");
        assert_eq!(node.host, "example.com");
        assert_eq!(node.port, 443);
        assert_eq!(node.security, "reality");
        assert_eq!(node.flow, "xtls-rprx-vision");
        assert_eq!(node.pbk, VALID_PBK);
        assert_eq!(node.spx, "/");

        let cfg = node.to_xray_config(54321);
        assert_eq!(cfg["inbounds"][0]["port"], 54321);
        assert_eq!(cfg["inbounds"][0]["listen"], "127.0.0.1");
        assert_eq!(cfg["outbounds"][0]["protocol"], "vless");
        // Flat Xray v26 settings (no vnext!)
        assert!(cfg["outbounds"][0]["settings"].get("vnext").is_none());
        assert_eq!(cfg["outbounds"][0]["settings"]["address"], "example.com");
        assert_eq!(cfg["outbounds"][0]["settings"]["port"], 443);
        assert_eq!(
            cfg["outbounds"][0]["settings"]["id"],
            "11111111-2222-3333-4444-555555555555"
        );
        assert_eq!(cfg["outbounds"][0]["settings"]["encryption"], "none");
        assert_eq!(cfg["outbounds"][0]["settings"]["flow"], "xtls-rprx-vision");
        assert_eq!(
            cfg["outbounds"][0]["streamSettings"]["realitySettings"]["publicKey"],
            VALID_PBK
        );
        assert_eq!(
            cfg["outbounds"][0]["streamSettings"]["realitySettings"]["spiderX"],
            "/"
        );
    }

    #[test]
    fn parses_base64_subscription_body() {
        let raw = "vless://aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee@1.2.3.4:8443?type=ws&security=tls&path=%2Fws&host=cdn.test#Node1\n";
        let b64 = base64::engine::general_purpose::STANDARD.encode(raw);
        let nodes = parse_vless_subscription_text(&b64);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].name, "Node1");
        assert_eq!(nodes[0].network, "ws");
        assert_eq!(nodes[0].path, "/ws");
    }

    #[test]
    fn roundtrips_vless_uri_and_strips_ipv6_brackets() {
        let uri = format!(
            "vless://11111111-2222-3333-4444-555555555555@[2001:db8::1]:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.cloudflare.com&fp=firefox&pbk={}&sid=a1b2c3d4&spx=%2F&type=tcp#%F0%9F%87%B3%F0%9F%87%B1%20%D0%9D%D0%B8%D0%B4%D0%B5%D1%80%D0%BB%D0%B0%D0%BD%D0%B4%D1%8B",
            VALID_PBK
        );
        let node = parse_single_vless_uri(&uri).expect("should parse ipv6 URI");
        assert_eq!(node.host, "2001:db8::1");
        assert_eq!(node.name, "🇳🇱 Нидерланды");
        assert_eq!(node.country_code(), Some("nl"));

        let reconstructed = node.to_vless_uri();
        let reparsed = parse_single_vless_uri(&reconstructed).expect("should reparse");
        assert_eq!(reparsed.host, "2001:db8::1");
        assert_eq!(reparsed.name, "🇳🇱 Нидерланды");
        assert_eq!(reparsed.pbk, VALID_PBK);
        assert_eq!(reparsed.sid, "a1b2c3d4");

        let mut updated = VlessNode::default();
        updated.update_from_uri(&reconstructed).expect("update_from_uri");
        assert_eq!(updated.host, "2001:db8::1");
        assert_eq!(updated.sid, "a1b2c3d4");
    }

    #[test]
    fn strips_incompatible_flow_and_allow_insecure() {
        let uri = "vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=&flow=xtls-rprx-vision&security=tls&allowInsecure=1&type=ws&path=%2Fws&host=cdn.example.com&fp=chrome_auto&alpn=h2,http/1.1#WSNode";
        let node = parse_single_vless_uri(uri).expect("should parse ws URI");
        let cfg = node.to_xray_config(50000);
        assert_eq!(cfg["outbounds"][0]["settings"]["encryption"], "none");
        assert!(cfg["outbounds"][0]["settings"].get("flow").is_none());
        let tls = &cfg["outbounds"][0]["streamSettings"]["tlsSettings"];
        assert!(tls.get("allowInsecure").is_none());
        assert_eq!(tls["fingerprint"], "chrome");
        assert_eq!(tls["alpn"], json!(["h2", "http/1.1"]));
        assert_eq!(
            cfg["outbounds"][0]["streamSettings"]["wsSettings"]["host"],
            "cdn.example.com"
        );
    }

    #[test]
    fn real_xray_validates_all_vless_variants() {
        assert!(
            XrayManager::find_xray_binary().is_some(),
            "xray.exe must be bundled and discoverable"
        );

        let variants: Vec<(&str, String)> = vec![
            // 1. VLESS + Reality + xtls-rprx-vision + TCP + empty sid
            (
                "reality_tcp_vision_empty_sid",
                format!("vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.microsoft.com&fp=chrome&pbk={}&sid=&type=tcp#DE1", VALID_PBK),
            ),
            // 2. VLESS + Reality + xtls-rprx-vision + TCP + valid sid + spx=/
            (
                "reality_tcp_vision_sid_spx_slash",
                format!("vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=dash.querte.xyz&fp=firefox&pbk={}&sid=cc5ff2d5753f5dd0&spx=/&type=tcp#NL", VALID_PBK),
            ),
            // 3. VLESS + Reality + URL-encoded spx=%2F + double-encoded + no-slash spx
            (
                "reality_spx_encoded",
                format!("vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.apple.com&fp=safari&pbk={}&sid=a1b2&spx=%2Ftest&type=raw#US", VALID_PBK),
            ),
            // 4. VLESS + Reality + non-slash spx + odd/invalid sid + padded standard-base64 pbk + invalid fp
            (
                "reality_dirty_params_sanitized",
                "vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?encryption=&flow=xtls-rprx-direct&security=reality&sni=&fp=chrome_auto&pbk=AAAA+AAA/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=&sid=abc&spx=noslash&type=tcp#Dirty".to_string(),
            ),
            // 5. VLESS + Reality + invalid non-hex sid ("none") + udp443 flow
            (
                "reality_sid_none_udp443",
                format!("vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?flow=xtls-rprx-vision-udp443&security=reality&sni=www.google.com&fp=randomized&pbk={}&sid=none&type=tcp#FI", VALID_PBK),
            ),
            // 6. VLESS + TLS + WS (with allowInsecure=1, flow accidentally set, ed=2048, alpn)
            (
                "tls_ws_with_allowinsecure_and_flow",
                "vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=&flow=xtls-rprx-vision&security=tls&allowInsecure=1&sni=cdn.example.com&fp=edge&alpn=http/1.1&type=ws&path=%2Fws%3Fed%3D2048&host=cdn.example.com#WS".to_string(),
            ),
            // 7. VLESS + TLS + gRPC (multiMode + authority)
            (
                "tls_grpc_multi",
                "vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=none&security=tls&sni=grpc.example.com&fp=chrome&alpn=h2&type=grpc&serviceName=mygrpc&authority=grpc.example.com&mode=multi#GRPC".to_string(),
            ),
            // 8. VLESS + TLS + HTTPUpgrade
            (
                "tls_httpupgrade",
                "vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=none&security=tls&sni=hu.example.com&fp=ios&type=httpupgrade&path=%2Fupgrade&host=hu.example.com#HU".to_string(),
            ),
            // 9. VLESS + TLS + xhttp (with extra JSON + mode=auto)
            (
                "tls_xhttp_extra",
                "vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=none&security=tls&sni=xh.example.com&fp=chrome&type=xhttp&path=%2Fxh&host=xh.example.com&mode=auto&extra=%7B%22noGRPCHeader%22%3Afalse%7D#XHTTP".to_string(),
            ),
            // 10. VLESS + Reality + splithttp (alias for xhttp) with bogus grpc mode="gun"
            (
                "reality_splithttp_bad_mode",
                format!("vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=example.com&fp=chrome&pbk={}&sid=a1b2&type=splithttp&path=%2Fsplit&mode=gun#Split", VALID_PBK),
            ),
            // 11. VLESS + TLS + legacy h2 (migrated to xhttp stream-one!)
            (
                "tls_legacy_h2_migrated",
                "vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=none&security=tls&sni=h2.example.com&type=h2&path=%2Fh2&host=h2.example.com#H2".to_string(),
            ),
            // 12. VLESS + TLS + TCP + HTTP header obfuscation + invalid fingerprint
            (
                "tls_tcp_http_header_bad_fp",
                "vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=none&security=tls&sni=example.com&fp=nonexistent&type=tcp&headerType=http&host=example.com&path=%2F#TCPHTTP".to_string(),
            ),
            // 13. VLESS + Reality + IPv6 host with brackets
            (
                "reality_ipv6_brackets",
                format!("vless://11111111-2222-3333-4444-555555555555@[2001:db8::1]:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.cloudflare.com&fp=firefox&pbk={}&sid=01020304&type=tcp#IPv6", VALID_PBK),
            ),
            // 14. VLESS + TLS + pinnedPeerCertSha256 (pcs) + verifyPeerCertByName (vcn)
            (
                "tls_pcs_vcn",
                "vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=none&security=tls&sni=example.com&pcs=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef&vcn=example.com&type=tcp#Pinned".to_string(),
            ),
        ];

        for (label, uri) in variants {
            let node = parse_single_vless_uri(&uri)
                .unwrap_or_else(|| panic!("Failed to parse variant '{}'", label));
            XrayManager::test_node_config(&node)
                .unwrap_or_else(|e| panic!("xray -test failed for variant '{}': {}", label, e));
        }
    }

    #[test]
    fn extracts_country_codes_from_flags_names_and_tokens() {
        // Unicode regional indicator flag emojis
        assert_eq!(extract_country_code("🇩🇪 Frankfurt #1"), Some("de"));
        assert_eq!(extract_country_code("🇳🇱 Нидерланды "), Some("nl"));
        assert_eq!(extract_country_code("🇺🇸 New York"), Some("us"));
        assert_eq!(extract_country_code("🇬🇧 London"), Some("gb"));
        assert_eq!(extract_country_code("🇫🇮 Helsinki"), Some("fi"));
        assert_eq!(extract_country_code("🇸🇪 Stockholm"), Some("se"));
        assert_eq!(extract_country_code("🇯🇵 Tokyo"), Some("jp"));
        assert_eq!(extract_country_code("🇸🇬 Singapore"), Some("sg"));
        assert_eq!(extract_country_code("🇦🇪 Dubai"), Some("ae"));
        assert_eq!(extract_country_code("🇲🇽 Mexico"), Some("mx"));
        assert_eq!(extract_country_code("🇹🇼 Taipei"), Some("tw"));

        // Russian country names
        assert_eq!(extract_country_code("Германия 1"), Some("de"));
        assert_eq!(extract_country_code("Нидерланды VIP"), Some("nl"));
        assert_eq!(extract_country_code("Голландия"), Some("nl"));
        assert_eq!(extract_country_code("США Восток"), Some("us"));
        assert_eq!(extract_country_code("Великобритания"), Some("gb"));
        assert_eq!(extract_country_code("Финляндия 2"), Some("fi"));
        assert_eq!(extract_country_code("Швеция"), Some("se"));
        assert_eq!(extract_country_code("Швейцария Цюрих"), Some("ch"));
        assert_eq!(extract_country_code("Австрия Вена"), Some("at"));
        assert_eq!(extract_country_code("Австралия Сидней"), Some("au"));
        assert_eq!(extract_country_code("Франция"), Some("fr"));
        assert_eq!(extract_country_code("Турция Стамбул"), Some("tr"));
        assert_eq!(extract_country_code("Польша"), Some("pl"));
        assert_eq!(extract_country_code("Япония"), Some("jp"));
        assert_eq!(extract_country_code("Сингапур"), Some("sg"));
        assert_eq!(extract_country_code("Казахстан Алматы"), Some("kz"));
        assert_eq!(extract_country_code("Украина"), Some("ua"));
        assert_eq!(extract_country_code("Эстония"), Some("ee"));
        assert_eq!(extract_country_code("Латвия"), Some("lv"));
        assert_eq!(extract_country_code("Литва"), Some("lt"));
        assert_eq!(extract_country_code("Канада"), Some("ca"));
        assert_eq!(extract_country_code("Гонконг"), Some("hk"));
        assert_eq!(extract_country_code("Россия Москва"), Some("ru"));
        assert_eq!(extract_country_code("Испания"), Some("es"));
        assert_eq!(extract_country_code("Италия Милан"), Some("it"));
        assert_eq!(extract_country_code("Чехия Прага"), Some("cz"));
        assert_eq!(extract_country_code("Норвегия"), Some("no"));
        assert_eq!(extract_country_code("Румыния"), Some("ro"));
        assert_eq!(extract_country_code("Болгария"), Some("bg"));
        assert_eq!(extract_country_code("Ирландия"), Some("ie"));
        assert_eq!(extract_country_code("Молдова"), Some("md"));
        assert_eq!(extract_country_code("Армения Ереван"), Some("am"));
        assert_eq!(extract_country_code("Грузия Тбилиси"), Some("ge"));
        assert_eq!(extract_country_code("ОАЭ Дубай"), Some("ae"));
        assert_eq!(extract_country_code("Южная Корея"), Some("kr"));
        assert_eq!(extract_country_code("Бразилия"), Some("br"));
        assert_eq!(extract_country_code("Дания"), Some("dk"));
        assert_eq!(extract_country_code("Бельгия"), Some("be"));
        assert_eq!(extract_country_code("Португалия"), Some("pt"));
        assert_eq!(extract_country_code("Венгрия"), Some("hu"));
        assert_eq!(extract_country_code("Словакия"), Some("sk"));
        assert_eq!(extract_country_code("Сербия Белград"), Some("rs"));
        assert_eq!(extract_country_code("Израиль"), Some("il"));
        assert_eq!(extract_country_code("Индия Мумбаи"), Some("in"));

        // English names & ISO codes
        assert_eq!(extract_country_code("DE1 - Reality"), Some("de"));
        assert_eq!(extract_country_code("[NL-02] Fast"), Some("nl"));
        assert_eq!(extract_country_code("UK_2"), Some("gb"));
        assert_eq!(extract_country_code("USA-East"), Some("us"));
        assert_eq!(extract_country_code("NO-01"), Some("no"));
        assert_eq!(extract_country_code("IN1"), Some("in"));
        assert_eq!(extract_country_code("AT-02"), Some("at"));

        // Avoid false positives on lowercase English words
        assert_eq!(extract_country_code("No Ads Server"), None);
        assert_eq!(extract_country_code("Fast in Cloud"), None);
        assert_eq!(extract_country_code("Fast at night"), None);
        assert_eq!(extract_country_code("Node 1"), None);
    }
}
