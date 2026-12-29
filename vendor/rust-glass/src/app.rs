//! Window host: event loop, surface, clipboard, input method and the bridge
//! to screen readers. Draws only when something changes; an idle window uses
//! no CPU or GPU time.

use std::collections::VecDeque;
use std::io::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, KeyCode, NamedKey, PhysicalKey};
use winit::window::Theme as WinitTheme;
use winit::window::{CursorIcon, ResizeDirection as WinitResizeDirection, Window, WindowId};

use crate::color::Color;
use crate::context::{Context, Cursor, HostCommand, ResizeDirection, Waker};
use crate::geometry::{Rect, Vec2, vec2};
pub use crate::gpu::{FrameStats, Quality};
use crate::gpu::{Gpu, Renderer};
use crate::input::{Event, Key, Modifiers};

/// Timings of recent frames, passed to [`App::update`].
///
/// `ui_ms`, `encode_ms`, `interval_ms` and `gpu.gpu_ms` are smoothed over
/// many frames, which suits a readout. To find a hitch, look at [`Self::last`]
/// and [`Self::peak`], or set the environment variable `RUST_GLASS_TRACE` to a
/// file name to have every frame written there.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameInfo {
    /// Time spent in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time spent sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// What the renderer did.
    pub gpu: FrameStats,
    /// Time between frames while animating, in milliseconds.
    pub interval_ms: f32,
    /// The last frame, not smoothed.
    pub last: FrameTimes,
    /// The slowest values of the frames in the last two seconds.
    pub peak: FrameTimes,
}

/// Timings of one frame, or the largest of several. See [`FrameInfo`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTimes {
    /// Time in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// GPU time in milliseconds, where the GPU can measure it. The GPU
    /// reports it a frame or two late.
    pub gpu_ms: Option<f32>,
    /// Time since the frame before, in milliseconds. 0 after an idle gap.
    pub interval_ms: f32,
}

impl FrameTimes {
    fn max(self, o: FrameTimes) -> FrameTimes {
        FrameTimes {
            ui_ms: self.ui_ms.max(o.ui_ms),
            encode_ms: self.encode_ms.max(o.encode_ms),
            gpu_ms: match (self.gpu_ms, o.gpu_ms) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            },
            interval_ms: self.interval_ms.max(o.interval_ms),
        }
    }
}

/// The largest timings of the last two seconds.
#[derive(Default)]
pub(crate) struct Peaks(VecDeque<(f64, FrameTimes)>);

impl Peaks {
    pub(crate) fn add(&mut self, time: f64, t: FrameTimes) -> FrameTimes {
        self.0.push_back((time, t));
        while self.0.front().is_some_and(|(at, _)| time - at > 2.0) {
            self.0.pop_front();
        }
        self.0.iter().fold(FrameTimes::default(), |m, (_, t)| m.max(*t))
    }
}

/// Your application. [`run`] calls it to draw each frame.
pub trait App {
    /// Called once, before the first frame. Load images here.
    fn setup(&mut self, _ctx: &mut Context) {}
    /// Called when the GPU was reset, for example by a driver update. The
    /// window goes on by itself, but images added with
    /// [`Context::add_image`] are gone: add them again and use the new ids.
    fn images_lost(&mut self, _ctx: &mut Context) {}
    /// Describes the whole interface for this frame. Runs only when something
    /// changed or an animation is running.
    fn update(&mut self, ctx: &mut Context, info: &FrameInfo);
    /// Called when a file is dropped on the window.
    fn file_dropped(&mut self, _ctx: &mut Context, _path: &std::path::Path) {}
    /// Called when the user closes the window. Return `false` to keep the
    /// app running, for example after hiding the window with
    /// [`Context::hide_window`] to keep it in the tray.
    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        true
    }
    /// Called once with the window, after it is created and before it is
    /// shown. It gives the platform handle for calls rust-glass does not make
    /// itself, through `winit::raw_window_handle::HasWindowHandle`.
    fn window_created(&mut self, _window: &winit::window::Window) {}
}

/// An image for the window and the task bar, in RGBA order with 8 bits per
/// channel.
#[derive(Clone, Debug)]
pub struct WindowIcon {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The pixels, row by row.
    pub rgba: Vec<u8>,
}

/// Settings of the window opened by [`run`].
#[derive(Clone, Debug)]
pub struct Options {
    /// Window title.
    pub title: String,
    /// Initial size in points. The window is made smaller if the screen is.
    pub size: (f32, f32),
    /// Smallest size in points. `None`, the default, takes it from the
    /// content: the smallest window that keeps every panel and region at
    /// the size its content needs, see [`Context::min_window_size`].
    pub min_size: Option<(f32, f32)>,
    /// Wait for the display refresh before showing a frame.
    pub vsync: bool,
    /// Prefer the integrated GPU on machines with two.
    pub low_power: bool,
    /// Show the window once the first frame is ready. With `false` the app
    /// starts hidden and shows it with [`Context::show_window`].
    pub visible: bool,
    /// Show the native OS title bar and window frame. Set `false` for a
    /// frameless window with custom title bar controls. On Windows, DWM drop
    /// shadow and Windows 11 rounded corners are preserved when frameless.
    pub decorations: bool,
    /// Icon of the window and the task bar. Windows and X11 only.
    pub icon: Option<WindowIcon>,
    /// The title bar follows [`Theme::dark`](crate::Theme::dark): a dark
    /// title bar on a dark theme.
    pub title_bar_follows_theme: bool,
    /// Title bar background for the light and the dark theme. Windows 11
    /// only; elsewhere the system draws the title bar.
    pub title_bar_colors: Option<[Color; 2]>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            title: "rust-glass".into(),
            size: (1180.0, 780.0),
            min_size: None,
            vsync: true,
            low_power: true,
            visible: true,
            decorations: true,
            icon: None,
            title_bar_follows_theme: true,
            title_bar_colors: None,
        }
    }
}

