//! Window host: event loop, surface, clipboard, input method and the bridge
//! to screen readers. Draws only when something changes; an idle window uses
//! no CPU or GPU time.

use std::collections::VecDeque;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, KeyCode, NamedKey, PhysicalKey};
use winit::window::Theme as WinitTheme;
use winit::window::{CursorIcon, Window, WindowId};

use crate::color::Color;
use crate::context::{Context, Cursor, HostCommand, Waker};
use crate::geometry::{Rect, vec2};
pub use crate::gpu::{FrameStats, Quality};
use crate::gpu::{Gpu, Renderer};
use crate::input::{Event, Key, ModifierKey};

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
    /// Called whenever the window is shown via [`Context::show_window`].
    fn window_shown(&mut self, _window: &winit::window::Window) {}
    /// Called whenever the window is hidden via [`Context::hide_window`].
    fn window_hidden(&mut self, _window: &winit::window::Window) {}
    /// Called whenever the window surface is resized or reconfigured.
    fn window_resized(&mut self, _window: &winit::window::Window) {}
    /// Called when [`Waker::wake`] fires from another thread, even while the
    /// window is hidden (when Windows will not deliver `RedrawRequested`).
    fn on_wake(&mut self, _ctx: &mut Context) {}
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
    /// Smallest size in points.
    pub min_size: (f32, f32),
    /// Wait for the display refresh before showing a frame.
    pub vsync: bool,
    /// Prefer the integrated GPU on machines with two.
    pub low_power: bool,
    /// Show the window once the first frame is ready. With `false` the app
    /// starts hidden and shows it with [`Context::show_window`].
    pub visible: bool,
    /// Icon of the window and the task bar. Windows and X11 only.
    pub icon: Option<WindowIcon>,
    /// The title bar follows [`Theme::dark`](crate::Theme::dark): a dark
    /// title bar on a dark theme.
    pub title_bar_follows_theme: bool,
    /// Title bar background for the light and the dark theme. Windows 11
    /// only; elsewhere the system draws the title bar.
    pub title_bar_colors: Option<[Color; 2]>,
    /// Show native window decorations (title bar and border).
    pub decorations: bool,
    /// Enable per-pixel window transparency for OS backdrop blur / compositing.
    pub transparent: bool,
    /// Allow the user to resize the window.
    pub resizable: bool,
    /// Keep the window floating above normal windows.
    pub always_on_top: bool,
    /// Automatically center and clamp the window to its monitor on creation.
    pub center_on_screen: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            title: "rust-glass".into(),
            size: (1180.0, 780.0),
            min_size: (480.0, 360.0),
            vsync: true,
            low_power: true,
            visible: true,
            icon: None,
            title_bar_follows_theme: true,
            title_bar_colors: None,
            decorations: true,
            transparent: false,
            resizable: true,
            always_on_top: false,
            center_on_screen: true,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod clock {
    pub use std::time::Instant;
}

#[cfg(target_arch = "wasm32")]
mod clock {
    pub use web_time::Instant;
}

use clock::Instant;

/// Events sent to the event loop from other threads.
#[derive(Debug)]
pub(crate) enum HostEvent {
    #[cfg(not(target_arch = "wasm32"))]
    Access(accesskit_winit::Event),
    #[cfg(target_arch = "wasm32")]
    WebGpuReady,
    Wake,
}

#[cfg(target_arch = "wasm32")]
struct WebGpuInit {
    window: Arc<Window>,
    gpu: Gpu,
    surface: wgpu::Surface<'static>,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static PENDING_GPU: std::cell::RefCell<Option<Result<WebGpuInit, String>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(not(target_arch = "wasm32"))]
impl From<accesskit_winit::Event> for HostEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        HostEvent::Access(e)
    }
}

