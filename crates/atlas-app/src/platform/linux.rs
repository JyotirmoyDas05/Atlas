//! Linux (Wayland / Hyprland / Sway / Niri / KDE / GNOME / X11) native host platform layer.
//! Mirrors `win32.rs` public APIs for window ergonomics, multi-WM placement & focus,
//! direct Hyprland socket IPC & live compositor keybinds, Unix socket single-instance IPC,
//! Wayland/X11 clipboard, terminal-aware paste, XDG desktop/file actions, Trash, OCR, and dialogs.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rust_glass::winit::dpi::PhysicalPosition;
use rust_glass::winit::window::{Theme, Window, WindowLevel};
use serde_json::Value;

use super::SystemActionKind;

static HOTKEY_CALLBACK: OnceLock<Arc<dyn Fn() + Send + Sync>> = OnceLock::new();
static HOTKEY_SPEC: OnceLock<Mutex<String>> = OnceLock::new();
static HOTKEY_RECORDING: AtomicBool = AtomicBool::new(false);
static COMMAND_HOTKEYS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
static PENDING_HOTKEY_TARGET: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static MAIN_WINDOW_TOPMOST: AtomicBool = AtomicBool::new(true);

static PREV_FOREGROUND_ADDR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static PREV_FOREGROUND_APP: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static PREV_FOREGROUND_CLASS: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static PREV_FOREGROUND_EXE: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static ATLAS_MAIN_ADDR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static REGISTERED_LAUNCHER_BIND: OnceLock<Mutex<Option<(String, String)>>> = OnceLock::new();
static REGISTERED_CMD_BINDS: OnceLock<Mutex<Vec<(String, String)>>> = OnceLock::new();

fn hotkey_spec_slot() -> &'static Mutex<String> {
    HOTKEY_SPEC.get_or_init(|| Mutex::new("Alt+Space".into()))
}

fn command_hotkeys_slot() -> &'static Mutex<HashMap<String, String>> {
    COMMAND_HOTKEYS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn pending_hotkey_slot() -> &'static Mutex<Option<String>> {
    PENDING_HOTKEY_TARGET.get_or_init(|| Mutex::new(None))
}

fn prev_addr_slot() -> &'static Mutex<Option<String>> {
    PREV_FOREGROUND_ADDR.get_or_init(|| Mutex::new(None))
}

fn prev_app_slot() -> &'static Mutex<Option<String>> {
    PREV_FOREGROUND_APP.get_or_init(|| Mutex::new(None))
}

fn prev_class_slot() -> &'static Mutex<Option<String>> {
    PREV_FOREGROUND_CLASS.get_or_init(|| Mutex::new(None))
}

fn prev_exe_slot() -> &'static Mutex<Option<String>> {
    PREV_FOREGROUND_EXE.get_or_init(|| Mutex::new(None))
}

fn registered_launcher_bind_slot() -> &'static Mutex<Option<(String, String)>> {
    REGISTERED_LAUNCHER_BIND.get_or_init(|| Mutex::new(None))
}

fn registered_cmd_binds_slot() -> &'static Mutex<Vec<(String, String)>> {
    REGISTERED_CMD_BINDS.get_or_init(|| Mutex::new(Vec::new()))
}

fn atlas_main_addr_slot() -> &'static Mutex<Option<String>> {
    ATLAS_MAIN_ADDR.get_or_init(|| Mutex::new(None))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinuxWm {
    Hyprland,
    Sway,
    Niri,
    I3,
    Kde,
    X11,
    GenericWayland,
}

fn detect_wm() -> LinuxWm {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        return LinuxWm::Hyprland;
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        return LinuxWm::Sway;
    }
    if std::env::var_os("NIRI_SOCKET").is_some() {
        return LinuxWm::Niri;
    }
    if std::env::var_os("I3SOCK").is_some() {
        return LinuxWm::I3;
    }
    if let Ok(desktop) = std::env::var("XDG_CURRENT_DESKTOP")
        && desktop.to_ascii_lowercase().contains("kde")
        && command_exists("kdotool")
    {
        return LinuxWm::Kde;
    }
    if is_wayland() {
        return LinuxWm::GenericWayland;
    }
    LinuxWm::X11
}

fn is_hyprland() -> bool {
    detect_wm() == LinuxWm::Hyprland
}

fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Sends a raw command directly over Hyprland's `.socket.sock` (sub-millisecond, no subprocess),
/// falling back to `hyprctl` only if the socket is unavailable.
fn hypr_ipc(cmd: &str) -> Option<String> {
    let his = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    if his.is_empty() {
        return None;
    }
    let runtime = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/tmp".into());
    let sock_path = PathBuf::from(runtime)
        .join("hypr")
        .join(&his)
        .join(".socket.sock");

    if let Ok(mut stream) = UnixStream::connect(&sock_path) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
        if stream.write_all(cmd.as_bytes()).is_ok() {
            let mut buf = Vec::with_capacity(4096);
            if stream.read_to_end(&mut buf).is_ok() {
                return String::from_utf8(buf).ok();
            }
        }
    }
    None
}

fn hypr_query(cmd: &str, fallback_args: &[&str]) -> Option<String> {
    hypr_ipc(cmd).or_else(|| run_stdout("hyprctl", fallback_args))
}

fn hypr_dispatch_lua_or_legacy(lua_expr: &str, legacy_dispatcher: &str, legacy_arg: &str) -> bool {
    let lua_cmd = format!("eval {lua_expr}");
    if hypr_reply_ok(hypr_query(&lua_cmd, &["eval", lua_expr])) {
        return true;
    }
    let legacy_cmd = format!("dispatch {legacy_dispatcher} {legacy_arg}");
    hypr_reply_ok(hypr_query(
        &legacy_cmd,
        &["dispatch", legacy_dispatcher, legacy_arg],
    ))
}

fn hypr_focus_window(addr: &str) -> bool {
    let target = format!("address:{addr}");
    hypr_dispatch_lua_or_legacy(
        &format!("hl.dispatch(hl.dsp.focus({{ window = {} }}))", lua_quote(&target)),
        "focuswindow",
        &target,
    )
}

fn hypr_pin_window(addr: &str) -> bool {
    let target = format!("address:{addr}");
    hypr_dispatch_lua_or_legacy(
        &format!("hl.dispatch(hl.dsp.window.pin({{ window = {} }}))", lua_quote(&target)),
        "pin",
        &target,
    )
}

fn hypr_float_window(addr: &str) -> bool {
    let target = format!("address:{addr}");
    hypr_dispatch_lua_or_legacy(
        &format!(
            "hl.dispatch(hl.dsp.window.float({{ window = {}, set = true }}))",
            lua_quote(&target)
        ),
        "togglefloating",
        &target,
    )
}

fn hypr_move_window_to_workspace_silent(addr: &str, workspace: &str) -> bool {
    let target = format!("address:{addr}");
    let legacy_arg = format!("{workspace},{target}");
    hypr_dispatch_lua_or_legacy(
        &format!(
            "hl.dispatch(hl.dsp.window.move({{ workspace = {}, silent = true, window = {} }}))",
            lua_quote(workspace),
            lua_quote(&target)
        ),
        "movetoworkspacesilent",
        &legacy_arg,
    )
}

fn hypr_move_window_pixel(addr: &str, x: i32, y: i32) -> bool {
    let target = format!("address:{addr}");
    let legacy_arg = format!("exact {x} {y},{target}");
    hypr_dispatch_lua_or_legacy(
        &format!(
            "hl.dispatch(hl.dsp.window.move({{ x = {x}, y = {y}, exact = true, window = {} }}))",
            lua_quote(&target)
        ),
        "movewindowpixel",
        &legacy_arg,
    )
}

fn hypr_send_shortcut(addr: &str, mods: &str, key: &str) -> bool {
    let target = format!("address:{addr}");
    let legacy_arg = format!("{mods}, {key}, {target}");
    hypr_dispatch_lua_or_legacy(
        &format!(
            "hl.dispatch(hl.dsp.send_shortcut({{ mods = {}, key = {}, window = {} }}))",
            lua_quote(mods),
            lua_quote(key),
            lua_quote(&target)
        ),
        "sendshortcut",
        &legacy_arg,
    )
}

fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn command_exists(name: &str) -> bool {
    if name.contains('/') {
        return Path::new(name).is_file();
    }
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join(name).is_file())
}

fn spawn_detached(cmd: &mut Command) -> bool {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

fn run_stdout(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn xdg_config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".config")))
}

fn xdg_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".local/share")))
}

/// Returns the Unix domain socket path used for single-instance toggle & command IPC.
pub fn ipc_socket_path() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir).join("atlas.sock");
    }
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "unknown".into());
    PathBuf::from(format!("/tmp/atlas-{user}.sock"))
}

/// Acquires an exclusive non-blocking file lock (`atlas.lock`) so simultaneous hotkey launches
/// can never race and spawn multiple Atlas windows.
pub fn acquire_instance_lock() -> Option<fs::File> {
    let lock_path = ipc_socket_path().with_extension("lock");
    if let Some(parent) = lock_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .ok()?;
    file.try_lock().ok()?;
    Some(file)
}

/// Sends a single-line IPC command (e.g. `"toggle"` or `"cmd:ClipboardHistory"`) to a running Atlas instance.
/// Returns `true` if delivered successfully.
pub fn send_ipc_command(cmd: &str) -> bool {
    let path = ipc_socket_path();
    let Ok(mut stream) = UnixStream::connect(&path) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
    let payload = if cmd.ends_with('\n') {
        cmd.to_string()
    } else {
        format!("{cmd}\n")
    };
    stream.write_all(payload.as_bytes()).is_ok() && stream.flush().is_ok()
}

/// Temporarily pauses global hotkey interception while the Settings Hotkey Recorder popover is open.
/// On Hyprland/Sway/i3, temporarily unbinds Atlas-owned compositor keybinds so recorded chords reach Atlas.
pub fn set_hotkey_recording(recording: bool) {
    let prev = HOTKEY_RECORDING.swap(recording, Ordering::AcqRel);
    if prev == recording {
        return;
    }
    if recording {
        unbind_compositor_launcher_hotkey();
        unbind_compositor_command_hotkeys();
    } else {
        let main_spec = hotkey_spec_slot().lock().ok().map(|g| g.clone());
        if let Some(spec) = main_spec {
            apply_compositor_launcher_hotkey(&spec);
        }
        let cmd_map = command_hotkeys_slot().lock().ok().map(|g| g.clone());
        if let Some(map) = cmd_map {
            apply_compositor_command_hotkeys(&map);
        }
    }
}

pub fn take_pending_hotkey_target() -> Option<String> {
    pending_hotkey_slot().lock().ok().and_then(|mut g| g.take())
}

pub fn previous_foreground_app_name() -> Option<String> {
    prev_app_slot().lock().ok().and_then(|g| g.clone())
}

/// Configures transparent/frameless window properties and native Wayland compositor blur
/// (`ext-background-effect-v1` on GNOME 51+ / Mutter, KDE Plasma 6.7+, Niri; falling back
/// to `org_kde_kwin_blur` on older KWin). Disables blur when `opaque` is true.
pub fn apply_window_chrome(window: &Window, dark: bool, squircle: bool, opaque: bool) {
    window.set_decorations(false);
    window.set_transparent(true);
    window.set_theme(Some(if dark { Theme::Dark } else { Theme::Light }));
    window.set_window_level(WindowLevel::AlwaysOnTop);
    MAIN_WINDOW_TOPMOST.store(true, Ordering::Release);

    let corner = if squircle {
        super::linux_blur::BlurCorner::Squircle(crate::theme::WINDOW_RADIUS as i32)
    } else {
        super::linux_blur::BlurCorner::Circular(crate::theme::LINUX_ROUNDED_RADIUS as i32)
    };
    super::linux_blur::apply_window_blur(window, !opaque, corner, true);
}

fn hyprland_active_workspace_id() -> Option<i64> {
    // Prefer the active workspace on the monitor under the cursor.
    if let Some(raw) = hypr_query("j/monitors", &["monitors", "-j"])
        && let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw)
    {
        let cursor = hyprland_cursor_pos();
        if let Some((cx, cy)) = cursor {
            for m in &arr {
                let x = m.get("x").and_then(Value::as_f64).unwrap_or(0.0);
                let y = m.get("y").and_then(Value::as_f64).unwrap_or(0.0);
                let pw = m.get("width").and_then(Value::as_f64).unwrap_or(0.0);
                let ph = m.get("height").and_then(Value::as_f64).unwrap_or(0.0);
                let scale = m.get("scale").and_then(Value::as_f64).unwrap_or(1.0).max(0.1);
                let transform = m.get("transform").and_then(Value::as_i64).unwrap_or(0);
                let (lw, lh) = if transform.rem_euclid(2) == 1 {
                    (ph / scale, pw / scale)
                } else {
                    (pw / scale, ph / scale)
                };
                if cx >= x
                    && cx < x + lw
                    && cy >= y
                    && cy < y + lh
                    && let Some(id) = m
                        .get("activeWorkspace")
                        .and_then(|w| w.get("id"))
                        .and_then(Value::as_i64)
                {
                    return Some(id);
                }
            }
        }
        if let Some(id) = arr
            .iter()
            .find(|m| m.get("focused").and_then(Value::as_bool) == Some(true))
            .and_then(|m| m.get("activeWorkspace"))
            .and_then(|w| w.get("id"))
            .and_then(Value::as_i64)
        {
            return Some(id);
        }
    }
    let raw = hypr_query("j/activeworkspace", &["activeworkspace", "-j"])?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    v.get("id")?.as_i64()
}

