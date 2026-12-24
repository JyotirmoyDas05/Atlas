//! Windows 11 native host: DWM Acrylic backdrop, borderless rounded chrome,
//! taskbar hiding, multi-monitor placement, foreground focus, and Alt+Space hook.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use rust_glass::winit::dpi::PhysicalPosition;
use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rust_glass::winit::window::Window;
use windows::Foundation::Numerics::Vector2;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionEffectSourceParameter, CompositionPath, Compositor, SpriteVisual,
};
use windows::Win32::Foundation::{
    BOOL, E_INVALIDARG, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_POINT_2F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory, ID2D1Factory,
    ID2D1Geometry,
};
use windows::Win32::Graphics::Dwm::{
    DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWCP_DONOTROUND,
    DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};

const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GHND, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::AttachThreadInput;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGeometrySource2DInterop, IGeometrySource2DInterop_Impl,
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetFocus,
    UnregisterHotKey, VK_MENU, VK_SPACE,
};
use windows::Win32::UI::Shell::{
    DROPFILES, DefSubclassProc, FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT,
    SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
    SHERB_NOSOUND, SHEmptyRecycleBinW, SHFILEOPSTRUCTW, SHFileOperationW, SetWindowSubclass,
    ShellExecuteExW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CallNextHookEx, DefWindowProcW, DispatchMessageW, GWL_EXSTYLE, GWL_STYLE,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId,
    HC_ACTION, HTCAPTION, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, MSG, SW_SHOWNORMAL, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    GetWindowRect, WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYDOWN, WM_NCACTIVATE, WM_NCCALCSIZE,
    WM_NCLBUTTONDOWN, WM_SIZE, WM_SYSKEYDOWN, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, Result as WinResult, implement};

use super::SystemActionKind;
use crate::theme::WINDOW_RADIUS;

static HOTKEY_CALLBACK: OnceLock<Arc<dyn Fn() + Send + Sync>> = OnceLock::new();
const CHROME_SUBCLASS_ID: usize = 101;

// squircle state for WM_SIZE clip rebuilds
static SQUIRCLE_ON: AtomicBool = AtomicBool::new(false);
static SQUIRCLE_RADIUS_PX: AtomicU32 = AtomicU32::new(0);

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct GaussianBlurEffect {
    name: HSTRING,
    blur_amount: f32,
    source: CompositionEffectSourceParameter,
}

impl IGraphicsEffectSource_Impl for GaussianBlurEffect_Impl {}

