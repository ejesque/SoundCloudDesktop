use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/app_icon.ico");
    println!("cargo:rerun-if-changed=xray/xray.exe");
    println!("cargo:rerun-if-changed=xray/geoip.dat");
    println!("cargo:rerun-if-changed=xray/geosite.dat");

    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app_icon.ico");
        res.set("ProductName", "SoundCloudDesktop");
        res.set("FileDescription", "SoundCloudDesktop Client");
        res.set("OriginalFilename", "soundcloud-rs.exe");
        res.set("InternalName", "soundcloud-rs");
        if let Err(err) = res.compile() {
            panic!("Failed to compile Windows application icon resource: {err}");
        }
    }

    stage_xray_runtime();
}

/// Copies bundled Xray-core files (`xray/xray.exe`, `xray/geoip.dat`, `xray/geosite.dat`)
/// into the active Cargo target profile directory beside the built executable, skipping
/// files that already exist with matching byte size so incremental builds stay instant.
fn stage_xray_runtime() {
    let manifest_dir = match env::var_os("CARGO_MANIFEST_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => return,
    };
    let xray_src_dir = manifest_dir.join("xray");
    if !xray_src_dir.is_dir() {
        return;
    }

    let Some(profile_dir) = target_profile_dir(&manifest_dir) else {
        return;
    };
    if let Err(err) = fs::create_dir_all(&profile_dir) {
        println!(
            "cargo:warning=Could not create target profile dir {}: {err}",
            profile_dir.display()
        );
        return;
    }

    for filename in ["xray.exe", "geoip.dat", "geosite.dat"] {
        let src = xray_src_dir.join(filename);
        let Ok(src_meta) = fs::metadata(&src) else {
            continue;
        };
        let dst = profile_dir.join(filename);
        if let Ok(dst_meta) = fs::metadata(&dst) {
            if dst_meta.len() == src_meta.len() {
                continue;
            }
        }
        if let Err(err) = fs::copy(&src, &dst) {
            println!(
                "cargo:warning=Could not stage {} to {}: {err}",
                src.display(),
                dst.display()
            );
        }
    }
}

fn target_profile_dir(manifest_dir: &Path) -> Option<PathBuf> {
    // OUT_DIR is typically: <target_dir>/<profile>/build/<pkg>-<hash>/out
    if let Some(out_dir) = env::var_os("OUT_DIR").map(PathBuf::from) {
        for ancestor in out_dir.ancestors() {
            if ancestor.file_name().is_some_and(|name| name == "build") {
                if let Some(profile_dir) = ancestor.parent() {
                    return Some(profile_dir.to_path_buf());
                }
            }
        }
    }
    let profile = env::var("PROFILE").ok()?;
    Some(manifest_dir.join("target").join(profile))
}
