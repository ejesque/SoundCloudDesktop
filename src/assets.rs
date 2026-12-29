#![allow(dead_code)]

use rust_glass::prelude::*;
use std::collections::HashMap;

/// Embedded official SoundCloud orange (`#FF5500`) cloud-and-bars brand logo
/// (`210x96` straight RGBA PNG on a 100% transparent background with uniform `#FF5500`
/// color-bleed in transparent pixels so trilinear/mipmap filtering has zero dark fringe).
pub const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");

/// Natural pixel width of `assets/logo.png`.
pub const LOGO_WIDTH: u32 = 210;

/// Natural pixel height of `assets/logo.png`.
pub const LOGO_HEIGHT: u32 = 96;

/// Natural aspect ratio (`width / height`) of the transparent official SoundCloud logo
/// so the navbar can size it cleanly without squishing.
pub const fn logo_aspect_ratio() -> f32 {
    LOGO_WIDTH as f32 / LOGO_HEIGHT as f32
}

/// Embedded redesigned SoundCloud window/taskbar icon (256x256 RGBA PNG with transparent squircle corners).
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/app_icon.png");

/// Full texture UV coordinates (`0..1`).
pub const FULL_UV: Rect = Rect {
    min: Vec2 { x: 0.0, y: 0.0 },
    max: Vec2 { x: 1.0, y: 1.0 },
};

/// Crisp 64x64 power-of-two official Lucide white-on-transparent icons (`stroke-width="2.2"`)
/// embedded directly into the binary. Every pixel stores straight white RGB `(255, 255, 255)`
/// with anti-aliased alpha in `A`, matching `rust-glass`'s straight `Rgba8Unorm` texture +
/// trilinear mipmap + shader-side premultiplication pipeline with zero dark haloing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    // Navigation & Chrome
    Home,
    Rss,
    Library,
    Search,
    ArrowLeft,
    Bell,
    Settings,
    User,

    // Playback Transport
    Play,
    Pause,
    SkipBack,
    SkipForward,
    Shuffle,
    Repeat,
    Repeat1,

    // Track Actions & Audio
    Heart,
    HeartFilled,
    Repeat2,
    Volume2,
    Volume1,
    VolumeX,
    ListMusic,
    Lyrics,
    Minimize2,
    Fullscreen,
    FullscreenExit,
    Eye,
    EyeOff,
    Music,

    // Utility, VPN & CRUD
    Plus,
    Share2,
    ExternalLink,
    Trash2,
    Pencil,
    RefreshCw,
    Shield,
    Globe,
    Check,
    Power,
    Lock,

    // Custom Window Controls
    Minus,
    Square,
    Copy,
    X,
}

impl Icon {
    // Semantic convenience aliases matching SoundCloud UI concepts
    pub const FEED: Self = Self::Rss;
    pub const REPOST: Self = Self::Repeat2;
    pub const QUEUE: Self = Self::ListMusic;
    pub const EDIT: Self = Self::Pencil;
    pub const DELETE: Self = Self::Trash2;
    pub const LOCK: Self = Self::Lock;
    pub const MINIMIZE: Self = Self::Minus;
    pub const MAXIMIZE: Self = Self::Square;
    pub const RESTORE: Self = Self::Copy;
    pub const CLOSE: Self = Self::X;

