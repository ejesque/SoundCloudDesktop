#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod assets;
mod audio;
mod auth;
mod broadcast;
mod config;
mod discord_rpc;
mod i18n;
mod image_cache;
mod lyrics;
mod models;
mod secure_store;
mod ui;
mod updater;
mod vpn;

use crate::ui::SoundCloudApp;
use rust_glass::Options;
use std::io::Write;
use std::sync::{Arc, Mutex};

struct LogFileWriter {
    file: Arc<Mutex<std::fs::File>>,
}

impl Write for LogFileWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Ok(mut f) = self.file.lock() {
            let _ = f.write_all(buf);
        }
        #[cfg(debug_assertions)]
        {
            let _ = std::io::stderr().write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Ok(mut f) = self.file.lock() {
            let _ = f.flush();
        }
        Ok(())
    }
}

fn open_diagnostic_log_file() -> Option<Arc<Mutex<std::fs::File>>> {
    let dirs = directories::ProjectDirs::from("com", "SoundCloudDesktop", "soundcloud-rs")?;
    let log_dir = dirs.data_local_dir().join("logs");
    std::fs::create_dir_all(&log_dir).ok()?;
    let log_path = log_dir.join("soundcloud.log");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(log_path)
        .ok()?;
    Some(Arc::new(Mutex::new(file)))
}

fn main() -> Result<(), String> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));

    if let Some(log_file) = open_diagnostic_log_file() {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(move || LogFileWriter {
                file: log_file.clone(),
            })
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }

    tracing::info!(
        "Starting SoundCloudDesktop v{}",
        env!("CARGO_PKG_VERSION")
    );

    // Multi-threaded Tokio runtime for networking, HLS streaming, artwork cache, and audio decode orchestration
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to create Tokio runtime");

    let rt_handle = rt.handle().clone();

    let options = Options {
        title: "SoundCloudDesktop".into(),
        size: (1280.0, 820.0),
        min_size: Some((960.0, 620.0)),
        decorations: false,
        icon: Some(assets::app_window_icon()),
        title_bar_follows_theme: true,
        ..Default::default()
    };

    let res = rust_glass::run(options, SoundCloudApp::new(rt_handle));
    // Never hang on exit waiting for background HLS/network blocking tasks
    rt.shutdown_timeout(std::time::Duration::from_millis(180));
    res
}