/// Events sent to the event loop from other threads.
#[derive(Debug)]
pub(crate) enum HostEvent {
    Access(accesskit_winit::Event),
    Wake,
}

impl From<accesskit_winit::Event> for HostEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        HostEvent::Access(e)
    }
}

/// Writes frames to the file named by `RUST_GLASS_TRACE`.
struct Trace {
    out: std::io::BufWriter<std::fs::File>,
    /// First input since the last frame, and what it was.
    input: Option<(Instant, &'static str)>,
}

impl Trace {
    fn open() -> Option<Self> {
        let path = std::env::var_os("RUST_GLASS_TRACE")?;
        match std::fs::File::create(&path) {
            Ok(f) => Some(Trace { out: std::io::BufWriter::new(f), input: None }),
            Err(e) => {
                log::warn!("cannot write the trace to {}: {e}", path.to_string_lossy());
                None
            }
        }
    }
}

/// Runs one frame of UI code, again when sizes were guessed.
pub(crate) fn run_ui(
    ctx: &mut Context,
    app: &mut dyn App,
    info: &FrameInfo,
    size: crate::geometry::Vec2,
    ppp: f32,
    time: f64,
    events: &[Event],
) {
    ctx.begin_frame(size, ppp, time, events);
    app.update(ctx, info);
    ctx.end_frame();
    let mut tries = 0;
    while ctx.wants_relayout() && tries < 3 {
        tries += 1;
        ctx.begin_frame(size, ppp, time, &[]);
        app.update(ctx, info);
        ctx.end_frame();
    }
    if ctx.wants_relayout() {
        ctx.request_repaint();
    }
}

struct Live {
    window: Arc<Window>,
    /// `None` only while a lost device is replaced.
    graphics: Option<Graphics>,
    /// How often in a row a new device could not be made.
    failed: u32,
    cursor: Cursor,
    access: accesskit_winit::Adapter,
    /// Caret rectangle given to the input method, `None` while no field has focus.
    ime: Option<Rect>,
    /// The touch that moves the pointer. Other fingers do nothing.
    finger: Option<u64>,
}

/// What is drawn with: gone as a whole when the graphics device is lost.
struct Graphics {
    gpu: Gpu,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
}

impl Graphics {
    fn new(window: &Arc<Window>, o: &Options) -> Result<Self, String> {
        let instance = Gpu::instance();
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let gpu = Gpu::new(instance, Some(&surface), o.low_power)?;
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .or(caps.formats.first().copied())
            .ok_or("the surface is not supported by the adapter")?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("the surface is not supported by the adapter")?;
        config.format = format;
        // On Windows Vulkan (especially NVIDIA with high-refresh / VRR displays), PresentMode::Fifo
        // with desired_maximum_frame_latency=1 stalls the WDDM 3D engine semaphore and causes huge
        // 50-90% GPU spikes in Task Manager. Since our frame loop paces animations cleanly at <=60 FPS
        // and Windows DWM composites windowed apps tear-free, prefer Mailbox/Immediate with latency=2!
        config.present_mode = if cfg!(target_os = "windows")
            && gpu.adapter.get_info().backend == wgpu::Backend::Vulkan
        {
            if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
                wgpu::PresentMode::Mailbox
            } else if caps.present_modes.contains(&wgpu::PresentMode::Immediate) {
                wgpu::PresentMode::Immediate
            } else {
                wgpu::PresentMode::AutoVsync
            }
        } else if o.vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        config.desired_maximum_frame_latency = 2;
        surface.configure(&gpu.device, &config);
        let renderer = Renderer::new(&gpu, format);
        log::info!("rendering on {}", gpu.describe());
        Ok(Self { gpu, surface, config, renderer })
    }
}

struct Host<A: App> {
    app: A,
    ctx: Context,
    options: Options,
    live: Option<Live>,
    proxy: EventLoopProxy<HostEvent>,
    events: Vec<Event>,
    start: Instant,
    last: Instant,
    info: FrameInfo,
    clipboard: Option<arboard::Clipboard>,
    redraw: bool,
    was_animating: bool,
    error: Option<String>,
    /// When the app asked for a frame with `request_repaint_after`.
    wake_at: Option<Instant>,
    peaks: Peaks,
    trace: Option<Trace>,
    window_dark: Option<bool>,
    /// The minimum size last given to the window, from the content.
    min_applied: Option<Vec2>,
    /// Latest modifier key state observed from the event loop, used
    /// immediately by keyboard shortcuts arriving before the next frame.
    modifiers: Modifiers,
    /// Whether the window currently has OS focus.
    focused: bool,
    /// Whether the window is completely occluded behind other windows.
    occluded: bool,
    /// Forces a swapchain present even when damage is empty (first frame / resize / unocclude).
    force_present: bool,
    /// Remembers whether the window was maximized before entering borderless fullscreen.
    was_maximized_before_fullscreen: bool,
}