impl IGraphicsEffect_Impl for GaussianBlurEffect_Impl {
    fn Name(&self) -> WinResult<HSTRING> {
        Ok(self.name.clone())
    }
    fn SetName(&self, _name: &HSTRING) -> WinResult<()> {
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for GaussianBlurEffect_Impl {
    fn GetEffectId(&self) -> WinResult<GUID> {
        Ok(CLSID_D2D1GaussianBlur)
    }
    fn GetNamedPropertyMapping(
        &self,
        _name: &PCWSTR,
        _index: *mut u32,
        _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> WinResult<()> {
        Err(E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> WinResult<u32> {
        Ok(3)
    }
    fn GetProperty(&self, index: u32) -> WinResult<IPropertyValue> {
        match index {
            // StandardDeviation (px), Optimization (Balanced), BorderMode (Hard)
            0 => PropertyValue::CreateSingle(self.blur_amount)?.cast(),
            1 => PropertyValue::CreateUInt32(1)?.cast(),
            2 => PropertyValue::CreateUInt32(1)?.cast(),
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, index: u32) -> WinResult<IGraphicsEffectSource> {
        if index == 0 { self.source.cast() } else { Err(E_INVALIDARG.into()) }
    }
    fn GetSourceCount(&self) -> WinResult<u32> {
        Ok(1)
    }
}

#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct SquircleGeometry {
    d2d: ID2D1Factory,
    w: f32,
    h: f32,
    radius_px: f32,
}

impl IGeometrySource2D_Impl for SquircleGeometry_Impl {}

impl SquircleGeometry {
    fn build(&self, factory: &ID2D1Factory) -> WinResult<ID2D1Geometry> {
        let a = (self.radius_px * 1.35).min(self.w.min(self.h) * 0.5);
        let n = 2.83f32;
        let steps = 32;
        let corners = [
            (self.w - a, a, 0.0f32),
            (self.w - a, self.h - a, 90.0),
            (a, self.h - a, 180.0),
            (a, a, 270.0),
        ];
        let mut pts = Vec::with_capacity(4 * (steps + 1));
        for (cx, cy, start) in corners {
            for i in 0..=steps {
                let t = (start - 90.0 + 90.0 * i as f32 / steps as f32).to_radians();
                let (s, c) = t.sin_cos();
                let x = c.signum() * c.abs().powf(2.0 / n) * a;
                let y = s.signum() * s.abs().powf(2.0 / n) * a;
                pts.push(D2D_POINT_2F { x: cx + x, y: cy + y });
            }
        }
        unsafe {
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&pts[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            path.cast()
        }
    }
}

impl IGeometrySource2DInterop_Impl for SquircleGeometry_Impl {
    fn GetGeometry(&self) -> WinResult<ID2D1Geometry> {
        self.build(&self.d2d)
    }
    fn TryGetGeometryUsingFactory(&self, factory: Option<&ID2D1Factory>) -> WinResult<ID2D1Geometry> {
        self.build(factory.unwrap_or(&self.d2d))
    }
}

struct SquircleBackdrop {
    _dq: Option<DispatcherQueueController>,
    compositor: Compositor,
    _target: DesktopWindowTarget,
    sprite: SpriteVisual,
    d2d: ID2D1Factory,
}

impl SquircleBackdrop {
    fn new(hwnd: HWND) -> WinResult<Self> {
        let dq = unsafe {
            CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            })
            .ok()
        };
        let compositor = Compositor::new()?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // bottom layer (isTopmost=false) sits behind wgpu's topmost=true visual
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };

        let host_brush = compositor.CreateHostBackdropBrush()?;
        let source = CompositionEffectSourceParameter::Create(&HSTRING::from("source"))?;
        let blur: IGraphicsEffect = GaussianBlurEffect {
            name: HSTRING::from("Blur"),
            blur_amount: 30.0,
            source,
        }
        .into();
        let factory = compositor.CreateEffectFactory(&blur)?;
        let effect_brush = factory.CreateBrush()?;
        effect_brush.SetSourceParameter(&HSTRING::from("source"), &host_brush)?;
        let brush: CompositionBrush = effect_brush.cast()?;

        let sprite = compositor.CreateSpriteVisual()?;
        sprite.SetBrush(&brush)?;
        target.SetRoot(&sprite)?;

        let d2d: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        Ok(Self { _dq: dq, compositor, _target: target, sprite, d2d })
    }

    fn update(&self, w: f32, h: f32, radius_px: f32, visible: bool) {
        let _ = self.sprite.SetIsVisible(visible);
        if !visible || w <= 0.0 || h <= 0.0 {
            return;
        }
        let _ = self.sprite.SetSize(Vector2 { X: w, Y: h });
        let geom_src: IGeometrySource2D = SquircleGeometry {
            d2d: self.d2d.clone(),
            w,
            h,
            radius_px,
        }
        .into();
        if let Ok(path) = CompositionPath::Create(&geom_src)
            && let Ok(path_geom) = self.compositor.CreatePathGeometryWithPath(&path)
            && let Ok(clip) = self.compositor.CreateGeometricClipWithGeometry(&path_geom)
        {
            let _ = self.sprite.SetClip(&clip);
        }
    }
}

thread_local! {
    static BACKDROPS: RefCell<HashMap<isize, SquircleBackdrop>> = RefCell::new(HashMap::new());
}

fn sync_squircle_backdrop(hwnd: HWND, visible: bool) {
    let mut rc = RECT::default();
    let (w, h) = unsafe {
        if GetWindowRect(hwnd, &mut rc).is_err() {
            return;
        }
        ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32)
    };
    let radius_px = f32::from_bits(SQUIRCLE_RADIUS_PX.load(Ordering::Relaxed));
    BACKDROPS.with(|map| {
        let mut map = map.borrow_mut();
        let key = hwnd.0 as isize;
        if visible && !map.contains_key(&key) {
            match SquircleBackdrop::new(hwnd) {
                Ok(b) => {
                    map.insert(key, b);
                }
                Err(e) => {
                    log::warn!("SquircleBackdrop init failed: {e}");
                    return;
                }
            }
        }
        if let Some(b) = map.get(&key) {
            b.update(w, h, radius_px, visible);
        }
    });
}

unsafe extern "system" fn chrome_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    _ref_data: usize,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE if wparam.0 != 0 => return LRESULT(0),
        WM_SIZE if SQUIRCLE_ON.load(Ordering::Relaxed) => {
            sync_squircle_backdrop(hwnd, true);
        }
        WM_NCACTIVATE => {
            // Let winit see WM_NCACTIVATE so WindowEvent::Focused(false) fires on click-outside!
            let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            if wparam.0 != 0 {
                // Keep DWM Acrylic active without drawing a legacy non-client frame
                return unsafe { DefWindowProcW(hwnd, msg, WPARAM(1), LPARAM(-1)) };
            }
            return res;
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn hwnd_from_window(window: &Window) -> Option<HWND> {
    let handle = window.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Configures live acrylic backdrop + window shape (native rounded or squircle region),
/// dark/light immersive theme, and hides the palette from Taskbar & Alt+Tab.
pub fn apply_window_chrome(window: &Window, dark: bool, squircle: bool) {
    let Some(hwnd) = hwnd_from_window(window) else {
        return;
    };
    unsafe {
        // squircle: borderless WS_POPUP + MARGINS(0) so DWM doesn't fill outer corners black;
        // rounded: WS_THICKFRAME + MARGINS(-1) for native DWM Acrylic + round corners + shadow.
        let mut style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        if squircle {
            style &= !(WS_THICKFRAME.0 as isize);
        } else {
            style |= WS_THICKFRAME.0 as isize;
        }
        style &= !(WS_SYSMENU.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        let _ = SetWindowSubclass(hwnd, Some(chrome_subclass_proc), CHROME_SUBCLASS_ID, 0);

        // Hide from Taskbar & Alt+Tab
        let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        ex_style |= WS_EX_TOOLWINDOW.0 as isize;
        ex_style &= !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);

        let m = if squircle { 0 } else { -1 };
        let margins = MARGINS {
            cxLeftWidth: m,
            cxRightWidth: m,
            cyTopHeight: m,
            cyBottomHeight: m,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

        // squircle: Windows.UI.Composition HostBackdropBrush + GaussianBlur + D2D squircle clip.
        // rounded: native DWM acrylic + round corners + shadow.
        let corner: DWM_WINDOW_CORNER_PREFERENCE =
            if squircle { DWMWCP_DONOTROUND } else { DWMWCP_ROUND };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let backdrop: DWM_SYSTEMBACKDROP_TYPE =
            if squircle { DWMSBT_NONE } else { DWMSBT_TRANSIENTWINDOW };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as *const _,
            std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        );
        let use_host_backdrop = BOOL::from(squircle);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_HOSTBACKDROPBRUSH,
            &use_host_backdrop as *const _ as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );
        if squircle {
            let radius_px = WINDOW_RADIUS * window.scale_factor() as f32;
            SQUIRCLE_RADIUS_PX.store(radius_px.to_bits(), Ordering::Relaxed);
            SQUIRCLE_ON.store(true, Ordering::Relaxed);
            sync_squircle_backdrop(hwnd, true);
        } else {
            SQUIRCLE_ON.store(false, Ordering::Relaxed);
            sync_squircle_backdrop(hwnd, false);
        }
        let border_color: u32 = if squircle {
            DWMWA_COLOR_NONE
        } else if dark {
            0x003C_3C3C
        } else {
            0x00D0_D0D0
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_color as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(1), LPARAM(-1));

        // Match dark/light appearance
        let dark_val = BOOL::from(dark);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );

        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Centers the palette horizontally and +8% above vertical center on the monitor
/// currently under the mouse cursor, anchored against `anchor_height_logical` so
/// compact <-> expanded transitions never shift the top edge.
pub fn position_on_cursor_monitor(window: &Window, anchor_height_logical: f32) {
    let size = window.inner_size();
    let w = size.width as i32;
    let h = (anchor_height_logical as f64 * window.scale_factor()).round() as i32;
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            let work: RECT = info.rcWork;
            let work_w = work.right - work.left;
            let work_h = work.bottom - work.top;
            let x = work.left + (work_w - w) / 2;
            let y = work.top + ((work_h - h) as f32 * 0.36) as i32;
            window.set_outer_position(PhysicalPosition::new(x, y));
        }
    }
}

/// Reliably brings the palette to foreground focus even when triggered from another app.
pub fn force_foreground_focus(window: &Window) {
    let Some(hwnd) = hwnd_from_window(window) else {
        return;
    };
    unsafe {
        let current_tid = windows::Win32::System::Threading::GetCurrentThreadId();
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.is_invalid() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        if fg_tid != 0 && fg_tid != current_tid {
            let _ = AttachThreadInput(current_tid, fg_tid, true);
            let _ = SetForegroundWindow(hwnd);
            let _ = BringWindowToTop(hwnd);
            let _ = SetFocus(hwnd);
            let _ = AttachThreadInput(current_tid, fg_tid, false);
        } else {
            let _ = SetForegroundWindow(hwnd);
            let _ = BringWindowToTop(hwnd);
            let _ = SetFocus(hwnd);
        }
    }
}

unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let down = wparam.0 == WM_KEYDOWN as usize || wparam.0 == WM_SYSKEYDOWN as usize;
        let alt_down =
            (k.flags.0 & LLKHF_ALTDOWN.0) != 0 || unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } < 0;
        if k.vkCode == VK_SPACE.0 as u32 && alt_down {
            if down
                && let Some(cb) = HOTKEY_CALLBACK.get()
            {
                log::info!("Alt+Space hotkey fired (hook)");
                cb();
            }
            return LRESULT(1); // Eat Alt+Space so Windows doesn't open window menu
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Starts a background thread listening for Alt+Space (low-level hook + RegisterHotKey fallback).
pub fn start_global_hotkey(on_toggle: Arc<dyn Fn() + Send + Sync>) {
    if HOTKEY_CALLBACK.set(on_toggle).is_err() {
        return;
    }
    std::thread::spawn(|| unsafe {
        const FALLBACK_ID: i32 = 0xA71A;
        let hinst: HINSTANCE = GetModuleHandleW(None)
            .map(Into::into)
            .unwrap_or_default();
        let mut hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), hinst, 0).ok();
        let fallback = RegisterHotKey(None, FALLBACK_ID, MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32).is_ok();
        log::info!(
            "Global hotkey Alt+Space active (hook={}, fallback={})",
            hook.is_some(),
            fallback
        );

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY && msg.wParam.0 == FALLBACK_ID as usize {
                if let Some(cb) = HOTKEY_CALLBACK.get() {
                    cb();
                }
                if let Some(old) = hook.take() {
                    let _ = UnhookWindowsHookEx(old);
                }
                hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), hinst, 0).ok();
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if fallback {
            let _ = UnregisterHotKey(None, FALLBACK_ID);
        }
        if let Some(h) = hook {
            let _ = UnhookWindowsHookEx(h);
        }
    });
}

