//! Windows 11 native host: DWM Acrylic backdrop, borderless rounded chrome,
//! taskbar hiding, multi-monitor placement, foreground focus, and Alt+Space hook.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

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
    BOOL, CloseHandle, E_INVALIDARG, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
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
    DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_HOSTBACKDROPBRUSH,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMSBT_NONE,
    DWMSBT_TRANSIENTWINDOW, DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmExtendFrameIntoClientArea,
    DwmGetWindowAttribute, DwmSetWindowAttribute,
};

const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GHND, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    RegSetValueExW,
};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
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
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT,
    MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SendInput, SetFocus, UnregisterHotKey,
    VK_CONTROL, VK_MENU, VK_SHIFT, VK_SPACE, VK_V,
};
use windows::Win32::UI::Shell::{
    DROPFILES, DefSubclassProc, DragQueryFileW, FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
    FOF_SILENT, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
    FileSaveDialog, HDROP, IFileOpenDialog, IFileSaveDialog, SEE_MASK_INVOKEIDLIST,
    SHELLEXECUTEINFOW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
    SHEmptyRecycleBinW, SHFILEOPSTRUCTW, SHFileOperationW, SIGDN_FILESYSPATH, SetWindowSubclass,
    ShellExecuteExW, ShellExecuteW,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CallNextHookEx, DefWindowProcW, DispatchMessageW, EnumWindows, FindWindowW,
    GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetCursorPos, GetForegroundWindow, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HC_ACTION, HTCAPTION,
    HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindow, IsWindowVisible, IsZoomed, KBDLLHOOKSTRUCT,
    LLKHF_ALTDOWN, MINMAXINFO, MSG, PostThreadMessageW, SMTO_ABORTIFHUNG, SW_MAXIMIZE,
    SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SendMessageTimeoutW, SendMessageW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_GETMINMAXINFO, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP,
    WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCLBUTTONDOWN, WM_QUIT, WM_SIZE, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WS_CAPTION, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MINIMIZEBOX, WS_POPUP,
    WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, Result as WinResult, implement};

use super::SystemActionKind;
use crate::theme::WINDOW_RADIUS;

static HOTKEY_CALLBACK: OnceLock<Arc<dyn Fn() + Send + Sync>> = OnceLock::new();
static HOTKEY_VK: AtomicU32 = AtomicU32::new(0x20); // VK_SPACE
static HOTKEY_MODS: AtomicU32 = AtomicU32::new(1); // bit 0=Alt, bit 1=Ctrl, bit 2=Shift
static HOTKEY_RECORDING: AtomicBool = AtomicBool::new(false);
static COMMAND_HOTKEYS: OnceLock<Mutex<Vec<(u32, u32, String)>>> = OnceLock::new();
static PENDING_HOTKEY_TARGET: OnceLock<Mutex<Option<String>>> = OnceLock::new();
const CHROME_SUBCLASS_ID: usize = 101;

fn command_hotkeys_slot() -> &'static Mutex<Vec<(u32, u32, String)>> {
    COMMAND_HOTKEYS.get_or_init(|| Mutex::new(Vec::new()))
}

fn pending_hotkey_slot() -> &'static Mutex<Option<String>> {
    PENDING_HOTKEY_TARGET.get_or_init(|| Mutex::new(None))
}

#[derive(Clone, Copy, Debug)]
pub struct RecordedKeyEvent {
    pub vk: u32,
    pub down: bool,
    pub is_extended: bool,
}

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

static RECORD_HOOK_TID: AtomicU32 = AtomicU32::new(0);
static RECORDED_KEYS: OnceLock<Mutex<Vec<RecordedKeyEvent>>> = OnceLock::new();
static RECORD_WAKE: OnceLock<Mutex<Option<WakeCallback>>> = OnceLock::new();

fn recorded_keys_slot() -> &'static Mutex<Vec<RecordedKeyEvent>> {
    RECORDED_KEYS.get_or_init(|| Mutex::new(Vec::new()))
}

fn record_wake_slot() -> &'static Mutex<Option<WakeCallback>> {
    RECORD_WAKE.get_or_init(|| Mutex::new(None))
}

unsafe extern "system" fn record_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && HOTKEY_RECORDING.load(Ordering::Acquire) {
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let down = wparam.0 == WM_KEYDOWN as usize || wparam.0 == WM_SYSKEYDOWN as usize;
        let up = wparam.0 == WM_KEYUP as usize || wparam.0 == WM_SYSKEYUP as usize;
        if up {
            // NEVER swallow WM_KEYUP / WM_SYSKEYUP — swallowing key-up leaves Windows'
            // async modifier state stuck down (breaking Alt+Tab and normal typing!).
            if let Ok(mut q) = recorded_keys_slot().try_lock() {
                q.push(RecordedKeyEvent {
                    vk: k.vkCode,
                    down: false,
                    is_extended: (k.flags.0 & 1) != 0,
                });
            }
            if let Ok(g) = record_wake_slot().try_lock()
                && let Some(wake) = g.as_ref()
            {
                wake();
            }
            return unsafe { CallNextHookEx(None, code, wparam, lparam) };
        }
        if down {
            // Let Escape / Enter (non-numpad) / Backspace flow normally to Settings UI
            let is_extended = (k.flags.0 & 1) != 0;
            if k.vkCode == 0x1B || k.vkCode == 0x08 || (k.vkCode == 0x0D && !is_extended) {
                return unsafe { CallNextHookEx(None, code, wparam, lparam) };
            }
            // Never block Alt+Tab so window switching always works
            let alt_down =
                (k.flags.0 & LLKHF_ALTDOWN.0) != 0 || unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } < 0;
            if k.vkCode == 0x09 && alt_down {
                return unsafe { CallNextHookEx(None, code, wparam, lparam) };
            }

            if let Ok(mut q) = recorded_keys_slot().try_lock() {
                q.push(RecordedKeyEvent {
                    vk: k.vkCode,
                    down: true,
                    is_extended,
                });
            }
            if let Ok(g) = record_wake_slot().try_lock()
                && let Some(wake) = g.as_ref()
            {
                wake();
            }

            // Let Ctrl/Alt/Shift key-down pass through so Windows' modifier state stays 100% in sync;
            // only swallow LWin/RWin and non-modifier main keys so Start Menu, Copilot Settings,
            // CapsLock LED, and other apps' global shortcuts never trigger while recording.
            if matches!(k.vkCode, 0xA0..=0xA5) {
                return unsafe { CallNextHookEx(None, code, wparam, lparam) };
            }
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Registers an optional UI wake callback used by the low-level hotkey recording hook.
pub fn set_hotkey_recording_wake(wake: Option<Arc<dyn Fn() + Send + Sync>>) {
    if let Ok(mut g) = record_wake_slot().lock() {
        *g = wake;
    }
}

/// Drains raw low-level key events captured while the Hotkey Recorder popover is open.
pub fn drain_recorded_keys() -> Vec<RecordedKeyEvent> {
    recorded_keys_slot()
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default()
}

/// Temporarily pauses global hotkey execution and installs a dedicated low-level `WH_KEYBOARD_LL`
/// recording hook while the Settings Hotkey Recorder popover is open so Copilot, LWin/RWin,
/// CapsLock, F1-F24, and system shortcuts can be captured cleanly without OS interference.
pub fn set_hotkey_recording(recording: bool) {
    let was = HOTKEY_RECORDING.swap(recording, Ordering::AcqRel);
    if recording && !was {
        if let Ok(mut q) = recorded_keys_slot().lock() {
            q.clear();
        }
        std::thread::spawn(|| unsafe {
            let tid = GetCurrentThreadId();
            RECORD_HOOK_TID.store(tid, Ordering::Release);
            let hinst: HINSTANCE = GetModuleHandleW(None)
                .map(Into::into)
                .unwrap_or_default();
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(record_hook_proc), hinst, 0).ok();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if let Some(h) = hook {
                let _ = UnhookWindowsHookEx(h);
            }
            let _ = RECORD_HOOK_TID.compare_exchange(tid, 0, Ordering::AcqRel, Ordering::Acquire);
        });
    } else if !recording && was {
        let tid = RECORD_HOOK_TID.swap(0, Ordering::AcqRel);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Ok(mut q) = recorded_keys_slot().lock() {
            q.clear();
        }
    }
}

pub fn take_pending_hotkey_target() -> Option<String> {
    pending_hotkey_slot().lock().ok().and_then(|mut g| g.take())
}

