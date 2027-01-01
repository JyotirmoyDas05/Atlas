# Atlas Engineering Bug & Fix Journal

A chronological, cross-platform log of bugs encountered, root causes, dead-end pitfalls, and **user-verified fixes** across Atlas (Windows & Linux) from Day 1 onward.

---

## How to Use This Journal (Mandatory for Humans & AI Agents)

1. **Read before debugging or porting:** Before investigating a bug, porting a feature between Windows and Linux, or touching sensitive subsystems (`rust-glass`, DirectComposition / Wayland blur, `WH_KEYBOARD_LL` / WM hotkeys, clipboard, file indexer, native dialogs), check this journal first so you reuse proven fixes and avoid repeating failed approaches.
2. **Cross-mark when fixing the same bug on another OS:** Every entry tracks platform status (`Windows` and `Linux`). If you encounter and fix the same issue on the other OS, check its box `[x]`, record the date (`YYYY-MM-DD`), and add a brief platform-specific fix note and file paths under that entry.
3. **Append new bugs sequentially:** Whenever a new bug is discovered and verified fixed, append a new entry at the bottom with the next sequential ID (`BUG-NNN`), date, subsystem, platform status, symptom, root cause, pitfalls to avoid (if any), verified fix, and key files.

---

## Era 1: Early Foundation (C++ / Qt 6 + Rust Indexer) — 2026-08-30 to 2026-08-31

### BUG-001 — NTFS root directory `.` self-parenting in MFT enumeration
- **Date:** 2026-08-30
- **Area:** Indexer (`FSCTL_ENUM_USN_DATA`)
- **Platform Status:**
  - [x] **Windows** (`2026-08-30`) — Fixed in `usn.rs`
  - [ ] **Linux** — N/A (Linux uses parallel directory walker in `walker.rs`)
- **Symptom:** Path resolution for every indexed NTFS entry broke when walking parent references.
- **Root Cause:** The NTFS volume root MFT record is named `.` and lists itself as its own parent.
- **Verified Fix:** Mapped the root MFT record directly to the volume root entry instead of treating it as a child named `.`.
- **Key Files:** `crates/atlas-indexer/src/usn.rs`

### BUG-002 — Startup icon cache wiped on every launch (~9s → 0.9s)
- **Date:** 2026-08-30
- **Area:** App Discovery / Startup Performance
- **Platform Status:**
  - [x] **Windows** (`2026-08-30`) — Fixed; preserved in Rust rewrite via on-demand `ShellIconCache`
  - [x] **Linux** (`2026-12-26`) — On-demand `linux_icons.rs` cache does not wipe on startup
- **Symptom:** Cold startup took ~9 seconds on every launch.
- **Root Cause:** `AppSearchService` deleted the entire icon cache directory on startup even though the extractor already skipped cached icons.
- **Verified Fix:** Stopped clearing the icon cache on startup; in the Rust rewrite, separated fast metadata scanning from on-demand icon rasterization.
- **Key Files:** `crates/atlas-app/src/platform/shell_icons.rs`, `crates/atlas-app/src/platform/linux_icons.rs`

### BUG-003 — ~50ms keystroke latency from over-eager math evaluation & uncapped results
- **Date:** 2026-08-31
- **Area:** Calculator / Root Search Performance
- **Platform Status:**
  - [x] **Windows** (`2026-08-31`) — Fixed in Qt prototype; Rust calculator is pure-Rust & sub-millisecond
  - [x] **Linux** (`2026-12-26`) — Shares pure-Rust calculator & capped search
- **Symptom:** Typing hyphenated queries like `atlas-indexer` lagged ~50ms per keystroke.
- **Root Cause:** Constructing a fresh `QJSEngine` per keystroke and matching any query containing `-` or `+` even without digits; returning uncapped app lists during active queries.
- **Verified Fix:** Required digits/valid math tokens before evaluating, reused evaluator state, and capped active query results. (In the Rust rewrite, replaced `QJSEngine` with a native Rust parser in `services/calculator/math.rs`.)
- **Key Files:** `crates/atlas-app/src/services/calculator/math.rs`, `crates/atlas-app/src/ui/palette.rs`

### BUG-004 — Console / PowerShell window flashing on every Windows launch
- **Date:** 2026-08-31
- **Area:** Build / Windowing
- **Platform Status:**
  - [x] **Windows** (`2026-08-31`) — Fixed via `WIN32_EXECUTABLE` (Qt) and `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` (Rust)
  - [ ] **Linux** — N/A
- **Symptom:** Launching `atlas.exe` flashed a black console/PowerShell window before Atlas appeared.
- **Root Cause:** Executable was linked with the Windows console subsystem instead of the GUI subsystem.
- **Verified Fix:** Set GUI subsystem (`WIN32_EXECUTABLE` in CMake; `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` in Rust `main.rs`).
- **Key Files:** `crates/atlas-app/src/main.rs`

### BUG-005 — `Alt+Space` dead low-level hook & missing single-instance guard
- **Date:** 2026-08-31
- **Area:** Global Hotkey / Process Lifecycle
- **Platform Status:**
  - [x] **Windows** (`2026-08-31`) — Single-instance guard + `RegisterHotKey` fallback alongside `WH_KEYBOARD_LL`
  - [x] **Linux** (`2026-12-26`) — Unix domain socket IPC (`$XDG_RUNTIME_DIR/atlas.sock`) + `atlas --toggle`
- **Symptom:** Pressing `Alt+Space` intermittently failed to invoke Atlas and opened the active window's Windows system menu instead.
- **Root Cause:** Windows silently uninstalls a `WH_KEYBOARD_LL` hook if its callback exceeds the system timeout (~300ms), and multiple instances could race with competing hooks.
- **Verified Fix:** Added a single-instance guard (second launch signals primary instance to toggle and exits) and registered a `RegisterHotKey` fallback alongside `WH_KEYBOARD_LL` so `WM_HOTKEY` still toggles Atlas if Windows drops the hook.
- **Key Files:** `crates/atlas-app/src/main.rs`, `crates/atlas-app/src/platform/win32.rs`, `crates/atlas-app/src/platform/linux.rs`

---

## Era 2: 100% Rust & `rust-glass` Liquid Glass Revamp — 2026-12-24

### BUG-006 — `rust-glass` alpha banding & partial-damage transparent clear artifacts
- **Date:** 2026-12-24
- **Area:** Liquid Glass / `rust-glass` / DirectComposition
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed (`Rgba16Float`, `REPLACE` clear pipeline, `DxgiFromVisual`, `PreMultiplied`)
  - [x] **Linux** (`2026-12-26`) — Shares `rust-glass` `Rgba16Float` + premultiplied blur pipeline
