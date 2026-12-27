<div align="center">
  <img src="assets/logo.png" alt="SoundCloudDesktop Logo" width="128" />
  <h1>SoundCloudDesktop</h1>
  <p>
    <strong>A pure-Rust desktop client for SoundCloud — zero WebView, zero Electron, GPU-accelerated Liquid Glass UI, lock-free audio engine, Go+ HLS/AES-128 streaming, hardware-bound DPAPI encryption, and built-in Xray-core proxy routing.</strong>
  </p>

  <p>
    <img src="https://img.shields.io/badge/Rust-2024%20Edition-orange?style=for-the-badge&logo=rust&logoColor=white" alt="Rust 2024" />
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6?style=for-the-badge&logo=windows&logoColor=white" alt="Windows x64" />
    <img src="https://img.shields.io/badge/Renderer-wgpu%20(Vulkan%20%2F%20DX12)-7C3AED?style=for-the-badge&logo=vulkan&logoColor=white" alt="wgpu" />
    <img src="https://img.shields.io/badge/Audio-Symphonia%20%2B%20CPAL%20WASAPI-FF5500?style=for-the-badge" alt="Pure Rust Audio" />
    <img src="https://img.shields.io/badge/Vault-Windows%20DPAPI%20%2B%20HWID-16A34A?style=for-the-badge&logo=letsencrypt&logoColor=white" alt="DPAPI Encrypted" />
    <img src="https://img.shields.io/badge/Tests-61%20Passing-22C55E?style=for-the-badge" alt="Tests Passing" />
    <a href="https://github.com/ejesque/SoundCloudDesktop/releases/latest">
      <img src="https://img.shields.io/github/v/release/ejesque/SoundCloudDesktop?style=for-the-badge&color=FF5500&label=Download" alt="Latest Release" />
    </a>
  </p>

  <p>
    <a href="#-screenshots">Screenshots</a> •
    <a href="#-features">Features</a> •
    <a href="#-security--encryption">Security</a> •
    <a href="#-installation">Installation</a> •
    <a href="#-architecture">Architecture</a> •
    <a href="#-building-from-source">Build</a> •
    <a href="#-keyboard-shortcuts">Shortcuts</a>
  </p>
</div>

---

## ✨ Screenshots

### 🏠 Home — OLED Dark Liquid Glass & Scrollable Carousels
<p align="center">
  <img src="docs/screenshots/home.png" alt="SoundCloudDesktop Home" width="100%" />
</p>

### 🎵 Search & Real-Time Waveform Playback
<p align="center">
  <img src="docs/screenshots/search_playback.png" alt="SoundCloudDesktop Search and Waveform Playback" width="100%" />
</p>

### ⚙️ Tabbed Settings — Appearance & Built-in VLESS Proxy (Xray-core)
<table>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/settings_appearance.png" alt="Settings Appearance Tab" width="100%" />
      <p align="center"><sub><b>Appearance</b> — OLED Dark / Light, Language, Waveform style, Beat-reactive ambient glow</sub></p>
    </td>
    <td width="50%">
      <img src="docs/screenshots/settings_proxy.png" alt="Settings Proxy Tab" width="100%" />
      <p align="center"><sub><b>Proxy</b> — Optional VLESS / Xray-core routing on an isolated local port + system proxy fallback</sub></p>
    </td>
  </tr>
</table>

### 📦 Liquid Glass Windows Installer
<p align="center">
  <img src="docs/screenshots/installer.png" alt="SoundCloudDesktop Windows Installer" width="520" />
</p>

---

## 🚀 Features

### 🎨 Pure-Rust GPU Liquid Glass Interface
- **Zero WebView / Electron / Chromium**: Rendered directly on the GPU via `wgpu` (Vulkan / DirectX 12), `winit`, and `cosmic-text` using an audited vendored `rust-glass` Liquid Glass engine (`vendor/rust-glass`).
- **Interactive Draggable Glass Lenses**: Every tab bar (`Home / Feed / Library`, Library, Profile, Settings) and segmented control features a cursor-draggable refractive glass lens with spring physics and optical magnification.
- **Frameless Rounded Window**: Custom frosted obsidian 3-button window controls (`— □ ×`), drag-to-move title bar, edge/corner resize handles, and instant clean exit.
- **Beat-Reactive Ambient OLED Glow**: Real-time 140 Hz low-pass bass and beat-onset detector drives 3 drifting cover-art color pools across the pitch-black `#000000` OLED canvas (toggleable in Settings).
- **Pixel-Smooth Waveforms**: Continuous pixel-by-pixel orange fill on both top bars and mirrored reflections, comment pins, and click-to-seek.

