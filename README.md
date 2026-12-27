<div align="center">

<img src="assets/logo.png" alt="SoundCloudDesktop logo" width="120" />

# SoundCloudDesktop

**A pure-Rust desktop client for SoundCloud on Windows — GPU-accelerated Liquid Glass UI, lock-free WASAPI audio, Go+ HLS/AES-128 playback, in-app SoundCloud sign-in, hardware-bound DPAPI encryption, and built-in Xray-core proxy routing.**

[![Release](https://img.shields.io/github/v/release/ejesque/SoundCloudDesktop?color=FF5500&label=Download)](https://github.com/ejesque/SoundCloudDesktop/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-2024-black?logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?logo=windows)](https://github.com/ejesque/SoundCloudDesktop/releases)
[![Tests](https://img.shields.io/badge/Tests-63%20passing-22C55E)](#building-from-source)

[Installation](#installation) • [Features](#features) • [Screenshots](#screenshots) • [Security](#security-and-encryption) • [Architecture](#architecture) • [Building from source](#building-from-source) • [Shortcuts](#keyboard-shortcuts)

</div>

SoundCloudDesktop renders its entire client interface directly on the GPU via `wgpu` (Vulkan / DirectX 12) and streams audio through a lock-free `symphonia` + `cpal` (WASAPI) pipeline — no Electron or Chromium client shell. Sign-in opens a transient Windows WebView2 dialog directly on `soundcloud.com/signin` and destroys its temporary session directory the moment authentication completes.

## Features

- **Pure-Rust GPU Liquid Glass UI** — Rendered natively with `wgpu`, `winit`, and `cosmic-text` via an audited vendored `rust-glass` toolkit (`vendor/rust-glass`). Tab bars and segmented controls use cursor-draggable refractive glass lenses with spring physics.
- **Complete SoundCloud Experience** — Home (`/mixed-selections`, Recently Played, More of what you like, Made for you), Following Feed, Library (Overview, Likes, Playlists, Albums, Stations, Following, History), Artist Profiles with banner artwork, Search with filters, Track & Playlist pages, Activity, and a floating Next-Up queue drawer.
- **Lock-Free Audio, 8-Band Equalizer & Go+ Streaming** — Single-decoder continuous HLS playback (`ChannelMediaSource`), 6-second `rtrb` SPSC ring buffer, real-time lock-free 8-band parametric biquad equalizer with presets (`Flat`, `Bass Boost`, `Electronic`, `Hip-Hop`, `Vocal`, `Rock`, `Acoustic`, `Late Night`), Go+ HQ 256k AAC priority, and native RustCrypto `AES-128-CBC` / `AES-128-CTR` decryption.
- **Beat-Reactive OLED Backdrop** — Real-time 140 Hz low-pass bass and beat-onset detector gently animates cover-art color pools across the `#000000` OLED canvas (toggleable in Settings).
- **Direct In-App Sign-In** — Click **Sign in** to log in directly inside the app on official `soundcloud.com/signin` (email/password, Google, Apple, Facebook, and 2FA all supported) with zero manual cookie copying and no local HTTP server. Automatically routes through the app's active Xray/SOCKS5 or custom proxy.
- **Hardware-Bound Encrypted Vault** — Account tokens and proxy configurations are encrypted with Windows DPAPI + machine hardware entropy (`config.scv`).
- **Isolated Built-in VLESS Proxy (`Xray-core`)** — Optional VLESS subscription / `vless://` client in **Settings → Proxy** running on a random local SOCKS5 port strictly for SoundCloud traffic, **off by default**, and bound to a Windows Job Object so `xray.exe` terminates immediately on exit.
- **Discord Rich Presence & Auto-Updater** — Direct Windows named-pipe IPC (`\\.\pipe\discord-ipc-0..9`) and automatic background update checks against GitHub Releases with a one-click **Restart to update** button.

> [!NOTE]
> Tracks encrypted exclusively with proprietary Widevine or PlayReady CENC DRM cannot be decoded outside certified browser CDMs. SoundCloudDesktop does not bypass DRM; such tracks are clearly marked as unavailable with a one-click link to open them in your browser.

## Installation

### Windows Installer (recommended)

1. Download **`SoundCloudDesktop-Setup.exe`** from the [latest GitHub Release](https://github.com/ejesque/SoundCloudDesktop/releases/latest).
2. Run the installer, choose English or Russian (`EN / RU`) in the header if desired, pick an install path (defaults to `%LOCALAPPDATA%\Programs\SoundCloudDesktop`), and click **Install**.
3. Sign in via **Sign in** in the top bar or configure an optional proxy under **Settings → Proxy**.

> [!TIP]
> No administrator privileges are required. Future updates are detected and downloaded automatically in the background — click **Restart to update** in the top bar (or **Settings → Account → Application updates**) to upgrade in place and relaunch.

### Uninstalling

Remove SoundCloudDesktop cleanly via any of the following:

- **Windows Settings → Apps → Installed Apps → SoundCloudDesktop → Uninstall**
- **Start Menu → SoundCloudDesktop → Uninstall SoundCloudDesktop**
- Running `Uninstall.exe` in the installation directory (with an option to also delete the encrypted settings vault)

## Screenshots

### Home & Playback

![SoundCloudDesktop Home](docs/screenshots/home.png)

![SoundCloudDesktop Search and Waveform Playback](docs/screenshots/search_playback.png)

### Settings & Installer

| Appearance | Proxy (`Xray-core`) |
| :---: | :---: |
| ![Appearance Settings](docs/screenshots/settings_appearance.png) | ![Proxy Settings](docs/screenshots/settings_proxy.png) |

<p align="center">
  <img src="docs/screenshots/installer.png" alt="SoundCloudDesktop Windows Installer" width="480" />
</p>

## Security and Encryption

All sensitive user data — SoundCloud `oauth_token`, VLESS subscriptions, server credentials, and custom proxy URLs — is stored in an encrypted binary vault at `%APPDATA%\SoundCloudDesktop\soundcloud-rs\config\config.scv`.

| Layer | Mechanism |
| :--- | :--- |
| OS key protection | Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`, `CRYPTPROTECT_UI_FORBIDDEN`) |
| Hardware binding | SHA-256 entropy derived from `MachineGuid`, `HwProfileGuid`, CPU/board identifiers, and volume serial |
| Portability protection | Copying `config.scv` to another PC or Windows user account cannot be decrypted |
| Legacy migration | Any plaintext `config.json` is automatically migrated to `config.scv`, zero-wiped, and removed |
| Ephemeral auth cleanup | The in-app WebView2 sign-in dialog uses an isolated temp folder that is deleted immediately on close so no plaintext cookies remain on disk |
| Process hygiene | Decrypted buffers are zeroed before `LocalFree`; child `xray.exe` is bound to `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` |

> [!IMPORTANT]
> Because `config.scv` is bound to your Windows user profile and hardware fingerprint, reinstalling Windows or moving the file to another machine requires signing in again.

## Architecture

```text
SoundCloudDesktop/
├── src/
│   ├── main.rs               # Entry point, Tokio runtime lifecycle & clean shutdown
│   ├── updater.rs            # GitHub Releases auto-updater + silent in-place restart
│   ├── secure_store.rs       # Windows DPAPI + HWID encrypted vault (SCV1)
│   ├── config.rs             # Vault persistence & legacy JSON auto-migration
│   ├── auth.rs               # Native Windows WebView2 in-app SoundCloud sign-in dialog
│   ├── assets.rs             # Embedded 64x64 Lucide icons, country flags & brand assets
│   ├── image_cache.rs        # Async artwork cache & HSV cover-art palette extraction
│   ├── discord_rpc.rs        # Windows named-pipe Discord Rich Presence IPC
│   ├── api/                  # SoundCloud API v2 client, endpoints & HLS/DRM resolver
│   ├── audio/                # Symphonia continuous HLS decoder, AES-128 & lock-free CPAL WASAPI
│   ├── vpn/                  # VLESS URI/subscription parser & Xray-core Job Object manager
│   └── ui/                   # Liquid Glass views, navbar, 3-zone player bar & waveforms
├── vendor/rust-glass/        # Audited pure-Rust GPU Liquid Glass UI engine (wgpu + winit)
├── installer/                # Liquid Glass Windows Setup & Uninstaller crate
│   ├── src/bin/setup.rs      # Self-extracting SoundCloudDesktop-Setup.exe wizard
│   ├── src/bin/uninstall.rs  # Standalone Uninstall.exe with self-cleanup
│   └── build_installer.ps1   # One-command release & installer build script
└── docs/screenshots/         # Application screenshots (guest mode)
```

## Building from source

### Prerequisites

- Windows 10 or 11 (x64)
- [Rust](https://rustup.rs/) toolchain (edition 2024, `x86_64-pc-windows-msvc`)
- Visual Studio Build Tools (Desktop development with C++)

### Test and build the client

```powershell
# Run the full test suite (63 tests) with warnings denied
$env:RUSTFLAGS = "-D warnings"
cargo test --workspace

# Build the optimized release binary
cargo build --release
```

The executable is output to `target\release\soundcloud-rs.exe`.

### Build the Windows installer

Place the official `XTLS/Xray-core` Windows x64 files (`xray.exe`, `geoip.dat`, `geosite.dat`) in `xray\` (optional — the client can also download them on demand), then run:

```powershell
.\installer\build_installer.ps1
```

This compiles `soundcloud-rs.exe` and `Uninstall.exe`, packs the payload archive, and writes `dist\SoundCloudDesktop-Setup.exe`.

## Keyboard shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Space` | Play / Pause |
| `←` / `→` | Seek backward / forward 5 seconds |
| `Shift + ←` / `Shift + →` | Previous / Next track |
| `↑` / `↓` | Volume up / down |
| `M` | Mute / Unmute |
| `L` | Like / Unlike current track |
| `S` | Toggle Shuffle |
| `R` | Cycle Repeat mode (`Off` → `All` → `One`) |
| `/` | Focus Search |
| `Alt + ←` | Navigate back |

> [!CAUTION]
> SoundCloudDesktop is an independent, unofficial client. SoundCloud and the SoundCloud logo are trademarks of SoundCloud Global Limited & Co. KG. Users are responsible for complying with SoundCloud's Terms of Use.
