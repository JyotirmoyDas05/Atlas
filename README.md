# Atlas

A native Windows 11 command palette and launcher inspired by **Raycast** and **Tinycast**, built in 100% Rust with a vendored `rust-glass` GPU Liquid Glass renderer, dual-layer DirectComposition + `Windows.UI.Composition` live squircle backdrop blur, and an NTFS USN/MFT + Nucleo file indexing engine.

## Raycast Port Progress

<!-- PROGRESS_SUMMARY:START -->
> **Overall Parity:** **36.8%** (`80` complete · `2` in progress · `138` planned — `220` tracked non-AI Raycast features across `28` modules)*
>
> Interactive map: [Live Progress Map](https://jyotirmoydas05.github.io/Atlas/progress.html) (source of truth: [`docs/progress.json`](docs/progress.json))

<a href="https://jyotirmoydas05.github.io/Atlas/progress.html">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/progress-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/progress-light.svg" />
  <img alt="Atlas Raycast Port Progress: 80/220 complete, 2 in progress (36.8% parity)" src="docs/progress-dark.svg" width="100%" />
</picture>
</a>

<sub>*Tracked denominator covers known non-AI Raycast sub-features declared in <code>docs/progress.json</code>; parity counts Complete as <code>1.0</code>, In Progress as <code>0.5</code>, and Planned as <code>0.0</code>. Regenerate with <code>python tools/progress.py</code>.</sub>

<details>
<summary><strong>Detailed Feature Breakdown (220 Tracked Features across 28 Modules)</strong></summary>

### Large subsystems (`57/102` done · `55.9%`)

| Module | Progress | Done | In Progress | Planned | Summary |
|---|---:|---:|---:|---:|---|
| `FileSearch` | 100% | 24 | 0 | 0 | Full-drive NTFS indexing, split-pane search UI, rich media previews, inline playback, and file actions. |
| `CoreLauncher` | 88.9% | 16 | 0 | 2 | Windowing, Liquid Glass compositing, app discovery, frecency, and input ergonomics. |
| `WindowMgmt` | 0% | 0 | 0 | 16 | Raycast-style keyboard window snapping, multi-display movement, and saved workspace layouts. |
| `Extensions` | 0% | 0 | 0 | 16 | Sandboxed plugin runtime, declarative UI components, store browser, and developer tooling. |
| `Actions` | 100% | 14 | 0 | 0 | Scrollable, searchable Ctrl+K context action menu with keycap chips and live chord dispatch. |
| `SystemShell` | 21.4% | 3 | 0 | 11 | Windows power, audio, display, startup, and installed app lifecycle controls. |

### Medium modules (`23/62` done · `38.7%`)

| Module | Progress | Done | In Progress | Planned | Summary |
|---|---:|---:|---:|---:|---|
| `Clipboard` | 70% | 7 | 0 | 3 | Background clipboard history capture, pinning, filtering, and rich content support. |
| `Settings` | 85% | 8 | 1 | 1 | Preferences UI, appearance controls, corner style modes, and per-command customization. |
| `Quicklinks` | 31.2% | 2 | 1 | 5 | Saved URL/file shortcuts with dynamic placeholders and management UI. |
| `Calculator` | 75% | 6 | 0 | 2 | Inline math evaluator with scientific functions, radix literals, and natural conversions. |
| `Snippets` | 0% | 0 | 0 | 8 | Reusable text snippets with keyword auto-expansion and dynamic placeholders. |
| `Scripts` | 0% | 0 | 0 | 6 | Local script commands in PowerShell, Python, Batch, and Bash/WSL. |
| `Browser` | 0% | 0 | 0 | 6 | Search bookmarks, history, and open tabs across desktop browsers. |
| `DevTools` | 0% | 0 | 0 | 6 | Everyday developer utilities built directly into the launcher. |

### Small features (`0/56` done · `0%`)

| Module | Progress | Done | In Progress | Planned | Summary |
|---|---:|---:|---:|---:|---|
| `Emoji` | 0% | 0 | 0 | 4 | Searchable emoji & symbol grid picker. |
| `Notes` | 0% | 0 | 0 | 4 | Floating scratchpad notes window. |
| `ColorPick` | 0% | 0 | 0 | 4 | Screen eyedropper and color format converter. |
| `Schedule` | 0% | 0 | 0 | 4 | Calendar events and quick meeting join. |
| `TaskMgr` | 0% | 0 | 0 | 4 | Process monitor and task control. |
| `Fallbacks` | 0% | 0 | 0 | 4 | Custom fallback commands and web search. |
| `Themes` | 0% | 0 | 0 | 4 | Custom glass palettes and presets. |
| `Backup` | 0% | 0 | 0 | 4 | Configuration export and restore. |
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
| `Tab` | Jump directly into full-drive File Search |
| `Ctrl + K` | Open the searchable Liquid Glass Actions menu |
| `Ctrl + ,` | Open Atlas Settings |
| `Ctrl + Shift + I` | Toggle File Search Information Panel |
| `Ctrl + Shift + .` | Toggle hidden files in File Search |
| `Esc` | Clear query / close popup / exit fullscreen / dismiss palette |

## Contributing & Documentation Policy

Every commit and Pull Request that adds, progresses, or changes a feature **must** update [`docs/progress.json`](docs/progress.json) and regenerate the [Raycast Port Progress](#raycast-port-progress) SVG maps, interactive HTML page, and `README.md` summary with `python tools/progress.py`. See [AGENTS.md](AGENTS.md) for details.

## License

GNU General Public License v3.0 (see [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)).
