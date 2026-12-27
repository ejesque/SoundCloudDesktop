fn main() {
    println!("cargo:rerun-if-changed=../assets/app_icon.ico");
    println!("cargo:rerun-if-changed=payload.zip");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        let icon_path = std::path::Path::new("../assets/app_icon.ico");
        if icon_path.exists() {
            res.set_icon(icon_path.to_str().unwrap_or("../assets/app_icon.ico"));
        }
        res.set("ProductName", "SoundCloudDesktop Setup");
        res.set("FileDescription", "SoundCloudDesktop Windows Installer");
        res.set("LegalCopyright", "SoundCloudDesktop");
        let _ = res.compile();
    }
}