- **Symptom:** Banding on anti-aliased transparent rounded corners and corrupt alpha during partial-damage clears/blurs.
- **Root Cause:** `rust-glass` used `SCENE_FORMAT = Rgb10a2Unorm` (only 2-bit alpha), lacked a `REPLACE`-blend clear pipeline for transparent tiles, and didn't configure `DxgiFromVisual` with `CompositeAlphaMode::PreMultiplied`.
- **Verified Fix:** Switched `SCENE_FORMAT` to `Rgba16Float` with `ColorWrites::ALL`, added a `REPLACE`-blend `clear_pipe` for partial-damage clears, preserved premultiplied alpha in `blur.wgsl`, and enabled `Dx12SwapchainKind::DxgiFromVisual` + `CompositeAlphaMode::PreMultiplied`.
- **Key Files:** `crates/rust-glass/src/app.rs`, `crates/rust-glass/src/gpu/mod.rs`, `crates/rust-glass/src/gpu/blur.wgsl`

### BUG-007 — Generic `.lnk` app icons & phantom top-right Windows close (`×`) button
- **Date:** 2026-12-24
- **Area:** App Icons / Shell Integration / Window Chrome
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed via `FOLDERID_AppsFolder` + `IShellItemImageFactory` + on-demand COM STA worker
  - [x] **Linux** (`2026-12-26`) — Equivalent XDG `.desktop` + icon theme `Inherits=` + `resvg` loader in `linux_icons.rs`
- **Symptom:** App icons looked like generic boxes / `.lnk` shortcut overlays, and a phantom top-right Windows `×` close button appeared on the borderless window.
- **Root Cause:** Initial scanner did not extract high-DPI Shell/UWP bitmaps via `IShellItemImageFactory`; synchronous icon extraction also slowed startup.
- **Pitfall to Avoid:** Never run synchronous shell icon extraction during app metadata scan — it stalls startup. Always stream icons off-main via an on-demand worker and un-premultiply BGRA → straight RGBA.
- **Verified Fix:** Built two-pass metadata + on-demand COM STA `ShellIconCache` using `FOLDERID_AppsFolder` + `IShellItemImageFactory::GetImage(64×64, SIIGBF_RESIZETOFIT | SIIGBF_ICONONLY)` and `SHGetImageList(SHIL_EXTRALARGE)`. Removed the phantom close button in `win32.rs`.
- **Key Files:** `crates/atlas-app/src/platform/shell_icons.rs`, `crates/atlas-app/src/platform/win32.rs`, `crates/atlas-app/src/services/apps.rs`

### BUG-008 — Static Liquid Glass buttons & popups (missing `rust-glass` physics)
- **Date:** 2026-12-24
- **Area:** Liquid Glass / Interactions / Popups
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `rust-glass` widgets
- **Symptom:** Floating circle, action capsule, and popups looked flat/static instead of reacting like Liquid Glass.
- **Root Cause:** First pass drew static `p.glass(&g)` shapes without `PressEffect`, `SpringRect`, or `rust_glass::widgets::popup`.
- **Verified Fix:** Wired `PressEffect::update` + `gel.apply(&mut g)` (elastic swell, rubber-band stretch, `light_bend`, refraction boost), morphing `popup` (`SpringRect` + `Material::REGULAR → THICK` + `forming_blur`), and `Spring`-gliding row selection highlight.
- **Key Files:** `crates/atlas-app/src/ui/palette.rs`, `crates/rust-glass/src/widgets/popup.rs`

### BUG-009 — `Alt+Space` stopped reopening Atlas after hiding
- **Date:** 2026-12-24
- **Area:** Hotkeys / Window Visibility / Event Loop
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed via `App::on_wake` + `std::time::Instant` grace timer
  - [x] **Linux** (`2026-12-26`) — Shares `App::on_wake` via `rust-glass`
- **Symptom:** After hiding Atlas (`set_visible(false)`), pressing `Alt+Space` no longer reopened the window.
- **Root Cause:** On Windows, a hidden `winit` window never receives `WM_PAINT` / `RedrawRequested`, so `Waker::wake()` never ran `AtlasApp::update()` to process the toggle flag. Also, the focus-loss grace timer used `ctx.time`, which froze while hidden.
- **Verified Fix:** Added `App::on_wake(&mut self, ctx: &mut Context)` in `rust-glass` called directly inside `HostEvent::Wake` along with `run_commands(el)` so `HostCommand::Show` executes while hidden. Switched the blur-dismiss grace timer to `std::time::Instant`.
- **Key Files:** `crates/rust-glass/src/app.rs`, `crates/atlas-app/src/ui/palette.rs`, `crates/atlas-app/src/platform/win32.rs`