// squircle state for WM_SIZE clip rebuilds
static SQUIRCLE_ON: AtomicBool = AtomicBool::new(false);
static SQUIRCLE_RADIUS_PX: AtomicU32 = AtomicU32::new(0);
// main Atlas window handle so native dialogs can sit above it cleanly
static ATLAS_MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
// previously focused app window so Paste (Enter) pastes directly into it
static PREV_FOREGROUND_HWND: AtomicIsize = AtomicIsize::new(0);
static PREV_FOREGROUND_APP: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn prev_app_slot() -> &'static Mutex<Option<String>> {
    PREV_FOREGROUND_APP.get_or_init(|| Mutex::new(None))
}

pub fn previous_foreground_app_name() -> Option<String> {
    prev_app_slot().lock().ok().and_then(|g| g.clone())
}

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
pub fn apply_window_chrome(window: &Window, dark: bool, squircle: bool, opaque: bool) {
    apply_window_chrome_impl(window, dark, squircle, opaque, false);
}

fn apply_window_chrome_impl(
    window: &Window,
    dark: bool,
    squircle: bool,
    opaque: bool,
    taskbar_app: bool,
) {
    if window.is_minimized() == Some(true) || window.inner_size().width == 0 {
        return;
    }
    let Some(hwnd) = hwnd_from_window(window) else {
        return;
    };
    if !taskbar_app {
        ATLAS_MAIN_HWND.store(hwnd.0 as isize, Ordering::Release);
    }
    unsafe {
        // squircle: borderless WS_POPUP + MARGINS(0) so DWM doesn't fill outer corners black;
        // rounded: WS_THICKFRAME + MARGINS(-1) for native DWM Acrylic + round corners + shadow.
        let mut style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        if squircle {
            style &= !(WS_THICKFRAME.0 as isize);
        } else {
            style |= WS_THICKFRAME.0 as isize;
        }
        if taskbar_app {
            // Convert borderless WS_POPUP into a genuine overlapped taskbar window
            // (WM_NCCALCSIZE=0 keeps it 100% frameless while preserving Taskbar minimize/restore!)
            style &= !(WS_POPUP.0 as isize);
            style |= (WS_CAPTION.0 | WS_MINIMIZEBOX.0 | WS_SYSMENU.0) as isize;
        } else {
            style &= !(WS_SYSMENU.0 as isize);
        }
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        let _ = SetWindowSubclass(hwnd, Some(chrome_subclass_proc), CHROME_SUBCLASS_ID, 0);

        // Taskbar app windows (Settings) stay in Taskbar & Alt+Tab; palette stays hidden.
        let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if taskbar_app {
            ex_style &= !(WS_EX_TOOLWINDOW.0 as isize);
            ex_style |= WS_EX_APPWINDOW.0 as isize;
        } else {
            ex_style |= WS_EX_TOOLWINDOW.0 as isize;
            ex_style &= !(WS_EX_APPWINDOW.0 as isize);
        }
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
        // opaque: disable all behind-window blur/backdrop effects.
        let corner: DWM_WINDOW_CORNER_PREFERENCE =
            if squircle { DWMWCP_DONOTROUND } else { DWMWCP_ROUND };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let backdrop: DWM_SYSTEMBACKDROP_TYPE = if squircle || opaque {
            DWMSBT_NONE
        } else {
            DWMSBT_TRANSIENTWINDOW
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as *const _,
            std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        );
        let use_host_backdrop = BOOL::from(squircle && !opaque);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_HOSTBACKDROPBRUSH,
            &use_host_backdrop as *const _ as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );
        if squircle && !opaque {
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
            let x = (work.left + (work_w - w) / 2).max(work.left);
            let raw_y = work.top + ((work_h - h) as f32 * 0.36) as i32;
            let y = raw_y.clamp(work.top + 8, (work.bottom - h - 8).max(work.top));
            window.set_outer_position(PhysicalPosition::new(x, y));
        }
    }
}

