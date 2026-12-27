use crate::config::AppConfig;
use crate::vpn::vless::VlessNode;
use anyhow::{Context, Result, anyhow};
use parking_lot::Mutex;
use std::io::{Cursor, Read};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VpnStatus {
    Disconnected,
    DownloadingCore,
    Connecting,
    Connected {
        port: u16,
        server_name: String,
    },
    Error(String),
}

#[derive(Clone)]
pub struct XrayManager {
    inner: Arc<Mutex<XrayInner>>,
}

#[cfg(windows)]
struct KillOnCloseJob(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: Win32 Job Object kernel handles are safe to send and close from any thread.
#[cfg(windows)]
unsafe impl Send for KillOnCloseJob {}

#[cfg(windows)]
impl KillOnCloseJob {
    fn bind_child(child: &Child) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        // SAFETY: Creating an anonymous Job Object with KILL_ON_JOB_CLOSE and assigning our child handle.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                CloseHandle(job);
                return None;
            }
            let proc_handle = child.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
            if AssignProcessToJobObject(job, proc_handle) == 0 {
                CloseHandle(job);
                return None;
            }
            Some(Self(job))
        }
    }
}

#[cfg(windows)]
impl Drop for KillOnCloseJob {
    fn drop(&mut self) {
        // SAFETY: Valid owned Job handle; closing triggers KILL_ON_JOB_CLOSE on any live child.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

struct XrayInner {
    child: Option<Child>,
    #[cfg(windows)]
    job: Option<KillOnCloseJob>,
    status: VpnStatus,
    active_port: Option<u16>,
}

impl XrayManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(XrayInner {
                child: None,
                #[cfg(windows)]
                job: None,
                status: VpnStatus::Disconnected,
                active_port: None,
            })),
        }
    }

    /// Runtime data directory for Xray configs, logs, and user-downloaded binaries:
    /// `%APPDATA%\soundcloud-rs\xray` on Windows (falling back to `AppConfig::config_dir()/xray`).
    pub fn xray_dir() -> PathBuf {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let p = PathBuf::from(appdata).join("soundcloud-rs").join("xray");
            return p;
        }
        AppConfig::config_dir().join("xray")
    }

    pub fn managed_xray_exe() -> PathBuf {
        Self::xray_dir().join(Self::xray_binary_name())
    }

    /// Log file capturing Xray-core stdout/stderr (`%APPDATA%\soundcloud-rs\xray\xray.log`).
    pub fn log_path() -> PathBuf {
        Self::xray_dir().join("xray.log")
    }

    /// Active generated JSON config path (`%APPDATA%\soundcloud-rs\xray\active_config.json`).
    pub fn config_path() -> PathBuf {
        Self::xray_dir().join("active_config.json")
    }

    fn xray_binary_name() -> &'static str {
        if cfg!(windows) { "xray.exe" } else { "xray" }
    }

    /// Locates official `xray.exe` checking (in priority order):
    /// 1. Next to `current_exe()` (`<exe_dir>\xray.exe`, `<exe_dir>\xray\xray.exe`)
    /// 2. Bundled workspace directory (`<cwd>\xray\xray.exe`, `<CARGO_MANIFEST_DIR>\xray\xray.exe`,
    ///    and ancestor `xray\xray.exe` folders of `current_exe()`)
    /// 3. `%APPDATA%\soundcloud-rs\xray\xray.exe`
    /// 4. Legacy `AppConfig::config_dir()\xray\xray.exe`
    /// 5. `PATH`
    pub fn find_xray_binary() -> Option<PathBuf> {
        let bin_name = Self::xray_binary_name();

        // 1. Next to current executable (e.g. target\release\xray.exe or portable release folder)
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                for cand in [dir.join(bin_name), dir.join("xray").join(bin_name)] {
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
            }
        }

        // 2. Bundled workspace `xray\xray.exe` (cwd, compile-time manifest dir, or exe ancestors)
        if let Ok(cwd) = std::env::current_dir() {
            let cand = cwd.join("xray").join(bin_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
        if let Some(manifest_dir) = option_env!("CARGO_MANIFEST_DIR") {
            let cand = Path::new(manifest_dir).join("xray").join(bin_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            let mut cur = exe.parent();
            for _ in 0..4 {
                if let Some(dir) = cur {
                    let cand = dir.join("xray").join(bin_name);
                    if cand.is_file() {
                        return Some(cand);
                    }
                    cur = dir.parent();
                } else {
                    break;
                }
            }
        }

        // 3. Managed AppData dir (`%APPDATA%\soundcloud-rs\xray\xray.exe`)
        let managed = Self::managed_xray_exe();
        if managed.is_file() {
            return Some(managed);
        }

        // 4. Legacy ProjectDirs location (`%APPDATA%\SoundCloudNative\soundcloud-rs\config\xray\xray.exe`)
        let legacy = AppConfig::config_dir().join("xray").join(bin_name);
        if legacy.is_file() {
            return Some(legacy);
        }

        // 5. System PATH
        if let Ok(path_var) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let cand = dir.join(bin_name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
        None
    }

    /// Finds the directory holding `geoip.dat` / `geosite.dat` for `xray_bin`.
    pub fn xray_asset_dir(xray_bin: &Path) -> PathBuf {
        let mut candidates = Vec::new();
        if let Some(parent) = xray_bin.parent() {
            candidates.push(parent.to_path_buf());
        }
        candidates.push(Self::xray_dir());
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("xray"));
        }
        if let Some(manifest_dir) = option_env!("CARGO_MANIFEST_DIR") {
            candidates.push(Path::new(manifest_dir).join("xray"));
        }

        for dir in &candidates {
            if dir.join("geoip.dat").is_file() && dir.join("geosite.dat").is_file() {
                return dir.clone();
            }
        }
        xray_bin
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(Self::xray_dir)
    }

    pub fn is_xray_installed() -> bool {
        Self::find_xray_binary().is_some()
    }

    /// Reads the last captured Xray-core log (`%APPDATA%\soundcloud-rs\xray\xray.log`).
    #[allow(dead_code)]
    pub fn read_last_log() -> Option<String> {
        std::fs::read_to_string(Self::log_path()).ok()
    }

    /// Returns the first line of `xray.exe version` if installed.
    #[allow(dead_code)]
    pub fn xray_version() -> Option<String> {
        let bin = Self::find_xray_binary()?;
        let mut cmd = Command::new(&bin);
        cmd.arg("version").stdin(Stdio::null());
        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd.output().ok()?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        stdout.lines().next().map(|s| s.trim().to_string())
    }

    /// Runs `xray.exe run -test -c <tmp_config>` to validate a node's generated config against
    /// the real Xray-core binary. Returns `Ok(())` when Xray exits with code 0.
    #[allow(dead_code)]
    pub fn test_node_config(node: &VlessNode) -> Result<()> {
        let xray_bin = Self::find_xray_binary().ok_or_else(|| {
            anyhow!("xray.exe not found; cannot test VLESS configuration")
        })?;
        let asset_dir = Self::xray_asset_dir(&xray_bin);
        let port = Self::pick_unused_local_port().unwrap_or(54321);
        let cfg_json = serde_json::to_string_pretty(&node.to_xray_config(port))?;

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_path = std::env::temp_dir().join(format!(
            "soundcloud_xray_test_{}_{}.json",
            std::process::id(),
            unique
        ));
        std::fs::write(&tmp_path, cfg_json)?;

        let mut cmd = Command::new(&xray_bin);
        cmd.arg("run")
            .arg("-test")
            .arg("-c")
            .arg(&tmp_path)
            .current_dir(&asset_dir)
            .env("XRAY_LOCATION_ASSET", &asset_dir)
            .stdin(Stdio::null());
        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let output = cmd.output();
        let _ = std::fs::remove_file(&tmp_path);

        let output = output.with_context(|| {
            format!("Failed to execute Xray-core at {}", xray_bin.display())
        })?;
        if output.status.success() {
            Ok(())
        } else {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let detail = extract_error_line_from_text(&combined)
                .unwrap_or_else(|| format!("exit code {:?}", output.status.code()));
            Err(anyhow!(
                "Xray config test failed (exit {:?}): {}",
                output.status.code(),
                detail
            ))
        }
    }

    pub fn status(&self) -> VpnStatus {
        let mut guard = self.inner.lock();
        if let Some(ref mut child) = guard.child {
            if let Ok(Some(exit)) = child.try_wait() {
                guard.child = None;
                #[cfg(windows)]
                {
                    guard.job = None;
                }
                guard.active_port = None;
                let detail = extract_xray_error_summary(&Self::log_path());
                let msg = match detail {
                    Some(reason) => format!(
                        "Xray-core exited (code {:?}): {}",
                        exit.code(),
                        reason
                    ),
                    None => format!(
                        "Xray-core exited unexpectedly (code: {:?})",
                        exit.code()
                    ),
                };
                guard.status = VpnStatus::Error(msg);
            }
        }
        guard.status.clone()
    }

    pub fn active_socks_url(&self) -> Option<String> {
        self.inner
            .lock()
            .active_port
            .map(|p| format!("socks5h://127.0.0.1:{}", p))
    }

    pub fn set_status(&self, status: VpnStatus) {
        self.inner.lock().status = status;
    }

    pub fn disconnect(&self) {
        let mut guard = self.inner.lock();
        if let Some(mut child) = guard.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(windows)]
        {
            guard.job = None;
        }
        guard.active_port = None;
        guard.status = VpnStatus::Disconnected;
    }

    /// Allocates an unused random local TCP port on 127.0.0.1 so Xray never conflicts with other VPN apps.
    fn pick_unused_local_port() -> Result<u16> {
        let listener =
            TcpListener::bind("127.0.0.1:0").context("Failed to bind ephemeral local port")?;
        let port = listener.local_addr()?.port();
        drop(listener);
        Ok(port)
    }

    /// Launches official Xray-core on an isolated local SOCKS5 port for the given VLESS node.
    /// Captures stdout/stderr into `%APPDATA%\soundcloud-rs\xray\xray.log` and sets `.current_dir`
    /// + `XRAY_LOCATION_ASSET` so `geoip.dat` / `geosite.dat` load cleanly.
    pub fn connect(&self, node: &VlessNode) -> Result<u16> {
        self.disconnect();

        if let Err(e) = node.validate() {
            let msg = e.to_string();
            self.inner.lock().status = VpnStatus::Error(msg.clone());
            return Err(anyhow!(msg));
        }

        let xray_bin = Self::find_xray_binary().ok_or_else(|| {
            let msg = "xray.exe not found. Click 'Download Xray-core' in Settings to install the official binary.".to_string();
            self.inner.lock().status = VpnStatus::Error(msg.clone());
            anyhow!(msg)
        })?;

        let port = Self::pick_unused_local_port()?;
        let runtime_dir = Self::xray_dir();
        std::fs::create_dir_all(&runtime_dir)?;
        let cfg_path = Self::config_path();
        let log_path = Self::log_path();
        let cfg_json = serde_json::to_string_pretty(&node.to_xray_config(port))?;
        std::fs::write(&cfg_path, cfg_json)?;

        let log_file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&log_path)
            .with_context(|| format!("Failed to open Xray log file {}", log_path.display()))?;
        let log_file_err = log_file
            .try_clone()
            .context("Failed to clone Xray log file handle")?;

        let asset_dir = Self::xray_asset_dir(&xray_bin);

        {
            self.inner.lock().status = VpnStatus::Connecting;
        }

        let mut cmd = Command::new(&xray_bin);
        cmd.arg("run")
            .arg("-c")
            .arg(&cfg_path)
            .current_dir(&asset_dir)
            .env("XRAY_LOCATION_ASSET", &asset_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(log_file_err));
        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("Failed to start Xray-core at {}", xray_bin.display()))?;
        #[cfg(windows)]
        let job = KillOnCloseJob::bind_child(&child);

        // Wait up to 4 seconds for Xray's isolated local SOCKS5 port to accept connections
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut ready = false;
        while Instant::now() < deadline {
            if let Ok(Some(code)) = child.try_wait() {
                let err = match extract_xray_error_summary(&log_path) {
                    Some(reason) => format!(
                        "Xray-core failed (exit {:?}): {}",
                        code.code(),
                        reason
                    ),
                    None => format!("Xray-core failed to start (exit {:?})", code.code()),
                };
                self.inner.lock().status = VpnStatus::Error(err.clone());
                return Err(anyhow!(err));
            }
            if TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
                Duration::from_millis(120),
            )
            .is_ok()
            {
                if child.try_wait().ok().flatten().is_none() {
                    ready = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        if !ready {
            let _ = child.kill();
            let _ = child.wait();
            let err = match extract_xray_error_summary(&log_path) {
                Some(reason) => format!(
                    "Xray-core timed out on 127.0.0.1:{}: {}",
                    port, reason
                ),
                None => format!(
                    "Xray-core timed out waiting for local port 127.0.0.1:{}",
                    port
                ),
            };
            self.inner.lock().status = VpnStatus::Error(err.clone());
            return Err(anyhow!(err));
        }

        let server_name = if node.name.trim().is_empty() {
            format!("{}:{}", node.clean_host(), node.port)
        } else {
            node.name.trim().to_string()
        };

        {
            let mut guard = self.inner.lock();
            guard.child = Some(child);
            #[cfg(windows)]
            {
                guard.job = job;
            }
            guard.active_port = Some(port);
            guard.status = VpnStatus::Connected { port, server_name };
        }

        Ok(port)
    }

    /// Downloads the official `XTLS/Xray-core` Windows 64-bit release from GitHub and extracts
    /// `xray.exe`, `geoip.dat`, and `geosite.dat` into `%APPDATA%\soundcloud-rs\xray\`.
    pub async fn download_official_xray(&self) -> Result<PathBuf> {
        self.set_status(VpnStatus::DownloadingCore);

        let client = reqwest::Client::builder()
            .user_agent("soundcloud-rs")
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .build()?;

        #[derive(serde::Deserialize)]
        struct GhAsset {
            name: String,
            browser_download_url: String,
        }
        #[derive(serde::Deserialize)]
        struct GhRelease {
            assets: Vec<GhAsset>,
        }

        let release: GhRelease = client
            .get("https://api.github.com/repos/XTLS/Xray-core/releases/latest")
            .send()
            .await
            .context("Failed to contact official GitHub Releases for XTLS/Xray-core")?
            .error_for_status()?
            .json()
            .await?;

        let asset = release
            .assets
            .into_iter()
            .find(|a| a.name.eq_ignore_ascii_case("Xray-windows-64.zip"))
            .ok_or_else(|| {
                anyhow!("Xray-windows-64.zip not found in latest official XTLS/Xray-core release")
            })?;

        let zip_bytes = client
            .get(&asset.browser_download_url)
            .send()
            .await
            .context("Failed to download Xray-windows-64.zip")?
            .error_for_status()?
            .bytes()
            .await?
            .to_vec();

        let dest_dir = Self::xray_dir();
        let dest_exe = Self::managed_xray_exe();
        std::fs::create_dir_all(&dest_dir)?;

        let dest_dir_clone = dest_dir.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
                .context("Failed to open Xray-windows-64.zip archive")?;

            let mut extracted_exe = false;
            for i in 0..archive.len() {
                let mut file = archive.by_index(i)?;
                let lower = file.name()?.to_lowercase();
                let target_file = if lower == "xray.exe" || lower.ends_with("/xray.exe") {
                    extracted_exe = true;
                    Some("xray.exe")
                } else if lower == "geoip.dat" || lower.ends_with("/geoip.dat") {
                    Some("geoip.dat")
                } else if lower == "geosite.dat" || lower.ends_with("/geosite.dat") {
                    Some("geosite.dat")
                } else {
                    None
                };

                if let Some(fname) = target_file {
                    let mut buf = Vec::new();
                    file.read_to_end(&mut buf)?;
                    std::fs::write(dest_dir_clone.join(fname), buf)?;
                }
            }
            if !extracted_exe {
                return Err(anyhow!("xray.exe not found inside Xray-windows-64.zip"));
            }
            Ok(())
        })
        .await??;

        self.set_status(VpnStatus::Disconnected);
        Ok(dest_exe)
    }
}

