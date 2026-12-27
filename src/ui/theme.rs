use crate::config::ThemeMode;
use rust_glass::Painter;
use rust_glass::prelude::*;

// Deliberate single SoundCloud accent + semantic status colors only (exact #FF5500!)
pub const SC_ORANGE: Color = Color::rgb(1.0, 85.0 / 255.0, 0.0);
pub const SC_ORANGE_HOVER: Color = Color::rgb(1.0, 110.0 / 255.0, 36.0 / 255.0);
pub const SC_VERIFIED_BLUE: Color = Color::rgb(56.0 / 255.0, 151.0 / 255.0, 240.0 / 255.0);
pub const SC_SUCCESS: Color = Color::rgb(34.0 / 255.0, 197.0 / 255.0, 94.0 / 255.0);
pub const SC_DANGER: Color = Color::rgb(239.0 / 255.0, 68.0 / 255.0, 68.0 / 255.0);

// Strict 3-size body scale (>= 13px everywhere!) + exempt Brand & Display scales (SKILL.md)
pub const FONT_DISPLAY: f32 = 28.0; // Primary H1 / Hero display title (exempt)
pub const FONT_BRAND: f32 = 18.0; // Navbar brand scale (exempt)
pub const FONT_HEADING: f32 = 19.0; // Scale step 1: section headings (H2)
pub const FONT_BODY: f32 = 14.0; // Scale step 2: body prose, titles, controls
pub const FONT_SMALL: f32 = 13.0; // Scale step 3: secondary metadata, timestamps, captions

// Floating bar geometry constants
pub const NAVBAR_TOP_MARGIN: f32 = 8.0;
pub const NAVBAR_HEIGHT: f32 = 56.0;
pub const PLAYER_BAR_BOTTOM_MARGIN: f32 = 10.0;
pub const PLAYER_BAR_HEIGHT: f32 = 68.0;
pub const BAR_SIDE_MARGIN: f32 = 12.0;

pub const fn rgb8(r: u8, g: u8, b: u8) -> Color {
    Color::rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

pub const fn rgba8(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::rgba(
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    )
}

pub const fn style_display() -> TextStyle {
    TextStyle::new(FONT_DISPLAY).weight(Weight::Bold)
}

pub const fn style_brand() -> TextStyle {
    TextStyle::new(FONT_BRAND).weight(Weight::Semibold)
}

pub const fn style_heading() -> TextStyle {
    TextStyle::new(FONT_HEADING).weight(Weight::Semibold)
}

pub const fn style_body() -> TextStyle {
    TextStyle::new(FONT_BODY).weight(Weight::Regular)
}

pub const fn style_body_bold() -> TextStyle {
    TextStyle::new(FONT_BODY).weight(Weight::Semibold)
}

pub const fn style_small() -> TextStyle {
    TextStyle::new(FONT_SMALL).weight(Weight::Regular)
}

pub const fn style_small_bold() -> TextStyle {
    TextStyle::new(FONT_SMALL).weight(Weight::Semibold)
}

#[derive(Debug, Clone, Copy)]
pub struct SoundCloudPalette {
    pub is_dark: bool,
    pub bg: Color,
    pub bg_alt: Color,
    pub surface_elevated: Color,
    pub surface_hover: Color,
    pub navbar_text: Color,
    pub navbar_muted: Color,
    pub divider: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub wave_unplayed: Color,
    pub wave_unplayed_reflect: Color,
    pub wave_played_reflect: Color,
}

impl SoundCloudPalette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            // True OLED pitch black (#000000 / #040406) with recessed OLED surfaces (#0A0A0D / #121216)
            // and WCAG AA >= 4.5:1 text contrast everywhere.
            ThemeMode::Dark => Self {
                is_dark: true,
                bg: rgb8(0, 0, 0),
                bg_alt: rgb8(4, 4, 6),
                surface_elevated: rgba8(18, 18, 22, 242),
                surface_hover: rgba8(28, 28, 35, 248),
                navbar_text: rgb8(247, 247, 250),
                navbar_muted: rgb8(168, 168, 180),
                divider: rgba8(255, 255, 255, 16),
                text_primary: rgb8(247, 247, 250),
                text_secondary: rgb8(182, 182, 196),
                text_muted: rgb8(142, 142, 156),
                wave_unplayed: rgb8(96, 96, 108),
                wave_unplayed_reflect: rgb8(46, 46, 56),
                wave_played_reflect: rgb8(152, 62, 18),
            },
            // Architectural gallery stone light with crisp contrast
            ThemeMode::Light => Self {
                is_dark: false,
                bg: rgb8(244, 244, 241),
                bg_alt: rgb8(234, 233, 228),
                surface_elevated: rgba8(236, 236, 232, 238),
                surface_hover: rgba8(224, 224, 219, 245),
                navbar_text: rgb8(20, 20, 24),
                navbar_muted: rgb8(88, 88, 98),
                divider: rgba8(18, 18, 24, 26),
                text_primary: rgb8(18, 18, 22),
                text_secondary: rgb8(80, 80, 90),
                text_muted: rgb8(102, 102, 112),
                wave_unplayed: rgb8(136, 136, 146),
                wave_unplayed_reflect: rgb8(198, 198, 204),
                wave_played_reflect: rgb8(244, 162, 118),
            },
        }
    }
}

