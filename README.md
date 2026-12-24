# Atlas

A native Windows 11 command palette and launcher inspired by **Raycast** and **Tinycast**, built in 100% Rust with a vendored `rust-glass` GPU Liquid Glass renderer, dual-layer DirectComposition + `Windows.UI.Composition` live squircle backdrop blur, and an NTFS USN/MFT + Nucleo file indexing engine.

## Raycast Port Progress

> **Overall Parity:** **48%** (`23` complete · `2` in progress · `25` planned — 50 core Raycast features, excluding AI)
>
> `🟩` Complete (`1.0`) · `🟨` In Progress (`0.5`) · `⬜` Planned (`0.0`)

```text
🟩 🟩 🟩 🟩 🟩 🟩 🟩 🟩 🟩 🟨   Core Launcher & Windowing   (9.5 / 10)
🟩 🟩 🟩 🟩 🟩 🟩 🟩 🟩 🟩 🟩   File Search & Previews      (10  / 10)
🟩 🟩 🟨 ⬜ ⬜ ⬜ ⬜ ⬜ ⬜ ⬜   Productivity & Utilities    (2.5 / 10)
🟩 🟩 ⬜ ⬜ ⬜ ⬜ ⬜ ⬜ ⬜ ⬜   System & Windows Shell      (2   / 10)
⬜ ⬜ ⬜ ⬜ ⬜ ⬜ ⬜ ⬜ ⬜ ⬜   Extensibility & Ecosystem   (0   / 10)
```

<details>
<summary><strong>Detailed Feature Breakdown (50 Tracked Features)</strong></summary>

### 1. Core Launcher & Windowing (`9.5 / 10`)
| # | Status | Feature | Notes |
|---:|:---:|---|---|
| 1 | 🟩 | Global Hotkey & Monitor Placement | `Alt+Space` (`WH_KEYBOARD_LL` + `RegisterHotKey` fallback) on cursor monitor |
| 2 | 🟩 | Fuzzy App Search | Start Menu / `.lnk` / UWP discovery with native Windows shell icons |
| 3 | 🟩 | Frecency Ranking | Usage-weighted ranking persisted locally |
| 4 | 🟩 | GPU Liquid Glass UI | Vendored `rust-glass` (`wgpu` DX12 + WGSL refraction/blur + `cosmic-text`) |
| 5 | 🟩 | Squircle & Rounded Window Modes | GPU-anti-aliased 24pt continuous squircle (`Windows.UI.Composition`) + native Windows 11 Rounded mode |
| 6 | 🟩 | Light / Dark & Glass Tint | Live theme toggle + adjustable glass tint scrim |
| 7 | 🟩 | Compact Bar & EdgeDissolve | Compact pill mode + tuned top/bottom dissolve fade bands |
| 8 | 🟩 | Armed Hover Navigation | Keyboard/wheel disarms mouse hover until pointer moves (no double highlights) |
| 9 | 🟩 | Searchable Actions Menu (`Ctrl+K`) | Scrollable Raycast-style actions menu with live filter, keycap chips, and active shortcut chords |
| 10 | 🟨 | Settings Window | Basic settings implemented (`Ctrl+,`); full Raycast-style Settings revamp planned |

### 2. File Search & Rich Previews (`10 / 10`)
| # | Status | Feature | Notes |
|---:|:---:|---|---|
| 11 | 🟩 | Full-Drive NTFS File Indexer | `atlas-indexer` (NTFS USN/MFT enumeration + parallel walker + `nucleo-matcher`) |
| 12 | 🟩 | Split-Pane File Search (`Tab`) | Recent files/folders on empty query + live search + All Types filter menu |
| 13 | 🟩 | Metadata Information Panel | Hairline-separated Name, Where, Type, Size, Created, Modified table (`Ctrl+Shift+I`) |
| 14 | 🟩 | Wrap-Safe Syntax Code Previews | Per-span wrapped syntax highlighting for code, JSON, Markdown, and text |
| 15 | 🟩 | Native Image & Animated GIF Previews | Async decoding for PNG/JPG/WebP/BMP + timed animated GIF playback & alpha transparency |
| 16 | 🟩 | Native SVG Visual Previews | Anti-aliased `resvg` vector rendering floating cleanly on glass |
| 17 | 🟩 | Inline Video Player | `ffmpeg` + `rodio` inline playback with Liquid Glass Play/Pause, Scrubber, Volume/Mute, Speed, Fullscreen |
| 18 | 🟩 | Picture-in-Picture (PiP) Window | Independent draggable always-on-top floating PiP video window (`atlas --pip`) |
| 19 | 🟩 | Inline Audio Player | Frosted audio card with animated equalizer bars + Liquid Glass scrubber |
| 20 | 🟩 | File Actions Suite | Open, Reveal, Quick Look, Open With, Properties, Copy File (`CF_HDROP`), Copy Name/Path, Duplicate, Delete, Exclude |

