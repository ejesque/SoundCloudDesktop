//! Background GitHub Releases auto-updater for SoundCloudDesktop.
//!
//! Checks `https://api.github.com/repos/ejesque/SoundCloudDesktop/releases/latest`
//! on startup (or on manual check in Settings), automatically downloads the official
//! `SoundCloudDesktop-Setup.exe` asset in the background with progress reporting, and
//! performs a seamless 1-click "Restart to update" silent in-place upgrade + relaunch.

use crate::config::{AppConfig, ProxyConfig};
use anyhow::{Context, Result, anyhow};
use futures_util::StreamExt;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const GITHUB_REPO: &str = "ejesque/SoundCloudDesktop";
pub const GITHUB_RELEASES_URL: &str = "https://github.com/ejesque/SoundCloudDesktop/releases";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Builds a dedicated HTTP client for GitHub Releases API checks and large installer downloads
/// (no 30s request cap, respects active Xray SOCKS or user proxy settings).
pub fn build_updater_http_client(
    proxy: &ProxyConfig,
    xray_socks_url: Option<&str>,
) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(600));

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

    builder
        .build()
        .context("Failed to initialize updater HTTP client")
}

#[derive(Debug, Clone)]
pub struct ReleaseUpdateInfo {
    #[allow(dead_code)]
    pub tag: String,
    pub version: String,
    pub release_url: String,
    #[allow(dead_code)]
    pub asset_name: String,
    pub download_url: String,
    pub asset_size: u64,
    #[allow(dead_code)]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Downloading {
        version: String,
        progress: f32,
    },
    ReadyToInstall {
        version: String,
        installer_path: PathBuf,
        release_url: String,
    },
    Error(String),
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Parses a semantic version tag like `"v0.2.1"`, `"0.2.1"`, or `"v1.0.0-beta.1"` into `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?.trim();
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Returns `true` when `remote_tag` represents a strictly newer version than `current_version`.
pub fn is_newer_version(remote_tag: &str, current_version: &str) -> bool {
    match (parse_semver(remote_tag), parse_semver(current_version)) {
        (Some(remote), Some(current)) => remote > current,
        _ => false,
    }
}

/// Local cache folder storing downloaded update installers (`%LOCALAPPDATA%\SoundCloudDesktop\soundcloud-rs\cache\updates`).
pub fn updates_dir() -> PathBuf {
    AppConfig::cache_dir().join("updates")
}

/// Selects the best Windows installer `.exe` asset from a parsed GitHub release.
fn pick_installer_asset(release: &GhRelease) -> Option<&GhAsset> {
    release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SoundCloudDesktop-Setup.exe"))
        .or_else(|| {
            release.assets.iter().find(|a| {
                let low = a.name.to_ascii_lowercase();
                low.ends_with(".exe") && low.contains("setup")
            })
        })
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        })
}

fn parse_release_update(release: GhRelease, current_version: &str) -> Option<ReleaseUpdateInfo> {
    if release.draft || release.prerelease {
        return None;
    }
    if !is_newer_version(&release.tag_name, current_version) {
        return None;
    }
    let asset = pick_installer_asset(&release)?;
    let version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    Some(ReleaseUpdateInfo {
        tag: release.tag_name.clone(),
        version,
        release_url: release.html_url.clone(),
        asset_name: asset.name.clone(),
        download_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        notes: release.body,
    })
}

/// Queries GitHub Releases API for the latest `ejesque/SoundCloudDesktop` release.
/// Returns `Ok(None)` when already up to date or no release is published yet.
pub async fn check_latest_release(http: &reqwest::Client) -> Result<Option<ReleaseUpdateInfo>> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", GITHUB_REPO);
    let resp = http
        .get(&url)
        .header(
            reqwest::header::USER_AGENT,
            format!("SoundCloudDesktop/{}", CURRENT_VERSION),
        )
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .context("Failed to reach GitHub Releases API")?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }

    let release: GhRelease = resp
        .error_for_status()
        .context("GitHub Releases API returned an error")?
        .json()
        .await
        .context("Failed to parse GitHub Releases JSON")?;

    Ok(parse_release_update(release, CURRENT_VERSION))
}

/// Downloads `info.download_url` into `%LOCALAPPDATA%\...\updates\SoundCloudDesktop-Setup-<version>.exe`
/// atomically (via `.part`) while reporting `0.0..=1.0` progress.
pub async fn download_installer(
    http: &reqwest::Client,
    info: &ReleaseUpdateInfo,
    mut on_progress: impl FnMut(f32),
) -> Result<PathBuf> {
    let dir = updates_dir();
    tokio::fs::create_dir_all(&dir)
        .await
        .with_context(|| format!("Failed to create updates dir {}", dir.display()))?;

    let safe_ver: String = info
        .version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect();
    let final_path = dir.join(format!("SoundCloudDesktop-Setup-{}.exe", safe_ver));

    // Reuse already-downloaded verified installer if size matches
    if let Ok(meta) = tokio::fs::metadata(&final_path).await {
        if info.asset_size > 0 && meta.len() == info.asset_size {
            on_progress(1.0);
            return Ok(final_path);
        }
    }

    let part_path = dir.join(format!("SoundCloudDesktop-Setup-{}.exe.part", safe_ver));
    let resp = http
        .get(&info.download_url)
        .header(
            reqwest::header::USER_AGENT,
            format!("SoundCloudDesktop/{}", CURRENT_VERSION),
        )
        .send()
        .await
        .context("Failed to start update installer download")?
        .error_for_status()
        .context("Update installer download returned HTTP error")?;

    let total = resp.content_length().unwrap_or(info.asset_size);
    let mut file = tokio::fs::File::create(&part_path)
        .await
        .with_context(|| format!("Failed to create {}", part_path.display()))?;

    let mut downloaded: u64 = 0;
    let mut stream = resp.bytes_stream();
    use tokio::io::AsyncWriteExt;

    while let Some(chunk) = stream.next().await {
        let bytes = chunk.context("Interrupted while downloading update installer")?;
        file.write_all(&bytes).await?;
        downloaded += bytes.len() as u64;
        if total > 0 {
            on_progress((downloaded as f32 / total as f32).clamp(0.0, 0.99));
        }
    }

    file.flush().await?;
    drop(file);

    if downloaded < 1024 * 1024 {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(anyhow!(
            "Downloaded update installer is unexpectedly small ({} bytes)",
            downloaded
        ));
    }

    if final_path.exists() {
        let _ = tokio::fs::remove_file(&final_path).await;
    }
    tokio::fs::rename(&part_path, &final_path).await?;
    on_progress(1.0);
    Ok(final_path)
}

/// Launches the downloaded `SoundCloudDesktop-Setup.exe` in silent in-place update mode:
/// waits for the current process PID to exit, replaces binaries cleanly in place, and relaunches!
pub fn launch_installer_for_restart(installer_path: &Path) -> Result<()> {
    if !installer_path.is_file() {
        return Err(anyhow!(
            "Downloaded update installer not found at {}",
            installer_path.display()
        ));
    }
    let current_exe = std::env::current_exe().context("Could not determine current executable")?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| anyhow!("Could not determine install directory"))?;

    let dir_low = install_dir.to_string_lossy().to_ascii_lowercase();
    let is_dev_target = dir_low.contains("\\target\\release") || dir_low.contains("\\target\\debug");

    let mut cmd = std::process::Command::new(installer_path);
    cmd.arg("--silent")
        .arg("--no-shortcuts")
        .arg("--dir")
        .arg(install_dir)
        .arg("--wait-pid")
        .arg(std::process::id().to_string())
        .arg("--relaunch");
    if is_dev_target {
        cmd.arg("--no-registry");
    }

    cmd.spawn()
        .with_context(|| format!("Failed to launch updater {}", installer_path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_detects_newer_versions_correctly() {
        assert_eq!(parse_semver("v0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver("1.2.3-rc1"), Some((1, 2, 3)));
        assert!(is_newer_version("v0.1.1", "0.1.0"));
        assert!(is_newer_version("v0.2.0", "0.1.9"));
        assert!(is_newer_version("1.0.0", "0.9.9"));
        assert!(!is_newer_version("v0.1.0", "0.1.0"));
        assert!(!is_newer_version("v0.0.9", "0.1.0"));
        assert!(!is_newer_version("invalid", "0.1.0"));
    }

    #[test]
    fn selects_windows_setup_exe_asset_from_release_json() {
        let json = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/ejesque/SoundCloudDesktop/releases/tag/v0.2.0",
            "body": "Bug fixes and improvements",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "checksums.sha256",
                    "browser_download_url": "https://example.com/checksums.sha256",
                    "size": 128
                },
                {
                    "name": "SoundCloudDesktop-Setup.exe",
                    "browser_download_url": "https://example.com/SoundCloudDesktop-Setup.exe",
                    "size": 39800000
                }
            ]
        }"#;
        let rel: GhRelease = serde_json::from_str(json).unwrap();
        let info = parse_release_update(rel, "0.1.0").expect("should detect newer 0.2.0");
        assert_eq!(info.tag, "v0.2.0");
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.asset_name, "SoundCloudDesktop-Setup.exe");
        assert_eq!(info.asset_size, 39_800_000);
    }
}
