//! Tinycast-inspired Liquid Glass Command Palette with native Windows Shell icons,
//! frecency ranking, Compact Bar mode, live Liquid Glass Settings, and authentic
//! rust-glass PressEffect + morphing Liquid Glass popups.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_indexer::SearchHit;
use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::paint::Feather;
use rust_glass::prelude::*;
use rust_glass::widgets::popup::{popup, popup_presence, popup_progress};
use rust_glass::widgets::press::PressEffect;
use rust_glass::{Painter, Waker};

use crate::platform::SystemActionKind;
use crate::platform::media_player::{InlineMediaPlayer, format_duration};
use crate::platform::preview_media::{MediaKind, MediaPreviewCache, PreviewMedia};
#[cfg(windows)]
use crate::platform::shell_icons::ShellIconCache;
use crate::services::apps::{AppEntry, fuzzy_score};
use crate::services::calculator::{self, CalcResult};
use crate::services::clipboard::{ClipboardEntry, ClipboardStore};
use crate::services::commands::{BuiltinCommand, BuiltinCommandId, builtin_commands};
use crate::services::file_search::{FilePreviewData, FileSearchFilter, split_parent_folder};
use crate::services::frecency::FrecencyStore;
use crate::services::settings::{AtlasSettings, CornerStyle, QuicklinkEntry};
use crate::theme::{
    BOTTOM_BAR_HEIGHT, CLIPBOARD_LIST_WIDTH, COMPACT_HEIGHT, HEADER_HEIGHT, LIST_INSET_X,
    MENU_BUTTON_SIZE, MENU_WIDTH, PANEL_HEIGHT, PANEL_WIDTH, PaletteTokens, ROW_HEIGHT,
    SECTION_HEADER_HEIGHT, WINDOW_RADIUS,
};
use crate::ui::nucleo_icons;

const SF_PRO_REGULAR: &[u8] = include_bytes!("../../assets/fonts/SF-Pro-Display-Regular.otf");
const SF_PRO_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/SF-Pro-Display-Medium.otf");
const SF_PRO_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/SF-Pro-Display-Semibold.otf");
const SF_PRO_BOLD: &[u8] = include_bytes!("../../assets/fonts/SF-Pro-Display-Bold.otf");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteMode {
    Root,
    FileSearch,
    ClipboardHistory,
    Settings,
}

#[derive(Clone)]
enum PaletteItemKind {
    Calculator(CalcResult),
    App(AppEntry),
    Command(BuiltinCommand),
    File(SearchHit),
    Clipboard(ClipboardEntry),
}

#[derive(Clone)]
struct PaletteItem {
    id: String,
    title: String,
    subtitle: String,
    kind_label: String,
    fallback_icon: Icon,
    tint_index: usize,
    native_icon_key: Option<String>,
    kind: PaletteItemKind,
}

#[derive(Clone, Debug)]
enum RowEntry {
    Section(String),
    Item(usize),
}

#[derive(Clone, Debug)]
struct ContextAction {
    title: String,
    shortcut: &'static str,
    icon: Icon,
    destructive: bool,
    starts_section: bool,
    effect: ActionEffect,
}

#[derive(Clone, Debug)]
enum ActionEffect {
    RunPrimary,
    CopyText(String),
    CopyFile(String),
    RevealInExplorer(String),
    QuickLook,
    OpenWith(String),
    ShowProperties(String),
    ToggleHiddenFiles,
    ToggleInfoPanel,
    NavigateDown,
    SaveQuicklink(String, String),
    DuplicateFile(String),
    MoveToTrash(String),
    IndexFilesInfo,
    ExcludeFromIndex(String),
    SelectFileFilter(FileSearchFilter),
    SetPlaybackSpeed(f32),
    TogglePreviewFullscreen,
    OpenPictureInPicture,
    ToggleMediaMute,
    TogglePinClipboard(u64),
    DeleteClipboard(u64),
    ClearUnpinnedClipboard,
    OpenMode(PaletteMode),
    ToggleCompactMode,
    ToggleTheme,
    ToggleCornerStyle,
    Quit,
}

struct ToastHud {
    message: String,
    icon: Icon,
    until: f64,
}

const MENU_POPUP_KEY: &str = "atlas_main_menu_popup";
const ACTIONS_POPUP_KEY: &str = "atlas_actions_popup";
const FILTER_POPUP_KEY: &str = "atlas_file_filter_popup";
const MEDIA_OVERFLOW_POPUP_KEY: &str = "atlas_media_overflow_popup";

pub struct AtlasApp {
    data_dir: PathBuf,
    settings: AtlasSettings,
    frecency: FrecencyStore,

    mode: PaletteMode,
    compact_collapsed: bool,
    current_window_height: f32,

    query: String,
    selected: usize,
    scroll_offset: f32,
    scroll_target: f32,
    selection_y: Spring,
    selection_h: Spring,
    popover_selected: usize,
    action_search: String,
    action_scroll: f32,
    hover_armed: bool,
    disarm_pointer: Option<Vec2>,

    // Shared background state
    apps: Arc<Mutex<Vec<AppEntry>>>,
    commands: Vec<BuiltinCommand>,
    clipboard: ClipboardStore,
    #[cfg(windows)]
    shell_icons: ShellIconCache,
    toggle_requested: Arc<AtomicBool>,
    visible: bool,
    pending_chrome_sync: bool,
    suppress_blur_until: Instant,

    // GPU-uploaded native Windows Shell icons (key -> ImageId)
    gpu_icons: HashMap<String, ImageId>,
    outlined_folder_img: Option<ImageId>,
    outlined_file_img: Option<ImageId>,

    // File Search filter + cached metadata/preview for the selected file
    file_filter: FileSearchFilter,
    file_preview: Option<FilePreviewData>,
    media_cache: MediaPreviewCache,
    gpu_media_path: Option<String>,
    gpu_media_frames: Vec<(ImageId, u32, u32, Duration)>,
    gpu_media_is_video: bool,
    gpu_media_transparent: bool,
    gif_start_time: f64,
    gif_paused: bool,
    media_player: Option<InlineMediaPlayer>,
    live_video_frame: Option<(ImageId, u32, u32)>,
    live_video_seq: u64,
    preview_fullscreen: bool,

    // Cached current query results
    last_query_key: String,
    items: Vec<PaletteItem>,
    rows: Vec<RowEntry>,

    toast: Option<ToastHud>,
    caret_blink_anchor: f64,
    waker_registered: bool,
    waker_slot: Arc<Mutex<Option<Waker>>>,
}