/// Deep dark smoked obsidian Liquid Glass preset for interactive controls on OLED black.
pub fn smoked_regular_material() -> Material {
    Material {
        refraction: 17.0,
        depth: 12.0,
        outer_refraction: 2.5,
        outer_depth: 3.5,
        dispersion: 0.06,
        blur: 8.5,
        dark_range: (0.022, 0.21),
        range_slope: (0.34, 0.40),
        saturation: 1.08,
        rim: 0.20,
        rim_width: 0.72,
        rim_base: 0.08,
        dark_edge: 0.86,
        inner_glow: 0.05,
        inner_shadow: 0.04,
        shadow: 0.26,
        shadow_radius: 14.0,
        shadow_y: 5.0,
        tint: Some(rgba8(7, 7, 11, 146)),
        tint_follow: 0.24,
        ..Material::REGULAR
    }
}

/// Deep dark smoked obsidian Liquid Glass preset for floating panels, modals, popups & dropdowns.
pub fn smoked_thick_material() -> Material {
    Material {
        refraction: 24.0,
        depth: 18.0,
        outer_refraction: 3.0,
        outer_depth: 4.5,
        dispersion: 0.06,
        blur: 14.0,
        dark_range: (0.014, 0.16),
        range_slope: (0.34, 0.34),
        saturation: 1.12,
        rim: 0.22,
        rim_width: 0.72,
        rim_base: 0.09,
        dark_edge: 0.88,
        inner_glow: 0.05,
        inner_shadow: 0.05,
        shadow: 0.38,
        shadow_radius: 26.0,
        shadow_y: 8.0,
        shadow_tint: 0.18,
        tint: Some(rgba8(5, 5, 8, 184)),
        tint_follow: 0.18,
        ..Material::THICK
    }
}

/// Applies SoundCloud OLED black + smoked obsidian Liquid Glass tokens onto `rust_glass::Context`.
pub fn apply_glass_theme(ctx: &mut Context, mode: ThemeMode, smooth_animations: bool) {
    let pal = SoundCloudPalette::for_mode(mode);
    ctx.theme.dark = pal.is_dark;
    ctx.theme.accent = SC_ORANGE;
    ctx.theme.glass_tint = 0.35;
    ctx.theme.adaptive = false;
    ctx.theme.reduce_motion = !smooth_animations;
    ctx.theme.control_height = 34.0;
    ctx.theme.spacing = 10.0;
    ctx.theme.body_size = FONT_BODY;
    ctx.theme.caption_size = FONT_SMALL;
    ctx.theme.title_size = FONT_HEADING;
    ctx.theme.typography.large_title = style_display();
    ctx.theme.typography.large_subtitle = style_body();
    ctx.theme.typography.bar_title = style_brand();
    ctx.theme.typography.bar_subtitle = style_small();
    ctx.theme.typography.bar_label = style_body_bold();
    ctx.theme.typography.search_hint = style_body();
    ctx.clear_color = pal.bg;

    if pal.is_dark {
        ctx.theme.regular = smoked_regular_material();
        ctx.theme.thick = smoked_thick_material();
        ctx.theme.clear = Material {
            dark_range: (0.018, 0.38),
            tint: Some(rgba8(6, 6, 10, 104)),
            tint_follow: 0.25,
            rim: 0.20,
            rim_base: 0.08,
            ..Material::CLEAR
        };
    } else {
        ctx.theme.regular = Material::REGULAR;
        ctx.theme.thick = Material::THICK;
        ctx.theme.clear = Material::CLEAR;
    }
}