    /// Complete list of all 44 embedded icons.
    pub const ALL: &'static [Self] = &[
        Self::Home,
        Self::Rss,
        Self::Library,
        Self::Search,
        Self::ArrowLeft,
        Self::Bell,
        Self::Settings,
        Self::User,
        Self::Play,
        Self::Pause,
        Self::SkipBack,
        Self::SkipForward,
        Self::Shuffle,
        Self::Repeat,
        Self::Repeat1,
        Self::Heart,
        Self::HeartFilled,
        Self::Repeat2,
        Self::Volume2,
        Self::Volume1,
        Self::VolumeX,
        Self::ListMusic,
        Self::Lyrics,
        Self::Minimize2,
        Self::Fullscreen,
        Self::FullscreenExit,
        Self::Eye,
        Self::EyeOff,
        Self::Music,
        Self::Plus,
        Self::Share2,
        Self::ExternalLink,
        Self::Trash2,
        Self::Pencil,
        Self::RefreshCw,
        Self::Shield,
        Self::Globe,
        Self::Check,
        Self::Power,
        Self::Lock,
        Self::Minus,
        Self::Square,
        Self::Copy,
        Self::X,
    ];

    /// Canonical asset stem (matches `assets/icons/<name>.png`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Rss => "rss",
            Self::Library => "library",
            Self::Search => "search",
            Self::ArrowLeft => "arrow-left",
            Self::Bell => "bell",
            Self::Settings => "settings",
            Self::User => "user",
            Self::Play => "play",
            Self::Pause => "pause",
            Self::SkipBack => "skip-back",
            Self::SkipForward => "skip-forward",
            Self::Shuffle => "shuffle",
            Self::Repeat => "repeat",
            Self::Repeat1 => "repeat-1",
            Self::Heart => "heart",
            Self::HeartFilled => "heart-filled",
            Self::Repeat2 => "repeat-2",
            Self::Volume2 => "volume-2",
            Self::Volume1 => "volume-1",
            Self::VolumeX => "volume-x",
            Self::ListMusic => "list-music",
            Self::Lyrics => "lyrics",
            Self::Minimize2 => "minimize-2",
            Self::Fullscreen => "fullscreen",
            Self::FullscreenExit => "fullscreen-exit",
            Self::Eye => "eye",
            Self::EyeOff => "eye-off",
            Self::Music => "music",
            Self::Plus => "plus",
            Self::Share2 => "share-2",
            Self::ExternalLink => "external-link",
            Self::Trash2 => "trash-2",
            Self::Pencil => "pencil",
            Self::RefreshCw => "refresh-cw",
            Self::Shield => "shield",
            Self::Globe => "globe",
            Self::Check => "check",
            Self::Power => "power",
            Self::Lock => "lock",
            Self::Minus => "minus",
            Self::Square => "square",
            Self::Copy => "copy",
            Self::X => "x",
        }
    }

    /// Look up an icon by its Lucide filename stem or semantic alias.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "home" | "house" => Some(Self::Home),
            "rss" | "feed" => Some(Self::Rss),
            "library" => Some(Self::Library),
            "search" => Some(Self::Search),
            "arrow-left" | "back" => Some(Self::ArrowLeft),
            "bell" | "notifications" => Some(Self::Bell),
            "settings" => Some(Self::Settings),
            "user" | "profile" => Some(Self::User),
            "play" => Some(Self::Play),
            "pause" => Some(Self::Pause),
            "skip-back" | "prev" | "previous" => Some(Self::SkipBack),
            "skip-forward" | "next" => Some(Self::SkipForward),
            "shuffle" => Some(Self::Shuffle),
            "repeat" => Some(Self::Repeat),
            "repeat-1" | "repeat-one" => Some(Self::Repeat1),
            "heart" | "like" => Some(Self::Heart),
            "heart-filled" | "liked" => Some(Self::HeartFilled),
            "repeat-2" | "repost" => Some(Self::Repeat2),
            "volume-2" | "volume-high" => Some(Self::Volume2),
            "volume-1" | "volume-low" => Some(Self::Volume1),
            "volume-x" | "mute" | "muted" => Some(Self::VolumeX),
            "list-music" | "queue" => Some(Self::ListMusic),
            "lyrics" | "mic" | "maximize-2" => Some(Self::Lyrics),
            "minimize-2" => Some(Self::Minimize2),
            "fullscreen" => Some(Self::Fullscreen),
            "fullscreen-exit" | "exit-fullscreen" => Some(Self::FullscreenExit),
            "eye" | "show-ui" => Some(Self::Eye),
            "eye-off" | "hide-ui" => Some(Self::EyeOff),
            "music" | "note" => Some(Self::Music),
            "plus" | "add" => Some(Self::Plus),
            "share-2" | "share" => Some(Self::Share2),
            "external-link" | "open-external" => Some(Self::ExternalLink),
            "trash-2" | "trash" | "delete" => Some(Self::Trash2),
            "pencil" | "edit" => Some(Self::Pencil),
            "refresh-cw" | "refresh" => Some(Self::RefreshCw),
            "shield" | "vpn" => Some(Self::Shield),
            "globe" | "world" => Some(Self::Globe),
            "check" | "ok" => Some(Self::Check),
            "power" => Some(Self::Power),
            "lock" | "locked" | "drm" => Some(Self::Lock),
            "minus" | "minimize" => Some(Self::Minus),
            "square" | "maximize" => Some(Self::Square),
            "copy" | "restore" => Some(Self::Copy),
            "x" | "close" => Some(Self::X),
            _ => None,
        }
    }

    /// Raw embedded PNG bytes for this icon (64x64 white-on-transparent straight RGBA).
    pub const fn png_bytes(self) -> &'static [u8] {
        match self {
            Self::Home => include_bytes!("../assets/icons/home.png"),
            Self::Rss => include_bytes!("../assets/icons/rss.png"),
            Self::Library => include_bytes!("../assets/icons/library.png"),
            Self::Search => include_bytes!("../assets/icons/search.png"),
            Self::ArrowLeft => include_bytes!("../assets/icons/arrow-left.png"),
            Self::Bell => include_bytes!("../assets/icons/bell.png"),
            Self::Settings => include_bytes!("../assets/icons/settings.png"),
            Self::User => include_bytes!("../assets/icons/user.png"),
            Self::Play => include_bytes!("../assets/icons/play.png"),
            Self::Pause => include_bytes!("../assets/icons/pause.png"),
            Self::SkipBack => include_bytes!("../assets/icons/skip-back.png"),
            Self::SkipForward => include_bytes!("../assets/icons/skip-forward.png"),
            Self::Shuffle => include_bytes!("../assets/icons/shuffle.png"),
            Self::Repeat => include_bytes!("../assets/icons/repeat.png"),
            Self::Repeat1 => include_bytes!("../assets/icons/repeat-1.png"),
            Self::Heart => include_bytes!("../assets/icons/heart.png"),
            Self::HeartFilled => include_bytes!("../assets/icons/heart-filled.png"),
            Self::Repeat2 => include_bytes!("../assets/icons/repeat-2.png"),
            Self::Volume2 => include_bytes!("../assets/icons/volume-2.png"),
            Self::Volume1 => include_bytes!("../assets/icons/volume-1.png"),
            Self::VolumeX => include_bytes!("../assets/icons/volume-x.png"),
            Self::ListMusic => include_bytes!("../assets/icons/list-music.png"),
            Self::Lyrics => include_bytes!("../assets/icons/lyrics.png"),
            Self::Minimize2 => include_bytes!("../assets/icons/minimize-2.png"),
            Self::Fullscreen => include_bytes!("../assets/icons/fullscreen.png"),
            Self::FullscreenExit => include_bytes!("../assets/icons/fullscreen-exit.png"),
            Self::Eye => include_bytes!("../assets/icons/eye.png"),
            Self::EyeOff => include_bytes!("../assets/icons/eye-off.png"),
            Self::Music => include_bytes!("../assets/icons/music.png"),
            Self::Plus => include_bytes!("../assets/icons/plus.png"),
            Self::Share2 => include_bytes!("../assets/icons/share-2.png"),
            Self::ExternalLink => include_bytes!("../assets/icons/external-link.png"),
            Self::Trash2 => include_bytes!("../assets/icons/trash-2.png"),
            Self::Pencil => include_bytes!("../assets/icons/pencil.png"),
            Self::RefreshCw => include_bytes!("../assets/icons/refresh-cw.png"),
            Self::Shield => include_bytes!("../assets/icons/shield.png"),
            Self::Globe => include_bytes!("../assets/icons/globe.png"),
            Self::Check => include_bytes!("../assets/icons/check.png"),
            Self::Power => include_bytes!("../assets/icons/power.png"),
            Self::Lock => include_bytes!("../assets/icons/lock.png"),
            Self::Minus => include_bytes!("../assets/icons/minus.png"),
            Self::Square => include_bytes!("../assets/icons/square.png"),
            Self::Copy => include_bytes!("../assets/icons/copy.png"),
            Self::X => include_bytes!("../assets/icons/x.png"),
        }
    }
}

