#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod assets;
mod audio;
mod auth;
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

fn main() -> Result<(), String> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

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