/// Captures the currently focused external window BEFORE Atlas becomes visible/focused.
pub fn capture_foreground_window() {
    unsafe {
        let fg = GetForegroundWindow();
        let main_raw = ATLAS_MAIN_HWND.load(Ordering::Acquire);
        if fg.is_invalid() || (main_raw != 0 && fg.0 as isize == main_raw) {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == std::process::id() {
            return;
        }
        if is_manageable_window(fg) {
            PREV_FOREGROUND_HWND.store(fg.0 as isize, Ordering::Release);
            let app_name = process_name_for_hwnd(fg).map(|(n, _)| n);
            if let Ok(mut g) = prev_app_slot().lock() {
                *g = app_name;
            }
        } else {
            // Focused on Desktop / Taskbar: clear stale previous window so we never move a buried background app
            PREV_FOREGROUND_HWND.store(0, Ordering::Release);
            if let Ok(mut g) = prev_app_slot().lock() {
                *g = None;
            }
        }
    }
}

/// Fast non-blocking foreground capture safe for `WH_KEYBOARD_LL` (<10µs, no `OpenProcess`).
unsafe fn capture_foreground_hwnd_fast() {
    let fg = unsafe { GetForegroundWindow() };
    let main_raw = ATLAS_MAIN_HWND.load(Ordering::Acquire);
    if fg.is_invalid() || (main_raw != 0 && fg.0 as isize == main_raw) {
        return;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
    if pid == std::process::id() {
        return;
    }
    if unsafe { is_manageable_window(fg) } {
        PREV_FOREGROUND_HWND.store(fg.0 as isize, Ordering::Release);
    } else {
        PREV_FOREGROUND_HWND.store(0, Ordering::Release);
    }
}

/// Reliably brings the palette to foreground focus even when triggered from another app.
pub fn force_foreground_focus(window: &Window) {
    let Some(hwnd) = hwnd_from_window(window) else {
        return;
    };
    ATLAS_MAIN_HWND.store(hwnd.0 as isize, Ordering::Release);
    force_foreground_focus_hwnd(hwnd, true);
}

fn force_foreground_focus_hwnd(hwnd: HWND, record_previous: bool) {
    unsafe {
        let current_tid = windows::Win32::System::Threading::GetCurrentThreadId();
        let fg = GetForegroundWindow();
        if record_previous && !fg.is_invalid() && fg != hwnd {
            PREV_FOREGROUND_HWND.store(fg.0 as isize, Ordering::Release);
            let app_name = process_name_for_hwnd(fg).map(|(n, _)| n);
            if let Ok(mut g) = prev_app_slot().lock() {
                *g = app_name;
            }
        }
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

/// Temporarily toggles Atlas's topmost state so native dialogs open cleanly above it while both stay visible.
pub fn set_main_window_topmost(topmost: bool) {
    let raw = ATLAS_MAIN_HWND.load(Ordering::Acquire);
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as *mut _);
    let insert_after = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

fn restore_main_window_after_dialog() {
    let raw = ATLAS_MAIN_HWND.load(Ordering::Acquire);
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as *mut _);
    set_main_window_topmost(true);
    force_foreground_focus_hwnd(hwnd, false);
}

const MOD_BIT_ALT: u32 = 1 << 0;
const MOD_BIT_CTRL: u32 = 1 << 1;
const MOD_BIT_SHIFT: u32 = 1 << 2;
const MOD_BIT_WIN: u32 = 1 << 3;
const MOD_BIT_LALT: u32 = 1 << 4;
const MOD_BIT_RALT: u32 = 1 << 5;
const MOD_BIT_LCTRL: u32 = 1 << 6;
const MOD_BIT_RCTRL: u32 = 1 << 7;
const MOD_BIT_LSHIFT: u32 = 1 << 8;
const MOD_BIT_RSHIFT: u32 = 1 << 9;
const MOD_BIT_LWIN: u32 = 1 << 10;
const MOD_BIT_RWIN: u32 = 1 << 11;
const MOD_BIT_DOUBLE_TAP: u32 = 1 << 16;

fn is_single_key_allowed_vk(vk: u32) -> bool {
    matches!(
        vk,
        0x13 | 0x14 | 0x2C | 0x2D | 0x60..=0x6F | 0x70..=0x87 | 0x91
    )
}

/// Parses a hotkey spec like `"Alt+Space"`, `"Ctrl+Alt+Shift+F7"`, `"LWin+RWin"`,
/// `"Ctrl+Ctrl"`, `"Copilot"`, `"CapsLock"`, or `"Num5"` into `(vk, mods)`.
pub fn parse_hotkey_spec(spec: &str) -> Option<(u32, u32)> {
    let parts: Vec<String> = spec
        .split('+')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }

    // Special Copilot hardware key (LWin + LShift + F23)
    if parts.len() == 1 && parts[0] == "copilot" {
        return Some((0x86, MOD_BIT_WIN | MOD_BIT_SHIFT)); // VK_F23
    }

    // Double-tap modifier shortcuts (e.g. "Ctrl+Ctrl", "Alt+Alt", "Shift+Shift", "Win+Win")
    if parts.len() == 2 && parts[0] == parts[1] {
        let tap_vk = match parts[0].as_str() {
            "ctrl" | "control" => Some(VK_CONTROL.0 as u32),
            "lctrl" => Some(0xA2),
            "rctrl" => Some(0xA3),
            "alt" | "option" => Some(VK_MENU.0 as u32),
            "lalt" => Some(0xA4),
            "ralt" => Some(0xA5),
            "shift" => Some(VK_SHIFT.0 as u32),
            "lshift" => Some(0xA0),
            "rshift" => Some(0xA1),
            "win" | "super" | "meta" => Some(0x5B), // VK_LWIN (hook matches either L/R Win)
            "lwin" => Some(0x5B),
            "rwin" => Some(0x5C),
            _ => None,
        };
        if let Some(vk) = tap_vk {
            return Some((vk, MOD_BIT_DOUBLE_TAP));
        }
    }

    // Dual-side modifier combos (e.g. "LWin+RWin", "LCtrl+RCtrl", "LAlt+RAlt", "LShift+RShift")
    if parts.len() == 2 {
        match (parts[0].as_str(), parts[1].as_str()) {
            ("lwin", "rwin") | ("rwin", "lwin") => return Some((0x5C, MOD_BIT_LWIN)),
            ("lctrl", "rctrl") | ("rctrl", "lctrl") => return Some((0xA3, MOD_BIT_LCTRL)),
            ("lalt", "ralt") | ("ralt", "lalt") => return Some((0xA5, MOD_BIT_LALT)),
            ("lshift", "rshift") | ("rshift", "lshift") => return Some((0xA1, MOD_BIT_LSHIFT)),
            _ => {}
        }
    }

    let mut mods: u32 = 0;
    let mut vk: Option<u32> = None;
    for part in &parts {
        match part.as_str() {
            "alt" | "option" => mods |= MOD_BIT_ALT,
            "lalt" => mods |= MOD_BIT_LALT,
            "ralt" => mods |= MOD_BIT_RALT,
            "ctrl" | "control" => mods |= MOD_BIT_CTRL,
            "lctrl" => mods |= MOD_BIT_LCTRL,
            "rctrl" => mods |= MOD_BIT_RCTRL,
            "shift" => mods |= MOD_BIT_SHIFT,
            "lshift" => mods |= MOD_BIT_LSHIFT,
            "rshift" => mods |= MOD_BIT_RSHIFT,
            "win" | "super" | "meta" | "mod4" => mods |= MOD_BIT_WIN,
            "lwin" => mods |= MOD_BIT_LWIN,
            "rwin" => mods |= MOD_BIT_RWIN,
            "copilot" => {
                mods |= MOD_BIT_WIN | MOD_BIT_SHIFT;
                vk = Some(0x86);
            }
            "space" => vk = Some(VK_SPACE.0 as u32),
            "tab" => vk = Some(0x09),
            "enter" | "return" | "numenter" | "numpadenter" => vk = Some(0x0D),
            "capslock" | "caps" => vk = Some(0x14),
            "pause" => vk = Some(0x13),
            "pageup" | "pgup" => vk = Some(0x21),
            "pagedown" | "pgdn" => vk = Some(0x22),
            "end" => vk = Some(0x23),
            "home" => vk = Some(0x24),
            "left" => vk = Some(0x25),
            "up" => vk = Some(0x26),
            "right" => vk = Some(0x27),
            "down" => vk = Some(0x28),
            "printscreen" | "prtsc" => vk = Some(0x2C),
            "insert" | "ins" => vk = Some(0x2D),
            "delete" | "del" => vk = Some(0x2E),
            "scrolllock" => vk = Some(0x91),
            "num0" | "numpad0" => vk = Some(0x60),
            "num1" | "numpad1" => vk = Some(0x61),
            "num2" | "numpad2" => vk = Some(0x62),
            "num3" | "numpad3" => vk = Some(0x63),
            "num4" | "numpad4" => vk = Some(0x64),
            "num5" | "numpad5" => vk = Some(0x65),
            "num6" | "numpad6" => vk = Some(0x66),
            "num7" | "numpad7" => vk = Some(0x67),
            "num8" | "numpad8" => vk = Some(0x68),
            "num9" | "numpad9" => vk = Some(0x69),
            "num*" | "numpad*" | "numpadmultiply" => vk = Some(0x6A),
            "num+" | "numpad+" | "numpadadd" => vk = Some(0x6B),
            "num-" | "numpad-" | "numpadsubtract" => vk = Some(0x6D),
            "num." | "numpad." | "numpaddecimal" => vk = Some(0x6E),
            "num/" | "numpad/" | "numpaddivide" => vk = Some(0x6F),
            ";" => vk = Some(0xBA),
            "=" => vk = Some(0xBB),
            "," => vk = Some(0xBC),
            "-" => vk = Some(0xBD),
            "." => vk = Some(0xBE),
            "/" => vk = Some(0xBF),
            "`" => vk = Some(0xC0),
            "[" => vk = Some(0xDB),
            "\\" => vk = Some(0xDC),
            "]" => vk = Some(0xDD),
            "'" => vk = Some(0xDE),
            s if s.starts_with('f') && s.len() <= 3 => {
                if let Ok(n) = s[1..].parse::<u32>()
                    && (1..=24).contains(&n)
                {
                    vk = Some(0x6F + n); // VK_F1 = 0x70 .. VK_F24 = 0x87
                }
            }
            s if s.len() == 1 => {
                let b = s.as_bytes()[0].to_ascii_uppercase();
                if b.is_ascii_alphanumeric() {
                    vk = Some(b as u32);
                }
            }
            _ => {}
        }
    }
    let key = vk?;
    if mods == 0 && !is_single_key_allowed_vk(key) {
        return None;
    }
    Some((key, mods))
}

/// Parses a hotkey string like `"Alt+Space"`, `"Ctrl+Shift+Space"`, `"Alt+Q"` and updates the live global hook.
pub fn update_global_hotkey(spec: &str) {
    let (vk, mods) = parse_hotkey_spec(spec).unwrap_or((VK_SPACE.0 as u32, 1));
    HOTKEY_MODS.store(mods, Ordering::Release);
    HOTKEY_VK.store(vk, Ordering::Release);
}

/// Updates all custom per-command and per-application global hotkeys in the low-level keyboard hook.
pub fn update_command_hotkeys(map: &HashMap<String, String>) {
    let mut entries = Vec::new();
    for (target, spec) in map {
        if let Some((vk, mods)) = parse_hotkey_spec(spec) {
            entries.push((vk, mods, target.clone()));
        }
    }
    if let Ok(mut g) = command_hotkeys_slot().lock() {
        *g = entries;
    }
}

/// Opens an application or minimizes it if `toggle_visibility` is enabled and it is currently foreground.
pub fn open_or_toggle_app(target: &str, exe_hint: Option<&str>, toggle_visibility: bool) {
    if toggle_visibility
        && let Some(hint) = exe_hint
    {
        unsafe {
            let fg = GetForegroundWindow();
            if !fg.is_invalid()
                && let Some((_, Some(fg_exe))) = process_name_for_hwnd(fg)
                && fg_exe.eq_ignore_ascii_case(hint)
            {
                let _ = ShowWindow(fg, SW_MINIMIZE);
                return;
            }
        }
    }
    open_path_or_app(target);
}

/// Registers or removes Atlas from Windows Startup (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`).
pub fn set_launch_at_login(enabled: bool) {
    unsafe {
        let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let name = to_wide("Atlas");
        let mut hkey = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            if enabled {
                if let Ok(exe) = std::env::current_exe() {
                    let val = format!("\"{}\"", exe.display());
                    let wide = to_wide(&val);
                    let bytes = std::slice::from_raw_parts(
                        wide.as_ptr() as *const u8,
                        wide.len() * 2,
                    );
                    let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes));
                }
            } else {
                let _ = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
            }
            let _ = RegCloseKey(hkey);
        }
    }
}