/// Hides the Atlas window on Wayland/Linux compositors where `winit::Window::set_visible(false)` is a no-op.
pub fn hide_window(window: &Window) {
    match detect_wm() {
        LinuxWm::Hyprland => {
            let title = window.title();
            let found = find_own_hypr_window(&title).or_else(|| {
                atlas_main_addr_slot()
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .map(|a| (a, true, false))
            });
            if let Some((addr, _floating, pinned)) = found {
                if title == "Atlas"
                    && let Ok(mut slot) = atlas_main_addr_slot().lock()
                {
                    *slot = Some(addr.clone());
                }
                if pinned {
                    let _ = hypr_pin_window(&addr);
                }
                let _ = hypr_move_window_to_workspace_silent(&addr, "special:atlas_hidden");
            }
            // Return keyboard focus to the previously active window if known.
            if let Some(prev) = prev_addr_slot().lock().ok().and_then(|g| g.clone()) {
                let _ = hypr_focus_window(&prev);
            }
        }
        LinuxWm::Sway => {
            let pid = std::process::id();
            let _ = run_stdout("swaymsg", &[&format!("[pid={pid}] move scratchpad")]);
        }
        LinuxWm::I3 => {
            let pid = std::process::id();
            let _ = run_stdout("i3-msg", &[&format!("[pid={pid}] move scratchpad")]);
        }
        LinuxWm::Kde | LinuxWm::Niri | LinuxWm::GenericWayland => {
            window.set_minimized(true);
        }
        LinuxWm::X11 => {}
    }
}

/// Brings Atlas back onto the active workspace after `hide_window` on Wayland compositors.
pub fn show_window(window: &Window) {
    match detect_wm() {
        LinuxWm::Hyprland => {
            // Capture the currently focused external window BEFORE bringing Atlas back.
            if let Some(active) = query_active_window() {
                record_previous_window_if_external(&active);
            }
            let title = window.title();
            let found = find_own_hypr_window(&title).or_else(|| {
                atlas_main_addr_slot()
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .map(|a| (a, true, false))
            });
            if let Some((addr, floating, _pinned)) = found {
                if title == "Atlas"
                    && let Ok(mut slot) = atlas_main_addr_slot().lock()
                {
                    *slot = Some(addr.clone());
                }
                let ws_str = hyprland_active_workspace_id()
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "e+0".to_string());
                let _ = hypr_move_window_to_workspace_silent(&addr, &ws_str);
                if !floating {
                    let _ = hypr_float_window(&addr);
                }
            }
        }
        LinuxWm::Sway => {
            let pid = std::process::id();
            let _ = run_stdout("swaymsg", &[&format!("[pid={pid}] scratchpad show")]);
        }
        LinuxWm::I3 => {
            let pid = std::process::id();
            let _ = run_stdout("i3-msg", &[&format!("[pid={pid}] scratchpad show")]);
        }
        LinuxWm::Kde | LinuxWm::Niri | LinuxWm::GenericWayland => {
            window.set_minimized(false);
        }
        LinuxWm::X11 => {}
    }
}