#[cfg(target_arch = "wasm32")]
fn set_web_status(msg: Option<&str>) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    if let Some(el) = doc.get_element_by_id("rust-glass-status") {
        match msg {
            Some(text) => {
                el.set_text_content(Some(text));
                let _ = el.remove_attribute("data-hidden");
            }
            None => {
                let _ = el.set_attribute("data-hidden", "true");
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn install_web_hooks() {
    use std::sync::Once;
    static INIT: Once = Once::new();
    struct WebLog;
    impl log::Log for WebLog {
        fn enabled(&self, meta: &log::Metadata) -> bool {
            meta.level() <= log::Level::Info
        }
        fn log(&self, record: &log::Record) {
            if !self.enabled(record.metadata()) {
                return;
            }
            let text = format!("[{} {}] {}", record.level(), record.target(), record.args());
            let v = wasm_bindgen::JsValue::from_str(&text);
            match record.level() {
                log::Level::Error => web_sys::console::error_1(&v),
                log::Level::Warn => web_sys::console::warn_1(&v),
                _ => web_sys::console::log_1(&v),
            }
        }
        fn flush(&self) {}
    }
    static LOGGER: WebLog = WebLog;
    INIT.call_once(|| {
        let _ = log::set_logger(&LOGGER);
        log::set_max_level(log::LevelFilter::Info);
        std::panic::set_hook(Box::new(|info| {
            let msg = format!("rust-glass panic: {info}");
            web_sys::console::error_1(&wasm_bindgen::JsValue::from_str(&msg));
            set_web_status(Some(&msg));
        }));
    });
}

/// Writes frames to the file named by `RUST_GLASS_TRACE`.
#[cfg(not(target_arch = "wasm32"))]
struct Trace {
    out: std::io::BufWriter<std::fs::File>,
    /// First input since the last frame, and what it was.
    input: Option<(Instant, &'static str)>,
}

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(target_os = "windows")]
struct DCompTopmost {
    device: windows::Win32::Graphics::DirectComposition::IDCompositionDevice,
    _target: windows::Win32::Graphics::DirectComposition::IDCompositionTarget,
    visual: windows::Win32::Graphics::DirectComposition::IDCompositionVisual,
}

#[cfg(target_os = "windows")]
impl DCompTopmost {
    // topmost=true keeps wgpu above a bottom Windows.UI.Composition backdrop layer
    fn new(window: &Window) -> Result<Self, String> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::DirectComposition::{
            DCompositionCreateDevice, IDCompositionDevice,
        };
        use winit::raw_window_handle::{HasWindowHandle as _, RawWindowHandle};

        let raw = window.window_handle().map_err(|e| e.to_string())?.as_raw();
        let hwnd = match raw {
            RawWindowHandle::Win32(h) => HWND(h.hwnd.get() as *mut _),
            _ => return Err("not a Win32 window".into()),
        };
        unsafe {
            let device: IDCompositionDevice =
                DCompositionCreateDevice(None).map_err(|e| e.to_string())?;
            let target = device.CreateTargetForHwnd(hwnd, true).map_err(|e| e.to_string())?;
            let visual = device.CreateVisual().map_err(|e| e.to_string())?;
            target.SetRoot(&visual).map_err(|e| e.to_string())?;
            device.Commit().map_err(|e| e.to_string())?;
            Ok(Self { device, _target: target, visual })
        }
    }

    fn visual_ptr(&self) -> *mut core::ffi::c_void {
        use windows::core::Interface as _;
        self.visual.as_raw()
    }

    fn commit(&self) {
        unsafe {
            let _ = self.device.Commit();
        }
    }
}

struct Live {
    window: Arc<Window>,
    gpu: Gpu,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    cursor: Cursor,
    #[cfg(not(target_arch = "wasm32"))]
    access: accesskit_winit::Adapter,
    #[cfg(target_os = "windows")]
    dcomp: Option<DCompTopmost>,
    /// Caret rectangle given to the input method, `None` while no field has focus.
    ime: Option<Rect>,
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
    #[cfg(not(target_arch = "wasm32"))]
    clipboard: Option<arboard::Clipboard>,
    #[cfg(target_arch = "wasm32")]
    web_clipboard: String,
    #[cfg(target_arch = "wasm32")]
    web_starting: bool,
    redraw: bool,
    was_animating: bool,
    error: Option<String>,
    /// When the app asked for a frame with `request_repaint_after`.
    wake_at: Option<Instant>,
    peaks: Peaks,
    #[cfg(not(target_arch = "wasm32"))]
    trace: Option<Trace>,
    window_dark: Option<bool>,
}

/// Opens a window and runs `app` until the window closes.
///
/// # Errors
///
/// Returns an error when the window or the GPU cannot be set up.
pub fn run(options: Options, app: impl App + 'static) -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    {
        install_web_hooks();
        set_web_status(Some("Starting WebGPU..."));
    }
    let start = Instant::now();
    let el = EventLoop::<HostEvent>::with_user_event().build().map_err(|e| e.to_string())?;
    let proxy = el.create_proxy();
    #[allow(unused_mut)]
    let mut host = Host {
        app,
        ctx: Context::new(),
        options,
        live: None,
        proxy,
        events: Vec::new(),
        start,
        last: Instant::now(),
        info: FrameInfo::default(),
        #[cfg(not(target_arch = "wasm32"))]
        clipboard: None,
        #[cfg(target_arch = "wasm32")]
        web_clipboard: String::new(),
        #[cfg(target_arch = "wasm32")]
        web_starting: false,
        redraw: true,
        was_animating: false,
        error: None,
        wake_at: None,
        peaks: Peaks::default(),
        #[cfg(not(target_arch = "wasm32"))]
        trace: Trace::open(),
        window_dark: None,
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        el.run_app(&mut host).map_err(|e| e.to_string())?;
        match host.error {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys as _;
        el.spawn_app(host);
        Ok(())
    }
}

impl<A: App> Host<A> {
    fn build_live(
        window: Arc<Window>,
        gpu: Gpu,
        surface: wgpu::Surface<'static>,
        o: &Options,
        #[cfg(not(target_arch = "wasm32"))] access: accesskit_winit::Adapter,
        #[cfg(target_os = "windows")] dcomp: Option<DCompTopmost>,
    ) -> Result<Live, String> {
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .ok_or("the surface has no supported format")?;
        let max_dim = gpu.adapter.limits().max_texture_dimension_2d.max(1);
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.clamp(1, max_dim), size.height.clamp(1, max_dim))
            .ok_or("the surface is not supported by the adapter")?;
        config.format = format;
        if o.transparent {
            if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
                config.alpha_mode = wgpu::CompositeAlphaMode::PreMultiplied;
            } else if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PostMultiplied) {
                config.alpha_mode = wgpu::CompositeAlphaMode::PostMultiplied;
            }
        }
        config.present_mode = if cfg!(target_arch = "wasm32") || o.vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        config.desired_maximum_frame_latency = 1;
        surface.configure(&gpu.device, &config);
        #[cfg(target_os = "windows")]
        if let Some(dc) = &dcomp {
            dc.commit();
        }
        let renderer = Renderer::new(&gpu, format);
        log::info!("rendering on {} (alpha_mode={:?})", gpu.describe(), config.alpha_mode);
        Ok(Live {
            window,
            gpu,
            surface,
            config,
            renderer,
            cursor: Cursor::Default,
            #[cfg(not(target_arch = "wasm32"))]
            access,
            #[cfg(target_os = "windows")]
            dcomp,
            ime: None,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn create(&mut self, el: &ActiveEventLoop) -> Result<Live, String> {
        let o = &self.options;
        let mut attrs = Window::default_attributes()
            .with_title(&o.title)
            .with_inner_size(LogicalSize::new(o.size.0, o.size.1))
            .with_min_inner_size(LogicalSize::new(o.min_size.0, o.min_size.1))
            .with_decorations(o.decorations)
            .with_transparent(o.transparent)
            .with_resizable(o.resizable)
            // Shown after the first frame, so there is no flash.
            .with_visible(false);
        if o.always_on_top {
            attrs = attrs.with_window_level(winit::window::WindowLevel::AlwaysOnTop);
        }
        #[cfg(target_os = "linux")]
        {
            let app_id = linux_app_id(&o.title);
            attrs = winit::platform::wayland::WindowAttributesExtWayland::with_name(
                attrs,
                app_id.clone(),
                app_id.clone(),
            );
            attrs = winit::platform::x11::WindowAttributesExtX11::with_name(
                attrs,
                app_id.clone(),
                app_id,
            );
        }
        #[cfg(target_os = "windows")]
        if o.transparent {
            use winit::platform::windows::WindowAttributesExtWindows as _;
            // DirectComposition (DxgiFromVisual) needs no GDI redirection bitmap,
            // and skipping it prevents winit from calling legacy DwmEnableBlurBehindWindow
            // which breaks Windows 11 Acrylic/Mica backdrops.
            attrs = attrs.with_no_redirection_bitmap(true);
        }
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
        if o.center_on_screen {
            fit_on_screen(&window);
        }
        #[cfg(target_os = "windows")]
        let (gpu, surface, dcomp) =
            Gpu::new_with_surface(
                o.transparent,
                o.low_power,
                Some(el.owned_display_handle()),
                |instance| {
                    if o.transparent {
                        let dc = DCompTopmost::new(&window)?;
                        let surface = unsafe {
                            instance
                                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CompositionVisual(
                                    dc.visual_ptr(),
                                ))
                                .map_err(|e| e.to_string())?
                        };
                        Ok((surface, Some(dc)))
                    } else {
                        let surface =
                            instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
                        Ok((surface, None))
                    }
                },
            )?;
        #[cfg(not(target_os = "windows"))]
        let (gpu, surface, _) =
            Gpu::new_with_surface(
                o.transparent,
                o.low_power,
                Some(el.owned_display_handle()),
                |instance| {
                    let surface =
                        instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
                    Ok((surface, ()))
                },
            )?;
        Self::build_live(
            window,
            gpu,
            surface,
            o,
            access,
            #[cfg(target_os = "windows")]
            dcomp,
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn start_web(&mut self, el: &ActiveEventLoop) {
        use wasm_bindgen::JsCast as _;
        use winit::platform::web::WindowAttributesExtWebSys as _;

        self.web_starting = true;
        let o = &self.options;
        let existing_canvas = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("rust-glass-canvas"))
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok());
        let has_canvas = existing_canvas.is_some();
        let initial_logical = existing_canvas
            .as_ref()
            .map(|c| (c.client_width().max(1) as f32, c.client_height().max(1) as f32))
            .unwrap_or(o.size);
        let attrs = Window::default_attributes()
            .with_title(&o.title)
            .with_inner_size(LogicalSize::new(initial_logical.0, initial_logical.1))
            .with_canvas(existing_canvas)
            .with_append(!has_canvas)
            .with_focusable(true)
            .with_prevent_default(true);
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                let msg = format!("cannot create web canvas window: {e}");
                set_web_status(Some(&msg));
                self.error = Some(msg);
                el.exit();
                return;
            }
        };
        let proxy = self.proxy.clone();
        self.ctx.set_waker(Waker(Arc::new(move || {
            let _ = proxy.send_event(HostEvent::Wake);
        })));
        let instance = Gpu::instance();
        let surface = match instance.create_surface(window.clone()) {
            Ok(s) => s,
            Err(e) => {
                let msg = format!("cannot create WebGPU surface: {e}");
                set_web_status(Some(&msg));
                self.error = Some(msg);
                el.exit();
                return;
            }
        };
        let proxy = self.proxy.clone();
        let low_power = o.low_power;
        wasm_bindgen_futures::spawn_local(async move {
            let res = Gpu::new_async(instance, Some(&surface), low_power)
                .await
                .map(|gpu| WebGpuInit { window, gpu, surface });
            PENDING_GPU.with(|slot| *slot.borrow_mut() = Some(res));
            let _ = proxy.send_event(HostEvent::WebGpuReady);
        });
    }

    fn frame(&mut self) {
        let Some(live) = &mut self.live else { return };
        let PhysicalSize { width, height } = live.window.inner_size();
        if width == 0 || height == 0 {
            return;
        }
        let max_dim = live.gpu.adapter.limits().max_texture_dimension_2d.max(1);
        let width = width.min(max_dim);
        let height = height.min(max_dim);
        if (width, height) != (live.config.width, live.config.height) {
            live.config.width = width;
            live.config.height = height;
            live.surface.configure(&live.gpu.device, &live.config);
            #[cfg(target_os = "windows")]
            if let Some(dc) = &live.dcomp {
                dc.commit();
            }
            self.app.window_resized(&live.window);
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

        let stats = live.renderer.poll_stats();
        self.ctx.apply_stats(stats);
        #[cfg(not(target_arch = "wasm32"))]
        let (size, ppp) = {
            let ppp = live.window.scale_factor() as f32;
            (vec2(width as f32, height as f32) / ppp, ppp)
        };
        #[cfg(target_arch = "wasm32")]
        let (size, ppp) = {
            use winit::platform::web::WindowExtWebSys as _;
            let logical = live
                .window
                .canvas()
                .map(|c| vec2(c.client_width().max(1) as f32, c.client_height().max(1) as f32))
                .unwrap_or_else(|| {
                    let ppp = live.window.scale_factor() as f32;
                    vec2(width as f32, height as f32) / ppp
                });
            let ppp = (width as f32 / logical.x.max(1.0)).max(0.5);
            (logical, ppp)
        };
        let events = std::mem::take(&mut self.events);
        let time = (now - self.start).as_secs_f64();
        run_ui(&mut self.ctx, &mut self.app, &self.info, size, ppp, time, &events);
        #[cfg(not(target_arch = "wasm32"))]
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
            let id = live.renderer.add_image(u.w, u.h, &u.rgba);
            debug_assert_eq!(id, u.id);
        }
        for id in self.ctx.removed_images.drain(..) {
            live.renderer.remove_image(id);
        }
        live.renderer.upload_atlas(&mut self.ctx.text);

        use wgpu::CurrentSurfaceTexture as C;
        let frame = match live.surface.get_current_texture() {
            C::Success(t) => t,
            C::Suboptimal(t) => {
                // Use it now, reconfigure on the next frame.
                live.config.width = 0;
                t
            }
            C::Outdated | C::Lost => {
                live.surface.configure(&live.gpu.device, &live.config);
                #[cfg(target_os = "windows")]
                if let Some(dc) = &live.dcomp {
                    dc.commit();
                }
                self.redraw = true;
                return;
            }
            _ => {
                self.redraw = !live.window.is_minimized().unwrap_or(false);
                return;
            }
        };
        let enc = Instant::now();
        let view = frame.texture.create_view(&Default::default());
        live.renderer.render(&self.ctx.paint.data, &view, width, height);
        live.window.pre_present_notify();
        live.gpu.queue.present(frame);
        let encode_ms = enc.elapsed().as_secs_f32() * 1000.0;
        self.info.encode_ms = smooth(self.info.encode_ms, encode_ms);
        self.info.gpu = live.renderer.frame_stats;
        let last = FrameTimes { ui_ms, encode_ms, gpu_ms: self.info.gpu.gpu_ms_last, interval_ms: interval };
        self.info.last = last;
        self.info.peak = self.peaks.add(time, last);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(t) = &mut self.trace {
            let g = &self.info.gpu;
            let gpu = g.gpu_ms_last.map_or("-".into(), |ms| format!("{ms:.2}"));
            let _ = write!(
                t.out,
                "t={time:.3} frame ui {ui_ms:.2} encode {encode_ms:.2} gpu {gpu} interval {interval:.1} ms, \
                 {} passes, {} kpx redrawn, {} kpx captured",
                g.passes,
                g.redrawn_px / 1000,
                g.captured_px / 1000,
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
                Cursor::NotAllowed => CursorIcon::NotAllowed,
            });
        }
        self.was_animating = self.ctx.wants_repaint();
        self.redraw |= self.was_animating;
        self.wake_at =
            self.ctx.repaint_deadline().map(|at| self.start + Duration::from_secs_f64(at.max(0.0)));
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
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        if self.clipboard.is_none() {
                            self.clipboard = arboard::Clipboard::new().ok();
                        }
                        if let Some(cb) = &mut self.clipboard {
                            let _ = cb.set_text(s);
                        }
                    }
                    #[cfg(target_arch = "wasm32")]
                    {
                        self.web_clipboard = s.clone();
                        if let Some(w) = web_sys::window() {
                            let _ = w.navigator().clipboard().write_text(&s);
                        }
                    }
                }
                HostCommand::OpenUrl(u) => open_url(&u),
                HostCommand::Close => {
                    #[cfg(not(target_arch = "wasm32"))]
                    el.exit();
                    #[cfg(target_arch = "wasm32")]
                    let _ = el;
                }
                HostCommand::Hide => {
                    #[cfg(not(target_arch = "wasm32"))]
                    if let Some(l) = &self.live {
                        l.window.set_visible(false);
                        self.app.window_hidden(&l.window);
                    }
                }
                HostCommand::Show => {
                    if let Some(l) = &self.live {
                        l.window.set_visible(true);
                        l.window.set_minimized(false);
                        l.window.focus_window();
                        self.app.window_shown(&l.window);
                        self.redraw = true;
                        l.window.request_redraw();
                    }
                }
                HostCommand::Resize(w, h) => {
                    if let Some(l) = &self.live {
                        let _ = l.window.request_inner_size(LogicalSize::new(w, h));
                        self.redraw = true;
                    }
                }
                HostCommand::Drag => {
                    if let Some(l) = &self.live {
                        let _ = l.window.drag_window();
                    }
                }
                HostCommand::Minimize => {
                    if let Some(l) = &self.live {
                        l.window.set_minimized(true);
                    }
                }
            }
        }
    }

    fn key(&mut self, k: &WKey, phys: PhysicalKey, repeat: bool) -> Option<Key> {
        if let PhysicalKey::Code(code) = phys {
            let mapped = match code {
                KeyCode::F1 => Some(Key::Fn(1)),
                KeyCode::F2 => Some(Key::Fn(2)),
                KeyCode::F3 => Some(Key::Fn(3)),
                KeyCode::F4 => Some(Key::Fn(4)),
                KeyCode::F5 => Some(Key::Fn(5)),
                KeyCode::F6 => Some(Key::Fn(6)),
                KeyCode::F7 => Some(Key::Fn(7)),
                KeyCode::F8 => Some(Key::Fn(8)),
                KeyCode::F9 => Some(Key::Fn(9)),
                KeyCode::F10 => Some(Key::Fn(10)),
                KeyCode::F11 => Some(Key::Fn(11)),
                KeyCode::F12 => Some(Key::Fn(12)),
                KeyCode::F13 => Some(Key::Fn(13)),
                KeyCode::F14 => Some(Key::Fn(14)),
                KeyCode::F15 => Some(Key::Fn(15)),
                KeyCode::F16 => Some(Key::Fn(16)),
                KeyCode::F17 => Some(Key::Fn(17)),
                KeyCode::F18 => Some(Key::Fn(18)),
                KeyCode::F19 => Some(Key::Fn(19)),
                KeyCode::F20 => Some(Key::Fn(20)),
                KeyCode::F21 => Some(Key::Fn(21)),
                KeyCode::F22 => Some(Key::Fn(22)),
                KeyCode::F23 => Some(Key::Fn(23)),
                KeyCode::F24 => Some(Key::Fn(24)),
                KeyCode::CapsLock => Some(Key::CapsLock),
                KeyCode::Insert => Some(Key::Insert),
                KeyCode::PrintScreen => Some(Key::PrintScreen),
                KeyCode::Pause => Some(Key::Pause),
                KeyCode::ScrollLock => Some(Key::ScrollLock),
                KeyCode::Numpad0 => Some(Key::Numpad('0')),
                KeyCode::Numpad1 => Some(Key::Numpad('1')),
                KeyCode::Numpad2 => Some(Key::Numpad('2')),
                KeyCode::Numpad3 => Some(Key::Numpad('3')),
                KeyCode::Numpad4 => Some(Key::Numpad('4')),
                KeyCode::Numpad5 => Some(Key::Numpad('5')),
                KeyCode::Numpad6 => Some(Key::Numpad('6')),
                KeyCode::Numpad7 => Some(Key::Numpad('7')),
                KeyCode::Numpad8 => Some(Key::Numpad('8')),
                KeyCode::Numpad9 => Some(Key::Numpad('9')),
                KeyCode::NumpadAdd => Some(Key::Numpad('+')),
                KeyCode::NumpadSubtract => Some(Key::Numpad('-')),
                KeyCode::NumpadMultiply => Some(Key::Numpad('*')),
                KeyCode::NumpadDivide => Some(Key::Numpad('/')),
                KeyCode::NumpadDecimal => Some(Key::Numpad('.')),
                KeyCode::NumpadEnter => Some(Key::NumpadEnter),
                KeyCode::ControlLeft if !repeat => Some(Key::Modifier(ModifierKey::LCtrl)),
                KeyCode::ControlRight if !repeat => Some(Key::Modifier(ModifierKey::RCtrl)),
                KeyCode::AltLeft if !repeat => Some(Key::Modifier(ModifierKey::LAlt)),
                KeyCode::AltRight if !repeat => Some(Key::Modifier(ModifierKey::RAlt)),
                KeyCode::ShiftLeft if !repeat => Some(Key::Modifier(ModifierKey::LShift)),
                KeyCode::ShiftRight if !repeat => Some(Key::Modifier(ModifierKey::RShift)),
                KeyCode::SuperLeft if !repeat => Some(Key::Modifier(ModifierKey::LSuper)),
                KeyCode::SuperRight if !repeat => Some(Key::Modifier(ModifierKey::RSuper)),
                _ => None,
            };
            if mapped.is_some() {
                return mapped;
            }
        }
        Some(match k {
            WKey::Named(n) => match n {
                NamedKey::Enter => Key::Enter,
                NamedKey::Escape => Key::Escape,
                NamedKey::Tab => Key::Tab,
                NamedKey::Space => Key::Space,
                NamedKey::Backspace => Key::Backspace,
                NamedKey::Delete => Key::Delete,
                NamedKey::Insert => Key::Insert,
                NamedKey::CapsLock => Key::CapsLock,
                NamedKey::PrintScreen => Key::PrintScreen,
                NamedKey::Pause => Key::Pause,
                NamedKey::ScrollLock => Key::ScrollLock,
                NamedKey::ArrowLeft => Key::Left,
                NamedKey::ArrowRight => Key::Right,
                NamedKey::ArrowUp => Key::Up,
                NamedKey::ArrowDown => Key::Down,
                NamedKey::Home => Key::Home,
                NamedKey::End => Key::End,
                NamedKey::PageUp => Key::PageUp,
                NamedKey::PageDown => Key::PageDown,
                NamedKey::F1 => Key::Fn(1),
                NamedKey::F2 => Key::Fn(2),
                NamedKey::F3 => Key::Fn(3),
                NamedKey::F4 => Key::Fn(4),
                NamedKey::F5 => Key::Fn(5),
                NamedKey::F6 => Key::Fn(6),
                NamedKey::F7 => Key::Fn(7),
                NamedKey::F8 => Key::Fn(8),
                NamedKey::F9 => Key::Fn(9),
                NamedKey::F10 => Key::Fn(10),
                NamedKey::F11 => Key::Fn(11),
                NamedKey::F12 => Key::Fn(12),
                NamedKey::F13 => Key::Fn(13),
                NamedKey::F14 => Key::Fn(14),
                NamedKey::F15 => Key::Fn(15),
                NamedKey::F16 => Key::Fn(16),
                NamedKey::F17 => Key::Fn(17),
                NamedKey::F18 => Key::Fn(18),
                NamedKey::F19 => Key::Fn(19),
                NamedKey::F20 => Key::Fn(20),
                NamedKey::F21 => Key::Fn(21),
                NamedKey::F22 => Key::Fn(22),
                NamedKey::F23 => Key::Fn(23),
                NamedKey::F24 => Key::Fn(24),
                _ => return None,
            },
            WKey::Character(s) => Key::Char(s.chars().next()?.to_ascii_lowercase()),
            _ => return None,
        })
    }
}