### 🎧 Official SoundCloud Experience & Go+ Audio Engine
- **Faithful Official Views**: Home (`/mixed-selections`, `Recently Played`, `More of what you like`, `Made for you`, right-hand sidebar), Following Feed (`/stream`), Library (`Overview`, `Likes`, `Playlists`, `Albums`, `Stations`, `Following`, `History`), Artist Profiles (with real SoundCloud banner artwork & cached sub-tabs), Search (with category, time, and duration filters), Track Detail (comments & related tracks), Playlist/System-Playlist Detail, Notifications, and floating Next-Up Queue drawer.
- **Lock-Free Stutter-Free Audio Pipeline**: Built on `symphonia` + `cpal` (Windows WASAPI) + `rtrb` 6-second lock-free SPSC ring buffer + continuous single-decoder multi-segment HLS streaming (`ChannelMediaSource`) and stateful `StereoResampler` — zero mutexes or allocations on the audio callback thread.
- **Go+ HQ & AES-128 Encrypted HLS**: Supports SoundCloud Go+ HQ 256k AAC streams and native RustCrypto `AES-128-CBC` / `AES-128-CTR` HLS decryption. Tracks locked exclusively behind proprietary Widevine/PlayReady CENC DRM are clearly marked as unavailable with one-click browser open.
- **1-Click Browser Sign-In**: Guided loopback browser authentication flow (`127.0.0.1:<ephemeral_port>`) plus optional manual `oauth_token` entry for power users.