pub fn clipboard_sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

pub fn open_path_or_app(target: &str) {
    let verb = to_wide("open");
    let file = to_wide(target);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn reveal_in_explorer(path: &str) {
    if Path::new(path).exists() {
        let _ = std::process::Command::new("explorer.exe")
            .arg(format!("/select,{path}"))
            .spawn();
    }
}

pub fn run_system_action(action: SystemActionKind) {
    match action {
        SystemActionKind::LockScreen => unsafe {
            let _ = LockWorkStation();
        },
        SystemActionKind::EmptyRecycleBin => unsafe {
            let _ = SHEmptyRecycleBinW(
                None,
                PCWSTR::null(),
                SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
            );
        },
        SystemActionKind::WindowsSettings => {
            open_path_or_app("ms-settings:");
        }
    }
}

/// Move a file or folder to the Windows Recycle Bin (undoable, no modal confirmation).
pub fn move_to_recycle_bin(path: &str) -> bool {
    let mut wide: Vec<u16> = OsStr::new(path).encode_wide().collect();
    // SHFileOperationW requires a double-NUL-terminated string list.
    wide.push(0);
    wide.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(wide.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    unsafe { SHFileOperationW(&mut op) == 0 && !op.fAnyOperationsAborted.as_bool() }
}

/// Return raw HWND for a winit window.
pub fn window_hwnd(window: &Window) -> isize {
    hwnd_from_window(window).map(|h| h.0 as isize).unwrap_or(0)
}

/// Position a floating window (such as PiP) in the bottom-right corner of the cursor's monitor.
pub fn position_bottom_right(window: &Window) {
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(mon, &mut info).as_bool() } {
        return;
    }
    let work: RECT = info.rcWork;
    let size = window.outer_size();
    let margin = (24.0 * window.scale_factor()) as i32;
    let x = work.right - size.width as i32 - margin;
    let y = work.bottom - size.height as i32 - margin;
    window.set_outer_position(PhysicalPosition::new(x, y));
}

/// Begin an interactive OS window drag (lets borderless PiP move smoothly across monitors).
pub fn start_window_drag(hwnd_raw: isize) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let _ = ReleaseCapture();
        let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
    }
}