/// Opens a window and runs `app` until the window closes.
///
/// # Errors
///
/// Returns an error when the window or the GPU cannot be set up.
pub fn run(options: Options, app: impl App + 'static) -> Result<(), String> {
    let start = Instant::now();
    let el = EventLoop::<HostEvent>::with_user_event().build().map_err(|e| e.to_string())?;
    let mut host = Host {
        app,
        ctx: Context::new(),
        options,
        live: None,
        proxy: el.create_proxy(),
        events: Vec::new(),
        start,
        last: Instant::now(),
        info: FrameInfo::default(),
        clipboard: None,
        redraw: true,
        was_animating: false,
        error: None,
        wake_at: None,
        peaks: Peaks::default(),
        trace: Trace::open(),
        window_dark: None,
        min_applied: None,
        modifiers: Modifiers::default(),
        focused: true,
        occluded: false,
        force_present: true,
        was_maximized_before_fullscreen: false,
    };
    el.run_app(&mut host).map_err(|e| e.to_string())?;
    match host.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl<A: App> Host<A> {
    fn create(&mut self, el: &ActiveEventLoop) -> Result<Live, String> {
        let o = &self.options;
        let attrs = Window::default_attributes()
            .with_title(&o.title)
            .with_inner_size(LogicalSize::new(o.size.0, o.size.1))
            .with_decorations(o.decorations)
            // Shown after the first frame, so there is no flash.
            .with_visible(false);
        #[cfg(target_os = "windows")]
        let attrs = if !o.decorations {
            use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
            attrs.with_undecorated_shadow(true).with_corner_preference(CornerPreference::Round)
        } else {
            attrs
        };
        let attrs = match o.min_size {
            Some((w, h)) => attrs.with_min_inner_size(LogicalSize::new(w, h)),
            None => attrs,
        };
        let attrs = match &o.icon {
            Some(i) => match winit::window::Icon::from_rgba(i.rgba.clone(), i.width, i.height) {
                Ok(icon) => attrs.with_window_icon(Some(icon)),
                Err(e) => {
                    log::warn!("window icon: {e}");
                    attrs
                }
            },
            None => attrs,
        };
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let proxy = self.proxy.clone();
        self.ctx.set_waker(Waker(Arc::new(move || {
            let _ = proxy.send_event(HostEvent::Wake);
        })));
        // Must exist before the window is shown.
        let access = accesskit_winit::Adapter::with_event_loop_proxy(el, &window, self.proxy.clone());
        fit_on_screen(&window);
        let graphics = Some(Graphics::new(&window, o)?);
        let cursor = Cursor::Default;
        Ok(Live { window, graphics, failed: 0, cursor, access, ime: None, finger: None })
    }

    /// Replaces a lost graphics device and everything made with it. A driver
    /// that restarts may take a while, so it tries again for some seconds
    /// before it gives up. Returns `false` while there is nothing to draw
    /// with.
    fn restore_graphics(&mut self) -> bool {
        let Some(live) = &mut self.live else { return false };
        if live.graphics.as_ref().is_some_and(|g| !g.gpu.lost()) {
            return true;
        }
        // The old surface has to go before the window can have a new one.
        live.graphics = None;
        match Graphics::new(&live.window, &self.options) {
            Ok(g) => {
                live.graphics = Some(g);
                live.failed = 0;
                self.ctx.graphics_lost();
                self.app.images_lost(&mut self.ctx);
                true
            }
            Err(e) if live.failed < 20 => {
                log::warn!("no new graphics device yet: {e}");
                live.failed += 1;
                self.wake_at = Some(Instant::now() + Duration::from_millis(500));
                false
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    fn frame(&mut self) {
        let Some(live) = &self.live else { return };
        let PhysicalSize { width, height } = live.window.inner_size();
        let minimized = live.window.is_minimized().unwrap_or(false) || width == 0 || height == 0;
        if minimized {
            // Window is minimized: 0 GPU work! Keep a lightweight 1 Hz UI logic tick so
            // music queue advancement & Discord RPC still work while minimized at 0% GPU.
            let now = Instant::now();
            self.last = now;
            self.wake_at = None;
            let events = std::mem::take(&mut self.events);
            let time = (now - self.start).as_secs_f64();
            self.ctx.set_window_maximized_state(false);
            self.ctx.set_window_visibility_state(false, true);
            run_ui(&mut self.ctx, &mut self.app, &self.info, vec2(1.0, 1.0), 1.0, time, &events);
            self.was_animating = false;
            self.force_present = true;
            if self.ctx.wants_repaint() || self.ctx.repaint_deadline().is_some() {
                self.wake_at = Some(now + Duration::from_secs(1));
            }
            return;
        }
        if !self.restore_graphics() {
            return;
        }
        let Some(live) = &mut self.live else { return };
        let Some(g) = &mut live.graphics else { return };
        if (width, height) != (g.config.width, g.config.height) {
            g.config.width = width;
            g.config.height = height;
            g.surface.configure(&g.gpu.device, &g.config);
            self.force_present = true;
        }
        let now = Instant::now();
        let mut interval = 0.0;
        if self.was_animating {
            interval = (now - self.last).as_secs_f32() * 1000.0;
            self.info.interval_ms = if self.info.interval_ms == 0.0 {
                interval
            } else {
                self.info.interval_ms * 0.9 + interval * 0.1
            };
        }
        self.last = now;
        self.wake_at = None;

        let stats = g.renderer.poll_stats();
        self.ctx.apply_stats(stats);
        if g.gpu.lost() {
            self.redraw = true;
            return;
        }
        let ppp = live.window.scale_factor() as f32;
        let size = vec2(width as f32, height as f32) / ppp;
        let events = std::mem::take(&mut self.events);
        let time = (now - self.start).as_secs_f64();
        self.ctx.set_window_maximized_state(live.window.is_maximized());
        self.ctx
            .set_window_fullscreen_state(live.window.fullscreen().is_some());
        self.ctx.set_window_visibility_state(self.focused, self.occluded);
        run_ui(&mut self.ctx, &mut self.app, &self.info, size, ppp, time, &events);
        if self.occluded {
            // Skip GPU work completely while fully covered behind another window; keep only
            // a 1 Hz logic tick so playback queue advancement & RPC stay alive at 0% GPU.
            self.was_animating = false;
            if self.ctx.wants_repaint() || self.ctx.repaint_deadline().is_some() {
                self.wake_at = Some(now + Duration::from_secs(1));
            }
            return;
        }
        if self.options.min_size.is_none()
            && let Some(min) = self.ctx.min_window_size()
            && self.min_applied.is_none_or(|old| (old - min).length() > 0.5)
        {
            // Never larger than the screen, so the window still fits.
            let screen = live.window.current_monitor().map(|m| m.size().to_logical::<f32>(m.scale_factor()));
            let min = match screen {
                Some(s) => vec2(min.x.min(s.width * 0.9), min.y.min(s.height * 0.9)),
                None => min,
            };
            live.window.set_min_inner_size(Some(LogicalSize::new(min.x, min.y)));
            if size.x < min.x - 0.5 || size.y < min.y - 0.5 {
                let _ =
                    live.window.request_inner_size(LogicalSize::new(size.x.max(min.x), size.y.max(min.y)));
            }
            self.min_applied = Some(min);
        }
        if self.ctx.accessibility() {
            let (ctx, title) = (&self.ctx, &self.options.title);
            live.access.update_if_active(|| ctx.access_update(title));
        }
        if live.ime != self.ctx.ime_area {
            match self.ctx.ime_area {
                Some(r) => {
                    if live.ime.is_none() {
                        live.window.set_ime_allowed(true);
                    }
                    live.window.set_ime_cursor_area(
                        LogicalPosition::new(r.min.x, r.min.y),
                        LogicalSize::new(r.width().max(1.0), r.height().max(1.0)),
                    );
                }
                None => live.window.set_ime_allowed(false),
            }
            live.ime = self.ctx.ime_area;
        }
        let ui_done = Instant::now();
        let smooth = |old: f32, new: f32| if old == 0.0 { new } else { old * 0.9 + new * 0.1 };
        let ui_ms = (ui_done - now).as_secs_f32() * 1000.0;
        self.info.ui_ms = smooth(self.info.ui_ms, ui_ms);

        for u in self.ctx.uploads.drain(..) {
            g.renderer.add_image(u.id, u.w, u.h, &u.rgba);
        }
        for id in self.ctx.removed_images.drain(..) {
            g.renderer.remove_image(id);
        }
        g.renderer.upload_atlas(&mut self.ctx.text);

        use wgpu::CurrentSurfaceTexture as C;
        let enc = Instant::now();
        let mut surface_retry = false;
        let mut surface_defer = false;
        let mut surface_error: Option<String> = None;
        let force = self.force_present;
        let surface_frame = g.renderer.render_surface(&self.ctx.paint.data, width, height, force, || {
            match g.surface.get_current_texture() {
                C::Success(t) => Some(t),
                C::Suboptimal(t) => {
                    g.config.width = 0;
                    Some(t)
                }
                lost @ (C::Outdated | C::Lost) => {
                    if matches!(lost, C::Lost) && !g.gpu.lost() {
                        match g.gpu.instance.create_surface(live.window.clone()) {
                            Ok(surface) => g.surface = surface,
                            Err(e) => surface_error = Some(e.to_string()),
                        }
                    }
                    g.surface.configure(&g.gpu.device, &g.config);
                    surface_retry = true;
                    None
                }
                _ => {
                    surface_defer = true;
                    None
                }
            }
        });
        if let Some(err) = surface_error {
            self.error = Some(err);
        }
        if surface_retry {
            self.force_present = true;
            self.redraw = true;
            return;
        }
        if surface_defer {
            self.wake_at = Some(now + Duration::from_millis(100));
            return;
        }
        if let Some(frame) = surface_frame {
            self.force_present = false;
            live.window.pre_present_notify();
            g.gpu.queue.present(frame);
        }
        let encode_ms = enc.elapsed().as_secs_f32() * 1000.0;
        self.info.encode_ms = smooth(self.info.encode_ms, encode_ms);
        self.info.gpu = g.renderer.frame_stats;
        let last = FrameTimes { ui_ms, encode_ms, gpu_ms: self.info.gpu.gpu_ms_last, interval_ms: interval };
        self.info.last = last;
        self.info.peak = self.peaks.add(time, last);
        if let Some(t) = &mut self.trace {
            let g = &self.info.gpu;
            let gpu = g.gpu_ms_last.map_or("-".into(), |ms| format!("{ms:.2}"));
            let _ = write!(
                t.out,
                "t={time:.3} frame ui {ui_ms:.2} encode {encode_ms:.2} gpu {gpu} interval {interval:.1} ms, \
                 {} passes, {} kpx redrawn, {} kpx captured, quality {:?}",
                g.passes,
                g.redrawn_px / 1000,
                g.captured_px / 1000,
                g.quality,
            );
            if let Some((at, what)) = t.input.take() {
                let _ = write!(t.out, ", {what} to present {:.1} ms", at.elapsed().as_secs_f32() * 1000.0);
            }
            let _ = writeln!(t.out);
            let _ = t.out.flush();
        }

        if live.cursor != self.ctx.cursor {
            live.cursor = self.ctx.cursor;
            live.window.set_cursor(match live.cursor {
                Cursor::Default => CursorIcon::Default,
                Cursor::Pointer => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                Cursor::Grab => CursorIcon::Default,
                Cursor::ResizeHorizontal => CursorIcon::EwResize,
                Cursor::ResizeVertical => CursorIcon::NsResize,
                Cursor::ResizeNwSe => CursorIcon::NwseResize,
                Cursor::ResizeNeSw => CursorIcon::NeswResize,
                Cursor::NotAllowed => CursorIcon::NotAllowed,
            });
        }
        // Pace focused animations to the monitor's full native refresh rate (e.g. 164 Hz / 240 Hz)
        // so Liquid Glass stays buttery-smooth with Mailbox without spinning at 1000+ FPS,
        // while keeping unfocused windows strictly <= 1 FPS (1000ms).
        self.was_animating = self.ctx.wants_repaint();
        let min_step = if self.focused {
            let hz = live
                .window
                .current_monitor()
                .and_then(|m| m.refresh_rate_millihertz())
                .map(|mhz| (mhz as f64 / 1000.0).clamp(60.0, 360.0))
                .unwrap_or(120.0);
            Duration::from_secs_f64(1.0 / hz)
        } else {
            Duration::from_secs(1)
        };
        let anim_due = self.was_animating.then(|| now + min_step);
        let explicit_due = self.ctx.repaint_deadline().map(|at| {
            let target = self.start + Duration::from_secs_f64(at.max(0.0));
            if self.focused {
                target
            } else {
                target.max(now + Duration::from_secs(1))
            }
        });
        self.wake_at = match (anim_due, explicit_due) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.sync_window_theme();
    }

    /// A dark title bar on a dark theme, and the title bar colors of the
    /// options.
    fn sync_window_theme(&mut self) {
        let Some(live) = &self.live else { return };
        let dark = self.ctx.theme.dark;
        if !self.options.title_bar_follows_theme || self.window_dark == Some(dark) {
            return;
        }
        self.window_dark = Some(dark);
        live.window.set_theme(Some(if dark { WinitTheme::Dark } else { WinitTheme::Light }));
        #[cfg(target_os = "windows")]
        if let Some(colors) = self.options.title_bar_colors {
            use winit::platform::windows::{Color as WinColor, WindowExtWindows};
            let c = colors[dark as usize].to_array();
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let background = WinColor::from_rgb(byte(c[0]), byte(c[1]), byte(c[2]));
            live.window.set_title_background_color(Some(background));
            let text = if dark { WinColor::from_rgb(255, 255, 255) } else { WinColor::from_rgb(0, 0, 0) };
            live.window.set_title_text_color(text);
        }
    }

    fn run_commands(&mut self, el: &ActiveEventLoop) {
        for c in std::mem::take(&mut self.ctx.host_commands) {
            match c {
                HostCommand::Copy(s) => {
                    if self.clipboard.is_none() {
                        self.clipboard = arboard::Clipboard::new().ok();
                    }
                    if let Some(cb) = &mut self.clipboard {
                        let _ = cb.set_text(s);
                    }
                }
                HostCommand::OpenUrl(u) => open_url(&u),
                HostCommand::Close => {
                    if let Some(l) = &self.live {
                        l.window.set_visible(false);
                    }
                    el.exit();
                }
                HostCommand::Hide => {
                    if let Some(l) = &self.live {
                        l.window.set_visible(false);
                    }
                }
                HostCommand::Show => {
                    if let Some(l) = &self.live {
                        l.window.set_visible(true);
                        l.window.set_minimized(false);
                        l.window.focus_window();
                        self.redraw = true;
                    }
                }
                HostCommand::Minimize => {
                    if let Some(l) = &self.live {
                        l.window.set_minimized(true);
                    }
                }
                HostCommand::ToggleMaximize => {
                    if let Some(l) = &self.live {
                        let next = !l.window.is_maximized();
                        l.window.set_maximized(next);
                        self.ctx.set_window_maximized_state(next);
                        self.redraw = true;
                    }
                }
                HostCommand::ToggleFullscreen => {
                    if let Some(l) = &self.live {
                        let next = l.window.fullscreen().is_none();
                        if next {
                            self.was_maximized_before_fullscreen = l.window.is_maximized();
                            if self.was_maximized_before_fullscreen {
                                l.window.set_maximized(false);
                            }
                            let monitor = l.window.current_monitor();
                            l.window.set_fullscreen(Some(
                                winit::window::Fullscreen::Borderless(monitor),
                            ));
                        } else {
                            l.window.set_fullscreen(None);
                            if self.was_maximized_before_fullscreen {
                                l.window.set_maximized(true);
                                self.was_maximized_before_fullscreen = false;
                            }
                        }
                        self.ctx.set_window_fullscreen_state(next);
                        self.ctx.set_window_maximized_state(l.window.is_maximized());
                        self.force_present = true;
                        self.redraw = true;
                    }
                }
                HostCommand::SetFullscreen(next) => {
                    if let Some(l) = &self.live {
                        let cur = l.window.fullscreen().is_some();
                        if cur != next {
                            if next {
                                self.was_maximized_before_fullscreen = l.window.is_maximized();
                                if self.was_maximized_before_fullscreen {
                                    l.window.set_maximized(false);
                                }
                                let monitor = l.window.current_monitor();
                                l.window.set_fullscreen(Some(
                                    winit::window::Fullscreen::Borderless(monitor),
                                ));
                            } else {
                                l.window.set_fullscreen(None);
                                if self.was_maximized_before_fullscreen {
                                    l.window.set_maximized(true);
                                    self.was_maximized_before_fullscreen = false;
                                }
                            }
                            self.ctx.set_window_fullscreen_state(next);
                            self.ctx.set_window_maximized_state(l.window.is_maximized());
                            self.force_present = true;
                            self.redraw = true;
                        }
                    }
                }
                HostCommand::DragWindow => {
                    if let Some(l) = &self.live {
                        let _ = l.window.drag_window();
                        self.events.push(Event::PointerCancel);
                        self.redraw = true;
                    }
                }
                HostCommand::ResizeWindow(dir) => {
                    if let Some(l) = &self.live {
                        let _ = l.window.drag_resize_window(to_winit_resize(dir));
                        self.events.push(Event::PointerCancel);
                        self.redraw = true;
                    }
                }
            }
        }
    }

    fn key(&mut self, k: &WKey, physical: PhysicalKey, shortcut_mod: bool) -> Option<Key> {
        resolve_key(k, physical, shortcut_mod)
    }
}

fn to_winit_resize(dir: ResizeDirection) -> WinitResizeDirection {
    match dir {
        ResizeDirection::North => WinitResizeDirection::North,
        ResizeDirection::South => WinitResizeDirection::South,
        ResizeDirection::East => WinitResizeDirection::East,
        ResizeDirection::West => WinitResizeDirection::West,
        ResizeDirection::NorthEast => WinitResizeDirection::NorthEast,
        ResizeDirection::NorthWest => WinitResizeDirection::NorthWest,
        ResizeDirection::SouthEast => WinitResizeDirection::SouthEast,
        ResizeDirection::SouthWest => WinitResizeDirection::SouthWest,
    }
}

/// Maps a physical Latin letter key to its lowercase ASCII character, used as
/// fallback for Ctrl/Cmd shortcuts when a non-Latin keyboard layout (such as
/// Russian) is active.
fn physical_ascii_letter(physical: PhysicalKey) -> Option<char> {
    let PhysicalKey::Code(code) = physical else { return None };
    Some(match code {
        KeyCode::KeyA => 'a',
        KeyCode::KeyB => 'b',
        KeyCode::KeyC => 'c',
        KeyCode::KeyD => 'd',
        KeyCode::KeyE => 'e',
        KeyCode::KeyF => 'f',
        KeyCode::KeyG => 'g',
        KeyCode::KeyH => 'h',
        KeyCode::KeyI => 'i',
        KeyCode::KeyJ => 'j',
        KeyCode::KeyK => 'k',
        KeyCode::KeyL => 'l',
        KeyCode::KeyM => 'm',
        KeyCode::KeyN => 'n',
        KeyCode::KeyO => 'o',
        KeyCode::KeyP => 'p',
        KeyCode::KeyQ => 'q',
        KeyCode::KeyR => 'r',
        KeyCode::KeyS => 's',
        KeyCode::KeyT => 't',
        KeyCode::KeyU => 'u',
        KeyCode::KeyV => 'v',
        KeyCode::KeyW => 'w',
        KeyCode::KeyX => 'x',
        KeyCode::KeyY => 'y',
        KeyCode::KeyZ => 'z',
        _ => return None,
    })
}

/// Translates a winit key event into a [`Key`]. When `shortcut_mod` (Ctrl/Cmd)
/// is active and the logical key is not an ASCII letter (e.g. Russian layout
/// `'м'` for physical `KeyV`), falls back to the physical key code so standard
/// shortcuts like Ctrl+A/C/V/X/Z/Y work on any layout.
fn resolve_key(k: &WKey, physical: PhysicalKey, shortcut_mod: bool) -> Option<Key> {
    match k {
        WKey::Named(n) => Some(match n {
            NamedKey::Enter => Key::Enter,
            NamedKey::Escape => Key::Escape,
            NamedKey::Tab => Key::Tab,
            NamedKey::Space => Key::Space,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            _ => return None,
        }),
        WKey::Character(s) => {
            let ch = s.chars().next().map(|c| c.to_ascii_lowercase());
            if shortcut_mod {
                if let Some(c) = ch
                    && c.is_ascii_alphabetic()
                {
                    return Some(Key::Char(c));
                }
                if let Some(c) = physical_ascii_letter(physical) {
                    return Some(Key::Char(c));
                }
            }
            ch.map(Key::Char)
        }
        _ => shortcut_mod.then(|| physical_ascii_letter(physical).map(Key::Char)).flatten(),
    }
}

impl<A: App> ApplicationHandler<HostEvent> for Host<A> {
    fn user_event(&mut self, _: &ActiveEventLoop, ev: HostEvent) {
        use accesskit_winit::WindowEvent as W;
        let ev = match ev {
            HostEvent::Access(ev) => ev,
            HostEvent::Wake => {
                self.redraw = true;
                return;
            }
        };
        match ev.window_event {
            W::InitialTreeRequested => self.ctx.set_accessibility(true),
            W::ActionRequested(req) => {
                if let Some((id, a)) = crate::accessibility::from_accesskit(&req) {
                    self.events.push(Event::Access(id, a));
                }
            }
            W::AccessibilityDeactivated => self.ctx.set_accessibility(false),
        }
        self.redraw = true;
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        match self.create(el) {
            Ok(l) => {
                self.app.window_created(&l.window);
                self.live = Some(l);
                self.app.setup(&mut self.ctx);
                self.frame();
                if let Some(l) = &self.live
                    && self.options.visible
                {
                    l.window.set_visible(true);
                }
                self.redraw = true;
                self.run_commands(el);
            }
            Err(e) => {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        if let Some(l) = &mut self.live {
            l.access.process_event(&l.window, &ev);
        }
        let ppp = self.live.as_ref().map_or(1.0, |l| l.window.scale_factor());
        let mut dirty = true;
        let label = match &ev {
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => "press",
            WindowEvent::MouseInput { .. } => "release",
            WindowEvent::KeyboardInput { .. } => "key",
            WindowEvent::MouseWheel { .. } => "scroll",
            WindowEvent::CursorMoved { .. } => "move",
            _ => "input",
        };
        match ev {
            WindowEvent::CloseRequested => {
                if self.app.close_requested(&mut self.ctx) {
                    if let Some(l) = &self.live {
                        l.window.set_visible(false);
                    }
                    el.exit();
                    return;
                }
            }
            WindowEvent::RedrawRequested => {
                self.redraw = false;
                self.frame();
                dirty = false;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(ppp);
                self.events.push(Event::PointerMoved(vec2(p.x, p.y)));
            }
            WindowEvent::CursorLeft { .. } => self.events.push(Event::PointerLeft),
            WindowEvent::MouseInput { state, button, .. } => match (state, button) {
                (ElementState::Pressed, MouseButton::Left) => self.events.push(Event::PointerDown),
                (ElementState::Released, MouseButton::Left) => self.events.push(Event::PointerUp),
                (ElementState::Pressed, MouseButton::Right) => self.events.push(Event::SecondaryDown),
                _ => dirty = false,
            },
            WindowEvent::Touch(t) => {
                use winit::event::TouchPhase as P;
                let Some(live) = &mut self.live else { return };
                if t.phase == P::Started && live.finger.is_none() {
                    live.finger = Some(t.id);
                }
                if live.finger == Some(t.id) {
                    let p = t.location.to_logical::<f32>(ppp);
                    self.events.push(Event::PointerMoved(vec2(p.x, p.y)));
                    match t.phase {
                        P::Started => self.events.push(Event::TouchDown),
                        P::Moved => {}
                        P::Ended => self.events.push(Event::PointerUp),
                        P::Cancelled => self.events.push(Event::PointerCancel),
                    }
                    if matches!(t.phase, P::Ended | P::Cancelled) {
                        live.finger = None;
                        self.events.push(Event::PointerLeft);
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(x, y) => vec2(x, y) * 56.0,
                    MouseScrollDelta::PixelDelta(p) => {
                        let p = p.to_logical::<f32>(ppp);
                        vec2(p.x, p.y)
                    }
                };
                self.events.push(Event::Scroll(d));
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                let mods = Modifiers {
                    shift: s.shift_key(),
                    ctrl: s.control_key(),
                    alt: s.alt_key(),
                    command: if cfg!(target_os = "macos") { s.super_key() } else { s.control_key() },
                };
                self.modifiers = mods;
                self.events.push(Event::Modifiers(mods));
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let m = self.modifiers;
                if let Some(k) = self.key(&event.logical_key, event.physical_key, m.command || m.ctrl) {
                    if k == Key::Char('v') && m.command {
                        if self.clipboard.is_none() {
                            self.clipboard = arboard::Clipboard::new().ok();
                        }
                        if let Some(t) = self.clipboard.as_mut().and_then(|c| c.get_text().ok()) {
                            self.events.push(Event::Paste(t));
                        }
                    } else if event.repeat {
                        self.events.push(Event::KeyRepeat(k));
                    } else {
                        self.events.push(Event::Key(k));
                    }
                }
                if !m.command
                    && let Some(t) = &event.text
                    && !t.chars().all(char::is_control)
                {
                    self.events.push(Event::Text(t.to_string()));
                }
            }
            WindowEvent::Ime(Ime::Commit(t)) => {
                self.events.push(Event::Preedit(String::new(), None));
                self.events.push(Event::Text(t));
            }
            WindowEvent::Ime(Ime::Preedit(t, c)) => self.events.push(Event::Preedit(t, c)),
            WindowEvent::Ime(Ime::Disabled) => self.events.push(Event::Preedit(String::new(), None)),
            WindowEvent::Focused(f) => {
                self.focused = f;
                if !f {
                    self.modifiers = Modifiers::default();
                }
                self.events.push(Event::Focus(f));
            }
            WindowEvent::DroppedFile(p) => self.app.file_dropped(&mut self.ctx, &p),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {}
            WindowEvent::Occluded(occ) => {
                self.occluded = occ;
                if occ {
                    dirty = false;
                } else {
                    self.force_present = true;
                }
            }
            WindowEvent::ThemeChanged(_) => {}
            _ => dirty = false,
        }
        if dirty && label == "move" {
            // Pace 1000 Hz mouse streams to native monitor refresh rate (never throttling below display Hz)
            let min_move_due = self.last
                + self
                    .live
                    .as_ref()
                    .and_then(|l| l.window.current_monitor())
                    .and_then(|m| m.refresh_rate_millihertz())
                    .map(|mhz| Duration::from_secs_f64(1.0 / (mhz as f64 / 1000.0).clamp(60.0, 360.0)))
                    .unwrap_or(Duration::from_millis(6));
            let now = Instant::now();
            if now < min_move_due {
                self.wake_at = Some(self.wake_at.map_or(min_move_due, |old| old.min(min_move_due)));
                dirty = false;
            }
        }
        self.redraw |= dirty;
        if dirty
            && let Some(t) = &mut self.trace
            && t.input.is_none()
        {
            t.input = Some((Instant::now(), label));
        }
        self.run_commands(el);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.run_commands(el);
        if self.error.is_some() {
            el.exit();
            return;
        }
        let Some(live) = &mut self.live else { return };
        let now = Instant::now();
        if self.wake_at.is_some_and(|at| at <= now) {
            self.wake_at = None;
            self.redraw = true;
        }
        if self.redraw {
            live.window.request_redraw();
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        // Nothing to draw, but measurements may still be on their way.
        let mut until = self.wake_at;
        if let Some(g) = &mut live.graphics
            && g.renderer.stats_pending()
        {
            let stats = g.renderer.poll_stats();
            if self.ctx.apply_stats(stats) {
                live.window.request_redraw();
            }
            let soon = now + Duration::from_millis(8);
            until = Some(until.map_or(soon, |at| at.min(soon)));
        }
        el.set_control_flow(match until {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

/// Center the window on its monitor, smaller if it would not fit.
fn fit_on_screen(window: &Window) {
    let Some(m) = window.current_monitor().or_else(|| window.primary_monitor()) else { return };
    let (area, at) = (m.size(), m.position());
    // Room for a taskbar or dock and the title bar.
    let reserve = (96.0 * m.scale_factor()) as u32;
    let size = window.inner_size();
    let w = size.width.min(area.width.saturating_sub(reserve / 4));
    let h = size.height.min(area.height.saturating_sub(reserve));
    if (w, h) != (size.width, size.height) {
        let _ = window.request_inner_size(PhysicalSize::new(w, h));
    }
    let x = at.x + (area.width.saturating_sub(w) / 2) as i32;
    let y = at.y + (area.height.saturating_sub(h + reserve / 2) / 3) as i32;
    window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
}

/// The web address `url` as it is handed to the system: `None` for anything
/// that is not `http` or `https`, such as a path or a program, and with every
/// character that an address cannot hold percent encoded.
fn web_address(url: &str) -> Option<String> {
    let scheme = ["https://", "http://"].into_iter().find(|s| {
        url.get(..s.len()).is_some_and(|start| start.eq_ignore_ascii_case(s)) && url.len() > s.len()
    })?;
    let mut out = String::from(scheme);
    for b in url[scheme.len()..].bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Some(out)
}

fn open_url(url: &str) {
    let Some(u) = web_address(url) else {
        log::warn!("not a web address: {url}");
        return;
    };
    // Explorer would read a comma as the end of the address.
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", &u]).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(&u).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(&u).spawn();
    match r {
        // Waiting for it keeps no finished process around on Linux.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => log::warn!("could not open {u}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Options, resolve_key, web_address};
    use crate::context::{Context, Cursor, HostCommand, ResizeDirection};
    use crate::input::Key;
    use winit::keyboard::{Key as WKey, KeyCode, PhysicalKey};

    #[test]
    fn only_web_addresses_are_opened() {
        for bad in
            ["", "https://", "file:///c:/x.exe", "calc.exe", "javascript:alert(1)", " https://a.b", "é"]
        {
            assert_eq!(web_address(bad), None, "{bad}");
        }
        for (url, opened) in [
            ("https://a.b/c?d=e,f&g=%20#h", "https://a.b/c?d=e,f&g=%20#h"),
            ("HTTPS://a.b", "https://a.b"),
            ("http://a.b/\" & calc |^<x>", "http://a.b/%22%20&%20calc%20%7C%5E%3Cx%3E"),
            ("https://a.b/é\n", "https://a.b/%C3%A9%0A"),
        ] {
            assert_eq!(web_address(url).as_deref(), Some(opened));
        }
    }

    #[test]
    fn physical_key_fallback_supports_russian_layout_shortcuts() {
        let cases = [
            ("ф", KeyCode::KeyA, 'a'),
            ("с", KeyCode::KeyC, 'c'),
            ("м", KeyCode::KeyV, 'v'),
            ("ч", KeyCode::KeyX, 'x'),
            ("я", KeyCode::KeyZ, 'z'),
            ("н", KeyCode::KeyY, 'y'),
        ];
        for (ru, code, latin) in cases {
            let logical = WKey::Character(ru.into());
            let phys = PhysicalKey::Code(code);
            // With Ctrl/Cmd held, maps to Latin shortcut letter.
            assert_eq!(resolve_key(&logical, phys, true), Some(Key::Char(latin)));
            // Without shortcut modifier, keeps the Russian character.
            assert_eq!(resolve_key(&logical, phys, false), Some(Key::Char(ru.chars().next().unwrap())));
        }
        // Control characters emitted with Ctrl held still resolve via physical key.
        assert_eq!(
            resolve_key(&WKey::Character("\u{16}".into()), PhysicalKey::Code(KeyCode::KeyV), true),
            Some(Key::Char('v'))
        );
    }

    #[test]
    fn frameless_options_and_window_commands() {
        assert!(Options::default().decorations);
        let mut ctx = Context::new();
        assert!(!ctx.is_window_maximized());
        ctx.start_window_drag();
        ctx.start_window_resize(ResizeDirection::SouthEast);
        ctx.minimize_window();
        ctx.toggle_maximize_window();
        ctx.close_window();
        assert_eq!(ctx.host_commands.len(), 5);
        assert!(matches!(ctx.host_commands[0], HostCommand::DragWindow));
        assert!(matches!(ctx.host_commands[1], HostCommand::ResizeWindow(ResizeDirection::SouthEast)));
        assert!(matches!(ctx.host_commands[2], HostCommand::Minimize));
        assert!(matches!(ctx.host_commands[3], HostCommand::ToggleMaximize));
        assert!(matches!(ctx.host_commands[4], HostCommand::Close));
        ctx.set_cursor_pointer();
        assert_eq!(ctx.cursor, Cursor::Pointer);
        assert_eq!(ResizeDirection::North.cursor(), Cursor::ResizeVertical);
        assert_eq!(ResizeDirection::NorthWest.cursor(), Cursor::ResizeNwSe);
        assert_eq!(ResizeDirection::NorthEast.cursor(), Cursor::ResizeNeSw);
    }

    #[test]
    fn cursor_is_default_on_labels_pointer_on_buttons_and_text_only_on_text_edit() {
        use crate::geometry::{rect, vec2};
        use crate::input::Event;
        use crate::prelude::{TextEdit, region};

        let mut ctx = Context::new();
        let mut text = String::from("hello");
        let mut step = |events: &[Event], t: f64| {
            let mut label_r = rect(0.0, 0.0, 0.0, 0.0);
            let mut btn_r = rect(0.0, 0.0, 0.0, 0.0);
            let mut edit_r = rect(0.0, 0.0, 0.0, 0.0);
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, t, events);
            region(&mut ctx, "cursor_test", rect(10.0, 10.0, 300.0, 260.0), |ui| {
                let before = ui.cursor;
                ui.label("Static label text");
                let after = ui.cursor;
                label_r = rect(before.x, before.y, 120.0, (after.y - before.y).max(16.0));
                btn_r = ui.button("Clickable").rect;
                edit_r = ui.add(TextEdit::new(&mut text)).rect;
            });
            ctx.end_frame();
            (ctx.cursor, label_r, btn_r, edit_r)
        };

        // Frame 1: populate hit rects.
        let (_, label_r, btn_r, edit_r) = step(&[], 0.0);
        // Hover over static label -> must remain Default (never Text I-beam).
        assert_eq!(step(&[Event::PointerMoved(label_r.center())], 0.016).0, Cursor::Default);
        // Hover over button -> must be Pointer.
        assert_eq!(step(&[Event::PointerMoved(btn_r.center())], 0.032).0, Cursor::Pointer);
        // Hover over TextEdit -> must be Text (I-beam).
        assert_eq!(step(&[Event::PointerMoved(edit_r.center())], 0.048).0, Cursor::Text);
    }
}
