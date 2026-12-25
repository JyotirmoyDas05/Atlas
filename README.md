<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/atlas-icon-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/brand/atlas-icon-light.svg" />
    <img alt="Atlas Logo" src="docs/brand/atlas-icon-dark.svg" width="92" height="92" />
  </picture>
</p>

<h1 align="center">Atlas</h1>
<p align="center"><strong>Map Everything. Find Anything.</strong></p>

A native Windows 11 command palette and launcher inspired by **Raycast** and **Tinycast**, built in 100% Rust with a vendored `rust-glass` GPU Liquid Glass renderer, dual-layer DirectComposition + `Windows.UI.Composition` live squircle backdrop blur, and an NTFS USN/MFT + Nucleo file indexing engine.

## Raycast Port Progress

<!-- PROGRESS_SUMMARY:START -->
> **Overall Parity:** **51.3%** (`122` complete · `0` in progress · `116` planned — `238` tracked non-AI Raycast features across `28` modules)*
>
> Interactive map: [Live Progress Map](https://jyotirmoydas05.github.io/Atlas/progress.html) (source of truth: [`docs/progress.json`](docs/progress.json))

<a href="https://jyotirmoydas05.github.io/Atlas/progress.html">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/progress-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/progress-light.svg" />
  <img alt="Atlas Raycast Port Progress: 122/238 complete, 0 in progress (51.3% parity)" src="docs/progress-dark.svg" width="100%" />
</picture>
</a>

<sub>*Tracked denominator covers known non-AI Raycast sub-features declared in <code>docs/progress.json</code>; parity counts Complete as <code>1.0</code>, In Progress as <code>0.5</code>, and Planned as <code>0.0</code>. Regenerate with <code>python tools/progress.py</code>.</sub>

<details>
<summary><strong>Detailed Feature Breakdown (238 Tracked Features across 28 Modules)</strong></summary>

### Large subsystems (`64/106` done · `60.4%`)

| Module | Progress | Done | In Progress | Planned | Summary |
|---|---:|---:|---:|---:|---|
| `FileSearch` | 100% | 27 | 0 | 0 | Full-drive NTFS indexing, split-pane search UI, rich media previews, inline playback, and file actions. |
| `CoreLauncher` | 100% | 19 | 0 | 0 | Windowing, Liquid Glass compositing, app discovery, frecency, and input ergonomics. |
| `WindowMgmt` | 0% | 0 | 0 | 16 | Raycast-style keyboard window snapping, multi-display movement, and saved workspace layouts. |
| `Extensions` | 0% | 0 | 0 | 16 | Sandboxed plugin runtime, declarative UI components, store browser, and developer tooling. |
| `Actions` | 100% | 14 | 0 | 0 | Scrollable, searchable Ctrl+K context action menu with keycap chips and live chord dispatch. |
| `SystemShell` | 28.6% | 4 | 0 | 10 | Windows power, audio, display, startup, and installed app lifecycle controls. |

### Medium modules (`48/74` done · `64.9%`)

| Module | Progress | Done | In Progress | Planned | Summary |
|---|---:|---:|---:|---:|---|
| `Clipboard` | 100% | 17 | 0 | 0 | Unlimited disk-persisted clipboard history with rich types, OpenGraph link previews, filters, and media playback. |
| `Settings` | 100% | 12 | 0 | 0 | Tinycast-ratio multi-tab Liquid Glass Settings window with global search, aliases, hotkeys, appearance, and per-extension panes. |
| `Quicklinks` | 62.5% | 5 | 0 | 3 | Saved URL/file shortcuts with dynamic placeholders and management UI. |
| `Calculator` | 100% | 11 | 0 | 0 | Natural-language math, typed units, live fiat/crypto currencies, timezones & date math, colors, weather, stocks, history, and Settings. |
| `Snippets` | 37.5% | 3 | 0 | 5 | Reusable text snippets with keyword auto-expansion and dynamic placeholders. |
| `Scripts` | 0% | 0 | 0 | 6 | Local script commands in PowerShell, Python, Batch, and Bash/WSL. |
| `Browser` | 0% | 0 | 0 | 6 | Search bookmarks, history, and open tabs across desktop browsers. |
| `DevTools` | 0% | 0 | 0 | 6 | Everyday developer utilities built directly into the launcher. |

### Small features (`10/58` done · `17.2%`)

| Module | Progress | Done | In Progress | Planned | Summary |
|---|---:|---:|---:|---:|---|
| `Emoji` | 100% | 6 | 0 | 0 | Searchable 8-column Windows 11 Fluent color emoji & Unicode symbol grid picker with offline natural-language semantic search. |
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
  - `crates/atlas-app` — Main launcher binary (`atlas`), Liquid Glass UI, media player (`ffmpeg` + `rodio`), preview decoders (`image`, `resvg`, syntax highlighter), floating PiP window, and Win32/WinRT platform integration.
  - `crates/rust-glass` — Vendored GPU Liquid Glass UI framework (`wgpu` DX12 DirectComposition with premultiplied alpha + WGSL refraction/blur/EdgeDissolve shaders + `cosmic-text`).
  - `crates/atlas-indexer` — High-speed NTFS USN/MFT + parallel directory walker + `nucleo-matcher` fuzzy file search engine.
- **Windows 11 Compositing:**
  - **Squircle Mode (Default):** Dual-layer DirectComposition (`wgpu` UI on `topmost = true` + `Windows.UI.Composition` `HostBackdropBrush` → `GaussianBlurEffect` → Direct2D `CompositionGeometricClip` superellipse on `topmost = false`) for true GPU-anti-aliased 24pt squircle corners with 60fps live behind-window blur.
  - **Rounded Mode:** Native Windows 11 DWM Acrylic (`DWMSBT_TRANSIENTWINDOW`) with `DWMWCP_ROUND`.
- **Optional Runtime Dependencies:**
  - `ffmpeg` and `ffprobe` on `PATH` for inline video/audio playback and floating PiP.

## Building & Running

Requires **Rust 1.90+** (Edition 2024) on **Windows 11**.

```powershell
# Run in release mode
cargo run --release --bin atlas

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