/// All 45 embedded VPN country codes plus `"un"` fallback flag.
pub const SUPPORTED_FLAGS: &[&str] = &[
    "de", "us", "nl", "fi", "se", "gb", "fr", "tr", "pl", "jp", "sg", "kz", "ua", "ee", "lv",
    "lt", "ch", "at", "ca", "hk", "ru", "es", "it", "cz", "no", "ro", "bg", "ie", "md", "am",
    "ge", "ae", "kr", "au", "br", "dk", "be", "pt", "hu", "sk", "rs", "il", "in", "mx", "tw",
    "un",
];

/// Normalizes an ISO 3166-1 alpha-2 country code to one of our embedded flag keys (or `"un"` fallback).
pub fn normalize_country_code(code: &str) -> &'static str {
    match code.trim().to_ascii_lowercase().as_str() {
        "de" => "de",
        "us" => "us",
        "nl" => "nl",
        "fi" => "fi",
        "se" => "se",
        "gb" | "uk" => "gb",
        "fr" => "fr",
        "tr" => "tr",
        "pl" => "pl",
        "jp" => "jp",
        "sg" => "sg",
        "kz" => "kz",
        "ua" => "ua",
        "ee" => "ee",
        "lv" => "lv",
        "lt" => "lt",
        "ch" => "ch",
        "at" => "at",
        "ca" => "ca",
        "hk" => "hk",
        "ru" => "ru",
        "es" => "es",
        "it" => "it",
        "cz" => "cz",
        "no" => "no",
        "ro" => "ro",
        "bg" => "bg",
        "ie" => "ie",
        "md" => "md",
        "am" => "am",
        "ge" => "ge",
        "ae" => "ae",
        "kr" => "kr",
        "au" => "au",
        "br" => "br",
        "dk" => "dk",
        "be" => "be",
        "pt" => "pt",
        "hu" => "hu",
        "sk" => "sk",
        "rs" => "rs",
        "il" => "il",
        "in" => "in",
        "mx" => "mx",
        "tw" => "tw",
        _ => "un",
    }
}

