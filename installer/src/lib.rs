//! Shared Windows installation, registry, shortcut, and OLED Liquid Glass helpers
//! for `SoundCloud-Setup.exe` and `Uninstall.exe`.

use anyhow::{Context as _, Result, anyhow};
use rust_glass::prelude::*;
use std::io::Read;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const APP_NAME: &str = "SoundCloudDesktop";
pub const APP_VERSION: &str = "0.1.0";
pub const APP_PUBLISHER: &str = "SoundCloudDesktop";
pub const UNINSTALL_REG_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SoundCloudDesktop";

pub const SC_ORANGE: Color = Color::rgb(1.0, 85.0 / 255.0, 0.0);
pub const SC_SUCCESS: Color = Color::rgb(34.0 / 255.0, 197.0 / 255.0, 94.0 / 255.0);
pub const SC_DANGER: Color = Color::rgb(239.0 / 255.0, 68.0 / 255.0, 68.0 / 255.0);

pub static LOGO_PNG: &[u8] = include_bytes!("../../assets/logo.png");
pub static APP_ICON_PNG: &[u8] = include_bytes!("../../assets/app_icon.png");
pub static ICON_ICO: &[u8] = include_bytes!("../../assets/app_icon.ico");

pub fn default_install_dir() -> PathBuf {
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local_app)
            .join("Programs")
            .join("SoundCloudDesktop")
    } else {
        PathBuf::from(r"C:\Program Files\SoundCloudDesktop")
    }
}

pub fn desktop_shortcut_path() -> Option<PathBuf> {
    std::env::var("USERPROFILE")
        .ok()
        .map(|p| PathBuf::from(p).join("Desktop").join("SoundCloudDesktop.lnk"))
}

pub fn start_menu_dir() -> Option<PathBuf> {
    std::env::var("APPDATA").ok().map(|p| {
        PathBuf::from(p)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("SoundCloudDesktop")
    })
}