/// Open Windows native "Open With..." dialog for a file.
pub fn open_with_dialog(path: &str) {
    let _ = std::process::Command::new("rundll32.exe")
        .args(["shell32.dll,OpenAs_RunDLL", path])
        .spawn();
}

/// Open Windows native File/Folder Properties dialog.
pub fn show_file_properties(path: &str) {
    let verb: Vec<u16> = OsStr::new("properties").encode_wide().chain(Some(0)).collect();
    let file: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut info);
    }
}

/// Put a real Windows `CF_HDROP` file handle on the clipboard so Ctrl+V pastes the file.
pub fn copy_file_to_clipboard(path: &str) -> bool {
    const CF_HDROP: u32 = 15;
    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain([0, 0]).collect();
    let header_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_size + wide.len() * 2;
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GHND, total_bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        let drop_files = DROPFILES {
            pFiles: header_size as u32,
            fWide: BOOL(1),
            ..Default::default()
        };
        std::ptr::copy_nonoverlapping(
            &drop_files as *const DROPFILES as *const u8,
            ptr,
            header_size,
        );
        std::ptr::copy_nonoverlapping(
            wide.as_ptr() as *const u8,
            ptr.add(header_size),
            wide.len() * 2,
        );
        let _ = GlobalUnlock(hmem);
        let ok = SetClipboardData(CF_HDROP, windows::Win32::Foundation::HANDLE(hmem.0)).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

/// Duplicate a file right beside it as `<stem> - Copy.<ext>`.
pub fn duplicate_file(path: &str) -> Option<String> {
    let src = Path::new(path);
    if !src.is_file() {
        return None;
    }
    let parent = src.parent()?;
    let stem = src.file_stem()?.to_string_lossy();
    let ext = src.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for i in 0..100 {
        let candidate = if i == 0 {
            parent.join(format!("{stem} - Copy{ext}"))
        } else {
            parent.join(format!("{stem} - Copy ({i}){ext}"))
        };
        if !candidate.exists() {
            std::fs::copy(src, &candidate).ok()?;
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}