/// Returns `true` if a dedicated country flag PNG is embedded for `code` (excluding `"un"` fallback).
pub fn has_flag(code: &str) -> bool {
    normalize_country_code(code) != "un"
}

/// Raw embedded PNG bytes for a country flag (falls back cleanly to `assets/flags/un.png`).
pub fn flag_png_bytes(country_code: &str) -> &'static [u8] {
    match normalize_country_code(country_code) {
        "de" => include_bytes!("../assets/flags/de.png"),
        "us" => include_bytes!("../assets/flags/us.png"),
        "nl" => include_bytes!("../assets/flags/nl.png"),
        "fi" => include_bytes!("../assets/flags/fi.png"),
        "se" => include_bytes!("../assets/flags/se.png"),
        "gb" => include_bytes!("../assets/flags/gb.png"),
        "fr" => include_bytes!("../assets/flags/fr.png"),
        "tr" => include_bytes!("../assets/flags/tr.png"),
        "pl" => include_bytes!("../assets/flags/pl.png"),
        "jp" => include_bytes!("../assets/flags/jp.png"),
        "sg" => include_bytes!("../assets/flags/sg.png"),
        "kz" => include_bytes!("../assets/flags/kz.png"),
        "ua" => include_bytes!("../assets/flags/ua.png"),
        "ee" => include_bytes!("../assets/flags/ee.png"),
        "lv" => include_bytes!("../assets/flags/lv.png"),
        "lt" => include_bytes!("../assets/flags/lt.png"),
        "ch" => include_bytes!("../assets/flags/ch.png"),
        "at" => include_bytes!("../assets/flags/at.png"),
        "ca" => include_bytes!("../assets/flags/ca.png"),
        "hk" => include_bytes!("../assets/flags/hk.png"),
        "ru" => include_bytes!("../assets/flags/ru.png"),
        "es" => include_bytes!("../assets/flags/es.png"),
        "it" => include_bytes!("../assets/flags/it.png"),
        "cz" => include_bytes!("../assets/flags/cz.png"),
        "no" => include_bytes!("../assets/flags/no.png"),
        "ro" => include_bytes!("../assets/flags/ro.png"),
        "bg" => include_bytes!("../assets/flags/bg.png"),
        "ie" => include_bytes!("../assets/flags/ie.png"),
        "md" => include_bytes!("../assets/flags/md.png"),
        "am" => include_bytes!("../assets/flags/am.png"),
        "ge" => include_bytes!("../assets/flags/ge.png"),
        "ae" => include_bytes!("../assets/flags/ae.png"),
        "kr" => include_bytes!("../assets/flags/kr.png"),
        "au" => include_bytes!("../assets/flags/au.png"),
        "br" => include_bytes!("../assets/flags/br.png"),
        "dk" => include_bytes!("../assets/flags/dk.png"),
        "be" => include_bytes!("../assets/flags/be.png"),
        "pt" => include_bytes!("../assets/flags/pt.png"),
        "hu" => include_bytes!("../assets/flags/hu.png"),
        "sk" => include_bytes!("../assets/flags/sk.png"),
        "rs" => include_bytes!("../assets/flags/rs.png"),
        "il" => include_bytes!("../assets/flags/il.png"),
        "in" => include_bytes!("../assets/flags/in.png"),
        "mx" => include_bytes!("../assets/flags/mx.png"),
        "tw" => include_bytes!("../assets/flags/tw.png"),
        _ => include_bytes!("../assets/flags/un.png"),
    }
}