pub fn load_logo_image(ctx: &mut Context) -> Option<(ImageId, f32)> {
    let img = image::load_from_memory(LOGO_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let aspect = w as f32 / (h.max(1) as f32);
    let id = ctx.add_image(w, h, img.into_raw());
    Some((id, aspect))
}

/// Square 256x256 centered app icon for the Windows taskbar & window titlebar.
pub fn window_icon() -> Option<rust_glass::WindowIcon> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(rust_glass::WindowIcon {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

/// Compact capsule `EN / RU` language switcher for the Setup & Uninstall headers.
pub fn paint_lang_switcher(ui: &mut Ui, ru: &mut bool) {
    let pill_w = 68.0;
    let pill_h = 24.0;
    let pill_rect = ui.allocate(vec2(pill_w, pill_h));
    let half = pill_w * 0.5;
    let en_rect = Rect::from_min_size(pill_rect.min, vec2(half, pill_h));
    let ru_rect = Rect::from_min_size(vec2(pill_rect.min.x + half, pill_rect.min.y), vec2(half, pill_h));

    let en_resp = ui.interact(ui.make_id("lang_en"), en_rect, Sense::Click);
    let ru_resp = ui.interact(ui.make_id("lang_ru"), ru_rect, Sense::Click);
    if en_resp.hovered || ru_resp.hovered {
        ui.ctx.set_cursor_pointer();
    }
    if en_resp.clicked {
        *ru = false;
    }
    if ru_resp.clicked {
        *ru = true;
    }

    let style = TextStyle::new(11.5).weight(Weight::Semibold);
    let en_layout = ui.layout_text("EN", &style);
    let ru_layout = ui.layout_text("RU", &style);

    let mut p = ui.painter();
    p.fill(pill_rect, Corner::Capsule, Color::rgba(1.0, 1.0, 1.0, 0.06));
    p.stroke(pill_rect, Corner::Capsule, 1.0, Color::rgba(1.0, 1.0, 1.0, 0.12));

    let active_rect = if *ru { ru_rect } else { en_rect }.shrink(2.0);
    p.fill(active_rect, Corner::Capsule, SC_ORANGE.alpha(0.92));

    let en_col = if !*ru {
        Color::WHITE
    } else if en_resp.hovered {
        Color::white(0.92)
    } else {
        Color::white(0.58)
    };
    let ru_col = if *ru {
        Color::WHITE
    } else if ru_resp.hovered {
        Color::white(0.92)
    } else {
        Color::white(0.58)
    };

    p.text(
        en_rect.center() - en_layout.size * 0.5,
        &en_layout,
        en_col,
    );
    p.text(
        ru_rect.center() - ru_layout.size * 0.5,
        &ru_layout,
        ru_col,
    );
}

pub fn apply_installer_theme(ctx: &mut Context) {
    ctx.theme.dark = true;
    ctx.theme.accent = SC_ORANGE;
    ctx.theme.adaptive = false;
    ctx.clear_color = Color::rgb(0.0, 0.0, 0.0);
    ctx.theme.regular = Material {
        refraction: 16.0,
        depth: 12.0,
        blur: 10.0,
        rim: 0.20,
        rim_base: 0.08,
        rim_width: 0.72,
        inner_glow: 0.05,
        dark_range: (0.014, 0.16),
        tint: Some(Color::rgba(0.03, 0.03, 0.045, 0.72)),
        tint_follow: 0.2,
        ..Material::REGULAR
    };
}

pub fn paint_installer_backdrop(ctx: &mut Context) {
    let w = ctx.screen.width();
    let s = ctx.screen.expand(32.0);
    let mut p = ctx.background();
    p.gradient(
        s,
        0.0,
        Color::rgb(0.015, 0.01, 0.01),
        Color::rgb(0.0, 0.0, 0.0),
        vec2(0.4, 1.0),
    );
    p.shadow(
        Rect::from_center_size(vec2(w * 0.22, 42.0), vec2(280.0, 120.0)),
        Corner::Capsule,
        120.0,
        SC_ORANGE.alpha(0.14),
    );
}

/// Kills any running `soundcloud-rs.exe` and its child `xray.exe` cleanly so files can be overwritten/removed.
pub fn stop_running_app() {
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("taskkill");
        cmd.args(["/IM", "soundcloud-rs.exe", "/F", "/T"])
            .creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.output();
    }
}

/// Extracts all files from `zip_bytes` into `dest_dir`, calling `on_progress(fraction, filename)`.
pub fn extract_payload(
    zip_bytes: &[u8],
    dest_dir: &Path,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<u64> {
    std::fs::create_dir_all(dest_dir)
        .with_context(|| format!("Failed to create install folder {}", dest_dir.display()))?;

    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor).context("Failed to open embedded payload.zip")?;
    let total = archive.len().max(1);
    let mut total_bytes = 0u64;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };
        let name = rel_path.to_string_lossy().to_string();
        on_progress((i as f32) / (total as f32), &name);

        let out_path = dest_dir.join(&rel_path);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut buf)?;
            total_bytes += buf.len() as u64;
            std::fs::write(&out_path, &buf)
                .with_context(|| format!("Failed to write {}", out_path.display()))?;
        }
    }

    on_progress(1.0, "Done");
    Ok(total_bytes)
}