fn match_hotkey_mods(want_mods: u32, k: &KBDLLHOOKSTRUCT) -> bool {
    let lalt = unsafe { GetAsyncKeyState(0xA4) } < 0;
    let ralt = unsafe { GetAsyncKeyState(0xA5) } < 0;
    let alt = lalt || ralt || (k.flags.0 & LLKHF_ALTDOWN.0) != 0;
    let lctrl = unsafe { GetAsyncKeyState(0xA2) } < 0;
    let rctrl = unsafe { GetAsyncKeyState(0xA3) } < 0;
    let ctrl = lctrl || rctrl || unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } < 0;
    let lshift = unsafe { GetAsyncKeyState(0xA0) } < 0;
    let rshift = unsafe { GetAsyncKeyState(0xA1) } < 0;
    let shift = lshift || rshift || unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) } < 0;
    let lwin = unsafe { GetAsyncKeyState(0x5B) } < 0;
    let rwin = unsafe { GetAsyncKeyState(0x5C) } < 0;
    let win = lwin || rwin;

    let want_alt = (want_mods & (MOD_BIT_ALT | MOD_BIT_LALT | MOD_BIT_RALT)) != 0;
    let want_ctrl = (want_mods & (MOD_BIT_CTRL | MOD_BIT_LCTRL | MOD_BIT_RCTRL)) != 0;
    let want_shift = (want_mods & (MOD_BIT_SHIFT | MOD_BIT_LSHIFT | MOD_BIT_RSHIFT)) != 0;
    let want_win = (want_mods & (MOD_BIT_WIN | MOD_BIT_LWIN | MOD_BIT_RWIN)) != 0;

    if alt != want_alt || ctrl != want_ctrl || shift != want_shift || win != want_win {
        return false;
    }
    if (want_mods & MOD_BIT_LALT) != 0 && !lalt {
        return false;
    }
    if (want_mods & MOD_BIT_RALT) != 0 && !ralt {
        return false;
    }
    if (want_mods & MOD_BIT_LCTRL) != 0 && !lctrl {
        return false;
    }
    if (want_mods & MOD_BIT_RCTRL) != 0 && !rctrl {
        return false;
    }
    if (want_mods & MOD_BIT_LSHIFT) != 0 && !lshift {
        return false;
    }
    if (want_mods & MOD_BIT_RSHIFT) != 0 && !rshift {
        return false;
    }
    if (want_mods & MOD_BIT_LWIN) != 0 && !lwin {
        return false;
    }
    if (want_mods & MOD_BIT_RWIN) != 0 && !rwin {
        return false;
    }
    true
}

fn canonical_tap_vk(vk: u32) -> Option<u32> {
    match vk {
        0xA2 | 0xA3 => Some(VK_CONTROL.0 as u32),
        0xA4 | 0xA5 => Some(VK_MENU.0 as u32),
        0xA0 | 0xA1 => Some(VK_SHIFT.0 as u32),
        0x5B | 0x5C => Some(0x5B),
        _ => None,
    }
}

static LAST_TAP_VK: AtomicU32 = AtomicU32::new(0);
static LAST_TAP_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn now_ms_monotonic() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && !HOTKEY_RECORDING.load(Ordering::Acquire) {
        let down = wparam.0 == WM_KEYDOWN as usize || wparam.0 == WM_SYSKEYDOWN as usize;
        // NEVER swallow key-up events — always let Windows reset key/modifier state cleanly!
        if !down {
            return unsafe { CallNextHookEx(None, code, wparam, lparam) };
        }
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let want_vk = HOTKEY_VK.load(Ordering::Acquire);
        let want_mods = HOTKEY_MODS.load(Ordering::Acquire);

        // Check double-tap modifier match (e.g. Ctrl+Ctrl, Win+Win)
        let mut double_tap_hit: Option<u32> = None;
        if let Some(canon) = canonical_tap_vk(k.vkCode) {
            let now = now_ms_monotonic();
            let prev_vk = LAST_TAP_VK.swap(canon, Ordering::AcqRel);
            let prev_ms = LAST_TAP_MS.swap(now, Ordering::AcqRel);
            if prev_vk == canon && now.saturating_sub(prev_ms) <= 400 && now.saturating_sub(prev_ms) >= 35 {
                double_tap_hit = Some(canon);
                LAST_TAP_VK.store(0, Ordering::Release);
            }
        } else {
            LAST_TAP_VK.store(0, Ordering::Release);
        }

        let launcher_matched = if (want_mods & MOD_BIT_DOUBLE_TAP) != 0 {
            double_tap_hit.is_some_and(|c| c == want_vk || k.vkCode == want_vk)
        } else {
            k.vkCode == want_vk && match_hotkey_mods(want_mods, k)
        };

        if launcher_matched {
            unsafe { capture_foreground_hwnd_fast() };
            if let Some(cb) = HOTKEY_CALLBACK.get() {
                log::info!("Global launcher hotkey fired (vk={want_vk:#X}, mods={want_mods})");
                cb();
            }
            return LRESULT(1);
        }

        if let Ok(list) = command_hotkeys_slot().try_lock()
            && let Some((_, _, target)) = list.iter().find(|(vk, m, _)| {
                if (*m & MOD_BIT_DOUBLE_TAP) != 0 {
                    double_tap_hit.is_some_and(|c| c == *vk || k.vkCode == *vk)
                } else {
                    *vk == k.vkCode && match_hotkey_mods(*m, k)
                }
            })
        {
            unsafe { capture_foreground_hwnd_fast() };
            if let Ok(mut slot) = pending_hotkey_slot().try_lock() {
                *slot = Some(target.clone());
            }
            if let Some(cb) = HOTKEY_CALLBACK.get() {
                cb();
            }
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" {
    fn SetWinEventHook(
        event_min: u32,
        event_max: u32,
        hmod_win_event_proc: *mut core::ffi::c_void,
        pfn_win_event_proc: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            u32,
            HWND,
            i32,
            i32,
            u32,
            u32,
        ),
        id_process: u32,
        id_thread: u32,
        dw_flags: u32,
    ) -> *mut core::ffi::c_void;
    fn UnhookWinEvent(h_win_event_hook: *mut core::ffi::c_void) -> BOOL;
}

const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

unsafe extern "system" fn foreground_event_proc(
    _hook: *mut core::ffi::c_void,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if event != EVENT_SYSTEM_FOREGROUND || hwnd.0.is_null() {
        return;
    }
    let main_raw = ATLAS_MAIN_HWND.load(Ordering::Acquire);
    if main_raw != 0 && hwnd.0 as isize == main_raw {
        return;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == std::process::id() {
        return;
    }
    if unsafe { is_manageable_window(hwnd) } {
        PREV_FOREGROUND_HWND.store(hwnd.0 as isize, Ordering::Release);
        let app_name = unsafe { process_name_for_hwnd(hwnd) }.map(|(n, _)| n);
        if let Ok(mut g) = prev_app_slot().lock() {
            *g = app_name;
        }
    } else {
        PREV_FOREGROUND_HWND.store(0, Ordering::Release);
        if let Ok(mut g) = prev_app_slot().lock() {
            *g = None;
        }
    }
}

/// Starts a background thread listening for Alt+Space (low-level hook + RegisterHotKey fallback)
/// and tracking external foreground window transitions via `EVENT_SYSTEM_FOREGROUND`.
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
        let fg_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            core::ptr::null_mut(),
            foreground_event_proc,
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        let fallback = RegisterHotKey(None, FALLBACK_ID, MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32).is_ok();
        log::info!(
            "Global hotkey Alt+Space active (hook={}, fallback={}, fg_hook={})",
            hook.is_some(),
            fallback,
            !fg_hook.is_null()
        );

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY && msg.wParam.0 == FALLBACK_ID as usize {
                capture_foreground_hwnd_fast();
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
        if !fg_hook.is_null() {
            let _ = UnhookWinEvent(fg_hook);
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
    copy_files_to_clipboard(&[path.to_string()])
}

/// Put one or more file paths onto the Windows clipboard as `CF_HDROP`.
pub fn copy_files_to_clipboard(paths: &[String]) -> bool {
    const CF_HDROP: u32 = 15;
    if paths.is_empty() {
        return false;
    }
    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(OsStr::new(p).encode_wide());
        wide.push(0);
    }
    wide.push(0); // double-NUL terminator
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

/// Reads `CF_HDROP` file paths from the Windows clipboard, if present.
pub fn clipboard_drop_files() -> Option<Vec<String>> {
    const CF_HDROP: u32 = 15;
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP).is_err() {
            return None;
        }
        if OpenClipboard(None).is_err() {
            return None;
        }
        let mut paths = Vec::new();
        if let Ok(handle) = GetClipboardData(CF_HDROP) {
            let hdrop = HDROP(handle.0);
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            for i in 0..count.min(64) {
                let len = DragQueryFileW(hdrop, i, None);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len as usize + 1];
                let copied = DragQueryFileW(hdrop, i, Some(&mut buf));
                if copied > 0 {
                    let s = String::from_utf16_lossy(&buf[..copied as usize]);
                    if !s.is_empty() {
                        paths.push(s);
                    }
                }
            }
        }
        let _ = CloseClipboard();
        if paths.is_empty() { None } else { Some(paths) }
    }
}