/// Decodes any embedded PNG byte slice into `(width, height, rgba_bytes)`.
pub fn decode_png_rgba(png_bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let img = image::load_from_memory(png_bytes)
        .expect("embedded PNG asset must decode")
        .to_rgba8();
    let (width, height) = img.dimensions();
    (width, height, img.into_raw())
}

/// Decodes the embedded 256x256 redesigned SoundCloud icon PNG into a `rust_glass::WindowIcon`
/// suitable for `rust_glass::Options::icon`.
pub fn app_window_icon() -> rust_glass::WindowIcon {
    let (width, height, rgba) = decode_png_rgba(APP_ICON_PNG);
    rust_glass::WindowIcon {
        width,
        height,
        rgba,
    }
}

/// Uploads a straight (un-premultiplied) RGBA8 image to `rust-glass`.
///
/// `rust-glass` creates `Rgba8Unorm` textures with straight box-filtered mipmaps (`halve()`),
/// samples them with trilinear filtering, and performs `vec4f(color.rgb * a, a)` in `shape.wgsl`
/// before `BlendState::PREMULTIPLIED_ALPHA_BLENDING`. Therefore textures MUST be uploaded in
/// straight-alpha format with clean color-bleed in transparent pixels (never pre-premultiplied).
pub fn upload_rgba(ctx: &mut Context, width: u32, height: u32, rgba: Vec<u8>) -> ImageId {
    ctx.add_image(width, height, rgba)
}

/// GPU texture store for all embedded Lucide icons, FlagCDN country flags, and SoundCloud logo.
/// Uploads textures via `upload_rgba` and recovers seamlessly on `App::images_lost`.
#[derive(Default)]
pub struct Assets {
    icons: HashMap<Icon, ImageId>,
    flags: HashMap<&'static str, (ImageId, Vec2)>,
    logo: Option<(ImageId, Vec2)>,
}

impl Assets {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pre-uploads all 37 Lucide UI icons and the brand logo so the first frame renders without hitch.
    pub fn preload_core(&mut self, ctx: &mut Context) {
        let _ = self.logo_entry(ctx);
        for &icon in Icon::ALL {
            let _ = self.icon_id(ctx, icon);
        }
    }

    /// Clears stale GPU handles after a graphics device reset and re-uploads core assets.
    pub fn on_images_lost(&mut self, ctx: &mut Context) {
        self.icons.clear();
        self.flags.clear();
        self.logo = None;
        self.preload_core(ctx);
    }

    /// Natural aspect ratio (`width / height`) of the transparent official SoundCloud logo.
    pub fn logo_aspect_ratio(&self) -> f32 {
        match self.logo {
            Some((_, nat)) if nat.y > 0.0 => nat.x / nat.y,
            _ => logo_aspect_ratio(),
        }
    }

    /// Returns (uploading lazily if needed) the `ImageId` for an embedded Lucide icon.
    pub fn icon_id(&mut self, ctx: &mut Context, icon: Icon) -> ImageId {
        *self.icons.entry(icon).or_insert_with(|| {
            let (w, h, mut rgba) = decode_png_rgba(icon.png_bytes());
            // Guarantee straight white RGB=(255,255,255) on every texel so mipmapping and
            // bilinear filtering in rust-glass can never introduce dark edge haloing.
            for px in rgba.chunks_exact_mut(4) {
                px[0] = 255;
                px[1] = 255;
                px[2] = 255;
            }
            upload_rgba(ctx, w, h, rgba)
        })
    }

    /// Returns (uploading lazily if needed) `(ImageId, natural_size)` for a country flag.
    pub fn flag_entry(&mut self, ctx: &mut Context, country_code: Option<&str>) -> (ImageId, Vec2) {
        let key = country_code.map(normalize_country_code).unwrap_or("un");
        *self.flags.entry(key).or_insert_with(|| {
            let (w, h, rgba) = decode_png_rgba(flag_png_bytes(key));
            let id = upload_rgba(ctx, w, h, rgba);
            (id, vec2(w as f32, h as f32))
        })
    }