#[derive(Clone, Copy)]
struct WorkArea {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

fn hyprland_cursor_pos() -> Option<(f64, f64)> {
    let text = hypr_query("cursorpos", &["cursorpos"])?;
    let mut parts = text.trim().split(',');
    let x = parts.next()?.trim().parse::<f64>().ok()?;
    let y = parts.next()?.trim().parse::<f64>().ok()?;
    Some((x, y))
}

fn hyprland_cursor_monitor_workarea() -> Option<WorkArea> {
    let raw = hypr_query("j/monitors", &["monitors", "-j"])?;
    let monitors: Value = serde_json::from_str(&raw).ok()?;
    let arr = monitors.as_array()?;
    if arr.is_empty() {
        return None;
    }
    let cursor = hyprland_cursor_pos();

    struct ParsedMonitor {
        work: WorkArea,
        bounds: (f64, f64, f64, f64),
        focused: bool,
    }

    let parse_mon = |m: &Value| -> Option<ParsedMonitor> {
        let x = m.get("x")?.as_f64()?;
        let y = m.get("y")?.as_f64()?;
        let pw = m.get("width")?.as_f64()?;
        let ph = m.get("height")?.as_f64()?;
        let scale = m.get("scale").and_then(Value::as_f64).unwrap_or(1.0).max(0.1);
        let transform = m.get("transform").and_then(Value::as_i64).unwrap_or(0);
        let (lw, lh) = if transform.rem_euclid(2) == 1 {
            (ph / scale, pw / scale)
        } else {
            (pw / scale, ph / scale)
        };
        let res = m.get("reserved").and_then(Value::as_array);
        let r_left = res.and_then(|a| a.first()).and_then(Value::as_f64).unwrap_or(0.0);
        let r_top = res.and_then(|a| a.get(1)).and_then(Value::as_f64).unwrap_or(0.0);
        let r_right = res.and_then(|a| a.get(2)).and_then(Value::as_f64).unwrap_or(0.0);
        let r_bottom = res.and_then(|a| a.get(3)).and_then(Value::as_f64).unwrap_or(0.0);
        let focused = m.get("focused").and_then(Value::as_bool).unwrap_or(false);
        let work = WorkArea {
            x: (x + r_left).round() as i32,
            y: (y + r_top).round() as i32,
            w: (lw - r_left - r_right).max(1.0).round() as i32,
            h: (lh - r_top - r_bottom).max(1.0).round() as i32,
        };
        Some(ParsedMonitor {
            work,
            bounds: (x, y, x + lw, y + lh),
            focused,
        })
    };

    let parsed: Vec<_> = arr.iter().filter_map(parse_mon).collect();
    if let Some((cx, cy)) = cursor
        && let Some(m) = parsed
            .iter()
            .find(|m| cx >= m.bounds.0 && cx < m.bounds.2 && cy >= m.bounds.1 && cy < m.bounds.3)
    {
        return Some(m.work);
    }
    if let Some(m) = parsed.iter().find(|m| m.focused) {
        return Some(m.work);
    }
    parsed.first().map(|m| m.work)
}

fn winit_monitor_workarea(window: &Window) -> Option<WorkArea> {
    let mon = window.current_monitor().or_else(|| window.primary_monitor())?;
    let scale = mon.scale_factor().max(0.1);
    let pos = mon.position();
    let size = mon.size();
    Some(WorkArea {
        x: (pos.x as f64 / scale).round() as i32,
        y: (pos.y as f64 / scale).round() as i32,
        w: (size.width as f64 / scale).round() as i32,
        h: (size.height as f64 / scale).round() as i32,
    })
}

fn find_own_hypr_window(title: &str) -> Option<(String, bool, bool)> {
    let raw = hypr_query("j/clients", &["clients", "-j"])?;
    let clients: Value = serde_json::from_str(&raw).ok()?;
    let arr = clients.as_array()?;
    let my_pid = std::process::id() as u64;
    let found = arr.iter().find(|c| {
        c.get("pid").and_then(Value::as_u64) == Some(my_pid)
            && c.get("title").and_then(Value::as_str) == Some(title)
    })?;
    let addr = found.get("address")?.as_str()?.to_string();
    let floating = found.get("floating").and_then(Value::as_bool).unwrap_or(false);
    let pinned = found.get("pinned").and_then(Value::as_bool).unwrap_or(false);
    Some((addr, floating, pinned))
}

fn move_hypr_window(title: &str, x: i32, y: i32) {
    if let Some((addr, floating, _)) = find_own_hypr_window(title) {
        if title == "Atlas"
            && let Ok(mut slot) = atlas_main_addr_slot().lock()
        {
            *slot = Some(addr.clone());
        }
        if floating {
            let _ = hypr_move_window_pixel(&addr, x, y);
        }
    }
}

/// Centers the palette horizontally and ~14% above vertical center on the monitor
/// currently under the mouse cursor, anchored against `anchor_height_logical`.
pub fn position_on_cursor_monitor(window: &Window, anchor_height_logical: f32) {
    let work = if is_hyprland() {
        hyprland_cursor_monitor_workarea().or_else(|| winit_monitor_workarea(window))
    } else {
        winit_monitor_workarea(window)
    };
    let Some(work) = work else {
        return;
    };
    let scale = window.scale_factor().max(0.1);
    let inner = window.inner_size();
    let w = (inner.width as f64 / scale).round() as i32;
    let h = anchor_height_logical.round() as i32;
    if w <= 0 || h <= 0 {
        return;
    }
    let x = (work.x + (work.w - w) / 2).max(work.x);
    let raw_y = work.y + ((work.h - h) as f32 * 0.36) as i32;
    let y = raw_y.clamp(work.y + 8, (work.y + work.h - h - 8).max(work.y));

    if is_hyprland() {
        move_hypr_window(&window.title(), x, y);
    }
    window.set_outer_position(PhysicalPosition::new(
        (x as f64 * scale).round() as i32,
        (y as f64 * scale).round() as i32,
    ));
}

#[derive(Clone, Debug)]
struct ActiveWindow {
    address: String,
    class: String,
    initial_title: String,
    pid: u32,
    exe_path: Option<String>,
}

fn read_proc_exe(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let path = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let raw = path.to_string_lossy();
    let cleaned = raw.strip_suffix(" (deleted)").unwrap_or(&raw);
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}

fn query_hyprland_active_window() -> Option<ActiveWindow> {
    let raw = hypr_query("j/activewindow", &["activewindow", "-j"])?;
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "{}" {
        return None;
    }
    let v: Value = serde_json::from_str(trimmed).ok()?;
    let address = v.get("address")?.as_str()?.to_string();
    if address.is_empty() || address == "0x0" {
        return None;
    }
    let class = v
        .get("class")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| v.get("initialClass").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let initial_title = v
        .get("initialTitle")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| v.get("title").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let pid = v.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32;
    let exe_path = read_proc_exe(pid);
    Some(ActiveWindow {
        address,
        class,
        initial_title,
        pid,
        exe_path,
    })
}

fn query_niri_active_window() -> Option<ActiveWindow> {
    let raw = run_stdout("niri", &["msg", "-j", "focused-window"])?;
    let v: Value = serde_json::from_str(raw.trim()).ok()?;
    let id = v.get("id")?.as_u64()?;
    let class = v
        .get("app_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let initial_title = v
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let pid = v.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32;
    let exe_path = read_proc_exe(pid);
    Some(ActiveWindow {
        address: id.to_string(),
        class,
        initial_title,
        pid,
        exe_path,
    })
}

fn find_focused_sway_node(node: &Value) -> Option<ActiveWindow> {
    if node.get("focused").and_then(Value::as_bool) == Some(true)
        && node.get("pid").and_then(Value::as_u64).is_some()
    {
        let id = node.get("id")?.as_u64()?;
        let class = node
            .get("app_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                node.get("window_properties")
                    .and_then(|wp| wp.get("class"))
                    .and_then(Value::as_str)
            })
            .unwrap_or("")
            .to_string();
        let initial_title = node
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let pid = node.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32;
        let exe_path = read_proc_exe(pid);
        return Some(ActiveWindow {
            address: id.to_string(),
            class,
            initial_title,
            pid,
            exe_path,
        });
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node.get(key).and_then(Value::as_array) {
            for child in children {
                if let Some(found) = find_focused_sway_node(child) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn query_sway_i3_active_window(program: &str) -> Option<ActiveWindow> {
    let raw = run_stdout(program, &["-t", "get_tree"])?;
    let root: Value = serde_json::from_str(&raw).ok()?;
    find_focused_sway_node(&root)
}

fn query_kde_active_window() -> Option<ActiveWindow> {
    let wid = run_stdout("kdotool", &["getactivewindow"])?.trim().to_string();
    if wid.is_empty() {
        return None;
    }
    let class = run_stdout("kdotool", &["getwindowclassname", &wid])
        .unwrap_or_default()
        .trim()
        .to_string();
    let initial_title = run_stdout("kdotool", &["getwindowname", &wid])
        .unwrap_or_default()
        .trim()
        .to_string();
    let pid = run_stdout("kdotool", &["getwindowpid", &wid])
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let exe_path = read_proc_exe(pid);
    Some(ActiveWindow {
        address: wid,
        class,
        initial_title,
        pid,
        exe_path,
    })
}

fn query_x11_active_window() -> Option<ActiveWindow> {
    if !command_exists("xdotool") {
        return None;
    }
    let wid = run_stdout("xdotool", &["getactivewindow"])?.trim().to_string();
    if wid.is_empty() {
        return None;
    }
    let class = run_stdout("xdotool", &["getwindowclassname", &wid])
        .unwrap_or_default()
        .trim()
        .to_string();
    let initial_title = run_stdout("xdotool", &["getwindowname", &wid])
        .unwrap_or_default()
        .trim()
        .to_string();
    let pid = run_stdout("xdotool", &["getwindowpid", &wid])
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let exe_path = read_proc_exe(pid);
    Some(ActiveWindow {
        address: wid,
        class,
        initial_title,
        pid,
        exe_path,
    })
}

fn query_active_window() -> Option<ActiveWindow> {
    match detect_wm() {
        LinuxWm::Hyprland => query_hyprland_active_window(),
        LinuxWm::Niri => query_niri_active_window(),
        LinuxWm::Sway => query_sway_i3_active_window("swaymsg"),
        LinuxWm::I3 => query_sway_i3_active_window("i3-msg"),
        LinuxWm::Kde => query_kde_active_window(),
        LinuxWm::X11 => query_x11_active_window(),
        LinuxWm::GenericWayland => None,
    }
}

fn record_previous_window_if_external(win: &ActiveWindow) {
    if win.pid == std::process::id() {
        return;
    }
    if win.class.eq_ignore_ascii_case("atlas") || win.class.eq_ignore_ascii_case("atlas-pip") {
        return;
    }
    let name = friendly_app_name(&win.class, &win.initial_title, win.exe_path.as_deref());
    if let Ok(mut g) = prev_addr_slot().lock() {
        *g = Some(win.address.clone());
    }
    if let Ok(mut g) = prev_app_slot().lock() {
        *g = Some(name);
    }
    if let Ok(mut g) = prev_class_slot().lock() {
        *g = Some(win.class.clone());
    }
    if let Ok(mut g) = prev_exe_slot().lock() {
        *g = win.exe_path.clone();
    }
}

/// Brings the palette to foreground focus and records the previous non-Atlas window across Linux WMs.
pub fn force_foreground_focus(window: &Window) {
    if let Some(active) = query_active_window() {
        record_previous_window_if_external(&active);
    }
    window.focus_window();
    if is_hyprland() {
        let title = window.title();
        if let Some((addr, _, _)) = find_own_hypr_window(&title) {
            if title == "Atlas"
                && let Ok(mut slot) = atlas_main_addr_slot().lock()
            {
                *slot = Some(addr.clone());
            }
            let _ = hypr_focus_window(&addr);
        }
    }
}

/// Temporarily toggles Atlas's floating pinned/topmost state on Hyprland so native dialogs sit cleanly above it.
pub fn set_main_window_topmost(topmost: bool) {
    MAIN_WINDOW_TOPMOST.store(topmost, Ordering::Release);
    if !is_hyprland() {
        return;
    }
    if let Some((addr, floating, pinned)) = find_own_hypr_window("Atlas") {
        if let Ok(mut slot) = atlas_main_addr_slot().lock() {
            *slot = Some(addr.clone());
        }
        if floating && pinned != topmost {
            let _ = hypr_pin_window(&addr);
        }
    }
}

fn restore_main_window_after_dialog() {
    set_main_window_topmost(true);
    if !is_hyprland() {
        return;
    }
    let addr = atlas_main_addr_slot()
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .or_else(|| find_own_hypr_window("Atlas").map(|(a, _, _)| a));
    if let Some(addr) = addr {
        let _ = hypr_focus_window(&addr);
    }
}

/// Parses a hotkey spec like `"Alt+Space"`, `"Ctrl+Alt+Shift+F7"`, `"Super+Space"`, `"Copilot"`, `"CapsLock"` into `(key, mods)`.
/// Modifier bits match `win32.rs`: bit 0=Alt, bit 1=Ctrl, bit 2=Shift, bit 3=Super/Win.
pub fn parse_hotkey_spec(spec: &str) -> Option<(u32, u32)> {
    let mut mods: u32 = 0;
    let mut key: Option<u32> = None;
    for part in spec.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "alt" | "option" | "lalt" | "ralt" => mods |= 1,
            "ctrl" | "control" | "lctrl" | "rctrl" => mods |= 2,
            "shift" | "lshift" | "rshift" => mods |= 4,
            "super" | "meta" | "win" | "lwin" | "rwin" | "mod4" => mods |= 8,
            "copilot" => {
                mods |= 8 | 4;
                key = Some(0x86); // F23
            }
            "space" => key = Some(0x20),
            "tab" => key = Some(0x09),
            "enter" | "return" | "numenter" | "numpadenter" => key = Some(0x0D),
            "capslock" | "caps" => key = Some(0x14),
            "pause" => key = Some(0x13),
            "pageup" | "pgup" => key = Some(0x21),
            "pagedown" | "pgdn" => key = Some(0x22),
            "end" => key = Some(0x23),
            "home" => key = Some(0x24),
            "left" => key = Some(0x25),
            "up" => key = Some(0x26),
            "right" => key = Some(0x27),
            "down" => key = Some(0x28),
            "printscreen" | "prtsc" => key = Some(0x2C),
            "insert" | "ins" => key = Some(0x2D),
            "delete" | "del" => key = Some(0x2E),
            "scrolllock" => key = Some(0x91),
            "num0" | "numpad0" => key = Some(0x60),
            "num1" | "numpad1" => key = Some(0x61),
            "num2" | "numpad2" => key = Some(0x62),
            "num3" | "numpad3" => key = Some(0x63),
            "num4" | "numpad4" => key = Some(0x64),
            "num5" | "numpad5" => key = Some(0x65),
            "num6" | "numpad6" => key = Some(0x66),
            "num7" | "numpad7" => key = Some(0x67),
            "num8" | "numpad8" => key = Some(0x68),
            "num9" | "numpad9" => key = Some(0x69),
            s if s.starts_with('f') && s.len() <= 3 => {
                if let Ok(n) = s[1..].parse::<u32>()
                    && (1..=24).contains(&n)
                {
                    key = Some(0x6F + n);
                }
            }
            s if s.len() == 1 => {
                let b = s.as_bytes()[0].to_ascii_uppercase();
                if b.is_ascii_alphanumeric() {
                    key = Some(b as u32);
                }
            }
            _ => {}
        }
    }
    let key = key?;
    let single_ok = matches!(key, 0x13 | 0x14 | 0x2C | 0x2D | 0x60..=0x69 | 0x70..=0x87 | 0x91);
    if mods == 0 && !single_ok {
        return None;
    }
    Some((key, mods))
}

/// Converts an Atlas hotkey spec (`"Alt+Space"`, `"Ctrl+Shift+V"`) into Hyprland `(mods, key)` format.
fn format_hypr_bind(spec: &str) -> Option<(String, String)> {
    let (key_code, mod_bits) = parse_hotkey_spec(spec)?;
    let mut mods = Vec::new();
    if mod_bits & 8 != 0 {
        mods.push("SUPER");
    }
    if mod_bits & 2 != 0 {
        mods.push("CTRL");
    }
    if mod_bits & 1 != 0 {
        mods.push("ALT");
    }
    if mod_bits & 4 != 0 {
        mods.push("SHIFT");
    }
    if mods.is_empty() {
        return None;
    }
    let key = match key_code {
        0x20 => "space".to_string(),
        0x09 => "Tab".to_string(),
        0x0D => "Return".to_string(),
        0x14 => "Caps_Lock".to_string(),
        0x21 => "Prior".to_string(),
        0x22 => "Next".to_string(),
        0x23 => "End".to_string(),
        0x24 => "Home".to_string(),
        0x25 => "Left".to_string(),
        0x26 => "Up".to_string(),
        0x27 => "Right".to_string(),
        0x28 => "Down".to_string(),
        0x2C => "Print".to_string(),
        0x2D => "Insert".to_string(),
        0x2E => "Delete".to_string(),
        0x60..=0x69 => format!("KP_{}", key_code - 0x60),
        0x70..=0x87 => format!("F{}", key_code - 0x6F),
        c if (0x30..=0x39).contains(&c) || (0x41..=0x5A).contains(&c) => {
            char::from_u32(c)?.to_string()
        }
        _ => return None,
    };
    Some((mods.join(" "), key))
}

/// Converts an Atlas hotkey spec into Sway/i3 `bindsym` format (e.g. `"Mod1+space"`, `"Control+Shift+v"`).
fn format_sway_bind(spec: &str) -> Option<String> {
    let (key_code, mod_bits) = parse_hotkey_spec(spec)?;
    let mut parts = Vec::new();
    if mod_bits & 8 != 0 {
        parts.push("Mod4".to_string());
    }
    if mod_bits & 2 != 0 {
        parts.push("Control".to_string());
    }
    if mod_bits & 1 != 0 {
        parts.push("Mod1".to_string());
    }
    if mod_bits & 4 != 0 {
        parts.push("Shift".to_string());
    }
    if parts.is_empty() {
        return None;
    }
    let key = match key_code {
        0x20 => "space".to_string(),
        0x09 => "Tab".to_string(),
        0x0D => "Return".to_string(),
        0x70..=0x7B => format!("F{}", key_code - 0x6F),
        c if (0x30..=0x39).contains(&c) || (0x41..=0x5A).contains(&c) => {
            char::from_u32(c)?.to_ascii_lowercase().to_string()
        }
        _ => return None,
    };
    parts.push(key);
    Some(parts.join("+"))
}

fn current_exe_quoted() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(shell_single_quote(&exe.to_string_lossy()))
}

fn hypr_reply_ok(reply: Option<String>) -> bool {
    let Some(r) = reply else {
        return false;
    };
    let trimmed = r.trim();
    trimmed.eq_ignore_ascii_case("ok")
        || (!trimmed.is_empty()
            && !trimmed.to_ascii_lowercase().starts_with("unknown")
            && !trimmed.to_ascii_lowercase().starts_with("error"))
}

fn lua_quote(s: &str) -> String {
    format!(
        "\"{}\"",
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
    )
}

fn format_hypr_lua_chord(mods: &str, key: &str) -> String {
    let mut parts: Vec<&str> = mods.split_whitespace().collect();
    parts.push(key);
    parts.join(" + ")
}

fn unbind_compositor_bind(mods: &str, key: &str) {
    match detect_wm() {
        LinuxWm::Hyprland => {
            // Hyprland 0.57+ Lua API (`eval hl.unbind(...)`), falling back to <=0.56 `keyword unbind`.
            let lua_chord = format_hypr_lua_chord(mods, key);
            let lua_code = format!("hl.unbind({})", lua_quote(&lua_chord));
            let lua_ok = hypr_reply_ok(hypr_query(
                &format!("eval {lua_code}"),
                &["eval", &lua_code],
            ));
            if !lua_ok {
                let arg = format!("{mods}, {key}");
                let _ = hypr_query(
                    &format!("keyword unbind {arg}"),
                    &["keyword", "unbind", &arg],
                );
            }
        }
        LinuxWm::Sway => {
            let _ = run_stdout("swaymsg", &["unbindsym", mods]);
        }
        LinuxWm::I3 => {
            let _ = run_stdout("i3-msg", &["unbindsym", mods]);
        }
        _ => {}
    }
}

fn bind_compositor_exec(spec: &str, exec_cmd: &str) -> Option<(String, String)> {
    match detect_wm() {
        LinuxWm::Hyprland => {
            let (mods, key) = format_hypr_bind(spec)?;
            // Always clear any pre-existing bind for this chord first so Hyprland never stacks duplicates.
            unbind_compositor_bind(&mods, &key);
            // Hyprland 0.57+ Lua API (`eval hl.bind(...)`), falling back to <=0.56 `keyword bind`.
            let lua_chord = format_hypr_lua_chord(&mods, &key);
            let lua_code = format!(
                "hl.bind({}, hl.dsp.exec_cmd({}))",
                lua_quote(&lua_chord),
                lua_quote(exec_cmd)
            );
            if hypr_reply_ok(hypr_query(&format!("eval {lua_code}"), &["eval", &lua_code])) {
                return Some((mods, key));
            }
            let arg = format!("{mods}, {key}, exec, {exec_cmd}");
            if hypr_reply_ok(hypr_query(
                &format!("keyword bind {arg}"),
                &["keyword", "bind", &arg],
            )) {
                return Some((mods, key));
            }
            None
        }
        LinuxWm::Sway => {
            let sym = format_sway_bind(spec)?;
            let _ = run_stdout("swaymsg", &["unbindsym", &sym]);
            run_stdout("swaymsg", &["bindsym", &sym, "exec", exec_cmd])?;
            Some((sym, String::new()))
        }
        LinuxWm::I3 => {
            let sym = format_sway_bind(spec)?;
            let _ = run_stdout("i3-msg", &["unbindsym", &sym]);
            run_stdout("i3-msg", &["bindsym", &sym, "exec", exec_cmd])?;
            Some((sym, String::new()))
        }
        _ => None,
    }
}

fn unbind_compositor_launcher_hotkey() {
    if let Ok(mut slot) = registered_launcher_bind_slot().lock()
        && let Some((mods, key)) = slot.take()
    {
        unbind_compositor_bind(&mods, &key);
    }
}

fn apply_compositor_launcher_hotkey(spec: &str) {
    unbind_compositor_launcher_hotkey();
    if HOTKEY_RECORDING.load(Ordering::Acquire) {
        return;
    }
    let Some(exe) = current_exe_quoted() else {
        return;
    };
    // Invoking Atlas with no args forwards `toggle` via IPC when running, or launches Atlas if closed.
    if let Some(bound) = bind_compositor_exec(spec, &exe) {
        if let Ok(mut slot) = registered_launcher_bind_slot().lock() {
            *slot = Some(bound);
        }
        log::info!("Registered live {:?} hotkey '{spec}' -> {exe}", detect_wm());
    } else {
        log::info!(
            "Updated launcher hotkey spec to '{spec}' (bind `atlas --toggle` in your WM/DE to trigger)"
        );
    }
}

fn unbind_compositor_command_hotkeys() {
    if let Ok(mut slot) = registered_cmd_binds_slot().lock() {
        for (mods, key) in slot.drain(..) {
            unbind_compositor_bind(&mods, &key);
        }
    }
}

fn apply_compositor_command_hotkeys(map: &HashMap<String, String>) {
    unbind_compositor_command_hotkeys();
    if HOTKEY_RECORDING.load(Ordering::Acquire) || map.is_empty() {
        return;
    }
    let Some(exe) = current_exe_quoted() else {
        return;
    };
    let mut registered = Vec::new();
    for (target, spec) in map {
        let cmd = format!("{exe} --cmd {}", shell_single_quote(target));
        if let Some(bound) = bind_compositor_exec(spec, &cmd) {
            registered.push(bound);
        }
    }
    if let Ok(mut slot) = registered_cmd_binds_slot().lock() {
        *slot = registered;
    }
}

/// Updates the stored global launcher hotkey spec and dynamically registers it on Hyprland/Sway/i3.
pub fn update_global_hotkey(spec: &str) {
    if parse_hotkey_spec(spec).is_some() {
        if let Ok(mut g) = hotkey_spec_slot().lock() {
            *g = spec.to_string();
        }
        apply_compositor_launcher_hotkey(spec);
    }
}

/// Updates stored per-command and per-application custom hotkey specs and registers them live on Hyprland/Sway/i3.
pub fn update_command_hotkeys(map: &HashMap<String, String>) {
    let mut valid = HashMap::new();
    for (target, spec) in map {
        if parse_hotkey_spec(spec).is_some() {
            valid.insert(target.clone(), spec.clone());
        }
    }
    if let Ok(mut g) = command_hotkeys_slot().lock() {
        *g = valid.clone();
    }
    apply_compositor_command_hotkeys(&valid);
}

/// Starts a Unix domain socket IPC listener at `$XDG_RUNTIME_DIR/atlas.sock` (fallback `/tmp/atlas-$USER.sock`).
/// Sending `toggle\n` invokes `on_toggle()`; sending `cmd:<id>\n` (or `app:<key>\n`) queues the pending target
/// returned by `take_pending_hotkey_target()` and invokes `on_toggle()`.
pub fn start_global_hotkey(on_toggle: Arc<dyn Fn() + Send + Sync>) {
    if HOTKEY_CALLBACK.set(on_toggle).is_err() {
        return;
    }
    std::thread::spawn(|| {
        let sock_path = ipc_socket_path();
        if let Some(parent) = sock_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::remove_file(&sock_path);
        let listener = match UnixListener::bind(&sock_path) {
            Ok(l) => l,
            Err(e) => {
                log::warn!(
                    "Failed to bind Atlas IPC socket {}: {e}",
                    sock_path.display()
                );
                return;
            }
        };
        let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));
        log::info!(
            "Atlas IPC socket listening at {} (send `toggle` or `cmd:<id>`)",
            sock_path.display()
        );

        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let reader = BufReader::new(stream);
            for line in reader.lines().map_while(Result::ok) {
                let cmd = line.trim();
                if cmd.is_empty() || HOTKEY_RECORDING.load(Ordering::Acquire) {
                    continue;
                }
                if cmd == "toggle" {
                    log::info!("IPC toggle received");
                    if let Some(cb) = HOTKEY_CALLBACK.get() {
                        cb();
                    }
                } else if cmd.starts_with("cmd:") || cmd.starts_with("app:") {
                    log::info!("IPC hotkey target received: {cmd}");
                    if let Ok(mut slot) = pending_hotkey_slot().lock() {
                        *slot = Some(cmd.to_string());
                    }
                    if let Some(cb) = HOTKEY_CALLBACK.get() {
                        cb();
                    }
                }
            }
        }
    });
}