fn extract_xray_error_summary(log_path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(log_path).ok()?;
    extract_error_line_from_text(&text)
}

fn extract_error_line_from_text(text: &str) -> Option<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();

    // Prefer Xray's explicit "Failed to start: ..." line and extract the root cause at the end of `> ` chain.
    if let Some(line) = lines
        .iter()
        .rev()
        .find(|l| l.contains("Failed to start:") || l.contains("failed to"))
    {
        if let Some((_, tail)) = line.rsplit_once("> ") {
            let clean = tail.trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
        return Some((*line).to_string());
    }

    // Fallback: any error / panic line
    if let Some(line) = lines.iter().rev().find(|l| {
        let low = l.to_ascii_lowercase();
        low.contains("[error]") || low.contains("panic:") || low.contains("error")
    }) {
        return Some((*line).to_string());
    }

    // Last non-banner line
    lines
        .iter()
        .rev()
        .find(|l| !l.starts_with("Xray ") && !l.starts_with("A unified platform"))
        .map(|s| (*s).to_string())
}

impl Drop for XrayInner {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(windows)]
        {
            self.job = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vpn::vless::parse_single_vless_uri;

    static XRAY_CONNECT_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn finds_bundled_xray_binary_and_assets() {
        let bin = XrayManager::find_xray_binary().expect("bundled xray.exe should be found");
        assert!(bin.is_file(), "xray binary path should exist: {:?}", bin);
        let asset_dir = XrayManager::xray_asset_dir(&bin);
        assert!(
            asset_dir.join("geoip.dat").is_file(),
            "geoip.dat should be present in {:?}",
            asset_dir
        );
        assert!(
            asset_dir.join("geosite.dat").is_file(),
            "geosite.dat should be present in {:?}",
            asset_dir
        );
        let ver = XrayManager::xray_version().expect("xray version should work");
        assert!(ver.starts_with("Xray "), "unexpected version output: {}", ver);
    }

    #[test]
    fn connects_real_xray_on_isolated_local_socks_port_and_writes_log() {
        let _guard = XRAY_CONNECT_TEST_LOCK.lock();
        let uri = "vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.microsoft.com&fp=chrome&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=a1b2&spx=%2F&type=tcp#%F0%9F%87%A9%F0%9F%87%AA%20Frankfurt";
        let node = parse_single_vless_uri(uri).expect("parse uri");
        let mgr = XrayManager::new();
        let port = mgr.connect(&node).expect("real xray.exe should start and bind local SOCKS5");
        assert!(port > 0);
        assert_eq!(
            mgr.active_socks_url(),
            Some(format!("socks5h://127.0.0.1:{}", port))
        );
        assert!(matches!(
            mgr.status(),
            VpnStatus::Connected { port: p, .. } if p == port
        ));
        assert!(
            XrayManager::log_path().is_file(),
            "xray.log should exist at {:?}",
            XrayManager::log_path()
        );
        let log_contents = XrayManager::read_last_log().expect("xray.log should be readable");
        assert!(
            log_contents.contains("Xray "),
            "expected Xray banner in xray.log, got: {}",
            log_contents
        );
        mgr.disconnect();
        assert_eq!(mgr.status(), VpnStatus::Disconnected);
        assert_eq!(mgr.active_socks_url(), None);
    }

    #[test]
    fn captures_real_xray_error_message_on_failure() {
        let _guard = XRAY_CONNECT_TEST_LOCK.lock();
        // Valid 32-byte pbk passes local validation, but a deliberately bad encryption string
        // causes Xray itself to exit non-zero and log the actual stderr error line!
        let mut node = parse_single_vless_uri(
            "vless://11111111-2222-3333-4444-555555555555@example.com:443?security=tls&type=tcp#BadEnc",
        )
        .unwrap();
        node.encryption = "invalid-encryption-scheme".to_string();

        let mgr = XrayManager::new();
        let err = mgr.connect(&node).expect_err("invalid encryption should fail Xray");
        let err_msg = err.to_string();
        assert!(
            err_msg.contains("Xray-core failed") && !err_msg.ends_with(")"),
            "expected actual Xray stderr detail in error, got: {}",
            err_msg
        );
        match mgr.status() {
            VpnStatus::Error(msg) => assert_eq!(msg, err_msg),
            other => panic!("expected VpnStatus::Error, got {:?}", other),
        }
    }
}