    /// Returns (uploading lazily if needed) `(ImageId, natural_size)` for the official transparent SoundCloud logo.
    pub fn logo_entry(&mut self, ctx: &mut Context) -> (ImageId, Vec2) {
        *self.logo.get_or_insert_with(|| {
            let (w, h, rgba) = decode_png_rgba(LOGO_PNG);
            let id = upload_rgba(ctx, w, h, rgba);
            (id, vec2(w as f32, h as f32))
        })
    }

    /// Paints a crisp tinted Lucide icon inside `rect`.
    pub fn paint_icon(&mut self, ui: &mut Ui, bounds: Rect, icon: Icon, tint: Color) {
        let id = self.icon_id(ui.ctx, icon);
        ui.painter().image(bounds, 0.0, id, FULL_UV, tint);
    }

    /// Paints a crisp tinted square Lucide icon (`size x size`) centered at `center`.
    pub fn paint_icon_at(&mut self, ui: &mut Ui, center: Vec2, size: f32, icon: Icon, tint: Color) {
        let id = self.icon_id(ui.ctx, icon);
        let bounds = Rect::from_center_size(center, Vec2::splat(size));
        ui.painter().image(bounds, 0.0, id, FULL_UV, tint);
    }

    /// Paints a true-color FlagCDN country flag centered inside `bounds`, preserving aspect ratio.
    pub fn paint_flag(&mut self, ui: &mut Ui, bounds: Rect, country_code: Option<&str>) {
        let (id, nat) = self.flag_entry(ui.ctx, country_code);
        let fitted = fit_aspect_rect(bounds, nat);
        ui.painter().image(fitted, 2.5, id, FULL_UV, Color::WHITE);
    }

    /// Paints the redesigned SoundCloud brand logo centered inside `bounds`, preserving aspect ratio.
    pub fn paint_logo(&mut self, ui: &mut Ui, bounds: Rect) {
        let (id, nat) = self.logo_entry(ui.ctx);
        let fitted = fit_aspect_rect(bounds, nat);
        ui.painter().image(fitted, 0.0, id, FULL_UV, Color::WHITE);
    }
}