/// Creates a Windows `.lnk` shortcut silently using WScript.Shell.
pub fn create_windows_shortcut(
    lnk_path: &Path,
    target_exe: &Path,
    working_dir: &Path,
    description: &str,
    icon_path: Option<&Path>,
) -> Result<()> {
    if let Some(parent) = lnk_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    #[cfg(windows)]
    {
        let esc = |p: &Path| p.to_string_lossy().replace('\'', "''");
        let desc_esc = description.replace('\'', "''");
        let icon_line = match icon_path {
            Some(ic) => format!("$s.IconLocation = '{},0';", esc(ic)),
            None => format!("$s.IconLocation = '{},0';", esc(target_exe)),
        };
        let script = format!(
            "$ws = New-Object -ComObject WScript.Shell; \
             $s = $ws.CreateShortcut('{}'); \
             $s.TargetPath = '{}'; \
             $s.WorkingDirectory = '{}'; \
             $s.Description = '{}'; \
             {} \
             $s.Save();",
            esc(lnk_path),
            esc(target_exe),
            esc(working_dir),
            desc_esc,
            icon_line,
        );
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW);
        let out = cmd.output().context("Failed to invoke powershell for shortcut")?;
        if !out.status.success() {
            return Err(anyhow!(
                "Shortcut creation failed: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    Ok(())
}

/// Registers SoundCloudDesktop in Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\SoundCloudDesktop`
/// so it appears in Windows Settings -> Apps -> Installed Apps with one-click Uninstall.
pub fn register_windows_uninstall(install_dir: &Path, installed_bytes: u64) -> Result<()> {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::ERROR_SUCCESS;
        use windows_sys::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegCloseKey, RegCreateKeyW,
            RegSetValueExW,
        };

        let to_wide = |s: &str| -> Vec<u16> {
            OsStr::new(s)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        };

        let subkey_w = to_wide(UNINSTALL_REG_KEY);
        let mut hkey: HKEY = std::ptr::null_mut();
        let status = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, subkey_w.as_ptr(), &mut hkey) };
        if status != ERROR_SUCCESS {
            return Err(anyhow!("RegCreateKeyW failed with code {}", status));
        }

        let set_sz = |name: &str, val: &str| {
            let nw = to_wide(name);
            let vw = to_wide(val);
            unsafe {
                RegSetValueExW(
                    hkey,
                    nw.as_ptr(),
                    0,
                    REG_SZ,
                    vw.as_ptr() as *const u8,
                    (vw.len() * 2) as u32,
                );
            }
        };
        let set_dword = |name: &str, val: u32| {
            let nw = to_wide(name);
            let bytes = val.to_le_bytes();
            unsafe {
                RegSetValueExW(
                    hkey,
                    nw.as_ptr(),
                    0,
                    REG_DWORD,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                );
            }
        };

        let exe_path = install_dir.join("soundcloud-rs.exe");
        let uninstall_exe = install_dir.join("Uninstall.exe");
        let size_kb = (installed_bytes / 1024).max(1) as u32;

        set_sz("DisplayName", APP_NAME);
        set_sz("DisplayVersion", APP_VERSION);
        set_sz("Publisher", APP_PUBLISHER);
        set_sz("InstallLocation", &install_dir.to_string_lossy());
        set_sz("DisplayIcon", &format!("{},0", exe_path.to_string_lossy()));
        set_sz(
            "UninstallString",
            &format!("\"{}\"", uninstall_exe.to_string_lossy()),
        );
        set_sz(
            "QuietUninstallString",
            &format!("\"{}\" --silent", uninstall_exe.to_string_lossy()),
        );
        set_dword("EstimatedSize", size_kb);
        set_dword("NoModify", 1);
        set_dword("NoRepair", 1);

        unsafe {
            RegCloseKey(hkey);
        }
    }
    Ok(())
}

/// Removes the Windows Uninstall registry key cleanly.
pub fn unregister_windows_uninstall() {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};

        let subkey_w: Vec<u16> = OsStr::new(UNINSTALL_REG_KEY)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, subkey_w.as_ptr());
        }
    }
}

/// Schedules silent removal of the install directory after `Uninstall.exe` exits.
pub fn schedule_self_cleanup(install_dir: &Path) {
    #[cfg(windows)]
    {
        let dir_str = install_dir.to_string_lossy().to_string();
        let script = format!("ping 127.0.0.1 -n 3 > nul & rmdir /S /Q \"{}\"", dir_str);
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/C", &script]).creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.spawn();
    }
}

/// Performs full uninstallation (stops app, removes shortcuts, registry entry, installed files,
/// and optionally encrypted user data).
pub fn perform_uninstall(install_dir: &Path, remove_user_data: bool) -> Result<()> {
    stop_running_app();
    std::thread::sleep(std::time::Duration::from_millis(250));

    if let Some(desktop) = desktop_shortcut_path() {
        let _ = std::fs::remove_file(desktop);
    }
    if let Some(sm) = start_menu_dir() {
        let _ = std::fs::remove_dir_all(sm);
    }
    unregister_windows_uninstall();

    for name in ["soundcloud-rs.exe", "xray.exe", "geoip.dat", "geosite.dat"] {
        let p = install_dir.join(name);
        if p.exists() {
            let _ = std::fs::remove_file(&p);
        }
    }

    if remove_user_data {
        for org in ["SoundCloudDesktop", "SoundCloudNative"] {
            if let Some(proj) = directories::ProjectDirs::from("com", org, "soundcloud-rs") {
                if let Some(root) = proj.config_dir().parent() {
                    let _ = std::fs::remove_dir_all(root);
                }
                if let Some(cache_root) = proj.cache_dir().parent() {
                    let _ = std::fs::remove_dir_all(cache_root);
                }
            }
        }
    }

    schedule_self_cleanup(install_dir);
    Ok(())
}