/// Detects the application that owns the current clipboard (falling back to foreground window).
/// Returns `(friendly_app_name, exe_path)`.
pub fn active_clipboard_source() -> Option<(String, Option<String>)> {
    unsafe {
        let hwnd = GetClipboardOwner()
            .ok()
            .filter(|h| !h.is_invalid())
            .unwrap_or_else(|| GetForegroundWindow());
        if hwnd.is_invalid() {
            return None;
        }
        process_name_for_hwnd(hwnd)
    }
}

unsafe fn process_name_for_hwnd(hwnd: HWND) -> Option<(String, Option<String>)> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    let proc = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? };
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            proc,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok()
    };
    let _ = unsafe { CloseHandle(proc) };
    if !ok || len == 0 {
        return None;
    }
    let exe_path = String::from_utf16_lossy(&buf[..len as usize]);
    let stem = Path::new(&exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown");
    let name = friendly_process_name(stem);
    Some((name, Some(exe_path)))
}

/// Opens Windows Terminal (or PowerShell fallback) at the given directory (or file's parent).
pub fn open_in_terminal(path: &str) {
    let p = Path::new(path);
    let dir = if p.is_dir() {
        p.to_path_buf()
    } else {
        p.parent().map(Path::to_path_buf).unwrap_or_else(|| p.to_path_buf())
    };
    let dir_str = dir.to_string_lossy().into_owned();
    if std::process::Command::new("wt.exe")
        .args(["-d", &dir_str])
        .spawn()
        .is_err()
    {
        let _ = std::process::Command::new("powershell.exe")
            .args(["-NoExit", "-Command", &format!("Set-Location -LiteralPath '{}'", dir_str.replace('\'', "''"))])
            .spawn();
    }
}

/// Opens a native Windows multi-file picker dialog on a background thread and passes chosen paths to `on_done`.
pub fn pick_feedback_files_dialog(on_done: impl FnOnce(Vec<String>) + Send + 'static) {
    std::thread::spawn(move || unsafe {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        };
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        set_main_window_topmost(false);
        let mut out = Vec::new();
        let _: WinResult<()> = (|| {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let opts = dialog.GetOptions()?;
            dialog.SetOptions(opts | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST)?;
            let spec_name = to_wide("Supported Files (Text, PDF, Images, Video)");
            let spec_pat = to_wide("*.txt;*.log;*.md;*.pdf;*.png;*.jpg;*.jpeg;*.webp;*.gif;*.mp4;*.mov;*.webm");
            let all_name = to_wide("All Files");
            let all_pat = to_wide("*.*");
            let filters = [
                COMDLG_FILTERSPEC {
                    pszName: PCWSTR(spec_name.as_ptr()),
                    pszSpec: PCWSTR(spec_pat.as_ptr()),
                },
                COMDLG_FILTERSPEC {
                    pszName: PCWSTR(all_name.as_ptr()),
                    pszSpec: PCWSTR(all_pat.as_ptr()),
                },
            ];
            let _ = dialog.SetFileTypes(&filters);
            if dialog.Show(None).is_ok()
                && let Ok(items) = dialog.GetResults()
                && let Ok(count) = items.GetCount()
            {
                for i in 0..count.min(5) {
                    if let Ok(item) = items.GetItemAt(i)
                        && let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH)
                    {
                        if let Ok(path) = pwstr.to_string() {
                            out.push(path);
                        }
                        CoTaskMemFree(Some(pwstr.0 as *const _));
                    }
                }
            }
            Ok(())
        })();
        CoUninitialize();
        restore_main_window_after_dialog();
        on_done(out);
    });
}

/// Opens a native Windows folder picker dialog above Atlas and returns the chosen path (or `None`).
pub fn pick_folder_dialog(on_done: impl FnOnce(Option<String>) + Send + 'static) {
    std::thread::spawn(move || unsafe {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        };
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        set_main_window_topmost(false);
        let mut out = None;
        let _: WinResult<()> = (|| {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let opts = dialog.GetOptions()?;
            dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FILEMUSTEXIST)?;
            if dialog.Show(None).is_ok()
                && let Ok(item) = dialog.GetResult()
                && let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH)
            {
                if let Ok(path) = pwstr.to_string() {
                    out = Some(path);
                }
                CoTaskMemFree(Some(pwstr.0 as *const _));
            }
            Ok(())
        })();
        CoUninitialize();
        restore_main_window_after_dialog();
        on_done(out);
    });
}

/// Opens a native Windows JSON file picker dialog above Atlas.
pub fn pick_json_open_dialog(on_done: impl FnOnce(Option<String>) + Send + 'static) {
    std::thread::spawn(move || unsafe {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        };
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        set_main_window_topmost(false);
        let mut out = None;
        let _: WinResult<()> = (|| {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let opts = dialog.GetOptions()?;
            dialog.SetOptions(opts | FOS_FILEMUSTEXIST)?;
            let spec_name = to_wide("Atlas Backup / JSON (*.json)");
            let spec_pat = to_wide("*.json");
            let filters = [COMDLG_FILTERSPEC {
                pszName: PCWSTR(spec_name.as_ptr()),
                pszSpec: PCWSTR(spec_pat.as_ptr()),
            }];
            let _ = dialog.SetFileTypes(&filters);
            if dialog.Show(None).is_ok()
                && let Ok(item) = dialog.GetResult()
                && let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH)
            {
                if let Ok(path) = pwstr.to_string() {
                    out = Some(path);
                }
                CoTaskMemFree(Some(pwstr.0 as *const _));
            }
            Ok(())
        })();
        CoUninitialize();
        restore_main_window_after_dialog();
        on_done(out);
    });
}

/// Opens a native Windows Save JSON dialog above Atlas.
pub fn pick_json_save_dialog(
    default_name: String,
    on_done: impl FnOnce(Option<String>) + Send + 'static,
) {
    std::thread::spawn(move || unsafe {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        };
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        set_main_window_topmost(false);
        let mut out = None;
        let _: WinResult<()> = (|| {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            let name_w = to_wide(&default_name);
            let ext_w = to_wide("json");
            let spec_name = to_wide("Atlas Backup (*.atlas.json)");
            let spec_pat = to_wide("*.json");
            let filters = [COMDLG_FILTERSPEC {
                pszName: PCWSTR(spec_name.as_ptr()),
                pszSpec: PCWSTR(spec_pat.as_ptr()),
            }];
            let _ = dialog.SetFileTypes(&filters);
            let _ = dialog.SetDefaultExtension(PCWSTR(ext_w.as_ptr()));
            let _ = dialog.SetFileName(PCWSTR(name_w.as_ptr()));
            if dialog.Show(None).is_ok()
                && let Ok(item) = dialog.GetResult()
                && let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH)
            {
                if let Ok(path) = pwstr.to_string() {
                    out = Some(path);
                }
                CoTaskMemFree(Some(pwstr.0 as *const _));
            }
            Ok(())
        })();
        CoUninitialize();
        restore_main_window_after_dialog();
        on_done(out);
    });
}

fn friendly_process_name(stem: &str) -> String {
    match stem.to_ascii_lowercase().as_str() {
        "brave" => "Brave".into(),
        "chrome" => "Google Chrome".into(),
        "msedge" => "Microsoft Edge".into(),
        "firefox" => "Firefox".into(),
        "zen" => "Zen Browser".into(),
        "arc" => "Arc".into(),
        "snippingtool" | "screenclippinghost" => "Snipping Tool".into(),
        "code" => "Visual Studio Code".into(),
        "cursor" => "Cursor".into(),
        "explorer" => "File Explorer".into(),
        "windowsterminal" | "wt" => "Windows Terminal".into(),
        "powershell" | "pwsh" => "PowerShell".into(),
        "cmd" => "Command Prompt".into(),
        "notepad" => "Notepad".into(),
        "discord" => "Discord".into(),
        "slack" => "Slack".into(),
        "spotify" => "Spotify".into(),
        "telegram" => "Telegram".into(),
        "whatsapp" => "WhatsApp".into(),
        "figma" => "Figma".into(),
        "notion" => "Notion".into(),
        "obsidian" => "Obsidian".into(),
        "atlas" => "Atlas".into(),
        "t3code" | "t3-code" | "t3 code" => "T3 Code".into(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "Unknown".into(),
            }
        }
    }
}