pub fn fit_aspect_rect(bounds: Rect, tex_size: Vec2) -> Rect {
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 || bounds.width() <= 0.0 || bounds.height() <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width() / tex_size.x).min(bounds.height() / tex_size.y);
    let size = vec2(tex_size.x * scale, tex_size.y * scale);
    Rect::from_center_size(bounds.center(), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_icons_are_crisp_64x64_white_rgba_pngs_with_zero_halo() {
        assert_eq!(Icon::ALL.len(), 44);
        assert_eq!(Icon::LOCK, Icon::Lock);
        assert_eq!(Icon::from_name("lock"), Some(Icon::LOCK));
        for &icon in Icon::ALL {
            assert_eq!(Icon::from_name(icon.as_str()), Some(icon));
            let img = image::load_from_memory(icon.png_bytes())
                .unwrap_or_else(|e| panic!("failed to decode icon {}: {e}", icon.as_str()))
                .to_rgba8();
            assert_eq!(
                img.dimensions(),
                (64, 64),
                "icon {} must be 64x64",
                icon.as_str()
            );
            let mut visible = 0usize;
            for px in img.pixels() {
                // Every pixel — including alpha == 0 — MUST have RGB == (255, 255, 255)
                // so rust-glass's straight box mipmap halve() and trilinear sampler never
                // blend black into icon edges.
                assert_eq!(
                    [px[0], px[1], px[2]],
                    [255, 255, 255],
                    "icon {} has non-white RGB pixel {:?} (would cause dark haloing)",
                    icon.as_str(),
                    px
                );
                if px[3] > 20 {
                    visible += 1;
                }
            }
            assert!(visible > 50, "icon {} appears empty", icon.as_str());
        }
    }

    #[test]
    fn play_and_pause_icons_are_solid_filled_with_clear_center_gap() {
        let pause = image::load_from_memory(Icon::Pause.png_bytes())
            .expect("pause.png decode")
            .to_rgba8();
        // Both vertical bars must be solid filled (opaque inside, NOT hollow "00" outlines)
        assert_eq!(
            pause.get_pixel(20, 32)[3],
            255,
            "left pause bar center must be solid opaque"
        );
        assert_eq!(
            pause.get_pixel(44, 32)[3],
            255,
            "right pause bar center must be solid opaque"
        );
        // Center gap between bars must be completely transparent so bars never merge at 14-20px
        for x in 29..=35 {
            assert_eq!(
                pause.get_pixel(x, 32)[3],
                0,
                "pause center gap at x={x} must be transparent"
            );
        }

        let play = image::load_from_memory(Icon::Play.png_bytes())
            .expect("play.png decode")
            .to_rgba8();
        // Triangle interior must be solid filled (opaque inside, NOT hollow outline)
        assert_eq!(
            play.get_pixel(30, 32)[3],
            255,
            "play triangle interior must be solid opaque"
        );
        assert_eq!(
            play.get_pixel(36, 32)[3],
            255,
            "play triangle center-right interior must be solid opaque"
        );

        // Alpha-weighted center of mass (cx, cy) must be dead-centered at (31.5, 31.5) ± 0.6px
        let mut sum_a = 0.0f64;
        let mut sum_x = 0.0f64;
        let mut sum_y = 0.0f64;
        for (x, y, px) in play.enumerate_pixels() {
            let a = px[3] as f64;
            sum_a += a;
            sum_x += (x as f64) * a;
            sum_y += (y as f64) * a;
        }
        let cx = sum_x / sum_a;
        let cy = sum_y / sum_a;
        assert!(
            (cx - 31.5).abs() <= 0.6 && (cy - 31.5).abs() <= 0.6,
            "play.png alpha-weighted center of mass ({cx:.3}, {cy:.3}) must be within ±0.6px of (31.5, 31.5)"
        );
    }

    #[test]
    fn all_flags_decode_cleanly_with_un_fallback() {
        assert_eq!(SUPPORTED_FLAGS.len(), 46);
        for &cc in SUPPORTED_FLAGS {
            let img = image::load_from_memory(flag_png_bytes(cc))
                .unwrap_or_else(|e| panic!("failed to decode flag {cc}: {e}"));
            assert_eq!(img.width(), 80, "flag {cc} expected width 80");
            assert!(img.height() >= 32, "flag {cc} unexpected height");
        }
        assert_eq!(normalize_country_code("UK"), "gb");
        assert_eq!(normalize_country_code(" de "), "de");
        assert_eq!(normalize_country_code("zz"), "un");
        assert!(has_flag("de"));
        assert!(!has_flag("zz"));
    }

    #[test]
    fn brand_logo_is_transparent_official_orange_and_app_icon_is_intact() {
        let logo = image::load_from_memory(LOGO_PNG)
            .expect("logo.png decode")
            .to_rgba8();
        assert_eq!(logo.dimensions(), (LOGO_WIDTH, LOGO_HEIGHT));
        assert!(
            (logo_aspect_ratio() - (LOGO_WIDTH as f32 / LOGO_HEIGHT as f32)).abs() < 1e-6
        );
        assert_eq!(
            logo.get_pixel(0, 0)[3],
            0,
            "logo top-left corner must be transparent"
        );
        assert_eq!(
            logo.get_pixel(LOGO_WIDTH - 1, 0)[3],
            0,
            "logo top-right corner must be transparent"
        );
        assert_eq!(
            logo.get_pixel(0, LOGO_HEIGHT - 1)[3],
            0,
            "logo bottom-left corner must be transparent"
        );
        assert_eq!(
            logo.get_pixel(LOGO_WIDTH - 1, LOGO_HEIGHT - 1)[3],
            0,
            "logo bottom-right corner must be transparent"
        );
        // Right cloud body (around 70% x, 65% y) must be solid opaque orange
        assert_eq!(
            logo.get_pixel((LOGO_WIDTH * 7) / 10, (LOGO_HEIGHT * 65) / 100)[3],
            255,
            "logo cloud body must be opaque"
        );
        // Every pixel must hold pure #FF5500 color-bleed so trilinear/mipmap filtering has zero dark fringe
        for px in logo.pixels() {
            assert_eq!(
                [px[0], px[1], px[2]],
                [255, 85, 0],
                "logo pixel {:?} must have pure #FF5500 RGB",
                px
            );
        }

        let icon = app_window_icon();
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        assert_eq!(
            icon.rgba[3], 0,
            "app icon top-left corner must be transparent"
        );
        let center_idx = ((128 * 256 + 128) * 4 + 3) as usize;
        assert_eq!(icon.rgba[center_idx], 255, "app icon center must be opaque");
    }
}
