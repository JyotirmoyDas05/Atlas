<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/atlas-icon-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/brand/atlas-icon-light.svg" />
    <img alt="Atlas Logo" src="docs/brand/atlas-icon-dark.svg" width="92" height="92" />
  </picture>
</p>

<h1 align="center">Atlas</h1>
<p align="center"><strong>Map Everything. Find Anything.</strong></p>

A native **Windows 11** and **Linux (Wayland / Hyprland)** command palette and launcher inspired by **Raycast** and **Tinycast**, built in 100% Rust with a vendored `rust-glass` GPU Liquid Glass renderer (`wgpu` DX12 / Vulkan / GLES), native compositor backdrop blur, and an NTFS USN/MFT + parallel walker + Nucleo file indexing engine.

## Raycast Port Progress

<!-- PROGRESS_SUMMARY:START -->
> **Overall Parity:** **59.3%** (`146` complete · `0` in progress · `100` planned — `246` tracked non-AI Raycast features across `28` modules)*
>
> Interactive map: [Live Progress Map](https://jyotirmoydas05.github.io/Atlas/progress.html) (source of truth: [`docs/progress.json`](docs/progress.json))

<a href="https://jyotirmoydas05.github.io/Atlas/progress.html">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/progress-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/progress-light.svg" />
  <img alt="Atlas Raycast Port Progress: 146/246 complete, 0 in progress (59.3% parity)" src="docs/progress-dark.svg" width="100%" />
</picture>
</a>

<sub>*Tracked denominator covers known non-AI Raycast sub-features declared in <code>docs/progress.json</code>; parity counts Complete as <code>1.0</code>, In Progress as <code>0.5</code>, and Planned as <code>0.0</code>. Regenerate with <code>python tools/progress.py</code>.</sub>

<details>
<summary><strong>Detailed Feature Breakdown (246 Tracked Features across 28 Modules)</strong></summary>

### Large subsystems (`85/111` done · `76.6%`)

| Module | Progress | Done | In Progress | Planned | Summary |
|---|---:|---:|---:|---:|---|
| `FileSearch` | 100% | 27 | 0 | 0 | Full-drive NTFS indexing, split-pane search UI, rich media previews, inline playback, and file actions. |
| `CoreLauncher` | 100% | 23 | 0 | 0 | Windowing, Liquid Glass compositing (Windows 11 & Linux/Hyprland), app discovery, frecency, and input ergonomics. |
| `WindowMgmt` | 100% | 17 | 0 | 0 | Raycast-style keyboard window snapping (64 commands), DWM border compensation, gaps, cycling, hotkey presets, custom commands, and saved multi-app layouts. |
| `Extensions` | 0% | 0 | 0 | 16 | Sandboxed plugin runtime, declarative UI components, store browser, and developer tooling. |
| `Actions` | 100% | 14 | 0 | 0 | Scrollable, searchable Ctrl+K context action menu with keycap chips and live chord dispatch. |
| `SystemShell` | 28.6% | 4 | 0 | 10 | Windows power, audio, display, startup, and installed app lifecycle controls. |

### Medium modules (`50/76` done · `65.8%`)

| Module | Progress | Done | In Progress | Planned | Summary |
|---|---:|---:|---:|---:|---|
| `Clipboard` | 100% | 17 | 0 | 0 | Bounded disk-persisted clipboard history (0700/0600, atomic debounced writes) with rich types, OpenGraph link previews, filters, and media playback. |
| `Settings` | 100% | 14 | 0 | 0 | Tinycast-ratio multi-tab Liquid Glass Settings window with global search, aliases, hotkeys, appearance, and per-extension panes. |
| `Quicklinks` | 62.5% | 5 | 0 | 3 | Saved URL/file shortcuts with dynamic placeholders and management UI. |
| `Calculator` | 100% | 11 | 0 | 0 | Natural-language math, typed units, live fiat/crypto currencies, timezones & date math, colors, weather, stocks, history, and Settings. |
| `Snippets` | 37.5% | 3 | 0 | 5 | Reusable text snippets with keyword auto-expansion and dynamic placeholders. |
| `Scripts` | 0% | 0 | 0 | 6 | Local script commands in PowerShell, Python, Batch, and Bash/WSL. |
| `Browser` | 0% | 0 | 0 | 6 | Search bookmarks, history, and open tabs across desktop browsers. |
| `DevTools` | 0% | 0 | 0 | 6 | Everyday developer utilities built directly into the launcher. |

### Small features (`11/59` done · `18.6%`)

| Module | Progress | Done | In Progress | Planned | Summary |
|---|---:|---:|---:|---:|---|
| `Emoji` | 100% | 7 | 0 | 0 | Searchable 8-column color emoji & Unicode symbol grid picker (Fluent on Windows, pango-view on Linux) with offline natural-language semantic search. |
| `Notes` | 0% | 0 | 0 | 4 | Floating scratchpad notes window. |
| `ColorPick` | 0% | 0 | 0 | 4 | Screen eyedropper and color format converter. |
| `Schedule` | 0% | 0 | 0 | 4 | Calendar events and quick meeting join. |
| `TaskMgr` | 0% | 0 | 0 | 4 | Process monitor and task control. |
| `Fallbacks` | 0% | 0 | 0 | 4 | Custom fallback commands and web search. |
| `Themes` | 0% | 0 | 0 | 4 | Custom glass palettes and presets. |
| `Backup` | 100% | 4 | 0 | 0 | Configuration export, selective .atlas.json archive restore, settings.json reveal/reload, and factory reset. |
| `DeepLinks` | 0% | 0 | 0 | 4 | Custom atlas:// URI protocol handler. |
| `Updater` | 0% | 0 | 0 | 4 | Packaging, distribution, and auto-updates. |
| `Contacts` | 0% | 0 | 0 | 4 | Quick people lookup and contact actions. |
| `Translate` | 0% | 0 | 0 | 4 | Inline translation without AI APIs. |
| `Dictionary` | 0% | 0 | 0 | 4 | Offline/online word definitions. |
| `Timers` | 0% | 0 | 0 | 4 | Quick countdown timers and stopwatch. |

</details>
<!-- PROGRESS_SUMMARY:END -->

---

## Architecture & Stack

- **Workspace Crates:**
  - `crates/atlas-app` — Main launcher binary (`atlas`), Liquid Glass UI, media player (`ffmpeg` + `rodio`), preview decoders (`image`, `resvg`, syntax highlighter), floating PiP window, and native Win32/WinRT + Linux Wayland/Hyprland platform backends.
  - `crates/rust-glass` — Vendored GPU Liquid Glass UI framework (`wgpu` DX12 DirectComposition on Windows; Vulkan with automatic OpenGL ES fallback on Linux/Wayland, premultiplied alpha + WGSL refraction/blur/EdgeDissolve shaders + `cosmic-text`).
  - `crates/atlas-indexer` — High-speed NTFS USN/MFT (Windows) and parallel `$HOME` directory walker (Linux) + `nucleo-matcher` fuzzy file search engine.
- **Compositing:**
  - **Windows 11 — Squircle Mode (Default):** Dual-layer DirectComposition (`wgpu` UI on `topmost = true` + `Windows.UI.Composition` `HostBackdropBrush` → `GaussianBlurEffect` → Direct2D `CompositionGeometricClip` superellipse on `topmost = false`) for true GPU-anti-aliased 24pt squircle corners with 60fps live behind-window blur.
  - **Windows 11 — Rounded Mode:** Native Windows 11 DWM Acrylic (`DWMSBT_TRANSIENTWINDOW`) with `DWMWCP_ROUND`.
  - **Linux — Wayland / GNOME / Hyprland:** Native transparent Wayland surface (`app_id: atlas` / `atlas-pip`) with native compositor blur via `ext-background-effect-v1` (GNOME 51+ / Mutter, KDE Plasma 6.7+, Niri) and `org_kde_kwin_blur` fallback, Unix socket IPC (`atlas --toggle`, `atlas --cmd <id>`), XDG `.desktop` app/icon discovery, `wl-paste`/`wl-copy` clipboard integration, and `pango-view` color emoji rasterization.
  - **Opaque Theme:** Optional zero-blur, zero-refraction matte `Dark Opaque` / `Light Opaque` mode (selectable from Settings → Appearance or the main menu) that also clears OS/compositor backdrop blur.
- **Optional Runtime Dependencies:**
  - `ffmpeg` and `ffprobe` on `PATH` for inline video/audio playback, video posters, and floating PiP.
  - On Linux: `wl-clipboard` (`wl-copy`/`wl-paste`), `pango-view` (color emoji), `pdftoppm`/`gs` (PDF thumbnails), `tesseract` (image OCR), and `curl` (OpenGraph & live calculator data).

## Building & Running

Requires **Rust 1.90+** (Edition 2024) on **Windows 11** or **Linux (Wayland / Hyprland)**.

```bash
# Run in release mode
cargo run --release --bin atlas

# Linux / Hyprland keybind toggle & direct command IPC
atlas --toggle
atlas --cmd ClipboardHistory

# Run tests & strict lints
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --lib
```

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Alt + Space` | Toggle Atlas on the monitor under the cursor |
| `Tab` | Jump directly into File Search / trigger Smart AI search in Emoji & Symbols |
| `Ctrl + K` | Open the searchable Liquid Glass Actions menu |
| `Ctrl + P` | Open category/type Filter dropdown in File Search, Clipboard History, and Emoji & Symbols |
| `Ctrl + ,` | Open Atlas Settings |
| `Ctrl + Alt + ,` | Open Settings directly on the active extension's tab |
| `Ctrl + F` | Focus Global Settings Search (inside Atlas Settings) |
| `Ctrl + E` | Edit Custom Keywords (Emoji & Symbols) / Edit Text (Clipboard History) |
| `Ctrl + T` | Skin Tone Variant picker (Emoji & Symbols) / Open in Terminal (File Search) |
| `Ctrl + Shift + I` | Toggle File Search Information Panel |
| `Ctrl + Shift + .` | Toggle hidden files in File Search |
| `Esc` | Clear query / close popup / exit fullscreen / dismiss palette |

## Contributing & Documentation Policy

Every commit and Pull Request that adds, progresses, or changes a feature **must** update [`docs/progress.json`](docs/progress.json) and regenerate the [Raycast Port Progress](#raycast-port-progress) SVG maps, interactive HTML page, and `README.md` summary with `python tools/progress.py`. See [AGENTS.md](AGENTS.md) for details.

## License

GNU General Public License v3.0 (see [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)).