### 🌐 Isolated Built-in VLESS Proxy (`Xray-core`) & Discord Rich Presence
- **App-Scoped Xray-core Routing**: Optional VLESS subscription / `vless://` client in `Settings → Proxy` using official `XTLS/Xray-core` running on a random ephemeral local SOCKS5 port (`127.0.0.1:<random>`), strictly isolated to SoundCloud traffic and **OFF by default**.
- **Crash-Proof Process Lifecycle**: Child `xray.exe` is bound to a Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), so the OS kernel terminates it immediately even if the client is force-killed via Task Manager.
- **Discord Rich Presence**: Direct Windows named-pipe IPC (`\\.\pipe\discord-ipc-0..9`) showing track title, artist, artwork, and live elapsed timestamps.
- **Built-in Auto-Updater**: Automatically checks [GitHub Releases](https://github.com/ejesque/SoundCloudDesktop/releases) on startup, downloads newer installers in the background with live progress, and surfaces a one-click **Restart to update** button in the top bar and Settings.

---

## 🔒 Security & Encryption

All sensitive user data — including your SoundCloud `oauth_token`, VLESS/Proxy subscription URLs, server credentials, and custom proxy settings — is stored exclusively in an **encrypted binary vault** (`%APPDATA%\SoundCloudDesktop\soundcloud-rs\config\config.scv`).

| Protection Layer | Implementation |
| :--- | :--- |
| **OS Key Management** | Official Microsoft Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`, user-scoped with `CRYPTPROTECT_UI_FORBIDDEN`) |
| **Hardware Binding (HWID)** | SHA-256 optional entropy derived from `MachineGuid`, `HwProfileGuid`, CPU/motherboard identifiers, and system volume serial |
| **Cross-PC Protection** | Copying `config.scv` to another PC or Windows account makes decryption cryptographically impossible |
| **Automatic Migration** | Legacy plaintext `config.json` files are automatically encrypted into `config.scv`, zero-wiped, and deleted |
| **Memory Hygiene** | Decrypted DPAPI buffers are scrubbed before `LocalFree`; atomic temp-file writes prevent corruption |

---

## 📦 Installation

### Option 1: Windows Installer (Recommended)
1. Download **`SoundCloudDesktop-Setup.exe`** directly from the [**GitHub Releases**](https://github.com/ejesque/SoundCloudDesktop/releases/latest) page.
2. Run `SoundCloudDesktop-Setup.exe` and choose your install directory (defaults to `%LOCALAPPDATA%\Programs\SoundCloudDesktop`, **no administrator privileges required**).
3. Toggle Desktop and Start Menu shortcuts as desired and click **Install**.
4. Future releases are downloaded automatically in the background — click **Restart to update** in the navbar (or `Settings → Account → Application updates`) to upgrade in place and relaunch.

#### Uninstalling
SoundCloudDesktop registers cleanly with Windows and can be removed in one click via any of:
- **Windows Settings → Apps → Installed Apps → SoundCloudDesktop → Uninstall**
- **Start Menu → SoundCloudDesktop → Uninstall SoundCloudDesktop**
- Running `Uninstall.exe` inside the installation directory (optionally removing your encrypted vault as well)

---

## 🏗️ Architecture

```text
SoundCloudDesktop/
├── src/
│   ├── main.rs               # Entry point, Tokio runtime lifecycle & clean shutdown
│   ├── updater.rs            # GitHub Releases auto-updater + silent in-place restart & relaunch
│   ├── secure_store.rs       # Windows DPAPI + HWID hardware-bound encrypted vault (SCV1)
│   ├── config.rs             # Encrypted config persistence & legacy JSON auto-migration
│   ├── auth.rs               # 1-click loopback browser sign-in + token sanitization
│   ├── assets.rs             # Embedded 64x64 icons, FlagCDN country flags, logo & window icon
│   ├── image_cache.rs        # Async artwork cache + 24-bin HSV 3-color palette extraction
│   ├── discord_rpc.rs        # Direct Windows named-pipe Discord Rich Presence IPC
│   ├── api/                  # Official SoundCloud API v2 client, endpoints & HLS/DRM resolver
│   ├── audio/                # Symphonia continuous HLS decoder, AES-128, lock-free rtrb + CPAL WASAPI
│   ├── vpn/                  # VLESS URI/subscription parser & Xray-core Job Object manager
│   └── ui/                   # Pure-Rust Liquid Glass views, navbar, 3-zone player bar, waveforms
├── vendor/rust-glass/        # Audited pure-Rust GPU Liquid Glass UI toolkit (wgpu + winit)
├── installer/                # Liquid Glass Windows Setup & Uninstaller crate
│   ├── src/bin/setup.rs      # Self-extracting SoundCloudDesktop-Setup.exe wizard
│   ├── src/bin/uninstall.rs  # Standalone Uninstall.exe with self-cleanup
│   └── build_installer.ps1   # One-command release + installer bundle script
└── docs/screenshots/         # Clean guest-mode application screenshots
```

---

## 🛠️ Building from Source

### Prerequisites
- **Windows 10 / 11 (x64)**
- **Rust toolchain** (edition 2024, MSVC target `x86_64-pc-windows-msvc`)
- **Visual Studio Build Tools** (C++ desktop workload for MSVC linker)

### Run Tests & Build Client
```powershell
# Run the full test suite (61 tests) with warnings denied
$env:RUSTFLAGS = "-D warnings"
cargo test

# Build optimized release executable
cargo build --release
```
The compiled binary is written to `target\release\soundcloud-rs.exe`.

### Build the Self-Contained Windows Installer (`dist\SoundCloudDesktop-Setup.exe`)
Place the official `XTLS/Xray-core` Windows x64 runtime (`xray.exe`, `geoip.dat`, `geosite.dat`) in `xray\` (or let the app download it automatically at runtime), then run:
```powershell
.\installer\build_installer.ps1
```
This builds `soundcloud-rs.exe`, `Uninstall.exe`, packs the compressed payload, and produces a single self-contained `dist\SoundCloudDesktop-Setup.exe`.

---

## ⌨️ Keyboard Shortcuts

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
| `/` | Focus Search bar |
| `Alt + ←` | Navigate back |

---

## ⚖️ Disclaimer

This is an independent, unofficial desktop client for SoundCloud (`SoundCloudDesktop`). SoundCloud and the SoundCloud logo are trademarks of SoundCloud Global Limited & Co. KG. Users are responsible for complying with SoundCloud's Terms of Use. Tracks protected by proprietary Widevine/PlayReady DRM are not bypassed and are displayed as unavailable with a link to open them in an official browser.