/// Restores the previously focused window and synthesizes Ctrl+V to paste directly into it.
pub fn paste_into_previous_window() {
    let prev = PREV_FOREGROUND_HWND.load(Ordering::Acquire);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(65));
        unsafe {
            if prev != 0 {
                let target = HWND(prev as *mut _);
                let _ = SetForegroundWindow(target);
                std::thread::sleep(std::time::Duration::from_millis(45));
            }
            let inputs = [
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_CONTROL,
                            ..Default::default()
                        },
                    },
                },
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_V,
                            ..Default::default()
                        },
                    },
                },
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_V,
                            dwFlags: KEYEVENTF_KEYUP,
                            ..Default::default()
                        },
                    },
                },
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_CONTROL,
                            dwFlags: KEYEVENTF_KEYUP,
                            ..Default::default()
                        },
                    },
                },
            ];
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    });
}

/// Opens a native Windows "Save As..." dialog on a background thread and copies `src_path` there.
pub fn save_file_as_dialog(src_path: String, default_name: String) {
    std::thread::spawn(move || unsafe {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        };
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        set_main_window_topmost(false);
        let res: WinResult<()> = (|| {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            let name_w = to_wide(&default_name);
            let ext_w = to_wide("png");
            let spec_name = to_wide("PNG Image");
            let spec_pat = to_wide("*.png");
            let filters = [COMDLG_FILTERSPEC {
                pszName: PCWSTR(spec_name.as_ptr()),
                pszSpec: PCWSTR(spec_pat.as_ptr()),
            }];
            let _ = dialog.SetFileTypes(&filters);
            let _ = dialog.SetDefaultExtension(PCWSTR(ext_w.as_ptr()));
            let _ = dialog.SetFileName(PCWSTR(name_w.as_ptr()));
            if dialog.Show(None).is_ok()
                && let Ok(item) = dialog.GetResult()
                && let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH)
            {
                if let Ok(dest) = pwstr.to_string() {
                    let _ = std::fs::copy(&src_path, dest);
                }
                CoTaskMemFree(Some(pwstr.0 as *const _));
            }
            Ok(())
        })();
        let _ = res;
        CoUninitialize();
        restore_main_window_after_dialog();
    });
}

/// Extracts text from an image file using Windows native WinRT OCR (`Windows.Media.Ocr`).
pub fn ocr_image_file(path: &str) -> Option<String> {
    use windows::Graphics::Imaging::BitmapDecoder;
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::{FileAccessMode, StorageFile};

    let engine = OcrEngine::TryCreateFromUserProfileLanguages().ok()?;
    let hpath = HSTRING::from(path);
    let file = StorageFile::GetFileFromPathAsync(&hpath).ok()?.get().ok()?;
    let stream = file.OpenAsync(FileAccessMode::Read).ok()?.get().ok()?;
    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.get().ok()?;
    let bitmap = decoder.GetSoftwareBitmapAsync().ok()?.get().ok()?;
    let result = engine.RecognizeAsync(&bitmap).ok()?.get().ok()?;
    let text = result.Text().ok()?.to_string();
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() { None } else { Some(trimmed) }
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

/// No-op on Windows (`winit::Window::set_visible(false)` hides the HWND directly).
pub fn hide_window(_window: &Window) {}

/// No-op on Windows (`winit::Window::set_visible(true)` shows the HWND directly).
pub fn show_window(_window: &Window) {}

/// Configures Liquid Glass / Acrylic / Opaque chrome for a standalone taskbar app window
/// (like Atlas Settings) that stays visible in the Taskbar & Alt+Tab and can be minimized independently.
pub fn apply_app_window_chrome(window: &Window, dark: bool, squircle: bool, opaque: bool) {
    apply_window_chrome_impl(window, dark, squircle, opaque, true);
}

/// Restores and focuses an already-open `"Atlas Settings"` window if present.
pub fn focus_existing_settings_window() -> bool {
    unsafe {
        let title = to_wide("Atlas Settings");
        let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) else {
            return false;
        };
        if hwnd.0.is_null() {
            return false;
        }
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(hwnd);
        true
    }
}

// ---------------------------------------------------------------------------
// Window Management (Win32 + DWM invisible border compensation)
// ---------------------------------------------------------------------------

use crate::services::window_mgmt::{
    CustomWindowCommand, ScreenRect, WindowAnchor, WindowCommandId, WindowCycling, WindowLayout,
    WindowLayoutEntry, WindowManageError, WindowMgmtConfig, compute_custom_rect,
    compute_proportional_display_rect, compute_target_rect, next_cycle_step, rects_nearly_equal,
};

#[derive(Clone, Copy)]
struct SavedWindowState {
    rect: ScreenRect,
    was_maximized: bool,
}

fn wm_undo_history() -> &'static Mutex<HashMap<isize, Vec<SavedWindowState>>> {
    static HIST: OnceLock<Mutex<HashMap<isize, Vec<SavedWindowState>>>> = OnceLock::new();
    HIST.get_or_init(|| Mutex::new(HashMap::new()))
}

unsafe fn hwnd_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..len])
}

unsafe fn is_manageable_window(hwnd: HWND) -> bool {
    if hwnd.0.is_null() || !unsafe { IsWindow(hwnd).as_bool() } {
        return false;
    }
    let main_raw = ATLAS_MAIN_HWND.load(Ordering::Acquire);
    if main_raw != 0 && hwnd.0 as isize == main_raw {
        return false;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == std::process::id() {
        return false;
    }
    let cls = unsafe { hwnd_class_name(hwnd) };
    !matches!(
        cls.as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow"
    )
}

unsafe fn resolve_target_hwnd(use_previous_window: bool) -> Result<HWND, WindowManageError> {
    if !use_previous_window {
        let fg = unsafe { GetForegroundWindow() };
        if unsafe { is_manageable_window(fg) } {
            return Ok(fg);
        }
        return Err(WindowManageError::NoFocusedWindow);
    }
    let prev = PREV_FOREGROUND_HWND.load(Ordering::Acquire);
    if prev != 0 {
        let h = HWND(prev as *mut core::ffi::c_void);
        if unsafe {
            is_manageable_window(h) && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool()
        } {
            return Ok(h);
        }
    }
    Err(WindowManageError::NoFocusedWindow)
}

unsafe fn get_visible_rect_and_insets(hwnd: HWND) -> Option<(ScreenRect, (i32, i32, i32, i32))> {
    let mut raw = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut raw) }.ok()?;
    let mut ext = raw;
    let _ = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut ext as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
    };
    let insets = (
        (ext.left - raw.left).clamp(0, 32),
        (ext.top - raw.top).clamp(0, 32),
        (raw.right - ext.right).clamp(0, 32),
        (raw.bottom - ext.bottom).clamp(0, 32),
    );
    let vis = ScreenRect {
        x: ext.left,
        y: ext.top,
        w: (ext.right - ext.left).max(1),
        h: (ext.bottom - ext.top).max(1),
    };
    Some((vis, insets))
}

unsafe extern "system" fn enum_monitors_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _lprc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = unsafe { &mut *(lparam.0 as *mut Vec<(HMONITOR, ScreenRect)>) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() } {
        let rc = mi.rcWork;
        list.push((
            hmon,
            ScreenRect {
                x: rc.left,
                y: rc.top,
                w: (rc.right - rc.left).max(1),
                h: (rc.bottom - rc.top).max(1),
            },
        ));
    }
    BOOL(1)
}

unsafe fn enumerate_monitors_sorted() -> Vec<(HMONITOR, ScreenRect)> {
    let mut list: Vec<(HMONITOR, ScreenRect)> = Vec::new();
    let _ = unsafe {
        EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_monitors_proc),
            LPARAM((&mut list as *mut Vec<(HMONITOR, ScreenRect)>) as isize),
        )
    };
    list.sort_by_key(|(_, r)| (r.x, r.y));
    list
}

unsafe fn monitor_work_area(hwnd: HWND) -> ScreenRect {
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() } {
        let rc = mi.rcWork;
        ScreenRect {
            x: rc.left,
            y: rc.top,
            w: (rc.right - rc.left).max(1),
            h: (rc.bottom - rc.top).max(1),
        }
    } else {
        ScreenRect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1040,
        }
    }
}

unsafe fn push_undo_state(hwnd: HWND, rect: ScreenRect, was_maximized: bool) {
    if let Ok(mut hist) = wm_undo_history().lock() {
        let stack = hist.entry(hwnd.0 as isize).or_default();
        if let Some(last) = stack.last()
            && last.was_maximized == was_maximized
            && rects_nearly_equal(last.rect, rect, 4)
        {
            return;
        }
        stack.push(SavedWindowState {
            rect,
            was_maximized,
        });
        if stack.len() > 24 {
            stack.remove(0);
        }
    }
}