/// Checks if a matching window exists in the active Linux WM; if found, focuses it,
/// otherwise launches via `open_path_or_app`.
pub fn open_or_toggle_app(target: &str, exe_hint: Option<&str>, _toggle_visibility: bool) {
    match detect_wm() {
        LinuxWm::Hyprland => {
            if let Some(addr) = find_matching_hypr_client(target, exe_hint) {
                let _ = hypr_focus_window(&addr);
                return;
            }
        }
        LinuxWm::Niri => {
            if let Some(id) = find_matching_niri_window(target, exe_hint) {
                let _ = run_stdout("niri", &["msg", "action", "focus-window", "--id", &id]);
                return;
            }
        }
        LinuxWm::X11 => {
            if command_exists("wmctrl")
                && let Some(hint) = exe_hint.or_else(|| Path::new(target).file_stem().and_then(|s| s.to_str()))
                && !hint.is_empty()
                && run_stdout("wmctrl", &["-x", "-a", hint]).is_some()
            {
                return;
            }
        }
        _ => {}
    }
    open_path_or_app(target);
}

fn find_matching_niri_window(target: &str, exe_hint: Option<&str>) -> Option<String> {
    let raw = run_stdout("niri", &["msg", "-j", "windows"])?;
    let arr: Vec<Value> = serde_json::from_str(&raw).ok()?;
    let my_pid = std::process::id() as u64;
    let hint = exe_hint
        .and_then(|h| Path::new(h).file_stem().and_then(|s| s.to_str()))
        .or_else(|| Path::new(target).file_stem().and_then(|s| s.to_str()))?
        .to_ascii_lowercase();
    for w in arr {
        if w.get("pid").and_then(Value::as_u64) == Some(my_pid) {
            continue;
        }
        let app_id = w.get("app_id").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
        if !app_id.is_empty() && (app_id == hint || app_id.ends_with(&format!(".{hint}"))) {
            return w.get("id").and_then(Value::as_u64).map(|id| id.to_string());
        }
    }
    None
}

fn find_matching_hypr_client(target: &str, exe_hint: Option<&str>) -> Option<String> {
    let raw = hypr_query("j/clients", &["clients", "-j"])?;
    let clients: Value = serde_json::from_str(&raw).ok()?;
    let arr = clients.as_array()?;
    let my_pid = std::process::id() as u64;

    let mut match_names: Vec<String> = Vec::new();
    if let Some(hint) = exe_hint
        && !hint.is_empty()
    {
        match_names.push(hint.to_ascii_lowercase());
        if let Some(stem) = Path::new(hint).file_stem().and_then(|s| s.to_str()) {
            match_names.push(stem.to_ascii_lowercase());
        }
        if let Some(fname) = Path::new(hint).file_name().and_then(|s| s.to_str()) {
            match_names.push(fname.to_ascii_lowercase());
        }
    }
    let t_path = Path::new(target);
    if let Some(stem) = t_path.file_stem().and_then(|s| s.to_str())
        && !stem.is_empty()
    {
        match_names.push(stem.to_ascii_lowercase());
    }
    if match_names.is_empty() {
        return None;
    }

    for c in arr {
        let pid = c.get("pid").and_then(Value::as_u64).unwrap_or(0);
        if pid == my_pid {
            continue;
        }
        let class = c
            .get("class")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let initial_class = c
            .get("initialClass")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let exe = read_proc_exe(pid as u32)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let exe_name = Path::new(&exe)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let matched = match_names.iter().any(|m| {
            (!exe.is_empty() && (exe == *m || exe_name == *m))
                || (!class.is_empty() && (class == *m || class.ends_with(&format!(".{m}"))))
                || (!initial_class.is_empty()
                    && (initial_class == *m || initial_class.ends_with(&format!(".{m}"))))
        });
        if matched && let Some(addr) = c.get("address").and_then(Value::as_str) {
            return Some(addr.to_string());
        }
    }
    None
}

/// Registers or removes Atlas from XDG autostart (`~/.config/autostart/atlas.desktop`).
pub fn set_launch_at_login(enabled: bool) {
    let Some(config_home) = xdg_config_home() else {
        return;
    };
    let autostart_dir = config_home.join("autostart");
    let desktop_path = autostart_dir.join("atlas.desktop");
    if enabled {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe_str = exe.to_string_lossy();
        let exec_val = if exe_str.contains(' ') || exe_str.contains('"') {
            format!("\"{}\"", exe_str.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            exe_str.into_owned()
        };
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=Atlas\nExec={exec_val}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
        );
        if fs::create_dir_all(&autostart_dir).is_ok() {
            let _ = fs::write(&desktop_path, content);
        }
    } else {
        let _ = fs::remove_file(&desktop_path);
    }
}

const MAX_CLIP_TEXT_BYTES: usize = 4 * 1024 * 1024;
const CLIP_CMD_TIMEOUT: Duration = Duration::from_secs(2);

/// Returns `true` if `wl-paste` is installed on `PATH` (cached once per process).
pub fn has_wl_paste() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| command_exists("wl-paste"))
}

/// Returns `true` if `wl-paste` advertises a password-manager or concealed/sensitive MIME hint.
pub fn is_sensitive_clipboard_types(types: &str) -> bool {
    types.lines().any(|line| {
        let lower = line.trim().to_ascii_lowercase();
        lower == "x-kde-passwordmanagerhint"
            || lower == "application/x-nspasteboard-concealed"
            || lower == "org.nspasteboard.concealedtype"
            || lower == "org.gnome.clipboard.sensitive"
    })
}

/// Runs `program` with `args`, capturing up to `max_bytes` from stdout within `timeout`.
/// Kills the child process if output exceeds `max_bytes` or `timeout` elapses.
pub fn run_stdout_bytes_limited(
    program: &str,
    args: &[&str],
    max_bytes: usize,
    timeout: Duration,
) -> Option<Vec<u8>> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;

    let (tx, rx) = std::sync::mpsc::sync_channel::<Option<Vec<u8>>>(1);
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut limited = stdout.by_ref().take((max_bytes as u64).saturating_add(1));
        let ok = limited.read_to_end(&mut buf).is_ok() && buf.len() <= max_bytes;
        let _ = tx.send(ok.then_some(buf));
    });

    match rx.recv_timeout(timeout) {
        Ok(Some(bytes)) => {
            let status = child.wait().ok()?;
            status.success().then_some(bytes)
        }
        Ok(None) | Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            None
        }
    }
}

struct DesktopExec {
    argv: Vec<String>,
    working_dir: Option<PathBuf>,
    terminal: bool,
}

fn parse_desktop_exec_file(path: &Path) -> Option<DesktopExec> {
    let text = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut exec_line: Option<String> = None;
    let mut working_dir: Option<PathBuf> = None;
    let mut terminal = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            match k.trim() {
                "Exec" => exec_line = Some(v.trim().to_string()),
                "Path" => {
                    let p = v.trim();
                    if !p.is_empty() {
                        working_dir = Some(PathBuf::from(p));
                    }
                }
                "Terminal" => terminal = v.trim().eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
    }

    let exec_raw = exec_line?;
    let tokens = split_desktop_exec(&exec_raw);
    let mut argv = Vec::with_capacity(tokens.len());
    for tok in tokens {
        let cleaned = strip_desktop_field_codes(&tok);
        if !cleaned.is_empty() {
            argv.push(cleaned);
        }
    }
    if argv.is_empty() {
        return None;
    }
    Some(DesktopExec {
        argv,
        working_dir,
        terminal,
    })
}