impl AtlasApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        data_dir: PathBuf,
        settings: AtlasSettings,
        frecency: FrecencyStore,
        apps: Arc<Mutex<Vec<AppEntry>>>,
        clipboard: ClipboardStore,
        #[cfg(windows)] shell_icons: ShellIconCache,
        toggle_requested: Arc<AtomicBool>,
        waker_slot: Arc<Mutex<Option<Waker>>>,
    ) -> Self {
        let compact_collapsed = settings.compact_mode;
        let current_window_height = if compact_collapsed { COMPACT_HEIGHT } else { PANEL_HEIGHT };
        let media_cache = MediaPreviewCache::new(waker_slot.clone());
        Self {
            data_dir,
            settings,
            frecency,
            mode: PaletteMode::Root,
            compact_collapsed,
            current_window_height,
            query: String::new(),
            selected: 0,
            scroll_offset: 0.0,
            scroll_target: 0.0,
            selection_y: Spring::default(),
            selection_h: Spring::new(ROW_HEIGHT),
            popover_selected: 0,
            action_search: String::new(),
            action_scroll: 0.0,
            hover_armed: false,
            disarm_pointer: None,
            apps,
            commands: builtin_commands(),
            clipboard,
            #[cfg(windows)]
            shell_icons,
            toggle_requested,
            visible: true,
            pending_chrome_sync: false,
            suppress_blur_until: Instant::now() + Duration::from_millis(800),
            gpu_icons: HashMap::new(),
            outlined_folder_img: None,
            outlined_file_img: None,
            file_filter: FileSearchFilter::All,
            file_preview: None,
            media_cache,
            gpu_media_path: None,
            gpu_media_frames: Vec::new(),
            gpu_media_is_video: false,
            gpu_media_transparent: false,
            gif_start_time: 0.0,
            gif_paused: false,
            media_player: None,
            live_video_frame: None,
            live_video_seq: 0,
            preview_fullscreen: false,
            last_query_key: String::from("\0"),
            items: Vec::new(),
            rows: Vec::new(),
            toast: None,
            caret_blink_anchor: 0.0,
            waker_registered: false,
            waker_slot,
        }
    }

    fn is_compact_active(&self) -> bool {
        self.compact_collapsed && self.mode == PaletteMode::Root && self.query.is_empty()
    }

    fn sync_window_height(&mut self, ctx: &mut Context) {
        let want = if self.is_compact_active() { COMPACT_HEIGHT } else { PANEL_HEIGHT };
        if (self.current_window_height - want).abs() > 0.5 {
            self.current_window_height = want;
            ctx.resize_window(PANEL_WIDTH, want);
            // Re-apply squircle region after height change (compact <-> expanded)
            self.pending_chrome_sync = true;
        }
    }

    fn expand_from_compact(&mut self, ctx: &mut Context) {
        if self.compact_collapsed {
            self.compact_collapsed = false;
            self.sync_window_height(ctx);
        }
    }

    fn save_settings(&self) {
        self.settings.save(&self.data_dir);
    }

    fn show_toast(&mut self, msg: impl Into<String>, icon: Icon, now: f64) {
        self.toast = Some(ToastHud {
            message: msg.into(),
            icon,
            until: now + 1.8,
        });
    }

    fn disarm_hover(&mut self, ctx: &Context) {
        self.hover_armed = false;
        self.disarm_pointer = ctx.input.pointer;
    }

    fn update_hover_arming(&mut self, ctx: &Context) {
        if !ctx.input.keys.is_empty() || !ctx.input.text.is_empty() {
            self.disarm_hover(ctx);
            return;
        }
        if !self.hover_armed
            && let Some(pt) = ctx.input.pointer
        {
            let moved = match self.disarm_pointer {
                Some(origin) => (pt - origin).length() > 3.0,
                None => ctx.input.delta.length() > 1.5,
            };
            if moved {
                self.hover_armed = true;
            }
        }
    }

    fn stop_media(&mut self, ctx: &mut Context) {
        if let Some(p) = self.media_player.take() {
            p.stop();
        }
        if let Some((id, _, _)) = self.live_video_frame.take() {
            ctx.remove_image(id);
        }
        self.live_video_seq = 0;
        self.preview_fullscreen = false;
    }

    fn switch_mode(&mut self, mode: PaletteMode, ctx: &mut Context) {
        self.stop_media(ctx);
        self.mode = mode;
        if mode != PaletteMode::Root {
            self.compact_collapsed = false;
        }
        self.query.clear();
        self.action_search.clear();
        self.action_scroll = 0.0;
        self.selected = 0;
        self.scroll_offset = 0.0;
        self.scroll_target = 0.0;
        Self::close_all_popups(ctx);
        self.last_query_key.clear();
        self.last_query_key.push('\0');
        self.sync_window_height(ctx);
    }

    fn any_popup_open(ctx: &Context) -> bool {
        ctx.popup_open(Id::new(MENU_POPUP_KEY))
            || ctx.popup_open(Id::new(ACTIONS_POPUP_KEY))
            || ctx.popup_open(Id::new(FILTER_POPUP_KEY))
            || ctx.popup_open(Id::new(MEDIA_OVERFLOW_POPUP_KEY))
    }

    fn close_all_popups(ctx: &mut Context) {
        ctx.set_popup(Id::new(MENU_POPUP_KEY), false);
        ctx.set_popup(Id::new(ACTIONS_POPUP_KEY), false);
        ctx.set_popup(Id::new(FILTER_POPUP_KEY), false);
        ctx.set_popup(Id::new(MEDIA_OVERFLOW_POPUP_KEY), false);
    }

    fn resolve_native_icon(&mut self, ctx: &mut Context, item: &PaletteItem) -> Option<ImageId> {
        let key = item.native_icon_key.as_ref()?;
        if let Some(&id) = self.gpu_icons.get(key) {
            return Some(id);
        }
        #[cfg(windows)]
        let pixels = match &item.kind {
            PaletteItemKind::App(app) => self.shell_icons.get_or_request_app(
                key,
                &app.launch_target,
                app.file_path.as_deref(),
            ),
            PaletteItemKind::File(hit) => {
                self.shell_icons.get_or_request_file(&hit.path, hit.is_dir)
            }
            PaletteItemKind::Command(cmd) => {
                let (w, h, rgba) = nucleo_icons::render_command_icon(cmd.id);
                let id = ctx.add_image(w, h, rgba);
                self.gpu_icons.insert(key.clone(), id);
                return Some(id);
            }
            _ => None,
        };
        #[cfg(not(windows))]
        let pixels: Option<()> = None;

        #[cfg(windows)]
        if let Some(px) = pixels {
            let id = ctx.add_image(px.width, px.height, px.rgba);
            self.gpu_icons.insert(key.clone(), id);
            return Some(id);
        }
        #[cfg(not(windows))]
        let _ = (ctx, pixels);
        None
    }

    fn rebuild_results(&mut self) {
        if self.mode == PaletteMode::Settings {
            return;
        }
        let clip_count = if self.mode == PaletteMode::ClipboardHistory {
            self.clipboard.snapshot().len()
        } else {
            0
        };
        let app_count = self.apps.lock().unwrap().len();
        let idx_gen = atlas_indexer::status().generation;
        let key = format!(
            "{:?}|{:?}|{}|{}|{}|{}",
            self.mode, self.file_filter, self.query, app_count, idx_gen, clip_count
        );
        if key == self.last_query_key {
            return;
        }
        self.last_query_key = key;
        self.items.clear();
        self.rows.clear();

        let q = self.query.trim();

        match self.mode {
            PaletteMode::Root => {
                if let Some(calc) = calculator::evaluate(q) {
                    let idx = self.items.len();
                    self.items.push(PaletteItem {
                        id: "calc".into(),
                        title: calc.formatted.clone(),
                        subtitle: calc.expression.clone(),
                        kind_label: calc.detail.clone(),
                        fallback_icon: Icon::Sliders,
                        tint_index: 5,
                        native_icon_key: None,
                        kind: PaletteItemKind::Calculator(calc),
                    });
                    self.rows.push(RowEntry::Item(idx));
                }

                // Applications ranked by fuzzy score + default priority + persisted frecency
                let apps_guard = self.apps.lock().unwrap();
                let mut matched_apps: Vec<(i32, AppEntry)> = apps_guard
                    .iter()
                    .filter_map(|a| {
                        let base = fuzzy_score(q, &a.name)?;
                        let frec = self.frecency.bonus(&a.icon_key);
                        let score = if q.is_empty() {
                            a.priority + frec
                        } else {
                            base + a.priority / 4 + frec / 2
                        };
                        Some((score, a.clone()))
                    })
                    .collect();
                drop(apps_guard);

                matched_apps.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));

                let app_limit = if q.is_empty() { 7 } else { 14 };
                if !matched_apps.is_empty() {
                    self.rows.push(RowEntry::Section(if q.is_empty() {
                        "Favorites".into()
                    } else {
                        "Applications".into()
                    }));
                    for (_, app) in matched_apps.into_iter().take(app_limit) {
                        let idx = self.items.len();
                        let icon_key = app.icon_key.clone();
                        self.items.push(PaletteItem {
                            id: format!("app:{}", app.launch_target),
                            title: app.name.clone(),
                            subtitle: String::new(),
                            kind_label: app.category.clone(),
                            fallback_icon: Icon::Window,
                            tint_index: 0,
                            native_icon_key: Some(icon_key),
                            kind: PaletteItemKind::App(app),
                        });
                        self.rows.push(RowEntry::Item(idx));
                    }
                }

                // Built-in Commands with frecency boost
                let mut matched_cmds: Vec<(i32, &BuiltinCommand)> = self
                    .commands
                    .iter()
                    .filter_map(|c| {
                        let s1 = fuzzy_score(q, c.title);
                        let s2 = fuzzy_score(q, c.keywords).map(|s| s - 80);
                        let base = s1.max(s2)?;
                        let frec = self.frecency.bonus(&format!("cmd:{:?}", c.id));
                        Some((base + frec / 2, c))
                    })
                    .collect();
                if !q.is_empty() {
                    matched_cmds.sort_by_key(|b| std::cmp::Reverse(b.0));
                }
                if !matched_cmds.is_empty() {
                    self.rows.push(RowEntry::Section(if q.is_empty() {
                        "Suggestions".into()
                    } else {
                        "Commands".into()
                    }));
                    for (_, cmd) in matched_cmds {
                        let idx = self.items.len();
                        self.items.push(PaletteItem {
                            id: format!("cmd:{:?}", cmd.id),
                            title: cmd.title.into(),
                            subtitle: String::new(),
                            kind_label: cmd.kind_label.into(),
                            fallback_icon: cmd.icon,
                            tint_index: cmd.tint_index,
                            native_icon_key: Some(format!("nucleo:{:?}", cmd.id)),
                            kind: PaletteItemKind::Command(cmd.clone()),
                        });
                        self.rows.push(RowEntry::Item(idx));
                    }
                }

                // Inline NTFS File Search hits
                if q.len() >= 2 {
                    let hits = atlas_indexer::search(q, 10);
                    if !hits.is_empty() {
                        self.rows.push(RowEntry::Section("Files".into()));
                        for hit in hits {
                            let idx = self.items.len();
                            #[cfg(windows)]
                            let icon_key = Some(ShellIconCache::key_for_file(&hit.path, hit.is_dir));
                            #[cfg(not(windows))]
                            let icon_key = None;
                            self.items.push(PaletteItem {
                                id: format!("file:{}", hit.path),
                                title: hit.title.clone(),
                                subtitle: shorten_path(&hit.path),
                                kind_label: if hit.is_dir { "Folder" } else { "File" }.into(),
                                fallback_icon: if hit.is_dir { Icon::Folder } else { Icon::Layers },
                                tint_index: if hit.is_dir { 4 } else { 7 },
                                native_icon_key: icon_key,
                                kind: PaletteItemKind::File(hit),
                            });
                            self.rows.push(RowEntry::Item(idx));
                        }
                    }
                }
            }
            PaletteMode::FileSearch => {
                let raw_hits = if q.is_empty() {
                    atlas_indexer::recent_files(60)
                } else {
                    atlas_indexer::search(q, 160)
                };
                let hits: Vec<SearchHit> = raw_hits
                    .into_iter()
                    .filter(|h| {
                        self.file_filter.matches(&h.path, h.is_dir)
                            && (self.settings.show_hidden_files || !h.title.starts_with('.'))
                            && !self.settings.excluded_paths.iter().any(|ex| h.path.eq_ignore_ascii_case(ex))
                    })
                    .take(60)
                    .collect();
                if !hits.is_empty() {
                    let section_title = if q.is_empty() { "Recent" } else { "Results" };
                    self.rows.push(RowEntry::Section(section_title.into()));
                    for hit in hits {
                        let idx = self.items.len();
                        #[cfg(windows)]
                        let icon_key = Some(ShellIconCache::key_for_file(&hit.path, hit.is_dir));
                        #[cfg(not(windows))]
                        let icon_key = None;
                        self.items.push(PaletteItem {
                            id: format!("file:{}", hit.path),
                            title: hit.title.clone(),
                            subtitle: shorten_path(&hit.path),
                            kind_label: if hit.is_dir { "Folder" } else { "File" }.into(),
                            fallback_icon: if hit.is_dir { Icon::Folder } else { Icon::Layers },
                            tint_index: if hit.is_dir { 4 } else { 7 },
                            native_icon_key: icon_key,
                            kind: PaletteItemKind::File(hit),
                        });
                        self.rows.push(RowEntry::Item(idx));
                    }
                }
            }
            PaletteMode::ClipboardHistory => {
                let entries = self.clipboard.snapshot();
                let mut matched: Vec<ClipboardEntry> = entries
                    .into_iter()
                    .filter(|e| q.is_empty() || fuzzy_score(q, &e.text).is_some())
                    .collect();
                if !matched.is_empty() {
                    let pinned_any = matched.iter().any(|e| e.pinned);
                    let mut in_pinned = false;
                    let mut in_recent = false;
                    for entry in matched.drain(..) {
                        if entry.pinned && !in_pinned {
                            self.rows.push(RowEntry::Section("Pinned".into()));
                            in_pinned = true;
                        } else if !entry.pinned && !in_recent {
                            self.rows.push(RowEntry::Section(if pinned_any {
                                "Recent".into()
                            } else {
                                "Clipboard History".into()
                            }));
                            in_recent = true;
                        }
                        let idx = self.items.len();
                        let title = truncate_chars(&entry.preview, 44);
                        self.items.push(PaletteItem {
                            id: format!("clip:{}", entry.id),
                            title,
                            subtitle: format!("{} chars", entry.chars),
                            kind_label: if entry.pinned { "Pinned" } else { "Text" }.into(),
                            fallback_icon: if entry.pinned { Icon::Star } else { Icon::Copy },
                            tint_index: if entry.pinned { 6 } else { 2 },
                            native_icon_key: None,
                            kind: PaletteItemKind::Clipboard(entry),
                        });
                        self.rows.push(RowEntry::Item(idx));
                    }
                }
            }
            PaletteMode::Settings => {}
        }

        if self.selected >= self.items.len() {
            self.selected = self.items.len().saturating_sub(1);
        }
    }

    fn primary_action_label(&self) -> &'static str {
        let Some(item) = self.items.get(self.selected) else {
            return match self.mode {
                PaletteMode::Root => "Open",
                PaletteMode::FileSearch => "Open File",
                PaletteMode::ClipboardHistory => "Copy",
                PaletteMode::Settings => "Done",
            };
        };
        match &item.kind {
            PaletteItemKind::Calculator(_) => "Copy Answer",
            PaletteItemKind::App(_) => "Open Application",
            PaletteItemKind::Command(_) => "Run Command",
            PaletteItemKind::File(f) => {
                if f.is_dir { "Open Folder" } else { "Open File" }
            }
            PaletteItemKind::Clipboard(_) => "Copy to Clipboard",
        }
    }

    fn main_menu_actions(&self) -> Vec<ContextAction> {
        vec![
            ContextAction {
                title: "Launcher Home".into(),
                shortcut: "Esc",
                icon: Icon::Home,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::OpenMode(PaletteMode::Root),
            },
            ContextAction {
                title: "Search Files".into(),
                shortcut: "⇥",
                icon: Icon::Folder,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::OpenMode(PaletteMode::FileSearch),
            },
            ContextAction {
                title: "Clipboard History".into(),
                shortcut: "",
                icon: Icon::Copy,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::OpenMode(PaletteMode::ClipboardHistory),
            },
            ContextAction {
                title: "Atlas Settings".into(),
                shortcut: "Ctrl ,",
                icon: Icon::Sliders,
                destructive: false,
                starts_section: true,
                effect: ActionEffect::OpenMode(PaletteMode::Settings),
            },
            ContextAction {
                title: if self.settings.compact_mode {
                    "Disable Compact Mode".into()
                } else {
                    "Enable Compact Mode".into()
                },
                shortcut: "",
                icon: Icon::Layers,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::ToggleCompactMode,
            },
            ContextAction {
                title: if self.settings.dark {
                    "Switch to Light Glass".into()
                } else {
                    "Switch to Dark Glass".into()
                },
                shortcut: "",
                icon: if self.settings.dark { Icon::Sun } else { Icon::Moon },
                destructive: false,
                starts_section: false,
                effect: ActionEffect::ToggleTheme,
            },
            ContextAction {
                title: if self.settings.corner_style == CornerStyle::Squircle {
                    "Switch to Rounded".into()
                } else {
                    "Switch to Squircle".into()
                },
                shortcut: "",
                icon: Icon::Window,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::ToggleCornerStyle,
            },
            ContextAction {
                title: "Quit Atlas".into(),
                shortcut: "Ctrl Q",
                icon: Icon::Close,
                destructive: true,
                starts_section: true,
                effect: ActionEffect::Quit,
            },
        ]
    }

    fn filter_menu_actions(&self) -> Vec<ContextAction> {
        FileSearchFilter::ALL
            .iter()
            .map(|&f| ContextAction {
                title: f.title().into(),
                shortcut: if f == self.file_filter { "✓" } else { "" },
                icon: f.icon(),
                destructive: false,
                starts_section: false,
                effect: ActionEffect::SelectFileFilter(f),
            })
            .collect()
    }

    fn media_overflow_actions(&self, narrow: bool) -> Vec<ContextAction> {
        let cur_speed = self.media_player.as_ref().map(|p| p.speed()).unwrap_or(1.0);
        let is_video = self.media_player.as_ref().map(|p| p.is_video()).unwrap_or(false);
        let muted = self.media_player.as_ref().map(|p| p.is_muted()).unwrap_or(false);
        let mut out = Vec::new();
        if narrow {
            out.push(ContextAction {
                title: if muted { "Unmute Audio".into() } else { "Mute Audio".into() },
                shortcut: "",
                icon: Icon::Volume,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::ToggleMediaMute,
            });
        }
        if is_video {
            out.push(ContextAction {
                title: if self.preview_fullscreen {
                    "Exit Fullscreen".into()
                } else {
                    "Fullscreen Preview".into()
                },
                shortcut: "Ctrl Y",
                icon: Icon::Window,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::TogglePreviewFullscreen,
            });
            out.push(ContextAction {
                title: "Picture-in-Picture".into(),
                shortcut: "",
                icon: Icon::Play,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::OpenPictureInPicture,
            });
        }
        for (i, &(spd, label)) in [
            (0.5_f32, "Speed 0.5×"),
            (1.0_f32, "Speed 1× (Normal)"),
            (1.25_f32, "Speed 1.25×"),
            (1.5_f32, "Speed 1.5×"),
            (2.0_f32, "Speed 2×"),
        ]
        .iter()
        .enumerate()
        {
            out.push(ContextAction {
                title: label.into(),
                shortcut: if (cur_speed - spd).abs() < 0.05 { "✓" } else { "" },
                icon: Icon::Sliders,
                destructive: false,
                starts_section: i == 0 && !out.is_empty(),
                effect: ActionEffect::SetPlaybackSpeed(spd),
            });
        }
        out
    }

    fn item_actions(&self) -> Vec<ContextAction> {
        let Some(item) = self.items.get(self.selected) else {
            return Vec::new();
        };
        let mut actions = vec![ContextAction {
            title: self.primary_action_label().into(),
            shortcut: "↵",
            icon: match &item.kind {
                PaletteItemKind::File(f) if f.is_dir => Icon::Folder,
                PaletteItemKind::File(_) => Icon::Layers,
                _ => Icon::ChevronRight,
            },
            destructive: false,
            starts_section: false,
            effect: ActionEffect::RunPrimary,
        }];
        match &item.kind {
            PaletteItemKind::Calculator(c) => {
                actions.push(ContextAction {
                    title: "Copy Expression".into(),
                    shortcut: "",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyText(c.expression.clone()),
                });
            }
            PaletteItemKind::App(a) => {
                if let Some(fp) = &a.file_path {
                    actions.push(ContextAction {
                        title: "Show in File Explorer".into(),
                        shortcut: "Ctrl ↵",
                        icon: Icon::Folder,
                        destructive: false,
                        starts_section: false,
                        effect: ActionEffect::RevealInExplorer(fp.clone()),
                    });
                    actions.push(ContextAction {
                        title: "Copy Executable Path".into(),
                        shortcut: "Ctrl Shift C",
                        icon: Icon::Copy,
                        destructive: false,
                        starts_section: false,
                        effect: ActionEffect::CopyText(fp.clone()),
                    });
                } else {
                    actions.push(ContextAction {
                        title: "Copy App ID".into(),
                        shortcut: "",
                        icon: Icon::Copy,
                        destructive: false,
                        starts_section: false,
                        effect: ActionEffect::CopyText(a.launch_target.clone()),
                    });
                }
            }
            PaletteItemKind::File(f) => {
                actions.push(ContextAction {
                    title: "Show in File Explorer".into(),
                    shortcut: "Ctrl ↵",
                    icon: Icon::Folder,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::RevealInExplorer(f.path.clone()),
                });
                actions.push(ContextAction {
                    title: "Quick Look".into(),
                    shortcut: "Ctrl Y",
                    icon: Icon::Search,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::QuickLook,
                });
                actions.push(ContextAction {
                    title: "Open With...".into(),
                    shortcut: "Ctrl O",
                    icon: Icon::Share,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::OpenWith(f.path.clone()),
                });
                actions.push(ContextAction {
                    title: "Show Properties".into(),
                    shortcut: "Ctrl I",
                    icon: Icon::Info,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::ShowProperties(f.path.clone()),
                });
                actions.push(ContextAction {
                    title: if self.settings.show_hidden_files {
                        "Hide Hidden Files".into()
                    } else {
                        "Toggle Hidden Files".into()
                    },
                    shortcut: "Ctrl Shift .",
                    icon: Icon::Sliders,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::ToggleHiddenFiles,
                });
                actions.push(ContextAction {
                    title: if self.settings.show_info_panel {
                        "Hide Info Panel".into()
                    } else {
                        "Show Info Panel".into()
                    },
                    shortcut: "Ctrl Shift I",
                    icon: Icon::Window,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::ToggleInfoPanel,
                });
                // Clipboard & Sharing section
                actions.push(ContextAction {
                    title: "Copy File".into(),
                    shortcut: "Ctrl Shift C",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: true,
                    effect: ActionEffect::CopyFile(f.path.clone()),
                });
                actions.push(ContextAction {
                    title: "Copy Name".into(),
                    shortcut: "Ctrl Alt C",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyText(f.title.clone()),
                });
                actions.push(ContextAction {
                    title: "Copy Path".into(),
                    shortcut: "Alt Shift C",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyText(f.path.clone()),
                });
                // Navigation & Quicklinks section
                actions.push(ContextAction {
                    title: "Navigate Down".into(),
                    shortcut: "Ctrl Alt ↓",
                    icon: Icon::ChevronDown,
                    destructive: false,
                    starts_section: true,
                    effect: ActionEffect::NavigateDown,
                });
                actions.push(ContextAction {
                    title: "Save as Quicklink".into(),
                    shortcut: "Ctrl S",
                    icon: Icon::Star,
                    destructive: false,
                    starts_section: true,
                    effect: ActionEffect::SaveQuicklink(f.title.clone(), f.path.clone()),
                });
                if !f.is_dir {
                    actions.push(ContextAction {
                        title: "Duplicate".into(),
                        shortcut: "",
                        icon: Icon::Plus,
                        destructive: false,
                        starts_section: false,
                        effect: ActionEffect::DuplicateFile(f.path.clone()),
                    });
                }
                actions.push(ContextAction {
                    title: "Delete".into(),
                    shortcut: "Ctrl D",
                    icon: Icon::Trash,
                    destructive: true,
                    starts_section: false,
                    effect: ActionEffect::MoveToTrash(f.path.clone()),
                });
                // Index section
                actions.push(ContextAction {
                    title: "Index Files".into(),
                    shortcut: "",
                    icon: Icon::Search,
                    destructive: false,
                    starts_section: true,
                    effect: ActionEffect::IndexFilesInfo,
                });
                actions.push(ContextAction {
                    title: "Exclude From Index".into(),
                    shortcut: "",
                    icon: Icon::Close,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::ExcludeFromIndex(f.path.clone()),
                });
            }
            PaletteItemKind::Clipboard(e) => {
                actions.push(ContextAction {
                    title: if e.pinned { "Unpin Item".into() } else { "Pin Item".into() },
                    shortcut: "",
                    icon: Icon::Star,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::TogglePinClipboard(e.id),
                });
                actions.push(ContextAction {
                    title: "Delete Entry".into(),
                    shortcut: "",
                    icon: Icon::Trash,
                    destructive: true,
                    starts_section: true,
                    effect: ActionEffect::DeleteClipboard(e.id),
                });
                actions.push(ContextAction {
                    title: "Clear Unpinned".into(),
                    shortcut: "",
                    icon: Icon::Trash,
                    destructive: true,
                    starts_section: false,
                    effect: ActionEffect::ClearUnpinnedClipboard,
                });
            }
            PaletteItemKind::Command(_) => {}
        }
        actions
    }

    fn filtered_item_actions(&self) -> Vec<ContextAction> {
        let all = self.item_actions();
        let q = self.action_search.trim();
        if q.is_empty() {
            return all;
        }
        all.into_iter()
            .filter(|a| fuzzy_score(q, &a.title).is_some())
            .collect()
    }

    fn execute_primary(&mut self, ctx: &mut Context) {
        let Some(item) = self.items.get(self.selected).cloned() else {
            return;
        };
        match item.kind {
            PaletteItemKind::Calculator(c) => {
                ctx.copy_text(&c.formatted);
                self.show_toast(format!("Copied {}", c.formatted), Icon::Check, ctx.time);
            }
            PaletteItemKind::App(app) => {
                self.frecency.record(&app.icon_key);
                self.last_query_key.push('!');
                #[cfg(windows)]
                crate::platform::win32::open_path_or_app(&app.launch_target);
                self.hide(ctx);
            }
            PaletteItemKind::File(hit) => {
                atlas_indexer::record_open(&hit.path);
                #[cfg(windows)]
                crate::platform::win32::open_path_or_app(&hit.path);
                self.hide(ctx);
            }
            PaletteItemKind::Clipboard(entry) => {
                ctx.copy_text(&entry.text);
                self.show_toast("Copied to Clipboard", Icon::Check, ctx.time);
            }
            PaletteItemKind::Command(cmd) => {
                self.frecency.record(&format!("cmd:{:?}", cmd.id));
                match cmd.id {
                    BuiltinCommandId::ClipboardHistory => {
                        self.switch_mode(PaletteMode::ClipboardHistory, ctx)
                    }
                    BuiltinCommandId::SearchFiles => self.switch_mode(PaletteMode::FileSearch, ctx),
                    BuiltinCommandId::AtlasSettings => self.switch_mode(PaletteMode::Settings, ctx),
                    BuiltinCommandId::ToggleCompactMode => self.toggle_compact_mode(ctx),
                    BuiltinCommandId::ToggleAppearance => self.toggle_appearance(ctx),
                    BuiltinCommandId::QuitAtlas => ctx.close_window(),
                    _ => {
                        if let Some(sys) = cmd.system_action {
                            #[cfg(windows)]
                            crate::platform::win32::run_system_action(sys);
                            if sys != SystemActionKind::EmptyRecycleBin {
                                self.hide(ctx);
                            } else {
                                self.show_toast("Recycle Bin Emptied", Icon::Check, ctx.time);
                            }
                        }
                    }
                }
            }
        }
    }

    fn toggle_appearance(&mut self, ctx: &mut Context) {
        self.settings.dark = !self.settings.dark;
        self.save_settings();
        self.pending_chrome_sync = true;
        let label = if self.settings.dark { "Dark Glass" } else { "Light Glass" };
        self.show_toast(
            label,
            if self.settings.dark { Icon::Moon } else { Icon::Sun },
            ctx.time,
        );
    }

    fn toggle_compact_mode(&mut self, ctx: &mut Context) {
        self.settings.compact_mode = !self.settings.compact_mode;
        self.save_settings();
        if self.settings.compact_mode {
            self.mode = PaletteMode::Root;
            self.query.clear();
            self.compact_collapsed = true;
        } else {
            self.compact_collapsed = false;
        }
        self.sync_window_height(ctx);
        let label = if self.settings.compact_mode {
            "Compact Mode On"
        } else {
            "Compact Mode Off"
        };
        self.show_toast(label, Icon::Layers, ctx.time);
    }

    fn execute_action(&mut self, effect: ActionEffect, ctx: &mut Context) {
        Self::close_all_popups(ctx);
        self.action_search.clear();
        self.action_scroll = 0.0;
        match effect {
            ActionEffect::RunPrimary => self.execute_primary(ctx),
            ActionEffect::CopyText(t) => {
                ctx.copy_text(&t);
                self.show_toast("Copied to Clipboard", Icon::Check, ctx.time);
            }
            ActionEffect::CopyFile(p) => {
                #[cfg(windows)]
                let ok = crate::platform::win32::copy_file_to_clipboard(&p);
                #[cfg(not(windows))]
                let ok = false;
                if ok {
                    self.show_toast("Copied File to Clipboard", Icon::Check, ctx.time);
                }
            }
            ActionEffect::RevealInExplorer(p) => {
                #[cfg(windows)]
                crate::platform::win32::reveal_in_explorer(&p);
                self.hide(ctx);
            }
            ActionEffect::QuickLook | ActionEffect::TogglePreviewFullscreen => {
                self.preview_fullscreen = !self.preview_fullscreen;
            }
            ActionEffect::OpenWith(p) => {
                #[cfg(windows)]
                crate::platform::win32::open_with_dialog(&p);
                self.hide(ctx);
            }
            ActionEffect::ShowProperties(p) => {
                #[cfg(windows)]
                crate::platform::win32::show_file_properties(&p);
                self.hide(ctx);
            }
            ActionEffect::ToggleHiddenFiles => {
                self.settings.show_hidden_files = !self.settings.show_hidden_files;
                self.save_settings();
                self.last_query_key.push('!');
                self.show_toast(
                    if self.settings.show_hidden_files {
                        "Showing Hidden Files"
                    } else {
                        "Hidden Files Hidden"
                    },
                    Icon::Sliders,
                    ctx.time,
                );
            }
            ActionEffect::ToggleInfoPanel => {
                self.settings.show_info_panel = !self.settings.show_info_panel;
                self.save_settings();
            }
            ActionEffect::NavigateDown => {
                if !self.items.is_empty() {
                    self.selected = (self.selected + 1) % self.items.len();
                    self.ensure_selected_visible(ctx.screen.height());
                }
            }
            ActionEffect::SaveQuicklink(name, target) => {
                if !self.settings.quicklinks.iter().any(|q| q.target == target) {
                    self.settings.quicklinks.push(QuicklinkEntry {
                        name: name.clone(),
                        target,
                    });
                    self.save_settings();
                }
                self.show_toast(format!("Saved Quicklink: {name}"), Icon::Star, ctx.time);
            }
            ActionEffect::DuplicateFile(p) => {
                #[cfg(windows)]
                let dup = crate::platform::win32::duplicate_file(&p);
                #[cfg(not(windows))]
                let dup: Option<String> = None;
                if dup.is_some() {
                    self.last_query_key.push('!');
                    self.show_toast("Duplicated File", Icon::Check, ctx.time);
                }
            }
            ActionEffect::MoveToTrash(p) => {
                self.stop_media(ctx);
                #[cfg(windows)]
                let ok = crate::platform::win32::move_to_recycle_bin(&p);
                #[cfg(not(windows))]
                let ok = false;
                if ok {
                    self.file_preview = None;
                    self.last_query_key.push('!');
                    self.show_toast("Moved to Recycle Bin", Icon::Trash, ctx.time);
                }
            }
            ActionEffect::IndexFilesInfo => {
                let st = atlas_indexer::status();
                self.show_toast(
                    format!("Indexed {} files ({})", format_count(st.file_count), st.source),
                    Icon::Check,
                    ctx.time,
                );
            }
            ActionEffect::ExcludeFromIndex(p) => {
                self.stop_media(ctx);
                if !self.settings.excluded_paths.iter().any(|e| e.eq_ignore_ascii_case(&p)) {
                    self.settings.excluded_paths.push(p);
                    self.save_settings();
                }
                self.file_preview = None;
                self.last_query_key.push('!');
                self.show_toast("Excluded from Index", Icon::Close, ctx.time);
            }
            ActionEffect::SelectFileFilter(f) => {
                self.file_filter = f;
                self.selected = 0;
                self.scroll_target = 0.0;
                self.last_query_key.push('!');
            }
            ActionEffect::SetPlaybackSpeed(spd) => {
                if let Some(p) = &self.media_player {
                    p.set_speed(spd);
                }
                self.show_toast(format!("Speed {spd}×"), Icon::Sliders, ctx.time);
            }
            ActionEffect::OpenPictureInPicture => {
                if let Some(p) = &self.media_player {
                    let path = p.path().to_string();
                    let pos = p.position_secs();
                    self.stop_media(ctx);
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe)
                            .args(["--pip", &path, "--pos", &format!("{pos:.2}")])
                            .spawn();
                        self.show_toast("Opened Picture-in-Picture", Icon::Window, ctx.time);
                    }
                }
            }
            ActionEffect::ToggleMediaMute => {
                if let Some(p) = &self.media_player {
                    p.toggle_mute();
                }
            }
            ActionEffect::TogglePinClipboard(id) => {
                self.clipboard.toggle_pin(id);
                self.last_query_key.push('!');
            }
            ActionEffect::DeleteClipboard(id) => {
                self.clipboard.delete(id);
                self.last_query_key.push('!');
            }
            ActionEffect::ClearUnpinnedClipboard => {
                self.clipboard.clear_unpinned();
                self.last_query_key.push('!');
                self.show_toast("Cleared Unpinned", Icon::Trash, ctx.time);
            }
            ActionEffect::OpenMode(mode) => self.switch_mode(mode, ctx),
            ActionEffect::ToggleCompactMode => self.toggle_compact_mode(ctx),
            ActionEffect::ToggleTheme => self.toggle_appearance(ctx),
            ActionEffect::ToggleCornerStyle => {
                self.settings.corner_style = match self.settings.corner_style {
                    CornerStyle::Squircle => CornerStyle::Rounded,
                    CornerStyle::Rounded => CornerStyle::Squircle,
                };
                self.save_settings();
                self.pending_chrome_sync = true;
                let label = match self.settings.corner_style {
                    CornerStyle::Squircle => "Squircle",
                    CornerStyle::Rounded => "Rounded",
                };
                self.show_toast(label, Icon::Window, ctx.time);
            }
            ActionEffect::Quit => ctx.close_window(),
        }
    }

    fn hide(&mut self, ctx: &mut Context) {
        self.stop_media(ctx);
        self.visible = false;
        self.action_search.clear();
        Self::close_all_popups(ctx);
        ctx.hide_window();
    }

    fn show(&mut self, ctx: &mut Context) {
        self.visible = true;
        ctx.set_popup(Id::new(MENU_POPUP_KEY), false);
        ctx.set_popup(Id::new(ACTIONS_POPUP_KEY), false);
        if self.settings.compact_mode {
            self.mode = PaletteMode::Root;
            self.query.clear();
            self.compact_collapsed = true;
            self.sync_window_height(ctx);
        }
        self.suppress_blur_until = Instant::now() + Duration::from_millis(450);
        self.caret_blink_anchor = ctx.time;
        ctx.show_window();
    }

    fn handle_keyboard(&mut self, ctx: &mut Context) {
        let mods = ctx.input.modifiers;
        let menu_id = Id::new(MENU_POPUP_KEY);
        let actions_id = Id::new(ACTIONS_POPUP_KEY);
        let filter_id = Id::new(FILTER_POPUP_KEY);

        if mods.command && ctx.input.take_key(Key::Char('q')) {
            ctx.close_window();
            return;
        }

        // Ctrl+, opens Atlas Settings
        if mods.command && ctx.input.take_key(Key::Char(',')) {
            if self.mode == PaletteMode::Settings {
                self.switch_mode(PaletteMode::Root, ctx);
            } else {
                self.switch_mode(PaletteMode::Settings, ctx);
            }
            return;
        }

        // Settings view only captures Escape to go back
        if self.mode == PaletteMode::Settings {
            if ctx.input.take_key(Key::Escape) {
                self.switch_mode(PaletteMode::Root, ctx);
            }
            return;
        }

        // Ctrl+K morphs the Actions Liquid Glass popup
        if mods.command && !self.is_compact_active() && ctx.input.take_key(Key::Char('k')) {
            let next = !ctx.popup_open(actions_id);
            Self::close_all_popups(ctx);
            ctx.set_popup(actions_id, next);
            self.popover_selected = 0;
            self.action_search.clear();
            self.action_scroll = 0.0;
            return;
        }

        // Ctrl+P in File Search opens the All Types filter popup (matches Tinycast Cmd+P)
        if mods.command && self.mode == PaletteMode::FileSearch && ctx.input.take_key(Key::Char('p'))
        {
            let next = !ctx.popup_open(filter_id);
            Self::close_all_popups(ctx);
            ctx.set_popup(filter_id, next);
            self.popover_selected = FileSearchFilter::ALL
                .iter()
                .position(|&f| f == self.file_filter)
                .unwrap_or(0);
            return;
        }

        let media_overflow_id = Id::new(MEDIA_OVERFLOW_POPUP_KEY);
        if Self::any_popup_open(ctx) {
            let in_actions = ctx.popup_open(actions_id);
            let actions = if ctx.popup_open(menu_id) {
                self.main_menu_actions()
            } else if ctx.popup_open(filter_id) {
                self.filter_menu_actions()
            } else if ctx.popup_open(media_overflow_id) {
                self.media_overflow_actions(false)
            } else {
                self.filtered_item_actions()
            };
            if ctx.input.take_key(Key::Escape) {
                if in_actions && !self.action_search.is_empty() {
                    self.action_search.clear();
                    self.popover_selected = 0;
                    self.action_scroll = 0.0;
                } else {
                    Self::close_all_popups(ctx);
                    self.action_search.clear();
                }
                return;
            }
            // Dispatch any shortcut chord shown inside the open popup immediately!
            for act in &actions {
                if !act.shortcut.is_empty() && take_shortcut_chord(ctx, act.shortcut) {
                    self.execute_action(act.effect.clone(), ctx);
                    return;
                }
            }
            if ctx.input.take_key(Key::Down) && !actions.is_empty() {
                self.popover_selected = (self.popover_selected + 1) % actions.len();
                let (top, bottom) = action_row_y_range(&actions, self.popover_selected);
                if bottom - self.action_scroll > 230.0 {
                    self.action_scroll = bottom - 230.0;
                } else if top < self.action_scroll {
                    self.action_scroll = top;
                }
                return;
            }
            if ctx.input.take_key(Key::Up) && !actions.is_empty() {
                self.popover_selected = if self.popover_selected == 0 {
                    actions.len() - 1
                } else {
                    self.popover_selected - 1
                };
                let (top, bottom) = action_row_y_range(&actions, self.popover_selected);
                if top < self.action_scroll {
                    self.action_scroll = top;
                } else if bottom - self.action_scroll > 230.0 {
                    self.action_scroll = bottom - 230.0;
                }
                return;
            }
            if ctx.input.take_key(Key::Enter) {
                if let Some(a) = actions.get(self.popover_selected) {
                    self.execute_action(a.effect.clone(), ctx);
                }
                return;
            }
            // Live "Search for actions..." typing inside Actions popup
            if in_actions {
                if ctx.input.take_key(Key::Backspace) {
                    self.action_search.pop();
                    self.popover_selected = 0;
                    self.action_scroll = 0.0;
                }
                if !ctx.input.text.is_empty() {
                    let typed = std::mem::take(&mut ctx.input.text);
                    let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
                    if !clean.is_empty() {
                        self.action_search.push_str(&clean);
                        self.popover_selected = 0;
                        self.action_scroll = 0.0;
                    }
                }
            }
            return;
        }

        if self.preview_fullscreen {
            if ctx.input.take_key(Key::Escape)
                || (mods.command && ctx.input.take_key(Key::Char('y')))
            {
                self.preview_fullscreen = false;
                return;
            }
            if ctx.input.take_key(Key::Space) {
                if let Some(p) = &self.media_player {
                    p.toggle_play();
                }
                return;
            }
        }

        if ctx.input.take_key(Key::Escape) {
            if !self.query.is_empty() {
                self.query.clear();
                self.selected = 0;
                self.scroll_target = 0.0;
                if self.settings.compact_mode && self.mode == PaletteMode::Root {
                    self.compact_collapsed = true;
                    self.sync_window_height(ctx);
                }
            } else if self.mode != PaletteMode::Root {
                self.switch_mode(PaletteMode::Root, ctx);
            } else if self.settings.compact_mode && !self.compact_collapsed {
                self.compact_collapsed = true;
                self.sync_window_height(ctx);
            } else {
                self.hide(ctx);
            }
            return;
        }

        // Direct File Search shortcuts (matching Raycast & Tinycast)
        if self.mode == PaletteMode::FileSearch
            && let Some(PaletteItem {
                kind: PaletteItemKind::File(hit),
                ..
            }) = self.items.get(self.selected).cloned()
        {
            if mods.command && ctx.input.take_key(Key::Enter) {
                self.execute_action(ActionEffect::RevealInExplorer(hit.path), ctx);
                return;
            }
            if mods.command && ctx.input.take_key(Key::Char('y')) {
                self.execute_action(ActionEffect::QuickLook, ctx);
                return;
            }
            if mods.command && ctx.input.take_key(Key::Char('o')) {
                self.execute_action(ActionEffect::OpenWith(hit.path), ctx);
                return;
            }
            if mods.command && mods.shift && ctx.input.take_key(Key::Char('i')) {
                self.execute_action(ActionEffect::ToggleInfoPanel, ctx);
                return;
            }
            if mods.command && ctx.input.take_key(Key::Char('i')) {
                self.execute_action(ActionEffect::ShowProperties(hit.path), ctx);
                return;
            }
            if mods.command && mods.shift && ctx.input.take_key(Key::Char('.')) {
                self.execute_action(ActionEffect::ToggleHiddenFiles, ctx);
                return;
            }
            if mods.command && mods.alt && ctx.input.take_key(Key::Char('c')) {
                self.execute_action(ActionEffect::CopyText(hit.title), ctx);
                return;
            }
            if mods.command && mods.shift && ctx.input.take_key(Key::Char('c')) {
                self.execute_action(ActionEffect::CopyFile(hit.path), ctx);
                return;
            }
            if mods.alt && mods.shift && ctx.input.take_key(Key::Char('c')) {
                self.execute_action(ActionEffect::CopyText(hit.path), ctx);
                return;
            }
            if mods.command && mods.alt && ctx.input.take_key(Key::Down) {
                self.execute_action(ActionEffect::NavigateDown, ctx);
                return;
            }
            if mods.command && ctx.input.take_key(Key::Char('s')) {
                self.execute_action(ActionEffect::SaveQuicklink(hit.title, hit.path), ctx);
                return;
            }
            if mods.command
                && (ctx.input.take_key(Key::Char('d')) || ctx.input.take_key(Key::Char('x')))
            {
                self.execute_action(ActionEffect::MoveToTrash(hit.path), ctx);
                return;
            }
        }

        // Tab rings Launcher -> File Search -> Clipboard History -> Launcher (carrying query)
        if ctx.input.take_key(Key::Tab) {
            let carried = self.query.clone();
            let next = match self.mode {
                PaletteMode::Root => PaletteMode::FileSearch,
                PaletteMode::FileSearch => PaletteMode::ClipboardHistory,
                PaletteMode::ClipboardHistory => PaletteMode::Root,
                PaletteMode::Settings => PaletteMode::Root,
            };
            self.switch_mode(next, ctx);
            self.query = carried;
            return;
        }

        if ctx.input.take_key(Key::Down) {
            if self.is_compact_active() {
                self.expand_from_compact(ctx);
                return;
            }
            if !self.items.is_empty() {
                self.selected = (self.selected + 1) % self.items.len();
                self.ensure_selected_visible(ctx.screen.height());
            }
        }
        if ctx.input.take_key(Key::Up) && !self.is_compact_active() && !self.items.is_empty() {
            self.selected = if self.selected == 0 {
                self.items.len() - 1
            } else {
                self.selected - 1
            };
            self.ensure_selected_visible(ctx.screen.height());
        }
        if ctx.input.take_key(Key::Enter) {
            if self.is_compact_active() {
                self.expand_from_compact(ctx);
            } else {
                self.execute_primary(ctx);
            }
            return;
        }

        if ctx.input.take_key(Key::Backspace) {
            if mods.command {
                self.query.clear();
                self.selected = 0;
                self.scroll_target = 0.0;
            } else if self.query.is_empty() && self.mode != PaletteMode::Root {
                self.switch_mode(PaletteMode::Root, ctx);
            } else {
                self.query.pop();
                self.selected = 0;
                self.scroll_target = 0.0;
            }
            if self.query.is_empty() && self.settings.compact_mode && self.mode == PaletteMode::Root {
                self.compact_collapsed = true;
                self.sync_window_height(ctx);
            }
            self.caret_blink_anchor = ctx.time;
        }
        if !ctx.input.text.is_empty() {
            let typed = std::mem::take(&mut ctx.input.text);
            let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
            if !clean.is_empty() {
                self.query.push_str(&clean);
                self.selected = 0;
                self.scroll_target = 0.0;
                self.caret_blink_anchor = ctx.time;
                self.expand_from_compact(ctx);
            }
        }
    }

    fn row_y_range(&self, item_idx: usize) -> Option<(f32, f32)> {
        let mut y = HEADER_HEIGHT + 4.0;
        let mut first_section = true;
        for entry in &self.rows {
            match entry {
                RowEntry::Section(_) => {
                    if !first_section {
                        y += 8.0;
                    }
                    first_section = false;
                    y += SECTION_HEADER_HEIGHT;
                }
                RowEntry::Item(idx) => {
                    let h = if matches!(
                        self.items.get(*idx).map(|i| &i.kind),
                        Some(PaletteItemKind::Calculator(_))
                    ) {
                        76.0
                    } else {
                        ROW_HEIGHT
                    };
                    if *idx == item_idx {
                        return Some((y, y + h));
                    }
                    y += h + 2.0;
                }
            }
        }
        None
    }

    fn ensure_selected_visible(&mut self, panel_height: f32) {
        let Some((top, bottom)) = self.row_y_range(self.selected) else {
            return;
        };
        let view_top = HEADER_HEIGHT + 8.0;
        let view_bottom = panel_height - BOTTOM_BAR_HEIGHT - 12.0;
        if top - self.scroll_target < view_top {
            self.scroll_target = (top - view_top).max(0.0);
        } else if bottom - self.scroll_target > view_bottom {
            self.scroll_target = (bottom - view_bottom).max(0.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_item_icon(
        &self,
        p: &mut Painter,
        rect: Rect,
        native: Option<ImageId>,
        fallback: Icon,
        tint_index: usize,
        plain: bool,
        tokens: PaletteTokens,
    ) {
        if let Some(img_id) = native {
            p.image(
                rect,
                Corner::Radius(5.0),
                img_id,
                Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                Color::WHITE,
            );
            return;
        }
        if plain {
            p.fill(rect, Corner::Radius(6.0), tokens.control_surface());
            p.icon(rect.center(), 13.5, fallback, tokens.text_primary());
            return;
        }
        // Exact Tinycast Dark IconTile: dark obsidian squircle (#2E2E31 -> #0F0F10) + tinted glyph + subtle edge gleam
        let tile = rect.shrink(1.5); // matches Tinycast extent = 0.85 (appIconBody)
        let corner = Corner::Radius(tile.width() * 0.26);
        let (tint_top, tint_bot) = PaletteTokens::tinycast_icon_tint(tint_index);
        if tokens.dark {
            let (g_top, g_bot) = PaletteTokens::dark_icon_tile_ground();
            p.gradient(tile, corner, g_top, g_bot, vec2(0.0, 1.0));
            p.stroke(tile.shrink(0.35), corner, 0.7, Color::white(0.16));
            p.icon(tile.center(), tile.width() * 0.58, fallback, tint_top);
        } else {
            p.gradient(tile, corner, tint_top, tint_bot, vec2(0.0, 1.0));
            p.stroke(tile.shrink(0.35), corner, 0.7, Color::white(0.26));
            p.icon(tile.center(), tile.width() * 0.58, fallback, Color::WHITE);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_keycap(
        &self,
        ctx: &mut Context,
        layer: usize,
        clip: Rect,
        right_x: f32,
        center_y: f32,
        label: &str,
        scale: f32,
        alpha: f32,
        tokens: PaletteTokens,
    ) -> f32 {
        let is_vector_glyph = matches!(label, "↵" | "⇥");
        let style = TextStyle::new(11.0).weight(Weight::Medium);
        let layout = if is_vector_glyph {
            None
        } else {
            Some(ctx.text.layout(label, &style))
        };
        let w = match &layout {
            Some(l) => ((l.size.x + 10.0).max(20.0)) * scale,
            None => 21.0 * scale,
        };
        let h = 20.0 * scale;
        let r = rect(right_x - w, center_y - h * 0.5, w, h);
        let mut p = ctx.painter(layer, clip);
        p.fill(r, tokens.keycap_corner(), tokens.control_surface().fade(alpha));
        p.stroke(r, tokens.keycap_corner(), 0.85, tokens.border().fade(alpha));

        let ink = tokens.text_secondary().fade(alpha);
        let c = r.center();
        let s = scale;
        match label {
            // Crisp geometric Return arrow (matches Tinycast / Raycast typography, no Windows font fallback)
            "↵" => {
                let sw = 1.35 * s;
                let top_y = c.y - 2.8 * s;
                let mid_y = c.y + 1.3 * s;
                let left_x = c.x - 3.6 * s;
                let right_stem = c.x + 3.4 * s;
                p.line(vec2(right_stem, top_y), vec2(right_stem, mid_y), sw, ink);
                p.line(vec2(right_stem, mid_y), vec2(left_x, mid_y), sw, ink);
                p.line(
                    vec2(left_x, mid_y),
                    vec2(left_x + 2.5 * s, mid_y - 2.4 * s),
                    sw,
                    ink,
                );
                p.line(
                    vec2(left_x, mid_y),
                    vec2(left_x + 2.5 * s, mid_y + 2.4 * s),
                    sw,
                    ink,
                );
            }
            // Crisp geometric Tab arrow (horizontal shaft + chevron + vertical stop bar)
            "⇥" => {
                let sw = 1.35 * s;
                let left_x = c.x - 4.3 * s;
                let tip_x = c.x + 1.6 * s;
                let bar_x = c.x + 3.8 * s;
                p.line(vec2(left_x, c.y), vec2(tip_x, c.y), sw, ink);
                p.line(vec2(tip_x, c.y), vec2(tip_x - 2.4 * s, c.y - 2.4 * s), sw, ink);
                p.line(vec2(tip_x, c.y), vec2(tip_x - 2.4 * s, c.y + 2.4 * s), sw, ink);
                p.line(vec2(bar_x, c.y - 3.1 * s), vec2(bar_x, c.y + 3.1 * s), sw, ink);
            }
            _ => {
                if let Some(l) = &layout {
                    p.text_centered(r, l, ink, scale);
                }
            }
        }
        r.min.x
    }

    /// Tinycast-style Compact Bar: search field + 4 floating Liquid Glass shortcut pills.
    fn draw_compact_bar(&mut self, ctx: &mut Context, tokens: PaletteTokens) {
        let screen = ctx.screen;
        let bar_layer = ctx.layer(Id::new("compact_bar"), Order::Bar);
        let cy = screen.height() * 0.5;

        // Left magnifying glass + borderless search field (Tinycast proportions)
        {
            let mut p = ctx.painter(bar_layer, screen);
            p.icon(vec2(26.0, cy), 21.5, Icon::Search, tokens.text_tertiary());
        }

        let field_x = 50.0;
        let search_style = TextStyle::new(19.0).weight(Weight::Regular);
        let text_layout = ctx.text.layout("Search for apps and commands...", &search_style);
        let text_y = cy - text_layout.size.y * 0.5;
        let focused = ctx.input.focused;
        let blink_phase = ((ctx.time - self.caret_blink_anchor) % 1.06) < 0.56;
        {
            let mut p = ctx.painter(bar_layer, screen);
            p.text(vec2(field_x, text_y), &text_layout, tokens.text_tertiary());
            if focused && blink_phase {
                p.fill(
                    rect(field_x, text_y + 2.0, 1.8, text_layout.size.y - 4.0),
                    Corner::Radius(1.0),
                    tokens.text_primary(),
                );
            }
        }
        ctx.request_repaint_after(Duration::from_millis(530));

        // 4 floating circular Liquid Glass shortcut buttons (with full PressEffect!)
        let shortcuts: [(&str, Icon, &str); 4] = [
            ("compact_clip", Icon::Copy, "Clipboard History"),
            ("compact_files", Icon::Folder, "Search Files"),
            ("compact_settings", Icon::Sliders, "Atlas Settings"),
            ("compact_expand", Icon::ChevronDown, "Expand Launcher (↓)"),
        ];
        let btn_size = 36.0;
        let gap = 8.0;
        let mut right_x = screen.width() - 12.0;

        for (idx, (id_str, icon, _tip)) in shortcuts.iter().rev().enumerate() {
            let r = rect(right_x - btn_size, cy - btn_size * 0.5, btn_size, btn_size);
            right_x = r.min.x - gap;

            let resp = ctx.interact(Id::new(*id_str), r, screen, bar_layer, Sense::Click);
            if resp.hovered {
                ctx.cursor = Cursor::Pointer;
            }
            let gel = PressEffect::update(ctx, &resp, 1.0);
            let mut g = Glass::new(gel.rect, tokens.capsule_corner(), tokens.floating_glass());
            g.darkness = if self.settings.dark { 1.0 } else { 0.0 };
            ctx.prepare_glass(Id::new(("glass_compact", idx)), &mut g, false);
            gel.apply(&mut g);
            {
                let mut p = ctx.painter(bar_layer, screen);
                p.glass(&g);
                p.icon(
                    gel.rect.center(),
                    16.0 * gel.scale,
                    *icon,
                    if resp.hovered { tokens.text_primary() } else { tokens.text_secondary() },
                );
            }

            if resp.clicked {
                match *id_str {
                    "compact_clip" => self.switch_mode(PaletteMode::ClipboardHistory, ctx),
                    "compact_files" => self.switch_mode(PaletteMode::FileSearch, ctx),
                    "compact_settings" => self.switch_mode(PaletteMode::Settings, ctx),
                    "compact_expand" => self.expand_from_compact(ctx),
                    _ => {}
                }
            }
        }
    }

    /// Interactive Liquid Glass Settings view powered by real rust-glass widgets.
    fn draw_settings_view(&mut self, ctx: &mut Context, tokens: PaletteTokens) {
        let screen = ctx.screen;
        let bar_layer = ctx.layer(Id::new("settings_header"), Order::Bar);
        let header_rect = rect(0.0, 0.0, screen.width(), HEADER_HEIGHT);
        let icon_center = vec2(LIST_INSET_X + 22.0, HEADER_HEIGHT * 0.5 + 2.0);
        let back_rect = Rect::from_center_size(icon_center, vec2(28.0, 28.0));
        let back_resp = ctx.interact(
            Id::new("settings_back"),
            back_rect,
            header_rect,
            bar_layer,
            Sense::Click,
        );
        if back_resp.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        let bh = ctx.animate_bool(back_resp.id, back_resp.hovered, Tuning::SNAP);
        let title_style = TextStyle::new(17.0).weight(Weight::Semibold);
        let title_l = ctx.text.layout("Atlas Settings", &title_style);
        {
            let mut p = ctx.painter(bar_layer, header_rect);
            p.fill(back_rect, Corner::Capsule, tokens.row_hover().fade(bh));
            p.icon(icon_center, 17.0, Icon::ChevronLeft, tokens.text_secondary());
            p.text(
                vec2(LIST_INSET_X + 45.0, HEADER_HEIGHT * 0.5 + 2.0 - title_l.size.y * 0.5),
                &title_l,
                tokens.text_primary(),
            );
            p.line(
                vec2(16.0, HEADER_HEIGHT),
                vec2(screen.width() - 16.0, HEADER_HEIGHT),
                1.0,
                tokens.separator(),
            );
        }
        if back_resp.clicked {
            self.switch_mode(PaletteMode::Root, ctx);
            return;
        }

        let body_rect = rect(
            24.0,
            HEADER_HEIGHT + 14.0,
            screen.width() - 48.0,
            screen.height() - HEADER_HEIGHT - 28.0,
        );
        let mut changed = false;
        let mut appearance_idx = if self.settings.dark { 0 } else { 1 };
        let mut corner_idx = match self.settings.corner_style {
            CornerStyle::Squircle => 0,
            CornerStyle::Rounded => 1,
        };
        let mut compact = self.settings.compact_mode;
        let mut dismiss_blur = self.settings.dismiss_on_blur;
        let mut animations = self.settings.animations_enabled;
        let mut glass_tint = self.settings.glass_tint;
        let idx_status = atlas_indexer::status();

        region(ctx, "atlas_settings_body", body_rect, |ui| {
            ui.spacing = 12.0;

            ui.horizontal(|ui| {
                ui.label("Appearance");
                ui.space(24.0);
                if ui
                    .add(Segmented::new(&mut appearance_idx, &["Dark Glass", "Light Glass"]))
                    .changed()
                {
                    changed = true;
                }
            });

            ui.horizontal(|ui| {
                ui.label("Corner Style");
                ui.space(20.0);
                if ui
                    .add(Segmented::new(&mut corner_idx, &["Squircle", "Rounded"]))
                    .changed()
                {
                    changed = true;
                }
            });

            if ui
                .toggle(&mut compact, "Compact Bar Mode (start as floating pill bar)")
                .changed()
            {
                changed = true;
            }
            if ui
                .toggle(&mut dismiss_blur, "Auto-dismiss when clicking outside")
                .changed()
            {
                changed = true;
            }
            if ui
                .toggle(&mut animations, "Liquid Glass spring animations")
                .changed()
            {
                changed = true;
            }

            ui.space(4.0);
            ui.horizontal(|ui| {
                let tint_lbl = format!("Glass Tint  ({:.0}%)", glass_tint * 100.0);
                ui.label(&tint_lbl);
                ui.space(16.0);
                if ui.add(Slider::new(&mut glass_tint, 0.0..=1.0).width(240.0)).changed() {
                    changed = true;
                }
            });

            ui.space(12.0);
            let idx_text = format!(
                "File Indexer: {} files · source: {} · build: {} ms · watch: {}",
                format_count(idx_status.file_count),
                if idx_status.source.is_empty() { "starting" } else { &idx_status.source },
                idx_status.build_ms,
                if idx_status.watch.is_empty() { "pending" } else { &idx_status.watch },
            );
            ui.caption(&idx_text);
            ui.caption("Hotkey: Alt + Space  ·  Actions: Ctrl + K  ·  File Search: Tab");
        });

        if changed {
            let new_dark = appearance_idx == 0;
            if new_dark != self.settings.dark {
                self.settings.dark = new_dark;
                self.pending_chrome_sync = true;
            }
            let new_corner = if corner_idx == 0 {
                CornerStyle::Squircle
            } else {
                CornerStyle::Rounded
            };
            if new_corner != self.settings.corner_style {
                self.settings.corner_style = new_corner;
                self.pending_chrome_sync = true;
            }
            self.settings.compact_mode = compact;
            self.settings.dismiss_on_blur = dismiss_blur;
            self.settings.animations_enabled = animations;
            self.settings.glass_tint = glass_tint;
            self.save_settings();
        }
    }
}

impl App for AtlasApp {
    fn setup(&mut self, ctx: &mut Context) {
        // Let Atlas handle Tab directly for palette mode cycling instead of widget focus cycling
        ctx.capture_tab = false;
        // Register bundled SF Pro Display weights so Atlas renders with native macOS-grade typography
        ctx.add_font(SF_PRO_REGULAR.to_vec());
        ctx.add_font(SF_PRO_MEDIUM.to_vec());
        ctx.add_font(SF_PRO_SEMIBOLD.to_vec());
        ctx.add_font(SF_PRO_BOLD.to_vec());
        let (fw, fh, frgba) = nucleo_icons::render_outlined_folder_preview();
        self.outlined_folder_img = Some(ctx.add_image(fw, fh, frgba));
        let (dw, dh, drgba) = nucleo_icons::render_outlined_file_preview();
        self.outlined_file_img = Some(ctx.add_image(dw, dh, drgba));
    }

    fn window_created(&mut self, window: &rust_glass::winit::window::Window) {
        #[cfg(windows)]
        {
            let squircle = self.settings.corner_style == CornerStyle::Squircle;
            crate::platform::win32::apply_window_chrome(window, self.settings.dark, squircle);
            crate::platform::win32::position_on_cursor_monitor(window, PANEL_HEIGHT);
        }
        #[cfg(not(windows))]
        let _ = window;
    }

    fn window_shown(&mut self, window: &rust_glass::winit::window::Window) {
        #[cfg(windows)]
        {
            let squircle = self.settings.corner_style == CornerStyle::Squircle;
            crate::platform::win32::apply_window_chrome(window, self.settings.dark, squircle);
            crate::platform::win32::position_on_cursor_monitor(window, PANEL_HEIGHT);
            crate::platform::win32::force_foreground_focus(window);
        }
        #[cfg(not(windows))]
        let _ = window;
    }

    fn on_wake(&mut self, ctx: &mut Context) {
        // Runs even while the window is hidden on Windows so Alt+Space always reopens immediately!
        if self.toggle_requested.swap(false, Ordering::AcqRel) {
            log::info!("on_wake toggle: visible={} -> {}", self.visible, !self.visible);
            if self.visible {
                self.hide(ctx);
            } else {
                self.show(ctx);
            }
        }
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        self.hide(ctx);
        false
    }

    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        if !self.waker_registered
            && let Some(waker) = ctx.waker()
        {
            *self.waker_slot.lock().unwrap() = Some(waker);
            self.waker_registered = true;
        }

        if self.toggle_requested.swap(false, Ordering::AcqRel) {
            if self.visible {
                self.hide(ctx);
            } else {
                self.show(ctx);
            }
            return;
        }

        if self.visible
            && self.settings.dismiss_on_blur
            && !ctx.input.focused
            && Instant::now() > self.suppress_blur_until
        {
            self.hide(ctx);
            return;
        }

        if self.pending_chrome_sync {
            self.pending_chrome_sync = false;
            ctx.theme.dark = self.settings.dark;
            ctx.show_window();
        }

        let tokens = PaletteTokens::new(self.settings.dark, self.settings.corner_style);
        ctx.theme.dark = self.settings.dark;
        ctx.theme.windows_rounded = tokens.is_rounded();
        ctx.theme.reduce_motion = !self.settings.animations_enabled;
        ctx.theme.glass_tint = self.settings.glass_tint;
        ctx.theme.regular = tokens.floating_glass();
        ctx.clear_color = tokens.panel_scrim();

        // squircle: aa scrim + rim, corners stay transparent
        if !tokens.is_rounded() {
            ctx.clear_color = Color::TRANSPARENT;
            let screen = ctx.screen;
            let bg_layer = ctx.layer(Id::new("window_bg"), Order::Background);
            ctx.painter(bg_layer, screen).fill(
                screen,
                Corner::Radius(WINDOW_RADIUS),
                tokens.squircle_scrim(),
            );
            let rim_layer = ctx.layer(Id::new("window_rim"), Order::Tooltip);
            let mut p = ctx.painter(rim_layer, screen);
            p.stroke(screen, Corner::Radius(WINDOW_RADIUS), 1.0, tokens.border());
        }

        self.update_hover_arming(ctx);
        self.handle_keyboard(ctx);
        self.sync_window_height(ctx);

        // Compact Bar Mode short-circuit
        if self.is_compact_active() {
            self.draw_compact_bar(ctx, tokens);
            return;
        }

        // Settings View short-circuit
        if self.mode == PaletteMode::Settings {
            self.draw_settings_view(ctx, tokens);
            return;
        }

        self.rebuild_results();

        let screen = ctx.screen;
        let is_split_mode = self.mode == PaletteMode::ClipboardHistory
            || (self.mode == PaletteMode::FileSearch && self.settings.show_info_panel);
        let list_area = if is_split_mode {
            rect(0.0, 0.0, CLIPBOARD_LIST_WIDTH, screen.height())
        } else {
            screen
        };
        let mut media_overflow_anchor = Rect::default();
        let mut media_overflow_narrow = false;
        let content_layer = ctx.layer(Id::new("palette_list"), Order::Content);

        let mut total_h = HEADER_HEIGHT + 4.0;
        let mut first_sec = true;
        for entry in &self.rows {
            match entry {
                RowEntry::Section(_) => {
                    if !first_sec {
                        total_h += 8.0;
                    }
                    first_sec = false;
                    total_h += SECTION_HEADER_HEIGHT;
                }
                RowEntry::Item(idx) => {
                    let h = if matches!(
                        self.items.get(*idx).map(|i| &i.kind),
                        Some(PaletteItemKind::Calculator(_))
                    ) {
                        76.0
                    } else {
                        ROW_HEIGHT
                    };
                    total_h += h + 2.0;
                }
            }
        }
        total_h += BOTTOM_BAR_HEIGHT + 14.0;
        let max_scroll = (total_h - screen.height()).max(0.0);

        if !Self::any_popup_open(ctx) {
            let wheel = ctx.scroll_area(Id::new("list_scroll"), list_area, content_layer);
            if wheel.y != 0.0 {
                self.disarm_hover(ctx);
                self.scroll_target = (self.scroll_target - wheel.y).clamp(0.0, max_scroll);
            }
        }
        self.scroll_target = self.scroll_target.clamp(0.0, max_scroll);
        let diff = self.scroll_target - self.scroll_offset;
        if diff.abs() > 0.3 {
            let k = 1.0 - (-ctx.dt * 22.0).exp();
            self.scroll_offset += diff * k;
            ctx.request_repaint();
        } else {
            self.scroll_offset = self.scroll_target;
        }

        let sel_target = self.row_y_range(self.selected);
        if let Some((sy, sb)) = sel_target {
            let moved_y = self
                .selection_y
                .step(sy - self.scroll_offset, Tuning::new(0.16, 0.94), ctx.dt);
            let moved_h = self
                .selection_h
                .step(sb - sy, Tuning::new(0.16, 0.94), ctx.dt);
            if moved_y || moved_h {
                ctx.request_repaint();
            }
        }

        // --- 1. CONTENT LAYER: Full-panel scrolling list with EXACT Tinycast EdgeDissolve ---
        let mut clicked_item: Option<usize> = None;
        let mut double_clicked_item: Option<usize> = None;
        {
            // Strong top EdgeDissolve so scrolled rows vanish cleanly before the search bar,
            // and a slightly gentler (yet crisp) bottom dissolve behind the Liquid Glass footer.
            let top_fade = 86.0_f32;
            let bot_fade = 84.0_f32;
            let can_scroll = max_scroll > 0.5;
            let top_dist = self.scroll_offset.max(0.0);
            let bot_dist = (max_scroll - self.scroll_offset).max(0.0);
            let top_mid = 1.0 - (1.0 - 0.04) * (top_dist / top_fade).min(1.0);
            let bot_mid = 1.0 - (1.0 - 0.12) * (bot_dist / bot_fade).min(1.0);
            let dissolve_feather = Feather {
                left: 0.0,
                top: if can_scroll && top_dist > 0.5 { top_fade } else { 0.0 },
                right: 0.0,
                bottom: if can_scroll && bot_dist > 0.5 { bot_fade } else { 0.0 },
            };
            let list_mask = {
                let mut p = ctx.painter(content_layer, list_area);
                p.add_dissolve_mask(list_area, Corner::Radius(0.0), false, dissolve_feather, top_mid, bot_mid)
            };

            let row_w = list_area.width() - LIST_INSET_X * 2.0;

            if sel_target.is_some()
                && !matches!(
                    self.items.get(self.selected).map(|i| &i.kind),
                    Some(PaletteItemKind::Calculator(_))
                )
            {
                let sel_rect = rect(LIST_INSET_X, self.selection_y.value, row_w, self.selection_h.value);
                let mut p = ctx.painter(content_layer, list_area);
                p.with_mask(list_mask, |p| {
                    p.fill(sel_rect, tokens.row_corner(), tokens.selection());
                });
            }

            if self.rows.is_empty() {
                let empty_msg = match self.mode {
                    PaletteMode::Root => "No matching apps, commands, or files",
                    PaletteMode::FileSearch => {
                        if self.query.trim().is_empty() && self.file_filter == FileSearchFilter::All {
                            "Type to search files and folders"
                        } else {
                            self.file_filter.empty_message()
                        }
                    }
                    PaletteMode::ClipboardHistory => {
                        "Clipboard history is empty — copy anything to record it"
                    }
                    PaletteMode::Settings => "",
                };
                let style = TextStyle::new(13.5).weight(Weight::Regular);
                let layout = ctx.text.layout(empty_msg, &style);
                let mut p = ctx.painter(content_layer, list_area);
                p.text_centered(list_area, &layout, tokens.text_tertiary(), 1.0);
            }

            let mut y = HEADER_HEIGHT + 4.0 - self.scroll_offset;
            let mut first_section = true;
            let rows_clone = self.rows.clone();
            for entry in rows_clone {
                match entry {
                    RowEntry::Section(title) => {
                        if !first_section {
                            y += 8.0;
                        }
                        first_section = false;
                        if y + SECTION_HEADER_HEIGHT > 0.0 && y < screen.height() {
                            let style = TextStyle::new(11.5).weight(Weight::Medium);
                            let layout = ctx.text.layout(&title, &style);
                            let mut p = ctx.painter(content_layer, list_area);
                            p.with_mask(list_mask, |p| {
                                p.text(
                                    vec2(LIST_INSET_X + 10.0, y + 3.0),
                                    &layout,
                                    tokens.text_tertiary(),
                                );
                            });
                        }
                        y += SECTION_HEADER_HEIGHT;
                    }
                    RowEntry::Item(idx) => {
                        let item = self.items[idx].clone();
                        let is_calc = matches!(item.kind, PaletteItemKind::Calculator(_));
                        let h = if is_calc { 76.0 } else { ROW_HEIGHT };
                        let r = rect(LIST_INSET_X, y, row_w, h);

                        if r.max.y > 0.0 && r.min.y < screen.height() {
                            let hit_clip = rect(
                                list_area.min.x,
                                HEADER_HEIGHT,
                                list_area.width(),
                                screen.height() - HEADER_HEIGHT - BOTTOM_BAR_HEIGHT,
                            );
                            let resp = ctx.interact(
                                Id::new(("row", &item.id)),
                                r,
                                hit_clip,
                                content_layer,
                                Sense::Click,
                            );
                            if resp.hovered {
                                ctx.cursor = Cursor::Pointer;
                            }
                            if resp.clicked {
                                clicked_item = Some(idx);
                            }
                            if resp.double_clicked {
                                double_clicked_item = Some(idx);
                            }

                            let is_sel = idx == self.selected;

                            if is_calc {
                                let expr_style = TextStyle::new(13.0).weight(Weight::Medium);
                                let val_style = TextStyle::new(26.0).weight(Weight::Semibold);
                                let detail_style = TextStyle::new(11.5).weight(Weight::Regular);
                                let expr_l = ctx.text.layout(&item.subtitle, &expr_style);
                                let val_l = ctx.text.layout(&item.title, &val_style);
                                let detail_l = ctx.text.layout(&item.kind_label, &detail_style);

                                let mut p = ctx.painter(content_layer, list_area);
                                p.with_mask(list_mask, |p| {
                                    let bg = if is_sel { tokens.selection() } else { tokens.card_fill() };
                                    p.fill(r, tokens.card_corner(), bg);
                                    p.stroke(r, tokens.card_corner(), 1.0, tokens.card_stroke());

                                    let left_x = r.min.x + 18.0;
                                    let right_x = r.max.x - 18.0;
                                    p.text(
                                        vec2(left_x, r.center().y - expr_l.size.y * 0.5),
                                        &expr_l,
                                        tokens.text_secondary(),
                                    );
                                    p.text(
                                        vec2(right_x - val_l.size.x, r.center().y - val_l.size.y * 0.5 - 6.0),
                                        &val_l,
                                        tokens.text_primary(),
                                    );
                                    p.text(
                                        vec2(right_x - detail_l.size.x, r.center().y + 12.0),
                                        &detail_l,
                                        tokens.text_tertiary(),
                                    );
                                });
                            } else {
                                let native_icon = self.resolve_native_icon(ctx, &item);
                                let title_style = TextStyle::new(13.5).weight(Weight::Regular);
                                let sub_style = TextStyle::new(11.5).weight(Weight::Regular);

                                // In File Search split-pane, folders render `parent/` muted + `name` primary (Tinycast style)
                                let (folder_prefix, display_title) = if self.mode
                                    == PaletteMode::FileSearch
                                {
                                    if let PaletteItemKind::File(ref f) = item.kind {
                                        if f.is_dir {
                                            if let Some(parent) = split_parent_folder(&f.path) {
                                                let prefix = format!("{parent}/");
                                                let max_chars = 28usize;
                                                let p_len = prefix.chars().count();
                                                let rem = max_chars.saturating_sub(p_len).max(6);
                                                (Some(truncate_chars(&prefix, 16)), truncate_chars(&f.title, rem))
                                            } else {
                                                (None, truncate_chars(&f.title, 26))
                                            }
                                        } else {
                                            (None, truncate_chars(&f.title, 26))
                                        }
                                    } else {
                                        (None, item.title.clone())
                                    }
                                } else {
                                    (None, item.title.clone())
                                };

                                let prefix_l = folder_prefix
                                    .as_deref()
                                    .map(|p| ctx.text.layout(p, &title_style));
                                let title_l = ctx.text.layout(&display_title, &title_style);
                                let kind_l = ctx.text.layout(&item.kind_label, &sub_style);
                                let sub_l = if !item.subtitle.is_empty() && !is_split_mode {
                                    Some(ctx.text.layout(&item.subtitle, &sub_style))
                                } else {
                                    None
                                };

                                let mut p = ctx.painter(content_layer, list_area);
                                p.with_mask(list_mask, |p| {
                                    if !is_sel && self.hover_armed && resp.hovered {
                                        p.fill(r, tokens.row_corner(), tokens.row_hover());
                                    }

                                    let icon_side = if self.mode == PaletteMode::FileSearch {
                                        20.0
                                    } else {
                                        24.0
                                    };
                                    let icon_rect = rect(
                                        r.min.x + 10.0,
                                        r.center().y - icon_side * 0.5,
                                        icon_side,
                                        icon_side,
                                    );
                                    let plain_icon = is_split_mode || item.native_icon_key.is_some();
                                    self.draw_item_icon(
                                        p,
                                        icon_rect,
                                        native_icon,
                                        item.fallback_icon,
                                        item.tint_index,
                                        plain_icon,
                                        tokens,
                                    );

                                    let mut text_x = icon_rect.max.x + 11.0;
                                    if let Some(sub) = &sub_l {
                                        p.text(
                                            vec2(text_x, r.center().y - title_l.size.y * 0.5 - 6.0),
                                            &title_l,
                                            tokens.text_primary(),
                                        );
                                        p.text(
                                            vec2(text_x, r.center().y + 3.0),
                                            sub,
                                            tokens.text_tertiary(),
                                        );
                                    } else {
                                        if let Some(pl) = &prefix_l {
                                            p.text(
                                                vec2(text_x, r.center().y - pl.size.y * 0.5),
                                                pl,
                                                tokens.text_secondary(),
                                            );
                                            text_x += pl.size.x;
                                        }
                                        p.text(
                                            vec2(text_x, r.center().y - title_l.size.y * 0.5),
                                            &title_l,
                                            tokens.text_primary(),
                                        );
                                    }

                                    if !is_split_mode {
                                        p.text(
                                            vec2(
                                                r.max.x - 12.0 - kind_l.size.x,
                                                r.center().y - kind_l.size.y * 0.5,
                                            ),
                                            &kind_l,
                                            tokens.text_tertiary(),
                                        );
                                    }
                                });
                            }
                        }

                        y += h + 2.0;
                    }
                }
            }

            if self.mode == PaletteMode::FileSearch && self.settings.show_info_panel {
                let preview_x = CLIPBOARD_LIST_WIDTH;
                let preview_rect = rect(
                    preview_x + 1.0,
                    HEADER_HEIGHT,
                    screen.width() - preview_x - 1.0,
                    screen.height() - HEADER_HEIGHT - BOTTOM_BAR_HEIGHT + 8.0,
                );
                {
                    let mut p = ctx.painter(content_layer, screen);
                    p.line(
                        vec2(preview_x, HEADER_HEIGHT + 4.0),
                        vec2(preview_x, screen.height() - BOTTOM_BAR_HEIGHT - 4.0),
                        1.0,
                        tokens.separator(),
                    );
                }

                if let Some(PaletteItem {
                    kind: PaletteItemKind::File(hit),
                    ..
                }) = self.items.get(self.selected).cloned()
                {
                    let needs_load = self
                        .file_preview
                        .as_ref()
                        .map(|m| m.path != hit.path)
                        .unwrap_or(true);
                    if needs_load {
                        self.file_preview = Some(FilePreviewData::load(&hit.path, &hit.title, hit.is_dir));
                    }

                    if let Some(meta) = self.file_preview.clone() {
                        let pad_x = 18.0;
                        let inner_w = preview_rect.width() - pad_x * 2.0;
                        let stage_h = 192.0;
                        let stage_rect = rect(
                            preview_rect.min.x + pad_x,
                            preview_rect.min.y + 8.0,
                            inner_w,
                            stage_h,
                        );

                        // Top Preview Stage: folder outline, image/GIF/video/PDF media, or syntax-highlighted code
                        if meta.is_dir {
                            if let Some(img) = self.outlined_folder_img {
                                let icon_r = Rect::from_center_size(stage_rect.center(), vec2(44.0, 44.0));
                                let mut p = ctx.painter(content_layer, stage_rect);
                                p.image(
                                    icon_r,
                                    Corner::Radius(0.0),
                                    img,
                                    Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                                    tokens.text_tertiary(),
                                );
                            }
                        } else if let Some(mkind) = meta.media_kind {
                            // Keep inline video/audio player synchronized with selected file
                            if matches!(mkind, MediaKind::Video | MediaKind::Audio) {
                                let same = self
                                    .media_player
                                    .as_ref()
                                    .map(|p| p.path() == meta.path)
                                    .unwrap_or(false);
                                if !same {
                                    self.stop_media(ctx);
                                    self.media_player = Some(InlineMediaPlayer::open(
                                        &meta.path,
                                        mkind == MediaKind::Video,
                                        self.waker_slot.clone(),
                                    ));
                                }
                                if let Some(player) = &self.media_player
                                    && let Some((seq, fw, fh, rgba)) =
                                        player.take_new_frame(self.live_video_seq)
                                {
                                    if let Some((old_id, _, _)) = self.live_video_frame.take() {
                                        ctx.remove_image(old_id);
                                    }
                                    let id = ctx.add_image(fw, fh, rgba);
                                    self.live_video_frame = Some((id, fw, fh));
                                    self.live_video_seq = seq;
                                }
                            } else if self.media_player.is_some() {
                                self.stop_media(ctx);
                            }

                            // Upload static/GIF/SVG/poster frames to GPU when selected file changes
                            if self.gpu_media_path.as_deref() != Some(&meta.path) {
                                for (old_id, _, _, _) in self.gpu_media_frames.drain(..) {
                                    ctx.remove_image(old_id);
                                }
                                self.gpu_media_path = Some(meta.path.clone());
                                self.gpu_media_is_video = mkind == MediaKind::Video;
                                self.gpu_media_transparent = mkind == MediaKind::Svg;
                                self.gif_start_time = ctx.time;
                                self.gif_paused = false;
                            }
                            if mkind != MediaKind::Audio
                                && self.gpu_media_frames.is_empty()
                                && let Some(loaded) = self.media_cache.get_or_request(&meta.path, mkind)
                            {
                                match loaded {
                                    PreviewMedia::Static(f) => {
                                        self.gpu_media_transparent = f.has_transparency;
                                        let id = ctx.add_image(f.width, f.height, f.rgba);
                                        self.gpu_media_frames.push((id, f.width, f.height, Duration::ZERO));
                                    }
                                    PreviewMedia::VideoPoster(f) => {
                                        self.gpu_media_transparent = false;
                                        let id = ctx.add_image(f.width, f.height, f.rgba);
                                        self.gpu_media_frames.push((id, f.width, f.height, Duration::ZERO));
                                        self.gpu_media_is_video = true;
                                    }
                                    PreviewMedia::Animated(frames) => {
                                        self.gpu_media_transparent = frames.first().is_some_and(|f| f.has_transparency);
                                        for f in frames {
                                            let id = ctx.add_image(f.width, f.height, f.rgba);
                                            self.gpu_media_frames.push((id, f.width, f.height, f.delay));
                                        }
                                        self.gif_start_time = ctx.time;
                                    }
                                    PreviewMedia::None => {}
                                }
                            }

                            if mkind == MediaKind::Audio {
                                // Native Audio Preview Stage: frosted waveform card + Liquid Glass scrubber
                                let playing = self
                                    .media_player
                                    .as_ref()
                                    .map(|p| p.is_playing())
                                    .unwrap_or(false);
                                let now_t = ctx.time as f32;
                                {
                                    let mut p = ctx.painter(content_layer, stage_rect);
                                    p.fill(stage_rect, tokens.card_corner(), tokens.card_fill());
                                    p.stroke(stage_rect, tokens.card_corner(), 1.0, tokens.card_stroke());
                                    let center = vec2(stage_rect.center().x, stage_rect.center().y - 18.0);
                                    p.icon(center, 34.0, Icon::Music, tokens.text_secondary());
                                    // Subtle animated audio level bars beneath icon
                                    let bars = 15;
                                    let bar_w = 3.0;
                                    let gap = 4.0;
                                    let total_w = bars as f32 * bar_w + (bars - 1) as f32 * gap;
                                    let start_x = center.x - total_w * 0.5;
                                    let base_y = center.y + 34.0;
                                    for b in 0..bars {
                                        let phase = (now_t * 5.2 + b as f32 * 0.75).sin().abs();
                                        let bh = if playing {
                                            5.0 + phase * 18.0
                                        } else {
                                            4.0 + ((b as f32 * 1.3).sin().abs() * 8.0)
                                        };
                                        let br = rect(
                                            start_x + b as f32 * (bar_w + gap),
                                            base_y - bh * 0.5,
                                            bar_w,
                                            bh,
                                        );
                                        p.fill(
                                            br,
                                            Corner::Capsule,
                                            if playing {
                                                Color::hex(0x60A5FA).fade(0.85)
                                            } else {
                                                tokens.text_tertiary().fade(0.5)
                                            },
                                        );
                                    }
                                }
                                if playing {
                                    ctx.request_repaint_after(Duration::from_millis(45));
                                }
                                if !self.preview_fullscreen
                                    && let Some(player) = &self.media_player
                                {
                                    let bar_r = rect(
                                        stage_rect.min.x + 10.0,
                                        stage_rect.max.y - 38.0,
                                        stage_rect.width() - 20.0,
                                        30.0,
                                    );
                                    let (ov_r, narrow, toggle_fs) = draw_media_control_bar(
                                        ctx,
                                        content_layer,
                                        stage_rect,
                                        bar_r,
                                        player,
                                        tokens,
                                        self.settings.dark,
                                        false,
                                        "inline",
                                    );
                                    if ov_r.width() > 0.0 {
                                        media_overflow_anchor = ov_r;
                                        media_overflow_narrow = narrow;
                                    }
                                    if toggle_fs {
                                        self.preview_fullscreen = !self.preview_fullscreen;
                                    }
                                }
                            } else if !self.gpu_media_frames.is_empty() || self.live_video_frame.is_some() {
                                // Select active frame (live decoded video frame > GIF animation > static/SVG/poster)
                                let (img_id, iw, ih) = if mkind == MediaKind::Video
                                    && let Some((vid, vw, vh)) = self.live_video_frame
                                {
                                    (vid, vw, vh)
                                } else {
                                    let frame_idx =
                                        if self.gpu_media_frames.len() > 1 && !self.gif_paused {
                                            let total_ms: u64 = self
                                                .gpu_media_frames
                                                .iter()
                                                .map(|(_, _, _, d)| d.as_millis().max(25) as u64)
                                                .sum();
                                            let elapsed_ms = (((ctx.time - self.gif_start_time)
                                                .max(0.0)
                                                * 1000.0)
                                                as u64)
                                                % total_ms.max(1);
                                            let mut acc = 0u64;
                                            let mut picked = 0usize;
                                            for (i, (_, _, _, d)) in
                                                self.gpu_media_frames.iter().enumerate()
                                            {
                                                acc += d.as_millis().max(25) as u64;
                                                if elapsed_ms < acc {
                                                    picked = i;
                                                    break;
                                                }
                                            }
                                            let next_delay = self.gpu_media_frames[picked]
                                                .3
                                                .max(Duration::from_millis(25));
                                            ctx.request_repaint_after(next_delay);
                                            picked
                                        } else {
                                            0
                                        };
                                    let (id, w, h, _) = self.gpu_media_frames[frame_idx];
                                    (id, w, h)
                                };

                                let fitted = fit_aspect(stage_rect, iw as f32, ih as f32);
                                {
                                    let mut p = ctx.painter(content_layer, stage_rect);
                                    let corner = if self.gpu_media_transparent || mkind == MediaKind::Svg {
                                        Corner::Radius(0.0)
                                    } else {
                                        tokens.card_corner()
                                    };
                                    p.image(
                                        fitted,
                                        corner,
                                        img_id,
                                        Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                                        Color::WHITE,
                                    );
                                    // Only draw subtle card border on opaque photos/videos/PDFs (clean float for SVGs & transparent PNGs)
                                    if !self.gpu_media_transparent && mkind != MediaKind::Svg {
                                        p.stroke(fitted, corner, 1.0, tokens.card_stroke());
                                    }
                                }

                                // Full Liquid Glass Video Controls (skip inline bar while fullscreen overlay is active!)
                                if !self.preview_fullscreen
                                    && mkind == MediaKind::Video
                                    && let Some(player) = &self.media_player
                                {
                                    let bar_w = (fitted.width() - 12.0).clamp(160.0, stage_rect.width() - 8.0);
                                    let bar_r = rect(
                                        fitted.center().x - bar_w * 0.5,
                                        fitted.max.y - 36.0,
                                        bar_w,
                                        30.0,
                                    );
                                    let (ov_r, narrow, toggle_fs) = draw_media_control_bar(
                                        ctx,
                                        content_layer,
                                        stage_rect,
                                        bar_r,
                                        player,
                                        tokens,
                                        self.settings.dark,
                                        false,
                                        "inline",
                                    );
                                    if ov_r.width() > 0.0 {
                                        media_overflow_anchor = ov_r;
                                        media_overflow_narrow = narrow;
                                    }
                                    if toggle_fs {
                                        self.preview_fullscreen = !self.preview_fullscreen;
                                    }
                                } else if self.gpu_media_frames.len() > 1 {
                                    let badge_r = rect(fitted.max.x - 32.0, fitted.max.y - 32.0, 24.0, 24.0);
                                    let gif_resp = ctx.interact(
                                        Id::new(("gif_toggle", &meta.path)),
                                        badge_r,
                                        stage_rect,
                                        content_layer,
                                        Sense::Click,
                                    );
                                    if gif_resp.hovered {
                                        ctx.cursor = Cursor::Pointer;
                                    }
                                    let mut p = ctx.painter(content_layer, stage_rect);
                                    p.fill(badge_r, Corner::Capsule, Color::black(0.55));
                                    p.icon(
                                        badge_r.center(),
                                        12.0,
                                        if self.gif_paused { Icon::Play } else { Icon::Pause },
                                        Color::WHITE,
                                    );
                                    if gif_resp.clicked {
                                        self.gif_paused = !self.gif_paused;
                                    }
                                }
                            } else if let Some(img) = self.outlined_file_img {
                                let icon_r = Rect::from_center_size(stage_rect.center(), vec2(44.0, 44.0));
                                let mut p = ctx.painter(content_layer, stage_rect);
                                p.image(
                                    icon_r,
                                    Corner::Radius(0.0),
                                    img,
                                    Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                                    tokens.text_tertiary(),
                                );
                            }
                        } else if let Some(lines) = &meta.highlighted_lines {
                            // Syntax-highlighted monospace code preview (wrap-safe across every line)
                            let code_style = TextStyle::new(10.5).mono();
                            let line_h = 14.0;
                            let mut laid_out: Vec<Vec<(std::rc::Rc<rust_glass::text::TextLayout>, Color)>> =
                                Vec::with_capacity(lines.len());
                            for hl in lines {
                                let mut row = Vec::with_capacity(hl.spans.len());
                                for sp in &hl.spans {
                                    let l = ctx.text.layout(&sp.text, &code_style);
                                    row.push((l, sp.kind.color(tokens.dark)));
                                }
                                laid_out.push(row);
                            }
                            let mut p = ctx.painter(content_layer, stage_rect);
                            p.fill(stage_rect, tokens.card_corner(), tokens.card_fill());
                            p.stroke(stage_rect, tokens.card_corner(), 1.0, tokens.card_stroke());
                            let mut cy = stage_rect.min.y + 8.0;
                            for row in &laid_out {
                                if cy + line_h > stage_rect.max.y - 4.0 {
                                    break;
                                }
                                let mut cx = stage_rect.min.x + 10.0;
                                for (l, col) in row {
                                    if cx > stage_rect.max.x - 8.0 {
                                        break;
                                    }
                                    p.text(vec2(cx, cy), l, *col);
                                    cx += l.size.x;
                                }
                                cy += line_h;
                            }
                        } else if let Some(img) = self.outlined_file_img {
                            let icon_r = Rect::from_center_size(stage_rect.center(), vec2(44.0, 44.0));
                            let mut p = ctx.painter(content_layer, stage_rect);
                            p.image(
                                icon_r,
                                Corner::Radius(0.0),
                                img,
                                Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                                tokens.text_tertiary(),
                            );
                        }

                        // Bottom "Information" metadata table (exact Tinycast FileSearchInfoSection)
                        let info_top = stage_rect.max.y + 10.0;
                        let info_hdr_style = TextStyle::new(11.5).weight(Weight::Medium);
                        let row_lbl_style = TextStyle::new(11.0).weight(Weight::Regular);
                        let row_val_style = TextStyle::new(11.0).weight(Weight::Medium);
                        let hdr_l = ctx.text.layout("Information", &info_hdr_style);

                        let mut info_rows: Vec<(&str, String)> = vec![
                            ("Name", truncate_middle(&meta.name, 42)),
                            ("Where", truncate_middle(&meta.parent_display, 42)),
                            ("Type", meta.type_name.clone()),
                        ];
                        if let Some(sz) = &meta.size_display {
                            info_rows.push(("Size", sz.clone()));
                        }
                        if let Some(cr) = &meta.created_display {
                            info_rows.push(("Created", cr.clone()));
                        }
                        if let Some(mo) = &meta.modified_display {
                            info_rows.push(("Modified", mo.clone()));
                        }

                        let row_layouts: Vec<_> = info_rows
                            .iter()
                            .map(|(k, v)| {
                                (
                                    ctx.text.layout(k, &row_lbl_style),
                                    ctx.text.layout(v, &row_val_style),
                                )
                            })
                            .collect();

                        let mut p = ctx.painter(content_layer, preview_rect);
                        p.text(
                            vec2(preview_rect.min.x + pad_x, info_top),
                            &hdr_l,
                            tokens.text_secondary(),
                        );

                        let mut ry = info_top + hdr_l.size.y + 8.0;
                        let row_h = 22.0;
                        for (i, (kl, vl)) in row_layouts.iter().enumerate() {
                            if ry + row_h > preview_rect.max.y {
                                break;
                            }
                            if i > 0 {
                                p.line(
                                    vec2(preview_rect.min.x + pad_x, ry),
                                    vec2(preview_rect.max.x - pad_x, ry),
                                    1.0,
                                    tokens.separator(),
                                );
                            }
                            let cy = ry + row_h * 0.5;
                            p.text(
                                vec2(preview_rect.min.x + pad_x, cy - kl.size.y * 0.5),
                                kl,
                                tokens.text_secondary(),
                            );
                            p.text(
                                vec2(preview_rect.max.x - pad_x - vl.size.x, cy - vl.size.y * 0.5),
                                vl,
                                tokens.text_primary(),
                            );
                            ry += row_h;
                        }
                    }
                }
            }

            if self.mode == PaletteMode::ClipboardHistory {
                let preview_x = CLIPBOARD_LIST_WIDTH;
                let preview_rect = rect(
                    preview_x + 1.0,
                    HEADER_HEIGHT,
                    screen.width() - preview_x - 1.0,
                    screen.height() - HEADER_HEIGHT - BOTTOM_BAR_HEIGHT,
                );
                {
                    let mut p = ctx.painter(content_layer, screen);
                    p.line(
                        vec2(preview_x, HEADER_HEIGHT + 4.0),
                        vec2(preview_x, screen.height() - BOTTOM_BAR_HEIGHT - 8.0),
                        1.0,
                        tokens.separator(),
                    );
                }

                if let Some(PaletteItem {
                    kind: PaletteItemKind::Clipboard(entry),
                    ..
                }) = self.items.get(self.selected).cloned()
                {
                    let body_rect = preview_rect.shrink(16.0);
                    let body_style = TextStyle::new(13.0).wrap(body_rect.width());
                    let body_l = ctx.text.layout(&entry.text, &body_style);
                    let meta = format!(
                        "{} characters · {} lines{}",
                        entry.chars,
                        entry.lines,
                        if entry.pinned { " · Pinned" } else { "" }
                    );
                    let meta_style = TextStyle::new(11.5).weight(Weight::Medium);
                    let meta_l = ctx.text.layout(&meta, &meta_style);

                    let mut p = ctx.painter(content_layer, preview_rect);
                    p.text(body_rect.min, &body_l, tokens.text_primary());
                    p.text(
                        vec2(body_rect.min.x, preview_rect.max.y - meta_l.size.y - 8.0),
                        &meta_l,
                        tokens.text_tertiary(),
                    );
                }
            }
        }

        if let Some(idx) = double_clicked_item {
            self.selected = idx;
            self.execute_primary(ctx);
        } else if let Some(idx) = clicked_item {
            self.selected = idx;
        }

        let mut filter_btn_rect = Rect::default();
        // --- 2. FLOATING TRANSPARENT HEADER ---
        let bar_layer = ctx.layer(Id::new("palette_bars"), Order::Bar);
        {
            let header_rect = rect(0.0, 0.0, screen.width(), HEADER_HEIGHT);
            let icon_center = vec2(LIST_INSET_X + 22.0, HEADER_HEIGHT * 0.5 + 2.0);

            if self.mode != PaletteMode::Root {
                let back_rect = Rect::from_center_size(icon_center, vec2(28.0, 28.0));
                let back_resp = ctx.interact(
                    Id::new("header_back"),
                    back_rect,
                    header_rect,
                    bar_layer,
                    Sense::Click,
                );
                if back_resp.hovered {
                    ctx.cursor = Cursor::Pointer;
                }
                let h = ctx.animate_bool(back_resp.id, back_resp.hovered, Tuning::SNAP);
                let mut p = ctx.painter(bar_layer, header_rect);
                p.fill(back_rect, Corner::Capsule, tokens.row_hover().fade(h));
                p.icon(icon_center, 19.5, Icon::ChevronLeft, tokens.text_secondary());
                if back_resp.clicked {
                    self.switch_mode(PaletteMode::Root, ctx);
                }
            } else {
                let mut p = ctx.painter(bar_layer, header_rect);
                p.icon(icon_center, 21.5, Icon::Search, tokens.text_tertiary());
            }

            let field_x = LIST_INSET_X + 45.0;
            let search_style = TextStyle::new(19.0).weight(Weight::Regular);
            let placeholder = match self.mode {
                PaletteMode::Root => "Search for apps and commands...",
                PaletteMode::FileSearch => "Search files and folders...",
                PaletteMode::ClipboardHistory => "Search clipboard history...",
                PaletteMode::Settings => "",
            };
            let display_text = if self.query.is_empty() { placeholder } else { &self.query };
            let text_layout = ctx.text.layout(display_text, &search_style);
            let text_y = HEADER_HEIGHT * 0.5 + 2.0 - text_layout.size.y * 0.5;
            let focused = ctx.input.focused;
            let popup_open = Self::any_popup_open(ctx);
            let blink_phase = ((ctx.time - self.caret_blink_anchor) % 1.06) < 0.56;

            {
                let mut p = ctx.painter(bar_layer, header_rect);
                p.text(
                    vec2(field_x, text_y),
                    &text_layout,
                    if self.query.is_empty() {
                        tokens.text_tertiary()
                    } else {
                        tokens.text_primary()
                    },
                );
                if focused && !popup_open && blink_phase {
                    let caret_x = if self.query.is_empty() {
                        field_x
                    } else {
                        field_x + text_layout.size.x + 1.5
                    };
                    p.fill(
                        rect(caret_x, text_y + 2.0, 1.8, text_layout.size.y - 4.0),
                        Corner::Radius(1.0),
                        tokens.text_primary(),
                    );
                }
            }
            ctx.request_repaint_after(Duration::from_millis(530));

            let right_y = HEADER_HEIGHT * 0.5 + 2.0;
            match self.mode {
                PaletteMode::Root => {
                    let tab_left = self.draw_keycap(
                        ctx,
                        bar_layer,
                        header_rect,
                        screen.width() - 16.0,
                        right_y,
                        "⇥",
                        1.0,
                        1.0,
                        tokens,
                    );
                    let lbl_style = TextStyle::new(12.0).weight(Weight::Medium);
                    let lbl = ctx.text.layout("Search Files", &lbl_style);
                    let hit_r = rect(tab_left - lbl.size.x - 14.0, right_y - 14.0, lbl.size.x + 42.0, 28.0);
                    let resp = ctx.interact(
                        Id::new("header_files_pill"),
                        hit_r,
                        header_rect,
                        bar_layer,
                        Sense::Click,
                    );
                    if resp.hovered {
                        ctx.cursor = Cursor::Pointer;
                    }
                    let mut p = ctx.painter(bar_layer, header_rect);
                    p.text(
                        vec2(tab_left - lbl.size.x - 7.0, right_y - lbl.size.y * 0.5),
                        &lbl,
                        if resp.hovered { tokens.text_primary() } else { tokens.text_secondary() },
                    );
                    if resp.clicked {
                        self.switch_mode(PaletteMode::FileSearch, ctx);
                    }
                }
                PaletteMode::FileSearch => {
                    let filter_popup_id = Id::new(FILTER_POPUP_KEY);
                    let lbl_style = TextStyle::new(12.5).weight(Weight::Medium);
                    let lbl = ctx.text.layout(self.file_filter.title(), &lbl_style);
                    let btn_w = lbl.size.x + 48.0;
                    let btn_h = 28.0;
                    filter_btn_rect = rect(
                        screen.width() - 14.0 - btn_w,
                        right_y - btn_h * 0.5,
                        btn_w,
                        btn_h,
                    );
                    let resp = ctx.interact(
                        Id::new("header_file_filter_btn"),
                        filter_btn_rect,
                        header_rect,
                        bar_layer,
                        Sense::Click,
                    );
                    if resp.hovered {
                        ctx.cursor = Cursor::Pointer;
                    }
                    let active_or_hover = resp.hovered || ctx.popup_open(filter_popup_id);
                    let h = ctx.animate_bool(resp.id, active_or_hover, Tuning::SNAP);
                    let mut p = ctx.painter(bar_layer, header_rect);
                    if h > 0.01 {
                        p.fill(filter_btn_rect, tokens.filter_btn_corner(), tokens.row_hover().fade(h));
                    }
                    let ink = if active_or_hover {
                        tokens.text_primary()
                    } else {
                        tokens.text_secondary()
                    };
                    // Left filter icon (bullet-list glyph for All Types, or category icon)
                    let ic_x = filter_btn_rect.min.x + 14.0;
                    if self.file_filter == FileSearchFilter::All {
                        for row_i in -1..=1 {
                            let y = right_y + row_i as f32 * 3.6;
                            p.fill(rect(ic_x - 5.5, y - 0.85, 1.7, 1.7), Corner::Capsule, ink);
                            p.line(vec2(ic_x - 2.0, y), vec2(ic_x + 5.0, y), 1.35, ink);
                        }
                    } else {
                        p.icon(vec2(ic_x, right_y), 14.0, self.file_filter.icon(), ink);
                    }
                    p.text(
                        vec2(ic_x + 11.0, right_y - lbl.size.y * 0.5),
                        &lbl,
                        ink,
                    );
                    // Right small downward chevron
                    let chev_x = filter_btn_rect.max.x - 13.0;
                    p.line(
                        vec2(chev_x - 3.2, right_y - 1.4),
                        vec2(chev_x, right_y + 2.0),
                        1.3,
                        ink,
                    );
                    p.line(
                        vec2(chev_x, right_y + 2.0),
                        vec2(chev_x + 3.2, right_y - 1.4),
                        1.3,
                        ink,
                    );
                    if resp.clicked {
                        let next = !ctx.popup_open(filter_popup_id);
                        Self::close_all_popups(ctx);
                        ctx.set_popup(filter_popup_id, next);
                        self.popover_selected = FileSearchFilter::ALL
                            .iter()
                            .position(|&f| f == self.file_filter)
                            .unwrap_or(0);
                    }
                }
                PaletteMode::ClipboardHistory => {
                    let badge = format!("{} items", self.items.len());
                    let lbl_style = TextStyle::new(11.5).weight(Weight::Medium);
                    let lbl = ctx.text.layout(&badge, &lbl_style);
                    let mut p = ctx.painter(bar_layer, header_rect);
                    p.text(
                        vec2(screen.width() - 16.0 - lbl.size.x, right_y - lbl.size.y * 0.5),
                        &lbl,
                        tokens.text_tertiary(),
                    );
                }
                PaletteMode::Settings => {}
            }
        }

        // --- 3. FLOATING LIQUID GLASS BOTTOM BAR ---
        let bar_y = screen.height() - BOTTOM_BAR_HEIGHT;
        let center_y = bar_y + BOTTOM_BAR_HEIGHT * 0.5 - 2.0;

        let menu_popup_id = Id::new(MENU_POPUP_KEY);
        let actions_popup_id = Id::new(ACTIONS_POPUP_KEY);
        let filter_popup_id = Id::new(FILTER_POPUP_KEY);
        let media_overflow_id = Id::new(MEDIA_OVERFLOW_POPUP_KEY);

        let menu_btn_rect = Rect::from_center_size(
            vec2(12.0 + MENU_BUTTON_SIZE * 0.5, center_y),
            vec2(MENU_BUTTON_SIZE, MENU_BUTTON_SIZE),
        );
        let menu_resp = ctx.interact(
            Id::new("footer_menu_btn"),
            menu_btn_rect,
            screen,
            bar_layer,
            Sense::Click,
        );
        if menu_resp.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        if menu_resp.clicked {
            let next = !ctx.popup_open(menu_popup_id);
            ctx.set_popup(actions_popup_id, false);
            ctx.set_popup(menu_popup_id, next);
            self.popover_selected = 0;
        }
        {
            let gel = PressEffect::update(ctx, &menu_resp, 1.0);
            let pop_t = popup_progress(ctx, menu_popup_id);
            let fade = 1.0 - popup_presence(pop_t);
            if fade > 0.01 {
                let mut g = Glass::new(gel.rect, tokens.capsule_corner(), tokens.floating_glass());
                g.darkness = if self.settings.dark { 1.0 } else { 0.0 };
                ctx.prepare_glass(Id::new("glass_menu_btn"), &mut g, false);
                gel.apply(&mut g);
                g.presence = fade;
                let mut p = ctx.painter(bar_layer, screen);
                p.glass(&g);

                let c = tokens.text_primary().fade(fade);
                let cx = gel.rect.center().x;
                let cy = gel.rect.center().y;
                let half_w = 5.5 * gel.scale;
                let dy = 2.4 * gel.scale;
                p.line(vec2(cx - half_w, cy - dy), vec2(cx + half_w, cy - dy), 1.5, c);
                p.line(vec2(cx - half_w, cy + dy), vec2(cx + half_w, cy + dy), 1.5, c);
            }
        }

        let primary_label = self.primary_action_label();
        let lbl_style = TextStyle::new(12.5).weight(Weight::Medium);
        let primary_l = ctx.text.layout(primary_label, &lbl_style);
        let actions_l = ctx.text.layout("Actions", &lbl_style);

        let primary_btn_w = primary_l.size.x + 44.0;
        let actions_btn_w = actions_l.size.x + 74.0;
        let capsule_h = 36.0;
        let capsule_pad = 4.0;
        let capsule_w = primary_btn_w + actions_btn_w + capsule_pad * 2.0 + 4.0;
        let capsule_rect = rect(
            screen.width() - 12.0 - capsule_w,
            center_y - capsule_h * 0.5,
            capsule_w,
            capsule_h,
        );
        let primary_btn_rect = rect(
            capsule_rect.min.x + capsule_pad,
            capsule_rect.min.y + capsule_pad,
            primary_btn_w,
            capsule_h - capsule_pad * 2.0,
        );
        let actions_btn_rect = rect(
            primary_btn_rect.max.x + 4.0,
            capsule_rect.min.y + capsule_pad,
            actions_btn_w,
            capsule_h - capsule_pad * 2.0,
        );

        let primary_resp = ctx.interact(
            Id::new("footer_primary_btn"),
            primary_btn_rect,
            screen,
            bar_layer,
            Sense::Click,
        );
        let actions_resp = ctx.interact(
            Id::new("footer_actions_btn"),
            actions_btn_rect,
            screen,
            bar_layer,
            Sense::Click,
        );
        if primary_resp.hovered || actions_resp.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        if primary_resp.clicked {
            self.execute_primary(ctx);
        }
        if actions_resp.clicked {
            let next = !ctx.popup_open(actions_popup_id);
            Self::close_all_popups(ctx);
            ctx.set_popup(actions_popup_id, next);
            self.popover_selected = 0;
            self.action_search.clear();
            self.action_scroll = 0.0;
        }

        let capsule_resp = Response {
            id: Id::new("footer_capsule_gel"),
            rect: capsule_rect,
            hovered: primary_resp.hovered || actions_resp.hovered,
            held: primary_resp.held || actions_resp.held,
            pressed: primary_resp.pressed || actions_resp.pressed,
            released: primary_resp.released || actions_resp.released,
            clicked: false,
            double_clicked: false,
            secondary_clicked: false,
            focused: false,
            changed: false,
            delta: if primary_resp.held { primary_resp.delta } else { actions_resp.delta },
            pointer: primary_resp.pointer.or(actions_resp.pointer),
        };
        let cap_gel = PressEffect::update(ctx, &capsule_resp, 1.0);
        let primary_hover = ctx.animate_bool(primary_resp.id, primary_resp.hovered, Tuning::SNAP);
        let actions_hover = ctx.animate_bool(
            actions_resp.id,
            actions_resp.hovered || ctx.popup_open(actions_popup_id),
            Tuning::SNAP,
        );

        let delta_center = cap_gel.rect.center() - capsule_rect.center();
        let draw_primary = primary_btn_rect.translate(delta_center);
        let draw_actions = actions_btn_rect.translate(delta_center);
        let act_pop_t = popup_progress(ctx, actions_popup_id);
        let capsule_fade = 1.0 - popup_presence(act_pop_t) * 0.45;

        {
            let mut g = Glass::new(cap_gel.rect, tokens.capsule_corner(), tokens.floating_glass());
            g.darkness = if self.settings.dark { 1.0 } else { 0.0 };
            ctx.prepare_glass(Id::new("glass_action_capsule"), &mut g, false);
            cap_gel.apply(&mut g);
            g.presence = capsule_fade;
            let mut p = ctx.painter(bar_layer, screen);
            p.glass(&g);

            if primary_hover > 0.01 {
                p.fill(draw_primary, tokens.capsule_corner(), tokens.row_hover().fade(primary_hover));
            }
            if actions_hover > 0.01 {
                p.fill(
                    draw_actions,
                    tokens.capsule_corner(),
                    tokens.selection().fade(actions_hover * 0.85),
                );
            }

            p.text_scaled(
                vec2(draw_primary.min.x + 11.0, draw_primary.center().y - primary_l.size.y * 0.5),
                &primary_l,
                tokens.text_primary().fade(capsule_fade),
                cap_gel.scale,
                cap_gel.rect.center(),
            );
            p.text_scaled(
                vec2(draw_actions.min.x + 9.0, draw_actions.center().y - actions_l.size.y * 0.5),
                &actions_l,
                tokens.text_secondary().fade(capsule_fade),
                cap_gel.scale,
                cap_gel.rect.center(),
            );
        }
        self.draw_keycap(
            ctx,
            bar_layer,
            screen,
            draw_primary.max.x - 5.0,
            draw_primary.center().y,
            "↵",
            cap_gel.scale,
            capsule_fade,
            tokens,
        );
        let k_left = self.draw_keycap(
            ctx,
            bar_layer,
            screen,
            draw_actions.max.x - 5.0,
            draw_actions.center().y,
            "K",
            cap_gel.scale,
            capsule_fade,
            tokens,
        );
        self.draw_keycap(
            ctx,
            bar_layer,
            screen,
            k_left - 3.5,
            draw_actions.center().y,
            "Ctrl",
            cap_gel.scale,
            capsule_fade,
            tokens,
        );

        // --- 3b. FULLSCREEN / QUICK LOOK PREVIEW OVERLAY (fills the entire Atlas window) ---
        if self.preview_fullscreen && self.mode == PaletteMode::FileSearch {
            let fs_layer = ctx.layer(Id::new("preview_fullscreen_overlay"), Order::Modal);
            let fs_rect = screen;
            // Block clicks from passing through to the underlying list/bars
            ctx.interact(Id::new("fs_modal_blocker"), fs_rect, fs_rect, fs_layer, Sense::Hover);
            let close_r = rect(fs_rect.max.x - 42.0, fs_rect.min.y + 12.0, 30.0, 30.0);
            let close_resp = ctx.interact(
                Id::new("fs_close_btn"),
                close_r,
                fs_rect,
                fs_layer,
                Sense::Click,
            );
            if close_resp.hovered {
                ctx.cursor = Cursor::Pointer;
            }
            {
                let mut p = ctx.painter(fs_layer, fs_rect);
                p.fill(
                    fs_rect,
                    Corner::Radius(0.0),
                    if self.settings.dark { Color::black(0.88) } else { Color::white(0.92) },
                );
            }

            let media_box = fs_rect.shrink(18.0);
            if let Some(meta) = self.file_preview.clone() {
                if let Some(mkind) = meta.media_kind {
                    if mkind == MediaKind::Audio {
                        let playing = self.media_player.as_ref().map(|p| p.is_playing()).unwrap_or(false);
                        let title_l = ctx.text.layout(&meta.name, &TextStyle::new(16.0).weight(Weight::Medium));
                        {
                            let mut p = ctx.painter(fs_layer, fs_rect);
                            p.icon(vec2(fs_rect.center().x, fs_rect.center().y - 36.0), 52.0, Icon::Music, tokens.text_secondary());
                            p.text(
                                vec2(fs_rect.center().x - title_l.size.x * 0.5, fs_rect.center().y + 16.0),
                                &title_l,
                                tokens.text_primary(),
                            );
                        }
                        if playing {
                            ctx.request_repaint_after(Duration::from_millis(45));
                        }
                    } else if let Some((img_id, iw, ih)) = self
                        .live_video_frame
                        .or_else(|| self.gpu_media_frames.first().map(|&(id, w, h, _)| (id, w, h)))
                    {
                        let fitted = fit_aspect(media_box, iw as f32, ih as f32);
                        let mut p = ctx.painter(fs_layer, fs_rect);
                        let corner = if self.gpu_media_transparent || mkind == MediaKind::Svg {
                            Corner::Radius(0.0)
                        } else {
                            Corner::Radius(12.0)
                        };
                        p.image(
                            fitted,
                            corner,
                            img_id,
                            Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                            Color::WHITE,
                        );
                    }
                    if matches!(mkind, MediaKind::Video | MediaKind::Audio)
                        && let Some(player) = &self.media_player
                    {
                        let bar_w = (fs_rect.width() - 64.0).min(480.0);
                        let bar_r = rect(
                            fs_rect.center().x - bar_w * 0.5,
                            fs_rect.max.y - 46.0,
                            bar_w,
                            34.0,
                        );
                        let (ov_r, narrow, toggle_fs) = draw_media_control_bar(
                            ctx,
                            fs_layer,
                            fs_rect,
                            bar_r,
                            player,
                            tokens,
                            self.settings.dark,
                            true,
                            "fs",
                        );
                        if ov_r.width() > 0.0 {
                            media_overflow_anchor = ov_r;
                            media_overflow_narrow = narrow;
                        }
                        if toggle_fs {
                            self.preview_fullscreen = false;
                        }
                    }
                } else if let Some(lines) = &meta.highlighted_lines {
                    let code_style = TextStyle::new(12.5).mono();
                    let mut laid_out: Vec<Vec<(std::rc::Rc<rust_glass::text::TextLayout>, Color)>> =
                        Vec::with_capacity(lines.len());
                    for hl in lines {
                        let mut row = Vec::with_capacity(hl.spans.len());
                        for sp in &hl.spans {
                            row.push((ctx.text.layout(&sp.text, &code_style), sp.kind.color(tokens.dark)));
                        }
                        laid_out.push(row);
                    }
                    let mut p = ctx.painter(fs_layer, media_box);
                    p.fill(media_box, Corner::Radius(12.0), tokens.card_fill());
                    p.stroke(media_box, Corner::Radius(12.0), 1.0, tokens.card_stroke());
                    let mut cy = media_box.min.y + 14.0;
                    for row in &laid_out {
                        let mut cx = media_box.min.x + 16.0;
                        for (l, col) in row {
                            p.text(vec2(cx, cy), l, *col);
                            cx += l.size.x;
                        }
                        cy += 18.0;
                    }
                }
            }

            {
                let mut g = Glass::new(close_r, Corner::Capsule, tokens.floating_glass());
                g.darkness = if self.settings.dark { 1.0 } else { 0.0 };
                ctx.prepare_glass(Id::new("glass_fs_close"), &mut g, false);
                let mut p = ctx.painter(fs_layer, fs_rect);
                p.glass(&g);
                p.icon(close_r.center(), 14.0, Icon::Close, tokens.text_primary());
            }
            if close_resp.clicked {
                self.preview_fullscreen = false;
            }
        }

        // --- 4. REAL MORPHING RUST-GLASS POPUPS ---
        let mut chosen_effect: Option<ActionEffect> = None;
        let hover_armed = self.hover_armed;

        let menu_actions = self.main_menu_actions();
        let sel_idx = self.popover_selected;
        popup(ctx, menu_popup_id, menu_btn_rect, MENU_WIDTH, |ui| {
            for (i, act) in menu_actions.iter().enumerate() {
                if act.starts_section && i > 0 {
                    draw_popup_divider(ui, tokens);
                }
                if draw_popup_row(ui, act, i == sel_idx, hover_armed, tokens) {
                    chosen_effect = Some(act.effect.clone());
                }
            }
        });

        // Scrollable + Searchable Raycast-grade Actions popup!
        let item_actions = self.filtered_item_actions();
        let action_header = self
            .items
            .get(self.selected)
            .map(|i| truncate_chars(&i.title, 34))
            .unwrap_or_default();
        let action_query = self.action_search.clone();
        let mut action_scroll = self.action_scroll;
        let mut action_scrolled = false;
        let caret_on = ((ctx.time - self.caret_blink_anchor) % 1.06) < 0.56;
        popup(ctx, actions_popup_id, actions_btn_rect, 298.0, |ui| {
            // Optional subtle selected-item header
            if !action_header.is_empty() {
                let hr = ui.allocate(vec2(ui.available_width(), 22.0));
                let hl = ui.layout_text(&action_header, &TextStyle::new(11.0).weight(Weight::Medium));
                ui.painter().text(
                    vec2(hr.min.x + 12.0, hr.center().y - hl.size.y * 0.5),
                    &hl,
                    tokens.text_tertiary(),
                );
            }

            // Scrollable actions list viewport (max 230pt so tall lists scroll smoothly)
            let row_h = 34.0;
            let div_h = 9.0;
            let total_h: f32 = item_actions
                .iter()
                .enumerate()
                .map(|(i, a)| row_h + if a.starts_section && i > 0 { div_h } else { 0.0 })
                .sum::<f32>()
                .max(row_h);
            let view_h = total_h.min(230.0);
            let max_sc = (total_h - view_h).max(0.0);
            let list_r = ui.allocate(vec2(ui.available_width(), view_h));

            let wheel = ui.ctx.scroll_area(Id::new("actions_popup_scroll"), list_r, ui.layer);
            if wheel.y != 0.0 {
                action_scroll = (action_scroll - wheel.y).clamp(0.0, max_sc);
                action_scrolled = true;
            }
            action_scroll = action_scroll.clamp(0.0, max_sc);

            let prev_clip = ui.clip;
            ui.clip = ui.clip.intersect(list_r);
            let mut y = list_r.min.y - action_scroll;
            if item_actions.is_empty() {
                let el = ui.layout_text("No matching actions", &TextStyle::new(12.5));
                ui.painter().text_centered(list_r, &el, tokens.text_tertiary(), 1.0);
            } else {
                for (i, act) in item_actions.iter().enumerate() {
                    if act.starts_section && i > 0 {
                        if y + div_h > list_r.min.y && y < list_r.max.y {
                            let ly = y + div_h * 0.5;
                            ui.painter().line(
                                vec2(list_r.min.x + 10.0, ly),
                                vec2(list_r.max.x - 10.0, ly),
                                1.0,
                                tokens.separator(),
                            );
                        }
                        y += div_h;
                    }
                    let rr = rect(list_r.min.x, y, list_r.width(), row_h);
                    if rr.max.y > list_r.min.y && rr.min.y < list_r.max.y
                        && draw_popup_row_at(ui, rr, act, i == sel_idx, hover_armed, tokens)
                    {
                        chosen_effect = Some(act.effect.clone());
                    }
                    y += row_h;
                }
            }
            ui.clip = prev_clip;

            // Pinned bottom "Search for actions..." filter bar
            draw_popup_divider(ui, tokens);
            let sr = ui.allocate(vec2(ui.available_width(), 30.0));
            let s_style = TextStyle::new(12.5).weight(Weight::Regular);
            let disp = if action_query.is_empty() {
                "Search for actions..."
            } else {
                &action_query
            };
            let sl = ui.layout_text(disp, &s_style);
            let sx = sr.min.x + 12.0;
            let sy = sr.center().y - sl.size.y * 0.5;
            let mut p = ui.painter();
            p.text(
                vec2(sx, sy),
                &sl,
                if action_query.is_empty() {
                    tokens.text_tertiary()
                } else {
                    tokens.text_primary()
                },
            );
            if caret_on {
                let cx = if action_query.is_empty() { sx } else { sx + sl.size.x + 1.0 };
                p.fill(rect(cx, sy + 1.5, 1.5, sl.size.y - 3.0), Corner::Radius(0.8), tokens.text_primary());
            }
        });
        self.action_scroll = action_scroll;
        if action_scrolled {
            self.disarm_hover(ctx);
        }

        let filter_actions = self.filter_menu_actions();
        if self.mode == PaletteMode::FileSearch {
            popup(ctx, filter_popup_id, filter_btn_rect, 196.0, |ui| {
                for (i, act) in filter_actions.iter().enumerate() {
                    if draw_popup_row(ui, act, i == sel_idx, hover_armed, tokens) {
                        chosen_effect = Some(act.effect.clone());
                    }
                }
            });
        }

        if media_overflow_anchor.width() > 0.0 || ctx.popup_open(media_overflow_id) {
            let ov_actions = self.media_overflow_actions(media_overflow_narrow);
            let anchor = if media_overflow_anchor.width() > 0.0 {
                media_overflow_anchor
            } else {
                rect(screen.max.x - 40.0, screen.center().y, 24.0, 24.0)
            };
            popup(ctx, media_overflow_id, anchor, 232.0, |ui| {
                for (i, act) in ov_actions.iter().enumerate() {
                    if act.starts_section && i > 0 {
                        draw_popup_divider(ui, tokens);
                    }
                    if draw_popup_row(ui, act, i == sel_idx, hover_armed, tokens) {
                        chosen_effect = Some(act.effect.clone());
                    }
                }
            });
        }

        if let Some(eff) = chosen_effect {
            self.execute_action(eff, ctx);
        }

        // --- 5. TRANSIENT LIQUID GLASS HUD PILL ---
        if let Some(hud) = &self.toast {
            if ctx.time >= hud.until {
                self.toast = None;
            } else {
                let toast_layer = ctx.layer(Id::new("palette_toast"), Order::Toast);
                let style = TextStyle::new(12.5).weight(Weight::Medium);
                let lbl = ctx.text.layout(&hud.message, &style);
                let pill_w = lbl.size.x + 44.0;
                let pill_h = 34.0;
                let pill_r =
                    Rect::from_center_size(vec2(screen.center().x, center_y), vec2(pill_w, pill_h));
                let mut g = Glass::new(pill_r, tokens.capsule_corner(), tokens.floating_glass());
                g.darkness = if self.settings.dark { 1.0 } else { 0.0 };
                ctx.prepare_glass(Id::new("glass_toast"), &mut g, false);
                let mut p = ctx.painter(toast_layer, screen);
                p.glass(&g);
                p.icon(vec2(pill_r.min.x + 17.0, pill_r.center().y), 14.0, hud.icon, Color::GREEN);
                p.text(
                    vec2(pill_r.min.x + 31.0, pill_r.center().y - lbl.size.y * 0.5),
                    &lbl,
                    tokens.text_primary(),
                );
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
    }
}

fn shorten_path(path: &str) -> String {
    if let Ok(home) = std::env::var("USERPROFILE")
        && let Some(rest) = path.strip_prefix(&home)
    {
        return format!("~{rest}");
    }
    path.to_string()
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn truncate_middle(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max || max < 5 {
        return s.to_string();
    }
    let keep_left = (max - 1) / 2;
    let keep_right = max - 1 - keep_left;
    let left: String = s.chars().take(keep_left).collect();
    let right: String = s.chars().skip(count - keep_right).collect();
    format!("{left}…{right}")
}

fn format_count(n: usize) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Aspect-ratio-preserving fit inside `bounds` (never stretches or upscales wildly).
fn fit_aspect(bounds: Rect, img_w: f32, img_h: f32) -> Rect {
    if img_w <= 0.0 || img_h <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width() / img_w).min(bounds.height() / img_h);
    let w = img_w * scale;
    let h = img_h * scale;
    Rect::from_center_size(bounds.center(), vec2(w, h))
}

/// Floating Liquid Glass Media Control Bar for both Video & Audio previews:
/// Play/Pause, clickable/draggable scrubber, elapsed/duration time, Mute, Fullscreen, and 3-dots menu.
#[allow(clippy::too_many_arguments)]
fn draw_media_control_bar(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    bar_r: Rect,
    player: &InlineMediaPlayer,
    tokens: PaletteTokens,
    dark: bool,
    fullscreen: bool,
    id_scope: &str,
) -> (Rect, bool, bool) {
    let playing = player.is_playing();
    let muted = player.is_muted();
    let is_video = player.is_video();
    let dur = player.duration_secs();
    let pos = player.position_secs();
    let frac = if dur > 0.05 { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };

    let show_mute = bar_r.width() >= 210.0;
    let show_fs = is_video && bar_r.width() >= 246.0;
    let narrow = !show_mute || (is_video && !show_fs);

    let cy = bar_r.center().y;
    let btn_sz = 24.0;
    let play_r = Rect::from_center_size(vec2(bar_r.min.x + 17.0, cy), vec2(btn_sz, btn_sz));

    // Right-aligned buttons: [Mute?] [Fullscreen?] [3-Dots]
    let mut rx = bar_r.max.x - 16.0;
    let dots_r = Rect::from_center_size(vec2(rx, cy), vec2(btn_sz, btn_sz));
    rx -= 24.0;
    let fs_r = if show_fs {
        let r = Rect::from_center_size(vec2(rx, cy), vec2(btn_sz, btn_sz));
        rx -= 24.0;
        Some(r)
    } else {
        None
    };
    let mute_r = if show_mute {
        let r = Rect::from_center_size(vec2(rx, cy), vec2(btn_sz, btn_sz));
        rx -= 24.0;
        Some(r)
    } else {
        None
    };

    let time_str = if dur > 0.0 {
        format!("{}/{}", format_duration(pos), format_duration(dur))
    } else {
        format_duration(pos)
    };
    let time_l = ctx.text.layout(&time_str, &TextStyle::new(10.0).weight(Weight::Medium));
    let time_x = rx - time_l.size.x + 6.0;
    let scrub_left = play_r.max.x + 4.0;
    let scrub_right = (time_x - 8.0).max(scrub_left + 20.0);
    let scrub_hit = rect(scrub_left, bar_r.min.y, scrub_right - scrub_left, bar_r.height());

    let play_resp = ctx.interact(
        Id::new(("media_play", id_scope, player.path())),
        play_r,
        clip,
        layer,
        Sense::Click,
    );
    let scrub_resp = ctx.interact(
        Id::new(("media_scrub", id_scope, player.path())),
        scrub_hit,
        clip,
        layer,
        Sense::Drag,
    );
    let dots_resp = ctx.interact(
        Id::new(("media_dots", id_scope, player.path())),
        dots_r,
        clip,
        layer,
        Sense::Click,
    );
    let mute_resp = mute_r.map(|r| {
        ctx.interact(Id::new(("media_mute", id_scope, player.path())), r, clip, layer, Sense::Click)
    });
    let fs_resp = fs_r.map(|r| {
        ctx.interact(Id::new(("media_fs", id_scope, player.path())), r, clip, layer, Sense::Click)
    });

    if play_resp.hovered
        || scrub_resp.hovered
        || dots_resp.hovered
        || mute_resp.as_ref().is_some_and(|r| r.hovered)
        || fs_resp.as_ref().is_some_and(|r| r.hovered)
    {
        ctx.cursor = Cursor::Pointer;
    }

    if play_resp.clicked {
        player.toggle_play();
    }
    if (scrub_resp.pressed || scrub_resp.held)
        && dur > 0.05
        && let Some(pt) = scrub_resp.pointer
    {
        let t = ((pt.x - scrub_left) / (scrub_right - scrub_left).max(1.0)).clamp(0.0, 1.0) as f64;
        player.seek(t * dur);
    }
    if mute_resp.as_ref().is_some_and(|r| r.clicked) {
        player.toggle_mute();
    }
    let mut toggle_fs = false;
    if fs_resp.as_ref().is_some_and(|r| r.clicked) {
        toggle_fs = true;
    }
    if dots_resp.clicked {
        let ov_id = Id::new(MEDIA_OVERFLOW_POPUP_KEY);
        let next = !ctx.popup_open(ov_id);
        AtlasApp::close_all_popups(ctx);
        ctx.set_popup(ov_id, next);
    }

    let mut g = Glass::new(bar_r, tokens.capsule_corner(), tokens.floating_glass());
    g.darkness = if dark { 1.0 } else { 0.0 };
    ctx.prepare_glass(Id::new(("glass_media_bar", fullscreen as u8)), &mut g, false);

    let mut p = ctx.painter(layer, clip);
    p.glass(&g);

    // Play / Pause icon
    p.icon(
        play_r.center(),
        13.5,
        if playing { Icon::Pause } else { Icon::Play },
        tokens.text_primary(),
    );

    // Scrubber track + progress fill + knob
    let track_r = rect(scrub_left, cy - 1.75, scrub_right - scrub_left, 3.5);
    p.fill(track_r, Corner::Capsule, tokens.text_tertiary().fade(0.45));
    let fill_w = (track_r.width() * frac).max(0.0);
    if fill_w > 0.5 {
        p.fill(
            rect(track_r.min.x, track_r.min.y, fill_w, track_r.height()),
            Corner::Capsule,
            tokens.text_primary(),
        );
    }
    let knob_x = track_r.min.x + fill_w;
    p.fill(
        Rect::from_center_size(vec2(knob_x, cy), vec2(7.0, 7.0)),
        Corner::Capsule,
        tokens.text_primary(),
    );

    // Time text
    p.text(vec2(time_x, cy - time_l.size.y * 0.5), &time_l, tokens.text_secondary());

    // Mute button (Volume icon + crisp diagonal mute slash when muted)
    if let Some(r) = mute_r {
        p.icon(
            r.center(),
            13.0,
            Icon::Volume,
            if muted { tokens.text_tertiary() } else { tokens.text_secondary() },
        );
        if muted {
            let c = r.center();
            p.line(
                vec2(c.x - 5.5, c.y + 5.5),
                vec2(c.x + 5.5, c.y - 5.5),
                1.4,
                Color::RED.fade(0.88),
            );
        }
    }

    // Fullscreen corner-brackets glyph
    if let Some(r) = fs_r {
        let c = r.center();
        let d = 4.5;
        let a = 2.6;
        let ink = tokens.text_secondary();
        let sw = 1.25;
        // Top-left & bottom-right L brackets
        p.line(vec2(c.x - d, c.y - d + a), vec2(c.x - d, c.y - d), sw, ink);
        p.line(vec2(c.x - d, c.y - d), vec2(c.x - d + a, c.y - d), sw, ink);
        p.line(vec2(c.x + d - a, c.y + d), vec2(c.x + d, c.y + d), sw, ink);
        p.line(vec2(c.x + d, c.y + d - a), vec2(c.x + d, c.y + d), sw, ink);
    }

    // 3-Dots overflow icon
    let dc = dots_r.center();
    let dink = tokens.text_secondary();
    for dx in [-4.0_f32, 0.0, 4.0] {
        p.fill(Rect::from_center_size(vec2(dc.x + dx, dc.y), vec2(2.3, 2.3)), Corner::Capsule, dink);
    }

    (dots_r, narrow, toggle_fs)
}

/// Exact vertical `(top, bottom)` span of `idx` inside the scrollable Actions popup
/// (accounting for both 34pt rows and 9pt section dividers).
fn action_row_y_range(actions: &[ContextAction], idx: usize) -> (f32, f32) {
    let mut y = 0.0_f32;
    for (i, act) in actions.iter().enumerate() {
        if act.starts_section && i > 0 {
            y += 9.0;
        }
        if i == idx {
            return (y, y + 34.0);
        }
        y += 34.0;
    }
    (0.0, 34.0)
}

fn draw_popup_divider(ui: &mut Ui, tokens: PaletteTokens) {
    let r = ui.allocate(vec2(ui.available_width(), 9.0));
    ui.painter().line(
        vec2(r.min.x + 10.0, r.center().y),
        vec2(r.max.x - 10.0, r.center().y),
        1.0,
        tokens.separator(),
    );
}

/// Custom Atlas popup row with crisp rounded keycap chips, vector arrows, and armed hover.
fn draw_popup_row(
    ui: &mut Ui,
    act: &ContextAction,
    selected: bool,
    hover_armed: bool,
    tokens: PaletteTokens,
) -> bool {
    let w = ui.available_width();
    let r = ui.allocate(vec2(w, 34.0));
    draw_popup_row_at(ui, r, act, selected, hover_armed, tokens)
}

fn draw_popup_row_at(
    ui: &mut Ui,
    rect_area: Rect,
    act: &ContextAction,
    selected: bool,
    hover_armed: bool,
    tokens: PaletteTokens,
) -> bool {
    let r = ui.ctx.interact(
        ui.id.with(("pop_row", &act.title)),
        rect_area,
        ui.clip,
        ui.layer,
        Sense::Click,
    );
    let eff_hover = hover_armed && r.hovered;
    if eff_hover {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let h = ui.ctx.animate_bool(r.id, eff_hover, Tuning::SNAP);
    let title_l = ui.layout_text(&act.title, &TextStyle::new(13.0).weight(Weight::Medium));

    let mut cap_tokens: Vec<(&str, Option<std::rc::Rc<rust_glass::text::TextLayout>>)> = Vec::new();
    let is_check = act.shortcut == "✓";
    if !act.shortcut.is_empty() && !is_check {
        let cap_style = TextStyle::new(10.5).weight(Weight::Medium);
        for tok in act.shortcut.split_whitespace() {
            let layout = if matches!(tok, "↵" | "⇥" | "↓") {
                None
            } else {
                Some(ui.layout_text(tok, &cap_style))
            };
            cap_tokens.push((tok, layout));
        }
    }

    let c = if act.destructive { Color::RED } else { ui.surface.text_color() };
    let fill = ui.surface.fill_color();
    let mut p = ui.painter();

    if h > 0.01 {
        p.fill(r.rect, tokens.popup_row_corner(), fill.fade(h));
    } else if selected {
        p.fill(r.rect, tokens.popup_row_corner(), fill.fade(0.75));
    }

    let cy = r.rect.center().y;
    p.icon(vec2(r.rect.min.x + 19.0, cy), 16.5, act.icon, c);
    p.text(vec2(r.rect.min.x + 38.0, cy - title_l.size.y * 0.5), &title_l, c);

    let mut rx = r.rect.max.x - 10.0;
    if is_check {
        p.icon(vec2(rx - 8.0, cy), 14.5, Icon::Check, c);
    } else {
        for (tok, layout) in cap_tokens.iter().rev() {
            let cw = match layout {
                Some(l) => (l.size.x + 8.0).max(19.0),
                None => 20.0,
            };
            let ch = 19.0;
            let cr = rect(rx - cw, cy - ch * 0.5, cw, ch);
            p.fill(cr, tokens.keycap_corner(), tokens.control_surface());
            p.stroke(cr, tokens.keycap_corner(), 0.85, tokens.border());
            let ink = tokens.text_secondary();
            let cc = cr.center();
            match *tok {
                "↵" => {
                    let sw = 1.3;
                    p.line(vec2(cc.x + 3.0, cc.y - 2.6), vec2(cc.x + 3.0, cc.y + 1.2), sw, ink);
                    p.line(vec2(cc.x + 3.0, cc.y + 1.2), vec2(cc.x - 3.3, cc.y + 1.2), sw, ink);
                    p.line(vec2(cc.x - 3.3, cc.y + 1.2), vec2(cc.x - 1.0, cc.y - 1.0), sw, ink);
                    p.line(vec2(cc.x - 3.3, cc.y + 1.2), vec2(cc.x - 1.0, cc.y + 3.4), sw, ink);
                }
                "⇥" => {
                    let sw = 1.3;
                    p.line(vec2(cc.x - 4.0, cc.y), vec2(cc.x + 1.5, cc.y), sw, ink);
                    p.line(vec2(cc.x + 1.5, cc.y), vec2(cc.x - 0.8, cc.y - 2.2), sw, ink);
                    p.line(vec2(cc.x + 1.5, cc.y), vec2(cc.x - 0.8, cc.y + 2.2), sw, ink);
                    p.line(vec2(cc.x + 3.5, cc.y - 2.9), vec2(cc.x + 3.5, cc.y + 2.9), sw, ink);
                }
                "↓" => {
                    let sw = 1.3;
                    p.line(vec2(cc.x, cc.y - 3.8), vec2(cc.x, cc.y + 3.5), sw, ink);
                    p.line(vec2(cc.x, cc.y + 3.5), vec2(cc.x - 2.6, cc.y + 1.0), sw, ink);
                    p.line(vec2(cc.x, cc.y + 3.5), vec2(cc.x + 2.6, cc.y + 1.0), sw, ink);
                }
                _ => {
                    if let Some(l) = layout {
                        p.text_centered(cr, l, ink, 1.0);
                    }
                }
            }
            rx = cr.min.x - 3.0;
        }
    }
    r.clicked()
}

/// Matches a shortcut string like `"Ctrl ↵"`, `"Ctrl Alt C"`, `"Ctrl Shift C"`, `"Ctrl D"`, `"⇥"`
/// against the current frame's keyboard input so shortcuts work even while a popup is open!
fn take_shortcut_chord(ctx: &mut Context, shortcut: &str) -> bool {
    let mods = ctx.input.modifiers;
    let mut need_ctrl = false;
    let mut need_shift = false;
    let mut need_alt = false;
    let mut target_key: Option<Key> = None;

    for tok in shortcut.split_whitespace() {
        match tok {
            "Ctrl" => need_ctrl = true,
            "Shift" => need_shift = true,
            "Alt" => need_alt = true,
            "↵" | "Enter" => target_key = Some(Key::Enter),
            "⇥" | "Tab" => target_key = Some(Key::Tab),
            "↓" => target_key = Some(Key::Down),
            "Esc" => target_key = Some(Key::Escape),
            s if s.chars().count() == 1 => {
                let ch = s.chars().next().unwrap().to_ascii_lowercase();
                target_key = Some(Key::Char(ch));
            }
            _ => {}
        }
    }
    let Some(key) = target_key else {
        return false;
    };
    if !need_ctrl && !need_alt && !need_shift && matches!(key, Key::Enter | Key::Escape) {
        return false;
    }
    if mods.command == need_ctrl && mods.shift == need_shift && mods.alt == need_alt {
        ctx.input.take_key(key)
    } else {
        false
    }
}