/// Deep smoked Liquid Glass material for the top floating navbar and bottom floating player bar.
pub fn floating_bar_material(dark: bool) -> Material {
    if dark {
        Material {
            refraction: 20.0,
            depth: 15.0,
            outer_refraction: 3.0,
            outer_depth: 4.0,
            blur: 14.0,
            dispersion: 0.06,
            dark_range: (0.012, 0.15),
            range_slope: (0.34, 0.32),
            saturation: 1.10,
            rim: 0.22,
            rim_width: 0.72,
            rim_base: 0.08,
            dark_edge: 0.88,
            inner_glow: 0.05,
            inner_shadow: 0.04,
            shadow: 0.38,
            shadow_radius: 22.0,
            shadow_y: 7.0,
            tint: Some(rgba8(5, 5, 8, 188)),
            tint_follow: 0.16,
            ..Material::REGULAR
        }
    } else {
        Material {
            refraction: 20.0,
            depth: 14.0,
            blur: 11.0,
            dispersion: 0.08,
            rim: 0.38,
            rim_base: 0.18,
            dark_edge: 0.54,
            shadow: 0.14,
            shadow_radius: 18.0,
            shadow_y: 6.0,
            ..Material::REGULAR
        }
    }
}

/// Sleek frosted obsidian glass pill capsule for the top-right window controls (`— □ ×`).
pub fn window_pill_material(dark: bool) -> Material {
    if dark {
        Material {
            refraction: 14.0,
            depth: 10.0,
            blur: 9.0,
            dispersion: 0.04,
            dark_range: (0.010, 0.14),
            rim: 0.20,
            rim_width: 0.70,
            rim_base: 0.09,
            dark_edge: 0.85,
            inner_glow: 0.04,
            shadow: 0.14,
            shadow_radius: 8.0,
            shadow_y: 2.0,
            tint: Some(rgba8(8, 8, 12, 174)),
            tint_follow: 0.22,
            ..Material::REGULAR
        }
    } else {
        Material {
            refraction: 14.0,
            depth: 10.0,
            blur: 8.0,
            dispersion: 0.05,
            light_range: (0.72, 0.98),
            rim: 0.36,
            rim_width: 0.75,
            rim_base: 0.20,
            dark_edge: 0.45,
            shadow: 0.08,
            shadow_radius: 8.0,
            shadow_y: 2.0,
            tint: Some(rgba8(245, 245, 248, 130)),
            tint_follow: 0.4,
            ..Material::REGULAR
        }
    }
}

/// Subtle dark smoked Liquid Glass card material for Settings sections, auth banners, and guest cards.
pub fn glass_card_material(dark: bool) -> Material {
    if dark {
        Material {
            refraction: 14.0,
            depth: 12.0,
            blur: 10.0,
            dispersion: 0.04,
            dark_range: (0.018, 0.16),
            range_slope: (0.34, 0.34),
            rim: 0.16,
            rim_width: 0.68,
            rim_base: 0.06,
            dark_edge: 0.85,
            inner_glow: 0.04,
            shadow: 0.22,
            shadow_radius: 14.0,
            shadow_y: 5.0,
            tint: Some(rgba8(8, 8, 13, 172)),
            tint_follow: 0.20,
            ..Material::REGULAR
        }
    } else {
        Material {
            refraction: 14.0,
            depth: 12.0,
            blur: 9.0,
            dispersion: 0.04,
            rim: 0.30,
            rim_base: 0.14,
            shadow: 0.06,
            shadow_radius: 12.0,
            shadow_y: 4.0,
            ..Material::REGULAR
        }
    }
}