### 3. Productivity & Utilities (`2.5 / 10`)
| # | Status | Feature | Notes |
|---:|:---:|---|---|
| 21 | 🟩 | Inline Calculator | Live math expression evaluation in the main search bar |
| 22 | 🟩 | Clipboard History | Background clipboard capture, searchable history view, instant paste |
| 23 | 🟨 | Quicklinks | `Save as Quicklink` (`Ctrl+S`) persisted in `settings.json`; full management UI & `{argument}` placeholders planned |
| 24 | ⬜ | Snippets | Text expansion with dynamic placeholders |
| 25 | ⬜ | Emoji & Symbols Picker | Searchable emoji/glyph grid with skin-tone & frecency |
| 26 | ⬜ | Floating Notes | Persistent scratchpad notes window |
| 27 | ⬜ | Color Picker | Screen eyedropper + HEX/RGB/HSL/OKLCH conversion |
| 28 | ⬜ | Window Management | Snap halves, quarters, thirds, center, maximize, multi-monitor move |
| 29 | ⬜ | Calendar / My Schedule | Upcoming events & quick meeting join |
| 30 | ⬜ | Unit, Currency & Timezone Math | Natural-language conversions in the root bar |

### 4. System Controls & Windows Shell (`2 / 10`)
| # | Status | Feature | Notes |
|---:|:---:|---|---|
| 31 | 🟩 | Core System Actions | Lock Screen, Empty Recycle Bin, Windows Settings |
| 32 | 🟩 | Single-Instance & Tray Lifecycle | Single-instance guard + background hide/summon |
| 33 | ⬜ | Power & Session Commands | Sleep, Hibernate, Restart, Shut Down, Sign Out |
| 34 | ⬜ | Audio & Display Controls | Volume, Mute, Brightness, Audio Output switcher |
| 35 | ⬜ | Process / Task Manager | Search running processes, CPU/RAM stats, end task |
| 36 | ⬜ | App Lifecycle Actions | Quit / Force Quit / Restart / Uninstall installed apps |
| 37 | ⬜ | Custom Hotkeys & Aliases | Per-command global hotkeys and short aliases |
| 38 | ⬜ | Launch at Login | Windows startup registration toggle |
| 39 | ⬜ | Rich Clipboard Types | Images, file drops, color swatches, and pinned items |
| 40 | ⬜ | Fallback Commands & Web Search | Custom fallback search engines when no local match exists |

### 5. Extensibility & Ecosystem (`0 / 10`)
| # | Status | Feature | Notes |
|---:|:---:|---|---|
| 41 | ⬜ | Script Commands | Run local PowerShell, Python, Batch, and Bash scripts |
| 42 | ⬜ | Extension Runtime | Sandboxed extension host & manifest loader |
| 43 | ⬜ | Extension Store | Browse, install, and update community extensions |
| 44 | ⬜ | Custom Themes | User-defined glass palettes and shareable presets |
| 45 | ⬜ | Config Import / Export | Backup and restore settings, quicklinks, and snippets |
| 46 | ⬜ | Deep Links (`atlas://`) | Custom Windows URI protocol for invoking commands |
| 47 | ⬜ | Window Layouts / Workspaces | Save and restore multi-app window arrangements |
| 48 | ⬜ | Browser Bookmarks & History | Search Edge, Chrome, Firefox, and Arc bookmarks/tabs |
| 49 | ⬜ | Developer Integrations | GitHub PRs/issues, local ports, VS Code recent workspaces |
| 50 | ⬜ | Auto-Updater & Installer | Signed MSIX / Winget package & automatic updates |

</details>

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

Every commit and Pull Request that adds, progresses, or changes a feature **must** update the [Raycast Port Progress](#raycast-port-progress) square grid, breakdown table, and overall percentage in this `README.md`. See [AGENTS.md](AGENTS.md) for the exact update rules.

## License

GNU General Public License v3.0 (see [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)).
