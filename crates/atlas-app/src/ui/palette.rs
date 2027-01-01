//! Tinycast-inspired Liquid Glass Command Palette with native Windows Shell icons,
//! frecency ranking, Compact Bar mode, live Liquid Glass Settings, and authentic
//! rust-glass PressEffect + morphing Liquid Glass popups.

use std::borrow::Cow;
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
use crate::platform::emoji::EmojiRasterCache;
use crate::platform::media_player::{InlineMediaPlayer, format_duration};
use crate::platform::preview_media::{MediaKind, MediaPreviewCache, PreviewMedia};
use crate::platform::icons::ShellIconCache;
use crate::services::apps::{AppEntry, fuzzy_score};
use crate::services::calculator::{
    self, CalcConfig, CalcHistoryEntry, CalcKind, CalcLiveTag, CalcPayload, CalcResult,
    CalcTokenKind, CalculatorHistoryStore, CurrencyRateCache, LiveDataCache, StockRange,
};
use crate::services::clipboard::{
    ClipboardEntry, ClipboardFilter, ClipboardKind, ClipboardStore, copy_entry_to_clipboard,
    date_group_label, format_color_hex, format_color_hsl, format_color_rgb,
    format_copied_timestamp,
};
use crate::services::commands::{BuiltinCommand, BuiltinCommandId, builtin_commands};
use crate::services::emoji::{EmojiCategory, EmojiStore, SkinTone};
use crate::services::file_search::{
    FilePreviewData, FileSearchFilter, format_byte_count, split_parent_folder,
};
use crate::services::frecency::FrecencyStore;
use crate::services::settings::{
    AppHotkeyAction, AtlasSettings, ClipboardDefaultAction, CornerStyle, EmojiPrimaryAction,
    QuicklinkEntry, SnippetEntry, ThemeStyle,
};
use crate::services::window_mgmt::{
    CustomWindowCommand, WindowCommandId, WindowLayout, WmIconGlyph,
};
use crate::sync::MutexExt;
use crate::theme::{
    BOTTOM_BAR_HEIGHT, CLIPBOARD_LIST_WIDTH, COMPACT_HEIGHT, HEADER_HEIGHT, LINUX_ROUNDED_RADIUS,
    LIST_INSET_X, MENU_BUTTON_SIZE, MENU_WIDTH, PANEL_HEIGHT, PANEL_WIDTH, PaletteTokens,
    ROW_HEIGHT, SECTION_HEADER_HEIGHT, SF_PRO_BOLD, SF_PRO_MEDIUM, SF_PRO_REGULAR, SF_PRO_SEMIBOLD,
    WINDOW_RADIUS,
};
use crate::ui::emoji_picker::{
    EmojiPickerState, EmojiSubViewOutcome, GridInteraction, draw_edit_keywords_view,
    draw_emoji_grid, draw_shortcut_tooltip, draw_skin_tone_overlay, handle_emoji_subview_keyboard,
};
use crate::ui::feedback::{
    FEEDBACK_HEIGHT, FEEDBACK_WIDTH, FeedbackOutcome, FeedbackState, draw_feedback_view,
    handle_feedback_keyboard,
};
use crate::ui::nucleo_icons;
use crate::ui::settings_view::{
    SETTINGS_HEIGHT, SETTINGS_WIDTH, SettingsAction, SettingsTab, SettingsUiState,
    draw_settings_window, handle_settings_keyboard,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteMode {
    Root,
    FileSearch,
    ClipboardHistory,
    CalculatorHistory,
    EmojiPicker,
    Settings,
    SendFeedback,
}

#[derive(Clone)]
enum PaletteItemKind {
    Calculator(CalcResult),
    CalcHistory(CalcHistoryEntry),
    App(AppEntry),
    Command(BuiltinCommand),
    WindowMgmt(WindowCommandId),
    CustomWindowCommand(CustomWindowCommand),
    WindowLayout(WindowLayout),
    Quicklink(QuicklinkEntry),
    Snippet(SnippetEntry),
    File(SearchHit),
    Clipboard(ClipboardEntry),
}

#[derive(Clone)]
struct PaletteItem {
    id: String,
    title: String,
    subtitle: String,
    alias: Option<String>,
    hotkey: Option<String>,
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
    PutCalcInSearchBar(String),
    PasteCalcAnswer(String),
    RefreshCalcLive(CalcLiveTag),
    DeleteCalcHistory(u64),
    ClearCalcHistory,
    CopyFile(String),
    RevealInExplorer(String),
    OpenInTerminal(String),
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
    SelectClipboardFilter(ClipboardFilter),
    SelectEmojiFilter(EmojiCategory),
    PasteEmoji {
        item_idx: usize,
        keep_open: bool,
        tone_override: Option<SkinTone>,
    },
    CopyEmoji {
        item_idx: usize,
        tone_override: Option<SkinTone>,
    },
    SearchEmojiSmart,
    CopyEmojiUnicode(usize),
    CopyEmojiName(usize),
    OpenEmojiSkinTone,
    TogglePinEmoji(usize),
    ResetEmojiRanking(usize),
    EditEmojiKeywords,
    RefreshLinkPreview(u64),
    OpenUrl(String),
    PasteClipboard(ClipboardEntry),
    CopyClipboard(ClipboardEntry),
    PasteClipboardKeepOpen(ClipboardEntry),
    PasteClipboardPlainText(String),
    RenameClipboard(u64, String),
    EditClipboard(u64, String),
    SaveAsSnippet(String, String),
    SaveImageAsFile(String, String),
    OcrImageToClipboard(String, Option<String>),
    PromptDeleteRecentClipboard,
    PromptDeleteAllClipboard,
    OpenFeedback,
    SetPlaybackSpeed(f32),
    TogglePreviewFullscreen,
    OpenPictureInPicture,
    ToggleMediaMute,
    TogglePinClipboard(u64),
    DeleteClipboard(u64),
    ClearUnpinnedClipboard,
    OpenMode(PaletteMode),
    OpenSettingsTab(SettingsTab),
    ToggleCompactMode,
    ToggleTheme,
    ToggleThemeStyle,
    ToggleCornerStyle,
    Quit,
}

#[derive(Clone, Debug)]
enum ClipboardModal {
    Rename { entry_id: u64, draft: String },
    EditText { entry_id: u64, draft: String },
    DeleteRecent { selected: usize },
    ConfirmDeleteAll,
}

struct ToastHud {
    message: String,
    accent: Color,
    icon_key: Option<String>,
    until: f64,
}

const MENU_POPUP_KEY: &str = "atlas_main_menu_popup";
const EXT_MENU_POPUP_KEY: &str = "atlas_ext_menu_popup";
const ACTIONS_POPUP_KEY: &str = "atlas_actions_popup";
const FILTER_POPUP_KEY: &str = "atlas_file_filter_popup";
const CLIP_FILTER_POPUP_KEY: &str = "atlas_clip_filter_popup";
const EMOJI_FILTER_POPUP_KEY: &str = "atlas_emoji_filter_popup";
const MEDIA_OVERFLOW_POPUP_KEY: &str = "atlas_media_overflow_popup";
const CALC_CARD_HEIGHT: f32 = 108.0;
const STOCK_CARD_HEIGHT: f32 = 132.0;

pub struct AtlasApp {
    data_dir: PathBuf,
    settings: AtlasSettings,
    frecency: FrecencyStore,

    mode: PaletteMode,
    compact_collapsed: bool,
    current_window_width: f32,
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
    filter_search: String,
    hover_armed: bool,
    disarm_pointer: Option<Vec2>,

    // Shared background state
    apps: Arc<Mutex<Arc<[AppEntry]>>>,
    commands: Vec<BuiltinCommand>,
    clipboard: ClipboardStore,
    calc_history: CalculatorHistoryStore,
    calc_rates: CurrencyRateCache,
    calc_live: LiveDataCache,
    shell_icons: ShellIconCache,
    toggle_requested: Arc<AtomicBool>,
    visible: bool,
    pending_chrome_sync: bool,
    suppress_blur_until: Instant,

    // GPU-uploaded native Windows Shell icons (key -> ImageId)
    gpu_icons: HashMap<String, ImageId>,
    clip_thumbs: HashMap<String, Option<ImageId>>,
    outlined_folder_img: Option<ImageId>,
    outlined_file_img: Option<ImageId>,
    empty_results_dark_img: Option<ImageId>,
    empty_results_light_img: Option<ImageId>,
    feedback_badge_img: Option<ImageId>,

    feedback_state: FeedbackState,
    feedback_return_mode: PaletteMode,
    was_file_dialog_open: bool,

    // Tinycast-ratio Settings window state & Pop-to-Root timestamp
    settings_ui: SettingsUiState,
    was_settings_dialog_open: bool,
    hidden_at: Option<Instant>,

    // Emoji & Symbols Picker state + native Windows DirectWrite color emoji cache
    emoji_store: EmojiStore,
    emoji_state: EmojiPickerState,
    emoji_raster: EmojiRasterCache,
    gpu_emojis: HashMap<String, ImageId>,
    emoji_skeleton_imgs: Vec<ImageId>,

    // File Search & Clipboard filters + cached metadata/preview for the selected item
    file_filter: FileSearchFilter,
    clip_filter: ClipboardFilter,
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
    modal: Option<ClipboardModal>,
    query_cursor: usize,
    caret_blink_anchor: f64,
    last_settings_mtime: Option<std::time::SystemTime>,
    last_settings_poll: f64,
    waker_registered: bool,
    waker_slot: Arc<Mutex<Option<Waker>>>,
}

impl AtlasApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        data_dir: PathBuf,
        settings: AtlasSettings,
        frecency: FrecencyStore,
        apps: Arc<Mutex<Arc<[AppEntry]>>>,
        clipboard: ClipboardStore,
        shell_icons: ShellIconCache,
        toggle_requested: Arc<AtomicBool>,
        waker_slot: Arc<Mutex<Option<Waker>>>,
    ) -> Self {
        let compact_collapsed = settings.compact_mode;
        let current_window_height = if compact_collapsed { COMPACT_HEIGHT } else { PANEL_HEIGHT };
        let media_cache = MediaPreviewCache::new(waker_slot.clone());
        let feedback_state = FeedbackState::load_draft(&data_dir);
        let emoji_store = EmojiStore::load(&data_dir);
        let calc_history = CalculatorHistoryStore::load(&data_dir);
        let initial_settings_mtime = std::fs::metadata(data_dir.join("settings.json"))
            .and_then(|m| m.modified())
            .ok();
        let calc_rates = CurrencyRateCache::load(&data_dir);
        calc_rates.ensure_fresh_async(true, true);
        let calc_live = LiveDataCache::new();
        let emoji_raster = {
            let slot = waker_slot.clone();
            EmojiRasterCache::new(Arc::new(move || {
                if let Some(w) = slot.lock_ok().as_ref() {
                    w.wake();
                }
            }))
        };
        let emoji_state = EmojiPickerState {
            cols: settings.emoji_columns.clamp(6, 10) as usize,
            smart_enabled: settings.emoji_smart_search,
            ..Default::default()
        };
        Self {
            data_dir,
            settings,
            frecency,
            mode: PaletteMode::Root,
            compact_collapsed,
            current_window_width: PANEL_WIDTH,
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
            filter_search: String::new(),
            hover_armed: false,
            disarm_pointer: None,
            apps,
            commands: builtin_commands(),
            clipboard,
            calc_history,
            calc_rates,
            calc_live,
            shell_icons,
            toggle_requested,
            visible: true,
            pending_chrome_sync: false,
            suppress_blur_until: Instant::now() + Duration::from_millis(800),
            gpu_icons: HashMap::new(),
            clip_thumbs: HashMap::new(),
            outlined_folder_img: None,
            outlined_file_img: None,
            empty_results_dark_img: None,
            empty_results_light_img: None,
            feedback_badge_img: None,
            feedback_state,
            feedback_return_mode: PaletteMode::Root,
            was_file_dialog_open: false,
            settings_ui: SettingsUiState::default(),
            was_settings_dialog_open: false,
            hidden_at: None,
            emoji_store,
            emoji_state,
            emoji_raster,
            gpu_emojis: HashMap::new(),
            emoji_skeleton_imgs: Vec::new(),
            file_filter: FileSearchFilter::All,
            clip_filter: ClipboardFilter::All,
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
            modal: None,
            query_cursor: 0,
            caret_blink_anchor: 0.0,
            last_settings_mtime: initial_settings_mtime,
            last_settings_poll: 0.0,
            waker_registered: false,
            waker_slot,
        }
    }

    fn clamp_query_cursor(&mut self) {
        let mut c = self.query_cursor.min(self.query.len());
        while c > 0 && !self.query.is_char_boundary(c) {
            c -= 1;
        }
        self.query_cursor = c;
    }

    fn insert_query_str(&mut self, s: &str) {
        self.clamp_query_cursor();
        self.query.insert_str(self.query_cursor, s);
        self.query_cursor += s.len();
    }

    fn move_query_cursor_left(&mut self, word: bool) {
        self.clamp_query_cursor();
        if self.query_cursor == 0 {
            return;
        }
        self.query_cursor = if word {
            prev_word_boundary(&self.query, self.query_cursor)
        } else {
            prev_char_boundary(&self.query, self.query_cursor)
        };
    }

    fn move_query_cursor_right(&mut self, word: bool) {
        self.clamp_query_cursor();
        if self.query_cursor >= self.query.len() {
            return;
        }
        self.query_cursor = if word {
            next_word_boundary(&self.query, self.query_cursor)
        } else {
            next_char_boundary(&self.query, self.query_cursor)
        };
    }

    fn backspace_query(&mut self, word: bool) {
        self.clamp_query_cursor();
        if self.query_cursor == 0 {
            return;
        }
        let start = if word {
            prev_word_boundary(&self.query, self.query_cursor)
        } else {
            prev_char_boundary(&self.query, self.query_cursor)
        };
        self.query.drain(start..self.query_cursor);
        self.query_cursor = start;
    }

    fn delete_query(&mut self, word: bool) {
        self.clamp_query_cursor();
        if self.query_cursor >= self.query.len() {
            return;
        }
        let end = if word {
            next_word_boundary(&self.query, self.query_cursor)
        } else {
            next_char_boundary(&self.query, self.query_cursor)
        };
        self.query.drain(self.query_cursor..end);
    }

    fn is_compact_active(&self) -> bool {
        self.compact_collapsed && self.mode == PaletteMode::Root && self.query.is_empty()
    }

    fn sync_window_height(&mut self, ctx: &mut Context) {
        let (want_w, want_h) = if self.mode == PaletteMode::Settings {
            (SETTINGS_WIDTH, SETTINGS_HEIGHT)
        } else if self.mode == PaletteMode::SendFeedback {
            (FEEDBACK_WIDTH, FEEDBACK_HEIGHT)
        } else if self.is_compact_active() {
            (PANEL_WIDTH, COMPACT_HEIGHT)
        } else {
            (PANEL_WIDTH, PANEL_HEIGHT)
        };
        if (self.current_window_width - want_w).abs() > 0.5
            || (self.current_window_height - want_h).abs() > 0.5
        {
            self.current_window_width = want_w;
            self.current_window_height = want_h;
            ctx.resize_window(want_w, want_h);
            self.pending_chrome_sync = true;
        }
    }

    fn open_settings_window(&mut self, tab: Option<SettingsTab>, ctx: &mut Context) {
        self.open_settings_window_slug(
            tab.map(crate::ui::settings_window::settings_tab_slug),
            ctx,
        );
    }

    fn open_settings_window_slug(&mut self, tab_slug: Option<&str>, ctx: &mut Context) {
        if let Some(slug) = tab_slug {
            let _ = std::fs::write(self.data_dir.join("settings_tab.txt"), slug);
        }
        if !crate::platform::os::focus_existing_settings_window()
            && let Ok(exe) = std::env::current_exe()
        {
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("--settings");
            if let Some(slug) = tab_slug {
                cmd.arg("--tab").arg(slug);
            }
            let _ = cmd.spawn();
        }
        self.hide(ctx);
    }

    fn open_settings_tab(&mut self, tab: SettingsTab, ctx: &mut Context) {
        self.open_settings_window(Some(tab), ctx);
    }

    fn sync_settings_from_disk_if_changed(&mut self, now: f64) {
        if now - self.last_settings_poll < 0.45 {
            return;
        }
        self.last_settings_poll = now;
        let mtime = std::fs::metadata(self.data_dir.join("settings.json"))
            .and_then(|m| m.modified())
            .ok();
        if mtime.is_some() && mtime != self.last_settings_mtime {
            self.last_settings_mtime = mtime;
            let loaded = AtlasSettings::load(&self.data_dir);
            let chrome_changed = loaded.dark != self.settings.dark
                || loaded.theme_style != self.settings.theme_style
                || loaded.corner_style != self.settings.corner_style;
            let hotkey_changed =
                loaded.hotkey != self.settings.hotkey || loaded.hotkeys != self.settings.hotkeys;
            self.settings = loaded;
            self.clipboard.set_enabled(self.settings.enabled_clipboard);
            self.clipboard
                .set_retention_days(self.settings.clipboard_retention_days);
            self.clipboard
                .set_ocr_enabled(self.settings.clipboard_ocr_enabled);
            self.clipboard
                .set_show_link_previews(self.settings.clipboard_show_link_previews);
            self.clipboard
                .set_sequence_timeout_secs(self.settings.clipboard_seq_timeout_secs);
            self.clipboard
                .set_excluded_apps(self.settings.clipboard_excluded_apps.clone());
            self.emoji_state.cols = self.settings.emoji_columns.clamp(6, 10) as usize;
            self.emoji_state.smart_enabled = self.settings.emoji_smart_search;
            self.emoji_state.dirty = true;
            if hotkey_changed {
                crate::platform::os::update_global_hotkey(&self.settings.hotkey);
                crate::platform::os::update_command_hotkeys(&self.settings.hotkeys);
            }
            if chrome_changed {
                self.pending_chrome_sync = true;
            }
            self.last_query_key.push('!');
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

    fn show_toast(&mut self, msg: impl Into<String>, _icon: Icon, now: f64) {
        self.toast = Some(ToastHud {
            message: msg.into(),
            accent: Color::hex(0x34D399),
            icon_key: None,
            until: now + 2.2,
        });
    }

    fn show_error_toast(&mut self, msg: impl Into<String>, now: f64) {
        self.toast = Some(ToastHud {
            message: msg.into(),
            accent: Color::hex(0xF87171),
            icon_key: None,
            until: now + 2.2,
        });
    }

    fn show_wm_error_toast(&mut self, msg: impl Into<String>, icon_key: Option<String>, now: f64) {
        self.toast = Some(ToastHud {
            message: msg.into(),
            accent: Color::hex(0xF87171),
            icon_key,
            until: now + 2.6,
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
        if mode == PaletteMode::Settings {
            self.open_settings_window(None, ctx);
            return;
        }
        self.stop_media(ctx);
        self.settings_ui.close_hotkey_recorder();
        self.mode = mode;
        if mode == PaletteMode::EmojiPicker {
            self.emoji_state.reset_view();
        }
        if mode != PaletteMode::Root {
            self.compact_collapsed = false;
        }
        self.query.clear();
        self.query_cursor = 0;
        self.action_search.clear();
        self.action_scroll = 0.0;
        self.filter_search.clear();
        self.modal = None;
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
            || ctx.popup_open(Id::new(EXT_MENU_POPUP_KEY))
            || ctx.popup_open(Id::new(ACTIONS_POPUP_KEY))
            || ctx.popup_open(Id::new(FILTER_POPUP_KEY))
            || ctx.popup_open(Id::new(CLIP_FILTER_POPUP_KEY))
            || ctx.popup_open(Id::new(EMOJI_FILTER_POPUP_KEY))
            || ctx.popup_open(Id::new(MEDIA_OVERFLOW_POPUP_KEY))
    }

    fn close_all_popups(ctx: &mut Context) {
        ctx.set_popup(Id::new(MENU_POPUP_KEY), false);
        ctx.set_popup(Id::new(EXT_MENU_POPUP_KEY), false);
        ctx.set_popup(Id::new(ACTIONS_POPUP_KEY), false);
        ctx.set_popup(Id::new(FILTER_POPUP_KEY), false);
        ctx.set_popup(Id::new(CLIP_FILTER_POPUP_KEY), false);
        ctx.set_popup(Id::new(EMOJI_FILTER_POPUP_KEY), false);
        ctx.set_popup(Id::new(MEDIA_OVERFLOW_POPUP_KEY), false);
    }

    fn load_small_gpu_image(&mut self, ctx: &mut Context, path: &str) -> Option<ImageId> {
        if let Some(&cached) = self.clip_thumbs.get(path) {
            return cached;
        }
        if self.clip_thumbs.len() > 96 {
            for (_, v) in self.clip_thumbs.drain() {
                if let Some(id) = v {
                    ctx.remove_image(id);
                }
            }
        }
        let uploaded = image::open(path).ok().and_then(|img| {
            let thumb = if img.width() > 64 || img.height() > 64 {
                img.resize(64, 64, image::imageops::FilterType::Lanczos3)
            } else {
                img
            };
            let rgba = thumb.to_rgba8();
            let (w, h) = rgba.dimensions();
            if w > 0 && h > 0 {
                Some(ctx.add_image(w, h, rgba.into_raw()))
            } else {
                None
            }
        });
        self.clip_thumbs.insert(path.to_string(), uploaded);
        uploaded
    }

    fn resolve_source_app_icon(&mut self, ctx: &mut Context, exe_path: &str) -> Option<ImageId> {
        let key = format!("src:{}", exe_path.to_ascii_lowercase());
        if let Some(&id) = self.gpu_icons.get(&key) {
            return Some(id);
        }
        if let Some(px) = self.shell_icons.get_or_request_app(&key, exe_path, Some(exe_path)) {
            let id = ctx.add_image(px.width, px.height, px.rgba);
            self.gpu_icons.insert(key, id);
            return Some(id);
        }
        None
    }

    fn resolve_native_icon(&mut self, ctx: &mut Context, item: &PaletteItem) -> Option<ImageId> {
        let key = item.native_icon_key.as_ref()?;
        if let Some(&id) = self.gpu_icons.get(key) {
            return Some(id);
        }
        let pixels = match &item.kind {
            PaletteItemKind::App(app) => self.shell_icons.get_or_request_app(
                key,
                &app.launch_target,
                app.file_path.as_deref(),
            ),
            PaletteItemKind::File(hit) => {
                self.shell_icons.get_or_request_file(&hit.path, hit.is_dir)
            }
            PaletteItemKind::Clipboard(entry) => match &entry.kind {
                ClipboardKind::Files { paths } if !paths.is_empty() => {
                    let p = &paths[0];
                    let is_dir = std::path::Path::new(p).is_dir();
                    self.shell_icons.get_or_request_file(p, is_dir)
                }
                _ => None,
            },
            PaletteItemKind::Command(cmd) => {
                let (w, h, rgba) = nucleo_icons::render_command_icon(cmd.id);
                let id = ctx.add_image(w, h, rgba);
                self.gpu_icons.insert(key.clone(), id);
                return Some(id);
            }
            PaletteItemKind::WindowMgmt(cmd) => {
                let (w, h, rgba) = nucleo_icons::render_wm_command_icon(cmd.icon_glyph());
                let id = ctx.add_image(w, h, rgba);
                self.gpu_icons.insert(key.clone(), id);
                return Some(id);
            }
            PaletteItemKind::CustomWindowCommand(_) => {
                let (w, h, rgba) =
                    nucleo_icons::render_wm_command_icon(WmIconGlyph::Box(0.16, 0.16, 0.68, 0.68));
                let id = ctx.add_image(w, h, rgba);
                self.gpu_icons.insert(key.clone(), id);
                return Some(id);
            }
            PaletteItemKind::WindowLayout(_) => {
                let (w, h, rgba) =
                    nucleo_icons::render_wm_command_icon(WmIconGlyph::CreateLayout);
                let id = ctx.add_image(w, h, rgba);
                self.gpu_icons.insert(key.clone(), id);
                return Some(id);
            }
            _ => None,
        };

        if let Some(px) = pixels {
            let id = ctx.add_image(px.width, px.height, px.rgba);
            self.gpu_icons.insert(key.clone(), id);
            return Some(id);
        }
        None
    }

    fn calc_config(&self) -> CalcConfig {
        CalcConfig {
            color_conversion: self.settings.calc_color_conversion,
            weather_enabled: self.settings.calc_weather_enabled,
            stocks_enabled: self.settings.calc_stocks_enabled,
            rem_base_px: self.settings.calc_rem_base_px,
        }
    }

    fn record_selected_calc(&mut self) {
        if let Some(PaletteItem {
            kind: PaletteItemKind::Calculator(calc),
            ..
        }) = self.items.get(self.selected)
            && calc.is_actionable()
        {
            let calc = calc.clone();
            self.calc_history.record(&calc);
        }
    }

    fn rebuild_results(&mut self) {
        if matches!(
            self.mode,
            PaletteMode::Settings | PaletteMode::SendFeedback | PaletteMode::EmojiPicker
        ) {
            return;
        }
        let clip_gen = if self.mode == PaletteMode::ClipboardHistory {
            self.clipboard.generation()
        } else {
            0
        };
        let calc_hist_gen = if self.mode == PaletteMode::CalculatorHistory {
            self.calc_history.generation()
        } else {
            0
        };
        let calc_rates_gen = self.calc_rates.generation();
        let calc_live_gen = self.calc_live.generation();
        let app_count = self.apps.lock_ok().len();
        let idx_gen = atlas_indexer::status().generation;
        let key = format!(
            "{:?}|{:?}|{:?}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.mode,
            self.file_filter,
            self.clip_filter,
            self.query,
            app_count,
            idx_gen,
            clip_gen,
            calc_hist_gen,
            calc_rates_gen,
            calc_live_gen,
            self.settings.enabled_calculator,
            self.settings.calc_color_conversion,
            self.settings.calc_weather_enabled,
            self.settings.calc_stocks_enabled,
            self.settings.calc_rem_base_px.to_bits(),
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
                let min_score = self.settings.search_sensitivity.min_fuzzy_score();
                if self.settings.enabled_calculator
                    && let Some(calc) =
                        calculator::evaluate(q, &self.calc_config(), &self.calc_rates, &self.calc_live)
                {
                    let is_stock = matches!(calc.kind, CalcKind::Stock { .. });
                    let idx = self.items.len();
                    self.items.push(PaletteItem {
                        id: "calc".into(),
                        title: calc.display_text().to_string(),
                        subtitle: calc.expression.clone(),
                        alias: None,
                        hotkey: None,
                        kind_label: calc.target_badge.clone().unwrap_or_default(),
                        fallback_icon: Icon::Sliders,
                        tint_index: 5,
                        native_icon_key: Some("nucleo:CalculatorHistory".into()),
                        kind: PaletteItemKind::Calculator(calc),
                    });
                    self.rows.push(RowEntry::Section(if is_stock {
                        "Stock Price".into()
                    } else {
                        "Calculator".into()
                    }));
                    self.rows.push(RowEntry::Item(idx));
                }

                // Collect Applications & Built-in Commands first so exact alias matches always rank #1
                let mut matched_apps: Vec<(i32, AppEntry)> = Vec::new();
                if self.settings.enabled_apps && (!q.is_empty() || self.settings.show_suggestions) {
                    let apps_guard = self.apps.lock_ok();
                    matched_apps = apps_guard
                        .iter()
                        .filter(|a| self.settings.is_item_enabled(&a.icon_key))
                        .filter_map(|a| {
                            let alias = self.settings.alias_for(&a.icon_key);
                            let alias_score = if !q.is_empty() && !alias.is_empty() {
                                if alias.eq_ignore_ascii_case(q) {
                                    Some(2500)
                                } else if alias.to_ascii_lowercase().starts_with(&q.to_ascii_lowercase()) {
                                    Some(1800)
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            let name_score = fuzzy_score(q, &a.name)
                                .filter(|&s| q.is_empty() || s >= min_score);
                            let base = alias_score.max(name_score)?;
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
                }

                let has_native_settings_app = self
                    .apps
                    .lock_ok()
                    .iter()
                    .any(|a| a.name.eq_ignore_ascii_case("Settings") && self.settings.is_item_enabled(&a.icon_key));

                let mut matched_cmds: Vec<(i32, BuiltinCommand)> = Vec::new();
                if self.settings.enabled_commands && (!q.is_empty() || self.settings.show_suggestions) {
                    matched_cmds = self
                        .commands
                        .iter()
                        .filter(|c| match c.id {
                            BuiltinCommandId::ClipboardHistory
                            | BuiltinCommandId::PasteSequentially
                            | BuiltinCommandId::ResetPasteSequence => self.settings.enabled_clipboard,
                            BuiltinCommandId::CalculatorHistory => self.settings.enabled_calculator,
                            BuiltinCommandId::SearchFiles => self.settings.enabled_file_search,
                            BuiltinCommandId::SearchEmoji => self.settings.enabled_emoji,
                            BuiltinCommandId::WindowsSettings => !has_native_settings_app,
                            _ => true,
                        })
                        .filter(|c| {
                            let key = format!("cmd:{:?}", c.id);
                            c.id == BuiltinCommandId::AtlasSettings
                                || self.settings.is_item_enabled(&key)
                        })
                        .filter_map(|c| {
                            let key = format!("cmd:{:?}", c.id);
                            let alias = self.settings.alias_for(&key);
                            let alias_score = if !q.is_empty() && !alias.is_empty() {
                                if alias.eq_ignore_ascii_case(q) {
                                    Some(2500)
                                } else if alias.to_ascii_lowercase().starts_with(&q.to_ascii_lowercase()) {
                                    Some(1800)
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            let s1 = fuzzy_score(q, c.title)
                                .filter(|&s| q.is_empty() || s >= min_score);
                            let s2 = fuzzy_score(q, c.keywords)
                                .map(|s| s - 80)
                                .filter(|&s| q.is_empty() || s >= min_score);
                            let base = alias_score.max(s1.max(s2))?;
                            let frec = self.frecency.bonus(&key);
                            // Keep Atlas's own Settings right at the top for "sett..." queries (Raycast parity)
                            let settings_boost = if !q.is_empty()
                                && c.id == BuiltinCommandId::AtlasSettings
                                && s1.is_some_and(|s| s >= 600)
                            {
                                60
                            } else {
                                0
                            };
                            Some((base + frec / 2 + settings_boost, c.clone()))
                        })
                        .collect();
                    if !q.is_empty() {
                        matched_cmds.sort_by_key(|b| std::cmp::Reverse(b.0));
                    }
                }

                let make_app_item = |settings: &AtlasSettings, app: AppEntry| -> PaletteItem {
                    let icon_key = app.icon_key.clone();
                    let al = settings.alias_for(&icon_key);
                    let hk = settings.hotkey_for(&icon_key);
                    PaletteItem {
                        id: format!("app:{}", app.launch_target),
                        title: app.name.clone(),
                        subtitle: String::new(),
                        alias: (!al.is_empty()).then(|| al.to_string()),
                        hotkey: (!hk.is_empty()).then(|| hk.to_string()),
                        kind_label: app.category.clone(),
                        fallback_icon: Icon::Window,
                        tint_index: 0,
                        native_icon_key: Some(icon_key),
                        kind: PaletteItemKind::App(app),
                    }
                };
                let make_cmd_item = |settings: &AtlasSettings, cmd: BuiltinCommand| -> PaletteItem {
                    let key = format!("cmd:{:?}", cmd.id);
                    let al = settings.alias_for(&key);
                    let hk = settings.hotkey_for(&key);
                    let subtitle = if cmd.id == BuiltinCommandId::WindowsSettings {
                        "System".into()
                    } else {
                        "Atlas".into()
                    };
                    PaletteItem {
                        id: key,
                        title: cmd.title.into(),
                        subtitle,
                        alias: (!al.is_empty()).then(|| al.to_string()),
                        hotkey: (!hk.is_empty()).then(|| hk.to_string()),
                        kind_label: cmd.kind_label.into(),
                        fallback_icon: cmd.icon,
                        tint_index: cmd.tint_index,
                        native_icon_key: Some(format!("nucleo:{:?}", cmd.id)),
                        kind: PaletteItemKind::Command(cmd),
                    }
                };

                if !q.is_empty() {
                    // Unified Raycast-style "Results" ranking across Apps, Commands & Window Management
                    let mut combined: Vec<(i32, PaletteItem)> = Vec::new();
                    for (score, app) in matched_apps.into_iter().take(14) {
                        combined.push((score, make_app_item(&self.settings, app)));
                    }
                    for (score, cmd) in matched_cmds {
                        combined.push((score, make_cmd_item(&self.settings, cmd)));
                    }
                    if self.settings.enabled_window_mgmt {
                        let q_low = q.to_ascii_lowercase();
                        for &wm_cmd in WindowCommandId::ALL {
                            let key = wm_cmd.item_key();
                            if !self.settings.is_item_enabled(&key) {
                                continue;
                            }
                            let al = self.settings.alias_for(&key);
                            let alias_score = if !al.is_empty() {
                                if al.eq_ignore_ascii_case(q) {
                                    Some(2500)
                                } else if al.to_ascii_lowercase().starts_with(&q_low) {
                                    Some(1800)
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            let s1 = fuzzy_score(q, wm_cmd.title()).filter(|&s| s >= min_score);
                            let s2 = fuzzy_score(q, wm_cmd.keywords())
                                .map(|s| s - 90)
                                .filter(|&s| s >= min_score);
                            let Some(base) = alias_score.max(s1.max(s2)) else {
                                continue;
                            };
                            let frec = self.frecency.bonus(&key);
                            let hk = self.settings.hotkey_for(&key);
                            combined.push((
                                base + frec / 2,
                                PaletteItem {
                                    id: key,
                                    title: wm_cmd.title().into(),
                                    subtitle: "Window Management".into(),
                                    alias: (!al.is_empty()).then(|| al.to_string()),
                                    hotkey: (!hk.is_empty()).then(|| hk.to_string()),
                                    kind_label: "Command".into(),
                                    fallback_icon: Icon::Window,
                                    tint_index: 4,
                                    native_icon_key: Some(wm_cmd.icon_key()),
                                    kind: PaletteItemKind::WindowMgmt(wm_cmd),
                                },
                            ));
                        }
                        for custom in &self.settings.wm_custom_commands {
                            let key = custom.item_key();
                            if !self.settings.is_item_enabled(&key) {
                                continue;
                            }
                            let al = self.settings.alias_for(&key);
                            let alias_score = if !al.is_empty() && al.eq_ignore_ascii_case(q) {
                                Some(2500)
                            } else if !al.is_empty() && al.to_ascii_lowercase().starts_with(&q_low) {
                                Some(1800)
                            } else {
                                None
                            };
                            let s1 = fuzzy_score(q, &custom.name).filter(|&s| s >= min_score);
                            let s2 = fuzzy_score(q, "window management custom command")
                                .map(|s| s - 100)
                                .filter(|&s| s >= min_score);
                            let Some(base) = alias_score.max(s1.max(s2)) else {
                                continue;
                            };
                            let frec = self.frecency.bonus(&key);
                            let hk = self.settings.hotkey_for(&key);
                            combined.push((
                                base + frec / 2,
                                PaletteItem {
                                    id: key,
                                    title: custom.name.clone(),
                                    subtitle: "Window Management".into(),
                                    alias: (!al.is_empty()).then(|| al.to_string()),
                                    hotkey: (!hk.is_empty()).then(|| hk.to_string()),
                                    kind_label: "Command".into(),
                                    fallback_icon: Icon::Window,
                                    tint_index: 4,
                                    native_icon_key: Some("wm_icon:custom".into()),
                                    kind: PaletteItemKind::CustomWindowCommand(custom.clone()),
                                },
                            ));
                        }
                        for layout in &self.settings.wm_layouts {
                            let key = layout.item_key();
                            if !self.settings.is_item_enabled(&key) {
                                continue;
                            }
                            let al = self.settings.alias_for(&key);
                            let alias_score = if !al.is_empty() && al.eq_ignore_ascii_case(q) {
                                Some(2500)
                            } else if !al.is_empty() && al.to_ascii_lowercase().starts_with(&q_low) {
                                Some(1800)
                            } else {
                                None
                            };
                            let s1 = fuzzy_score(q, &layout.name).filter(|&s| s >= min_score);
                            let s2 = fuzzy_score(q, "window management layout")
                                .map(|s| s - 100)
                                .filter(|&s| s >= min_score);
                            let Some(base) = alias_score.max(s1.max(s2)) else {
                                continue;
                            };
                            let frec = self.frecency.bonus(&key);
                            let hk = self.settings.hotkey_for(&key);
                            combined.push((
                                base + frec / 2,
                                PaletteItem {
                                    id: key,
                                    title: layout.name.clone(),
                                    subtitle: "Window Management".into(),
                                    alias: (!al.is_empty()).then(|| al.to_string()),
                                    hotkey: (!hk.is_empty()).then(|| hk.to_string()),
                                    kind_label: "Layout".into(),
                                    fallback_icon: Icon::Grid,
                                    tint_index: 4,
                                    native_icon_key: Some("wm_icon:layout".into()),
                                    kind: PaletteItemKind::WindowLayout(layout.clone()),
                                },
                            ));
                        }
                    }
                    combined.sort_by(|a, b| {
                        b.0.cmp(&a.0)
                            .then_with(|| a.1.title.to_ascii_lowercase().cmp(&b.1.title.to_ascii_lowercase()))
                    });
                    if !combined.is_empty() {
                        self.rows.push(RowEntry::Section("Results".into()));
                        for (_, item) in combined.into_iter().take(48) {
                            let idx = self.items.len();
                            self.items.push(item);
                            self.rows.push(RowEntry::Item(idx));
                        }
                    }
                } else {
                    if !matched_apps.is_empty() {
                        self.rows.push(RowEntry::Section("Favorites".into()));
                        for (_, app) in matched_apps.into_iter().take(7) {
                            let idx = self.items.len();
                            self.items.push(make_app_item(&self.settings, app));
                            self.rows.push(RowEntry::Item(idx));
                        }
                    }
                    if !matched_cmds.is_empty() {
                        self.rows.push(RowEntry::Section("Suggestions".into()));
                        for (_, cmd) in matched_cmds {
                            let idx = self.items.len();
                            self.items.push(make_cmd_item(&self.settings, cmd));
                            self.rows.push(RowEntry::Item(idx));
                        }
                    }
                }

                // Saved Quicklinks (matching query or alias)
                if self.settings.enabled_quicklinks && !self.settings.quicklinks.is_empty() && !q.is_empty() {
                    let matched_ql: Vec<QuicklinkEntry> = self
                        .settings
                        .quicklinks
                        .iter()
                        .filter(|ql| {
                            (!ql.alias.is_empty() && ql.alias.eq_ignore_ascii_case(q))
                                || fuzzy_score(q, &ql.name).is_some_and(|s| s >= min_score)
                                || fuzzy_score(q, &ql.target).is_some_and(|s| s >= min_score)
                                || (!ql.alias.is_empty() && fuzzy_score(q, &ql.alias).is_some())
                        })
                        .cloned()
                        .collect();
                    if !matched_ql.is_empty() {
                        self.rows.push(RowEntry::Section("Quicklinks".into()));
                        for ql in matched_ql {
                            let idx = self.items.len();
                            let al = (!ql.alias.is_empty()).then(|| ql.alias.clone());
                            self.items.push(PaletteItem {
                                id: format!("ql:{}", ql.target),
                                title: ql.name.clone(),
                                subtitle: shorten_path(&ql.target),
                                alias: al,
                                hotkey: None,
                                kind_label: "Quicklink".into(),
                                fallback_icon: Icon::Link,
                                tint_index: 4,
                                native_icon_key: None,
                                kind: PaletteItemKind::Quicklink(ql),
                            });
                            self.rows.push(RowEntry::Item(idx));
                        }
                    }
                }

                // Saved Snippets (matching keyword, name, or body)
                if self.settings.enabled_snippets && !self.settings.snippets.is_empty() && !q.is_empty() {
                    let matched_sn: Vec<SnippetEntry> = self
                        .settings
                        .snippets
                        .iter()
                        .filter(|sn| {
                            (!sn.keyword.is_empty() && sn.keyword.eq_ignore_ascii_case(q))
                                || (!sn.keyword.is_empty() && fuzzy_score(q, &sn.keyword).is_some())
                                || fuzzy_score(q, &sn.name).is_some_and(|s| s >= min_score)
                                || fuzzy_score(q, &sn.content).is_some_and(|s| s >= min_score + 60)
                        })
                        .cloned()
                        .collect();
                    if !matched_sn.is_empty() {
                        self.rows.push(RowEntry::Section("Snippets".into()));
                        for sn in matched_sn {
                            let idx = self.items.len();
                            let kw = (!sn.keyword.is_empty()).then(|| sn.keyword.clone());
                            let preview = truncate_chars(&sn.content.replace('\n', " "), 36);
                            self.items.push(PaletteItem {
                                id: format!("sn:{}", sn.name),
                                title: sn.name.clone(),
                                subtitle: preview,
                                alias: kw,
                                hotkey: None,
                                kind_label: "Snippet".into(),
                                fallback_icon: Icon::Pencil,
                                tint_index: 6,
                                native_icon_key: None,
                                kind: PaletteItemKind::Snippet(sn),
                            });
                            self.rows.push(RowEntry::Item(idx));
                        }
                    }
                }

                // Inline NTFS File Search hits
                if self.settings.enabled_file_search && self.settings.include_files_in_root && q.len() >= 2 {
                    let hits: Vec<SearchHit> = atlas_indexer::search(q, 24)
                        .into_iter()
                        .filter(|h| {
                            (self.settings.show_hidden_files || !h.title.starts_with('.'))
                                && !self.settings.excluded_paths.iter().any(|ex| {
                                    h.path.to_ascii_lowercase().starts_with(&ex.to_ascii_lowercase())
                                })
                        })
                        .take(10)
                        .collect();
                    if !hits.is_empty() {
                        self.rows.push(RowEntry::Section("Files".into()));
                        for hit in hits {
                            let idx = self.items.len();
                            let icon_key = Some(ShellIconCache::key_for_file(&hit.path, hit.is_dir));
                            self.items.push(PaletteItem {
                                id: format!("file:{}", hit.path),
                                title: hit.title.clone(),
                                subtitle: shorten_path(&hit.path),
                                alias: None,
                                hotkey: None,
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
                let is_disk_browse = is_disk_path_query(q);
                let (section_title, hits): (&str, Vec<SearchHit>) = if is_disk_browse {
                    let disk_hits = browse_disk_path(
                        q,
                        self.file_filter,
                        self.settings.show_hidden_files,
                        &self.settings.excluded_paths,
                    );
                    ("Results (Disk)", disk_hits)
                } else if q.starts_with('.') && q.len() >= 2 && !q.contains(['\\', '/']) {
                    // Dot-extension filter (e.g. `.png`, `.rs`) matching Raycast File Search
                    let ext_q = q[1..].to_ascii_lowercase();
                    let raw = atlas_indexer::search(&ext_q, 300);
                    let filtered = raw
                        .into_iter()
                        .filter(|h| {
                            !h.is_dir
                                && std::path::Path::new(&h.path)
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .is_some_and(|e| e.to_ascii_lowercase().starts_with(&ext_q))
                                && self.file_filter.matches(&h.path, false)
                                && (self.settings.show_hidden_files || !h.title.starts_with('.'))
                                && !self.settings.excluded_paths.iter().any(|ex| h.path.eq_ignore_ascii_case(ex))
                        })
                        .take(80)
                        .collect();
                    ("Results (Index)", filtered)
                } else {
                    let raw_hits = if q.is_empty() {
                        atlas_indexer::recent_files(60)
                    } else {
                        atlas_indexer::search(q, 160)
                    };
                    let filtered = raw_hits
                        .into_iter()
                        .filter(|h| {
                            self.file_filter.matches(&h.path, h.is_dir)
                                && (self.settings.show_hidden_files || !h.title.starts_with('.'))
                                && !self.settings.excluded_paths.iter().any(|ex| h.path.eq_ignore_ascii_case(ex))
                        })
                        .take(60)
                        .collect();
                    (if q.is_empty() { "Recently Used" } else { "Results (Index)" }, filtered)
                };
                if !hits.is_empty() {
                    self.rows.push(RowEntry::Section(section_title.into()));
                    for hit in hits {
                        let idx = self.items.len();
                        let icon_key = Some(ShellIconCache::key_for_file(&hit.path, hit.is_dir));
                        self.items.push(PaletteItem {
                            id: format!("file:{}", hit.path),
                            title: hit.title.clone(),
                            subtitle: shorten_path(&hit.path),
                            alias: None,
                            hotkey: None,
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
                let matched: Vec<ClipboardEntry> = entries
                    .into_iter()
                    .filter(|e| {
                        self.clip_filter.matches(&e.kind)
                            && (q.is_empty()
                                || fuzzy_score(q, &e.text).is_some()
                                || fuzzy_score(q, &e.preview).is_some()
                                || e.custom_title.as_deref().is_some_and(|ct| fuzzy_score(q, ct).is_some())
                                || e.ocr_text.as_deref().is_some_and(|ot| fuzzy_score(q, ot).is_some())
                                || matches!(&e.kind, ClipboardKind::Link { title: Some(t), .. } if fuzzy_score(q, t).is_some()))
                    })
                    .collect();
                if !matched.is_empty() {
                    let mut current_section: Option<&'static str> = None;
                    for entry in matched {
                        let sec = if entry.pinned {
                            "Pinned"
                        } else {
                            date_group_label(entry.copied_at)
                        };
                        if current_section != Some(sec) {
                            self.rows.push(RowEntry::Section(sec.into()));
                            current_section = Some(sec);
                        }
                        let idx = self.items.len();
                        let (fallback_icon, native_icon_key) = match &entry.kind {
                            ClipboardKind::Text => (Icon::Copy, None),
                            ClipboardKind::Image { .. } => (Icon::Photo, None),
                            ClipboardKind::Files { paths } => {
                                let key = paths.first().map(|p| {
                                    ShellIconCache::key_for_file(p, std::path::Path::new(p).is_dir())
                                });
                                (Icon::Layers, key)
                            }
                            ClipboardKind::Link { .. } => (Icon::Link, None),
                            ClipboardKind::Email { .. } => (Icon::Mail, None),
                            ClipboardKind::Color { .. } => (Icon::Palette, None),
                        };
                        let kind_label = entry.kind.type_label().to_string();
                        let display_title = entry
                            .custom_title
                            .clone()
                            .unwrap_or_else(|| entry.preview.clone());
                        self.items.push(PaletteItem {
                            id: format!("clip:{}", entry.id),
                            title: display_title,
                            subtitle: String::new(),
                            alias: None,
                            hotkey: None,
                            kind_label,
                            fallback_icon,
                            tint_index: if entry.pinned { 6 } else { 2 },
                            native_icon_key,
                            kind: PaletteItemKind::Clipboard(entry),
                        });
                        self.rows.push(RowEntry::Item(idx));
                    }
                }
            }
            PaletteMode::CalculatorHistory => {
                if let Some(calc) =
                    calculator::evaluate(q, &self.calc_config(), &self.calc_rates, &self.calc_live)
                {
                    let is_stock = matches!(calc.kind, CalcKind::Stock { .. });
                    let idx = self.items.len();
                    self.items.push(PaletteItem {
                        id: "calc".into(),
                        title: calc.display_text().to_string(),
                        subtitle: calc.expression.clone(),
                        alias: None,
                        hotkey: None,
                        kind_label: calc.target_badge.clone().unwrap_or_default(),
                        fallback_icon: Icon::Sliders,
                        tint_index: 5,
                        native_icon_key: Some("nucleo:CalculatorHistory".into()),
                        kind: PaletteItemKind::Calculator(calc),
                    });
                    self.rows.push(RowEntry::Section(if is_stock {
                        "Stock Price".into()
                    } else {
                        "Calculator".into()
                    }));
                    self.rows.push(RowEntry::Item(idx));
                }
                let entries = self.calc_history.search(q);
                if !entries.is_empty() {
                    let mut current_section: Option<&'static str> = None;
                    for entry in entries {
                        let sec = date_group_label(entry.created_at);
                        if current_section != Some(sec) {
                            self.rows.push(RowEntry::Section(sec.into()));
                            current_section = Some(sec);
                        }
                        let idx = self.items.len();
                        self.items.push(PaletteItem {
                            id: format!("calch:{}", entry.id),
                            title: entry.expression.clone(),
                            subtitle: entry.result.clone(),
                            alias: None,
                            hotkey: None,
                            kind_label: entry.target_badge.clone().unwrap_or_default(),
                            fallback_icon: Icon::Sliders,
                            tint_index: 5,
                            native_icon_key: Some("nucleo:CalculatorHistory".into()),
                            kind: PaletteItemKind::CalcHistory(entry),
                        });
                        self.rows.push(RowEntry::Item(idx));
                    }
                }
            }
            PaletteMode::Settings | PaletteMode::SendFeedback | PaletteMode::EmojiPicker => {}
        }

        if self.selected >= self.items.len() {
            self.selected = self.items.len().saturating_sub(1);
        }
    }

    fn primary_action_label(&self) -> Cow<'static, str> {
        if self.mode == PaletteMode::EmojiPicker {
            if self.settings.emoji_primary_action == EmojiPrimaryAction::CopyToClipboard {
                return Cow::Borrowed("Copy to Clipboard");
            }
            if let Some(app) = crate::platform::os::previous_foreground_app_name()
                && !app.eq_ignore_ascii_case("Atlas")
            {
                return Cow::Owned(format!("Paste to {}", truncate_chars(&app, 18)));
            }
            return Cow::Borrowed("Paste");
        }
        let Some(item) = self.items.get(self.selected) else {
            return Cow::Borrowed(match self.mode {
                PaletteMode::Root => "Open",
                PaletteMode::FileSearch => "Open",
                PaletteMode::ClipboardHistory => "Paste",
                PaletteMode::CalculatorHistory => "Copy Answer",
                PaletteMode::EmojiPicker => "Paste",
                PaletteMode::Settings | PaletteMode::SendFeedback => "Done",
            });
        };
        match &item.kind {
            PaletteItemKind::Calculator(c) => {
                if c.is_actionable() {
                    Cow::Borrowed("Copy Answer")
                } else {
                    Cow::Borrowed("")
                }
            }
            PaletteItemKind::CalcHistory(_) => Cow::Borrowed("Copy Answer"),
            PaletteItemKind::App(_) => Cow::Borrowed("Open Application"),
            PaletteItemKind::Command(_)
            | PaletteItemKind::WindowMgmt(_)
            | PaletteItemKind::CustomWindowCommand(_) => Cow::Borrowed("Open Command"),
            PaletteItemKind::WindowLayout(_) => Cow::Borrowed("Apply Layout"),
            PaletteItemKind::Quicklink(_) => Cow::Borrowed("Open Quicklink"),
            PaletteItemKind::Snippet(_) => {
                if let Some(app) = crate::platform::os::previous_foreground_app_name()
                    && !app.eq_ignore_ascii_case("Atlas")
                {
                    return Cow::Owned(format!("Paste to {}", truncate_chars(&app, 18)));
                }
                Cow::Borrowed("Paste Snippet")
            }
            PaletteItemKind::File(f) => Cow::Borrowed(if f.is_dir { "Open Folder" } else { "Open" }),
            PaletteItemKind::Clipboard(_) => match self.settings.clipboard_default_action {
                ClipboardDefaultAction::Copy => Cow::Borrowed("Copy to Clipboard"),
                ClipboardDefaultAction::PastePlainText => Cow::Borrowed("Paste Plain Text"),
                ClipboardDefaultAction::Paste => {
                    if let Some(app) = crate::platform::os::previous_foreground_app_name()
                        && !app.eq_ignore_ascii_case("Atlas")
                    {
                        return Cow::Owned(format!("Paste to {}", truncate_chars(&app, 18)));
                    }
                    Cow::Borrowed("Paste")
                }
            },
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
                title: "Calculator History".into(),
                shortcut: "",
                icon: Icon::Sliders,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::OpenMode(PaletteMode::CalculatorHistory),
            },
            ContextAction {
                title: "Search Emoji & Symbols".into(),
                shortcut: "",
                icon: Icon::Star,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::OpenMode(PaletteMode::EmojiPicker),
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
                title: match (self.settings.dark, self.settings.theme_style) {
                    (true, ThemeStyle::Glass) => "Switch to Light Glass".into(),
                    (false, ThemeStyle::Glass) => "Switch to Dark Glass".into(),
                    (true, ThemeStyle::Opaque) => "Switch to Light Opaque".into(),
                    (false, ThemeStyle::Opaque) => "Switch to Dark Opaque".into(),
                },
                shortcut: "",
                icon: if self.settings.dark { Icon::Sun } else { Icon::Moon },
                destructive: false,
                starts_section: false,
                effect: ActionEffect::ToggleTheme,
            },
            ContextAction {
                title: if self.settings.theme_style == ThemeStyle::Opaque {
                    "Switch to Liquid Glass".into()
                } else {
                    "Switch to Opaque Theme".into()
                },
                shortcut: "",
                icon: Icon::Layers,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::ToggleThemeStyle,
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

    fn ext_menu_actions(&self) -> Vec<ContextAction> {
        let all = if self.mode == PaletteMode::CalculatorHistory {
            vec![
                ContextAction {
                    title: "Configure Extension".into(),
                    shortcut: "Ctrl Alt ,",
                    icon: Icon::Gear,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::OpenSettingsTab(SettingsTab::Calculator),
                },
                ContextAction {
                    title: "Refresh Exchange Rates".into(),
                    shortcut: "",
                    icon: Icon::Flash,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::RefreshCalcLive(CalcLiveTag::Currency),
                },
                ContextAction {
                    title: "Clear Calculator History".into(),
                    shortcut: "",
                    icon: Icon::Trash,
                    destructive: true,
                    starts_section: false,
                    effect: ActionEffect::ClearCalcHistory,
                },
                ContextAction {
                    title: "Send Feedback".into(),
                    shortcut: "",
                    icon: Icon::Info,
                    destructive: false,
                    starts_section: true,
                    effect: ActionEffect::OpenFeedback,
                },
            ]
        } else {
            let target_tab = match self.mode {
                PaletteMode::ClipboardHistory => SettingsTab::Clipboard,
                PaletteMode::FileSearch => SettingsTab::FileSearch,
                PaletteMode::EmojiPicker => SettingsTab::Emoji,
                _ => SettingsTab::General,
            };
            vec![
                ContextAction {
                    title: "Configure Command...".into(),
                    shortcut: "Ctrl Shift ,",
                    icon: Icon::Gear,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::OpenSettingsTab(target_tab),
                },
                ContextAction {
                    title: "Configure Extension".into(),
                    shortcut: "Ctrl Alt ,",
                    icon: Icon::Gear,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::OpenSettingsTab(target_tab),
                },
                ContextAction {
                    title: "Send Feedback".into(),
                    shortcut: "",
                    icon: Icon::Info,
                    destructive: false,
                    starts_section: true,
                    effect: ActionEffect::OpenFeedback,
                },
            ]
        };
        let q = self.filter_search.trim();
        if q.is_empty() {
            all
        } else {
            all.into_iter().filter(|a| fuzzy_score(q, &a.title).is_some()).collect()
        }
    }

    fn filter_menu_actions(&self) -> Vec<ContextAction> {
        let q = self.filter_search.trim();
        FileSearchFilter::ALL
            .iter()
            .filter(|f| q.is_empty() || fuzzy_score(q, f.title()).is_some())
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

    fn clip_filter_menu_actions(&self) -> Vec<ContextAction> {
        let q = self.filter_search.trim();
        ClipboardFilter::ALL
            .iter()
            .enumerate()
            .filter(|(_, f)| q.is_empty() || fuzzy_score(q, f.title()).is_some())
            .map(|(i, &f)| ContextAction {
                title: f.title().into(),
                shortcut: if f == self.clip_filter { "✓" } else { "" },
                icon: f.icon(),
                destructive: false,
                starts_section: q.is_empty() && i == 1,
                effect: ActionEffect::SelectClipboardFilter(f),
            })
            .collect()
    }

    fn emoji_filter_menu_actions(&self) -> Vec<ContextAction> {
        let q = self.filter_search.trim();
        EmojiCategory::ALL
            .iter()
            .filter(|c| q.is_empty() || fuzzy_score(q, c.title()).is_some())
            .map(|&cat| ContextAction {
                title: cat.title().into(),
                shortcut: if cat == self.emoji_state.filter { "✓" } else { "" },
                icon: cat.icon(),
                destructive: false,
                starts_section: q.is_empty() && cat.starts_dropdown_group(),
                effect: ActionEffect::SelectEmojiFilter(cat),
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
        if self.mode == PaletteMode::EmojiPicker {
            let Some(item_idx) = self.emoji_state.selected_item_idx() else {
                return vec![ContextAction {
                    title: "Search with Smart AI".into(),
                    shortcut: "Tab",
                    icon: Icon::Search,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::SearchEmojiSmart,
                }];
            };
            let is_pinned = self.emoji_store.is_pinned(item_idx);
            let has_skin = self
                .emoji_store
                .get(item_idx)
                .is_some_and(|it| it.has_skin_tones);
            let mut actions = vec![
                ContextAction {
                    title: self.primary_action_label().into_owned(),
                    shortcut: "↵",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::PasteEmoji {
                        item_idx,
                        keep_open: false,
                        tone_override: None,
                    },
                },
                ContextAction {
                    title: "Copy to Clipboard".into(),
                    shortcut: "Ctrl ↵",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyEmoji {
                        item_idx,
                        tone_override: None,
                    },
                },
                ContextAction {
                    title: "Paste and Keep Window Open".into(),
                    shortcut: "Ctrl Shift ↵",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::PasteEmoji {
                        item_idx,
                        keep_open: true,
                        tone_override: None,
                    },
                },
                ContextAction {
                    title: "Search with Smart AI".into(),
                    shortcut: "Tab",
                    icon: Icon::Star,
                    destructive: false,
                    starts_section: true,
                    effect: ActionEffect::SearchEmojiSmart,
                },
                ContextAction {
                    title: "Copy Unicode".into(),
                    shortcut: "Ctrl Shift U",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyEmojiUnicode(item_idx),
                },
                ContextAction {
                    title: "Copy Name".into(),
                    shortcut: "Ctrl Shift N",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyEmojiName(item_idx),
                },
            ];
            if has_skin {
                actions.push(ContextAction {
                    title: "Skin Tone Variant...".into(),
                    shortcut: "Ctrl T",
                    icon: Icon::Palette,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::OpenEmojiSkinTone,
                });
            }
            actions.push(ContextAction {
                title: if is_pinned {
                    "Unpin Emoji".into()
                } else {
                    "Pin Emoji".into()
                },
                shortcut: "Ctrl Shift P",
                icon: Icon::Star,
                destructive: false,
                starts_section: true,
                effect: ActionEffect::TogglePinEmoji(item_idx),
            });
            actions.push(ContextAction {
                title: "Reset Ranking".into(),
                shortcut: "",
                icon: Icon::Sliders,
                destructive: false,
                starts_section: false,
                effect: ActionEffect::ResetEmojiRanking(item_idx),
            });
            actions.push(ContextAction {
                title: "Edit Custom Keywords".into(),
                shortcut: "Ctrl E",
                icon: Icon::Pencil,
                destructive: false,
                starts_section: true,
                effect: ActionEffect::EditEmojiKeywords,
            });
            return actions;
        }
        let Some(item) = self.items.get(self.selected) else {
            return Vec::new();
        };
        let mut actions = vec![ContextAction {
            title: self.primary_action_label().into_owned(),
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
                if !c.is_actionable() {
                    actions.clear();
                    actions.push(ContextAction {
                        title: "Copy Expression".into(),
                        shortcut: "",
                        icon: Icon::Copy,
                        destructive: false,
                        starts_section: false,
                        effect: ActionEffect::CopyText(c.expression.clone()),
                    });
                } else {
                    if let Some(first) = actions.first_mut() {
                        first.icon = Icon::Copy;
                    }
                    actions.push(ContextAction {
                        title: "Paste Answer".into(),
                        shortcut: "Ctrl Shift ↵",
                        icon: Icon::Copy,
                        destructive: false,
                        starts_section: false,
                        effect: ActionEffect::PasteCalcAnswer(c.copy_text().to_string()),
                    });
                    if c.can_chain {
                        actions.push(ContextAction {
                            title: "Put Answer in Search Bar".into(),
                            shortcut: "Ctrl ↵",
                            icon: Icon::Sliders,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::PutCalcInSearchBar(c.copy_text().to_string()),
                        });
                    }
                    actions.push(ContextAction {
                        title: "Copy Expression".into(),
                        shortcut: "",
                        icon: Icon::Copy,
                        destructive: false,
                        starts_section: false,
                        effect: ActionEffect::CopyText(c.expression.clone()),
                    });
                    actions.push(ContextAction {
                        title: "Copy Question and Answer".into(),
                        shortcut: "",
                        icon: Icon::Copy,
                        destructive: false,
                        starts_section: false,
                        effect: ActionEffect::CopyText(format!(
                            "{} = {}",
                            c.expression,
                            c.display_text()
                        )),
                    });
                    if let CalcKind::Color { formats, .. } = &c.kind {
                        for (i, (lbl, val)) in formats.iter().enumerate() {
                            actions.push(ContextAction {
                                title: format!("Copy as {lbl}"),
                                shortcut: "",
                                icon: Icon::Palette,
                                destructive: false,
                                starts_section: i == 0,
                                effect: ActionEffect::CopyText(val.clone()),
                            });
                        }
                    }
                }
                if let Some(tag) = c.live_tag {
                    actions.push(ContextAction {
                        title: "Refresh Live Data".into(),
                        shortcut: "",
                        icon: Icon::Flash,
                        destructive: false,
                        starts_section: true,
                        effect: ActionEffect::RefreshCalcLive(tag),
                    });
                }
                if self.mode == PaletteMode::Root {
                    actions.push(ContextAction {
                        title: "Open Calculator History".into(),
                        shortcut: "",
                        icon: Icon::Sliders,
                        destructive: false,
                        starts_section: true,
                        effect: ActionEffect::OpenMode(PaletteMode::CalculatorHistory),
                    });
                }
            }
            PaletteItemKind::CalcHistory(entry) => {
                if let Some(first) = actions.first_mut() {
                    first.icon = Icon::Copy;
                }
                actions.push(ContextAction {
                    title: "Paste Answer".into(),
                    shortcut: "Ctrl Shift ↵",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::PasteCalcAnswer(entry.copy_text.clone()),
                });
                actions.push(ContextAction {
                    title: "Put Answer in Search Bar".into(),
                    shortcut: "Ctrl ↵",
                    icon: Icon::Sliders,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::PutCalcInSearchBar(entry.copy_text.clone()),
                });
                actions.push(ContextAction {
                    title: "Copy Expression".into(),
                    shortcut: "",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyText(entry.expression.clone()),
                });
                actions.push(ContextAction {
                    title: "Copy Calculation".into(),
                    shortcut: "",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyText(format!(
                        "{} = {}",
                        entry.expression, entry.result
                    )),
                });
                actions.push(ContextAction {
                    title: "Delete Entry".into(),
                    shortcut: "Ctrl D",
                    icon: Icon::Trash,
                    destructive: true,
                    starts_section: true,
                    effect: ActionEffect::DeleteCalcHistory(entry.id),
                });
                actions.push(ContextAction {
                    title: "Delete All Entries".into(),
                    shortcut: "Ctrl Alt D",
                    icon: Icon::Trash,
                    destructive: true,
                    starts_section: false,
                    effect: ActionEffect::ClearCalcHistory,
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
                    title: "Open in Terminal".into(),
                    shortcut: "Ctrl T",
                    icon: Icon::Keyboard,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::OpenInTerminal(f.path.clone()),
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
                    icon: Icon::Trash,
                    destructive: true,
                    starts_section: false,
                    effect: ActionEffect::ExcludeFromIndex(f.path.clone()),
                });
            }
            PaletteItemKind::Clipboard(e) => {
                // Replace default primary row icon with crisp clipboard icon
                if let Some(first) = actions.first_mut() {
                    first.icon = Icon::Copy;
                }
                actions.push(ContextAction {
                    title: "Copy to Clipboard".into(),
                    shortcut: "Ctrl ↵",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyClipboard(e.clone()),
                });
                actions.push(ContextAction {
                    title: "Paste and Keep Window Open".into(),
                    shortcut: "Ctrl Shift ↵",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::PasteClipboardKeepOpen(e.clone()),
                });
                if !matches!(e.kind, ClipboardKind::Image { .. } | ClipboardKind::Files { .. }) {
                    actions.push(ContextAction {
                        title: "Paste as Plain Text".into(),
                        shortcut: "Alt Shift ↵",
                        icon: Icon::Copy,
                        destructive: false,
                        starts_section: false,
                        effect: ActionEffect::PasteClipboardPlainText(e.text.clone()),
                    });
                }

                let cur_title = e
                    .custom_title
                    .clone()
                    .unwrap_or_else(|| e.preview.clone());

                match &e.kind {
                    ClipboardKind::Link { url, title, .. } => {
                        actions.push(ContextAction {
                            title: "Open in Browser".into(),
                            shortcut: "Ctrl O",
                            icon: Icon::Link,
                            destructive: false,
                            starts_section: true,
                            effect: ActionEffect::OpenUrl(url.clone()),
                        });
                        actions.push(ContextAction {
                            title: "Refresh Link Preview".into(),
                            shortcut: "",
                            icon: Icon::Photo,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::RefreshLinkPreview(e.id),
                        });
                        actions.push(ContextAction {
                            title: "Edit".into(),
                            shortcut: "Ctrl E",
                            icon: Icon::Pencil,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::EditClipboard(e.id, e.text.clone()),
                        });
                        actions.push(ContextAction {
                            title: "Rename Entry...".into(),
                            shortcut: "Ctrl Shift E",
                            icon: Icon::Grid,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::RenameClipboard(e.id, cur_title.clone()),
                        });
                        actions.push(ContextAction {
                            title: if e.pinned { "Unpin Entry".into() } else { "Pin Entry".into() },
                            shortcut: "Ctrl .",
                            icon: Icon::Star,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::TogglePinClipboard(e.id),
                        });
                        actions.push(ContextAction {
                            title: "Save as Snippet".into(),
                            shortcut: "Ctrl S",
                            icon: Icon::Sliders,
                            destructive: false,
                            starts_section: true,
                            effect: ActionEffect::SaveAsSnippet(
                                title.clone().unwrap_or_else(|| cur_title.clone()),
                                url.clone(),
                            ),
                        });
                        actions.push(ContextAction {
                            title: "Save as Quicklink".into(),
                            shortcut: "Ctrl Shift S",
                            icon: Icon::Link,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::SaveQuicklink(
                                title.clone().unwrap_or_else(|| cur_title.clone()),
                                url.clone(),
                            ),
                        });
                    }
                    ClipboardKind::Image { image_path, .. } => {
                        actions.push(ContextAction {
                            title: "Rename Entry...".into(),
                            shortcut: "Ctrl Shift E",
                            icon: Icon::Grid,
                            destructive: false,
                            starts_section: true,
                            effect: ActionEffect::RenameClipboard(e.id, cur_title.clone()),
                        });
                        actions.push(ContextAction {
                            title: "Open With...".into(),
                            shortcut: "Ctrl O",
                            icon: Icon::Share,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::OpenWith(image_path.clone()),
                        });
                        actions.push(ContextAction {
                            title: "Show in File Explorer".into(),
                            shortcut: "Ctrl Shift O",
                            icon: Icon::Folder,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::RevealInExplorer(image_path.clone()),
                        });
                        actions.push(ContextAction {
                            title: "Quick Look".into(),
                            shortcut: "Ctrl Y",
                            icon: Icon::Eye,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::QuickLook,
                        });
                        actions.push(ContextAction {
                            title: if e.pinned { "Unpin Entry".into() } else { "Pin Entry".into() },
                            shortcut: "Ctrl .",
                            icon: Icon::Star,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::TogglePinClipboard(e.id),
                        });
                        actions.push(ContextAction {
                            title: "Save as File...".into(),
                            shortcut: "Ctrl Alt Shift S",
                            icon: Icon::Download,
                            destructive: false,
                            starts_section: true,
                            effect: ActionEffect::SaveImageAsFile(
                                image_path.clone(),
                                format!("{}.png", sanitize_filename(&cur_title)),
                            ),
                        });
                        actions.push(ContextAction {
                            title: "Copy Text from Image".into(),
                            shortcut: "Ctrl Alt C",
                            icon: Icon::Copy,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::OcrImageToClipboard(
                                image_path.clone(),
                                e.ocr_text.clone(),
                            ),
                        });
                    }
                    ClipboardKind::Files { paths } => {
                        if let Some(first) = paths.first().cloned() {
                            actions.push(ContextAction {
                                title: "Open With...".into(),
                                shortcut: "Ctrl O",
                                icon: Icon::Share,
                                destructive: false,
                                starts_section: true,
                                effect: ActionEffect::OpenWith(first.clone()),
                            });
                            actions.push(ContextAction {
                                title: "Show in File Explorer".into(),
                                shortcut: "Ctrl Shift O",
                                icon: Icon::Folder,
                                destructive: false,
                                starts_section: false,
                                effect: ActionEffect::RevealInExplorer(first.clone()),
                            });
                            actions.push(ContextAction {
                                title: "Quick Look".into(),
                                shortcut: "Ctrl Y",
                                icon: Icon::Eye,
                                destructive: false,
                                starts_section: false,
                                effect: ActionEffect::QuickLook,
                            });
                            actions.push(ContextAction {
                                title: "Copy Path".into(),
                                shortcut: "Alt Shift C",
                                icon: Icon::Copy,
                                destructive: false,
                                starts_section: false,
                                effect: ActionEffect::CopyText(first.clone()),
                            });
                            actions.push(ContextAction {
                                title: "Rename Entry...".into(),
                                shortcut: "Ctrl Shift E",
                                icon: Icon::Grid,
                                destructive: false,
                                starts_section: false,
                                effect: ActionEffect::RenameClipboard(e.id, cur_title.clone()),
                            });
                            actions.push(ContextAction {
                                title: if e.pinned { "Unpin Entry".into() } else { "Pin Entry".into() },
                                shortcut: "Ctrl .",
                                icon: Icon::Star,
                                destructive: false,
                                starts_section: false,
                                effect: ActionEffect::TogglePinClipboard(e.id),
                            });
                            actions.push(ContextAction {
                                title: "Save as Quicklink".into(),
                                shortcut: "Ctrl Shift S",
                                icon: Icon::Link,
                                destructive: false,
                                starts_section: true,
                                effect: ActionEffect::SaveQuicklink(cur_title.clone(), first),
                            });
                        }
                    }
                    ClipboardKind::Email { address } => {
                        actions.push(ContextAction {
                            title: "Send Email".into(),
                            shortcut: "Ctrl O",
                            icon: Icon::Mail,
                            destructive: false,
                            starts_section: true,
                            effect: ActionEffect::OpenUrl(format!("mailto:{address}")),
                        });
                        actions.push(ContextAction {
                            title: "Edit".into(),
                            shortcut: "Ctrl E",
                            icon: Icon::Pencil,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::EditClipboard(e.id, e.text.clone()),
                        });
                        actions.push(ContextAction {
                            title: "Rename Entry...".into(),
                            shortcut: "Ctrl Shift E",
                            icon: Icon::Grid,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::RenameClipboard(e.id, cur_title.clone()),
                        });
                        actions.push(ContextAction {
                            title: if e.pinned { "Unpin Entry".into() } else { "Pin Entry".into() },
                            shortcut: "Ctrl .",
                            icon: Icon::Star,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::TogglePinClipboard(e.id),
                        });
                        actions.push(ContextAction {
                            title: "Save as Snippet".into(),
                            shortcut: "Ctrl S",
                            icon: Icon::Sliders,
                            destructive: false,
                            starts_section: true,
                            effect: ActionEffect::SaveAsSnippet(cur_title.clone(), address.clone()),
                        });
                    }
                    ClipboardKind::Color { r, g, b, a, .. } => {
                        actions.push(ContextAction {
                            title: "Copy HEX".into(),
                            shortcut: "",
                            icon: Icon::Copy,
                            destructive: false,
                            starts_section: true,
                            effect: ActionEffect::CopyText(format_color_hex(*r, *g, *b, *a)),
                        });
                        actions.push(ContextAction {
                            title: "Copy RGB".into(),
                            shortcut: "",
                            icon: Icon::Copy,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::CopyText(format_color_rgb(*r, *g, *b, *a)),
                        });
                        actions.push(ContextAction {
                            title: "Copy HSL".into(),
                            shortcut: "",
                            icon: Icon::Copy,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::CopyText(format_color_hsl(*r, *g, *b)),
                        });
                        actions.push(ContextAction {
                            title: "Edit".into(),
                            shortcut: "Ctrl E",
                            icon: Icon::Pencil,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::EditClipboard(e.id, e.text.clone()),
                        });
                        actions.push(ContextAction {
                            title: "Rename Entry...".into(),
                            shortcut: "Ctrl Shift E",
                            icon: Icon::Grid,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::RenameClipboard(e.id, cur_title.clone()),
                        });
                        actions.push(ContextAction {
                            title: if e.pinned { "Unpin Entry".into() } else { "Pin Entry".into() },
                            shortcut: "Ctrl .",
                            icon: Icon::Star,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::TogglePinClipboard(e.id),
                        });
                        actions.push(ContextAction {
                            title: "Save as Snippet".into(),
                            shortcut: "Ctrl S",
                            icon: Icon::Sliders,
                            destructive: false,
                            starts_section: true,
                            effect: ActionEffect::SaveAsSnippet(cur_title.clone(), e.text.clone()),
                        });
                    }
                    ClipboardKind::Text => {
                        actions.push(ContextAction {
                            title: "Edit".into(),
                            shortcut: "Ctrl E",
                            icon: Icon::Pencil,
                            destructive: false,
                            starts_section: true,
                            effect: ActionEffect::EditClipboard(e.id, e.text.clone()),
                        });
                        actions.push(ContextAction {
                            title: "Rename Entry...".into(),
                            shortcut: "Ctrl Shift E",
                            icon: Icon::Grid,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::RenameClipboard(e.id, cur_title.clone()),
                        });
                        actions.push(ContextAction {
                            title: if e.pinned { "Unpin Entry".into() } else { "Pin Entry".into() },
                            shortcut: "Ctrl .",
                            icon: Icon::Star,
                            destructive: false,
                            starts_section: false,
                            effect: ActionEffect::TogglePinClipboard(e.id),
                        });
                        actions.push(ContextAction {
                            title: "Save as Snippet".into(),
                            shortcut: "Ctrl S",
                            icon: Icon::Sliders,
                            destructive: false,
                            starts_section: true,
                            effect: ActionEffect::SaveAsSnippet(cur_title.clone(), e.text.clone()),
                        });
                    }
                }

                // Destructive section (exact Raycast order & shortcuts)
                actions.push(ContextAction {
                    title: "Delete Entry".into(),
                    shortcut: "Ctrl D",
                    icon: Icon::Trash,
                    destructive: true,
                    starts_section: true,
                    effect: ActionEffect::DeleteClipboard(e.id),
                });
                actions.push(ContextAction {
                    title: "Delete Recent Entries...".into(),
                    shortcut: "Ctrl Shift D",
                    icon: Icon::Calendar,
                    destructive: true,
                    starts_section: false,
                    effect: ActionEffect::PromptDeleteRecentClipboard,
                });
                actions.push(ContextAction {
                    title: "Delete All Entries".into(),
                    shortcut: "Ctrl Alt D",
                    icon: Icon::Trash,
                    destructive: true,
                    starts_section: false,
                    effect: ActionEffect::PromptDeleteAllClipboard,
                });
            }
            PaletteItemKind::Quicklink(ql) => {
                actions.push(ContextAction {
                    title: "Copy Target".into(),
                    shortcut: "Ctrl Shift C",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyText(ql.target.clone()),
                });
            }
            PaletteItemKind::Snippet(sn) => {
                actions.push(ContextAction {
                    title: "Copy Snippet Content".into(),
                    shortcut: "Ctrl ↵",
                    icon: Icon::Copy,
                    destructive: false,
                    starts_section: false,
                    effect: ActionEffect::CopyText(sn.content.clone()),
                });
                if !sn.keyword.is_empty() {
                    actions.push(ContextAction {
                        title: "Copy Keyword".into(),
                        shortcut: "",
                        icon: Icon::Copy,
                        destructive: false,
                        starts_section: false,
                        effect: ActionEffect::CopyText(sn.keyword.clone()),
                    });
                }
            }
            PaletteItemKind::Command(_) => {}
            PaletteItemKind::WindowMgmt(_)
            | PaletteItemKind::CustomWindowCommand(_)
            | PaletteItemKind::WindowLayout(_) => {
                actions.push(ContextAction {
                    title: "Configure Window Management".into(),
                    shortcut: "Ctrl Alt ,",
                    icon: Icon::Sliders,
                    destructive: false,
                    starts_section: true,
                    effect: ActionEffect::OpenSettingsTab(SettingsTab::WindowManagement),
                });
            }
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
        if self.mode == PaletteMode::EmojiPicker {
            if let Some(item_idx) = self.emoji_state.selected_item_idx() {
                if self.settings.emoji_primary_action == EmojiPrimaryAction::CopyToClipboard {
                    self.execute_action(
                        ActionEffect::CopyEmoji {
                            item_idx,
                            tone_override: None,
                        },
                        ctx,
                    );
                } else {
                    self.execute_action(
                        ActionEffect::PasteEmoji {
                            item_idx,
                            keep_open: false,
                            tone_override: None,
                        },
                        ctx,
                    );
                }
            }
            return;
        }
        let Some(item) = self.items.get(self.selected).cloned() else {
            return;
        };
        match item.kind {
            PaletteItemKind::Calculator(c) => {
                if c.is_actionable() {
                    let text = c.copy_text().to_string();
                    let disp = c.display_text().to_string();
                    ctx.copy_text(&text);
                    self.calc_history.record(&c);
                    self.last_query_key.push('!');
                    self.show_toast(format!("Copied {disp}"), Icon::Check, ctx.time);
                }
            }
            PaletteItemKind::CalcHistory(entry) => {
                ctx.copy_text(&entry.copy_text);
                self.show_toast(format!("Copied {}", entry.result), Icon::Check, ctx.time);
            }
            PaletteItemKind::App(app) => {
                self.frecency.record(&app.icon_key);
                self.last_query_key.push('!');
                crate::platform::os::open_path_or_app(&app.launch_target);
                self.hide(ctx);
            }
            PaletteItemKind::File(hit) => {
                atlas_indexer::record_open(&hit.path);
                crate::platform::os::open_path_or_app(&hit.path);
                self.hide(ctx);
            }
            PaletteItemKind::Clipboard(entry) => {
                let is_text_like = !matches!(
                    entry.kind,
                    ClipboardKind::Image { .. } | ClipboardKind::Files { .. }
                );
                match self.settings.clipboard_default_action {
                    ClipboardDefaultAction::Copy => {
                        self.execute_action(ActionEffect::CopyClipboard(entry), ctx);
                    }
                    ClipboardDefaultAction::PastePlainText if is_text_like => {
                        if self.settings.clipboard_update_history_after_action {
                            self.clipboard.touch_copied(entry.id);
                        }
                        self.execute_action(ActionEffect::PasteClipboardPlainText(entry.text), ctx);
                    }
                    _ => {
                        if self.settings.clipboard_prefer_plain_text && is_text_like {
                            if self.settings.clipboard_update_history_after_action {
                                self.clipboard.touch_copied(entry.id);
                            }
                            self.execute_action(ActionEffect::PasteClipboardPlainText(entry.text), ctx);
                        } else {
                            self.execute_action(ActionEffect::PasteClipboard(entry), ctx);
                        }
                    }
                }
            }
            PaletteItemKind::Quicklink(ql) => {
                crate::platform::os::open_path_or_app(&ql.target);
                self.hide(ctx);
            }
            PaletteItemKind::Snippet(sn) => {
                ctx.copy_text(&sn.content);
                self.hide(ctx);
                crate::platform::os::paste_into_previous_window();
            }
            PaletteItemKind::WindowMgmt(wm_cmd) => {
                self.frecency.record(&wm_cmd.item_key());
                self.run_window_command(wm_cmd, true, ctx);
            }
            PaletteItemKind::CustomWindowCommand(custom) => {
                self.frecency.record(&custom.item_key());
                let cfg = self.settings.wm_config();
                match crate::platform::os::execute_custom_window_command(&custom, &cfg, true) {
                    Ok(Some(msg)) => {
                        self.hide(ctx);
                        self.show_toast(msg, Icon::Check, ctx.time);
                    }
                    Ok(None) => self.hide(ctx),
                    Err(err) => {
                        self.show_wm_error_toast(
                            err.message(),
                            Some("wm_icon:custom".into()),
                            ctx.time,
                        );
                    }
                }
            }
            PaletteItemKind::WindowLayout(layout) => {
                self.frecency.record(&layout.item_key());
                let cfg = self.settings.wm_config();
                match crate::platform::os::execute_window_layout(&layout, &cfg) {
                    Ok(msg) => {
                        self.hide(ctx);
                        self.show_toast(msg, Icon::Check, ctx.time);
                    }
                    Err(err) => {
                        self.show_wm_error_toast(
                            err.message(),
                            Some("wm_icon:layout".into()),
                            ctx.time,
                        );
                    }
                }
            }
            PaletteItemKind::Command(cmd) => {
                self.frecency.record(&format!("cmd:{:?}", cmd.id));
                match cmd.id {
                    BuiltinCommandId::ClipboardHistory => {
                        self.switch_mode(PaletteMode::ClipboardHistory, ctx)
                    }
                    BuiltinCommandId::CalculatorHistory => {
                        self.switch_mode(PaletteMode::CalculatorHistory, ctx)
                    }
                    BuiltinCommandId::PasteSequentially => {
                        if let Some((entry, pos, total)) = self.clipboard.paste_sequentially_next() {
                            let is_text_like = !matches!(
                                entry.kind,
                                ClipboardKind::Image { .. } | ClipboardKind::Files { .. }
                            );
                            if is_text_like && self.settings.clipboard_seq_add_newline {
                                ctx.copy_text(format!("{}\n", entry.text));
                            } else if !copy_entry_to_clipboard(&entry) {
                                ctx.copy_text(&entry.text);
                            }
                            self.hide(ctx);
                            crate::platform::os::paste_into_previous_window();
                            self.show_toast(
                                format!("Pasted item {pos} of {total}"),
                                Icon::Check,
                                ctx.time,
                            );
                        } else {
                            self.show_error_toast("Clipboard history is empty", ctx.time);
                        }
                    }
                    BuiltinCommandId::ResetPasteSequence => {
                        self.clipboard.reset_paste_sequence();
                        self.show_toast("Paste sequence reset", Icon::Check, ctx.time);
                    }
                    BuiltinCommandId::SearchEmoji => {
                        self.switch_mode(PaletteMode::EmojiPicker, ctx)
                    }
                    BuiltinCommandId::SearchFiles => self.switch_mode(PaletteMode::FileSearch, ctx),
                    BuiltinCommandId::AtlasSettings => self.switch_mode(PaletteMode::Settings, ctx),
                    BuiltinCommandId::SendFeedback => {
                        self.feedback_return_mode = self.mode;
                        self.feedback_state.prepare_open(None);
                        self.switch_mode(PaletteMode::SendFeedback, ctx);
                    }
                    BuiltinCommandId::ToggleCompactMode => self.toggle_compact_mode(ctx),
                    BuiltinCommandId::ToggleAppearance => self.toggle_appearance(ctx),
                    BuiltinCommandId::QuitAtlas => ctx.close_window(),
                    _ => {
                        if let Some(sys) = cmd.system_action {
                            crate::platform::os::run_system_action(sys);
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
        self.filter_search.clear();
        match effect {
            ActionEffect::RunPrimary => self.execute_primary(ctx),
            ActionEffect::CopyText(t) => {
                ctx.copy_text(&t);
                self.show_toast("Copied to Clipboard", Icon::Check, ctx.time);
            }
            ActionEffect::PutCalcInSearchBar(t) => {
                self.record_selected_calc();
                self.query = t;
                self.selected = 0;
                self.scroll_target = 0.0;
                self.caret_blink_anchor = ctx.time;
                self.last_query_key.push('!');
            }
            ActionEffect::PasteCalcAnswer(t) => {
                self.record_selected_calc();
                ctx.copy_text(&t);
                self.hide(ctx);
                crate::platform::os::paste_into_previous_window();
            }
            ActionEffect::RefreshCalcLive(tag) => match tag {
                CalcLiveTag::Currency => {
                    self.calc_rates.force_refresh_async();
                    self.show_toast("Refreshing exchange rates…", Icon::Check, ctx.time);
                }
                CalcLiveTag::Weather | CalcLiveTag::Stock => {
                    self.calc_live.clear_cache();
                    self.last_query_key.push('!');
                    self.show_toast("Refreshing live data…", Icon::Check, ctx.time);
                }
            },
            ActionEffect::DeleteCalcHistory(id) => {
                if self.calc_history.remove(id) {
                    self.last_query_key.push('!');
                    self.show_toast("Deleted calculation", Icon::Trash, ctx.time);
                }
            }
            ActionEffect::ClearCalcHistory => {
                self.calc_history.clear_all();
                self.last_query_key.push('!');
                self.show_toast("Cleared calculator history", Icon::Trash, ctx.time);
            }
            ActionEffect::CopyFile(p) => {
                let ok = crate::platform::os::copy_file_to_clipboard(&p);
                if ok {
                    self.show_toast("Copied File to Clipboard", Icon::Check, ctx.time);
                }
            }
            ActionEffect::RevealInExplorer(p) => {
                crate::platform::os::reveal_in_explorer(&p);
                self.hide(ctx);
            }
            ActionEffect::OpenInTerminal(p) => {
                crate::platform::os::open_in_terminal(&p);
                self.hide(ctx);
            }
            ActionEffect::QuickLook | ActionEffect::TogglePreviewFullscreen => {
                self.preview_fullscreen = !self.preview_fullscreen;
            }
            ActionEffect::OpenWith(p) => {
                crate::platform::os::open_with_dialog(&p);
                self.hide(ctx);
            }
            ActionEffect::ShowProperties(p) => {
                crate::platform::os::show_file_properties(&p);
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
                        alias: String::new(),
                    });
                    self.save_settings();
                }
                self.show_toast(format!("Saved Quicklink: {name}"), Icon::Star, ctx.time);
            }
            ActionEffect::DuplicateFile(p) => {
                let dup = crate::platform::os::duplicate_file(&p);
                if dup.is_some() {
                    self.last_query_key.push('!');
                    self.show_toast("Duplicated File", Icon::Check, ctx.time);
                }
            }
            ActionEffect::MoveToTrash(p) => {
                self.stop_media(ctx);
                let ok = crate::platform::os::move_to_recycle_bin(&p);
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
            ActionEffect::SelectClipboardFilter(f) => {
                self.clip_filter = f;
                self.selected = 0;
                self.scroll_target = 0.0;
                self.last_query_key.push('!');
            }
            ActionEffect::SelectEmojiFilter(cat) => {
                self.emoji_state.filter = cat;
                self.emoji_state.selected_sec = 0;
                self.emoji_state.selected_idx = 0;
                self.emoji_state.scroll_target = 0.0;
                self.emoji_state.dirty = true;
            }
            ActionEffect::PasteEmoji {
                item_idx,
                keep_open,
                tone_override,
            } => {
                let tone = tone_override.unwrap_or_else(|| SkinTone::from_u8(self.settings.emoji_skin_tone));
                if let Some(item) = self.emoji_store.get(item_idx).cloned() {
                    let glyph = item.glyph_with_tone(tone);
                    ctx.copy_text(&glyph);
                    self.emoji_store.record_use(item_idx);
                    if self.settings.emoji_save_smart_keywords
                        && self.emoji_state.smart_results_ready
                        && !self.query.trim().is_empty()
                    {
                        self.emoji_store.append_custom_keyword(item_idx, &self.query);
                    }
                    self.emoji_state.dirty = true;
                    if !keep_open {
                        self.hide(ctx);
                    }
                    crate::platform::os::paste_into_previous_window();
                    if keep_open {
                        self.show_toast(format!("Pasted {glyph}"), Icon::Check, ctx.time);
                    }
                }
            }
            ActionEffect::CopyEmoji {
                item_idx,
                tone_override,
            } => {
                let tone = tone_override.unwrap_or_else(|| SkinTone::from_u8(self.settings.emoji_skin_tone));
                if let Some(item) = self.emoji_store.get(item_idx).cloned() {
                    let glyph = item.glyph_with_tone(tone);
                    ctx.copy_text(&glyph);
                    self.emoji_store.record_use(item_idx);
                    if self.settings.emoji_save_smart_keywords
                        && self.emoji_state.smart_results_ready
                        && !self.query.trim().is_empty()
                    {
                        self.emoji_store.append_custom_keyword(item_idx, &self.query);
                    }
                    self.emoji_state.dirty = true;
                    self.show_toast(format!("Copied {glyph} to Clipboard"), Icon::Check, ctx.time);
                }
            }
            ActionEffect::SearchEmojiSmart => {
                if self.query.trim().is_empty() {
                    self.show_toast("Type a description to run Smart Search", Icon::Search, ctx.time);
                } else {
                    self.emoji_state.trigger_smart_search(&self.query, &self.emoji_store);
                }
            }
            ActionEffect::CopyEmojiUnicode(item_idx) => {
                if let Some(item) = self.emoji_store.get(item_idx) {
                    let hex = item.unicode_hex.clone();
                    ctx.copy_text(&hex);
                    self.show_toast(format!("Copied {hex}"), Icon::Check, ctx.time);
                }
            }
            ActionEffect::CopyEmojiName(item_idx) => {
                if let Some(item) = self.emoji_store.get(item_idx) {
                    let name = item.name.clone();
                    ctx.copy_text(&name);
                    self.show_toast(format!("Copied \"{name}\""), Icon::Check, ctx.time);
                }
            }
            ActionEffect::OpenEmojiSkinTone => {
                let tone = SkinTone::from_u8(self.settings.emoji_skin_tone);
                if !self.emoji_state.open_skin_tone_picker(&self.emoji_store, tone) {
                    self.show_toast("No skin tones for this item", Icon::Info, ctx.time);
                }
            }
            ActionEffect::TogglePinEmoji(item_idx) => {
                let pinned = self.emoji_store.toggle_pin(item_idx);
                self.emoji_state.dirty = true;
                self.show_toast(
                    if pinned { "Pinned emoji" } else { "Unpinned emoji" },
                    Icon::Star,
                    ctx.time,
                );
            }
            ActionEffect::ResetEmojiRanking(item_idx) => {
                self.emoji_store.reset_ranking(item_idx);
                self.emoji_state.dirty = true;
                self.show_toast("Reset emoji ranking", Icon::Check, ctx.time);
            }
            ActionEffect::EditEmojiKeywords => {
                self.emoji_state.open_keywords_editor(&self.emoji_store);
            }
            ActionEffect::RefreshLinkPreview(id) => {
                self.clipboard.request_og_refresh(id);
                self.show_toast("Refreshing Link Preview", Icon::Link, ctx.time);
            }
            ActionEffect::OpenUrl(url) => {
                crate::platform::os::open_path_or_app(&url);
                self.hide(ctx);
            }
            ActionEffect::PasteClipboard(entry) => {
                if !copy_entry_to_clipboard(&entry) {
                    ctx.copy_text(&entry.text);
                }
                if self.settings.clipboard_update_history_after_action {
                    self.clipboard.touch_copied(entry.id);
                    self.last_query_key.push('!');
                }
                self.hide(ctx);
                crate::platform::os::paste_into_previous_window();
            }
            ActionEffect::CopyClipboard(entry) => {
                if !copy_entry_to_clipboard(&entry) {
                    ctx.copy_text(&entry.text);
                }
                if self.settings.clipboard_update_history_after_action {
                    self.clipboard.touch_copied(entry.id);
                    self.last_query_key.push('!');
                }
                self.show_toast("Copied to Clipboard", Icon::Check, ctx.time);
            }
            ActionEffect::PasteClipboardKeepOpen(entry) => {
                if !copy_entry_to_clipboard(&entry) {
                    ctx.copy_text(&entry.text);
                }
                if self.settings.clipboard_update_history_after_action {
                    self.clipboard.touch_copied(entry.id);
                    self.last_query_key.push('!');
                }
                crate::platform::os::paste_into_previous_window();
                self.show_toast("Pasted to active app", Icon::Check, ctx.time);
            }
            ActionEffect::PasteClipboardPlainText(text) => {
                let plain = text.replace("\r\n", "\n").trim().to_string();
                ctx.copy_text(&plain);
                self.hide(ctx);
                crate::platform::os::paste_into_previous_window();
            }
            ActionEffect::RenameClipboard(id, current) => {
                self.modal = Some(ClipboardModal::Rename {
                    entry_id: id,
                    draft: current,
                });
                self.caret_blink_anchor = ctx.time;
            }
            ActionEffect::EditClipboard(id, current) => {
                self.modal = Some(ClipboardModal::EditText {
                    entry_id: id,
                    draft: current,
                });
                self.caret_blink_anchor = ctx.time;
            }
            ActionEffect::SaveAsSnippet(name, content) => {
                let title = truncate_chars(&name, 48);
                if !self.settings.snippets.iter().any(|s| s.content == content) {
                    self.settings.snippets.push(SnippetEntry {
                        name: title.clone(),
                        content,
                        keyword: String::new(),
                    });
                    self.save_settings();
                }
                self.show_toast("Saved as Snippet", Icon::Check, ctx.time);
            }
            ActionEffect::SaveImageAsFile(src, default_name) => {
                crate::platform::os::save_file_as_dialog(src, default_name);
                self.show_toast("Opened Save Dialog", Icon::Download, ctx.time);
            }
            ActionEffect::OcrImageToClipboard(img_path, cached_ocr) => {
                let extracted = cached_ocr.or_else(|| crate::platform::os::ocr_image_file(&img_path));
                if let Some(text) = extracted {
                    ctx.copy_text(&text);
                    self.show_toast("Copied text from image", Icon::Check, ctx.time);
                } else {
                    self.show_error_toast("No text recognized in image", ctx.time);
                }
            }
            ActionEffect::PromptDeleteRecentClipboard => {
                self.modal = Some(ClipboardModal::DeleteRecent { selected: 0 });
            }
            ActionEffect::PromptDeleteAllClipboard => {
                self.modal = Some(ClipboardModal::ConfirmDeleteAll);
            }
            ActionEffect::OpenFeedback => {
                self.feedback_return_mode = self.mode;
                let default_feat = match self.mode {
                    PaletteMode::ClipboardHistory => Some("Clipboard History"),
                    PaletteMode::CalculatorHistory => Some("Calculator"),
                    PaletteMode::FileSearch => Some("File Search"),
                    PaletteMode::EmojiPicker => Some("Emoji & Symbols"),
                    _ => None,
                };
                self.feedback_state.prepare_open(default_feat);
                self.switch_mode(PaletteMode::SendFeedback, ctx);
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
                if let Some(pinned) = self.clipboard.toggle_pin(id) {
                    self.last_query_key.push('!');
                    self.show_toast(
                        if pinned { "Pinned entry" } else { "Unpinned entry" },
                        Icon::Star,
                        ctx.time,
                    );
                }
            }
            ActionEffect::DeleteClipboard(id) => {
                if self.clipboard.delete(id) {
                    self.last_query_key.push('!');
                    self.show_toast("Deleted entry", Icon::Trash, ctx.time);
                }
            }
            ActionEffect::ClearUnpinnedClipboard => {
                let n = self.clipboard.clear_unpinned();
                self.last_query_key.push('!');
                self.show_toast(
                    if n == 1 {
                        "Deleted 1 entry".to_string()
                    } else {
                        format!("Deleted {n} entries")
                    },
                    Icon::Trash,
                    ctx.time,
                );
            }
            ActionEffect::OpenMode(mode) => self.switch_mode(mode, ctx),
            ActionEffect::OpenSettingsTab(tab) => self.open_settings_tab(tab, ctx),
            ActionEffect::ToggleCompactMode => self.toggle_compact_mode(ctx),
            ActionEffect::ToggleTheme => self.toggle_appearance(ctx),
            ActionEffect::ToggleThemeStyle => {
                self.settings.theme_style = match self.settings.theme_style {
                    ThemeStyle::Glass => ThemeStyle::Opaque,
                    ThemeStyle::Opaque => ThemeStyle::Glass,
                };
                self.save_settings();
                self.pending_chrome_sync = true;
                let label = match self.settings.theme_style {
                    ThemeStyle::Glass => "Liquid Glass",
                    ThemeStyle::Opaque => "Opaque",
                };
                self.show_toast(format!("Theme: {label}"), Icon::Layers, ctx.time);
            }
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
            ActionEffect::Quit => {
                self.clipboard.flush_save();
                ctx.close_window();
            }
        }
    }

    fn hide(&mut self, ctx: &mut Context) {
        self.clipboard.flush_save();
        if self.mode == PaletteMode::SendFeedback {
            self.feedback_state.save_draft(&self.data_dir);
        }
        self.settings_ui.close_hotkey_recorder();
        self.stop_media(ctx);
        self.visible = false;
        self.hidden_at = Some(Instant::now());
        self.action_search.clear();
        self.modal = None;
        Self::close_all_popups(ctx);
        ctx.hide_window();
    }

    fn show(&mut self, ctx: &mut Context) {
        crate::platform::os::capture_foreground_window();
        self.visible = true;
        ctx.set_popup(Id::new(MENU_POPUP_KEY), false);
        ctx.set_popup(Id::new(ACTIONS_POPUP_KEY), false);
        if let Some(secs) = self.settings.pop_to_root_secs
            && let Some(t) = self.hidden_at
            && t.elapsed().as_secs() >= secs
            && self.mode != PaletteMode::SendFeedback
        {
            self.mode = PaletteMode::Root;
            self.query.clear();
            self.selected = 0;
            self.scroll_offset = 0.0;
            self.scroll_target = 0.0;
            self.last_query_key.push('!');
            self.sync_window_height(ctx);
        }
        if self.settings.compact_mode && self.mode == PaletteMode::Root {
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
        let ext_menu_id = Id::new(EXT_MENU_POPUP_KEY);
        let actions_id = Id::new(ACTIONS_POPUP_KEY);
        let filter_id = Id::new(FILTER_POPUP_KEY);
        let clip_filter_id = Id::new(CLIP_FILTER_POPUP_KEY);
        let emoji_filter_id = Id::new(EMOJI_FILTER_POPUP_KEY);

        if mods.command && ctx.input.take_key(Key::Char('q')) {
            ctx.close_window();
            return;
        }

        // Inline Liquid Glass Modal keyboard handling (Rename / Edit / Delete Recent / Confirm Delete All)
        if let Some(modal) = self.modal.clone() {
            if ctx.input.take_key(Key::Escape) {
                self.modal = None;
                return;
            }
            match modal {
                ClipboardModal::Rename { entry_id, mut draft } => {
                    if ctx.input.take_key(Key::Enter) {
                        self.clipboard.rename_entry(entry_id, draft);
                        self.last_query_key.push('!');
                        self.modal = None;
                        self.show_toast("Renamed entry", Icon::Check, ctx.time);
                        return;
                    }
                    if ctx.input.take_key(Key::Backspace) {
                        if mods.command {
                            draft.clear();
                        } else {
                            draft.pop();
                        }
                        self.caret_blink_anchor = ctx.time;
                    }
                    if !ctx.input.text.is_empty() {
                        let typed = std::mem::take(&mut ctx.input.text);
                        let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
                        if !clean.is_empty() {
                            draft.push_str(&clean);
                            self.caret_blink_anchor = ctx.time;
                        }
                    }
                    self.modal = Some(ClipboardModal::Rename { entry_id, draft });
                }
                ClipboardModal::EditText { entry_id, mut draft } => {
                    if ctx.input.take_key(Key::Enter) {
                        if !draft.trim().is_empty() {
                            self.clipboard.edit_text(entry_id, draft);
                            self.last_query_key.push('!');
                            self.show_toast("Updated entry", Icon::Check, ctx.time);
                        }
                        self.modal = None;
                        return;
                    }
                    if ctx.input.take_key(Key::Backspace) {
                        if mods.command {
                            draft.clear();
                        } else {
                            draft.pop();
                        }
                        self.caret_blink_anchor = ctx.time;
                    }
                    if !ctx.input.text.is_empty() {
                        let typed = std::mem::take(&mut ctx.input.text);
                        let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
                        if !clean.is_empty() {
                            draft.push_str(&clean);
                            self.caret_blink_anchor = ctx.time;
                        }
                    }
                    self.modal = Some(ClipboardModal::EditText { entry_id, draft });
                }
                ClipboardModal::DeleteRecent { mut selected } => {
                    const OPTIONS: [u64; 3] = [15 * 60, 60 * 60, 24 * 60 * 60];
                    if ctx.input.take_key(Key::Down) {
                        selected = (selected + 1) % OPTIONS.len();
                    } else if ctx.input.take_key(Key::Up) {
                        selected = if selected == 0 { OPTIONS.len() - 1 } else { selected - 1 };
                    } else if ctx.input.take_key(Key::Enter) {
                        let secs = OPTIONS[selected.min(OPTIONS.len() - 1)];
                        let n = self.clipboard.delete_recent_secs(secs);
                        self.last_query_key.push('!');
                        self.modal = None;
                        self.show_toast(
                            if n == 1 {
                                "Deleted 1 entry".to_string()
                            } else {
                                format!("Deleted {n} entries")
                            },
                            Icon::Trash,
                            ctx.time,
                        );
                        return;
                    }
                    self.modal = Some(ClipboardModal::DeleteRecent { selected });
                }
                ClipboardModal::ConfirmDeleteAll => {
                    if ctx.input.take_key(Key::Enter) {
                        self.modal = None;
                        self.execute_action(ActionEffect::ClearUnpinnedClipboard, ctx);
                        return;
                    }
                }
            }
            return;
        }

        // Send Feedback view handles its own keyboard inputs
        if self.mode == PaletteMode::SendFeedback {
            match handle_feedback_keyboard(ctx, &mut self.feedback_state, &mut self.caret_blink_anchor) {
                FeedbackOutcome::Cancel => {
                    self.feedback_state.save_draft(&self.data_dir);
                    let back = self.feedback_return_mode;
                    self.switch_mode(back, ctx);
                }
                FeedbackOutcome::Minimize => {
                    self.feedback_state.save_draft(&self.data_dir);
                    self.hide(ctx);
                }
                FeedbackOutcome::Submit(url) => {
                    crate::platform::os::open_path_or_app(&url);
                    self.feedback_state.clear_draft(&self.data_dir);
                    let back = self.feedback_return_mode;
                    self.switch_mode(back, ctx);
                    self.show_toast("Opened GitHub Issue", Icon::Check, ctx.time);
                }
                FeedbackOutcome::None => {}
            }
            return;
        }

        // Emoji Picker inline sub-views (`Edit Custom Keywords` / `Skin Tone Picker`)
        if self.mode == PaletteMode::EmojiPicker && self.emoji_state.is_subview_open() {
            match handle_emoji_subview_keyboard(
                ctx,
                &mut self.emoji_state,
                &mut self.caret_blink_anchor,
            ) {
                EmojiSubViewOutcome::SavedKeywords { item_idx, csv } => {
                    self.emoji_store.set_custom_keywords(item_idx, &csv);
                    self.emoji_state.dirty = true;
                    self.show_toast("Updated custom keywords", Icon::Check, ctx.time);
                }
                EmojiSubViewOutcome::PickedSkinTone { item_idx, tone } => {
                    self.execute_action(
                        ActionEffect::PasteEmoji {
                            item_idx,
                            keep_open: false,
                            tone_override: Some(tone),
                        },
                        ctx,
                    );
                }
                EmojiSubViewOutcome::Closed | EmojiSubViewOutcome::None => {}
            }
            return;
        }

        // Ctrl+, opens/closes Settings; Ctrl+Alt+, or Ctrl+Shift+, jumps straight to the active extension's Settings tab
        if mods.command
            && !(self.mode == PaletteMode::Settings && self.settings_ui.is_recording_hotkey())
            && ctx.input.take_key(Key::Char(','))
        {
            if self.mode == PaletteMode::Settings {
                self.switch_mode(PaletteMode::Root, ctx);
            } else if mods.alt || mods.shift {
                let tab = match self.mode {
                    PaletteMode::ClipboardHistory => SettingsTab::Clipboard,
                    PaletteMode::CalculatorHistory => SettingsTab::Calculator,
                    PaletteMode::FileSearch => SettingsTab::FileSearch,
                    PaletteMode::EmojiPicker => SettingsTab::Emoji,
                    PaletteMode::Root => match self.items.get(self.selected).map(|i| &i.kind) {
                        Some(
                            PaletteItemKind::WindowMgmt(_)
                            | PaletteItemKind::CustomWindowCommand(_)
                            | PaletteItemKind::WindowLayout(_),
                        ) => SettingsTab::WindowManagement,
                        Some(PaletteItemKind::Calculator(_) | PaletteItemKind::CalcHistory(_)) => {
                            SettingsTab::Calculator
                        }
                        _ => SettingsTab::General,
                    },
                    _ => SettingsTab::General,
                };
                self.open_settings_tab(tab, ctx);
            } else {
                self.switch_mode(PaletteMode::Settings, ctx);
            }
            return;
        }

        // Settings view handles its own keyboard navigation, Ctrl+F search, ShortcutRecorder, and inline inputs
        if self.mode == PaletteMode::Settings {
            let apps_snap = Arc::clone(&self.apps.lock_ok());
            let act = handle_settings_keyboard(
                ctx,
                &mut self.settings_ui,
                &mut self.settings,
                &apps_snap,
                &self.commands,
                &mut self.caret_blink_anchor,
            );
            self.apply_settings_action(act, ctx);
            return;
        }

        // Ctrl+Shift+K opens the extension command menu; Ctrl+K morphs the Actions popup
        if mods.command && !self.is_compact_active() && ctx.input.take_key(Key::Char('k')) {
            if mods.shift
                && matches!(
                    self.mode,
                    PaletteMode::ClipboardHistory
                        | PaletteMode::CalculatorHistory
                        | PaletteMode::FileSearch
                        | PaletteMode::EmojiPicker
                )
            {
                let next = !ctx.popup_open(ext_menu_id);
                Self::close_all_popups(ctx);
                ctx.set_popup(ext_menu_id, next);
                self.filter_search.clear();
                self.popover_selected = 0;
            } else {
                let next = !ctx.popup_open(actions_id);
                Self::close_all_popups(ctx);
                ctx.set_popup(actions_id, next);
                self.popover_selected = 0;
                self.action_search.clear();
                self.action_scroll = 0.0;
            }
            return;
        }

        // Ctrl+P in File Search or Clipboard History opens the searchable All Types filter popup
        if mods.command && self.mode == PaletteMode::FileSearch && ctx.input.take_key(Key::Char('p'))
        {
            let next = !ctx.popup_open(filter_id);
            Self::close_all_popups(ctx);
            ctx.set_popup(filter_id, next);
            self.filter_search.clear();
            self.popover_selected = FileSearchFilter::ALL
                .iter()
                .position(|&f| f == self.file_filter)
                .unwrap_or(0);
            return;
        }
        if mods.command
            && self.mode == PaletteMode::ClipboardHistory
            && ctx.input.take_key(Key::Char('p'))
        {
            let next = !ctx.popup_open(clip_filter_id);
            Self::close_all_popups(ctx);
            ctx.set_popup(clip_filter_id, next);
            self.filter_search.clear();
            self.popover_selected = ClipboardFilter::ALL
                .iter()
                .position(|&f| f == self.clip_filter)
                .unwrap_or(0);
            return;
        }
        if mods.command
            && self.mode == PaletteMode::EmojiPicker
            && ctx.input.take_key(Key::Char('p'))
        {
            let next = !ctx.popup_open(emoji_filter_id);
            Self::close_all_popups(ctx);
            ctx.set_popup(emoji_filter_id, next);
            self.filter_search.clear();
            self.popover_selected = EmojiCategory::ALL
                .iter()
                .position(|&c| c == self.emoji_state.filter)
                .unwrap_or(0);
            return;
        }

        let media_overflow_id = Id::new(MEDIA_OVERFLOW_POPUP_KEY);
        if Self::any_popup_open(ctx) {
            let in_actions = ctx.popup_open(actions_id);
            let in_searchable_filter = ctx.popup_open(filter_id)
                || ctx.popup_open(clip_filter_id)
                || ctx.popup_open(emoji_filter_id)
                || ctx.popup_open(ext_menu_id);
            let actions = if ctx.popup_open(menu_id) {
                self.main_menu_actions()
            } else if ctx.popup_open(ext_menu_id) {
                self.ext_menu_actions()
            } else if ctx.popup_open(filter_id) {
                self.filter_menu_actions()
            } else if ctx.popup_open(clip_filter_id) {
                self.clip_filter_menu_actions()
            } else if ctx.popup_open(emoji_filter_id) {
                self.emoji_filter_menu_actions()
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
                } else if in_searchable_filter && !self.filter_search.is_empty() {
                    self.filter_search.clear();
                    self.popover_selected = 0;
                } else {
                    Self::close_all_popups(ctx);
                    self.action_search.clear();
                    self.filter_search.clear();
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
            // Live "Search for actions..." / "Search..." typing inside popups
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
            } else if in_searchable_filter {
                if ctx.input.take_key(Key::Backspace) {
                    self.filter_search.pop();
                    self.popover_selected = 0;
                }
                if !ctx.input.text.is_empty() {
                    let typed = std::mem::take(&mut ctx.input.text);
                    let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
                    if !clean.is_empty() {
                        self.filter_search.push_str(&clean);
                        self.popover_selected = 0;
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
            } else if self.settings.escape_closes_window {
                self.mode = PaletteMode::Root;
                self.hide(ctx);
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

        // Root Search: Ctrl+Down jumps straight to the Files section (exact Raycast tip!)
        if self.mode == PaletteMode::Root && mods.command {
            if ctx.input.take_key(Key::Down)
                && let Some(first_file) = self
                    .items
                    .iter()
                    .position(|i| matches!(i.kind, PaletteItemKind::File(_)))
            {
                self.selected = first_file;
                self.ensure_selected_visible(ctx.screen.height());
                return;
            }
            if ctx.input.take_key(Key::Up) && !self.items.is_empty() {
                self.selected = 0;
                self.ensure_selected_visible(ctx.screen.height());
                return;
            }
        }

        // Direct Calculator & Calculator History shortcuts
        if let Some(PaletteItem { kind, .. }) = self.items.get(self.selected).cloned() {
            match kind {
                PaletteItemKind::Calculator(calc) if calc.is_actionable() => {
                    if mods.command && mods.shift && ctx.input.take_key(Key::Enter) {
                        self.execute_action(
                            ActionEffect::PasteCalcAnswer(calc.copy_text().to_string()),
                            ctx,
                        );
                        return;
                    }
                    if mods.command && calc.can_chain && ctx.input.take_key(Key::Enter) {
                        self.execute_action(
                            ActionEffect::PutCalcInSearchBar(calc.copy_text().to_string()),
                            ctx,
                        );
                        return;
                    }
                }
                PaletteItemKind::CalcHistory(entry)
                    if self.mode == PaletteMode::CalculatorHistory =>
                {
                    if mods.command && mods.shift && ctx.input.take_key(Key::Enter) {
                        self.execute_action(ActionEffect::PasteCalcAnswer(entry.copy_text), ctx);
                        return;
                    }
                    if mods.command && ctx.input.take_key(Key::Enter) {
                        self.execute_action(
                            ActionEffect::PutCalcInSearchBar(entry.copy_text),
                            ctx,
                        );
                        return;
                    }
                    if mods.command && mods.alt && ctx.input.take_key(Key::Char('d')) {
                        self.execute_action(ActionEffect::ClearCalcHistory, ctx);
                        return;
                    }
                    if mods.command
                        && (ctx.input.take_key(Key::Char('d'))
                            || ctx.input.take_key(Key::Char('x')))
                    {
                        self.execute_action(ActionEffect::DeleteCalcHistory(entry.id), ctx);
                        return;
                    }
                }
                _ => {}
            }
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
            if mods.command && ctx.input.take_key(Key::Char('t')) {
                self.execute_action(ActionEffect::OpenInTerminal(hit.path), ctx);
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

        // Direct Clipboard History shortcuts (exact Raycast chords)
        if self.mode == PaletteMode::ClipboardHistory
            && let Some(PaletteItem {
                kind: PaletteItemKind::Clipboard(entry),
                ..
            }) = self.items.get(self.selected).cloned()
        {
            if mods.command && mods.shift && ctx.input.take_key(Key::Enter) {
                self.execute_action(ActionEffect::PasteClipboardKeepOpen(entry), ctx);
                return;
            }
            if mods.alt && mods.shift && ctx.input.take_key(Key::Enter)
                && !matches!(entry.kind, ClipboardKind::Image { .. } | ClipboardKind::Files { .. })
            {
                self.execute_action(ActionEffect::PasteClipboardPlainText(entry.text), ctx);
                return;
            }
            if mods.command && ctx.input.take_key(Key::Enter) {
                self.execute_action(ActionEffect::CopyClipboard(entry), ctx);
                return;
            }
            if mods.command && mods.shift && ctx.input.take_key(Key::Char('o')) {
                match &entry.kind {
                    ClipboardKind::Image { image_path, .. } => {
                        self.execute_action(ActionEffect::RevealInExplorer(image_path.clone()), ctx);
                        return;
                    }
                    ClipboardKind::Files { paths } if !paths.is_empty() => {
                        self.execute_action(ActionEffect::RevealInExplorer(paths[0].clone()), ctx);
                        return;
                    }
                    _ => {}
                }
            }
            if mods.command && ctx.input.take_key(Key::Char('o')) {
                match &entry.kind {
                    ClipboardKind::Link { url, .. } => {
                        self.execute_action(ActionEffect::OpenUrl(url.clone()), ctx);
                        return;
                    }
                    ClipboardKind::Email { address } => {
                        self.execute_action(ActionEffect::OpenUrl(format!("mailto:{address}")), ctx);
                        return;
                    }
                    ClipboardKind::Image { image_path, .. } => {
                        self.execute_action(ActionEffect::OpenWith(image_path.clone()), ctx);
                        return;
                    }
                    ClipboardKind::Files { paths } if !paths.is_empty() => {
                        self.execute_action(ActionEffect::OpenWith(paths[0].clone()), ctx);
                        return;
                    }
                    _ => {}
                }
            }
            if mods.command
                && ctx.input.take_key(Key::Char('y'))
                && matches!(
                    entry.kind,
                    ClipboardKind::Image { .. }
                        | ClipboardKind::Files { .. }
                        | ClipboardKind::Link { og_image_path: Some(_), .. }
                )
            {
                self.execute_action(ActionEffect::QuickLook, ctx);
                return;
            }
            if mods.command && mods.shift && ctx.input.take_key(Key::Char('e')) {
                let cur = entry
                    .custom_title
                    .clone()
                    .unwrap_or_else(|| entry.preview.clone());
                self.execute_action(ActionEffect::RenameClipboard(entry.id, cur), ctx);
                return;
            }
            if mods.command
                && ctx.input.take_key(Key::Char('e'))
                && !matches!(entry.kind, ClipboardKind::Image { .. } | ClipboardKind::Files { .. })
            {
                self.execute_action(ActionEffect::EditClipboard(entry.id, entry.text), ctx);
                return;
            }
            if mods.command && ctx.input.take_key(Key::Char('.')) {
                self.execute_action(ActionEffect::TogglePinClipboard(entry.id), ctx);
                return;
            }
            if mods.command
                && mods.alt
                && mods.shift
                && ctx.input.take_key(Key::Char('s'))
                && let ClipboardKind::Image { image_path, .. } = &entry.kind
            {
                let cur = entry
                    .custom_title
                    .clone()
                    .unwrap_or_else(|| entry.preview.clone());
                self.execute_action(
                    ActionEffect::SaveImageAsFile(
                        image_path.clone(),
                        format!("{}.png", sanitize_filename(&cur)),
                    ),
                    ctx,
                );
                return;
            }
            if mods.command && mods.shift && ctx.input.take_key(Key::Char('s')) {
                match &entry.kind {
                    ClipboardKind::Link { url, title, .. } => {
                        let nm = title.clone().unwrap_or_else(|| entry.preview.clone());
                        self.execute_action(ActionEffect::SaveQuicklink(nm, url.clone()), ctx);
                        return;
                    }
                    ClipboardKind::Files { paths } if !paths.is_empty() => {
                        self.execute_action(
                            ActionEffect::SaveQuicklink(entry.preview.clone(), paths[0].clone()),
                            ctx,
                        );
                        return;
                    }
                    _ => {}
                }
            }
            if mods.command
                && ctx.input.take_key(Key::Char('s'))
                && !matches!(entry.kind, ClipboardKind::Image { .. } | ClipboardKind::Files { .. })
            {
                self.execute_action(
                    ActionEffect::SaveAsSnippet(entry.preview.clone(), entry.text.clone()),
                    ctx,
                );
                return;
            }
            if mods.command
                && mods.alt
                && ctx.input.take_key(Key::Char('c'))
                && let ClipboardKind::Image { image_path, .. } = &entry.kind
            {
                self.execute_action(
                    ActionEffect::OcrImageToClipboard(image_path.clone(), entry.ocr_text.clone()),
                    ctx,
                );
                return;
            }
            if mods.command && mods.alt && ctx.input.take_key(Key::Char('d')) {
                self.execute_action(ActionEffect::PromptDeleteAllClipboard, ctx);
                return;
            }
            if mods.command && mods.shift && ctx.input.take_key(Key::Char('d')) {
                self.execute_action(ActionEffect::PromptDeleteRecentClipboard, ctx);
                return;
            }
            if mods.command
                && (ctx.input.take_key(Key::Char('d')) || ctx.input.take_key(Key::Char('x')))
            {
                self.execute_action(ActionEffect::DeleteClipboard(entry.id), ctx);
                return;
            }
        }

        // Emoji Picker: direct Raycast keyboard shortcuts & 2D grid navigation
        if self.mode == PaletteMode::EmojiPicker {
            if let Some(item_idx) = self.emoji_state.selected_item_idx() {
                if mods.command && mods.shift && ctx.input.take_key(Key::Enter) {
                    self.execute_action(
                        ActionEffect::PasteEmoji {
                            item_idx,
                            keep_open: true,
                            tone_override: None,
                        },
                        ctx,
                    );
                    return;
                }
                if mods.command && ctx.input.take_key(Key::Enter) {
                    self.execute_action(
                        ActionEffect::CopyEmoji {
                            item_idx,
                            tone_override: None,
                        },
                        ctx,
                    );
                    return;
                }
                if mods.command && mods.shift && ctx.input.take_key(Key::Char('u')) {
                    self.execute_action(ActionEffect::CopyEmojiUnicode(item_idx), ctx);
                    return;
                }
                if mods.command && mods.shift && ctx.input.take_key(Key::Char('n')) {
                    self.execute_action(ActionEffect::CopyEmojiName(item_idx), ctx);
                    return;
                }
                if mods.command && mods.shift && ctx.input.take_key(Key::Char('p')) {
                    self.execute_action(ActionEffect::TogglePinEmoji(item_idx), ctx);
                    return;
                }
                if mods.command && ctx.input.take_key(Key::Char('e')) {
                    self.execute_action(ActionEffect::EditEmojiKeywords, ctx);
                    return;
                }
                if mods.command && ctx.input.take_key(Key::Char('t')) {
                    self.execute_action(ActionEffect::OpenEmojiSkinTone, ctx);
                    return;
                }
            }
            if ctx.input.take_key(Key::Tab) {
                if !self.query.trim().is_empty() {
                    self.execute_action(ActionEffect::SearchEmojiSmart, ctx);
                } else {
                    self.switch_mode(PaletteMode::Root, ctx);
                }
                return;
            }
            let view_h = (ctx.screen.height() - HEADER_HEIGHT - BOTTOM_BAR_HEIGHT).max(100.0);
            for k in [
                Key::Left,
                Key::Right,
                Key::Up,
                Key::Down,
                Key::Home,
                Key::End,
                Key::PageUp,
                Key::PageDown,
            ] {
                if ctx.input.take_key(k) {
                    self.emoji_state.move_selection(k, view_h);
                    return;
                }
            }
        }

        // Tab in File Search: if browsing a folder path (or folder selected with non-empty query),
        // Tab dives into that folder just like Raycast! Otherwise Tab cycles launcher modes.
        if ctx.input.take_key(Key::Tab) {
            if self.mode == PaletteMode::FileSearch
                && !self.query.is_empty()
                && let Some(PaletteItem {
                    kind: PaletteItemKind::File(hit),
                    ..
                }) = self.items.get(self.selected)
                && hit.is_dir
            {
                let mut next_path = hit.path.clone();
                if !next_path.ends_with('\\') && !next_path.ends_with('/') {
                    next_path.push('\\');
                }
                self.query = next_path;
                self.query_cursor = self.query.len();
                self.selected = 0;
                self.scroll_target = 0.0;
                self.caret_blink_anchor = ctx.time;
                return;
            }
            let carried = self.query.clone();
            let next = match self.mode {
                PaletteMode::Root => PaletteMode::FileSearch,
                PaletteMode::FileSearch => PaletteMode::ClipboardHistory,
                PaletteMode::ClipboardHistory => PaletteMode::EmojiPicker,
                PaletteMode::EmojiPicker
                | PaletteMode::CalculatorHistory
                | PaletteMode::Settings
                | PaletteMode::SendFeedback => PaletteMode::Root,
            };
            self.switch_mode(next, ctx);
            self.query = carried;
            self.query_cursor = self.query.len();
            return;
        }

        if ctx.input.take_key(Key::Left) {
            self.move_query_cursor_left(mods.command);
            self.caret_blink_anchor = ctx.time;
        }
        if ctx.input.take_key(Key::Right) {
            self.move_query_cursor_right(mods.command);
            self.caret_blink_anchor = ctx.time;
        }
        if ctx.input.take_key(Key::Home) {
            self.query_cursor = 0;
            self.caret_blink_anchor = ctx.time;
        }
        if ctx.input.take_key(Key::End) {
            self.query_cursor = self.query.len();
            self.caret_blink_anchor = ctx.time;
        }
        if ctx.input.take_key(Key::Delete) {
            self.delete_query(mods.command);
            self.selected = 0;
            self.scroll_target = 0.0;
            if self.query.is_empty() && self.settings.compact_mode && self.mode == PaletteMode::Root {
                self.compact_collapsed = true;
                self.sync_window_height(ctx);
            }
            self.caret_blink_anchor = ctx.time;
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
            if mods.command && mods.shift {
                self.query.clear();
                self.query_cursor = 0;
                self.selected = 0;
                self.scroll_target = 0.0;
            } else if self.query.is_empty() && self.mode != PaletteMode::Root {
                self.switch_mode(PaletteMode::Root, ctx);
            } else {
                self.backspace_query(mods.command);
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
                self.insert_query_str(&clean);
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
                    let h = self.items.get(*idx).map(item_row_height).unwrap_or(ROW_HEIGHT);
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
        let style = TextStyle::new(11.5).weight(Weight::Medium);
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
        let search_style = TextStyle::new(18.5).weight(Weight::Medium);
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
                tokens.draw_glass_surface(&mut p, &g, gel.rect, tokens.capsule_corner());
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

    fn sync_settings_app_icons(&mut self, ctx: &mut Context, apps: &[AppEntry]) {
        let mut uploaded = 0usize;
        for app in apps {
            if self.gpu_icons.contains_key(&app.icon_key) {
                continue;
            }
            if let Some(px) = self.shell_icons.get_or_request_app(
                &app.icon_key,
                &app.launch_target,
                app.file_path.as_deref(),
            ) {
                let id = ctx.add_image(px.width, px.height, px.rgba);
                self.gpu_icons.insert(app.icon_key.clone(), id);
                uploaded += 1;
                if uploaded >= 16 {
                    ctx.request_repaint();
                    break;
                }
            }
        }
    }

    fn apply_settings_action(&mut self, act: SettingsAction, ctx: &mut Context) {
        match act {
            SettingsAction::None => {}
            SettingsAction::Close => self.switch_mode(PaletteMode::Root, ctx),
            SettingsAction::Changed {
                chrome_changed,
                hotkey_changed,
                launch_login_changed,
                clipboard_changed,
                indexer_changed,
                apps_changed,
            } => {
                self.save_settings();
                if chrome_changed {
                    self.pending_chrome_sync = true;
                }
                if hotkey_changed {
                    crate::platform::os::update_global_hotkey(&self.settings.hotkey);
                    crate::platform::os::update_command_hotkeys(&self.settings.hotkeys);
                }
                if launch_login_changed {
                    crate::platform::os::set_launch_at_login(self.settings.launch_at_login);
                }
                if clipboard_changed {
                    self.clipboard.set_enabled(self.settings.enabled_clipboard);
                    self.clipboard
                        .set_retention_days(self.settings.clipboard_retention_days);
                    self.clipboard
                        .set_ocr_enabled(self.settings.clipboard_ocr_enabled);
                    self.clipboard
                        .set_show_link_previews(self.settings.clipboard_show_link_previews);
                    self.clipboard
                        .set_sequence_timeout_secs(self.settings.clipboard_seq_timeout_secs);
                    self.clipboard
                        .set_excluded_apps(self.settings.clipboard_excluded_apps.clone());
                }
                if indexer_changed {
                    let roots: Vec<PathBuf> =
                        self.settings.file_search_scopes.iter().map(PathBuf::from).collect();
                    atlas_indexer::update_config(
                        roots,
                        self.settings.excluded_paths.clone(),
                        self.settings.file_use_ignore_files,
                    );
                }
                if apps_changed {
                    let apps_ref = self.apps.clone();
                    let extra_scopes = self.settings.app_search_scopes.clone();
                    let waker_slot = self.waker_slot.clone();
                    std::thread::spawn(move || {
                        let mut scanned = crate::services::apps::scan_installed_apps();
                        for extra in crate::services::apps::scan_extra_app_scopes(&extra_scopes) {
                            if !scanned
                                .iter()
                                .any(|a| a.launch_target.eq_ignore_ascii_case(&extra.launch_target))
                            {
                                scanned.push(extra);
                            }
                        }
                        *apps_ref.lock_ok() = Arc::from(scanned);
                        if let Some(w) = waker_slot.lock_ok().as_ref() {
                            w.wake();
                        }
                    });
                }
                self.emoji_state.cols = self.settings.emoji_columns.clamp(6, 10) as usize;
                self.emoji_state.smart_enabled = self.settings.emoji_smart_search;
                self.emoji_state.dirty = true;
                self.last_query_key.push('!');
            }
            SettingsAction::ResetFrecency => {
                self.frecency.clear();
                self.last_query_key.push('!');
                self.show_toast("Reset learned ranking", Icon::Check, ctx.time);
            }
            SettingsAction::ClearClipboardHistory => {
                let n = self.clipboard.clear_unpinned();
                self.last_query_key.push('!');
                self.show_toast(
                    if n == 1 {
                        "Cleared 1 unpinned entry".to_string()
                    } else {
                        format!("Cleared {n} unpinned entries")
                    },
                    Icon::Trash,
                    ctx.time,
                );
            }
            SettingsAction::ClearCalculatorHistory => {
                self.calc_history.clear_all();
                self.last_query_key.push('!');
                self.show_toast("Cleared calculator history", Icon::Trash, ctx.time);
            }
            SettingsAction::RefreshExchangeRates => {
                self.calc_rates.force_refresh_async();
                self.show_toast("Refreshing exchange rates…", Icon::Check, ctx.time);
            }
            SettingsAction::ResetEmojiUsage => {
                self.emoji_store.clear_all_usage();
                self.emoji_state.dirty = true;
                self.show_toast("Reset emoji frequency & pins", Icon::Check, ctx.time);
            }
            SettingsAction::RebuildFileIndex => {
                if atlas_indexer::trigger_rebuild() {
                    self.show_toast("Rebuilding file index…", Icon::Search, ctx.time);
                } else {
                    self.show_toast("File index rebuild already in progress", Icon::Info, ctx.time);
                }
            }
            SettingsAction::ReloadAllFromDisk => {
                self.settings = AtlasSettings::load(&self.data_dir);
                self.frecency = FrecencyStore::load(&self.data_dir);
                self.emoji_store.reload_from_disk(&self.data_dir);
                self.calc_history.reload();
                self.clipboard.set_enabled(self.settings.enabled_clipboard);
                self.clipboard
                    .set_retention_days(self.settings.clipboard_retention_days);
                self.clipboard
                    .set_ocr_enabled(self.settings.clipboard_ocr_enabled);
                self.clipboard
                    .set_show_link_previews(self.settings.clipboard_show_link_previews);
                self.clipboard
                    .set_sequence_timeout_secs(self.settings.clipboard_seq_timeout_secs);
                self.clipboard
                    .set_excluded_apps(self.settings.clipboard_excluded_apps.clone());
                crate::platform::os::update_global_hotkey(&self.settings.hotkey);
                crate::platform::os::update_command_hotkeys(&self.settings.hotkeys);
                crate::platform::os::set_launch_at_login(self.settings.launch_at_login);
                self.emoji_state.cols = self.settings.emoji_columns.clamp(6, 10) as usize;
                self.emoji_state.smart_enabled = self.settings.emoji_smart_search;
                self.emoji_state.dirty = true;
                self.pending_chrome_sync = true;
                self.last_query_key.push('!');
                self.show_toast("Reloaded settings from disk", Icon::Check, ctx.time);
            }
            SettingsAction::ResetDefaults => {
                self.settings = AtlasSettings::default();
                self.save_settings();
                self.clipboard.set_enabled(self.settings.enabled_clipboard);
                self.clipboard
                    .set_retention_days(self.settings.clipboard_retention_days);
                self.clipboard
                    .set_ocr_enabled(self.settings.clipboard_ocr_enabled);
                self.clipboard
                    .set_show_link_previews(self.settings.clipboard_show_link_previews);
                self.clipboard
                    .set_sequence_timeout_secs(self.settings.clipboard_seq_timeout_secs);
                self.clipboard
                    .set_excluded_apps(self.settings.clipboard_excluded_apps.clone());
                crate::platform::os::update_global_hotkey(&self.settings.hotkey);
                crate::platform::os::update_command_hotkeys(&self.settings.hotkeys);
                crate::platform::os::set_launch_at_login(self.settings.launch_at_login);
                self.emoji_state.cols = self.settings.emoji_columns.clamp(6, 10) as usize;
                self.emoji_state.smart_enabled = self.settings.emoji_smart_search;
                self.emoji_state.dirty = true;
                self.pending_chrome_sync = true;
                self.last_query_key.push('!');
                self.show_toast("Restored factory defaults", Icon::Check, ctx.time);
            }
            SettingsAction::OpenFeedback => {
                self.feedback_return_mode = PaletteMode::Settings;
                self.feedback_state.prepare_open(None);
                self.switch_mode(PaletteMode::SendFeedback, ctx);
            }
            SettingsAction::Toast(msg) => self.show_toast(msg, Icon::Check, ctx.time),
            SettingsAction::ErrorToast(msg) => self.show_error_toast(msg, ctx.time),
        }
    }

    fn run_window_command(
        &mut self,
        cmd: WindowCommandId,
        from_launcher: bool,
        ctx: &mut Context,
    ) {
        match cmd {
            WindowCommandId::CreateCommand => {
                self.open_settings_window_slug(Some("window-management:create-command"), ctx);
                return;
            }
            WindowCommandId::CreateLayout => {
                self.open_settings_window_slug(Some("window-management:create-layout"), ctx);
                return;
            }
            WindowCommandId::SaveCurrentLayout => {
                let name = format!("Layout {}", self.settings.wm_layouts.len() + 1);
                match crate::platform::os::capture_active_display_layout(name) {
                    Ok(layout) => {
                        let count = layout.entries.len();
                        let lname = layout.name.clone();
                        self.settings.wm_layouts.push(layout);
                        self.save_settings();
                        self.last_query_key.push('!');
                        self.show_toast(
                            format!("Saved \"{lname}\" ({count} windows)"),
                            Icon::Check,
                            ctx.time,
                        );
                    }
                    Err(err) => {
                        self.show_wm_error_toast(err.message(), Some(cmd.icon_key()), ctx.time);
                    }
                }
                return;
            }
            _ => {}
        }

        let cfg = self.settings.wm_config();
        match crate::platform::os::execute_window_command(cmd, &cfg, from_launcher) {
            Ok(Some(msg)) => {
                if from_launcher {
                    self.hide(ctx);
                }
                self.show_toast(msg, Icon::Check, ctx.time);
            }
            Ok(None) => {
                if from_launcher {
                    self.hide(ctx);
                }
            }
            Err(err) => {
                self.show_wm_error_toast(err.message(), Some(cmd.icon_key()), ctx.time);
            }
        }
    }

    /// Handles global launcher toggle OR direct per-command / per-app global hotkeys.
    fn handle_global_hotkey_trigger(&mut self, ctx: &mut Context) {
        if let Some(target) = crate::platform::os::take_pending_hotkey_target() {
            if let Some(slug) = target.strip_prefix("wm:") {
                if self.settings.enabled_window_mgmt
                    && let Some(wm_cmd) = WindowCommandId::from_slug(slug)
                {
                    self.run_window_command(wm_cmd, false, ctx);
                }
                return;
            }
            if let Some(cid) = target.strip_prefix("wm_custom:") {
                if self.settings.enabled_window_mgmt
                    && let Some(custom) = self
                        .settings
                        .wm_custom_commands
                        .iter()
                        .find(|c| c.id == cid)
                        .cloned()
                {
                    let cfg = self.settings.wm_config();
                    if let Err(err) =
                        crate::platform::os::execute_custom_window_command(&custom, &cfg, false)
                    {
                        self.show_wm_error_toast(
                            err.message(),
                            Some("wm_icon:custom".into()),
                            ctx.time,
                        );
                    }
                }
                return;
            }
            if let Some(lid) = target.strip_prefix("wm_layout:") {
                if self.settings.enabled_window_mgmt
                    && let Some(layout) = self
                        .settings
                        .wm_layouts
                        .iter()
                        .find(|l| l.id == lid)
                        .cloned()
                {
                    let cfg = self.settings.wm_config();
                    if let Err(err) = crate::platform::os::execute_window_layout(&layout, &cfg) {
                        self.show_wm_error_toast(
                            err.message(),
                            Some("wm_icon:layout".into()),
                            ctx.time,
                        );
                    }
                }
                return;
            }
            if let Some(cmd_name) = target.strip_prefix("cmd:") {
                match cmd_name {
                    "ClipboardHistory" => {
                        self.switch_mode(PaletteMode::ClipboardHistory, ctx);
                        self.show(ctx);
                    }
                    "CalculatorHistory" => {
                        self.switch_mode(PaletteMode::CalculatorHistory, ctx);
                        self.show(ctx);
                    }
                    "SearchFiles" => {
                        self.switch_mode(PaletteMode::FileSearch, ctx);
                        self.show(ctx);
                    }
                    "SearchEmoji" => {
                        self.switch_mode(PaletteMode::EmojiPicker, ctx);
                        self.show(ctx);
                    }
                    "AtlasSettings" => {
                        self.switch_mode(PaletteMode::Settings, ctx);
                        self.show(ctx);
                    }
                    "SendFeedback" => {
                        self.feedback_return_mode = PaletteMode::Root;
                        self.feedback_state.prepare_open(None);
                        self.switch_mode(PaletteMode::SendFeedback, ctx);
                        self.show(ctx);
                    }
                    "PasteSequentially" => {
                        if let Some((entry, _, _)) = self.clipboard.paste_sequentially_next() {
                            let is_text_like = !matches!(
                                entry.kind,
                                ClipboardKind::Image { .. } | ClipboardKind::Files { .. }
                            );
                            if is_text_like && self.settings.clipboard_seq_add_newline {
                                ctx.copy_text(format!("{}\n", entry.text));
                            } else if !copy_entry_to_clipboard(&entry) {
                                ctx.copy_text(&entry.text);
                            }
                            crate::platform::os::paste_into_previous_window();
                        }
                    }
                    "ResetPasteSequence" => {
                        self.clipboard.reset_paste_sequence();
                        self.show_toast("Paste sequence reset", Icon::Check, ctx.time);
                    }
                    "ToggleCompactMode" => self.toggle_compact_mode(ctx),
                    "ToggleAppearance" => self.toggle_appearance(ctx),
                    "LockScreen" => crate::platform::os::run_system_action(SystemActionKind::LockScreen),
                    "EmptyRecycleBin" => {
                        crate::platform::os::run_system_action(SystemActionKind::EmptyRecycleBin)
                    }
                    "WindowsSettings" => {
                        crate::platform::os::run_system_action(SystemActionKind::WindowsSettings)
                    }
                    _ => {}
                }
                return;
            }
            let maybe_app = self
                .apps
                .lock()
                .unwrap()
                .iter()
                .find(|a| a.icon_key == target)
                .cloned();
            if let Some(app) = maybe_app {
                let toggle = self.settings.app_hotkey_action == AppHotkeyAction::ToggleVisibility;
                crate::platform::os::open_or_toggle_app(
                    &app.launch_target,
                    app.file_path.as_deref(),
                    toggle,
                );
                return;
            }
        }
        if self.visible {
            self.hide(ctx);
        } else {
            self.show(ctx);
        }
    }
    /// Shared File / Media / Code / Video / Audio preview stage used by both File Search
    /// and Clipboard History (for copied files). Returns `(overflow_anchor, overflow_narrow)`.
    fn render_file_preview_stage(
        &mut self,
        ctx: &mut Context,
        content_layer: usize,
        stage_rect: Rect,
        meta: &FilePreviewData,
        tokens: PaletteTokens,
    ) -> (Rect, bool) {
        let mut media_overflow_anchor = Rect::default();
        let mut media_overflow_narrow = false;

        if meta.is_dir {
            if self.media_player.is_some() {
                self.stop_media(ctx);
            }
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
                    && let Some((seq, fw, fh, rgba)) = player.take_new_frame(self.live_video_seq)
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
                let playing = self.media_player.as_ref().map(|p| p.is_playing()).unwrap_or(false);
                let now_t = ctx.time as f32;
                {
                    let mut p = ctx.painter(content_layer, stage_rect);
                    p.fill(stage_rect, tokens.card_corner(), tokens.card_fill());
                    p.stroke(stage_rect, tokens.card_corner(), 1.0, tokens.card_stroke());
                    let center = vec2(stage_rect.center().x, stage_rect.center().y - 18.0);
                    p.icon(center, 34.0, Icon::Music, tokens.text_secondary());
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
                let (img_id, iw, ih) = if mkind == MediaKind::Video
                    && let Some((vid, vw, vh)) = self.live_video_frame
                {
                    (vid, vw, vh)
                } else {
                    let frame_idx = if self.gpu_media_frames.len() > 1 && !self.gif_paused {
                        let total_ms: u64 = self
                            .gpu_media_frames
                            .iter()
                            .map(|(_, _, _, d)| d.as_millis().max(25) as u64)
                            .sum();
                        let elapsed_ms =
                            (((ctx.time - self.gif_start_time).max(0.0) * 1000.0) as u64)
                                % total_ms.max(1);
                        let mut acc = 0u64;
                        let mut picked = 0usize;
                        for (i, (_, _, _, d)) in self.gpu_media_frames.iter().enumerate() {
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
                    if !self.gpu_media_transparent && mkind != MediaKind::Svg {
                        p.stroke(fitted, corner, 1.0, tokens.card_stroke());
                    }
                }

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
            if self.media_player.is_some() {
                self.stop_media(ctx);
            }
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
            if self.media_player.is_some() {
                self.stop_media(ctx);
            }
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

        (media_overflow_anchor, media_overflow_narrow)
    }

    /// Ensures a static image path (copied bitmap or OpenGraph card) is loaded into `gpu_media_frames`.
    fn ensure_static_stage_image(&mut self, ctx: &mut Context, path: &str) {
        if self.media_player.is_some() {
            self.stop_media(ctx);
        }
        if self.gpu_media_path.as_deref() != Some(path) {
            for (old_id, _, _, _) in self.gpu_media_frames.drain(..) {
                ctx.remove_image(old_id);
            }
            self.gpu_media_path = Some(path.to_string());
            self.gpu_media_is_video = false;
            self.gpu_media_transparent = false;
        }
        if self.gpu_media_frames.is_empty()
            && let Some(PreviewMedia::Static(f)) = self.media_cache.get_or_request(path, MediaKind::Image)
        {
            self.gpu_media_transparent = f.has_transparency;
            let id = ctx.add_image(f.width, f.height, f.rgba);
            self.gpu_media_frames.push((id, f.width, f.height, Duration::ZERO));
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
        let (ew, eh, ergba_d) = nucleo_icons::render_empty_results_illustration(true);
        self.empty_results_dark_img = Some(ctx.add_image(ew, eh, ergba_d));
        let (ew2, eh2, ergba_l) = nucleo_icons::render_empty_results_illustration(false);
        self.empty_results_light_img = Some(ctx.add_image(ew2, eh2, ergba_l));
        let (bw, bh, brgba) = nucleo_icons::render_feedback_badge_icon();
        self.feedback_badge_img = Some(ctx.add_image(bw, bh, brgba));
        // Pre-upload Nucleo icons for all built-in commands + Settings Duotone tabs
        for cmd in &self.commands {
            let (w, h, rgba) = nucleo_icons::render_command_icon(cmd.id);
            let id = ctx.add_image(w, h, rgba);
            self.gpu_icons.insert(format!("nucleo:{:?}", cmd.id), id);
        }
        for (key, kind) in [
            ("set_icon:Applications", nucleo_icons::SettingsIconKind::Applications),
            ("set_icon:Calculator", nucleo_icons::SettingsIconKind::Calculator),
            ("set_icon:Commands", nucleo_icons::SettingsIconKind::Commands),
            ("set_icon:Quicklinks", nucleo_icons::SettingsIconKind::Quicklinks),
            ("set_icon:Snippets", nucleo_icons::SettingsIconKind::Snippets),
            ("set_icon:Backup", nucleo_icons::SettingsIconKind::Backup),
            ("set_icon:About", nucleo_icons::SettingsIconKind::About),
        ] {
            let (w, h, rgba) = nucleo_icons::render_settings_icon(kind);
            let id = ctx.add_image(w, h, rgba);
            self.gpu_icons.insert(key.into(), id);
        }
        for (key, asset) in [
            ("brand:icon_dark", nucleo_icons::BrandAsset::IconDark),
            ("brand:icon_light", nucleo_icons::BrandAsset::IconLight),
            ("brand:mark_dark", nucleo_icons::BrandAsset::MarkDark),
            ("brand:mark_light", nucleo_icons::BrandAsset::MarkLight),
        ] {
            if let Some((w, h, rgba)) = nucleo_icons::render_brand_asset(asset, 128) {
                let id = ctx.add_image(w, h, rgba);
                self.gpu_icons.insert(key.into(), id);
            }
        }
        // Pre-upload 6 geometric silhouette masks for Raycast's Smart Emoji Search thinking skeleton
        self.emoji_skeleton_imgs = nucleo_icons::render_emoji_skeleton_shapes()
            .into_iter()
            .map(|(w, h, rgba)| ctx.add_image(w, h, rgba))
            .collect();
    }

    fn window_created(&mut self, window: &rust_glass::winit::window::Window) {
        let squircle = self.settings.corner_style == CornerStyle::Squircle;
        let opaque = self.settings.theme_style == ThemeStyle::Opaque;
        crate::platform::os::apply_window_chrome(window, self.settings.dark, squircle, opaque);
        crate::platform::os::position_on_cursor_monitor(window, PANEL_HEIGHT);
    }

    fn window_shown(&mut self, window: &rust_glass::winit::window::Window) {
        let squircle = self.settings.corner_style == CornerStyle::Squircle;
        let opaque = self.settings.theme_style == ThemeStyle::Opaque;
        let anchor_h = match self.mode {
            PaletteMode::Settings => SETTINGS_HEIGHT,
            PaletteMode::SendFeedback => FEEDBACK_HEIGHT,
            _ => PANEL_HEIGHT,
        };
        crate::platform::os::show_window(window);
        crate::platform::os::apply_window_chrome(window, self.settings.dark, squircle, opaque);
        crate::platform::os::position_on_cursor_monitor(window, anchor_h);
        crate::platform::os::force_foreground_focus(window);
    }

    fn window_hidden(&mut self, window: &rust_glass::winit::window::Window) {
        crate::platform::os::hide_window(window);
    }

    fn window_resized(&mut self, window: &rust_glass::winit::window::Window) {
        #[cfg(unix)]
        {
            let squircle = self.settings.corner_style == CornerStyle::Squircle;
            let opaque = self.settings.theme_style == ThemeStyle::Opaque;
            let corner = if squircle {
                crate::platform::linux_blur::BlurCorner::Squircle(WINDOW_RADIUS as i32)
            } else {
                crate::platform::linux_blur::BlurCorner::Circular(LINUX_ROUNDED_RADIUS as i32)
            };
            crate::platform::linux_blur::apply_window_blur(window, !opaque, corner, false);
        }
        #[cfg(not(unix))]
        let _ = window;
    }

    fn on_wake(&mut self, ctx: &mut Context) {
        // Runs even while the window is hidden on Windows so Alt+Space & custom hotkeys fire immediately!
        if self.toggle_requested.swap(false, Ordering::AcqRel) {
            self.handle_global_hotkey_trigger(ctx);
        }
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        self.hide(ctx);
        false
    }

    fn file_dropped(&mut self, ctx: &mut Context, path: &std::path::Path) {
        if self.mode == PaletteMode::SendFeedback {
            match self.feedback_state.attach_file(path, &self.waker_slot) {
                Ok(()) => {
                    self.feedback_state.save_draft(&self.data_dir);
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("file");
                    self.show_toast(format!("Attached {name}"), Icon::Check, ctx.time);
                }
                Err(msg) => self.show_error_toast(msg, ctx.time),
            }
            ctx.request_repaint();
        }
    }

    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        if !self.waker_registered
            && let Some(waker) = ctx.waker()
        {
            self.calc_rates.set_waker(waker.clone());
            self.calc_live.set_waker(waker.clone());
            *self.waker_slot.lock_ok() = Some(waker);
            self.waker_registered = true;
        }

        if self.toggle_requested.swap(false, Ordering::AcqRel) {
            self.handle_global_hotkey_trigger(ctx);
            return;
        }

        self.sync_settings_from_disk_if_changed(ctx.time);

        let file_dialog_open = self.feedback_state.is_file_dialog_open();
        if self.was_file_dialog_open && !file_dialog_open {
            // Brief grace window while Windows restores foreground focus after the native file dialog closes
            self.suppress_blur_until = Instant::now() + Duration::from_millis(500);
            self.feedback_state.save_draft(&self.data_dir);
        }
        self.was_file_dialog_open = file_dialog_open;

        let settings_dialog_open = self.settings_ui.is_dialog_open();
        if self.was_settings_dialog_open && !settings_dialog_open {
            self.suppress_blur_until = Instant::now() + Duration::from_millis(500);
        }
        self.was_settings_dialog_open = settings_dialog_open;

        if self.visible
            && self.settings.dismiss_on_blur
            && !ctx.input.focused
            && !(self.mode == PaletteMode::SendFeedback && file_dialog_open)
            && !(self.mode == PaletteMode::Settings && settings_dialog_open)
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

        let tokens = PaletteTokens::new(
            self.settings.dark,
            self.settings.corner_style,
            self.settings.theme_style,
        )
        .with_glass_tint(self.settings.glass_tint);
        ctx.theme.dark = self.settings.dark;
        ctx.theme.windows_rounded = tokens.is_rounded();
        ctx.theme.reduce_motion = !self.settings.animations_enabled;
        ctx.theme.reduce_transparency = tokens.is_opaque();
        ctx.theme.glass_tint = self.settings.glass_tint;
        ctx.theme.regular = tokens.floating_glass();
        ctx.clear_color = tokens.panel_scrim();

        // Squircle (all platforms) and Rounded (Linux/Wayland, where there is no DWM clip):
        // render AA rounded scrim + rim while keeping outer corners transparent.
        if !tokens.is_rounded() || cfg!(unix) {
            ctx.clear_color = Color::TRANSPARENT;
            let corner = if tokens.is_rounded() {
                Corner::Circular(LINUX_ROUNDED_RADIUS)
            } else {
                Corner::Radius(WINDOW_RADIUS)
            };
            let fill_color = if tokens.is_rounded() {
                tokens.panel_scrim()
            } else {
                tokens.squircle_scrim()
            };
            let screen = ctx.screen;
            let bg_layer = ctx.layer(Id::new("window_bg"), Order::Background);
            ctx.painter(bg_layer, screen).fill(screen, corner, fill_color);
            let rim_layer = ctx.layer(Id::new("window_rim"), Order::Tooltip);
            let mut p = ctx.painter(rim_layer, screen);
            p.stroke(screen, corner, 1.0, tokens.border());
        }

        self.update_hover_arming(ctx);
        self.handle_keyboard(ctx);
        self.sync_window_height(ctx);

        // Compact Bar Mode short-circuit
        if self.is_compact_active() {
            self.draw_compact_bar(ctx, tokens);
            return;
        }

        // Tinycast-ratio Settings View short-circuit
        if self.mode == PaletteMode::Settings {
            let apps_snap = Arc::clone(&self.apps.lock_ok());
            if self.settings_ui.tab == SettingsTab::Applications {
                self.sync_settings_app_icons(ctx, &apps_snap);
            }
            let is_dark = self.settings.dark;
            let calc_rates_status = if self.calc_rates.is_refreshing() {
                "Refreshing fiat and crypto rates…".to_string()
            } else {
                let label = self.calc_rates.freshness_label(true, true);
                if label.is_empty() {
                    "Refresh fiat and crypto quotes from online feeds.".to_string()
                } else {
                    label
                }
            };
            let act = draw_settings_window(
                ctx,
                &mut self.settings_ui,
                &mut self.settings,
                &self.data_dir,
                &apps_snap,
                &self.commands,
                &self.gpu_icons,
                &self.emoji_raster,
                &mut self.gpu_emojis,
                self.frecency.is_empty(),
                &calc_rates_status,
                tokens,
                is_dark,
                self.caret_blink_anchor,
                &self.waker_slot,
            );
            self.apply_settings_action(act, ctx);
            self.draw_toast_hud(ctx, tokens, ctx.screen.max.y - 34.0);
            return;
        }

        // Send Feedback View short-circuit (Raycast-style GitHub Issues form)
        if self.mode == PaletteMode::SendFeedback {
            let outcome = draw_feedback_view(
                ctx,
                &mut self.feedback_state,
                self.feedback_badge_img,
                tokens,
                self.settings.dark,
                self.caret_blink_anchor,
                &self.waker_slot,
            );
            self.draw_toast_hud(ctx, tokens, ctx.screen.max.y - 84.0);
            match outcome {
                FeedbackOutcome::Cancel => {
                    self.feedback_state.save_draft(&self.data_dir);
                    let back = self.feedback_return_mode;
                    self.switch_mode(back, ctx);
                }
                FeedbackOutcome::Minimize => {
                    self.feedback_state.save_draft(&self.data_dir);
                    self.hide(ctx);
                }
                FeedbackOutcome::Submit(url) => {
                    crate::platform::os::open_path_or_app(&url);
                    self.feedback_state.clear_draft(&self.data_dir);
                    let back = self.feedback_return_mode;
                    self.switch_mode(back, ctx);
                    self.show_toast("Opened GitHub Issue", Icon::Check, ctx.time);
                }
                FeedbackOutcome::None => {}
            }
            return;
        }

        // Emoji Picker inline `Edit Custom Keywords` sub-view short-circuit (Raycast Video 05:26)
        if self.mode == PaletteMode::EmojiPicker && self.emoji_state.editing_keywords_for.is_some() {
            let tone = SkinTone::from_u8(self.settings.emoji_skin_tone);
            let outcome = draw_edit_keywords_view(
                ctx,
                &mut self.emoji_state,
                &self.emoji_store,
                tone,
                &self.emoji_raster,
                &mut self.gpu_emojis,
                tokens,
                self.settings.dark,
                self.caret_blink_anchor,
            );
            self.draw_toast_hud(ctx, tokens, ctx.screen.max.y - BOTTOM_BAR_HEIGHT - 28.0);
            if let EmojiSubViewOutcome::SavedKeywords { item_idx, csv } = outcome {
                self.emoji_store.set_custom_keywords(item_idx, &csv);
                self.emoji_state.dirty = true;
                self.show_toast("Updated custom keywords", Icon::Check, ctx.time);
            }
            return;
        }

        self.rebuild_results();

        let screen = ctx.screen;
        let mut media_overflow_anchor = Rect::default();
        let mut media_overflow_narrow = false;

        if self.mode == PaletteMode::EmojiPicker {
            let want_cols = self.settings.emoji_columns.clamp(6, 10) as usize;
            if self.emoji_state.cols != want_cols {
                self.emoji_state.cols = want_cols;
                self.emoji_state.dirty = true;
            }
            if self.emoji_state.smart_enabled != self.settings.emoji_smart_search {
                self.emoji_state.smart_enabled = self.settings.emoji_smart_search;
                self.emoji_state.dirty = true;
            }
            self.emoji_state.rebuild_if_needed(&self.query, &self.emoji_store);
            let tone = SkinTone::from_u8(self.settings.emoji_skin_tone);
            let empty_img = if self.settings.dark {
                self.empty_results_dark_img
            } else {
                self.empty_results_light_img
            };
            let popup_open = Self::any_popup_open(ctx) || self.modal.is_some();
            match draw_emoji_grid(
                ctx,
                &mut self.emoji_state,
                &self.emoji_store,
                tone,
                &self.emoji_raster,
                &mut self.gpu_emojis,
                &self.emoji_skeleton_imgs,
                empty_img,
                tokens,
                self.settings.dark,
                popup_open,
            ) {
                GridInteraction::ActivateSelected => self.execute_primary(ctx),
                GridInteraction::TriggerSmartSearch => {
                    self.execute_action(ActionEffect::SearchEmojiSmart, ctx)
                }
                GridInteraction::None => {}
            }
        } else {
        let is_split_mode = !self.rows.is_empty()
            && (self.mode == PaletteMode::ClipboardHistory
                || (self.mode == PaletteMode::FileSearch && self.settings.show_info_panel));
        let list_area = if is_split_mode {
            rect(0.0, 0.0, CLIPBOARD_LIST_WIDTH, screen.height())
        } else {
            screen
        };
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
                    let h = self.items.get(*idx).map(item_row_height).unwrap_or(ROW_HEIGHT);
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
        let mut stock_tooltip: Option<(Rect, String)> = None;
        let mut next_stock_range: Option<StockRange> = None;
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
                let empty_area = rect(
                    0.0,
                    HEADER_HEIGHT,
                    screen.width(),
                    screen.height() - HEADER_HEIGHT - BOTTOM_BAR_HEIGHT,
                );
                if matches!(
                    self.mode,
                    PaletteMode::ClipboardHistory
                        | PaletteMode::CalculatorHistory
                        | PaletteMode::FileSearch
                ) {
                    let illus_img = if self.settings.dark {
                        self.empty_results_dark_img
                    } else {
                        self.empty_results_light_img
                    };
                    let title_text = if self.mode == PaletteMode::CalculatorHistory {
                        if self.query.trim().is_empty() {
                            "No calculations yet"
                        } else {
                            "No matching calculations"
                        }
                    } else {
                        "No Results"
                    };
                    let title_style = TextStyle::new(14.5).weight(Weight::Medium);
                    let title_l = ctx.text.layout(title_text, &title_style);
                    let sub_msg = if self.mode == PaletteMode::ClipboardHistory
                        && self.query.trim().is_empty()
                        && self.clip_filter == ClipboardFilter::All
                    {
                        Some("Copy anything to save it to your clipboard history")
                    } else if self.mode == PaletteMode::CalculatorHistory
                        && self.query.trim().is_empty()
                    {
                        Some("Calculate math, units, currency, colors, weather, or stocks")
                    } else {
                        None
                    };
                    let sub_style = TextStyle::new(12.0).weight(Weight::Regular);
                    let sub_l = sub_msg.map(|m| ctx.text.layout(m, &sub_style));

                    let mut p = ctx.painter(content_layer, empty_area);
                    let cx = empty_area.center().x;
                    let cy = empty_area.center().y - 14.0;
                    if let Some(img) = illus_img {
                        let ir = Rect::from_center_size(vec2(cx, cy - 18.0), vec2(120.0, 94.0));
                        p.image(
                            ir,
                            Corner::Radius(0.0),
                            img,
                            Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                            Color::WHITE,
                        );
                    }
                    let title_y = cy + 44.0;
                    p.text(
                        vec2(cx - title_l.size.x * 0.5, title_y),
                        &title_l,
                        tokens.text_secondary(),
                    );
                    if let Some(sl) = &sub_l {
                        p.text(
                            vec2(cx - sl.size.x * 0.5, title_y + title_l.size.y + 6.0),
                            sl,
                            tokens.text_tertiary(),
                        );
                    }
                } else {
                    let empty_msg = match self.mode {
                        PaletteMode::Root => "No matching apps, commands, or files",
                        _ => "",
                    };
                    let style = TextStyle::new(13.5).weight(Weight::Regular);
                    let layout = ctx.text.layout(empty_msg, &style);
                    let mut p = ctx.painter(content_layer, empty_area);
                    p.text_centered(empty_area, &layout, tokens.text_tertiary(), 1.0);
                }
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
                            let style = TextStyle::new(12.0).weight(Weight::Semibold);
                            let layout = ctx.text.layout(&title, &style);
                            {
                                let mut p = ctx.painter(content_layer, list_area);
                                p.with_mask(list_mask, |p| {
                                    p.text(
                                        vec2(LIST_INSET_X + 10.0, y + 3.0),
                                        &layout,
                                        tokens.text_tertiary(),
                                    );
                                });
                            }
                            if title == "Stock Price" {
                                let active_range = self.calc_live.stock_range();
                                let mut fx = LIST_INSET_X + 10.0 + layout.size.x + 12.0;
                                let filter_style = TextStyle::new(11.5).weight(Weight::Semibold);
                                let hit_clip = rect(
                                    list_area.min.x,
                                    HEADER_HEIGHT,
                                    list_area.width(),
                                    screen.height() - HEADER_HEIGHT - BOTTOM_BAR_HEIGHT,
                                );
                                for rng in StockRange::ALL {
                                    let fl = ctx.text.layout(rng.short_label(), &filter_style);
                                    let btn_w = fl.size.x + 10.0;
                                    let btn_r = rect(fx, y + 1.0, btn_w, 19.0);
                                    let resp = ctx.interact(
                                        Id::new(("stock_rng", rng.short_label())),
                                        btn_r,
                                        hit_clip,
                                        content_layer,
                                        Sense::Click,
                                    );
                                    if resp.hovered {
                                        ctx.cursor = Cursor::Pointer;
                                        stock_tooltip =
                                            Some((btn_r, rng.tooltip_label().to_string()));
                                    }
                                    if resp.clicked {
                                        next_stock_range = Some(rng);
                                    }
                                    let is_active = rng == active_range;
                                    let col = if is_active {
                                        tokens.text_primary()
                                    } else if resp.hovered {
                                        tokens.text_secondary()
                                    } else {
                                        tokens.text_tertiary()
                                    };
                                    let mut p = ctx.painter(content_layer, list_area);
                                    p.with_mask(list_mask, |p| {
                                        if is_active {
                                            p.fill(
                                                btn_r,
                                                Corner::Radius(4.5),
                                                tokens.control_surface(),
                                            );
                                        } else if resp.hovered {
                                            p.fill(
                                                btn_r,
                                                Corner::Radius(4.5),
                                                tokens.row_hover(),
                                            );
                                        }
                                        p.text_centered(btn_r, &fl, col, 1.0);
                                    });
                                    fx += btn_w + 3.0;
                                }
                            }
                        }
                        y += SECTION_HEADER_HEIGHT;
                    }
                    RowEntry::Item(idx) => {
                        let item = self.items[idx].clone();
                        let h = item_row_height(&item);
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

                            if let PaletteItemKind::Calculator(ref calc) = item.kind {
                                if let Some(tip) = draw_calculator_card(
                                    ctx,
                                    content_layer,
                                    list_area,
                                    list_mask,
                                    r,
                                    calc,
                                    is_sel,
                                    self.settings.calc_syntax_highlighting,
                                    tokens,
                                ) {
                                    stock_tooltip = Some(tip);
                                }
                            } else if let PaletteItemKind::CalcHistory(ref entry) = item.kind {
                                let native_icon = self.resolve_native_icon(ctx, &item);
                                let ans_style = TextStyle::new(13.5).weight(Weight::Semibold);
                                let expr_style = TextStyle::new(13.5).weight(Weight::Medium);
                                let ans_trunc = truncate_to_width(
                                    ctx,
                                    &entry.result,
                                    &ans_style,
                                    (row_w * 0.45).max(80.0),
                                );
                                let ans_l = ctx.text.layout(&ans_trunc, &ans_style);
                                let max_expr_w = (row_w - 20.0 - 32.0 - ans_l.size.x - 24.0).max(60.0);
                                let expr_trunc =
                                    truncate_to_width(ctx, &entry.expression, &expr_style, max_expr_w);
                                let expr_l = ctx.text.layout(&expr_trunc, &expr_style);

                                let mut p = ctx.painter(content_layer, list_area);
                                p.with_mask(list_mask, |p| {
                                    if !is_sel && self.hover_armed && resp.hovered {
                                        p.fill(r, tokens.row_corner(), tokens.row_hover());
                                    }
                                    let icon_rect =
                                        rect(r.min.x + 10.0, r.center().y - 10.0, 20.0, 20.0);
                                    self.draw_item_icon(
                                        p,
                                        icon_rect,
                                        native_icon,
                                        item.fallback_icon,
                                        item.tint_index,
                                        true,
                                        tokens,
                                    );
                                    let cy = r.center().y;
                                    p.text(
                                        vec2(icon_rect.max.x + 11.0, cy - expr_l.size.y * 0.5),
                                        &expr_l,
                                        tokens.text_secondary(),
                                    );
                                    p.text(
                                        vec2(r.max.x - 14.0 - ans_l.size.x, cy - ans_l.size.y * 0.5),
                                        &ans_l,
                                        tokens.text_primary(),
                                    );
                                });
                            } else {
                                let native_icon = match &item.kind {
                                    PaletteItemKind::Clipboard(entry) => match &entry.kind {
                                        ClipboardKind::Image { image_path, .. } => {
                                            self.load_small_gpu_image(ctx, image_path)
                                        }
                                        ClipboardKind::Link { favicon_path: Some(fp), .. }
                                            if self.settings.clipboard_show_link_previews =>
                                        {
                                            self.load_small_gpu_image(ctx, fp)
                                        }
                                        ClipboardKind::Files { .. } => {
                                            self.resolve_native_icon(ctx, &item)
                                        }
                                        _ => None,
                                    },
                                    _ => self.resolve_native_icon(ctx, &item),
                                };
                                let swatch_color = match &item.kind {
                                    PaletteItemKind::Clipboard(entry) => match &entry.kind {
                                        ClipboardKind::Color { r, g, b, a, .. } => Some(Color::rgba(
                                            *r as f32 / 255.0,
                                            *g as f32 / 255.0,
                                            *b as f32 / 255.0,
                                            *a as f32 / 255.0,
                                        )),
                                        _ => None,
                                    },
                                    _ => None,
                                };
                                let title_style = TextStyle::new(14.0).weight(Weight::Medium);
                                let sub_style = TextStyle::new(12.5).weight(Weight::Medium);

                                let icon_side = if matches!(
                                    self.mode,
                                    PaletteMode::FileSearch | PaletteMode::ClipboardHistory
                                ) {
                                    20.0
                                } else {
                                    24.0
                                };
                                let kind_l = ctx.text.layout(&item.kind_label, &sub_style);

                                // Raycast-style inline Alias pill + Hotkey keycaps in Root Search
                                let alias_style = TextStyle::new(11.5).weight(Weight::Medium);
                                let alias_l = if !is_split_mode {
                                    item.alias
                                        .as_deref()
                                        .map(|a| ctx.text.layout(&truncate_chars(a, 14), &alias_style))
                                } else {
                                    None
                                };
                                let hk_cap_style = TextStyle::new(11.0).weight(Weight::Medium);
                                let hk_caps: Vec<std::rc::Rc<rust_glass::text::TextLayout>> =
                                    if !is_split_mode {
                                        item.hotkey
                                            .as_deref()
                                            .map(|h| {
                                                h.split('+')
                                                    .map(str::trim)
                                                    .filter(|s| !s.is_empty())
                                                    .map(|tok| ctx.text.layout(tok, &hk_cap_style))
                                                    .collect()
                                            })
                                            .unwrap_or_default()
                                    } else {
                                        Vec::new()
                                    };
                                let alias_pill_w = alias_l
                                    .as_ref()
                                    .map(|l| (l.size.x + 14.0).max(26.0))
                                    .unwrap_or(0.0);
                                let hk_total_w = if hk_caps.is_empty() {
                                    0.0
                                } else {
                                    hk_caps
                                        .iter()
                                        .map(|l| (l.size.x + 10.0).max(20.0))
                                        .sum::<f32>()
                                        + (hk_caps.len() - 1) as f32 * 3.5
                                };
                                let mut badges_reserve = 0.0_f32;
                                if alias_pill_w > 0.0 {
                                    badges_reserve += 9.0 + alias_pill_w;
                                }
                                if hk_total_w > 0.0 {
                                    badges_reserve += (if alias_pill_w > 0.0 { 12.0 } else { 10.0 }) + hk_total_w;
                                }

                                let max_text_w = if is_split_mode {
                                    (row_w - icon_side - 33.0).max(40.0)
                                } else {
                                    (row_w - icon_side - kind_l.size.x - badges_reserve - 52.0).max(80.0)
                                };

                                // In File Search split-pane, folders render `parent/` muted + `name` primary (Tinycast style)
                                let (folder_prefix, display_title) = if self.mode
                                    == PaletteMode::FileSearch
                                {
                                    if let PaletteItemKind::File(ref f) = item.kind {
                                        if f.is_dir {
                                            if let Some(parent) = split_parent_folder(&f.path) {
                                                let prefix = truncate_to_width(
                                                    ctx,
                                                    &format!("{parent}/"),
                                                    &title_style,
                                                    max_text_w * 0.48,
                                                );
                                                let pw = ctx.text.layout(&prefix, &title_style).size.x;
                                                let name = truncate_to_width(
                                                    ctx,
                                                    &f.title,
                                                    &title_style,
                                                    (max_text_w - pw).max(32.0),
                                                );
                                                (Some(prefix), name)
                                            } else {
                                                (None, truncate_to_width(ctx, &f.title, &title_style, max_text_w))
                                            }
                                        } else {
                                            (None, truncate_to_width(ctx, &f.title, &title_style, max_text_w))
                                        }
                                    } else {
                                        (None, truncate_to_width(ctx, &item.title, &title_style, max_text_w))
                                    }
                                } else {
                                    (None, truncate_to_width(ctx, &item.title, &title_style, max_text_w))
                                };

                                let prefix_l = folder_prefix
                                    .as_deref()
                                    .map(|p| ctx.text.layout(p, &title_style));
                                let title_l = ctx.text.layout(&display_title, &title_style);
                                // Raycast inline muted subtitle right beside title on the same horizontal line
                                let inline_sub_style = TextStyle::new(13.0).weight(Weight::Medium);
                                let sub_avail = (max_text_w - title_l.size.x - 10.0).max(0.0);
                                let sub_l = if !item.subtitle.is_empty() && !is_split_mode && sub_avail > 28.0 {
                                    let trunc_sub =
                                        truncate_to_width(ctx, &item.subtitle, &inline_sub_style, sub_avail);
                                    Some(ctx.text.layout(&trunc_sub, &inline_sub_style))
                                } else {
                                    None
                                };

                                let mut p = ctx.painter(content_layer, list_area);
                                p.with_mask(list_mask, |p| {
                                    if !is_sel && self.hover_armed && resp.hovered {
                                        p.fill(r, tokens.row_corner(), tokens.row_hover());
                                    }

                                    let icon_rect = rect(
                                        r.min.x + 10.0,
                                        r.center().y - icon_side * 0.5,
                                        icon_side,
                                        icon_side,
                                    );
                                    if let Some(sc) = swatch_color {
                                        let sw_r = icon_rect.shrink(1.5);
                                        p.fill(sw_r, Corner::Radius(5.0), sc);
                                        p.stroke(sw_r, Corner::Radius(5.0), 1.0, tokens.border());
                                    } else {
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
                                    }

                                    let cy = r.center().y;
                                    let mut text_x = icon_rect.max.x + 11.0;
                                    if let Some(pl) = &prefix_l {
                                        p.text(
                                            vec2(text_x, cy - pl.size.y * 0.5),
                                            pl,
                                            tokens.text_secondary(),
                                        );
                                        text_x += pl.size.x;
                                    }
                                    p.text(
                                        vec2(text_x, cy - title_l.size.y * 0.5),
                                        &title_l,
                                        tokens.text_primary(),
                                    );
                                    let mut cursor_x = text_x + title_l.size.x;

                                    if let Some(sub) = &sub_l {
                                        cursor_x += 8.0;
                                        p.text(
                                            vec2(cursor_x, cy - sub.size.y * 0.5),
                                            sub,
                                            tokens.text_tertiary(),
                                        );
                                        cursor_x += sub.size.x;
                                    }

                                    // Borderless soft tinted capsule tag for Alias (distinct from physical keycaps)
                                    if let Some(al) = &alias_l {
                                        cursor_x += 9.0;
                                        let pill_r = rect(cursor_x, cy - 9.5, alias_pill_w, 19.0);
                                        let alias_bg = if tokens.dark {
                                            Color::rgba(0.58, 0.68, 0.86, if is_sel { 0.20 } else { 0.13 })
                                        } else {
                                            Color::rgba(0.15, 0.25, 0.45, if is_sel { 0.12 } else { 0.08 })
                                        };
                                        let alias_ink = if is_sel {
                                            tokens.text_secondary()
                                        } else {
                                            tokens.text_tertiary()
                                        };
                                        p.fill(pill_r, Corner::Capsule, alias_bg);
                                        p.text_centered(pill_r, al, alias_ink, 1.0);
                                        cursor_x = pill_r.max.x;
                                    }

                                    // Crisp bordered recessed physical keycaps for Global Hotkey
                                    if !hk_caps.is_empty() {
                                        cursor_x += if alias_l.is_some() { 12.0 } else { 10.0 };
                                        let cap_bg = if tokens.dark {
                                            Color::rgba(0.04, 0.05, 0.07, if is_sel { 0.54 } else { 0.36 })
                                        } else {
                                            Color::white(if is_sel { 0.88 } else { 0.72 })
                                        };
                                        let cap_stroke = if tokens.dark {
                                            Color::white(if is_sel { 0.26 } else { 0.17 })
                                        } else {
                                            Color::black(if is_sel { 0.22 } else { 0.14 })
                                        };
                                        let cap_ink = if is_sel {
                                            tokens.text_primary()
                                        } else {
                                            tokens.text_secondary()
                                        };
                                        for cap_l in &hk_caps {
                                            let cw = (cap_l.size.x + 10.0).max(20.0);
                                            let cap_r = rect(cursor_x, cy - 10.0, cw, 20.0);
                                            p.fill(cap_r, Corner::Radius(4.5), cap_bg);
                                            p.stroke(cap_r, Corner::Radius(4.5), 1.0, cap_stroke);
                                            p.text_centered(cap_r, cap_l, cap_ink, 1.0);
                                            cursor_x = cap_r.max.x + 3.5;
                                        }
                                    }

                                    if !is_split_mode {
                                        p.text(
                                            vec2(
                                                r.max.x - 12.0 - kind_l.size.x,
                                                cy - kind_l.size.y * 0.5,
                                            ),
                                            &kind_l,
                                            tokens.text_secondary(),
                                        );
                                    }
                                });
                            }
                        }

                        y += h + 2.0;
                    }
                }
            }

            if self.mode == PaletteMode::FileSearch && self.settings.show_info_panel && !self.rows.is_empty() {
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
                        let stage_h = 172.0;
                        let stage_rect = rect(
                            preview_rect.min.x + pad_x,
                            preview_rect.min.y + 8.0,
                            inner_w,
                            stage_h,
                        );

                        let (ov_r, narrow) = self.render_file_preview_stage(
                            ctx,
                            content_layer,
                            stage_rect,
                            &meta,
                            tokens,
                        );
                        if ov_r.width() > 0.0 {
                            media_overflow_anchor = ov_r;
                            media_overflow_narrow = narrow;
                        }

                        // Bottom "Information" metadata table (Raycast-grade typography & spacing)
                        let info_top = stage_rect.max.y + 12.0;
                        let info_hdr_style = TextStyle::new(12.5).weight(Weight::Medium);
                        let row_lbl_style = TextStyle::new(12.5).weight(Weight::Medium);
                        let row_val_style = TextStyle::new(12.5).weight(Weight::Medium);
                        let hdr_l = ctx.text.layout("Information", &info_hdr_style);

                        let mut info_rows: Vec<(&str, String)> = vec![
                            ("Name", truncate_middle(&meta.name, 34)),
                            ("Where", truncate_middle(&meta.parent_display, 34)),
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

                        let mut ry = info_top + hdr_l.size.y + 10.0;
                        let row_h = 26.0;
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

            if self.mode == PaletteMode::ClipboardHistory && !self.rows.is_empty() {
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
                    kind: PaletteItemKind::Clipboard(entry),
                    ..
                }) = self.items.get(self.selected).cloned()
                {
                    let pad_x = 18.0;
                    let inner_w = preview_rect.width() - pad_x * 2.0;
                    let stage_h = 172.0;
                    let stage_rect = rect(
                        preview_rect.min.x + pad_x,
                        preview_rect.min.y + 8.0,
                        inner_w,
                        stage_h,
                    );

                    let mut file_meta_for_info: Option<FilePreviewData> = None;

                    // --- Top Preview Stage ---
                    match &entry.kind {
                        ClipboardKind::Files { paths } => {
                            if let Some(first) = paths.first() {
                                let p = std::path::Path::new(first);
                                let name = p
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or(first);
                                let is_dir = p.is_dir();
                                let needs_load = self
                                    .file_preview
                                    .as_ref()
                                    .map(|m| m.path != *first)
                                    .unwrap_or(true);
                                if needs_load {
                                    self.file_preview = Some(FilePreviewData::load(first, name, is_dir));
                                }
                                if let Some(meta) = self.file_preview.clone() {
                                    let (ov_r, narrow) = self.render_file_preview_stage(
                                        ctx,
                                        content_layer,
                                        stage_rect,
                                        &meta,
                                        tokens,
                                    );
                                    if ov_r.width() > 0.0 {
                                        media_overflow_anchor = ov_r;
                                        media_overflow_narrow = narrow;
                                    }
                                    file_meta_for_info = Some(meta);
                                }
                            }
                        }
                        ClipboardKind::Image { image_path, .. } => {
                            self.file_preview = None;
                            self.ensure_static_stage_image(ctx, image_path);
                            if let Some(&(img_id, iw, ih, _)) = self.gpu_media_frames.first() {
                                let fitted = fit_aspect(stage_rect, iw as f32, ih as f32);
                                let corner = if self.gpu_media_transparent {
                                    Corner::Radius(0.0)
                                } else {
                                    tokens.card_corner()
                                };
                                let mut p = ctx.painter(content_layer, stage_rect);
                                p.image(
                                    fitted,
                                    corner,
                                    img_id,
                                    Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                                    Color::WHITE,
                                );
                                if !self.gpu_media_transparent {
                                    p.stroke(fitted, corner, 1.0, tokens.card_stroke());
                                }
                            } else {
                                let mut p = ctx.painter(content_layer, stage_rect);
                                p.fill(stage_rect, tokens.card_corner(), tokens.card_fill());
                                p.icon(stage_rect.center(), 32.0, Icon::Photo, tokens.text_tertiary());
                            }
                        }
                        ClipboardKind::Link {
                            url,
                            title,
                            og_image_path,
                            favicon_path,
                            og_fetched,
                        } => {
                            self.file_preview = None;
                            let show_visual = self.settings.clipboard_show_link_previews;
                            if show_visual && let Some(og_path) = og_image_path {
                                self.ensure_static_stage_image(ctx, og_path);
                                if let Some(&(img_id, iw, ih, _)) = self.gpu_media_frames.first() {
                                    let fitted = fit_aspect(stage_rect, iw as f32, ih as f32);
                                    let mut p = ctx.painter(content_layer, stage_rect);
                                    p.image(
                                        fitted,
                                        tokens.card_corner(),
                                        img_id,
                                        Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                                        Color::WHITE,
                                    );
                                    p.stroke(fitted, tokens.card_corner(), 1.0, tokens.card_stroke());
                                } else {
                                    let mut p = ctx.painter(content_layer, stage_rect);
                                    p.fill(stage_rect, tokens.card_corner(), tokens.card_fill());
                                    p.stroke(stage_rect, tokens.card_corner(), 1.0, tokens.card_stroke());
                                }
                            } else {
                                if self.media_player.is_some() {
                                    self.stop_media(ctx);
                                }
                                let fav_img = if show_visual {
                                    favicon_path
                                        .as_deref()
                                        .and_then(|fp| self.load_small_gpu_image(ctx, fp))
                                } else {
                                    None
                                };
                                let head_text = title.as_deref().unwrap_or(url.as_str());
                                let head_style = TextStyle::new(13.5).weight(Weight::Medium).wrap(stage_rect.width() - 32.0);
                                let sub_text = if show_visual && !*og_fetched {
                                    "Loading OpenGraph preview…".to_string()
                                } else {
                                    truncate_middle(url, 56)
                                };
                                let sub_style = TextStyle::new(11.5).weight(Weight::Regular);
                                let head_l = ctx.text.layout(head_text, &head_style);
                                let sub_l = ctx.text.layout(&sub_text, &sub_style);

                                let mut p = ctx.painter(content_layer, stage_rect);
                                p.fill(stage_rect, tokens.card_corner(), tokens.card_fill());
                                p.stroke(stage_rect, tokens.card_corner(), 1.0, tokens.card_stroke());
                                let cx = stage_rect.center().x;
                                let cy = stage_rect.center().y;
                                if let Some(fid) = fav_img {
                                    let fr = Rect::from_center_size(vec2(cx, cy - 30.0), vec2(30.0, 30.0));
                                    p.image(
                                        fr,
                                        Corner::Radius(6.0),
                                        fid,
                                        Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                                        Color::WHITE,
                                    );
                                } else {
                                    p.icon(vec2(cx, cy - 30.0), 26.0, Icon::Link, tokens.text_secondary());
                                }
                                p.text(
                                    vec2(cx - head_l.size.x * 0.5, cy - 4.0),
                                    &head_l,
                                    tokens.text_primary(),
                                );
                                p.text(
                                    vec2(cx - sub_l.size.x * 0.5, cy + head_l.size.y + 4.0),
                                    &sub_l,
                                    tokens.text_tertiary(),
                                );
                            }
                        }
                        ClipboardKind::Color { r, g, b, a, .. } => {
                            if self.media_player.is_some() {
                                self.stop_media(ctx);
                            }
                            let col = Color::rgba(
                                *r as f32 / 255.0,
                                *g as f32 / 255.0,
                                *b as f32 / 255.0,
                                *a as f32 / 255.0,
                            );
                            let hex_str = format_color_hex(*r, *g, *b, *a);
                            let hex_l = ctx.text.layout(
                                &hex_str,
                                &TextStyle::new(13.5).weight(Weight::Medium).mono(),
                            );
                            // Sleek Raycast color card: crisp bordered frame with color block + lower HEX caption
                            let card_w = 186.0_f32.min(stage_rect.width() - 24.0);
                            let card_h = (stage_rect.height() - 10.0).min(156.0);
                            let card_r = Rect::from_center_size(stage_rect.center(), vec2(card_w, card_h));
                            let swatch_r = rect(
                                card_r.min.x + 6.0,
                                card_r.min.y + 6.0,
                                card_r.width() - 12.0,
                                card_r.height() - 36.0,
                            );
                            let mut p = ctx.painter(content_layer, stage_rect);
                            p.fill(card_r, tokens.card_corner(), tokens.card_fill());
                            p.stroke(card_r, tokens.card_corner(), 1.2, tokens.border());
                            p.fill(swatch_r, Corner::Radius(8.0), col);
                            p.text(
                                vec2(card_r.min.x + 12.0, swatch_r.max.y + 7.0),
                                &hex_l,
                                tokens.text_primary(),
                            );
                        }
                        ClipboardKind::Text | ClipboardKind::Email { .. } => {
                            if self.media_player.is_some() {
                                self.stop_media(ctx);
                            }
                            let text_pad = stage_rect.shrink(12.0);
                            let snippet: String = entry.text.chars().take(1200).collect();
                            let looks_code = entry.text.contains('`')
                                || entry.text.contains('{')
                                || entry.text.contains("::")
                                || entry.text.contains("=>");
                            let style = if looks_code {
                                TextStyle::new(12.0).mono().wrap(text_pad.width())
                            } else {
                                TextStyle::new(12.5).wrap(text_pad.width())
                            };
                            let body_l = ctx.text.layout(&snippet, &style);
                            let mut p = ctx.painter(content_layer, stage_rect);
                            p.fill(stage_rect, tokens.card_corner(), tokens.card_fill());
                            p.stroke(stage_rect, tokens.card_corner(), 1.0, tokens.card_stroke());
                            p.text(text_pad.min, &body_l, tokens.text_primary());
                        }
                    }

                    // --- Bottom "Information" Metadata Table (Raycast-grade typography & spacing) ---
                    let info_top = stage_rect.max.y + 12.0;
                    let info_hdr_style = TextStyle::new(12.5).weight(Weight::Medium);
                    let row_lbl_style = TextStyle::new(12.5).weight(Weight::Medium);
                    let row_val_style = TextStyle::new(12.5).weight(Weight::Medium);
                    let hdr_l = ctx.text.layout("Information", &info_hdr_style);

                    let source_icon = entry
                        .source_exe
                        .as_deref()
                        .and_then(|exe| self.resolve_source_app_icon(ctx, exe));

                    let mut info_rows: Vec<(&str, String, Option<ImageId>)> = Vec::new();
                    if let Some(app_name) = &entry.source_app {
                        info_rows.push(("Source", app_name.clone(), source_icon));
                    }
                    info_rows.push(("Type", entry.kind.type_label().to_string(), None));

                    match &entry.kind {
                        ClipboardKind::Image { width, height, byte_size, .. } => {
                            info_rows.push(("Dimensions", format!("{width}×{height}"), None));
                            info_rows.push(("Size", format_byte_count(*byte_size), None));
                        }
                        ClipboardKind::Text => {
                            info_rows.push(("Characters", entry.chars.to_string(), None));
                            info_rows.push(("Words", entry.words.to_string(), None));
                        }
                        ClipboardKind::Link { url, title, .. } => {
                            info_rows.push(("URL", truncate_middle(url, 32), None));
                            if let Some(t) = title {
                                info_rows.push(("Title", truncate_chars(t, 32), None));
                            }
                        }
                        ClipboardKind::Email { address } => {
                            info_rows.push(("Email", truncate_middle(address, 32), None));
                            info_rows.push(("Characters", entry.chars.to_string(), None));
                        }
                        ClipboardKind::Color { r, g, b, a, .. } => {
                            info_rows.push(("HEX", format_color_hex(*r, *g, *b, *a), None));
                            info_rows.push(("RGB", format_color_rgb(*r, *g, *b, *a), None));
                            info_rows.push(("HSL", format_color_hsl(*r, *g, *b), None));
                        }
                        ClipboardKind::Files { paths } => {
                            if let Some(meta) = &file_meta_for_info {
                                info_rows.push(("Name", truncate_middle(&meta.name, 32), None));
                                info_rows.push(("Where", truncate_middle(&meta.parent_display, 32), None));
                                if let Some(sz) = &meta.size_display {
                                    info_rows.push(("Size", sz.clone(), None));
                                }
                            } else {
                                info_rows.push(("Items", paths.len().to_string(), None));
                            }
                        }
                    }
                    if entry.copy_count > 1 {
                        info_rows.push(("Times copied", entry.copy_count.to_string(), None));
                        info_rows.push(("Last copied", format_copied_timestamp(entry.copied_at), None));
                        if entry.first_copied_at > 0 && entry.first_copied_at != entry.copied_at {
                            info_rows.push(("First copied", format_copied_timestamp(entry.first_copied_at), None));
                        }
                    } else {
                        info_rows.push(("Copied", format_copied_timestamp(entry.copied_at), None));
                    }

                    let row_layouts: Vec<_> = info_rows
                        .iter()
                        .map(|(k, v, icon)| {
                            (
                                ctx.text.layout(k, &row_lbl_style),
                                ctx.text.layout(v, &row_val_style),
                                *icon,
                            )
                        })
                        .collect();

                    let mut p = ctx.painter(content_layer, preview_rect);
                    p.text(
                        vec2(preview_rect.min.x + pad_x, info_top),
                        &hdr_l,
                        tokens.text_secondary(),
                    );

                    let mut ry = info_top + hdr_l.size.y + 10.0;
                    let row_h = 26.0;
                    for (i, (kl, vl, row_icon)) in row_layouts.iter().enumerate() {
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
                        let val_x = preview_rect.max.x - pad_x - vl.size.x;
                        if let Some(img_id) = *row_icon {
                            let ir = rect(val_x - 22.0, cy - 8.0, 16.0, 16.0);
                            p.image(
                                ir,
                                Corner::Radius(3.5),
                                img_id,
                                Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                                Color::WHITE,
                            );
                        }
                        p.text(
                            vec2(val_x, cy - vl.size.y * 0.5),
                            vl,
                            tokens.text_primary(),
                        );
                        ry += row_h;
                    }
                }
            }
        }

        if let Some(rng) = next_stock_range {
            self.calc_live.set_stock_range(rng);
            self.last_query_key.push('!');
        }
        if let Some((anchor, tip_text)) = stock_tooltip {
            draw_floating_tooltip(ctx, anchor, &tip_text, tokens, self.settings.dark);
        }
        if let Some(idx) = double_clicked_item {
            self.selected = idx;
            self.execute_primary(ctx);
        } else if let Some(idx) = clicked_item {
            self.selected = idx;
        }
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

            self.clamp_query_cursor();
            let field_x = LIST_INSET_X + 45.0;
            let field_max_x = screen.width() - 160.0;
            let field_rect = rect(field_x, 8.0, (field_max_x - field_x).max(80.0), HEADER_HEIGHT - 16.0);
            let search_style = TextStyle::new(18.5).weight(Weight::Medium);
            let placeholder = match self.mode {
                PaletteMode::Root => "Search for apps and commands...",
                PaletteMode::FileSearch => "Search files...",
                PaletteMode::ClipboardHistory => "Type to filter entries...",
                PaletteMode::CalculatorHistory => "Calculate or search history...",
                PaletteMode::EmojiPicker => "Search Emoji & Symbols...",
                PaletteMode::Settings | PaletteMode::SendFeedback => "",
            };
            let display_text = if self.query.is_empty() { placeholder } else { &self.query };
            let text_layout = ctx.text.layout(display_text, &search_style);
            let text_y = HEADER_HEIGHT * 0.5 + 2.0 - text_layout.size.y * 0.5;

            // Click-to-position cursor in the search bar
            let field_resp = ctx.interact(
                Id::new("header_query_field"),
                field_rect,
                header_rect,
                bar_layer,
                Sense::Click,
            );
            if field_resp.hovered {
                ctx.cursor = Cursor::Text;
            }
            if field_resp.clicked
                && let Some(pt) = ctx.input.pointer
            {
                let rel_x = (pt.x - field_x).max(0.0);
                let mut best_idx = 0usize;
                let mut best_dist = rel_x;
                for (bidx, ch) in self.query.char_indices() {
                    let end = bidx + ch.len_utf8();
                    let w = ctx.text.layout(&self.query[..end], &search_style).size.x;
                    let d = (w - rel_x).abs();
                    if d < best_dist {
                        best_dist = d;
                        best_idx = end;
                    }
                }
                self.query_cursor = best_idx;
                self.caret_blink_anchor = ctx.time;
            }

            let prefix_w = if self.query.is_empty() || self.query_cursor == 0 {
                0.0
            } else if self.query_cursor >= self.query.len() {
                text_layout.size.x + 1.0
            } else {
                ctx.text
                    .layout(&self.query[..self.query_cursor], &search_style)
                    .size
                    .x
            };
            let focused = ctx.input.focused;
            let popup_open = Self::any_popup_open(ctx) || self.modal.is_some();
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
                    let caret_x = field_x + prefix_w;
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
                    let lbl_style = TextStyle::new(13.0).weight(Weight::Medium);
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
                    let lbl_style = TextStyle::new(13.0).weight(Weight::Medium);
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
                        self.filter_search.clear();
                        self.popover_selected = FileSearchFilter::ALL
                            .iter()
                            .position(|&f| f == self.file_filter)
                            .unwrap_or(0);
                    }
                    if resp.hovered && !Self::any_popup_open(ctx) {
                        draw_shortcut_tooltip(
                            ctx,
                            filter_btn_rect,
                            "Filter",
                            &["Ctrl", "P"],
                            tokens,
                            self.settings.dark,
                            false,
                        );
                    }
                }
                PaletteMode::ClipboardHistory => {
                    let clip_filter_popup_id = Id::new(CLIP_FILTER_POPUP_KEY);
                    let lbl_style = TextStyle::new(13.0).weight(Weight::Medium);
                    let lbl = ctx.text.layout(self.clip_filter.title(), &lbl_style);
                    let btn_w = lbl.size.x + 48.0;
                    let btn_h = 28.0;
                    filter_btn_rect = rect(
                        screen.width() - 14.0 - btn_w,
                        right_y - btn_h * 0.5,
                        btn_w,
                        btn_h,
                    );
                    let resp = ctx.interact(
                        Id::new("header_clip_filter_btn"),
                        filter_btn_rect,
                        header_rect,
                        bar_layer,
                        Sense::Click,
                    );
                    if resp.hovered {
                        ctx.cursor = Cursor::Pointer;
                    }
                    let active_or_hover = resp.hovered || ctx.popup_open(clip_filter_popup_id);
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
                    let ic_x = filter_btn_rect.min.x + 14.0;
                    if self.clip_filter == ClipboardFilter::All {
                        for row_i in -1..=1 {
                            let y = right_y + row_i as f32 * 3.6;
                            p.fill(rect(ic_x - 5.5, y - 0.85, 1.7, 1.7), Corner::Capsule, ink);
                            p.line(vec2(ic_x - 2.0, y), vec2(ic_x + 5.0, y), 1.35, ink);
                        }
                    } else {
                        p.icon(vec2(ic_x, right_y), 14.0, self.clip_filter.icon(), ink);
                    }
                    p.text(
                        vec2(ic_x + 11.0, right_y - lbl.size.y * 0.5),
                        &lbl,
                        ink,
                    );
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
                        let next = !ctx.popup_open(clip_filter_popup_id);
                        Self::close_all_popups(ctx);
                        ctx.set_popup(clip_filter_popup_id, next);
                        self.filter_search.clear();
                        self.popover_selected = ClipboardFilter::ALL
                            .iter()
                            .position(|&f| f == self.clip_filter)
                            .unwrap_or(0);
                    }
                    if resp.hovered && !Self::any_popup_open(ctx) {
                        draw_shortcut_tooltip(
                            ctx,
                            filter_btn_rect,
                            "Filter",
                            &["Ctrl", "P"],
                            tokens,
                            self.settings.dark,
                            false,
                        );
                    }
                }
                PaletteMode::EmojiPicker => {
                    let emoji_filter_popup_id = Id::new(EMOJI_FILTER_POPUP_KEY);
                    let lbl_style = TextStyle::new(13.0).weight(Weight::Medium);
                    let lbl = ctx.text.layout(self.emoji_state.filter.title(), &lbl_style);
                    let btn_w = (lbl.size.x + 48.0).max(86.0);
                    let btn_h = 28.0;
                    filter_btn_rect = rect(
                        screen.width() - 14.0 - btn_w,
                        right_y - btn_h * 0.5,
                        btn_w,
                        btn_h,
                    );
                    let resp = ctx.interact(
                        Id::new("header_emoji_filter_btn"),
                        filter_btn_rect,
                        header_rect,
                        bar_layer,
                        Sense::Click,
                    );
                    if resp.hovered {
                        ctx.cursor = Cursor::Pointer;
                    }
                    let active_or_hover = resp.hovered || ctx.popup_open(emoji_filter_popup_id);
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
                    let ic_x = filter_btn_rect.min.x + 14.0;
                    if self.emoji_state.filter == EmojiCategory::All {
                        for row_i in -1..=1 {
                            let y = right_y + row_i as f32 * 3.6;
                            p.fill(rect(ic_x - 5.5, y - 0.85, 1.7, 1.7), Corner::Capsule, ink);
                            p.line(vec2(ic_x - 2.0, y), vec2(ic_x + 5.0, y), 1.35, ink);
                        }
                    } else {
                        p.icon(vec2(ic_x, right_y), 14.0, self.emoji_state.filter.icon(), ink);
                    }
                    p.text(
                        vec2(ic_x + 11.0, right_y - lbl.size.y * 0.5),
                        &lbl,
                        ink,
                    );
                    let chev_x = filter_btn_rect.max.x - 13.0;
                    p.line(vec2(chev_x - 3.2, right_y - 1.4), vec2(chev_x, right_y + 2.0), 1.3, ink);
                    p.line(vec2(chev_x, right_y + 2.0), vec2(chev_x + 3.2, right_y - 1.4), 1.3, ink);
                    if resp.clicked {
                        let next = !ctx.popup_open(emoji_filter_popup_id);
                        Self::close_all_popups(ctx);
                        ctx.set_popup(emoji_filter_popup_id, next);
                        self.filter_search.clear();
                        self.popover_selected = EmojiCategory::ALL
                            .iter()
                            .position(|&c| c == self.emoji_state.filter)
                            .unwrap_or(0);
                    }
                    if resp.hovered && !Self::any_popup_open(ctx) {
                        draw_shortcut_tooltip(
                            ctx,
                            filter_btn_rect,
                            "Filter",
                            &["Ctrl", "P"],
                            tokens,
                            self.settings.dark,
                            false,
                        );
                    }
                }
                PaletteMode::CalculatorHistory | PaletteMode::Settings | PaletteMode::SendFeedback => {}
            }
        }

        // --- 3. FLOATING LIQUID GLASS BOTTOM BAR ---
        let bar_y = screen.height() - BOTTOM_BAR_HEIGHT;
        let center_y = bar_y + BOTTOM_BAR_HEIGHT * 0.5 - 2.0;

        let menu_popup_id = Id::new(MENU_POPUP_KEY);
        let ext_menu_popup_id = Id::new(EXT_MENU_POPUP_KEY);
        let actions_popup_id = Id::new(ACTIONS_POPUP_KEY);
        let filter_popup_id = Id::new(FILTER_POPUP_KEY);
        let media_overflow_id = Id::new(MEDIA_OVERFLOW_POPUP_KEY);

        // Bottom-left control: Extension Pill (`Clipboard History` / `Calculator History` / `Search Files` / `Search Emoji & Symbols - <Name>`) or Root `=` Menu Button
        let is_ext_mode = matches!(
            self.mode,
            PaletteMode::ClipboardHistory
                | PaletteMode::CalculatorHistory
                | PaletteMode::FileSearch
                | PaletteMode::EmojiPicker
        );
        let ext_label: Cow<'static, str> = match self.mode {
            PaletteMode::ClipboardHistory => Cow::Borrowed("Clipboard History"),
            PaletteMode::CalculatorHistory => Cow::Borrowed("Calculator History"),
            PaletteMode::FileSearch => Cow::Borrowed("Search Files"),
            PaletteMode::EmojiPicker => {
                if let Some(idx) = self.emoji_state.selected_item_idx()
                    && let Some(item) = self.emoji_store.get(idx)
                {
                    Cow::Owned(format!(
                        "Search Emoji & Symbols - {}",
                        truncate_chars(&item.name, 26)
                    ))
                } else {
                    Cow::Borrowed("Search Emoji & Symbols")
                }
            }
            _ => Cow::Borrowed(""),
        };
        let ext_icon_key = match self.mode {
            PaletteMode::ClipboardHistory => "nucleo:ClipboardHistory",
            PaletteMode::CalculatorHistory => "nucleo:CalculatorHistory",
            PaletteMode::FileSearch => "nucleo:SearchFiles",
            PaletteMode::EmojiPicker => "nucleo:SearchEmoji",
            _ => "",
        };
        let ext_lbl_layout = is_ext_mode.then(|| {
            ctx.text
                .layout(ext_label.as_ref(), &TextStyle::new(13.0).weight(Weight::Medium))
        });

        let menu_btn_rect = if let Some(el) = &ext_lbl_layout {
            let pill_w = el.size.x + 44.0;
            rect(12.0, center_y - MENU_BUTTON_SIZE * 0.5, pill_w, MENU_BUTTON_SIZE)
        } else {
            Rect::from_center_size(
                vec2(12.0 + MENU_BUTTON_SIZE * 0.5, center_y),
                vec2(MENU_BUTTON_SIZE, MENU_BUTTON_SIZE),
            )
        };
        let menu_resp = ctx.interact(
            Id::new(if is_ext_mode { "footer_ext_pill" } else { "footer_menu_btn" }),
            menu_btn_rect,
            screen,
            bar_layer,
            Sense::Click,
        );
        if menu_resp.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        if menu_resp.clicked {
            let target_pop = if is_ext_mode { ext_menu_popup_id } else { menu_popup_id };
            let next = !ctx.popup_open(target_pop);
            Self::close_all_popups(ctx);
            ctx.set_popup(target_pop, next);
            self.filter_search.clear();
            self.popover_selected = 0;
        }
        if is_ext_mode && menu_resp.hovered && !Self::any_popup_open(ctx) {
            draw_shortcut_tooltip(
                ctx,
                menu_btn_rect,
                "Command Menu",
                &[],
                tokens,
                self.settings.dark,
                true,
            );
        }
        {
            let gel = PressEffect::update(ctx, &menu_resp, 1.0);
            let active_pop = if is_ext_mode { ext_menu_popup_id } else { menu_popup_id };
            let pop_t = popup_progress(ctx, active_pop);
            let fade = if is_ext_mode { 1.0 - popup_presence(pop_t) * 0.35 } else { 1.0 - popup_presence(pop_t) };
            if fade > 0.01 {
                let mut g = Glass::new(gel.rect, tokens.capsule_corner(), tokens.floating_glass());
                g.darkness = if self.settings.dark { 1.0 } else { 0.0 };
                ctx.prepare_glass(Id::new("glass_menu_btn"), &mut g, false);
                gel.apply(&mut g);
                g.presence = fade;
                let ext_img = self.gpu_icons.get(ext_icon_key).copied();
                let mut p = ctx.painter(bar_layer, screen);
                tokens.draw_glass_surface(&mut p, &g, gel.rect, tokens.capsule_corner());

                if let Some(el) = &ext_lbl_layout {
                    let ir = rect(gel.rect.min.x + 8.0, gel.rect.center().y - 10.0, 20.0, 20.0);
                    if let Some(img_id) = ext_img {
                        p.image(
                            ir,
                            Corner::Radius(5.0),
                            img_id,
                            Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                            Color::WHITE.fade(fade),
                        );
                    }
                    p.text(
                        vec2(ir.max.x + 8.0, gel.rect.center().y - el.size.y * 0.5),
                        el,
                        tokens.text_secondary().fade(fade),
                    );
                } else {
                    let brand_key = if self.settings.dark { "brand:mark_dark" } else { "brand:mark_light" };
                    if let Some(&img_id) = self.gpu_icons.get(brand_key) {
                        let s = 18.0 * gel.scale;
                        let ir = Rect::from_center_size(gel.rect.center(), vec2(s, s));
                        p.image(
                            ir,
                            Corner::Radius(2.0),
                            img_id,
                            Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                            Color::WHITE.fade(fade),
                        );
                    } else {
                        let c = tokens.text_primary().fade(fade);
                        let cx = gel.rect.center().x;
                        let cy = gel.rect.center().y;
                        let half_w = 5.5 * gel.scale;
                        let dy = 2.4 * gel.scale;
                        p.line(vec2(cx - half_w, cy - dy), vec2(cx + half_w, cy - dy), 1.5, c);
                        p.line(vec2(cx - half_w, cy + dy), vec2(cx + half_w, cy + dy), 1.5, c);
                    }
                }
            }
        }

        let primary_label = self.primary_action_label();
        let has_primary = !primary_label.is_empty();
        let lbl_style = TextStyle::new(13.0).weight(Weight::Medium);
        let primary_l = has_primary.then(|| ctx.text.layout(primary_label.as_ref(), &lbl_style));
        let actions_l = ctx.text.layout("Actions", &lbl_style);

        let primary_btn_w = primary_l.as_ref().map(|l| l.size.x + 44.0).unwrap_or(0.0);
        let actions_btn_w = actions_l.size.x + 74.0;
        let capsule_h = 36.0;
        let capsule_pad = 4.0;
        let sep_gap = if has_primary { 4.0 } else { 0.0 };
        let capsule_w = primary_btn_w + actions_btn_w + capsule_pad * 2.0 + sep_gap;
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
        let actions_btn_rect = if has_primary {
            rect(
                primary_btn_rect.max.x + 4.0,
                capsule_rect.min.y + capsule_pad,
                actions_btn_w,
                capsule_h - capsule_pad * 2.0,
            )
        } else {
            rect(
                capsule_rect.min.x + capsule_pad,
                capsule_rect.min.y + capsule_pad,
                actions_btn_w,
                capsule_h - capsule_pad * 2.0,
            )
        };

        let primary_resp = has_primary.then(|| {
            ctx.interact(
                Id::new("footer_primary_btn"),
                primary_btn_rect,
                screen,
                bar_layer,
                Sense::Click,
            )
        });
        let actions_resp = ctx.interact(
            Id::new("footer_actions_btn"),
            actions_btn_rect,
            screen,
            bar_layer,
            Sense::Click,
        );
        let p_hov = primary_resp.as_ref().is_some_and(|r| r.hovered);
        let p_held = primary_resp.as_ref().is_some_and(|r| r.held);
        let p_pressed = primary_resp.as_ref().is_some_and(|r| r.pressed);
        let p_released = primary_resp.as_ref().is_some_and(|r| r.released);
        let p_clicked = primary_resp.as_ref().is_some_and(|r| r.clicked);
        let p_delta = primary_resp.as_ref().map(|r| r.delta).unwrap_or(Vec2::ZERO);
        let p_ptr = primary_resp.as_ref().and_then(|r| r.pointer);

        if p_hov || actions_resp.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        if p_clicked {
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
            hovered: p_hov || actions_resp.hovered,
            held: p_held || actions_resp.held,
            pressed: p_pressed || actions_resp.pressed,
            released: p_released || actions_resp.released,
            clicked: false,
            double_clicked: false,
            secondary_clicked: false,
            focused: false,
            changed: false,
            delta: if p_held { p_delta } else { actions_resp.delta },
            pointer: p_ptr.or(actions_resp.pointer),
        };
        let cap_gel = PressEffect::update(ctx, &capsule_resp, 1.0);
        let primary_hover = primary_resp
            .as_ref()
            .map(|r| ctx.animate_bool(r.id, r.hovered, Tuning::SNAP))
            .unwrap_or(0.0);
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
            tokens.draw_glass_surface(&mut p, &g, cap_gel.rect, tokens.capsule_corner());

            if has_primary && primary_hover > 0.01 {
                p.fill(draw_primary, tokens.capsule_corner(), tokens.row_hover().fade(primary_hover));
            }
            if actions_hover > 0.01 {
                p.fill(
                    draw_actions,
                    tokens.capsule_corner(),
                    tokens.selection().fade(actions_hover * 0.85),
                );
            }

            if let Some(pl) = &primary_l {
                p.text_scaled(
                    vec2(draw_primary.min.x + 11.0, draw_primary.center().y - pl.size.y * 0.5),
                    pl,
                    tokens.text_primary().fade(capsule_fade),
                    cap_gel.scale,
                    cap_gel.rect.center(),
                );
            }
            p.text_scaled(
                vec2(draw_actions.min.x + 9.0, draw_actions.center().y - actions_l.size.y * 0.5),
                &actions_l,
                tokens.text_secondary().fade(capsule_fade),
                cap_gel.scale,
                cap_gel.rect.center(),
            );
        }
        if has_primary {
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
        }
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
        if self.preview_fullscreen
            && matches!(self.mode, PaletteMode::FileSearch | PaletteMode::ClipboardHistory)
        {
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
            } else if let Some(&(img_id, iw, ih, _)) = self.gpu_media_frames.first() {
                let fitted = fit_aspect(media_box, iw as f32, ih as f32);
                let corner = if self.gpu_media_transparent {
                    Corner::Radius(0.0)
                } else {
                    Corner::Radius(12.0)
                };
                let mut p = ctx.painter(fs_layer, fs_rect);
                p.image(
                    fitted,
                    corner,
                    img_id,
                    Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                    Color::WHITE,
                );
            }

            {
                let mut g = Glass::new(close_r, Corner::Capsule, tokens.floating_glass());
                g.darkness = if self.settings.dark { 1.0 } else { 0.0 };
                ctx.prepare_glass(Id::new("glass_fs_close"), &mut g, false);
                let mut p = ctx.painter(fs_layer, fs_rect);
                tokens.draw_glass_surface(&mut p, &g, close_r, Corner::Capsule);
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
        let action_header = if self.mode == PaletteMode::EmojiPicker {
            self.emoji_state
                .selected_item_idx()
                .and_then(|idx| self.emoji_store.get(idx))
                .map(|it| truncate_chars(&it.name, 36))
                .unwrap_or_else(|| "Search Emoji & Symbols".into())
        } else {
            self.items
                .get(self.selected)
                .map(|i| truncate_chars(&i.title, 36))
                .unwrap_or_default()
        };
        let action_query = self.action_search.clone();
        let mut action_scroll = self.action_scroll;
        let mut action_scrolled = false;
        let caret_on = ((ctx.time - self.caret_blink_anchor) % 1.06) < 0.56;
        popup(ctx, actions_popup_id, actions_btn_rect, 332.0, |ui| {
            // Optional subtle selected-item header
            if !action_header.is_empty() {
                let hr = ui.allocate(vec2(ui.available_width(), 24.0));
                let hl = ui.layout_text(&action_header, &TextStyle::new(12.0).weight(Weight::Medium));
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
            let sr = ui.allocate(vec2(ui.available_width(), 32.0));
            let s_style = TextStyle::new(13.0).weight(Weight::Medium);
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

        let filter_query = self.filter_search.clone();
        let ext_actions = self.ext_menu_actions();
        if is_ext_mode {
            let ext_section_title = match self.mode {
                PaletteMode::ClipboardHistory => "Clipboard History",
                PaletteMode::CalculatorHistory => "Calculator History",
                PaletteMode::EmojiPicker => "Emoji & Symbols",
                _ => "File Search",
            };
            popup(ctx, ext_menu_popup_id, menu_btn_rect, 290.0, |ui| {
                let hr = ui.allocate(vec2(ui.available_width(), 22.0));
                let hl = ui.layout_text(ext_section_title, &TextStyle::new(12.0).weight(Weight::Medium));
                ui.painter().text(
                    vec2(hr.min.x + 12.0, hr.center().y - hl.size.y * 0.5),
                    &hl,
                    tokens.text_tertiary(),
                );
                for (i, act) in ext_actions.iter().enumerate() {
                    if act.starts_section {
                        draw_popup_divider(ui, tokens);
                        let fr = ui.allocate(vec2(ui.available_width(), 22.0));
                        let fl = ui.layout_text("Feedback", &TextStyle::new(12.0).weight(Weight::Medium));
                        ui.painter().text(
                            vec2(fr.min.x + 12.0, fr.center().y - fl.size.y * 0.5),
                            &fl,
                            tokens.text_tertiary(),
                        );
                    }
                    if draw_popup_row(ui, act, i == sel_idx, hover_armed, tokens) {
                        chosen_effect = Some(act.effect.clone());
                    }
                }
                draw_popup_divider(ui, tokens);
                draw_popup_search_row(ui, &filter_query, "Search for actions...", caret_on, tokens);
            });
        }

        let filter_actions = self.filter_menu_actions();
        if self.mode == PaletteMode::FileSearch {
            popup(ctx, filter_popup_id, filter_btn_rect, 214.0, |ui| {
                draw_popup_search_row(ui, &filter_query, "Search...", caret_on, tokens);
                draw_popup_divider(ui, tokens);
                for (i, act) in filter_actions.iter().enumerate() {
                    if draw_popup_row(ui, act, i == sel_idx, hover_armed, tokens) {
                        chosen_effect = Some(act.effect.clone());
                    }
                }
            });
        }

        let clip_filter_popup_id = Id::new(CLIP_FILTER_POPUP_KEY);
        let clip_filter_actions = self.clip_filter_menu_actions();
        if self.mode == PaletteMode::ClipboardHistory {
            popup(ctx, clip_filter_popup_id, filter_btn_rect, 218.0, |ui| {
                draw_popup_search_row(ui, &filter_query, "Search...", caret_on, tokens);
                draw_popup_divider(ui, tokens);
                for (i, act) in clip_filter_actions.iter().enumerate() {
                    if act.starts_section && i > 0 {
                        draw_popup_divider(ui, tokens);
                    }
                    if draw_popup_row(ui, act, i == sel_idx, hover_armed, tokens) {
                        chosen_effect = Some(act.effect.clone());
                    }
                }
            });
        }

        let emoji_filter_popup_id = Id::new(EMOJI_FILTER_POPUP_KEY);
        let emoji_filter_actions = self.emoji_filter_menu_actions();
        if self.mode == PaletteMode::EmojiPicker {
            popup(ctx, emoji_filter_popup_id, filter_btn_rect, 232.0, |ui| {
                draw_popup_search_row(ui, &filter_query, "Search...", caret_on, tokens);
                draw_popup_divider(ui, tokens);
                let scroll_h = ((emoji_filter_actions.len() as f32 * 32.0) + 16.0).min(310.0);
                ScrollArea::new().id("emoji_filter_scroll").height(scroll_h).show(ui, |ui| {
                    for (i, act) in emoji_filter_actions.iter().enumerate() {
                        if act.starts_section && i > 0 {
                            draw_popup_divider(ui, tokens);
                        }
                        if draw_popup_row(ui, act, i == sel_idx, hover_armed, tokens) {
                            chosen_effect = Some(act.effect.clone());
                        }
                    }
                });
            });
        }

        if self.mode == PaletteMode::EmojiPicker
            && self.emoji_state.skin_tone_for.is_some()
            && let EmojiSubViewOutcome::PickedSkinTone { item_idx, tone } = draw_skin_tone_overlay(
                ctx,
                &mut self.emoji_state,
                &self.emoji_store,
                &self.emoji_raster,
                &mut self.gpu_emojis,
                tokens,
                self.settings.dark,
            )
        {
            chosen_effect = Some(ActionEffect::PasteEmoji {
                item_idx,
                keep_open: false,
                tone_override: Some(tone),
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

        // --- 4b. INLINE LIQUID GLASS MODAL (Rename / Edit / Delete Recent / Confirm Delete All) ---
        if let Some(modal) = self.modal.clone() {
            let m_layer = ctx.layer(Id::new("clipboard_modal_overlay"), Order::Modal);
            ctx.interact(Id::new("modal_scrim_block"), screen, screen, m_layer, Sense::Hover);
            {
                let mut p = ctx.painter(m_layer, screen);
                p.fill(
                    screen,
                    Corner::Radius(0.0),
                    if self.settings.dark { Color::black(0.54) } else { Color::black(0.24) },
                );
            }

            let card_w = 390.0;
            let card_h = match &modal {
                ClipboardModal::DeleteRecent { .. } => 216.0,
                ClipboardModal::ConfirmDeleteAll => 154.0,
                _ => 168.0,
            };
            let card_r = Rect::from_center_size(screen.center(), vec2(card_w, card_h));
            let mut g = Glass::new(card_r, tokens.card_corner(), tokens.floating_glass());
            g.darkness = if self.settings.dark { 1.0 } else { 0.0 };
            ctx.prepare_glass(Id::new("glass_clip_modal"), &mut g, false);

            let title_style = TextStyle::new(15.0).weight(Weight::Semibold);
            let body_style = TextStyle::new(13.0).weight(Weight::Regular);
            let btn_style = TextStyle::new(13.0).weight(Weight::Medium);

            match modal {
                ClipboardModal::Rename { entry_id, draft }
                | ClipboardModal::EditText { entry_id, draft } => {
                    let is_rename = matches!(self.modal, Some(ClipboardModal::Rename { .. }));
                    let title_l = ctx.text.layout(
                        if is_rename { "Rename Entry" } else { "Edit Entry" },
                        &title_style,
                    );
                    let input_r = rect(card_r.min.x + 18.0, card_r.min.y + 54.0, card_w - 36.0, 40.0);
                    let disp = if draft.is_empty() {
                        if is_rename { "Enter display name..." } else { "Enter text..." }
                    } else {
                        &draft
                    };
                    let input_disp = truncate_to_width(ctx, disp, &body_style, input_r.width() - 24.0);
                    let input_l = ctx.text.layout(&input_disp, &body_style);
                    let cancel_r = rect(card_r.max.x - 178.0, card_r.max.y - 46.0, 74.0, 30.0);
                    let save_r = rect(card_r.max.x - 96.0, card_r.max.y - 46.0, 78.0, 30.0);
                    let cancel_l = ctx.text.layout("Cancel", &btn_style);
                    let save_l = ctx.text.layout("Save", &btn_style);

                    let c_resp = ctx.interact(Id::new("modal_cancel"), cancel_r, screen, m_layer, Sense::Click);
                    let s_resp = ctx.interact(Id::new("modal_save"), save_r, screen, m_layer, Sense::Click);
                    if c_resp.hovered || s_resp.hovered {
                        ctx.cursor = Cursor::Pointer;
                    }
                    let blink = ((ctx.time - self.caret_blink_anchor) % 1.06) < 0.56;

                    {
                        let mut p = ctx.painter(m_layer, screen);
                        tokens.draw_glass_surface(&mut p, &g, card_r, tokens.card_corner());
                        p.text(vec2(card_r.min.x + 18.0, card_r.min.y + 18.0), &title_l, tokens.text_primary());
                        p.fill(input_r, tokens.row_corner(), tokens.control_surface());
                        p.stroke(input_r, tokens.row_corner(), 1.0, tokens.border());
                        let tx = input_r.min.x + 12.0;
                        let ty = input_r.center().y - input_l.size.y * 0.5;
                        p.text(
                            vec2(tx, ty),
                            &input_l,
                            if draft.is_empty() { tokens.text_tertiary() } else { tokens.text_primary() },
                        );
                        if blink {
                            let cx = if draft.is_empty() { tx } else { tx + input_l.size.x + 1.5 };
                            p.fill(rect(cx, ty + 1.5, 1.6, input_l.size.y - 3.0), Corner::Radius(0.8), tokens.text_primary());
                        }
                        p.fill(cancel_r, tokens.row_corner(), if c_resp.hovered { tokens.selection() } else { tokens.control_surface() });
                        p.text_centered(cancel_r, &cancel_l, tokens.text_secondary(), 1.0);
                        p.fill(save_r, tokens.row_corner(), Color::hex(0x3B82F6).fade(if s_resp.hovered { 0.95 } else { 0.82 }));
                        p.text_centered(save_r, &save_l, Color::WHITE, 1.0);
                    }
                    ctx.request_repaint_after(Duration::from_millis(530));
                    if c_resp.clicked {
                        self.modal = None;
                    } else if s_resp.clicked {
                        if is_rename {
                            self.clipboard.rename_entry(entry_id, draft);
                            self.last_query_key.push('!');
                            self.show_toast("Renamed entry", Icon::Check, ctx.time);
                        } else if !draft.trim().is_empty() {
                            self.clipboard.edit_text(entry_id, draft);
                            self.last_query_key.push('!');
                            self.show_toast("Updated entry", Icon::Check, ctx.time);
                        }
                        self.modal = None;
                    }
                }
                ClipboardModal::DeleteRecent { selected } => {
                    let title_l = ctx.text.layout("Delete Recent Entries", &title_style);
                    let opts: [(&str, u64); 3] = [
                        ("Last 15 Minutes", 15 * 60),
                        ("Last Hour", 60 * 60),
                        ("Last 24 Hours", 24 * 60 * 60),
                    ];
                    let opt_layouts: Vec<_> = opts.iter().map(|(lbl, _)| ctx.text.layout(lbl, &btn_style)).collect();
                    let mut chosen_secs: Option<u64> = None;
                    let mut row_resps = Vec::new();
                    for (i, _) in opts.iter().enumerate() {
                        let rr = rect(card_r.min.x + 14.0, card_r.min.y + 52.0 + i as f32 * 38.0, card_w - 28.0, 34.0);
                        let resp = ctx.interact(Id::new(("del_rec_opt", i)), rr, screen, m_layer, Sense::Click);
                        if resp.hovered {
                            ctx.cursor = Cursor::Pointer;
                        }
                        if resp.clicked {
                            chosen_secs = Some(opts[i].1);
                        }
                        row_resps.push((rr, resp.hovered));
                    }
                    let cancel_r = rect(card_r.max.x - 96.0, card_r.max.y - 42.0, 78.0, 28.0);
                    let cancel_l = ctx.text.layout("Cancel", &btn_style);
                    let c_resp = ctx.interact(Id::new("del_rec_cancel"), cancel_r, screen, m_layer, Sense::Click);
                    if c_resp.hovered {
                        ctx.cursor = Cursor::Pointer;
                    }
                    {
                        let mut p = ctx.painter(m_layer, screen);
                        tokens.draw_glass_surface(&mut p, &g, card_r, tokens.card_corner());
                        p.text(vec2(card_r.min.x + 18.0, card_r.min.y + 18.0), &title_l, tokens.text_primary());
                        for (i, ((rr, hov), ol)) in row_resps.iter().zip(&opt_layouts).enumerate() {
                            if i == selected || *hov {
                                p.fill(*rr, tokens.row_corner(), tokens.selection());
                            }
                            p.icon(vec2(rr.min.x + 16.0, rr.center().y), 15.0, Icon::Trash, Color::RED);
                            p.text(vec2(rr.min.x + 34.0, rr.center().y - ol.size.y * 0.5), ol, tokens.text_primary());
                        }
                        p.fill(cancel_r, tokens.row_corner(), if c_resp.hovered { tokens.selection() } else { tokens.control_surface() });
                        p.text_centered(cancel_r, &cancel_l, tokens.text_secondary(), 1.0);
                    }
                    if c_resp.clicked {
                        self.modal = None;
                    } else if let Some(secs) = chosen_secs {
                        let n = self.clipboard.delete_recent_secs(secs);
                        self.last_query_key.push('!');
                        self.modal = None;
                        self.show_toast(
                            if n == 1 { "Deleted 1 entry".to_string() } else { format!("Deleted {n} entries") },
                            Icon::Trash,
                            ctx.time,
                        );
                    }
                }
                ClipboardModal::ConfirmDeleteAll => {
                    let title_l = ctx.text.layout("Delete All Unpinned Entries?", &title_style);
                    let desc_l = ctx.text.layout(
                        "Pinned items will stay safe. This action cannot be undone.",
                        &body_style.wrap(card_w - 36.0),
                    );
                    let cancel_r = rect(card_r.max.x - 196.0, card_r.max.y - 46.0, 78.0, 30.0);
                    let del_r = rect(card_r.max.x - 110.0, card_r.max.y - 46.0, 92.0, 30.0);
                    let cancel_l = ctx.text.layout("Cancel", &btn_style);
                    let del_l = ctx.text.layout("Delete All", &btn_style);
                    let c_resp = ctx.interact(Id::new("del_all_cancel"), cancel_r, screen, m_layer, Sense::Click);
                    let d_resp = ctx.interact(Id::new("del_all_confirm"), del_r, screen, m_layer, Sense::Click);
                    if c_resp.hovered || d_resp.hovered {
                        ctx.cursor = Cursor::Pointer;
                    }
                    {
                        let mut p = ctx.painter(m_layer, screen);
                        tokens.draw_glass_surface(&mut p, &g, card_r, tokens.card_corner());
                        p.text(vec2(card_r.min.x + 18.0, card_r.min.y + 18.0), &title_l, tokens.text_primary());
                        p.text(vec2(card_r.min.x + 18.0, card_r.min.y + 48.0), &desc_l, tokens.text_secondary());
                        p.fill(cancel_r, tokens.row_corner(), if c_resp.hovered { tokens.selection() } else { tokens.control_surface() });
                        p.text_centered(cancel_r, &cancel_l, tokens.text_secondary(), 1.0);
                        p.fill(del_r, tokens.row_corner(), Color::hex(0xEF4444).fade(if d_resp.hovered { 0.95 } else { 0.82 }));
                        p.text_centered(del_r, &del_l, Color::WHITE, 1.0);
                    }
                    if c_resp.clicked {
                        self.modal = None;
                    } else if d_resp.clicked {
                        self.modal = None;
                        self.execute_action(ActionEffect::ClearUnpinnedClipboard, ctx);
                    }
                }
            }
        }

        // --- 5. RAYCAST-STYLE EMERALD-GLOW CONFIRMATION HUD PILL ---
        self.draw_toast_hud(ctx, tokens, center_y);
    }
}

impl AtlasApp {
    fn draw_toast_hud(&mut self, ctx: &mut Context, tokens: PaletteTokens, center_y: f32) {
        let screen = ctx.screen;
        if let Some(hud) = &self.toast {
            if ctx.time >= hud.until {
                self.toast = None;
            } else {
                let toast_layer = ctx.layer(Id::new("palette_toast"), Order::Toast);
                let style = TextStyle::new(13.0).weight(Weight::Medium);
                let max_text_w = (screen.width() - 68.0).max(80.0);
                let mut lbl = ctx.text.layout(&hud.message, &style);
                if lbl.size.x > max_text_w {
                    let chars: Vec<char> = hud.message.chars().collect();
                    let mut lo = 1usize;
                    let mut hi = chars.len();
                    while lo <= hi {
                        let mid = (lo + hi) / 2;
                        let cand = format!("{}…", chars[..mid].iter().collect::<String>().trim_end());
                        let laid = ctx.text.layout(&cand, &style);
                        if laid.size.x <= max_text_w {
                            lbl = laid;
                            lo = mid + 1;
                        } else if mid == 0 {
                            break;
                        } else {
                            hi = mid - 1;
                        }
                    }
                }
                let toast_img = hud
                    .icon_key
                    .as_ref()
                    .and_then(|k| self.gpu_icons.get(k).copied());
                let leading_w = if toast_img.is_some() { 34.0 } else { 30.0 };
                let pill_w = (lbl.size.x + leading_w + 16.0).min(screen.width() - 24.0);
                let pill_h = if toast_img.is_some() { 38.0 } else { 34.0 };
                let pill_r =
                    Rect::from_center_size(vec2(screen.center().x, center_y), vec2(pill_w, pill_h));
                let corner = if toast_img.is_some() {
                    Corner::Radius(10.0)
                } else {
                    tokens.capsule_corner()
                };
                let mut g = Glass::new(pill_r, corner, tokens.floating_glass());
                g.darkness = if self.settings.dark { 1.0 } else { 0.0 };
                ctx.prepare_glass(Id::new("glass_toast"), &mut g, false);
                let mut p = ctx.painter(toast_layer, screen);
                tokens.draw_glass_surface(&mut p, &g, pill_r, corner);
                // Subtle accent wash + Raycast-style status icon or glowing dot
                p.fill(pill_r, corner, hud.accent.fade(if toast_img.is_some() { 0.20 } else { 0.14 }));
                p.stroke(pill_r, corner, 0.9, hud.accent.fade(0.38));
                if let Some(img_id) = toast_img {
                    let ir = Rect::from_center_size(
                        vec2(pill_r.min.x + 19.0, pill_r.center().y),
                        vec2(18.0, 18.0),
                    );
                    p.image(
                        ir,
                        Corner::Radius(4.0),
                        img_id,
                        Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                        Color::WHITE,
                    );
                } else {
                    let dot_c = vec2(pill_r.min.x + 17.0, pill_r.center().y);
                    p.fill(Rect::from_center_size(dot_c, vec2(12.0, 12.0)), Corner::Capsule, hud.accent.fade(0.28));
                    p.fill(Rect::from_center_size(dot_c, vec2(6.5, 6.5)), Corner::Capsule, hud.accent);
                }
                p.text(
                    vec2(pill_r.min.x + leading_w, pill_r.center().y - lbl.size.y * 0.5),
                    &lbl,
                    tokens.text_primary(),
                );
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
    }
}

fn calc_expr_font_size(chars: usize) -> f32 {
    if chars <= 14 {
        24.0
    } else if chars <= 22 {
        20.0
    } else if chars <= 34 {
        16.5
    } else {
        14.5
    }
}

fn calc_ans_font_size(chars: usize) -> f32 {
    if chars <= 14 {
        25.0
    } else if chars <= 22 {
        21.0
    } else if chars <= 34 {
        17.5
    } else {
        15.0
    }
}

fn draw_calc_arrow(p: &mut Painter, center: Vec2, col: Color) {
    p.line(vec2(center.x - 8.5, center.y), vec2(center.x + 8.5, center.y), 1.6, col);
    p.line(vec2(center.x + 3.5, center.y - 4.8), vec2(center.x + 8.5, center.y), 1.6, col);
    p.line(vec2(center.x + 3.5, center.y + 4.8), vec2(center.x + 8.5, center.y), 1.6, col);
}

fn draw_calc_badge(
    p: &mut Painter,
    center: Vec2,
    layout: &std::rc::Rc<rust_glass::text::TextLayout>,
    tokens: PaletteTokens,
) -> Rect {
    let w = (layout.size.x + 16.0).max(32.0);
    let h = (layout.size.y + 6.0).max(20.0);
    let r = Rect::from_center_size(center, vec2(w, h));
    let bg = if tokens.dark {
        Color::rgba(0.0, 0.0, 0.0, 0.28)
    } else {
        Color::rgba(0.0, 0.0, 0.0, 0.06)
    };
    p.fill(r, Corner::Radius(5.5), bg);
    p.stroke(r, Corner::Radius(5.5), 0.8, tokens.border().fade(0.65));
    p.text_centered(r, layout, tokens.text_secondary(), 1.0);
    r
}

fn draw_calc_checkerboard(p: &mut Painter, r: Rect) {
    let cell = 8.0;
    let inner = r.shrink(1.0);
    let c_light = Color::rgba(0.86, 0.86, 0.88, 0.45);
    let c_dark = Color::rgba(0.45, 0.45, 0.48, 0.45);
    p.fill(r, Corner::Radius(9.0), c_dark);
    let cols = (inner.width() / cell).ceil() as usize;
    let rows = (inner.height() / cell).ceil() as usize;
    for ry in 0..rows {
        for rx in 0..cols {
            if (rx + ry) % 2 == 1 {
                continue;
            }
            if (rx == 0 || rx + 1 == cols) && (ry == 0 || ry + 1 == rows) {
                continue;
            }
            let x0 = inner.min.x + rx as f32 * cell;
            let y0 = inner.min.y + ry as f32 * cell;
            let cw = (inner.max.x - x0).min(cell);
            let ch = (inner.max.y - y0).min(cell);
            p.fill(rect(x0, y0, cw, ch), Corner::Radius(0.0), c_light);
        }
    }
}

fn layout_calc_expr_spans(
    ctx: &mut Context,
    text: &str,
    size: f32,
    syntax_highlight: bool,
    tokens: PaletteTokens,
) -> (Vec<(std::rc::Rc<rust_glass::text::TextLayout>, Color)>, f32) {
    if !syntax_highlight {
        let l = ctx.text.layout(text, &TextStyle::new(size).weight(Weight::Semibold));
        let w = l.size.x;
        return (vec![(l, tokens.text_primary())], w);
    }
    let spans = calculator::highlight_spans(text);
    let mut out = Vec::with_capacity(spans.len());
    let mut total_w = 0.0_f32;
    for sp in spans {
        let (weight, col) = match sp.kind {
            CalcTokenKind::Primary | CalcTokenKind::Number | CalcTokenKind::Unit => {
                (Weight::Semibold, tokens.text_primary())
            }
            CalcTokenKind::Function => (
                Weight::Semibold,
                if tokens.dark { Color::hex(0x93C5FD) } else { Color::hex(0x2563EB) },
            ),
            CalcTokenKind::Operator | CalcTokenKind::Keyword | CalcTokenKind::Paren => (
                Weight::Medium,
                if tokens.dark {
                    Color::rgba(0.60, 0.70, 0.84, 0.78)
                } else {
                    Color::rgba(0.26, 0.34, 0.48, 0.72)
                },
            ),
        };
        let l = ctx.text.layout(&sp.text, &TextStyle::new(size).weight(weight));
        total_w += l.size.x;
        out.push((l, col));
    }
    (out, total_w)
}

fn item_row_height(item: &PaletteItem) -> f32 {
    match &item.kind {
        PaletteItemKind::Calculator(calc) if matches!(calc.kind, CalcKind::Stock { .. }) => {
            STOCK_CARD_HEIGHT
        }
        PaletteItemKind::Calculator(_) => CALC_CARD_HEIGHT,
        _ => ROW_HEIGHT,
    }
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    if i >= s.len() {
        return s.len();
    }
    i += 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn prev_word_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 {
        let p = prev_char_boundary(s, i);
        let ch = s[p..i].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() {
            break;
        }
        i = p;
    }
    while i > 0 {
        let p = prev_char_boundary(s, i);
        let ch = s[p..i].chars().next().unwrap_or(' ');
        if ch.is_whitespace() {
            break;
        }
        i = p;
    }
    i
}

fn next_word_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i < s.len() {
        let n = next_char_boundary(s, i);
        let ch = s[i..n].chars().next().unwrap_or(' ');
        if ch.is_whitespace() {
            break;
        }
        i = n;
    }
    while i < s.len() {
        let n = next_char_boundary(s, i);
        let ch = s[i..n].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() {
            break;
        }
        i = n;
    }
    i
}

fn draw_floating_tooltip(
    ctx: &mut Context,
    anchor: Rect,
    text: &str,
    tokens: PaletteTokens,
    dark: bool,
) {
    let screen = ctx.screen;
    let tip_layer = ctx.layer(Id::new("palette_tooltip"), Order::Popup);
    let style = TextStyle::new(11.0).weight(Weight::Medium);
    let max_w = (screen.width() - 36.0).max(80.0);
    let fitted = truncate_to_width(ctx, text, &style, max_w);
    let lbl = ctx.text.layout(&fitted, &style);
    let tip_w = lbl.size.x + 16.0;
    let tip_h = 24.0;
    let tx = (anchor.center().x - tip_w * 0.5).clamp(10.0, (screen.width() - tip_w - 10.0).max(10.0));
    let mut ty = anchor.min.y - tip_h - 6.0;
    if ty < 8.0 {
        ty = (anchor.max.y + 6.0).min(screen.height() - tip_h - 8.0);
    }
    let tr = rect(tx, ty, tip_w, tip_h);
    let bg = if dark {
        Color::rgba(0.14, 0.15, 0.17, 0.96)
    } else {
        Color::rgba(0.98, 0.98, 0.99, 0.97)
    };
    let mut p = ctx.painter(tip_layer, screen);
    p.fill(tr, Corner::Radius(6.5), bg);
    p.stroke(tr, Corner::Radius(6.5), 1.0, tokens.border());
    p.text_centered(tr, &lbl, tokens.text_primary(), 1.0);
}

fn format_stock_currency(amount: f64, currency: &str) -> String {
    let formatted = calculator::format_number(amount, 2);
    match currency {
        "USD" => format!("${formatted}"),
        "EUR" => format!("€{formatted}"),
        "GBP" => format!("£{formatted}"),
        "INR" => format!("₹{formatted}"),
        "JPY" => format!("¥{}", calculator::format_number(amount, 0)),
        other => format!("{formatted} {other}"),
    }
}

fn unix_to_ymd_hms(ts: i64) -> (i32, u32, u32, u32, u32, u32) {
    let days = ts.div_euclid(86_400);
    let secs = ts.rem_euclid(86_400) as u32;
    let hour = secs / 3600;
    let min = (secs % 3600) / 60;
    let weekday = ((days + 4).rem_euclid(7)) as u32; // 0 = Sun .. 6 = Sat
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
    (year, m as u32, d as u32, hour, min, weekday)
}

fn format_stock_axis_ts(ts: i64, range: StockRange) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let (_, m, d, h, min, wd) = unix_to_ymd_hms(ts);
    match range {
        StockRange::Day1 => format!("{h:02}:{min:02}"),
        StockRange::Week1 => DAYS[(wd as usize) % 7].to_string(),
        StockRange::Month1 => format!("{} {d}", MONTHS[((m.saturating_sub(1)) as usize) % 12]),
        StockRange::Year1 => MONTHS[((m.saturating_sub(1)) as usize) % 12].to_string(),
    }
}

fn format_stock_tooltip_ts(ts: i64, range: StockRange) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (y, m, d, h, min, _) = unix_to_ymd_hms(ts);
    let mon = MONTHS[((m.saturating_sub(1)) as usize) % 12];
    match range {
        StockRange::Day1 | StockRange::Week1 => format!("{mon} {d}, {h:02}:{min:02} UTC"),
        StockRange::Month1 | StockRange::Year1 => format!("{mon} {d}, {y}"),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_stock_card(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    mask: u32,
    r: Rect,
    bg: Color,
    border: Color,
    symbol: &str,
    company: &str,
    exchange: &str,
    price: f64,
    prev_close: f64,
    change_pct: f64,
    currency: &str,
    range: StockRange,
    points: &[(i64, f64)],
    freshness: Option<&str>,
    tokens: PaletteTokens,
) -> Option<(Rect, String)> {
    let mut tooltip: Option<(Rect, String)> = None;
    let accent = if change_pct >= 0.0 {
        Color::hex(0x34D399)
    } else {
        Color::hex(0xF87171)
    };

    let left_w = (r.width() * 0.36).clamp(200.0, 265.0);
    let left_r = rect(r.min.x + 14.0, r.min.y + 10.0, left_w - 14.0, r.height() - 20.0);
    let chart_outer = rect(
        r.min.x + left_w + 8.0,
        r.min.y + 12.0,
        (r.width() - left_w - 22.0).max(120.0),
        r.height() - 24.0,
    );

    let sym_l = ctx.text.layout(symbol, &TextStyle::new(13.5).weight(Weight::Semibold));
    let info_r = Rect::from_center_size(
        vec2(left_r.min.x + sym_l.size.x + 12.0, left_r.min.y + sym_l.size.y * 0.5 + 1.0),
        vec2(14.0, 14.0),
    );
    if !company.is_empty()
        && ctx.input.pointer.is_some_and(|pt| info_r.expand(4.0).contains(pt))
    {
        tooltip = Some((info_r, company.to_string()));
    }

    let price_str = format_stock_currency(price, currency);
    let delta_str = format!("{change_pct:+.2}%");
    let delta_l = ctx
        .text
        .layout(&delta_str, &TextStyle::new(11.0).weight(Weight::Semibold));
    let delta_w = delta_l.size.x + 12.0;
    let max_price_w = (left_r.width() - delta_w - 10.0).max(80.0);
    let mut price_fs = 24.0;
    let mut price_l = ctx
        .text
        .layout(&price_str, &TextStyle::new(price_fs).weight(Weight::Semibold));
    if price_l.size.x > max_price_w {
        price_fs = (price_fs * (max_price_w / price_l.size.x)).max(15.0);
        price_l = ctx
            .text
            .layout(&price_str, &TextStyle::new(price_fs).weight(Weight::Semibold));
    }

    let meta_str = match (exchange.is_empty(), freshness) {
        (false, Some(f)) => format!("{exchange} · {f}"),
        (false, None) => exchange.to_string(),
        (true, Some(f)) => f.to_string(),
        (true, None) => company.to_string(),
    };
    let meta_style = TextStyle::new(11.0).weight(Weight::Regular);
    let meta_trunc = truncate_to_width(ctx, &meta_str, &meta_style, left_r.width());
    let meta_l = ctx.text.layout(&meta_trunc, &meta_style);

    let prev_str = if prev_close > 0.0 {
        format!("Prev close {}", format_stock_currency(prev_close, currency))
    } else {
        String::new()
    };
    let prev_l = if !prev_str.is_empty() {
        let t = truncate_to_width(ctx, &prev_str, &meta_style, left_r.width());
        Some(ctx.text.layout(&t, &meta_style))
    } else {
        None
    };

    // Plot area inside chart_outer (room for Y-axis labels on left & X-axis labels on bottom)
    let y_axis_w = 38.0;
    let x_axis_h = 18.0;
    let plot_r = rect(
        chart_outer.min.x + y_axis_w,
        chart_outer.min.y + 4.0,
        (chart_outer.width() - y_axis_w - 4.0).max(60.0),
        (chart_outer.height() - x_axis_h - 6.0).max(40.0),
    );

    let (min_v, max_v) = if points.len() >= 2 {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for &(_, v) in points {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if (hi - lo).abs() < 1e-6 {
            (lo - 1.0, hi + 1.0)
        } else {
            let pad = (hi - lo) * 0.08;
            (lo - pad, hi + pad)
        }
    } else {
        (price * 0.98, price * 1.02)
    };

    let axis_style = TextStyle::new(10.0).weight(Weight::Regular);
    let y_max_l = ctx
        .text
        .layout(&calculator::format_number(max_v, if max_v >= 100.0 { 0 } else { 2 }), &axis_style);
    let y_min_l = ctx
        .text
        .layout(&calculator::format_number(min_v, if min_v >= 100.0 { 0 } else { 2 }), &axis_style);

    let mut x_labels = Vec::new();
    if points.len() >= 2 {
        let ticks = 4usize;
        let last = points.len() - 1;
        for t in 0..ticks {
            let idx = (t * last) / (ticks - 1);
            let frac = t as f32 / (ticks - 1) as f32;
            let lbl = format_stock_axis_ts(points[idx].0, range);
            let laid = ctx.text.layout(&lbl, &axis_style);
            let cx = plot_r.min.x + frac * plot_r.width();
            x_labels.push((cx, laid));
        }
    }

    // Hover scrubbing on the chart
    let mut hovered_pt: Option<(Vec2, i64, f64)> = None;
    if points.len() >= 2
        && let Some(pt) = ctx.input.pointer
        && plot_r.expand(4.0).contains(pt)
    {
        let frac = ((pt.x - plot_r.min.x) / plot_r.width()).clamp(0.0, 1.0);
        let idx = ((frac * (points.len() - 1) as f32).round() as usize).min(points.len() - 1);
        let (ts, val) = points[idx];
        let px = plot_r.min.x + (idx as f32 / (points.len() - 1) as f32) * plot_r.width();
        let py = plot_r.max.y - (((val - min_v) / (max_v - min_v)) as f32).clamp(0.0, 1.0) * plot_r.height();
        hovered_pt = Some((vec2(px, py), ts, val));
        let tip_txt = format!(
            "{} · {}",
            format_stock_currency(val, currency),
            format_stock_tooltip_ts(ts, range)
        );
        tooltip = Some((Rect::from_center_size(vec2(px, py), vec2(8.0, 8.0)), tip_txt));
    }

    let mut p = ctx.painter(layer, clip);
    p.with_mask(mask, |p| {
        p.fill(r, tokens.card_corner(), bg);
        p.stroke(r, tokens.card_corner(), 1.0, border);

        // Left info column
        p.text(vec2(left_r.min.x, left_r.min.y), &sym_l, tokens.text_primary());
        if !company.is_empty() {
            p.icon(info_r.center(), 12.0, Icon::Info, tokens.text_tertiary());
        }

        let price_y = left_r.min.y + sym_l.size.y + 6.0;
        p.text(vec2(left_r.min.x, price_y), &price_l, tokens.text_primary());

        let badge_r = rect(
            left_r.min.x + price_l.size.x + 8.0,
            price_y + (price_l.size.y - 20.0) * 0.5,
            delta_w,
            20.0,
        );
        p.fill(badge_r, Corner::Radius(5.5), accent.fade(0.20));
        p.text_centered(badge_r, &delta_l, accent, 1.0);

        let meta_y = price_y + price_l.size.y + 8.0;
        p.text(vec2(left_r.min.x, meta_y), &meta_l, tokens.text_tertiary());
        if let Some(pl) = &prev_l {
            p.text(
                vec2(left_r.min.x, meta_y + meta_l.size.y + 3.0),
                pl,
                tokens.text_tertiary(),
            );
        }

        // Y-axis labels + subtle horizontal guides
        p.text(
            vec2(plot_r.min.x - y_max_l.size.x - 6.0, plot_r.min.y - 2.0),
            &y_max_l,
            tokens.text_tertiary(),
        );
        p.text(
            vec2(plot_r.min.x - y_min_l.size.x - 6.0, plot_r.max.y - y_min_l.size.y + 2.0),
            &y_min_l,
            tokens.text_tertiary(),
        );
        p.line(
            vec2(plot_r.min.x, plot_r.max.y),
            vec2(plot_r.max.x, plot_r.max.y),
            0.8,
            tokens.separator().fade(0.6),
        );

        // Smooth area fill + line curve
        if points.len() >= 2 {
            let n = points.len();
            let coords: Vec<Vec2> = points
                .iter()
                .enumerate()
                .map(|(i, &(_, val))| {
                    let x = plot_r.min.x + (i as f32 / (n - 1) as f32) * plot_r.width();
                    let norm = (((val - min_v) / (max_v - min_v)) as f32).clamp(0.0, 1.0);
                    let y = plot_r.max.y - norm * plot_r.height();
                    vec2(x, y)
                })
                .collect();

            // Vertical gradient area strips under the curve
            for seg in coords.windows(2) {
                let x0 = seg[0].x;
                let x1 = seg[1].x;
                let top_y = (seg[0].y + seg[1].y) * 0.5;
                let strip_h = (plot_r.max.y - top_y).max(1.0);
                let strip_r = rect(x0, top_y, (x1 - x0).max(1.0) + 0.6, strip_h);
                p.gradient(
                    strip_r,
                    Corner::Radius(0.0),
                    accent.fade(0.24),
                    accent.fade(0.0),
                    vec2(0.0, 1.0),
                );
            }
            for seg in coords.windows(2) {
                p.line(seg[0], seg[1], 1.75, accent);
            }
        }

        // X-axis tick labels
        for (i, (cx, laid)) in x_labels.iter().enumerate() {
            let lx = if i == 0 {
                plot_r.min.x
            } else if i + 1 == x_labels.len() {
                (plot_r.max.x - laid.size.x).max(plot_r.min.x)
            } else {
                (cx - laid.size.x * 0.5).clamp(plot_r.min.x, (plot_r.max.x - laid.size.x).max(plot_r.min.x))
            };
            p.text(vec2(lx, plot_r.max.y + 4.0), laid, tokens.text_tertiary());
        }

        // Hover crosshair + glowing point marker
        if let Some((pos, _, _)) = hovered_pt {
            p.line(
                vec2(pos.x, plot_r.min.y),
                vec2(pos.x, plot_r.max.y),
                1.0,
                tokens.text_tertiary().fade(0.65),
            );
            p.fill(
                Rect::from_center_size(pos, vec2(11.0, 11.0)),
                Corner::Capsule,
                accent.fade(0.28),
            );
            p.fill(
                Rect::from_center_size(pos, vec2(5.5, 5.5)),
                Corner::Capsule,
                accent,
            );
        }
    });

    tooltip
}

#[allow(clippy::too_many_arguments)]
fn draw_calculator_card(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    mask: u32,
    r: Rect,
    calc: &CalcResult,
    is_sel: bool,
    syntax_highlight: bool,
    tokens: PaletteTokens,
) -> Option<(Rect, String)> {
    let bg = if is_sel { tokens.selection() } else { tokens.card_fill() };
    let border = if is_sel { tokens.border() } else { tokens.card_stroke() };

    match &calc.payload {
        CalcPayload::Error(msg) => {
            let msg_s = truncate_to_width(
                ctx,
                msg,
                &TextStyle::new(13.5).weight(Weight::Medium),
                (r.width() - 72.0).max(120.0),
            );
            let msg_l = ctx.text.layout(&msg_s, &TextStyle::new(13.5).weight(Weight::Medium));
            let total_w = 24.0 + msg_l.size.x;
            let start_x = r.center().x - total_w * 0.5;
            let mut p = ctx.painter(layer, clip);
            p.with_mask(mask, |p| {
                p.fill(r, tokens.card_corner(), bg);
                p.stroke(r, tokens.card_corner(), 1.0, border);
                p.icon(
                    vec2(start_x + 8.0, r.center().y),
                    16.0,
                    Icon::Info,
                    tokens.text_secondary(),
                );
                p.text(
                    vec2(start_x + 24.0, r.center().y - msg_l.size.y * 0.5),
                    &msg_l,
                    tokens.text_secondary(),
                );
            });
            None
        }
        CalcPayload::Loading(msg) => {
            let msg_l = ctx.text.layout(msg, &TextStyle::new(13.5).weight(Weight::Medium));
            let pulse = ((ctx.time * 4.2).sin() * 0.5 + 0.5) as f32;
            let total_w = 24.0 + msg_l.size.x;
            let start_x = r.center().x - total_w * 0.5;
            let mut p = ctx.painter(layer, clip);
            p.with_mask(mask, |p| {
                p.fill(r, tokens.card_corner(), bg);
                p.stroke(r, tokens.card_corner(), 1.0, border);
                let dc = vec2(start_x + 7.0, r.center().y);
                let outer = 9.0 + pulse * 6.0;
                p.fill(
                    Rect::from_center_size(dc, vec2(outer, outer)),
                    Corner::Capsule,
                    Color::hex(0x60A5FA).fade(0.28 * (1.0 - pulse * 0.5)),
                );
                p.fill(
                    Rect::from_center_size(dc, vec2(6.5, 6.5)),
                    Corner::Capsule,
                    Color::hex(0x60A5FA).fade(0.55 + pulse * 0.45),
                );
                p.text(
                    vec2(start_x + 24.0, r.center().y - msg_l.size.y * 0.5),
                    &msg_l,
                    tokens.text_secondary(),
                );
            });
            ctx.request_repaint_after(Duration::from_millis(60));
            None
        }
        CalcPayload::Value { display, .. } => {
            if let CalcKind::Stock {
                symbol,
                company,
                exchange,
                price,
                prev_close,
                change_pct,
                currency,
                range,
                points,
            } = &calc.kind
            {
                return draw_stock_card(
                    ctx,
                    layer,
                    clip,
                    mask,
                    r,
                    bg,
                    border,
                    symbol,
                    company,
                    exchange,
                    *price,
                    *prev_close,
                    *change_pct,
                    currency,
                    *range,
                    points,
                    calc.freshness.as_deref(),
                    tokens,
                );
            }

            let left_rect = rect(r.min.x + 12.0, r.min.y, r.width() * 0.44 - 12.0, r.height());
            let center_x = r.min.x + r.width() * 0.50;
            let right_rect = rect(
                r.min.x + r.width() * 0.56,
                r.min.y,
                r.width() * 0.44 - 12.0,
                r.height(),
            );
            let badge_style = TextStyle::new(11.5).weight(Weight::Medium);
            let main_cy = r.min.y + 40.0;
            let pill_cy = r.min.y + 76.0;

            if let CalcKind::Color {
                rgba,
                swatch_card: true,
                formats,
            } = &calc.kind
            {
                let mut fs = calc_expr_font_size(display.chars().count()).min(22.0);
                let max_lw = (left_rect.width() - 18.0).max(80.0);
                let mut val_l = ctx.text.layout(display, &TextStyle::new(fs).weight(Weight::Semibold));
                if val_l.size.x > max_lw {
                    fs = (fs * (max_lw / val_l.size.x)).max(12.0);
                    val_l = ctx.text.layout(display, &TextStyle::new(fs).weight(Weight::Semibold));
                }
                let src_badge_l = calc
                    .source_badge
                    .as_deref()
                    .map(|b| ctx.text.layout(b, &badge_style));
                let sec_caption = formats
                    .iter()
                    .find(|(_, v)| !v.eq_ignore_ascii_case(display))
                    .map(|(_, v)| v.as_str())
                    .or(calc.target_badge.as_deref());
                let sec_l = sec_caption.map(|s| {
                    let t = truncate_to_width(ctx, s, &badge_style, right_rect.width() - 16.0);
                    ctx.text.layout(&t, &badge_style)
                });

                let swatch_r =
                    Rect::from_center_size(vec2(right_rect.center().x, r.min.y + 42.0), vec2(112.0, 44.0));
                let col = Color::rgba(
                    rgba[0] as f32 / 255.0,
                    rgba[1] as f32 / 255.0,
                    rgba[2] as f32 / 255.0,
                    rgba[3] as f32 / 255.0,
                );
                let mut p = ctx.painter(layer, clip);
                p.with_mask(mask, |p| {
                    p.fill(r, tokens.card_corner(), bg);
                    p.stroke(r, tokens.card_corner(), 1.0, border);
                    // Vertical center divider gapped cleanly around the arrow
                    p.line(
                        vec2(center_x, r.min.y + 10.0),
                        vec2(center_x, r.center().y - 16.0),
                        1.0,
                        tokens.separator(),
                    );
                    p.line(
                        vec2(center_x, r.center().y + 16.0),
                        vec2(center_x, r.max.y - 10.0),
                        1.0,
                        tokens.separator(),
                    );
                    p.text(
                        vec2(left_rect.center().x - val_l.size.x * 0.5, main_cy - val_l.size.y * 0.5),
                        &val_l,
                        tokens.text_primary(),
                    );
                    if let Some(bl) = &src_badge_l {
                        draw_calc_badge(p, vec2(left_rect.center().x, pill_cy), bl, tokens);
                    }
                    draw_calc_arrow(p, vec2(center_x, r.center().y), tokens.text_tertiary());
                    if rgba[3] < 255 {
                        draw_calc_checkerboard(p, swatch_r);
                    }
                    p.fill(swatch_r, Corner::Radius(9.0), col);
                    p.stroke(swatch_r.shrink(0.5), Corner::Radius(8.5), 1.0, Color::white(0.22));
                    if let Some(sl) = &sec_l {
                        p.text(
                            vec2(right_rect.center().x - sl.size.x * 0.5, swatch_r.max.y + 10.0),
                            sl,
                            tokens.text_secondary(),
                        );
                    }
                });
                return None;
            }

            let left_dot_rgba = match &calc.kind {
                CalcKind::Color {
                    rgba,
                    swatch_card: false,
                    ..
                } => Some(*rgba),
                _ => None,
            };
            let dot_reserve = if left_dot_rgba.is_some() { 24.0 } else { 0.0 };
            let max_lw = (left_rect.width() - 18.0 - dot_reserve).max(70.0);
            let mut expr_fs = calc_expr_font_size(calc.expression.chars().count());
            let (mut expr_spans, mut expr_w) =
                layout_calc_expr_spans(ctx, &calc.expression, expr_fs, syntax_highlight, tokens);
            if expr_w > max_lw {
                expr_fs = (expr_fs * (max_lw / expr_w)).max(12.0);
                let res = layout_calc_expr_spans(ctx, &calc.expression, expr_fs, syntax_highlight, tokens);
                expr_spans = res.0;
                expr_w = res.1;
            }
            let src_badge_l = calc
                .source_badge
                .as_deref()
                .map(|b| ctx.text.layout(b, &badge_style));

            let max_rw = (right_rect.width() - 18.0).max(70.0);
            let mut ans_fs = calc_ans_font_size(display.chars().count());
            let mut ans_l = ctx.text.layout(display, &TextStyle::new(ans_fs).weight(Weight::Semibold));
            if ans_l.size.x > max_rw {
                ans_fs = (ans_fs * (max_rw / ans_l.size.x)).max(12.0);
                ans_l = ctx.text.layout(display, &TextStyle::new(ans_fs).weight(Weight::Semibold));
            }

            let weather_badge_text = match &calc.kind {
                CalcKind::Weather {
                    condition,
                    feels_like_c,
                    wind_kmh,
                    ..
                } => Some(format!(
                    "{condition} · Feels {:.0}°C · {:.0} km/h",
                    feels_like_c, wind_kmh
                )),
                _ => None,
            };
            let target_badge_str = weather_badge_text
                .as_deref()
                .or(calc.target_badge.as_deref())
                .map(|b| truncate_to_width(ctx, b, &badge_style, right_rect.width() - 28.0));
            let tgt_badge_l = target_badge_str
                .as_deref()
                .map(|b| ctx.text.layout(b, &badge_style));

            let fresh_l = calc
                .freshness
                .as_deref()
                .map(|f| ctx.text.layout(f, &TextStyle::new(10.5).weight(Weight::Regular)));

            let mut p = ctx.painter(layer, clip);
            p.with_mask(mask, |p| {
                p.fill(r, tokens.card_corner(), bg);
                p.stroke(r, tokens.card_corner(), 1.0, border);

                // Raycast-style subtle vertical divider gapped cleanly around center arrow + subtext
                let (arrow_y, gap_top, gap_bot) = if let Some(fl) = &fresh_l {
                    let ay = r.center().y - 10.0;
                    let fy = ay + 12.0;
                    (ay, ay - 14.0, fy + fl.size.y + 8.0)
                } else {
                    let ay = r.center().y;
                    (ay, ay - 16.0, ay + 16.0)
                };
                if gap_top > r.min.y + 8.0 {
                    p.line(
                        vec2(center_x, r.min.y + 6.0),
                        vec2(center_x, gap_top),
                        1.0,
                        tokens.separator(),
                    );
                }
                if gap_bot < r.max.y - 8.0 {
                    p.line(
                        vec2(center_x, gap_bot),
                        vec2(center_x, r.max.y - 6.0),
                        1.0,
                        tokens.separator(),
                    );
                }

                // Left expression (+ optional color dot)
                let left_group_w = expr_w + dot_reserve;
                let mut lx = left_rect.center().x - left_group_w * 0.5;
                if let Some(rgba) = left_dot_rgba {
                    let dr = Rect::from_center_size(vec2(lx + 8.0, main_cy), vec2(16.0, 16.0));
                    let dc = Color::rgba(
                        rgba[0] as f32 / 255.0,
                        rgba[1] as f32 / 255.0,
                        rgba[2] as f32 / 255.0,
                        rgba[3] as f32 / 255.0,
                    );
                    p.fill(dr, Corner::Radius(4.5), dc);
                    p.stroke(dr, Corner::Radius(4.5), 1.0, Color::white(0.25));
                    lx += dot_reserve;
                }
                for (l, col) in &expr_spans {
                    p.text(vec2(lx, main_cy - l.size.y * 0.5), l, *col);
                    lx += l.size.x;
                }
                if let Some(bl) = &src_badge_l {
                    draw_calc_badge(p, vec2(left_rect.center().x, pill_cy), bl, tokens);
                }

                // Center arrow + freshness caption (grouped cleanly in the divider gap)
                draw_calc_arrow(p, vec2(center_x, arrow_y), tokens.text_tertiary());
                if let Some(fl) = &fresh_l {
                    p.text(
                        vec2(center_x - fl.size.x * 0.5, arrow_y + 12.0),
                        fl,
                        tokens.text_tertiary(),
                    );
                }

                // Right answer + badge
                p.text(
                    vec2(right_rect.center().x - ans_l.size.x * 0.5, main_cy - ans_l.size.y * 0.5),
                    &ans_l,
                    tokens.text_primary(),
                );
                if let Some(bl) = &tgt_badge_l {
                    draw_calc_badge(p, vec2(right_rect.center().x, pill_cy), bl, tokens);
                }
            });
            None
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

fn sanitize_filename(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .take(48)
        .collect();
    if clean.trim().is_empty() { "clipboard_image".into() } else { clean.trim().to_string() }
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

/// Truncates `s` with an ellipsis so its rendered width fits cleanly inside `max_w`.
fn truncate_to_width(ctx: &mut Context, s: &str, style: &TextStyle, max_w: f32) -> String {
    if ctx.text.layout(s, style).size.x <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cand: String = chars[..mid].iter().collect::<String>() + "…";
        if ctx.text.layout(&cand, style).size.x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "…".into()
    } else {
        chars[..lo].iter().collect::<String>() + "…"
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
    tokens.draw_glass_surface(&mut p, &g, bar_r, tokens.capsule_corner());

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

fn draw_popup_search_row(
    ui: &mut Ui,
    query: &str,
    placeholder: &str,
    caret_on: bool,
    tokens: PaletteTokens,
) {
    let sr = ui.allocate(vec2(ui.available_width(), 30.0));
    let disp = if query.is_empty() { placeholder } else { query };
    let sl = ui.layout_text(disp, &TextStyle::new(13.0).weight(Weight::Medium));
    let sx = sr.min.x + 12.0;
    let sy = sr.center().y - sl.size.y * 0.5;
    let mut p = ui.painter();
    p.text(
        vec2(sx, sy),
        &sl,
        if query.is_empty() {
            tokens.text_tertiary()
        } else {
            tokens.text_primary()
        },
    );
    if caret_on {
        let cx = if query.is_empty() { sx } else { sx + sl.size.x + 1.0 };
        p.fill(
            rect(cx, sy + 1.5, 1.5, sl.size.y - 3.0),
            Corner::Radius(0.8),
            tokens.text_primary(),
        );
    }
}

fn is_disk_path_query(q: &str) -> bool {
    if q.starts_with('/') || q.starts_with('\\') || q.starts_with("~/") || q.starts_with("~\\") || q == "~" {
        return true;
    }
    let b = q.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

fn browse_disk_path(
    q: &str,
    filter: FileSearchFilter,
    show_hidden: bool,
    excluded: &[String],
) -> Vec<SearchHit> {
    let normalized = if q == "/" || q == "\\" {
        "C:\\".to_string()
    } else if q == "~" || q == "~/" || q == "~\\" {
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\Users".into());
        format!("{home}\\")
    } else if let Some(rest) = q.strip_prefix("~/").or_else(|| q.strip_prefix("~\\")) {
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\Users".into());
        format!("{home}\\{}", rest.replace('/', "\\"))
    } else if let Some(rest) = q.strip_prefix('/') {
        format!("C:\\{}", rest.replace('/', "\\"))
    } else {
        q.replace('/', "\\")
    };

    let (dir_path, name_filter) = if normalized.ends_with('\\') {
        (normalized.as_str(), "")
    } else if let Some(idx) = normalized.rfind('\\') {
        (&normalized[..=idx], &normalized[idx + 1..])
    } else if normalized.len() == 2 && normalized.ends_with(':') {
        (normalized.as_str(), "")
    } else {
        ("C:\\", normalized.as_str())
    };

    let dir_str = if dir_path.len() == 2 && dir_path.ends_with(':') {
        format!("{dir_path}\\")
    } else {
        dir_path.to_string()
    };

    let Ok(rd) = std::fs::read_dir(&dir_str) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        if !name_filter.is_empty() && fuzzy_score(name_filter, &name).is_none() {
            continue;
        }
        let path_str = entry.path().to_string_lossy().into_owned();
        if excluded.iter().any(|ex| path_str.eq_ignore_ascii_case(ex)) {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if !filter.matches(&path_str, is_dir) {
            continue;
        }
        hits.push(SearchHit {
            path: path_str,
            title: name,
            is_dir,
            score: 0,
        });
    }
    hits.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    hits.truncate(80);
    hits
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

    let mut cap_tokens: Vec<(&str, Option<std::rc::Rc<rust_glass::text::TextLayout>>)> = Vec::new();
    let is_check = act.shortcut == "✓";
    let mut caps_total_w = 0.0_f32;
    if !act.shortcut.is_empty() && !is_check {
        let cap_style = TextStyle::new(11.0).weight(Weight::Medium);
        for tok in act.shortcut.split_whitespace() {
            let layout = if matches!(tok, "↵" | "⇥" | "↓") {
                None
            } else {
                Some(ui.layout_text(tok, &cap_style))
            };
            let cw = match &layout {
                Some(l) => (l.size.x + 8.0).max(19.0),
                None => 20.0,
            };
            caps_total_w += cw + 4.0;
            cap_tokens.push((tok, layout));
        }
    } else if is_check {
        caps_total_w = 22.0;
    }

    let title_style = TextStyle::new(13.5).weight(Weight::Medium);
    let max_title_w = (r.rect.width() - 38.0 - caps_total_w - 16.0).max(60.0);
    let disp_title = truncate_to_width(ui.ctx, &act.title, &title_style, max_title_w);
    let title_l = ui.layout_text(&disp_title, &title_style);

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