### BUG-010 — Flat grey background instead of live Windows 11 Acrylic blur
- **Date:** 2026-12-24
- **Area:** Liquid Glass / DWM / Acrylic
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed (`with_no_redirection_bitmap(true)` + `WM_NCACTIVATE` forwarding + `DWMSBT_TRANSIENTWINDOW`)
  - [x] **Linux** (`2026-12-26`) — Wayland `ext-background-effect-v1` / KWin blur + Opaque fallback in `linux_blur.rs` (PR #5)
- **Symptom:** Main panel rendered as uniform flat gray (`#2C2C2C`) with zero behind-window blur.
- **Root Cause:**
  1. `chrome_subclass_proc` returned `LRESULT(1)` on `WM_NCACTIVATE` instead of forwarding to `DefWindowProcW(..., WPARAM(1), LPARAM(-1))`, permanently locking DWM Acrylic into its solid inactive fallback gray.
  2. `winit 0.30`'s `.with_transparent(true)` calls legacy `DwmEnableBlurBehindWindow` unless `.with_no_redirection_bitmap(true)` is set, conflicting with modern DWM backdrop blur.
- **Pitfalls to Avoid:**
  - Returning `LRESULT(1)` directly on `WM_NCACTIVATE` permanently kills DWM active blur.
  - Always kill stale background `atlas.exe` release instances before taking verification screenshots.
- **Verified Fix:** Added `.with_no_redirection_bitmap(true)` in `rust-glass`, forwarded `WM_NCACTIVATE` properly (see BUG-011 for `DefSubclassProc` order), applied `DWMSBT_TRANSIENTWINDOW`, and tuned scrim opacity.
- **Key Files:** `crates/rust-glass/src/app.rs`, `crates/atlas-app/src/platform/win32.rs`, `crates/atlas-app/src/theme.rs`

### BUG-011 — Click-outside failed to dismiss window & `Esc` stopped working
- **Date:** 2026-12-24
- **Area:** Window Focus / Input / Win32 Chrome Subclass
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed (`DefSubclassProc` called first on `WM_NCACTIVATE`)
  - [ ] **Linux** — Monitor Wayland compositor focus-loss behavior across Hyprland/GNOME/KDE
- **Symptom:** Clicking outside Atlas left it open on screen, and `Esc` did nothing until clicking back inside the search bar.
- **Root Cause:** Intercepting `WM_NCACTIVATE` without calling `DefSubclassProc` prevented `winit` from updating its internal `is_active` state, so `WM_KILLFOCUS` never emitted `WindowEvent::Focused(false)`.
- **Pitfall to Avoid:** Forwarding `WM_NCACTIVATE` straight to `DefWindowProcW` fixes DWM blur (BUG-010) but breaks `winit` focus tracking. Always call `DefSubclassProc` **first**.
- **Verified Fix:** Called `DefSubclassProc` first on `WM_NCACTIVATE`, then kept `DefWindowProcW(..., WPARAM(1), LPARAM(-1))` when active so both `Focused(false)` dismissal and vibrant Acrylic work together.
- **Key Files:** `crates/atlas-app/src/platform/win32.rs`

### BUG-012 — Scrolled list colliding visually with header search bar (`EdgeDissolve`)
- **Date:** 2026-12-24
- **Area:** Scrolling / Mask Shader / Visual Polish
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `common.wgsl` + `palette.rs`
- **Symptom:** Scrolled rows bled visually behind the search input and bottom bar.
- **Root Cause:** Missing/under-tuned scroll-driven alpha dissolve gradient at viewport edges.
- **Verified Fix:** Ported 6-stop piecewise `EdgeDissolve` into `rust-glass` mask shader (`common.wgsl`, `paint.rs`), tuned to top band `86pt` (`0.04` mid-alpha) and bottom band `84pt` (`0.12` mid-alpha).
- **Key Files:** `crates/rust-glass/src/gpu/common.wgsl`, `crates/rust-glass/src/paint.rs`, `crates/atlas-app/src/ui/palette.rs`

### BUG-013 — Low-quality built-in command icons & generic fallback font
- **Date:** 2026-12-24
- **Area:** Iconography / Typography
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares bundled `SF Pro Display` + `nucleo_icons.rs`
- **Symptom:** Built-in command icons looked undersized/flat compared to native app icons, and default system fonts looked plain.
- **Root Cause:** Simple placeholder tiles lacked visual weight; `SF Pro Display` was not bundled or prioritized.
- **Verified Fix:** Built a 64×64 supersampled 4-layer Nucleo-style frosted-glass vector rasterizer (`nucleo_icons.rs`) matching native `24×24` icon weight, and bundled `SF-Pro-Display-{Regular,Medium,Semibold,Bold}.otf` via `include_bytes!`.
- **Key Files:** `crates/atlas-app/src/ui/nucleo_icons.rs`, `crates/rust-glass/src/text.rs`, `crates/atlas-app/assets/fonts/`

### BUG-014 — `Tab` key did nothing & ugly Windows fallback arrow glyphs
- **Date:** 2026-12-24
- **Area:** File Search / Keyboard Input / Typography
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed (`ctx.capture_tab = false` + vector keycap arrows)
  - [x] **Linux** (`2026-12-26`) — Shares `rust-glass` + `palette.rs`
- **Symptom:** Pressing `Tab` never opened File Search; Unicode `↵` and `⇥` rendered with inconsistent OS fallback fonts; search icon was undersized.
- **Root Cause:** `rust-glass`'s `Context::begin_frame()` unconditionally consumed `Key::Tab` for widget focus cycling before `AtlasApp::update()` saw it.
- **Verified Fix:** Added `ctx.capture_tab = false` in `rust-glass` (`AtlasApp::setup`) so `Tab` cycles **Launcher → File Search → Clipboard History → Launcher**; replaced Unicode `↵`/`⇥` in `draw_keycap` with crisp geometric vector strokes; scaled header search icon to `21.5pt`.
- **Key Files:** `crates/rust-glass/src/context.rs`, `crates/atlas-app/src/ui/palette.rs`

### BUG-015 — Popup menus missing keycap chips & ignoring shortcut chords while open
- **Date:** 2026-12-24
- **Area:** Popups / Actions Menu / Keyboard Shortcuts
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `palette.rs`
- **Symptom:** Popup menus showed plain text shortcuts instead of keycap chips, and pressing displayed chords while a popup was open did nothing.
- **Root Cause:** Popup rows rendered plain text, and `handle_keyboard` didn't dispatch shortcut chords when `any_popup_open(ctx)` was true.
- **Verified Fix:** Added `draw_popup_row` with rounded keycap chips + vector arrows, and wired `take_shortcut_chord` inside `handle_keyboard` while popups are open.
- **Key Files:** `crates/atlas-app/src/ui/palette.rs`

### BUG-016 — Rust 2024 reserved `gen` keyword & missing `Win32_System_Registry` feature gate
- **Date:** 2026-12-24
- **Area:** Build / Compilation
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shared Rust 2024 fix (`gen` → `epoch`)
- **Symptom:** Build failed on identifier `gen` (reserved keyword in Rust 2024) and missing `windows` crate `Win32_System_Registry` feature.
- **Root Cause:** Edition 2024 reserves `gen`; registry APIs require explicit feature opt-in.
- **Verified Fix:** Renamed `gen` → `epoch` and enabled `Win32_System_Registry` in `crates/atlas-app/Cargo.toml`.
- **Key Files:** `crates/atlas-app/Cargo.toml`, `crates/atlas-app/src/platform/media_player.rs`

### BUG-017 — Clicking video preview Play opened external player instead of inline playback
- **Date:** 2026-12-24
- **Area:** Media Preview / Video & Audio Playback
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Built inline `ffmpeg` + `rodio` (WASAPI) player
  - [x] **Linux** (`2026-12-26`) — Verified `ffmpeg` + `rodio` (ALSA/PipeWire), fixed `ffprobe -i` & epoch race in `media_player.rs`
- **Symptom:** Clicking Play on a video preview launched the OS external player instead of playing inline.
- **Root Cause:** Initial video preview only extracted a static poster and shell-opened the file on Play.
- **Verified Fix:** Implemented `media_player.rs` using `ffprobe` + `ffmpeg` + `rodio` for inline video/audio playback with seek, volume/mute, speed (`0.5×`–`2×`), auto-stop on hide/switch, fullscreen, and audio equalizer card.
- **Key Files:** `crates/atlas-app/src/platform/media_player.rs`, `crates/atlas-app/src/ui/palette.rs`

### BUG-018 — Fullscreen video Play/Pause glitched (double-toggle / hit collisions)
- **Date:** 2026-12-24
- **Area:** Media Preview / Fullscreen Overlay / Widget IDs
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `palette.rs`
- **Symptom:** Clicking Play/Pause in Fullscreen Preview glitched or double-toggled.
- **Root Cause:** While the fullscreen overlay (`Order::Modal`) was open, the underlying split-pane inline media bar (`Order::Content`) still rendered with identical widget `Id`s (`media_play`, `media_scrub`), causing ID collisions.
- **Pitfall to Avoid:** Never render two active overlays with overlapping widget IDs; skip underlying controls and add a modal input blocker.
- **Verified Fix:** Skipped rendering the inline media bar while `preview_fullscreen` is true, scoped control IDs (`"inline"` vs `"fs"`), and added `fs_modal_blocker`.
- **Key Files:** `crates/atlas-app/src/ui/palette.rs`

### BUG-019 — Floating Picture-in-Picture (`--pip`) delayed first-frame render
- **Date:** 2026-12-24
- **Area:** Media Preview / Picture-in-Picture
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed PiP waker timing + `start_window_drag` + `position_bottom_right`
  - [x] **Linux** (`2026-12-26`) — Wired `window.drag_window()` on Wayland + `position_bottom_right` via `hyprctl`/winit
- **Symptom:** Initial PiP launched an external player; after creating the floating Liquid Glass PiP window, decoded video frames didn't paint immediately.
- **Root Cause:** PiP window waker timing didn't wake the UI loop as frames decoded.
- **Verified Fix:** Built independent `atlas --pip <path> [--pos <secs>]` window and fixed waker notification so decoded frames present immediately.
- **Key Files:** `crates/atlas-app/src/ui/pip.rs`, `crates/atlas-app/src/main.rs`, `crates/atlas-app/src/platform/win32.rs`

### BUG-020 — White border box & clipped edges around SVG and transparent PNG previews
- **Date:** 2026-12-24
- **Area:** Media Preview / SVG & Alpha Rendering
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `preview_media.rs` + `palette.rs`
- **Symptom:** `.svg` and transparent `.png` previews sat inside a bordered box with clipped outer edges.
- **Root Cause:** `decode_svg` rasterized tightly to `viewBox` without padding, and `palette.rs` wrapped all preview images in a bordered card.
- **Verified Fix:** Added breathing margin around SVG `viewBox` in `decode_svg`, detected alpha transparency (`has_transparency`), and skipped card background/border/clipping for SVGs and transparent images.
- **Key Files:** `crates/atlas-app/src/platform/preview_media.rs`, `crates/atlas-app/src/ui/palette.rs`

### BUG-021 — Scrolled Actions popup clipped bottom item behind `"Search for actions..."`
- **Date:** 2026-12-24
- **Area:** Actions Popup / Scroll Math
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `palette.rs`
- **Symptom:** Scrolling down in `Ctrl+K` Actions partially hid the bottom highlighted row behind the pinned search input.
- **Root Cause:** Scroll clamping ignored `9pt` section divider heights alongside `34pt` row heights.
- **Verified Fix:** Added exact `action_row_y_range` accounting for both row and divider heights.
- **Key Files:** `crates/atlas-app/src/ui/palette.rs`

### BUG-022 — Double-highlighted rows during keyboard navigation & scroll
- **Date:** 2026-12-24
- **Area:** List Interaction / Hover State
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `palette.rs`
- **Symptom:** Navigating with `↑`/`↓` or scrolling left a second row highlighted under the stationary mouse cursor.
- **Root Cause:** Hover remained armed during keyboard navigation and wheel scroll.
- **Verified Fix:** Implemented `hover_armed` + `disarm_pointer` across main list and all popups; keyboard input or wheel scroll disarms hover until the pointer moves `> 3pt`.
- **Key Files:** `crates/atlas-app/src/ui/palette.rs`

### BUG-023 — Squircle mode rectangular corners / grey & black corner triangles
- **Date:** 2026-12-24
- **Area:** Liquid Glass / Window Shape / DirectComposition
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed via Dual-layer DirectComposition (`DCompTopmost` + `SquircleBackdrop` + `CompositionGeometricClip`)
  - [x] **Linux** (`2026-12-26`) — Wayland compositors clip transparently via surface alpha + `ext-background-effect-v1` / compositor rounded blur rules
- **Symptom:** Squircle mode left outer corners at Windows' `8px` radius, or produced sharp grey/black corner triangles and lost live blur.
- **Root Cause:** On Windows 11, `DWMSBT_TRANSIENTWINDOW`, `ACCENT_ENABLE_ACRYLICBLURBEHIND`, and `DwmEnableBlurBehindWindow` all ignore `SetWindowRgn` and paint a sharp rectangular backdrop.
- **Pitfalls to Avoid (3 failed approaches):**
  1. `CreatePolygonRgn` + `SetWindowRgn` over `DWMSBT_TRANSIENTWINDOW`: DWM ignores GDI regions and paints grey corner triangles.
  2. `DWMSBT_NONE` + static desktop snapshot blurred in `rust-glass`: loses live behind-window blur, shifts tint, and leaves black corner pixels.
  3. Reverting both modes to `DWMWCP_ROUND`: removes artifacts but breaks true Squircle outer corners.
- **Verified Fix:** Dual-layer DirectComposition + `Windows.UI.Composition`:
  1. Attach `wgpu` swapchain to `topmost = true` DirectComposition target (`DCompTopmost` in `rust-glass`).
  2. Attach `SquircleBackdrop` to `CreateDesktopWindowTarget(hwnd, false)` with `DWMWA_USE_HOSTBACKDROPBRUSH` + `CreateHostBackdropBrush()` → D2D1 `GaussianBlurEffect` (`30px`, `BorderMode::Hard`), clipped via `CompositionGeometricClip` backed by a D2D superellipse (`n = 2.83`) rebuilt on `WM_SIZE`.
  3. Clear `WS_THICKFRAME` and set `DwmExtendFrameIntoClientArea(0)` in Squircle mode; restore them in Rounded mode.
- **Key Files:** `crates/rust-glass/src/app.rs`, `crates/atlas-app/src/platform/win32.rs`, `crates/atlas-app/src/theme.rs`

### BUG-024 — GitHub Pages initial build failure & diverged local/remote `main`
- **Date:** 2026-12-24
- **Area:** CI / GitHub Pages / Git
- **Platform Status:**
  - [x] **Windows** (`2026-12-24`) — Fixed (`docs/.nojekyll`, `docs/index.html`)
  - [x] **Linux** (`2026-12-24`) — Repo-wide fix
- **Symptom:** GitHub Pages `pages build and deployment` failed via Jekyll, and API-pushed commits caused local/remote `main` SHA divergence on identical trees.
- **Root Cause:** Jekyll ran on `docs/` without `.nojekyll`; mixing local commits with GitHub API commits created parallel SHAs.
- **Verified Fix:** Added `docs/.nojekyll` and `docs/index.html` redirecting `/Atlas/` → `progress.html`.
- **Key Files:** `docs/.nojekyll`, `docs/index.html`, `tools/progress.py`

---

## Era 3: Clipboard, Feedback, Emoji, Settings & Calculator Overhaul — 2026-12-25

### BUG-025 — Clipboard empty state layout & long text clipping past window width
- **Date:** 2026-12-25
- **Area:** Clipboard History UI
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `palette.rs` & `nucleo_icons.rs`
- **Symptom:** Empty clipboard state was unpolished and long entries/filenames clipped abruptly past the split divider or window edge.
- **Root Cause:** Split divider stayed visible when empty, and list text rendered without pixel-width truncation.
- **Verified Fix:** Added `render_empty_results_illustration(dark)`, hid split divider when empty to center across full panel, and added width-measured `truncate_to_width()` with `…`.
- **Key Files:** `crates/atlas-app/src/ui/nucleo_icons.rs`, `crates/atlas-app/src/ui/palette.rs`

### BUG-026 — Blurry OpenGraph link previews & hidden media downscalers
- **Date:** 2026-12-25
- **Area:** OpenGraph / Media Previews / GPU Rendering
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `opengraph.rs` (curl backend), `preview_media.rs`, `media_player.rs`, `shape.wgsl`
- **Symptom:** `og:image` link previews, images, SVGs, GIFs, and videos rendered noticeably softer than Raycast on HiDPI displays.
- **Root Cause:** Double downscaling (`opengraph.rs` `640×400 Triangle` → `preview_media.rs` `480×300 Triangle`), video downscaled to `480×300 fast_bilinear`, SVGs capped at `420×260`, GIFs at `640×400`.
- **Pitfall to Avoid:** Raising resolution only in the fetcher has no effect if `preview_media.rs` still caps/downscales with `Triangle`.
- **Verified Fix:** Raised static images & posters to `1920×1200` (`Lanczos3`), video to `1280×720` (`lanczos`), SVGs to `1280×800`, GIFs to `960×600` (`CatmullRom`), favicons to `64×64` (`Lanczos3`), added `-0.5` mipmap LOD bias for `IMAGE` quads in `shape.wgsl`, and bumped OG cache suffix to `_og_hd.png`.
- **Key Files:** `crates/atlas-app/src/services/opengraph.rs`, `crates/atlas-app/src/platform/preview_media.rs`, `crates/atlas-app/src/platform/media_player.rs`, `crates/rust-glass/src/gpu/shape.wgsl`

### BUG-027 — Thin/tiny typography & cramped `Information` metadata panels
- **Date:** 2026-12-25
- **Area:** Typography / GPU Text Shader / Metadata Panels
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `shape.wgsl` + `palette.rs` + `rust-glass`
- **Symptom:** Text appeared thin and tiny compared to Raycast, especially in File Search & Clipboard `Information` panels.
- **Root Cause:** `swash` rasterization lacks CoreText/DirectWrite light-on-dark stem darkening, and metadata rows used `11.0pt Regular` at `22pt` row height.
- **Verified Fix:** Added perceptual stem darkening (`pow(cov, 0.80)`) in `shape.wgsl`; upgraded app-wide weights to `Medium`/`Semibold` (rows `14.0pt Medium`, metadata `12.5pt Medium` at `26pt` height, `rust-glass` defaults to `Weight::Medium`).
- **Key Files:** `crates/rust-glass/src/gpu/shape.wgsl`, `crates/atlas-app/src/ui/palette.rs`, `crates/rust-glass/src/ui.rs`, `crates/rust-glass/src/widgets/toggle.rs`

### BUG-028 — Feedback dropdown highlight stuck on first item & missing click-outside dismiss
- **Date:** 2026-12-25
- **Area:** Send Feedback Form (`Select` Dropdowns)
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `feedback.rs`
- **Symptom:** Opening a feedback dropdown highlighted the first item instead of the active value, and clicking outside didn't close the popover.
- **Root Cause:** `dropdown_selected` wasn't initialized from the active value on open, hover competed with keyboard focus, and outside clicks weren't intercepted.
- **Verified Fix:** Initialized `dropdown_selected` to active index, added armed pointer tracking, and intercepted outside clicks to dismiss the popover cleanly.
- **Key Files:** `crates/atlas-app/src/ui/feedback.rs`

### BUG-029 — `Include Atlas Logs` overlapping footer buttons & static switch
- **Date:** 2026-12-25
- **Area:** Send Feedback Form Layout & Toggle
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `feedback.rs`
- **Symptom:** Expanding `Bug Report` conditional dropdowns pushed `Include Atlas Logs` on top of the `Cancel` / `Submit Feedback` footer, and its switch had no animation.
- **Root Cause:** Form body did not clip/scroll independently of the footer, and used a hand-drawn static switch.
- **Verified Fix:** Clipped scrollable form body to `0..footer_y`, pinned footer on `Order::Bar`, and replaced the static switch with `rust_glass::Toggle`.
- **Key Files:** `crates/atlas-app/src/ui/feedback.rs`

### BUG-030 — Native file picker opening behind `HWND_TOPMOST` Atlas window
- **Date:** 2026-12-25
- **Area:** Send Feedback / Win32 Native File Dialogs
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed (`set_main_window_topmost(false)` before `Show`, restore after)
  - [x] **Linux** (`2026-12-26`) — `zenity`/`kdialog` async dialogs in `linux.rs` (verify floating/pin behavior on Hyprland/GNOME)
- **Symptom:** Clicking to attach files or save-as opened File Explorer behind Atlas; clicking File Explorer couldn't raise it above Atlas.
- **Root Cause:** Atlas remained `HWND_TOPMOST` while `IFileOpenDialog` / `IFileSaveDialog` ran.
- **Pitfall to Avoid:** Do not hide Atlas or leave `HWND_TOPMOST` enabled during `dialog.Show(None)`.
- **Verified Fix:** Call `set_main_window_topmost(false)` right before `dialog.Show(None)` and `restore_main_window_after_dialog()` on close.
- **Key Files:** `crates/atlas-app/src/platform/win32.rs`

### BUG-031 — Click-outside dismiss permanently stuck after cancelling file picker
- **Date:** 2026-12-25
- **Area:** Send Feedback / Window Blur Dismissal
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Always invokes dialog completion callback in `linux.rs`
- **Symptom:** After cancelling the file attachment dialog and leaving Feedback, clicking outside Atlas stopped dismissing the launcher completely.
- **Root Cause:** `pick_feedback_files_dialog` only invoked `on_done(out)` when `!out.is_empty()`, leaving `file_dialog_open` permanently `true` on cancel and disabling `dismiss_on_blur`.
- **Pitfall to Avoid:** Never gate a modal-open flag reset on non-empty dialog results; always run the completion callback on cancel.
- **Verified Fix:** Always invoke `on_done(out)` on dialog close/cancel, scoped the `file_dialog_open` blur-dismiss guard strictly to `SendFeedback` mode, and added a 500ms focus-restore grace window.
- **Key Files:** `crates/atlas-app/src/platform/win32.rs`, `crates/atlas-app/src/ui/palette.rs`, `crates/atlas-app/src/ui/feedback.rs`

### BUG-032 — Emoji semantic search hallucinations & ranking errors (`"psst"`, `"yoyo"`, `"embarassed Melting"`)
- **Date:** 2026-12-25
- **Area:** Emoji Picker / Zero-Model Semantic Search
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed + regression test `regression_psst_yoyo_and_embarrassed_melting`
  - [x] **Linux** (`2026-12-26`) — Shares `services/emoji.rs`
- **Symptom:** `"psst"` matched `Japanese Post Office`; `"yoyo"` returned noisy family emojis in Standard and empty in Smart Search; `"embarassed Melting"` leaked food/hot-springs emojis.
- **Root Cause:** Edit-distance ≤ 1 ran on short 4-char tokens (`psst` ≈ `post`), hyphenated names (`Yo-yo`) weren't collapsed, subsequence fuzzy matching crossed word boundaries, and `"melt"` expanded to noisy `"hot"`.
- **Verified Fix:** Restricted typo fallback to tokens ≥ 5 chars with matching first letter, added 45+ interjection/slang entries, indexed hyphen/underscore-collapsed forms, scoped subsequence matching to single words, removed `"hot"` from `"melt"`, added emotion-face domain prior + relative score cutoff (`≥ 28%`).
- **Key Files:** `crates/atlas-app/src/services/emoji.rs`

### BUG-033 — Emoji Actions popup keycap overflow & generic header placeholder
- **Date:** 2026-12-25
- **Area:** Emoji Picker Actions Popup
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `palette.rs`
- **Symptom:** `"Paste and Keep Window Open"` collided with its `[Ctrl][Shift][↵]` keycaps, and the popup header showed `"Search Emoji & Symbols"` instead of the highlighted emoji's name.
- **Root Cause:** Popup width was too narrow and `draw_popup_row_at` didn't reserve keycap width before truncating labels.
- **Verified Fix:** Widened Actions popup to `332pt`, measured keycaps first before truncating titles, and displayed the selected emoji's name in the header.
- **Key Files:** `crates/atlas-app/src/ui/palette.rs`

### BUG-034 — Full-screen dim shortcut recorder modal overshadowing Settings UI
- **Date:** 2026-12-25
- **Area:** Settings UI / Hotkey Recorder
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed (inline anchored popover + `set_hotkey_recording`)
  - [x] **Linux** (`2026-12-26`) — Shares `settings_view.rs` + `set_hotkey_recording` in `linux.rs`
- **Symptom:** Clicking a hotkey field dimmed the entire window with a heavy centered modal instead of an inline anchored popover.
- **Root Cause:** Modal overlay design without anchoring or live hook pausing.
- **Verified Fix:** Built a compact `292×136` popover anchored directly to the clicked hotkey button with emerald success / crimson conflict gradients and paused the global hook during capture.
- **Key Files:** `crates/atlas-app/src/ui/settings_view.rs`, `crates/atlas-app/src/platform/win32.rs`

### BUG-035 — Root Search alias & hotkey chips visually indistinguishable / stacked
- **Date:** 2026-12-25
- **Area:** Root Search Rows
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `palette.rs`
- **Symptom:** Aliases stacked vertically, hotkeys weren't shown inline, and after inline placement alias pills looked identical to hotkey keycaps.
- **Root Cause:** Both tags used bordered rounded rectangles with tight spacing.
- **Verified Fix:** Single-line layout `[Icon] Title [Muted Subtitle] [alias]   [Ctrl][A] Kind`: borderless soft slate capsule for aliases (`9pt` gap) vs recessed dark bordered physical keycaps for hotkeys (`12pt` gap).
- **Key Files:** `crates/atlas-app/src/ui/palette.rs`

### BUG-036 — Calculator `% of` early-return bug (`"45 is what % of 200"`)
- **Date:** 2026-12-25
- **Area:** Natural Language Calculator (`math.rs`)
- **Platform Status:**
  - [x] **Windows** (`2026-12-25`) — Fixed
  - [x] **Linux** (`2026-12-26`) — Shares `math.rs`
- **Symptom:** `"45 is what % of 200"` and `"45 as % of 200"` returned `None`.
- **Root Cause:** In `try_percent_phrases`, `lower.find("% of ")` ran before `" is what % of "` / `" as % of "`, called `eval_scalar("45 is what")`, and short-circuited via `?` before reaching the proper branch.
- **Pitfall to Avoid:** Always match longer/more-specific natural-language separators before shorter substrings like `"% of "` when using `str::find` + `?`.
- **Verified Fix:** Reordered specific percentage phrase branches ahead of generic `"% of "`.
- **Key Files:** `crates/atlas-app/src/services/calculator/math.rs`

---

## Era 4: Linux Parity, Multi-DE Polish, Standalone Settings & Extended Hotkeys — 2026-12-26 to 2026-12-27

### BUG-037 — Linux `wgpu` failing to find a GPU when Vulkan ICD is missing
- **Date:** 2026-12-26
- **Area:** GPU / Rendering / Linux
- **Platform Status:**
  - [ ] **Windows** — N/A (DX12 primary)
  - [x] **Linux** (`2026-12-26`) — Fixed (added `"gles"` feature to `wgpu` + GL fallback in `rust-glass/src/gpu/mod.rs`)
- **Symptom:** On Arch Linux hosts with Mesa installed but without `vulkan-intel` / `vulkan-radeon`, `vulkaninfo` failed with `vkEnumeratePhysicalDevices failed` and `wgpu` could not create an adapter.
- **Root Cause:** `rust-glass` only enabled `wgpu`'s `"vulkan"` backend and `desc.backends = wgpu::Backends::PRIMARY`, excluding OpenGL ES (`Backends::GL`).
- **Verified Fix:** Added `"gles"` alongside `"vulkan"` in `crates/rust-glass/Cargo.toml` and fell back to `Backends::GL` when `Backends::PRIMARY` finds no adapter (keeping Vulkan preferred when present).
- **Key Files:** `crates/rust-glass/Cargo.toml`, `crates/rust-glass/src/gpu/mod.rs`

### BUG-038 — `atlas-indexer` hardcoded `\` path separator & cross-OS clippy `-D warnings` regressions
- **Date:** 2026-12-26 (Linux) / 2026-12-27 (Windows)
- **Area:** Indexer / Cross-Platform Compilation
- **Platform Status:**
  - [x] **Linux** (`2026-12-26`) — Fixed `MAIN_SEPARATOR` in `engine.rs`, gated `FILE_ATTRIBUTE_REPARSE_POINT` in `walker.rs`
  - [x] **Windows** (`2026-12-27`) — Fixed `unused_mut` on `prefixes` in `walker.rs` and `#[cfg(unix)]`-gated `BufRead`/`BufReader` in `clipboard.rs` after PR #4 & PR #5 merges
- **Symptom:** Indexed paths on Linux contained Windows backslashes (`\`); merging Linux PRs caused `cargo clippy --workspace --all-targets -- -D warnings` to fail on Windows due to Unix-only imports/`mut`.
- **Root Cause:** `FileIndex::path` hardcoded `path.push('\\')`; conditional `#[cfg(unix)]` blocks left unused imports/bindings on Windows.
- **Pitfall to Avoid:** Whenever adding `#[cfg(unix)]` or `#[cfg(windows)]` logic, gate its imports and mutable bindings with matching `#[cfg(...)]` or `#[cfg_attr(...)]` so `-D warnings` passes on both OSes.
- **Verified Fix:** Switched `engine.rs` to `std::path::MAIN_SEPARATOR`, gated `BufRead`/`BufReader` under `#[cfg(unix)]` in `clipboard.rs`, and added `#[cfg_attr(not(unix), allow(unused_mut))]` on `prefixes` in `walker.rs`.
- **Key Files:** `crates/atlas-indexer/src/engine.rs`, `crates/atlas-indexer/src/walker.rs`, `crates/atlas-app/src/services/clipboard.rs`

### BUG-039 — Duplicate `Settings` entries (`Windows Settings` vs OS `Settings`) & split search ranking
- **Date:** 2026-12-27
- **Area:** Root Search / Commands / Cross-Platform Naming
- **Platform Status:**
  - [x] **Windows** (`2026-12-27`) — Fixed
  - [x] **Linux** (`2026-12-27`) — Shares `commands.rs` + `palette.rs`
- **Symptom:** Typing `"sett"` showed separate `Applications` (`Settings`) and `Commands` (`Windows Settings`, `Atlas Settings`) sections with duplicate OS settings and Windows-only naming.
- **Root Cause:** Built-in commands used hardcoded `"Atlas Settings"` / `"Windows Settings"` labels, didn't deduplicate against discovered OS `Settings`, and active search kept Apps and Commands in separate sections.
- **Verified Fix:** Renamed to `Settings` (`Atlas` subtext) and `Settings` (`System` subtext), deduplicated built-in `WindowsSettings` when a native OS `Settings` app is discovered, and merged active search (`!q.is_empty()`) across Apps & Commands into a unified relevance-ranked `Results` section (`Settings Atlas` #1, OS `Settings` #2).
- **Key Files:** `crates/atlas-app/src/services/commands.rs`, `crates/atlas-app/src/ui/palette.rs`

### BUG-040 — Hotkey conflict raw `app:` IDs, broken error message & out-of-bounds popover/toast text
- **Date:** 2026-12-27
- **Area:** Settings UI / Hotkey Recorder / Toast HUD
- **Platform Status:**
  - [x] **Windows** (`2026-12-27`) — Fixed
  - [x] **Linux** (`2026-12-27`) — Shares `settings.rs`, `settings_view.rs`, `palette.rs`
- **Symptom:** Hotkey conflict messages overflowed outside the `292pt` popover border, exposed raw `shell:AppsFolder\...` IDs, and showed broken strings like `"Already used by Modifier key required"`.
- **Root Cause:** `HotkeyFeedback::Conflict` always prepended `"Already used by "` even to validation errors, `find_hotkey_conflict` returned raw storage keys, and popover/toast text drew without width clamping.
- **Verified Fix:** Added `find_hotkey_conflict_resolved` (maps `app:`/`cmd:` keys to friendly titles), stored full `message` in `HotkeyFeedback::Conflict`, added pixel-width-aware `layout_fitted_text` for popover lines, and clamped `draw_toast_hud` text to window width.
- **Key Files:** `crates/atlas-app/src/services/settings.rs`, `crates/atlas-app/src/ui/settings_view.rs`, `crates/atlas-app/src/ui/palette.rs`

### BUG-041 — Calculator showing `"Offline rates"` on Linux & Windows
- **Date:** 2026-12-27
- **Area:** Calculator / Live Currency & Crypto Rates
- **Platform Status:**
  - [x] **Windows** (`2026-12-27`) — Fixed
  - [x] **Linux** (`2026-12-27`) — Shares `currency.rs` + `opengraph.rs` curl transport
- **Symptom:** Currency conversions frequently showed `"Offline rates"` on Linux and intermittently on Windows.
- **Root Cause:** Rates were only fetched lazily on first currency query, used a single fiat/crypto endpoint with no fallback, and failed fetches weren't retried cleanly.
- **Verified Fix:** Added eager startup warm-up in `AtlasApp::new`, multi-endpoint fallbacks (Fiat: `open.er-api.com` → jsDelivr `fawazahmed0/currency-api` → `frankfurter.app`; Crypto: CoinGecko → Coinbase `v2/exchange-rates`), 30-minute TTL, 10-second retry cooldown, and `"Updating live rates…"` live status.
- **Key Files:** `crates/atlas-app/src/services/calculator/currency.rs`, `crates/atlas-app/src/ui/palette.rs`

### BUG-042 — Search bar missing cursor & arrow-key mid-string editing
- **Date:** 2026-12-27
- **Area:** Search Input / Keyboard Editing
- **Platform Status:**
  - [x] **Windows** (`2026-12-27`) — Fixed
  - [x] **Linux** (`2026-12-27`) — Shares `palette.rs`
- **Symptom:** Left/Right arrow keys did nothing in the search bar; editing the middle of a query required backspacing everything up to that point.
- **Root Cause:** Search query was append/pop-only with no cursor index (`query_cursor`) or arrow/Home/End/Delete handling.
- **Verified Fix:** Added `query_cursor: usize` with `Left`/`Right`/`Ctrl+Left`/`Ctrl+Right`/`Home`/`End`/`Delete`/`Ctrl+Delete`/`Backspace`/`Ctrl+Backspace`, mid-string character insertion, click-to-position, and exact measured caret rendering.
- **Key Files:** `crates/atlas-app/src/ui/palette.rs`

### BUG-043 — Standalone Settings window vanishing from Windows Taskbar on Minimize
- **Date:** 2026-12-27
- **Area:** Standalone Settings Window / Win32 Taskbar / Scrollbar Layout
- **Platform Status:**
  - [x] **Windows** (`2026-12-27`) — Fixed & live-verified (`SW_MINIMIZE` → `Alive=True, Vis=True, Iconic=True`, `SW_RESTORE` → `Iconic=False`)
  - [ ] **Linux** — Needs verification on Hyprland / GNOME / KDE when minimizing `atlas --settings`
- **Symptom:** Clicking the Minimize (`−`) button in the standalone Atlas Settings window (`atlas --settings`) made the app vanish completely from the Windows Taskbar.
- **Root Cause (2-part):**
  1. `winit` created `decorations: false` windows with `WS_POPUP` (no `WS_CAPTION`) and `apply_app_window_chrome` briefly touched `WS_EX_TOOLWINDOW`.
  2. **Actual fatal cause:** Minimizing shrank `body_rect.height()` so `track_h` became `24.0`, triggering a Rust panic (`min > max: 28.0 > 24.0`) at `f32::clamp(28.0, track_h)` in `settings_view.rs`, silently crashing the Settings process!
- **Pitfall to Avoid:** Always check `stderr` / process exit status on minimize — a silent UI layout panic (`clamp(min, max)` when window size collapses to `0×0` or tiny iconic bounds) looks identical to a taskbar-style bug!
- **Verified Fix:** Guarded scrollbar math (`body_rect.height() > 40.0` and `track_h.max(28.0)` in `settings_view.rs`), early-returned in `settings_window.rs` when `window.is_minimized() == Some(true)` or logical size `< 100×100`, and split `apply_window_chrome_impl(..., taskbar_app: bool)` in `win32.rs` to clear `WS_POPUP` and set `WS_CAPTION | WS_MINIMIZEBOX | WS_SYSMENU` + `WS_EX_APPWINDOW` (`WM_NCCALCSIZE = 0` keeps it frameless).
- **Key Files:** `crates/atlas-app/src/ui/settings_view.rs`, `crates/atlas-app/src/ui/settings_window.rs`, `crates/atlas-app/src/platform/win32.rs`

### BUG-044 — `Glass Tint` slider in General Settings having no visual effect
- **Date:** 2026-12-27
- **Area:** Settings / Theme / Glass Scrim
- **Platform Status:**
  - [x] **Windows** (`2026-12-27`) — Fixed
  - [x] **Linux** (`2026-12-27`) — Shares `theme.rs` + `palette.rs`
- **Symptom:** Moving the `Glass Tint` slider in Settings → General saved the value but produced zero visible change in the launcher or settings glass opacity.
- **Root Cause:** `PaletteTokens::panel_scrim()` and `squircle_scrim()` returned hardcoded alpha values and never read `settings.glass_tint`.
- **Verified Fix:** Added `glass_tint: f32` and `PaletteTokens::with_glass_tint(...)` so `panel_scrim()` and `squircle_scrim()` scale frost opacity live in real time.
- **Key Files:** `crates/atlas-app/src/theme.rs`, `crates/atlas-app/src/ui/palette.rs`, `crates/atlas-app/src/ui/settings_window.rs`

### BUG-045 — Hotkey Recorder OS/app interference & `WH_KEYBOARD_LL` leaving modifiers stuck down system-wide
- **Date:** 2026-12-27
- **Area:** Global Hotkeys / `WH_KEYBOARD_LL` / Hotkey Recorder
- **Platform Status:**
  - [x] **Windows** (`2026-12-27`) — Fixed & user-verified
  - [ ] **Linux** — Wayland compositors isolate key capture; verify `settings_view.rs` extended key recording (Copilot/F23, L/R Super, F1–F24, Numpad, CapsLock) under Hyprland/GNOME
- **Symptom:**
  1. Initial issue: Recording hotkeys like `Copilot` (`Win+Shift+F23`), `Alt+Space`, or `Win+...` in standalone `atlas --settings` was intercepted by Windows Shell or Raycast before `winit` received the keys.
  2. Regression from first hook fix: After closing the recorder, `Alt+Tab` hung waiting for mouse clicks, typing in other apps got swallowed, and random apps (e.g., Antigravity IDE) spawned unexpectedly.
- **Root Cause:**
  1. Standalone `atlas --settings` had no low-level keyboard hook, so Windows Shell / other launchers captured global chords first.
  2. The first `record_hook_proc` implementation swallowed **`WM_KEYUP` / `WM_SYSKEYUP`** and modifier key-downs (`Alt`/`Ctrl`/`Shift`), leaving Windows' internal `GetAsyncKeyState` modifier flags **permanently stuck down** even after unhooking!
- **Pitfall to Avoid (CRITICAL on Windows `WH_KEYBOARD_LL`):**
  - **NEVER swallow `WM_KEYUP` or `WM_SYSKEYUP`** in any `WH_KEYBOARD_LL` hook — always return `CallNextHookEx` on key-up so Windows releases modifier state cleanly.
  - During hotkey recording, **never swallow `Ctrl`/`Alt`/`Shift` key-downs or `Alt+Tab`**; only swallow `LWin`/`RWin` (to prevent Start Menu) and non-modifier main key-downs.
  - Always unhook via `Drop` as well as on popover close so a crash or window close can never leave a hook active.
- **Verified Fix:** Updated both `record_hook_proc` and `keyboard_hook_proc` in `win32.rs` to always pass through `WM_KEYUP`/`WM_SYSKEYUP`, pass through `Ctrl`/`Alt`/`Shift` key-downs and `Alt+Tab`, only swallow `LWin`/`RWin` and non-modifier key-downs while recording, and added a `Drop` unhook guard on `SettingsWindowApp`.
- **Key Files:** `crates/atlas-app/src/platform/win32.rs`, `crates/atlas-app/src/ui/settings_window.rs`, `crates/atlas-app/src/ui/settings_view.rs`, `crates/rust-glass/src/input.rs`

### BUG-046 — Window Management moving a stale background window instead of the active foreground app (and missing `WM_GETMINMAXINFO` check)
- **Date:** 2027-01-01
- **Area:** Window Management / Foreground Window Tracking / Win32
- **Platform Status:**
  - [x] **Windows** (`2027-01-01`) — Fixed via `EVENT_SYSTEM_FOREGROUND` (`SetWinEventHook`) + pre-show `capture_foreground_window()` + `WM_GETMINMAXINFO` size-constraint check
  - [x] **Linux** (`2027-01-01`) — Added pre-show `capture_foreground_window()` in `linux.rs`
- **Symptom:** Running a Window Management command while focused on one app (e.g. T3 Code) moved a stale background window (e.g. Brave Browser) instead, and windows whose minimum track size prevented fitting a quarter/sixth did not fail with `"Focused window is not resizable"`.
- **Root Cause:**
  1. `HostCommand::Show` in `rust-glass/src/app.rs` called `window.set_visible(true)` and `window.focus_window()` **before** invoking `window_shown`, so `GetForegroundWindow()` inside `force_foreground_focus_hwnd` already returned Atlas's own HWND (`fg == hwnd`), leaving `PREV_FOREGROUND_HWND` frozen on the first window ever seen at launch.
  2. `is_window_resizable` only checked `WS_THICKFRAME` and did not query `WM_GETMINMAXINFO` (`ptMinTrackSize` / `ptMaxTrackSize`) before resizing.
- **Pitfall to Avoid:** Never rely solely on `window_shown` to capture the previous foreground window — by then `winit` has already focused Atlas. Track foreground switches continuously via `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` and capture before `ctx.show_window()`.
- **Verified Fix:** Installed `SetWinEventHook(EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)` on the hotkey message-loop thread, added `capture_foreground_window()` before `ctx.show_window()` and inside `keyboard_hook_proc` / `WM_HOTKEY`, cleared `PREV_FOREGROUND_HWND` when the desktop/taskbar is focused, and added `check_can_resize_to` querying `SendMessageTimeoutW(WM_GETMINMAXINFO)` before un-maximizing or moving windows.
- **Key Files:** `crates/atlas-app/src/platform/win32.rs`, `crates/atlas-app/src/platform/linux.rs`, `crates/atlas-app/src/ui/palette.rs`