/// Paints a true OLED pitch-black canvas (`#000000` / `#040406`) with lush, dark-OLED-friendly
/// beat-reactive ambient color pools derived from the active track's artwork palette.
///
/// When `reactive_enabled` is true and a track is playing, 3 slow-drifting soft glowing orbs
/// pulse smoothly in rhythm with `bass_level` and `beat_pulse` (and refract softly through the
/// floating Liquid Glass bars). When paused or disabled, intensity smoothly glides down to calm
/// OLED black with zero strobe or overdraw.
#[allow(clippy::too_many_arguments)]
pub fn paint_ambient_backdrop(
    ctx: &mut Context,
    pal: &SoundCloudPalette,
    palette: Option<[Color; 3]>,
    reactive_enabled: bool,
    is_playing: bool,
    bass_level: f32,
    beat_pulse: f32,
) {
    let active = reactive_enabled && is_playing;
    let intensity = ctx
        .animate_bool(
            Id::new("sc_reactive_intensity"),
            active,
            Tuning::new(0.72, 1.0),
        )
        .clamp(0.0, 1.0);

    let targets = palette.unwrap_or([SC_ORANGE, rgb8(185, 62, 18), rgb8(95, 38, 128)]);
    let color_smooth = Tuning::new(0.85, 1.0);
    let mut colors = [SC_ORANGE; 3];
    for (i, target) in targets.iter().enumerate() {
        let r = ctx
            .animate(Id::new(("sc_amb_c", i, 0u8)), target.r, color_smooth)
            .clamp(0.0, 1.0);
        let g = ctx
            .animate(Id::new(("sc_amb_c", i, 1u8)), target.g, color_smooth)
            .clamp(0.0, 1.0);
        let b = ctx
            .animate(Id::new(("sc_amb_c", i, 2u8)), target.b, color_smooth)
            .clamp(0.0, 1.0);
        colors[i] = Color::rgb(r, g, b);
    }

    let bass_target = if active {
        bass_level.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let pulse_target = if active {
        beat_pulse.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let smooth_bass = ctx
        .animate(Id::new("sc_amb_bass"), bass_target, Tuning::new(0.18, 0.92))
        .clamp(0.0, 1.0);
    let smooth_pulse = ctx
        .animate(
            Id::new("sc_amb_pulse"),
            pulse_target,
            Tuning::new(0.14, 0.86),
        )
        .clamp(0.0, 1.0);

    // Gentle continuous non-repeating Lissajous orbital drift across the full OLED canvas
    let phase_id = Id::new("sc_amb_phase");
    let mut phase: f32 = ctx.get(phase_id);
    if intensity > 0.01 {
        phase += ctx.dt * (0.34 + smooth_bass * 0.42);
        if phase > 10_000.0 {
            phase -= 10_000.0;
        }
        ctx.set(phase_id, phase);
    }

    let s = ctx.screen;
    let screen = s.expand(64.0);
    let w = s.width().max(320.0);
    let h = s.height().max(240.0);

    let (top_left, bottom_right) = if pal.is_dark {
        (pal.bg.lerp(colors[0], 0.028 * intensity), pal.bg_alt)
    } else {
        (
            pal.bg.lerp(colors[0], 0.075 * intensity),
            pal.bg_alt.lerp(colors[1], 0.045 * intensity),
        )
    };

    let mut p = ctx.background();
    p.gradient(screen, 0.0, top_left, bottom_right, vec2(0.42, 1.0));

    if intensity <= 0.005 {
        return;
    }

    let mode_scale = if pal.is_dark { 1.0 } else { 0.72 };
    let energy = (smooth_bass * 0.65 + smooth_pulse * 0.55).clamp(0.0, 1.15);

    // Orb 1: Primary artwork color — wide figure-8 glide across upper/mid/lower canvas
    let c1 = vec2(
        s.min.x + w * (0.50 + 0.36 * (phase * 0.55).sin()),
        s.min.y + h * (0.46 + 0.32 * (phase * 0.37 + 0.8).cos()),
    );
    let r1 = (w * 0.24).clamp(180.0, 360.0) * (1.0 + energy * 0.17);
    let a1 = (0.13 + smooth_bass * 0.08 + smooth_pulse * 0.07) * intensity * mode_scale;
    p.shadow(
        Rect::from_center_size(c1, vec2(r1 * 2.2, r1 * 1.45)),
        Corner::Capsule,
        150.0 + smooth_pulse * 42.0,
        colors[0].alpha(a1),
    );

    // Orb 2: Secondary artwork color — counter-orbiting deep color pool across full screen
    let c2 = vec2(
        s.min.x + w * (0.50 + 0.35 * (phase * 0.43 + 2.1).cos()),
        s.min.y + h * (0.54 + 0.33 * (phase * 0.61 + 1.3).sin()),
    );
    let r2 = (w * 0.25).clamp(190.0, 380.0) * (1.0 + smooth_bass * 0.19 + smooth_pulse * 0.09);
    let a2 = (0.12 + smooth_bass * 0.09 + smooth_pulse * 0.06) * intensity * mode_scale;
    p.shadow(
        Rect::from_center_size(c2, vec2(r2 * 2.2, r2 * 1.45)),
        Corner::Capsule,
        165.0 + smooth_bass * 44.0,
        colors[1].alpha(a2),
    );

    // Orb 3: Tertiary harmonic color — slow diagonal Lissajous drift through the viewport
    let c3 = vec2(
        s.min.x + w * (0.50 + 0.33 * (phase * 0.31 + 4.0).sin()),
        s.min.y + h * (0.50 + 0.31 * (phase * 0.49 + 2.7).cos()),
    );
    let r3 = (w * 0.20).clamp(150.0, 300.0) * (1.0 + smooth_pulse * 0.21);
    let a3 = (0.085 + smooth_pulse * 0.085 + smooth_bass * 0.045) * intensity * mode_scale;
    p.shadow(
        Rect::from_center_size(c3, vec2(r3 * 2.0, r3 * 1.5)),
        Corner::Capsule,
        145.0 + smooth_pulse * 38.0,
        colors[2].alpha(a3),
    );
}

/// Paints an atmospheric artwork-tinted hero banner (used on Track Detail, Playlist Detail, Profile).
pub fn paint_gradient_hero(painter: &mut Painter, rect_area: Rect, accent: Color, is_dark: bool) {
    let base_dark = if is_dark {
        rgb8(8, 8, 11)
    } else {
        rgb8(34, 34, 42)
    };
    let start = base_dark.lerp(accent, if is_dark { 0.18 } else { 0.42 });
    let end = base_dark.lerp(accent, if is_dark { 0.06 } else { 0.14 });
    painter.gradient(rect_area, 16.0, start, end, vec2(1.0, 0.35));
    // Deep lower horizon vignette for effortless WCAG AA contrast behind white display text
    let scrim = Rect {
        min: vec2(rect_area.min.x, rect_area.min.y + rect_area.height() * 0.42),
        max: rect_area.max,
    };
    painter.gradient(
        scrim,
        Corner::Each([0.0, 0.0, 16.0, 16.0]),
        Color::TRANSPARENT,
        Color::black(if is_dark { 0.50 } else { 0.34 }),
        vec2(0.0, 1.0),
    );
    painter.stroke(
        rect_area,
        16.0,
        1.0,
        Color::white(if is_dark { 0.09 } else { 0.12 }),
    );
}

/// Crisp 1px hairline divider that groups content without nested card boxes.
pub fn hairline_divider(ui: &mut Ui, pal: &SoundCloudPalette) {
    let w = ui.available_width().max(1.0);
    let r = ui.allocate(vec2(w, 1.0));
    let y = r.center().y;
    ui.painter()
        .line(vec2(r.min.x, y), vec2(r.max.x, y), 1.0, pal.divider);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_theme_is_true_oled_black_with_smoked_obsidian_glass() {
        let pal = SoundCloudPalette::for_mode(ThemeMode::Dark);
        assert_eq!(pal.bg, rgb8(0, 0, 0));
        assert_eq!(pal.bg_alt, rgb8(4, 4, 6));

        let bar = floating_bar_material(true);
        assert!(bar.dark_range.0 < 0.03);
        assert!(bar.dark_range.1 < 0.20);
        assert!(bar.tint.is_some());

        let thick = smoked_thick_material();
        assert!(thick.dark_range.1 < 0.20);

        let rpc = crate::config::DiscordRpcConfig::default();
        assert_eq!(rpc.client_id, crate::discord_rpc::DEFAULT_SOUNDCLOUD_CLIENT_ID);
    }

    #[test]
    fn ambient_backdrop_has_no_black_band() {
        use rust_glass::headless::Headless;
        struct AmbTest;
        impl App for AmbTest {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                let pal = SoundCloudPalette::for_mode(ThemeMode::Dark);
                apply_glass_theme(ctx, ThemeMode::Dark, true);
                let palette = [rgb8(170, 128, 120), rgb8(130, 96, 94), rgb8(88, 66, 72)];
                paint_ambient_backdrop(ctx, &pal, Some(palette), true, true, 0.5, 0.4);
            }
        }
        let mut h = Headless::new(1280, 820, 1.0).expect("headless gpu");
        let mut app = AmbTest;
        for _ in 0..90 {
            h.step(&mut app, 1.0 / 60.0, &[]);
        }
        let rgba = h.pixels();
        let mut dips = 0usize;
        let mut min_after_bright = 255u8;
        for y in 200..750 {
            let mut prev = 0u8;
            for x in 100..1180 {
                let idx = (y * 1280 + x) * 4;
                let r = rgba[idx];
                let g = rgba[idx + 1];
                let b = rgba[idx + 2];
                let a = rgba[idx + 3];
                if prev >= 12 && r == 0 && g == 0 && b == 0 {
                    dips += 1;
                    min_after_bright = min_after_bright.min(a);
                }
                prev = r;
            }
        }
        eprintln!("HEADLESS_DIPS={dips}, min_a={min_after_bright}");
        assert_eq!(dips, 0, "ambient backdrop produced sudden black band!");
    }
}