impl<A: App> ApplicationHandler<HostEvent> for Host<A> {
    fn user_event(&mut self, el: &ActiveEventLoop, ev: HostEvent) {
        match ev {
            #[cfg(not(target_arch = "wasm32"))]
            HostEvent::Access(ev) => {
                use accesskit_winit::WindowEvent as W;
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
            #[cfg(target_arch = "wasm32")]
            HostEvent::WebGpuReady => {
                self.web_starting = false;
                let Some(res) = PENDING_GPU.with(|slot| slot.borrow_mut().take()) else {
                    return;
                };
                match res {
                    Ok(init) => match Self::build_live(init.window, init.gpu, init.surface, &self.options) {
                        Ok(l) => {
                            self.app.window_created(&l.window);
                            self.live = Some(l);
                            self.app.setup(&mut self.ctx);
                            set_web_status(None);
                            self.frame();
                            self.redraw = true;
                            if let Some(l) = &self.live {
                                l.window.request_redraw();
                            }
                            self.run_commands(el);
                        }
                        Err(e) => {
                            set_web_status(Some(&e));
                            self.error = Some(e);
                            el.exit();
                        }
                    },
                    Err(e) => {
                        set_web_status(Some(&e));
                        self.error = Some(e);
                        el.exit();
                    }
                }
            }
            HostEvent::Wake => {
                self.app.on_wake(&mut self.ctx);
                self.run_commands(el);
                self.redraw = true;
                if let Some(l) = &self.live
                    && l.window.is_visible().unwrap_or(true)
                {
                    l.window.request_redraw();
                }
            }
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            if !self.web_starting {
                self.start_web(el);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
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
                    self.app.window_shown(&l.window);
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
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(l) = &mut self.live {
            l.access.process_event(&l.window, &ev);
        }
        let ppp = self.live.as_ref().map_or(1.0, |l| l.window.scale_factor());
        #[allow(unused_variables)]
        let label = match &ev {
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => "press",
            WindowEvent::MouseInput { .. } => "release",
            WindowEvent::KeyboardInput { .. } => "key",
            WindowEvent::MouseWheel { .. } => "scroll",
            WindowEvent::CursorMoved { .. } => "move",
            _ => "input",
        };
        let mut dirty = true;
        match ev {
            WindowEvent::CloseRequested => {
                if self.app.close_requested(&mut self.ctx) {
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
                let p = t.location.to_logical::<f32>(ppp);
                self.events.push(Event::PointerMoved(vec2(p.x, p.y)));
                match t.phase {
                    winit::event::TouchPhase::Started => self.events.push(Event::PointerDown),
                    winit::event::TouchPhase::Moved => {}
                    _ => {
                        self.events.push(Event::PointerUp);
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
                let mut mods = self.ctx.input.modifiers;
                mods.shift = s.shift_key();
                mods.ctrl = s.control_key();
                mods.alt = s.alt_key();
                mods.super_key = s.super_key();
                mods.command = if cfg!(target_os = "macos") { s.super_key() } else { s.control_key() };
                if !mods.shift {
                    mods.left_shift = false;
                    mods.right_shift = false;
                }
                if !mods.ctrl {
                    mods.left_ctrl = false;
                    mods.right_ctrl = false;
                }
                if !mods.alt {
                    mods.left_alt = false;
                    mods.right_alt = false;
                }
                if !mods.super_key {
                    mods.left_super = false;
                    mods.right_super = false;
                }
                self.events.push(Event::Modifiers(mods));
            }
            WindowEvent::KeyboardInput { event, .. } => {
                // Keep side-specific left/right modifier flags accurate on both press and release
                let pressed = event.state == ElementState::Pressed;
                if let PhysicalKey::Code(code) = event.physical_key {
                    let mut mods = self.ctx.input.modifiers;
                    let mut mod_changed = true;
                    match code {
                        KeyCode::ControlLeft => mods.left_ctrl = pressed,
                        KeyCode::ControlRight => mods.right_ctrl = pressed,
                        KeyCode::AltLeft => mods.left_alt = pressed,
                        KeyCode::AltRight => mods.right_alt = pressed,
                        KeyCode::ShiftLeft => mods.left_shift = pressed,
                        KeyCode::ShiftRight => mods.right_shift = pressed,
                        KeyCode::SuperLeft => mods.left_super = pressed,
                        KeyCode::SuperRight => mods.right_super = pressed,
                        _ => mod_changed = false,
                    }
                    if mod_changed {
                        mods.ctrl = mods.left_ctrl || mods.right_ctrl;
                        mods.alt = mods.left_alt || mods.right_alt;
                        mods.shift = mods.left_shift || mods.right_shift;
                        mods.super_key = mods.left_super || mods.right_super;
                        mods.command = if cfg!(target_os = "macos") {
                            mods.super_key
                        } else {
                            mods.ctrl
                        };
                        self.ctx.input.modifiers = mods;
                        self.events.push(Event::Modifiers(mods));
                    }
                }
                if pressed {
                    let m = self.ctx.input.modifiers;
                    if let Some(k) = self.key(&event.logical_key, event.physical_key, event.repeat) {
                        if k == Key::Char('v') && m.command {
                            #[cfg(not(target_arch = "wasm32"))]
                            {
                                if self.clipboard.is_none() {
                                    self.clipboard = arboard::Clipboard::new().ok();
                                }
                                if let Some(t) = self.clipboard.as_mut().and_then(|c| c.get_text().ok()) {
                                    self.events.push(Event::Paste(t));
                                }
                            }
                            #[cfg(target_arch = "wasm32")]
                            if !self.web_clipboard.is_empty() {
                                self.events.push(Event::Paste(self.web_clipboard.clone()));
                            }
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
                } else {
                    dirty = false;
                }
            }
            WindowEvent::Ime(Ime::Commit(t)) => {
                self.events.push(Event::Preedit(String::new(), None));
                self.events.push(Event::Text(t));
            }
            WindowEvent::Ime(Ime::Preedit(t, c)) => self.events.push(Event::Preedit(t, c)),
            WindowEvent::Ime(Ime::Disabled) => self.events.push(Event::Preedit(String::new(), None)),
            WindowEvent::Focused(f) => self.events.push(Event::Focus(f)),
            WindowEvent::DroppedFile(p) => self.app.file_dropped(&mut self.ctx, &p),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {}
            WindowEvent::Occluded(false) | WindowEvent::ThemeChanged(_) => {}
            _ => dirty = false,
        }
        self.redraw |= dirty;
        #[cfg(not(target_arch = "wasm32"))]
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
        if live.renderer.stats_pending() {
            let stats = live.renderer.poll_stats();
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
#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(target_os = "linux")]
fn linux_app_id(title: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !slug.is_empty() && !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() { "atlas".into() } else { slug.into() }
}

fn open_url(u: &str) {
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return;
    }
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(w) = web_sys::window() {
            let _ = w.open_with_url_and_target(u, "_blank");
        }
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        #[cfg(target_os = "windows")]
        let r = std::process::Command::new("explorer").arg(u).spawn();
        #[cfg(target_os = "macos")]
        let r = std::process::Command::new("open").arg(u).spawn();
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let r = std::process::Command::new("xdg-open").arg(u).spawn();
        if let Err(e) = r {
            log::warn!("could not open {u}: {e}");
        }
    }
}