unsafe fn apply_window_rect(hwnd: HWND, target: ScreenRect) -> Result<(), WindowManageError> {
    if unsafe { IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() } {
        let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
    }
    let (_, (il, it, ir, ib)) =
        unsafe { get_visible_rect_and_insets(hwnd) }.unwrap_or((target, (0, 0, 0, 0)));
    let raw_x = target.x - il;
    let raw_y = target.y - it;
    let raw_w = (target.w + il + ir).max(120);
    let raw_h = (target.h + it + ib).max(80);
    unsafe {
        SetWindowPos(
            hwnd,
            HWND::default(),
            raw_x,
            raw_y,
            raw_w,
            raw_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    .map_err(|_| WindowManageError::NotResizable)?;
    Ok(())
}

unsafe fn is_window_resizable(hwnd: HWND) -> bool {
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    (style & WS_THICKFRAME.0) != 0
}

/// Checks `WS_THICKFRAME` and the window's `WM_GETMINMAXINFO` track limits so windows that cannot
/// fit the requested size (e.g. Electron apps with minHeight > quarter height) reject cleanly
/// BEFORE un-maximizing or moving them.
unsafe fn check_can_resize_to(hwnd: HWND, target: ScreenRect) -> Result<(), WindowManageError> {
    if !unsafe { is_window_resizable(hwnd) } {
        return Err(WindowManageError::NotResizable);
    }
    let (_, (il, it, ir, ib)) =
        unsafe { get_visible_rect_and_insets(hwnd) }.unwrap_or((target, (0, 0, 0, 0)));
    let raw_w = (target.w + il + ir).max(120);
    let raw_h = (target.h + it + ib).max(80);
    let mut mmi = MINMAXINFO::default();
    let mut res = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETMINMAXINFO,
            WPARAM(0),
            LPARAM((&mut mmi as *mut MINMAXINFO) as isize),
            SMTO_ABORTIFHUNG,
            120,
            Some(&mut res),
        )
    };
    if ok.0 != 0 {
        let min_w = mmi.ptMinTrackSize.x;
        let min_h = mmi.ptMinTrackSize.y;
        let max_w = mmi.ptMaxTrackSize.x;
        let max_h = mmi.ptMaxTrackSize.y;
        if (min_w > 0 && raw_w + 2 < min_w) || (min_h > 0 && raw_h + 2 < min_h) {
            return Err(WindowManageError::NotResizable);
        }
        if (max_w > 0 && max_w < 100_000 && raw_w > max_w + 2)
            || (max_h > 0 && max_h < 100_000 && raw_h > max_h + 2)
        {
            return Err(WindowManageError::NotResizable);
        }
    }
    Ok(())
}

pub fn active_display_work_size() -> (i32, i32) {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            (
                (mi.rcWork.right - mi.rcWork.left).max(1),
                (mi.rcWork.bottom - mi.rcWork.top).max(1),
            )
        } else {
            (1920, 1040)
        }
    }
}

/// Executes a built-in Window Management command on the active/previous window.
pub fn execute_window_command(
    cmd: WindowCommandId,
    cfg: &WindowMgmtConfig,
    use_previous_window: bool,
) -> Result<Option<String>, WindowManageError> {
    unsafe {
        let hwnd = resolve_target_hwnd(use_previous_window)?;

        match cmd {
            WindowCommandId::Minimize => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
                return Ok(None);
            }
            WindowCommandId::MinimizeOnThisDisplay => {
                let target_mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut hwnds: Vec<HWND> = Vec::new();
                unsafe extern "system" fn collect_on_mon(h: HWND, lparam: LPARAM) -> BOOL {
                    let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
                    if unsafe { is_manageable_window(h) && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() } {
                        let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
                        if (ex & WS_EX_TOOLWINDOW.0) == 0 {
                            out.push(h);
                        }
                    }
                    BOOL(1)
                }
                let _ = EnumWindows(
                    Some(collect_on_mon),
                    LPARAM((&mut hwnds as *mut Vec<HWND>) as isize),
                );
                for h in hwnds {
                    if MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) == target_mon {
                        let _ = ShowWindow(h, SW_MINIMIZE);
                    }
                }
                return Ok(Some("Minimized windows on display".into()));
            }
            WindowCommandId::ToggleAlwaysOnTop => {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                let is_top = (ex & WS_EX_TOPMOST.0) != 0;
                let z = if is_top { HWND_NOTOPMOST } else { HWND_TOPMOST };
                SetWindowPos(hwnd, z, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
                    .map_err(|_| WindowManageError::NotResizable)?;
                let _ = SetForegroundWindow(hwnd);
                return Ok(Some(if is_top {
                    "Unpinned window".into()
                } else {
                    "Pinned window on top".into()
                }));
            }
            WindowCommandId::Restore => {
                let saved = wm_undo_history()
                    .lock()
                    .ok()
                    .and_then(|mut m| m.get_mut(&(hwnd.0 as isize)).and_then(Vec::pop))
                    .ok_or(WindowManageError::NoPreviousState)?;
                if saved.was_maximized {
                    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                } else {
                    apply_window_rect(hwnd, saved.rect)?;
                }
                let _ = SetForegroundWindow(hwnd);
                return Ok(None);
            }
            WindowCommandId::FocusNextAppWindow | WindowCommandId::FocusPreviousAppWindow => {
                let mut target_pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut target_pid));
                let mut ctx = (target_pid, Vec::<HWND>::new());
                unsafe extern "system" fn collect_same_pid(h: HWND, lparam: LPARAM) -> BOOL {
                    let (want_pid, out) = unsafe { &mut *(lparam.0 as *mut (u32, Vec<HWND>)) };
                    if unsafe { IsWindowVisible(h).as_bool() } {
                        let mut p = 0u32;
                        unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
                        if p == *want_pid {
                            let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
                            if (ex & WS_EX_TOOLWINDOW.0) == 0 {
                                out.push(h);
                            }
                        }
                    }
                    BOOL(1)
                }
                let _ = EnumWindows(
                    Some(collect_same_pid),
                    LPARAM((&mut ctx as *mut (u32, Vec<HWND>)) as isize),
                );
                let wins = ctx.1;
                if wins.len() <= 1 {
                    return Ok(Some("No other window for this app".into()));
                }
                let cur_idx = wins.iter().position(|&h| h == hwnd).unwrap_or(0);
                let next_idx = if cmd == WindowCommandId::FocusNextAppWindow {
                    (cur_idx + 1) % wins.len()
                } else {
                    (cur_idx + wins.len() - 1) % wins.len()
                };
                let next_h = wins[next_idx];
                if IsIconic(next_h).as_bool() {
                    let _ = ShowWindow(next_h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(next_h);
                return Ok(None);
            }
            WindowCommandId::MoveToNextDisplay | WindowCommandId::MoveToPreviousDisplay => {
                let monitors = enumerate_monitors_sorted();
                if monitors.len() <= 1 {
                    return Err(WindowManageError::SingleDisplay);
                }
                let cur_mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let cur_idx = monitors
                    .iter()
                    .position(|(m, _)| *m == cur_mon)
                    .unwrap_or(0);
                let dst_idx = if cmd == WindowCommandId::MoveToNextDisplay {
                    (cur_idx + 1) % monitors.len()
                } else {
                    (cur_idx + monitors.len() - 1) % monitors.len()
                };
                let (cur_rect, _) =
                    get_visible_rect_and_insets(hwnd).ok_or(WindowManageError::NoFocusedWindow)?;
                let was_max = IsZoomed(hwnd).as_bool();
                push_undo_state(hwnd, cur_rect, was_max);
                let dst_rect = compute_proportional_display_rect(
                    monitors[cur_idx].1,
                    monitors[dst_idx].1,
                    cur_rect,
                );
                apply_window_rect(hwnd, dst_rect)?;
                if was_max {
                    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                }
                let _ = SetForegroundWindow(hwnd);
                return Ok(None);
            }
            _ => {}
        }

        if cmd.requires_resizable() && !is_window_resizable(hwnd) {
            return Err(WindowManageError::NotResizable);
        }

        let (cur_rect, _) =
            get_visible_rect_and_insets(hwnd).ok_or(WindowManageError::NoFocusedWindow)?;
        let was_max = IsZoomed(hwnd).as_bool();
        let mut work = monitor_work_area(hwnd);

        // Cycle Displays when half command already matches current half
        let cycle_step = if cfg.cycling == WindowCycling::CycleDisplays && cmd.is_half_command() {
            let candidate = compute_target_rect(work, cur_rect, cmd, cfg, 0);
            if let Some(c) = candidate
                && rects_nearly_equal(cur_rect, c, 12)
            {
                let monitors = enumerate_monitors_sorted();
                if monitors.len() > 1 {
                    let cur_mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let cur_idx = monitors
                        .iter()
                        .position(|(m, _)| *m == cur_mon)
                        .unwrap_or(0);
                    work = monitors[(cur_idx + 1) % monitors.len()].1;
                }
            }
            0
        } else {
            next_cycle_step(hwnd.0 as u64, cmd, cfg.cycling)
        };

        let target = compute_target_rect(work, cur_rect, cmd, cfg, cycle_step)
            .ok_or(WindowManageError::NoFocusedWindow)?;
        if cmd.requires_resizable() && cmd != WindowCommandId::Maximize {
            check_can_resize_to(hwnd, target)?;
        }
        push_undo_state(hwnd, cur_rect, was_max);

        if cmd == WindowCommandId::Maximize
            && cfg.screen_gap.pixels() == 0
            && cfg.window_gap.pixels() == 0
        {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        } else {
            apply_window_rect(hwnd, target)?;
        }
        let _ = SetForegroundWindow(hwnd);
        Ok(None)
    }
}