fn split_desktop_exec(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = input.chars().peekable();
    let mut quote: Option<char> = None;
    let mut in_token = false;

    while let Some(ch) = chars.next() {
        match quote {
            Some('"') => match ch {
                '"' => quote = None,
                '\\' => {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                }
                _ => cur.push(ch),
            },
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                } else {
                    cur.push(ch);
                }
            }
            Some(_) => unreachable!(),
            None => match ch {
                '"' | '\'' => {
                    quote = Some(ch);
                    in_token = true;
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                        in_token = true;
                    }
                }
                c if c.is_ascii_whitespace() => {
                    if in_token {
                        out.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                }
                _ => {
                    cur.push(ch);
                    in_token = true;
                }
            },
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

fn strip_desktop_field_codes(tok: &str) -> String {
    let mut out = String::with_capacity(tok.len());
    let mut chars = tok.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '%'
            && let Some(&next) = chars.peek()
        {
            match next {
                '%' => {
                    chars.next();
                    out.push('%');
                }
                'u' | 'U' | 'f' | 'F' | 'i' | 'c' | 'k' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm' => {
                    chars.next();
                }
                _ => out.push(ch),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn detect_terminal() -> Option<String> {
    if let Ok(term) = std::env::var("TERMINAL") {
        let trimmed = term.trim();
        if !trimmed.is_empty() && command_exists(trimmed) {
            return Some(trimmed.to_string());
        }
    }
    for candidate in [
        "foot",
        "kitty",
        "alacritty",
        "ghostty",
        "wezterm",
        "konsole",
        "gnome-terminal",
        "xterm",
    ] {
        if command_exists(candidate) {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Opens a `.desktop` file/ID, URL, file, or folder detached.
pub fn open_path_or_app(target: &str) {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return;
    }

    if trimmed.ends_with(".desktop") {
        let p = Path::new(trimmed);
        if p.is_file() {
            if let Some(exec) = parse_desktop_exec_file(p) {
                let mut cmd = if exec.terminal {
                    if let Some(term) = detect_terminal() {
                        let mut c = Command::new(&term);
                        c.arg("-e");
                        c.args(&exec.argv);
                        c
                    } else {
                        let mut c = Command::new(&exec.argv[0]);
                        c.args(&exec.argv[1..]);
                        c
                    }
                } else {
                    let mut c = Command::new(&exec.argv[0]);
                    c.args(&exec.argv[1..]);
                    c
                };
                if let Some(wd) = exec.working_dir {
                    cmd.current_dir(wd);
                }
                if spawn_detached(&mut cmd) {
                    return;
                }
            }
            if command_exists("gtk-launch")
                && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                && spawn_detached(Command::new("gtk-launch").arg(stem))
            {
                return;
            }
        } else if command_exists("gtk-launch")
            && spawn_detached(Command::new("gtk-launch").arg(trimmed))
        {
            return;
        }
    }

    if !spawn_detached(Command::new("xdg-open").arg(trimmed)) {
        let _ = spawn_detached(Command::new("gio").args(["open", trimmed]));
    }
}

fn call_file_manager_method(method: &str, path: &str) -> bool {
    let Some(uri) = path_to_file_uri(path) else {
        return false;
    };
    let member = format!("org.freedesktop.FileManager1.{method}");
    let uris_arg = format!("array:string:{uri}");
    if command_exists("dbus-send")
        && let Ok(status) = Command::new("dbus-send")
            .args([
                "--session",
                "--print-reply",
                "--dest=org.freedesktop.FileManager1",
                "/org/freedesktop/FileManager1",
                &member,
                &uris_arg,
                "string:",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        && status.success()
    {
        return true;
    }

    if command_exists("gdbus") {
        let escaped = uri.replace('\\', "\\\\").replace('\'', "\\'");
        let arg = format!("['{escaped}']");
        if let Ok(status) = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.FileManager1",
                "--object-path",
                "/org/freedesktop/FileManager1",
                "--method",
                &member,
                &arg,
                "",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            && status.success()
        {
            return true;
        }
    }
    false
}

/// Reveals `path` inside the desktop file manager via `org.freedesktop.FileManager1.ShowItems`,
/// falling back to `xdg-open <parent_dir>`.
pub fn reveal_in_explorer(path: &str) {
    let p = Path::new(path);
    if p.exists() && call_file_manager_method("ShowItems", path) {
        return;
    }
    let dir = if p.is_dir() {
        p.to_path_buf()
    } else {
        p.parent().map(Path::to_path_buf).unwrap_or_else(|| p.to_path_buf())
    };
    if dir.exists() {
        let _ = spawn_detached(Command::new("xdg-open").arg(dir));
    }
}

/// Executes built-in system actions (Lock Screen, Empty Trash, Settings).
pub fn run_system_action(action: SystemActionKind) {
    match action {
        SystemActionKind::LockScreen => {
            if command_exists("hyprlock") && spawn_detached(&mut Command::new("hyprlock")) {
                return;
            }
            if command_exists("swaylock") && spawn_detached(&mut Command::new("swaylock")) {
                return;
            }
            let _ = spawn_detached(Command::new("loginctl").arg("lock-session"));
        }
        SystemActionKind::EmptyRecycleBin => {
            if let Some(data_home) = xdg_data_home() {
                let trash = data_home.join("Trash");
                clear_directory_contents(&trash.join("files"));
                clear_directory_contents(&trash.join("info"));
            }
        }
        SystemActionKind::WindowsSettings => {
            if command_exists("gnome-control-center")
                && spawn_detached(&mut Command::new("gnome-control-center"))
            {
                return;
            }
            if command_exists("systemsettings")
                && spawn_detached(&mut Command::new("systemsettings"))
            {
                return;
            }
            if let Some(cfg) = xdg_config_home() {
                let hypr_cfg = cfg.join("hypr");
                let target = if is_hyprland() && hypr_cfg.is_dir() {
                    hypr_cfg
                } else {
                    cfg
                };
                let _ = spawn_detached(Command::new("xdg-open").arg(target));
            }
        }
    }
}

fn clear_directory_contents(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            let _ = fs::remove_dir_all(&p);
        } else {
            let _ = fs::remove_file(&p);
        }
    }
}

/// Move a file or directory to Trash (`gio trash`, `trash-put`, or XDG Trash spec fallback).
pub fn move_to_recycle_bin(path: &str) -> bool {
    let src = Path::new(path);
    if fs::symlink_metadata(src).is_err() {
        return false;
    }
    if command_exists("gio")
        && let Ok(status) = Command::new("gio")
            .args(["trash", "--", path])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        && status.success()
    {
        return true;
    }
    if command_exists("trash-put")
        && let Ok(status) = Command::new("trash-put")
            .args(["--", path])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        && status.success()
    {
        return true;
    }
    move_to_xdg_trash(src)
}

fn move_to_xdg_trash(src: &Path) -> bool {
    let Some(data_home) = xdg_data_home() else {
        return false;
    };
    let abs = if src.is_absolute() {
        src.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(src),
            Err(_) => return false,
        }
    };
    let trash_root = data_home.join("Trash");
    let files_dir = trash_root.join("files");
    let info_dir = trash_root.join("info");
    if fs::create_dir_all(&files_dir).is_err() || fs::create_dir_all(&info_dir).is_err() {
        return false;
    }
    let Some(base_name) = abs.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return false;
    };

    let (trash_name, dest_file, info_file) = (0..10_000)
        .find_map(|i| {
            let candidate = if i == 0 {
                base_name.clone()
            } else {
                format!("{base_name}.{i}")
            };
            let df = files_dir.join(&candidate);
            let inf = info_dir.join(format!("{candidate}.trashinfo"));
            if !df.exists() && !inf.exists() {
                Some((candidate, df, inf))
            } else {
                None
            }
        })
        .unwrap_or_else(|| {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let c = format!("{base_name}.{ts}");
            (
                c.clone(),
                files_dir.join(&c),
                info_dir.join(format!("{c}.trashinfo")),
            )
        });
    let _ = trash_name;

    let encoded = percent_encode_path(&abs.to_string_lossy());
    let deletion_date = run_stdout("date", &["+%Y-%m-%dT%H:%M:%S"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "1970-01-01T00:00:00".into());
    let trashinfo = format!("[Trash Info]\nPath={encoded}\nDeletionDate={deletion_date}\n");
    if fs::write(&info_file, trashinfo).is_err() {
        return false;
    }

    if fs::rename(&abs, &dest_file).is_ok() {
        return true;
    }
    // Cross-filesystem fallback: copy then remove original
    let copied = if abs.is_dir() {
        copy_dir_all(&abs, &dest_file).and_then(|_| fs::remove_dir_all(&abs))
    } else {
        fs::copy(&abs, &dest_file).and_then(|_| fs::remove_file(&abs))
    };
    if copied.is_ok() {
        true
    } else {
        let _ = fs::remove_file(&info_file);
        false
    }
}

/// Returns `0` on Linux (no Win32 HWND exists; callers should use winit `Window` APIs directly).
#[allow(dead_code)]
pub fn window_hwnd(_window: &Window) -> isize {
    0
}

/// Positions a floating window (such as PiP) in the bottom-right corner of the cursor's monitor.
pub fn position_bottom_right(window: &Window) {
    let work = if is_hyprland() {
        hyprland_cursor_monitor_workarea().or_else(|| winit_monitor_workarea(window))
    } else {
        winit_monitor_workarea(window)
    };
    let Some(work) = work else {
        return;
    };
    let scale = window.scale_factor().max(0.1);
    let raw_size = window.outer_size();
    let size = if raw_size.width > 0 && raw_size.height > 0 {
        raw_size
    } else {
        window.inner_size()
    };
    let w = (size.width as f64 / scale).round() as i32;
    let h = (size.height as f64 / scale).round() as i32;
    let margin = 24;
    let x = (work.x + work.w - w - margin).max(work.x);
    let y = (work.y + work.h - h - margin).max(work.y);

    if is_hyprland() {
        move_hypr_window(&window.title(), x, y);
    }
    window.set_outer_position(PhysicalPosition::new(
        (x as f64 * scale).round() as i32,
        (y as f64 * scale).round() as i32,
    ));
}

/// No-op on Linux: `pip.rs` should call `Context::drag_window()` directly for interactive Wayland drags.
#[allow(dead_code)]
pub fn start_window_drag(_hwnd_raw: isize) {}

/// Opens the system file opener / chooser for a file.
pub fn open_with_dialog(path: &str) {
    if !spawn_detached(Command::new("xdg-open").arg(path)) {
        let _ = call_file_manager_method("ShowItemProperties", path);
    }
}

/// Opens the file manager's Properties dialog via `org.freedesktop.FileManager1.ShowItemProperties`.
pub fn show_file_properties(path: &str) {
    if Path::new(path).exists() && call_file_manager_method("ShowItemProperties", path) {
        return;
    }
    reveal_in_explorer(path);
}

fn percent_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 16);
    for b in path.as_bytes() {
        let safe = b.is_ascii_alphanumeric()
            || matches!(*b, b'/' | b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn path_to_file_uri(path: &str) -> Option<String> {
    let p = Path::new(path);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(p)
    };
    Some(format!("file://{}", percent_encode_path(&abs.to_string_lossy())))
}

fn percent_decode_uri_path(uri: &str) -> Option<String> {
    let rest = uri
        .trim()
        .strip_prefix("file://localhost")
        .or_else(|| uri.trim().strip_prefix("file://"))?;
    let bytes = rest.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            decoded.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    let s = std::ffi::OsString::from_vec(decoded)
        .to_string_lossy()
        .into_owned();
    if s.is_empty() { None } else { Some(s) }
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Puts a single file URI (`text/uri-list`) on the clipboard.
pub fn copy_file_to_clipboard(path: &str) -> bool {
    copy_files_to_clipboard(&[path.to_string()])
}

/// Puts one or more file paths onto the clipboard as `text/uri-list` via `wl-copy` (or `xclip` fallback).
pub fn copy_files_to_clipboard(paths: &[String]) -> bool {
    if paths.is_empty() {
        return false;
    }
    let mut uri_list = String::new();
    for p in paths {
        if let Some(uri) = path_to_file_uri(p) {
            uri_list.push_str(&uri);
            uri_list.push_str("\r\n");
        }
    }
    if uri_list.is_empty() {
        return false;
    }

    if is_wayland()
        && command_exists("wl-copy")
        && pipe_to_command("wl-copy", &["--type", "text/uri-list"], uri_list.as_bytes())
    {
        return true;
    }
    if command_exists("xclip") {
        return pipe_to_command(
            "xclip",
            &["-selection", "clipboard", "-t", "text/uri-list"],
            uri_list.as_bytes(),
        );
    }
    false
}

fn pipe_to_command(program: &str, args: &[&str], data: &[u8]) -> bool {
    // Keep stdout/stderr null so daemonizing tools like `wl-copy` never block waiting on open pipes.
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take()
        && stdin.write_all(data).is_err()
    {
        return false;
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

/// Parses a `text/uri-list` payload into local filesystem paths (capped at 64 entries).
pub fn parse_uri_list_str(raw: &str) -> Option<Vec<String>> {
    let mut paths = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(decoded) = percent_decode_uri_path(trimmed) {
            paths.push(decoded);
            if paths.len() >= 64 {
                break;
            }
        }
    }
    if paths.is_empty() { None } else { Some(paths) }
}

/// Reads `text/uri-list` file paths from the clipboard via `wl-paste` (or `xclip` fallback).
pub fn clipboard_drop_files() -> Option<Vec<String>> {
    let raw_bytes = if is_wayland() && has_wl_paste() {
        let types_bytes =
            run_stdout_bytes_limited("wl-paste", &["--list-types"], 64 * 1024, CLIP_CMD_TIMEOUT)?;
        let types = std::str::from_utf8(&types_bytes).ok()?;
        if is_sensitive_clipboard_types(types)
            || !types.lines().any(|l| l.trim() == "text/uri-list")
        {
            return None;
        }
        run_stdout_bytes_limited(
            "wl-paste",
            &["--type", "text/uri-list"],
            MAX_CLIP_TEXT_BYTES,
            CLIP_CMD_TIMEOUT,
        )?
    } else if command_exists("xclip") {
        let targets_bytes = run_stdout_bytes_limited(
            "xclip",
            &["-selection", "clipboard", "-o", "-t", "TARGETS"],
            64 * 1024,
            CLIP_CMD_TIMEOUT,
        )?;
        let targets = std::str::from_utf8(&targets_bytes).ok()?;
        if is_sensitive_clipboard_types(targets)
            || !targets.lines().any(|l| l.trim() == "text/uri-list")
        {
            return None;
        }
        run_stdout_bytes_limited(
            "xclip",
            &["-selection", "clipboard", "-o", "-t", "text/uri-list"],
            MAX_CLIP_TEXT_BYTES,
            CLIP_CMD_TIMEOUT,
        )?
    } else {
        return None;
    };

    let raw = std::str::from_utf8(&raw_bytes).ok()?;
    parse_uri_list_str(raw)
}

/// Detects the active non-Atlas window across Hyprland, Niri, Sway, i3, KDE, or X11
/// as the likely clipboard source. Returns `(friendly_app_name, exe_path)`.
pub fn active_clipboard_source() -> Option<(String, Option<String>)> {
    if let Some(win) = query_active_window()
        && win.pid != std::process::id()
        && !win.class.eq_ignore_ascii_case("atlas")
    {
        record_previous_window_if_external(&win);
        let name = friendly_app_name(&win.class, &win.initial_title, win.exe_path.as_deref());
        return Some((name, win.exe_path));
    }
    let name = prev_app_slot().lock().ok().and_then(|g| g.clone())?;
    let exe = prev_exe_slot().lock().ok().and_then(|g| g.clone());
    Some((name, exe))
}

/// Opens a terminal emulator at `path` (or its parent directory if `path` is a file).
pub fn open_in_terminal(path: &str) {
    let p = Path::new(path);
    let dir = if p.is_dir() {
        p.to_path_buf()
    } else {
        p.parent()
            .map(Path::to_path_buf)
            .or_else(home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
    };
    let dir_str = dir.to_string_lossy().into_owned();
    let Some(term) = detect_terminal() else {
        log::warn!("No terminal emulator found in PATH for open_in_terminal");
        return;
    };
    let base = Path::new(&term)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&term)
        .to_ascii_lowercase();

    let mut cmd = Command::new(&term);
    cmd.current_dir(&dir);
    match base.as_str() {
        "foot" => {
            cmd.args(["-D", &dir_str]);
        }
        "kitty" => {
            cmd.args(["--directory", &dir_str]);
        }
        "alacritty" => {
            cmd.args(["--working-directory", &dir_str]);
        }
        "ghostty" => {
            cmd.arg(format!("--working-directory={dir_str}"));
        }
        "wezterm" => {
            cmd.args(["start", "--cwd", &dir_str]);
        }
        "konsole" => {
            cmd.args(["--workdir", &dir_str]);
        }
        "gnome-terminal" => {
            cmd.arg(format!("--working-directory={dir_str}"));
        }
        _ => {}
    }
    let _ = spawn_detached(&mut cmd);
}

fn run_dialog_command(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?;
    let trimmed = s.trim_end_matches(&['\r', '\n'][..]);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Opens a native multi-file picker dialog (`zenity` or `kdialog`) on a background thread.
pub fn pick_feedback_files_dialog(on_done: impl FnOnce(Vec<String>) + Send + 'static) {
    std::thread::spawn(move || {
        set_main_window_topmost(false);
        let raw = if command_exists("zenity") {
            run_dialog_command(
                "zenity",
                &[
                    "--file-selection",
                    "--multiple",
                    "--separator=\n",
                    "--title=Attach Files",
                    "--file-filter=Supported Files | *.txt *.log *.md *.pdf *.png *.jpg *.jpeg *.webp *.gif *.mp4 *.mov *.webm",
                    "--file-filter=All Files | *",
                ],
            )
        } else if command_exists("kdialog") {
            let start = home_dir()
                .map(|h| h.to_string_lossy().into_owned())
                .unwrap_or_else(|| ".".into());
            run_dialog_command(
                "kdialog",
                &[
                    "--getopenfilename",
                    "--multiple",
                    "--separate-output",
                    &start,
                    "*.txt *.log *.md *.pdf *.png *.jpg *.jpeg *.webp *.gif *.mp4 *.mov *.webm|Supported Files\n*|All Files",
                ],
            )
        } else {
            None
        };
        let out: Vec<String> = raw
            .map(|s| {
                s.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .take(5)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        restore_main_window_after_dialog();
        on_done(out);
    });
}

/// Opens a native folder picker dialog (`zenity` or `kdialog`) on a background thread.
pub fn pick_folder_dialog(on_done: impl FnOnce(Option<String>) + Send + 'static) {
    std::thread::spawn(move || {
        set_main_window_topmost(false);
        let out = if command_exists("zenity") {
            run_dialog_command(
                "zenity",
                &["--file-selection", "--directory", "--title=Select Folder"],
            )
        } else if command_exists("kdialog") {
            let start = home_dir()
                .map(|h| h.to_string_lossy().into_owned())
                .unwrap_or_else(|| ".".into());
            run_dialog_command("kdialog", &["--getexistingdirectory", &start])
        } else {
            None
        };
        restore_main_window_after_dialog();
        on_done(out);
    });
}

/// Opens a native JSON open dialog (`zenity` or `kdialog`) on a background thread.
pub fn pick_json_open_dialog(on_done: impl FnOnce(Option<String>) + Send + 'static) {
    std::thread::spawn(move || {
        set_main_window_topmost(false);
        let out = if command_exists("zenity") {
            run_dialog_command(
                "zenity",
                &[
                    "--file-selection",
                    "--title=Import Atlas Backup",
                    "--file-filter=Atlas Backup / JSON (*.json) | *.json",
                ],
            )
        } else if command_exists("kdialog") {
            let start = home_dir()
                .map(|h| h.to_string_lossy().into_owned())
                .unwrap_or_else(|| ".".into());
            run_dialog_command(
                "kdialog",
                &[
                    "--getopenfilename",
                    &start,
                    "*.json|Atlas Backup / JSON (*.json)",
                ],
            )
        } else {
            None
        };
        restore_main_window_after_dialog();
        on_done(out);
    });
}

/// Opens a native Save JSON dialog (`zenity` or `kdialog`) on a background thread.
pub fn pick_json_save_dialog(
    default_name: String,
    on_done: impl FnOnce(Option<String>) + Send + 'static,
) {
    std::thread::spawn(move || {
        set_main_window_topmost(false);
        let filename_arg = format!("--filename={default_name}");
        let mut out = if command_exists("zenity") {
            run_dialog_command(
                "zenity",
                &[
                    "--file-selection",
                    "--save",
                    "--confirm-overwrite",
                    "--title=Export Atlas Backup",
                    &filename_arg,
                    "--file-filter=Atlas Backup (*.atlas.json) | *.json",
                ],
            )
        } else if command_exists("kdialog") {
            run_dialog_command(
                "kdialog",
                &[
                    "--getsavefilename",
                    &default_name,
                    "*.json|Atlas Backup (*.atlas.json)",
                ],
            )
        } else {
            None
        };
        if let Some(ref mut path) = out
            && Path::new(path).extension().is_none()
        {
            path.push_str(".json");
        }
        restore_main_window_after_dialog();
        on_done(out);
    });
}

fn friendly_app_name(class: &str, initial_title: &str, exe_path: Option<&str>) -> String {
    let raw = if !class.is_empty() {
        class
    } else if let Some(stem) = exe_path.and_then(|p| Path::new(p).file_stem()?.to_str()) {
        stem
    } else if !initial_title.is_empty() {
        initial_title
    } else {
        return "Unknown".into();
    };
    let low = raw.to_ascii_lowercase();
    match low.as_str() {
        "brave" | "brave-browser" | "brave-origin-nightly" => "Brave".into(),
        "google-chrome" | "chrome" | "chromium" => "Google Chrome".into(),
        "microsoft-edge" | "msedge" => "Microsoft Edge".into(),
        "firefox" | "org.mozilla.firefox" => "Firefox".into(),
        "zen" | "zen-browser" | "app.zen_browser.zen" => "Zen Browser".into(),
        "code" | "code-oss" | "code-url-handler" => "Visual Studio Code".into(),
        "codium" | "vscodium" => "VSCodium".into(),
        "cursor" => "Cursor".into(),
        "dev.zed.zed" | "zed" => "Zed".into(),
        "thunar" => "Thunar".into(),
        "nautilus" | "org.gnome.nautilus" => "Files".into(),
        "dolphin" | "org.kde.dolphin" => "Dolphin".into(),
        "foot" => "Foot".into(),
        "kitty" => "Kitty".into(),
        "alacritty" => "Alacritty".into(),
        "com.mitchellh.ghostty" | "ghostty" => "Ghostty".into(),
        "org.wezfurlong.wezterm" | "wezterm" => "WezTerm".into(),
        "discord" | "vesktop" | "equibop" => "Discord".into(),
        "slack" => "Slack".into(),
        "spotify" => "Spotify".into(),
        "telegram" | "org.telegram.desktop" => "Telegram".into(),
        "obsidian" => "Obsidian".into(),
        "atlas" => "Atlas".into(),
        "t3code" | "t3-code" | "t3 code" => "T3 Code".into(),
        _ => {
            let short = raw.rsplit('.').next().unwrap_or(raw);
            let mut chars = short.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "Unknown".into(),
            }
        }
    }
}

fn is_terminal_window(class: Option<&str>, exe: Option<&str>) -> bool {
    const TERMINALS: &[&str] = &[
        "foot",
        "footclient",
        "kitty",
        "alacritty",
        "ghostty",
        "com.mitchellh.ghostty",
        "wezterm",
        "org.wezfurlong.wezterm",
        "konsole",
        "gnome-terminal",
        "gnome-terminal-server",
        "kgx",
        "tilix",
        "terminator",
        "xfce4-terminal",
        "mate-terminal",
        "lxterminal",
        "xterm",
        "urxvt",
        "rxvt",
        "st",
        "rio",
        "contour",
        "tabby",
        "hyper",
        "warp",
        "warp-terminal",
    ];
    let matches_term = |raw: &str| {
        let lower = raw.to_ascii_lowercase();
        let base = Path::new(&lower)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&lower);
        TERMINALS.iter().any(|t| *t == lower || *t == base)
    };
    class.is_some_and(matches_term) || exe.is_some_and(matches_term)
}

/// Refocuses the previously active window (Hyprland/Niri/Sway/i3/KDE/X11) and synthesizes
/// `Ctrl+Shift+V` for terminal emulators or `Ctrl+V` for GUI apps.
pub fn paste_into_previous_window() {
    let prev_addr = prev_addr_slot().lock().ok().and_then(|g| g.clone());
    let prev_class = prev_class_slot().lock().ok().and_then(|g| g.clone());
    let prev_exe = prev_exe_slot().lock().ok().and_then(|g| g.clone());
    let use_shift = is_terminal_window(prev_class.as_deref(), prev_exe.as_deref());
    let wm = detect_wm();

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(65));
        if let Some(ref addr) = prev_addr {
            match wm {
                LinuxWm::Hyprland => {
                    let _ = hypr_focus_window(addr);
                }
                LinuxWm::Niri => {
                    let _ = run_stdout("niri", &["msg", "action", "focus-window", "--id", addr]);
                }
                LinuxWm::Sway => {
                    let _ = run_stdout("swaymsg", &[&format!("[con_id={addr}] focus")]);
                }
                LinuxWm::I3 => {
                    let _ = run_stdout("i3-msg", &[&format!("[con_id={addr}] focus")]);
                }
                LinuxWm::Kde => {
                    let _ = run_stdout("kdotool", &["windowactivate", addr]);
                }
                LinuxWm::X11 => {
                    if command_exists("xdotool") {
                        let _ = run_stdout("xdotool", &["windowactivate", "--sync", addr]);
                    }
                }
                LinuxWm::GenericWayland => {}
            }
            std::thread::sleep(Duration::from_millis(45));
        }

        // 1. Native Hyprland compositor shortcut injection (zero external dependencies)
        if wm == LinuxWm::Hyprland
            && let Some(ref addr) = prev_addr
        {
            let mods = if use_shift { "CTRL SHIFT" } else { "CTRL" };
            if hypr_send_shortcut(addr, mods, "V") {
                return;
            }
        }

        // 2. Wayland virtual-keyboard injection (`wtype`)
        if is_wayland() && command_exists("wtype") {
            let args: &[&str] = if use_shift {
                &["-M", "ctrl", "-M", "shift", "v", "-m", "shift", "-m", "ctrl"]
            } else {
                &["-M", "ctrl", "v", "-m", "ctrl"]
            };
            let status = Command::new("wtype")
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if status.is_ok_and(|s| s.success()) {
                return;
            }
        }

        // 3. X11 key injection (`xdotool`)
        if !is_wayland() && command_exists("xdotool") {
            let chord = if use_shift { "ctrl+shift+v" } else { "ctrl+v" };
            let status = Command::new("xdotool")
                .args(["key", "--clearmodifiers", chord])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if status.is_ok_and(|s| s.success()) {
                return;
            }
        }

        // 4. uinput fallback (`ydotool`, works across Wayland & X11)
        if command_exists("ydotool") {
            let args: &[&str] = if use_shift {
                &["key", "29:1", "42:1", "47:1", "47:0", "42:0", "29:0"]
            } else {
                &["key", "29:1", "47:1", "47:0", "29:0"]
            };
            let status = Command::new("ydotool")
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if !status.is_ok_and(|s| s.success()) {
                log::warn!("ydotool paste failed (is ydotoold running?)");
            }
        } else {
            log::warn!("No paste injector available (Hyprland sendshortcut / wtype / xdotool / ydotool)");
        }
    });
}

/// Opens a native "Save As..." dialog (`zenity` or `kdialog`) and copies `src_path` to the chosen path.
pub fn save_file_as_dialog(src_path: String, default_name: String) {
    std::thread::spawn(move || {
        set_main_window_topmost(false);
        let filename_arg = format!("--filename={default_name}");
        let dest = if command_exists("zenity") {
            run_dialog_command(
                "zenity",
                &[
                    "--file-selection",
                    "--save",
                    "--confirm-overwrite",
                    "--title=Save As",
                    &filename_arg,
                ],
            )
        } else if command_exists("kdialog") {
            run_dialog_command("kdialog", &["--getsavefilename", &default_name])
        } else {
            None
        };
        if let Some(dest) = dest {
            let _ = fs::copy(&src_path, dest);
        }
        restore_main_window_after_dialog();
    });
}

/// Extracts text from an image file using `tesseract <path> stdout` if installed.
pub fn ocr_image_file(path: &str) -> Option<String> {
    if !command_exists("tesseract") {
        return None;
    }
    let out = Command::new("tesseract")
        .args([path, "stdout"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &dst_path)?;
        } else if ty.is_symlink() {
            let target = fs::read_link(entry.path())?;
            let _ = std::os::unix::fs::symlink(target, &dst_path);
        } else {
            fs::copy(entry.path(), &dst_path)?;
        }
    }
    Ok(())
}

/// Duplicates a file or directory beside itself using `<stem> copy.<ext>` / `<stem> copy 2.<ext>` naming.
pub fn duplicate_file(path: &str) -> Option<String> {
    let src = Path::new(path);
    let meta = fs::symlink_metadata(src).ok()?;
    let parent = src.parent()?;
    let (stem, ext) = if meta.is_dir() {
        (src.file_name()?.to_string_lossy().into_owned(), String::new())
    } else {
        let s = src.file_stem()?.to_string_lossy().into_owned();
        let e = src
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        (s, e)
    };

    for i in 1..1000 {
        let candidate = if i == 1 {
            parent.join(format!("{stem} copy{ext}"))
        } else {
            parent.join(format!("{stem} copy {i}{ext}"))
        };
        if !candidate.exists() {
            let res = if meta.is_dir() {
                copy_dir_all(src, &candidate)
            } else {
                fs::copy(src, &candidate).map(|_| ())
            };
            res.ok()?;
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

#[derive(Clone, Copy, Debug)]
pub struct RecordedKeyEvent {
    pub vk: u32,
    pub down: bool,
    pub is_extended: bool,
}

pub fn set_hotkey_recording_wake(_wake: Option<Arc<dyn Fn() + Send + Sync>>) {}

pub fn drain_recorded_keys() -> Vec<RecordedKeyEvent> {
    Vec::new()
}

/// Configures chrome for a standalone taskbar/dock app window (like Atlas Settings).
pub fn apply_app_window_chrome(window: &Window, dark: bool, squircle: bool, opaque: bool) {
    apply_window_chrome(window, dark, squircle, opaque);
}

/// Focuses an already-open `atlas-settings` window on Hyprland if present.
pub fn focus_existing_settings_window() -> bool {
    let Some(clients) = hypr_clients() else {
        return false;
    };
    for c in clients {
        if c.class.eq_ignore_ascii_case("atlas-settings")
            || c.title.eq_ignore_ascii_case("Atlas Settings")
        {
            let _ = Command::new("hyprctl")
                .args(["dispatch", "focuswindow", &format!("address:{}", c.address)])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            return true;
        }
    }
    false
}

/// Writes high-DPI 256×256 PNG icons into `~/.local/share/icons/hicolor/256x256/apps/`
/// and a hidden `.desktop` entry for `atlas-settings` so Wayland docks/taskbars show the crisp Atlas icon.
pub fn ensure_linux_desktop_icon(rgba: &[u8], w: u32, h: u32) {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let home = PathBuf::from(home);
    let icon_dir = home.join(".local/share/icons/hicolor/256x256/apps");
    let _ = fs::create_dir_all(&icon_dir);
    let atlas_png = icon_dir.join("atlas.png");
    let settings_png = icon_dir.join("atlas-settings.png");
    if (!atlas_png.exists() || !settings_png.exists())
        && let Some(img) = image::RgbaImage::from_raw(w, h, rgba.to_vec())
    {
        if !atlas_png.exists() {
            let _ = img.save(&atlas_png);
        }
        if !settings_png.exists() {
            let _ = img.save(&settings_png);
        }
    }
    let apps_dir = home.join(".local/share/applications");
    let _ = fs::create_dir_all(&apps_dir);
    let settings_desktop = apps_dir.join("atlas-settings.desktop");
    if !settings_desktop.exists()
        && let Ok(exe) = std::env::current_exe()
    {
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=Atlas Settings\nExec={} --settings\nIcon=atlas-settings\nStartupWMClass=atlas-settings\nNoDisplay=true\n",
            exe.display()
        );
        let _ = fs::write(&settings_desktop, content);
    }
}

// ---------------------------------------------------------------------------
// Window Management (Hyprland / Sway / X11 EWMH)
// ---------------------------------------------------------------------------

use crate::services::window_mgmt::{
    CustomWindowCommand, ScreenRect, WindowAnchor, WindowCommandId, WindowCycling, WindowLayout,
    WindowLayoutEntry, WindowManageError, WindowMgmtConfig, compute_custom_rect,
    compute_proportional_display_rect, compute_target_rect, next_cycle_step, rects_nearly_equal,
};

#[derive(Clone, Copy)]
struct LinuxSavedWindowState {
    rect: ScreenRect,
    was_floating: bool,
}

fn linux_wm_undo() -> &'static Mutex<HashMap<String, Vec<LinuxSavedWindowState>>> {
    static HIST: OnceLock<Mutex<HashMap<String, Vec<LinuxSavedWindowState>>>> = OnceLock::new();
    HIST.get_or_init(|| Mutex::new(HashMap::new()))
}

fn hash_win_id(id: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in id.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn hypr_monitors_work_areas() -> Vec<(i64, ScreenRect)> {
    let Some(out) = run_stdout("hyprctl", &["monitors", "-j"]) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&out) else {
        return Vec::new();
    };
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    let mut res = Vec::new();
    for m in arr {
        let id = m.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let scale = m.get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0).max(0.5);
        let x = m.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let y = m.get("y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let pw = m.get("width").and_then(|v| v.as_f64()).unwrap_or(1920.0);
        let ph = m.get("height").and_then(|v| v.as_f64()).unwrap_or(1080.0);
        let lw = (pw / scale).round() as i32;
        let lh = (ph / scale).round() as i32;
        let reserved = m
            .get("reserved")
            .and_then(|v| v.as_array())
            .map(|r| {
                (
                    r.first().and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    r.get(1).and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    r.get(2).and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    r.get(3).and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                )
            })
            .unwrap_or((0, 0, 0, 0));
        res.push((
            id,
            ScreenRect {
                x: x + reserved.0,
                y: y + reserved.1,
                w: (lw - reserved.0 - reserved.2).max(160),
                h: (lh - reserved.1 - reserved.3).max(120),
            },
        ));
    }
    res.sort_by_key(|(_, r)| (r.x, r.y));
    res
}

fn hypr_target_client(use_previous_window: bool) -> Option<serde_json::Value> {
    if use_previous_window
        && let Ok(g) = prev_hypr_address().lock()
        && let Some(addr) = g.as_ref()
        && let Some(out) = run_stdout("hyprctl", &["clients", "-j"])
        && let Ok(serde_json::Value::Array(arr)) = serde_json::from_str(&out)
        && let Some(c) = arr
            .into_iter()
            .find(|c| c.get("address").and_then(|v| v.as_str()) == Some(addr.as_str()))
    {
        return Some(c);
    }
    let out = run_stdout("hyprctl", &["activewindow", "-j"])?;
    let val = serde_json::from_str::<serde_json::Value>(&out).ok()?;
    let addr = val.get("address").and_then(|v| v.as_str()).unwrap_or("");
    if addr.is_empty() || addr == "0x0" {
        return None;
    }
    let cls = val
        .get("class")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if cls.contains("atlas") {
        return None;
    }
    Some(val)
}

fn hypr_client_rect(c: &serde_json::Value) -> ScreenRect {
    let at = c.get("at").and_then(|v| v.as_array());
    let sz = c.get("size").and_then(|v| v.as_array());
    ScreenRect {
        x: at.and_then(|a| a.first()).and_then(|v| v.as_i64()).unwrap_or(0) as i32,
        y: at.and_then(|a| a.get(1)).and_then(|v| v.as_i64()).unwrap_or(0) as i32,
        w: sz.and_then(|a| a.first()).and_then(|v| v.as_i64()).unwrap_or(800) as i32,
        h: sz.and_then(|a| a.get(1)).and_then(|v| v.as_i64()).unwrap_or(600) as i32,
    }
}

fn hypr_apply_rect(addr: &str, target: ScreenRect, ensure_floating: bool) {
    let sel = format!("address:{addr}");
    if ensure_floating {
        let _ = run_stdout("hyprctl", &["dispatch", "setfloating", &sel]);
    }
    let sz = format!("exact {} {},{sel}", target.w.max(120), target.h.max(80));
    let mv = format!("exact {} {},{sel}", target.x, target.y);
    let _ = run_stdout("hyprctl", &["dispatch", "resizewindowpixel", &sz]);
    let _ = run_stdout("hyprctl", &["dispatch", "movewindowpixel", &mv]);
    let _ = run_stdout("hyprctl", &["dispatch", "focuswindow", &sel]);
}

pub fn active_display_work_size() -> (i32, i32) {
    if is_hyprland() {
        let mons = hypr_monitors_work_areas();
        if let Some((_, r)) = mons.first() {
            return (r.w, r.h);
        }
    }
    (1920, 1040)
}

/// Captures the currently focused external window before Atlas opens (Hyprland).
pub fn capture_foreground_window() {
    if !is_hyprland() {
        return;
    }
    if let Some(out) = run_stdout("hyprctl", &["activewindow", "-j"])
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&out)
    {
        let cls = val
            .get("class")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if cls.contains("atlas") {
            return;
        }
        let addr = val.get("address").and_then(|v| v.as_str()).unwrap_or("");
        if let Ok(mut g) = prev_hypr_address().lock() {
            *g = (!addr.is_empty() && addr != "0x0").then(|| addr.to_string());
        }
    }
}

/// Executes a built-in Window Management command on Hyprland, Sway, or X11.
pub fn execute_window_command(
    cmd: WindowCommandId,
    cfg: &WindowMgmtConfig,
    use_previous_window: bool,
) -> Result<Option<String>, WindowManageError> {
    if is_hyprland() {
        let client = hypr_target_client(use_previous_window)
            .ok_or(WindowManageError::NoFocusedWindow)?;
        let addr = client
            .get("address")
            .and_then(|v| v.as_str())
            .ok_or(WindowManageError::NoFocusedWindow)?
            .to_string();
        let sel = format!("address:{addr}");
        let cur = hypr_client_rect(&client);
        let was_floating = client.get("floating").and_then(|v| v.as_bool()).unwrap_or(false);
        let pinned = client.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false);

        match cmd {
            WindowCommandId::Minimize => {
                let _ = run_stdout("hyprctl", &["dispatch", "movetoworkspacesilent", &format!("special:minimized,{sel}")]);
                return Ok(None);
            }
            WindowCommandId::MinimizeOnThisDisplay => {
                let _ = run_stdout("hyprctl", &["dispatch", "movetoworkspacesilent", &format!("special:minimized,{sel}")]);
                return Ok(Some("Minimized window to special workspace".into()));
            }
            WindowCommandId::ToggleAlwaysOnTop => {
                if !was_floating {
                    let _ = run_stdout("hyprctl", &["dispatch", "setfloating", &sel]);
                }
                let _ = run_stdout("hyprctl", &["dispatch", "pin", &sel]);
                return Ok(Some(if pinned {
                    "Unpinned window".into()
                } else {
                    "Pinned window on top".into()
                }));
            }
            WindowCommandId::Restore => {
                let saved = linux_wm_undo()
                    .lock()
                    .ok()
                    .and_then(|mut m| m.get_mut(&addr).and_then(Vec::pop))
                    .ok_or(WindowManageError::NoPreviousState)?;
                if !saved.was_floating {
                    let _ = run_stdout("hyprctl", &["dispatch", "settiled", &sel]);
                } else {
                    hypr_apply_rect(&addr, saved.rect, true);
                }
                return Ok(None);
            }
            WindowCommandId::MoveToNextDisplay | WindowCommandId::MoveToPreviousDisplay => {
                let mons = hypr_monitors_work_areas();
                if mons.len() <= 1 {
                    return Err(WindowManageError::SingleDisplay);
                }
                let cur_mon = client.get("monitor").and_then(|v| v.as_i64()).unwrap_or(0);
                let cur_idx = mons.iter().position(|(id, _)| *id == cur_mon).unwrap_or(0);
                let dst_idx = if cmd == WindowCommandId::MoveToNextDisplay {
                    (cur_idx + 1) % mons.len()
                } else {
                    (cur_idx + mons.len() - 1) % mons.len()
                };
                if let Ok(mut hist) = linux_wm_undo().lock() {
                    hist.entry(addr.clone()).or_default().push(LinuxSavedWindowState {
                        rect: cur,
                        was_floating,
                    });
                }
                let dst = compute_proportional_display_rect(mons[cur_idx].1, mons[dst_idx].1, cur);
                hypr_apply_rect(&addr, dst, true);
                return Ok(None);
            }
            WindowCommandId::FocusNextAppWindow | WindowCommandId::FocusPreviousAppWindow => {
                let cls = client.get("class").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(out) = run_stdout("hyprctl", &["clients", "-j"])
                    && let Ok(serde_json::Value::Array(arr)) = serde_json::from_str(&out)
                {
                    let same: Vec<String> = arr
                        .iter()
                        .filter(|c| c.get("class").and_then(|v| v.as_str()) == Some(cls))
                        .filter_map(|c| c.get("address").and_then(|v| v.as_str()).map(String::from))
                        .collect();
                    if same.len() > 1 {
                        let idx = same.iter().position(|a| a == &addr).unwrap_or(0);
                        let next = if cmd == WindowCommandId::FocusNextAppWindow {
                            (idx + 1) % same.len()
                        } else {
                            (idx + same.len() - 1) % same.len()
                        };
                        let _ = run_stdout("hyprctl", &["dispatch", "focuswindow", &format!("address:{}", same[next])]);
                        return Ok(None);
                    }
                }
                return Ok(Some("No other window for this app".into()));
            }
            _ => {}
        }

        let mons = hypr_monitors_work_areas();
        let cur_mon = client.get("monitor").and_then(|v| v.as_i64()).unwrap_or(0);
        let cur_idx = mons.iter().position(|(id, _)| *id == cur_mon).unwrap_or(0);
        let mut work = mons
            .get(cur_idx)
            .map(|(_, r)| *r)
            .unwrap_or(ScreenRect { x: 0, y: 0, w: 1920, h: 1040 });

        let step = if cfg.cycling == WindowCycling::CycleDisplays && cmd.is_half_command() {
            if let Some(cand) = compute_target_rect(work, cur, cmd, cfg, 0)
                && rects_nearly_equal(cur, cand, 16)
                && mons.len() > 1
            {
                work = mons[(cur_idx + 1) % mons.len()].1;
            }
            0
        } else {
            next_cycle_step(hash_win_id(&addr), cmd, cfg.cycling)
        };

        let target = compute_target_rect(work, cur, cmd, cfg, step)
            .ok_or(WindowManageError::NoFocusedWindow)?;
        if let Ok(mut hist) = linux_wm_undo().lock() {
            hist.entry(addr.clone()).or_default().push(LinuxSavedWindowState {
                rect: cur,
                was_floating,
            });
        }
        hypr_apply_rect(&addr, target, true);
        return Ok(None);
    }

    // X11 fallback via xdotool / wmctrl
    if command_exists("xdotool") && command_exists("wmctrl") {
        let wid = run_stdout("xdotool", &["getactivewindow"])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or(WindowManageError::NoFocusedWindow)?;
        let work = ScreenRect { x: 0, y: 0, w: 1920, h: 1040 };
        let cur = ScreenRect { x: 100, y: 100, w: 900, h: 640 };
        if cmd == WindowCommandId::ToggleAlwaysOnTop {
            let _ = run_stdout("wmctrl", &["-i", "-r", &wid, "-b", "toggle,above"]);
            return Ok(Some("Toggled always on top".into()));
        }
        if cmd == WindowCommandId::Minimize {
            let _ = run_stdout("xdotool", &["windowminimize", &wid]);
            return Ok(None);
        }
        if let Some(target) = compute_target_rect(work, cur, cmd, cfg, 0) {
            let mvarg = format!("0,{},{},{},{}", target.x, target.y, target.w, target.h);
            let _ = run_stdout("wmctrl", &["-i", "-r", &wid, "-b", "remove,maximized_vert,maximized_horz"]);
            let _ = run_stdout("wmctrl", &["-i", "-r", &wid, "-e", &mvarg]);
            return Ok(None);
        }
    }

    Err(WindowManageError::Unsupported(
        "Window management requires Hyprland or X11 (wmctrl/xdotool)".into(),
    ))
}

pub fn execute_custom_window_command(
    custom: &CustomWindowCommand,
    cfg: &WindowMgmtConfig,
    use_previous_window: bool,
) -> Result<Option<String>, WindowManageError> {
    if is_hyprland() {
        let client = hypr_target_client(use_previous_window)
            .ok_or(WindowManageError::NoFocusedWindow)?;
        let addr = client
            .get("address")
            .and_then(|v| v.as_str())
            .ok_or(WindowManageError::NoFocusedWindow)?
            .to_string();
        let cur = hypr_client_rect(&client);
        let was_floating = client.get("floating").and_then(|v| v.as_bool()).unwrap_or(false);
        let mons = hypr_monitors_work_areas();
        let cur_mon = client.get("monitor").and_then(|v| v.as_i64()).unwrap_or(0);
        let work = mons
            .iter()
            .find(|(id, _)| *id == cur_mon)
            .map(|(_, r)| *r)
            .unwrap_or(ScreenRect { x: 0, y: 0, w: 1920, h: 1040 });
        let target = compute_custom_rect(
            work,
            cur,
            custom.width_pct,
            custom.height_pct,
            custom.offset_x,
            custom.offset_y,
            custom.anchor,
            custom.use_preferred_gaps,
            cfg,
        );
        if let Ok(mut hist) = linux_wm_undo().lock() {
            hist.entry(addr.clone()).or_default().push(LinuxSavedWindowState {
                rect: cur,
                was_floating,
            });
        }
        hypr_apply_rect(&addr, target, true);
        return Ok(None);
    }
    Err(WindowManageError::Unsupported(
        "Custom window commands require Hyprland".into(),
    ))
}

pub fn capture_active_display_layout(name: String) -> Result<WindowLayout, WindowManageError> {
    if !is_hyprland() {
        return Err(WindowManageError::Unsupported(
            "Save Current Layout requires Hyprland on Linux".into(),
        ));
    }
    let mons = hypr_monitors_work_areas();
    let work = mons
        .first()
        .map(|(_, r)| *r)
        .unwrap_or(ScreenRect { x: 0, y: 0, w: 1920, h: 1040 });
    let out = run_stdout("hyprctl", &["clients", "-j"]).ok_or(WindowManageError::NoFocusedWindow)?;
    let arr = serde_json::from_str::<serde_json::Value>(&out)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut entries = Vec::new();
    for c in arr {
        let cls = c.get("class").and_then(|v| v.as_str()).unwrap_or("");
        if cls.is_empty() || cls.to_ascii_lowercase().contains("atlas") {
            continue;
        }
        let r = hypr_client_rect(&c);
        if r.w < 120 || r.h < 100 {
            continue;
        }
        entries.push(WindowLayoutEntry {
            app_name: cls.to_string(),
            launch_target: cls.to_string(),
            exe_hint: cls.to_string(),
            width_pct: Some(((r.w as f32 / work.w as f32) * 100.0).clamp(10.0, 100.0).round()),
            height_pct: Some(((r.h as f32 / work.h as f32) * 100.0).clamp(10.0, 100.0).round()),
            offset_x: (r.x - work.x).clamp(0, work.w),
            offset_y: (r.y - work.y).clamp(0, work.h),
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

pub fn execute_window_layout(
    layout: &WindowLayout,
    cfg: &WindowMgmtConfig,
) -> Result<String, WindowManageError> {
    if !is_hyprland() {
        return Err(WindowManageError::Unsupported(
            "Window Layouts require Hyprland on Linux".into(),
        ));
    }
    let mons = hypr_monitors_work_areas();
    let work = mons
        .first()
        .map(|(_, r)| *r)
        .unwrap_or(ScreenRect { x: 0, y: 0, w: 1920, h: 1040 });
    let out = run_stdout("hyprctl", &["clients", "-j"]).unwrap_or_default();
    let clients = serde_json::from_str::<serde_json::Value>(&out)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut positioned = 0usize;
    for entry in &layout.entries {
        if let Some(c) = clients.iter().find(|c| {
            c.get("class")
                .and_then(|v| v.as_str())
                .is_some_and(|cl| cl.eq_ignore_ascii_case(&entry.app_name) || cl.eq_ignore_ascii_case(&entry.exe_hint))
        }) && let Some(addr) = c.get("address").and_then(|v| v.as_str())
        {
            let cur = hypr_client_rect(c);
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
            hypr_apply_rect(addr, target, true);
            positioned += 1;
        }
    }
    if positioned == 0 {
        Err(WindowManageError::NoFocusedWindow)
    } else {
        Ok(format!("Applied layout \"{}\"", layout.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_hyprland_and_sway_hotkey_specs() {
        assert_eq!(
            format_hypr_bind("Alt+Space"),
            Some(("ALT".into(), "space".into()))
        );
        assert_eq!(
            format_hypr_bind("Ctrl+Shift+V"),
            Some(("CTRL SHIFT".into(), "V".into()))
        );
        assert_eq!(
            format_hypr_bind("Super+F2"),
            Some(("SUPER".into(), "F2".into()))
        );
        assert_eq!(format_hypr_bind("Space"), None);

        assert_eq!(format_sway_bind("Alt+Space"), Some("Mod1+space".into()));
        assert_eq!(
            format_sway_bind("Ctrl+Shift+V"),
            Some("Control+Shift+v".into())
        );
    }

    #[test]
    fn detects_terminal_emulators_for_paste_shortcut() {
        assert!(is_terminal_window(Some("foot"), None));
        assert!(is_terminal_window(Some("com.mitchellh.ghostty"), None));
        assert!(is_terminal_window(None, Some("/usr/bin/kitty")));
        assert!(!is_terminal_window(Some("brave-browser"), Some("/usr/bin/brave")));
    }

    #[test]
    fn quotes_paths_safely_for_compositor_exec() {
        assert_eq!(shell_single_quote("/usr/bin/atlas"), "'/usr/bin/atlas'");
        assert_eq!(
            shell_single_quote("/home/a'b/atlas"),
            "'/home/a'\\''b/atlas'"
        );
    }

    #[test]
    fn detects_password_manager_clipboard_hints() {
        assert!(is_sensitive_clipboard_types("text/plain\nx-kde-passwordManagerHint\n"));
        assert!(is_sensitive_clipboard_types("org.gnome.clipboard.Sensitive\ntext/plain"));
        assert!(is_sensitive_clipboard_types("org.nspasteboard.ConcealedType"));
        assert!(!is_sensitive_clipboard_types("text/plain;charset=utf-8\nUTF8_STRING\n"));
    }
}