/// Executes a user-defined Custom Window Command on the active/previous window.
pub fn execute_custom_window_command(
    custom: &CustomWindowCommand,
    cfg: &WindowMgmtConfig,
    use_previous_window: bool,
) -> Result<Option<String>, WindowManageError> {
    unsafe {
        let hwnd = resolve_target_hwnd(use_previous_window)?;
        let resizes = custom.width_pct.is_some() || custom.height_pct.is_some();
        if resizes && !is_window_resizable(hwnd) {
            return Err(WindowManageError::NotResizable);
        }
        let (cur_rect, _) =
            get_visible_rect_and_insets(hwnd).ok_or(WindowManageError::NoFocusedWindow)?;
        let was_max = IsZoomed(hwnd).as_bool();
        let work = monitor_work_area(hwnd);
        let target = compute_custom_rect(
            work,
            cur_rect,
            custom.width_pct,
            custom.height_pct,
            custom.offset_x,
            custom.offset_y,
            custom.anchor,
            custom.use_preferred_gaps,
            cfg,
        );
        if resizes {
            check_can_resize_to(hwnd, target)?;
        }
        push_undo_state(hwnd, cur_rect, was_max);
        apply_window_rect(hwnd, target)?;
        let _ = SetForegroundWindow(hwnd);
        Ok(None)
    }
}

/// Captures all visible normal windows on the active display as a reusable `WindowLayout`.
pub fn capture_active_display_layout(name: String) -> Result<WindowLayout, WindowManageError> {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let active_mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(active_mon, &mut mi).as_bool() {
            ScreenRect {
                x: mi.rcWork.left,
                y: mi.rcWork.top,
                w: (mi.rcWork.right - mi.rcWork.left).max(1),
                h: (mi.rcWork.bottom - mi.rcWork.top).max(1),
            }
        } else {
            ScreenRect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1040,
            }
        };

        let mut hwnds: Vec<HWND> = Vec::new();
        unsafe extern "system" fn collect_layout_wins(h: HWND, lparam: LPARAM) -> BOOL {
            let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
            if unsafe {
                is_manageable_window(h)
                    && IsWindowVisible(h).as_bool()
                    && !IsIconic(h).as_bool()
                    && is_window_resizable(h)
            } {
                let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
                if (ex & WS_EX_TOOLWINDOW.0) == 0 {
                    out.push(h);
                }
            }
            BOOL(1)
        }
        let _ = EnumWindows(
            Some(collect_layout_wins),
            LPARAM((&mut hwnds as *mut Vec<HWND>) as isize),
        );

        let mut entries = Vec::new();
        for h in hwnds {
            if MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) != active_mon {
                continue;
            }
            let Some((app_name, exe_path)) = process_name_for_hwnd(h) else {
                continue;
            };
            let Some((r, _)) = get_visible_rect_and_insets(h) else {
                continue;
            };
            if r.w < 120 || r.h < 100 {
                continue;
            }
            let wp = ((r.w as f32 / work.w as f32) * 100.0).clamp(10.0, 100.0).round();
            let hp = ((r.h as f32 / work.h as f32) * 100.0).clamp(10.0, 100.0).round();
            let ox = (r.x - work.x).clamp(0, work.w);
            let oy = (r.y - work.y).clamp(0, work.h);
            let exe = exe_path.unwrap_or_default();
            entries.push(WindowLayoutEntry {
                app_name,
                launch_target: exe.clone(),
                exe_hint: exe,
                width_pct: Some(wp),
                height_pct: Some(hp),
                offset_x: ox,
                offset_y: oy,
                anchor: WindowAnchor::TopLeft,
            });
            if entries.len() >= 8 {
                break;
            }
        }
        if entries.is_empty() {
            return Err(WindowManageError::NoFocusedWindow);
        }
        let id = format!(
            "layout_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        Ok(WindowLayout {
            id,
            name,
            use_preferred_gaps: false,
            entries,
        })
    }
}

/// Applies a saved multi-app `WindowLayout` (finds running windows or launches apps, then snaps them).
pub fn execute_window_layout(
    layout: &WindowLayout,
    cfg: &WindowMgmtConfig,
) -> Result<String, WindowManageError> {
    if layout.entries.is_empty() {
        return Err(WindowManageError::Unsupported("Layout has no applications".into()));
    }
    let work = {
        let (w, h) = active_display_work_size();
        unsafe {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                ScreenRect {
                    x: mi.rcWork.left,
                    y: mi.rcWork.top,
                    w: (mi.rcWork.right - mi.rcWork.left).max(1),
                    h: (mi.rcWork.bottom - mi.rcWork.top).max(1),
                }
            } else {
                ScreenRect { x: 0, y: 0, w, h }
            }
        }
    };

    let find_app_hwnd = |entry: &WindowLayoutEntry, used: &[isize]| -> Option<HWND> {
        let mut all: Vec<HWND> = Vec::new();
        unsafe extern "system" fn collect_all(h: HWND, lparam: LPARAM) -> BOOL {
            let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
            if unsafe { is_manageable_window(h) && IsWindowVisible(h).as_bool() } {
                let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
                if (ex & WS_EX_TOOLWINDOW.0) == 0 {
                    out.push(h);
                }
            }
            BOOL(1)
        }
        unsafe {
            let _ = EnumWindows(
                Some(collect_all),
                LPARAM((&mut all as *mut Vec<HWND>) as isize),
            );
        }
        let hint_file = Path::new(&entry.exe_hint)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let name_low = entry.app_name.to_ascii_lowercase();
        for h in all {
            if used.contains(&(h.0 as isize)) {
                continue;
            }
            if let Some((pname, pexe)) = unsafe { process_name_for_hwnd(h) } {
                let exe_match = !hint_file.is_empty()
                    && pexe.as_deref().is_some_and(|p| {
                        Path::new(p)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .is_some_and(|f| f.eq_ignore_ascii_case(&hint_file))
                    });
                let name_match = pname.eq_ignore_ascii_case(&name_low)
                    || pname.to_ascii_lowercase().contains(&name_low);
                if exe_match || name_match {
                    return Some(h);
                }
            }
        }
        None
    };

    let mut used = Vec::new();
    let mut positioned = 0usize;
    for entry in &layout.entries {
        let mut hwnd = find_app_hwnd(entry, &used);
        if hwnd.is_none() && !entry.launch_target.is_empty() {
            open_path_or_app(&entry.launch_target);
            for _ in 0..16 {
                std::thread::sleep(std::time::Duration::from_millis(120));
                hwnd = find_app_hwnd(entry, &used);
                if hwnd.is_some() {
                    break;
                }
            }
        }
        if let Some(h) = hwnd {
            used.push(h.0 as isize);
            let cur = unsafe { get_visible_rect_and_insets(h) }
                .map(|(r, _)| r)
                .unwrap_or(ScreenRect {
                    x: work.x,
                    y: work.y,
                    w: work.w / 2,
                    h: work.h,
                });
            let target = compute_custom_rect(
                work,
                cur,
                entry.width_pct,
                entry.height_pct,
                entry.offset_x,
                entry.offset_y,
                entry.anchor,
                layout.use_preferred_gaps,
                cfg,
            );
            unsafe {
                let was_max = IsZoomed(h).as_bool();
                push_undo_state(h, cur, was_max);
                if apply_window_rect(h, target).is_ok() {
                    let _ = SetForegroundWindow(h);
                    positioned += 1;
                }
            }
        }
    }

    if positioned == 0 {
        Err(WindowManageError::NoFocusedWindow)
    } else {
        Ok(format!("Applied layout \"{}\"", layout.name))
    }
}
