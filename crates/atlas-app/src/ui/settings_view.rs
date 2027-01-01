//! Raycast + Tinycast Liquid Glass Settings UI (`900×700`, `232pt` sidebar / `668pt` detail).
//! Features 100% Duotone Frosted-Glass Nucleo icons, top-toolbar master extension toggles,
//! centered 56×56 Duotone extension heroes, expandable `>` / `v` Commands accordions,
//! Raycast's inline anchored Hotkey Recorder popover (emerald success / crimson conflict gradients),
//! `< | >` history navigation, `Ctrl+F` global search with animated arrival flash, and live Backup I/O.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rust_glass::context::Cursor;
use rust_glass::input::{Key, ModifierKey};
use rust_glass::prelude::*;
use rust_glass::Waker;

use crate::platform::emoji::EmojiRasterCache;
use crate::services::apps::{AppEntry, fuzzy_score};
use crate::services::commands::{BuiltinCommand, BuiltinCommandId};
use crate::services::emoji::SkinTone;
use crate::services::file_search::format_byte_count;
use crate::services::settings::{
    AppHotkeyAction, AtlasSettings, BackupSelection, ClipboardDefaultAction, CornerStyle,
    EmojiPrimaryAction, QuicklinkEntry, SearchSensitivity, SnippetEntry, ThemeStyle,
    export_backup_to_file, import_backup_from_file,
};
use crate::services::window_mgmt::{
    CustomWindowCommand, ScreenRect, WindowAnchor, WindowCommandId, WindowCycling, WindowGap,
    WindowLayout, WindowLayoutEntry, WindowPreset, WmCommandConfigKind, compute_custom_rect,
};
use crate::sync::MutexExt;
use crate::theme::PaletteTokens;

pub const SETTINGS_WIDTH: f32 = 900.0;
pub const SETTINGS_HEIGHT: f32 = 700.0;
const SIDEBAR_WIDTH: f32 = 232.0;
const TOOLBAR_HEIGHT: f32 = 52.0;
const CARD_RADIUS: f32 = 10.0;
const ROW_H: f32 = 45.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsTab {
    #[default]
    General,
    Applications,
    Calculator,
    Clipboard,
    FileSearch,
    Emoji,
    Commands,
    Quicklinks,
    Snippets,
    WindowManagement,
    Backup,
    About,
}

impl SettingsTab {
    pub const ALL: [Self; 12] = [
        Self::General,
        Self::Applications,
        Self::Calculator,
        Self::Clipboard,
        Self::FileSearch,
        Self::Emoji,
        Self::Commands,
        Self::Quicklinks,
        Self::Snippets,
        Self::WindowManagement,
        Self::Backup,
        Self::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Applications => "Applications",
            Self::Calculator => "Calculator",
            Self::Clipboard => "Clipboard History",
            Self::FileSearch => "File Search",
            Self::Emoji => "Emoji & Symbols",
            Self::Commands => "Commands",
            Self::Quicklinks => "Quicklinks",
            Self::Snippets => "Snippets",
            Self::WindowManagement => "Window Management",
            Self::Backup => "Backup",
            Self::About => "About",
        }
    }

    pub fn section_header(self) -> Option<&'static str> {
        match self {
            Self::Applications => Some("Extensions"),
            Self::Backup => Some("Advanced"),
            _ => None,
        }
    }

    pub fn duotone_icon_key(self) -> &'static str {
        match self {
            Self::General => "nucleo:AtlasSettings",
            Self::Applications => "set_icon:Applications",
            Self::Calculator => "set_icon:Calculator",
            Self::Clipboard => "nucleo:ClipboardHistory",
            Self::FileSearch => "nucleo:SearchFiles",
            Self::Emoji => "nucleo:SearchEmoji",
            Self::Commands => "set_icon:Commands",
            Self::Quicklinks => "set_icon:Quicklinks",
            Self::Snippets => "set_icon:Snippets",
            Self::WindowManagement => "set_icon:WindowManagement",
            Self::Backup => "set_icon:Backup",
            Self::About => "set_icon:About",
        }
    }

    pub fn fallback_icon(self) -> Icon {
        match self {
            Self::General => Icon::Sliders,
            Self::Applications => Icon::Grid,
            Self::Calculator => Icon::Sliders,
            Self::Clipboard => Icon::Copy,
            Self::FileSearch => Icon::Folder,
            Self::Emoji => Icon::Star,
            Self::Commands => Icon::Keyboard,
            Self::Quicklinks => Icon::Link,
            Self::Snippets => Icon::Pencil,
            Self::WindowManagement => Icon::Window,
            Self::Backup => Icon::Layers,
            Self::About => Icon::Info,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyFeedback {
    Idle,
    Success(String),
    Conflict { attempted: String, message: String },
}

#[derive(Clone, Debug)]
pub struct HotkeyRecorderState {
    pub target_key: String,
    pub target_label: String,
    pub icon_key: Option<String>,
    pub anchor: Rect,
    pub feedback: HotkeyFeedback,
    pub opened_at: Instant,
    pub last_mod_tap: Option<(ModifierKey, Instant)>,
    pub held_vks: HashSet<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsFocus {
    None,
    SidebarSearch,
    ListFilter,
    Alias(String),
    CalcRemBase,
    ExcludeInput,
    ClipExcludeAppInput,
    NewQuicklinkName,
    NewQuicklinkTarget,
    NewSnippetName,
    NewSnippetKeyword,
    NewSnippetContent,
    WmCmdName,
    WmCmdWidth,
    WmCmdHeight,
    WmCmdOffsetX,
    WmCmdOffsetY,
    WmLayoutName,
    WmLayoutAppSearch,
    WmLayoutEntryW,
    WmLayoutEntryH,
    WmLayoutEntryOx,
    WmLayoutEntryOy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsDropdown {
    PopToRoot,
    EscapeBehavior,
    Appearance,
    SearchSensitivity,
    AppHotkeyAction,
    ClipboardRetention,
    ClipboardPrimaryAction,
    ClipboardSeqTimeout,
    EmojiPrimaryAction,
    WmWindowGap,
    WmScreenGap,
    WmCycling,
    WmPreset,
    WmAlmostMaximizePct,
    WmResizeStepPct,
    WmMoveStepPct,
}

#[derive(Clone, Copy, Debug)]
struct SearchCatalogEntry {
    tab: SettingsTab,
    title: &'static str,
    section: &'static str,
    anchor: &'static str,
    keywords: &'static str,
    is_pane: bool,
}

const SEARCH_CATALOG: &[SearchCatalogEntry] = &[
    SearchCatalogEntry { tab: SettingsTab::General, title: "General", section: "General", anchor: "", keywords: "general launcher appearance theme hotkey startup window", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::Applications, title: "Applications", section: "Applications", anchor: "", keywords: "apps programs exe installed alias hotkey scopes visibility", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::Calculator, title: "Calculator", section: "Calculator", anchor: "", keywords: "calculator calc math currency crypto units color weather stocks rem em history", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::Commands, title: "Commands", section: "Commands", anchor: "", keywords: "commands actions aliases hotkeys shortcuts system", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::Quicklinks, title: "Quicklinks", section: "Quicklinks", anchor: "", keywords: "quicklinks bookmarks urls links shortcuts", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::Clipboard, title: "Clipboard History", section: "Clipboard History", anchor: "", keywords: "clipboard history copy paste ocr retention disabled sequential plain text opengraph", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::FileSearch, title: "File Search", section: "File Search", anchor: "", keywords: "files folders ntfs index hidden ignore scopes stats", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::Emoji, title: "Emoji & Symbols", section: "Emoji & Symbols", anchor: "", keywords: "emoji symbols skin tone columns grid smart search primary action", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::Snippets, title: "Snippets", section: "Snippets", anchor: "", keywords: "snippets templates text expansion keywords", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::WindowManagement, title: "Window Management", section: "Window Management", anchor: "", keywords: "window management snap tile halves quarters thirds layout gap cycling magnet rectangle spectacle", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::Backup, title: "Backup", section: "Backup", anchor: "", keywords: "backup export import settings json file reset", is_pane: true },
    SearchCatalogEntry { tab: SettingsTab::About, title: "About", section: "About", anchor: "", keywords: "about version github feedback license contributors credits", is_pane: true },
    // Individual rows
    SearchCatalogEntry { tab: SettingsTab::General, title: "Show Launcher", section: "Global Shortcuts", anchor: "hotkey", keywords: "hotkey shortcut alt space toggle open", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Launch at login", section: "General", anchor: "launch_login", keywords: "startup boot autostart login windows", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Pop to Root Search", section: "General", anchor: "pop_root", keywords: "reset root timeout immediately seconds", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Escape Key Behavior", section: "General", anchor: "esc_behavior", keywords: "escape esc close back dismiss", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Auto-dismiss when clicking outside", section: "General", anchor: "dismiss_blur", keywords: "blur focus outside hide close", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Appearance", section: "Appearance", anchor: "appearance", keywords: "dark light opaque solid matte theme glass mode", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Corner Style", section: "Appearance", anchor: "corner_style", keywords: "squircle rounded corners window acrylic", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Show animations", section: "Appearance", anchor: "animations", keywords: "motion spring reduce animation", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Glass Tint", section: "Appearance", anchor: "glass_tint", keywords: "opacity blur transparency slider tint", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Window Mode", section: "Appearance", anchor: "window_mode", keywords: "compact expanded pill bar mode", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Show suggestions", section: "Search", anchor: "suggestions", keywords: "frecency recent empty root", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Include Files in Root Search", section: "Search", anchor: "files_root", keywords: "files root search index", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Root Search Sensitivity", section: "Search", anchor: "sensitivity", keywords: "fuzzy strict low medium high", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::General, title: "Learned ranking", section: "Search", anchor: "reset_ranking", keywords: "frecency reset clear ranking", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Applications, title: "Hotkey Action", section: "Applications", anchor: "app_hotkey_act", keywords: "toggle visibility focus open hotkey", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Applications, title: "Search Scopes", section: "Applications", anchor: "app_scopes", keywords: "directories folders apps scan scopes", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Calculator, title: "Syntax highlighting", section: "Calculator", anchor: "calc_syntax", keywords: "syntax highlight colors math expression operator", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Calculator, title: "Enable Color Conversion", section: "Calculator", anchor: "calc_color", keywords: "color hex rgb hsl oklch swatch convert preview", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Calculator, title: "Enable Weather", section: "Calculator", anchor: "calc_weather", keywords: "weather forecast temperature city wind", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Calculator, title: "Enable Stock Quotes", section: "Calculator", anchor: "calc_stocks", keywords: "stocks ticker quotes aapl price market", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Calculator, title: "REM/EM to Pixel Conversion", section: "Calculator", anchor: "calc_rem", keywords: "rem em px pixel css conversion base", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Calculator, title: "Exchange Rates", section: "Calculator", anchor: "calc_rates", keywords: "currency crypto forex exchange rates refresh", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Calculator, title: "Calculator History", section: "Commands", anchor: "calc_cmds", keywords: "calculator history command alias hotkey", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Calculator, title: "Clear Calculator History", section: "Calculator", anchor: "calc_clear", keywords: "clear delete calculator history wipe", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Clipboard, title: "Keep history for", section: "Clipboard History", anchor: "clip_retention", keywords: "retention days unlimited week month", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Clipboard, title: "Text Recognition", section: "Clipboard History", anchor: "clip_ocr", keywords: "ocr image text recognition extract", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Clipboard, title: "Disabled Applications", section: "Clipboard History", anchor: "clip_excluded", keywords: "disabled apps ignore password 1password bitwarden", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Clipboard, title: "Primary Action", section: "Commands", anchor: "clip_cmds", keywords: "paste copy plain text visual links update history sequence timeout newline", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Clipboard, title: "Clear History", section: "Clipboard History", anchor: "clip_clear", keywords: "delete clear unpinned wipe", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::FileSearch, title: "Search Scopes", section: "File Search", anchor: "fs_scopes", keywords: "directories folders scopes roots", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::FileSearch, title: "Ignore Patterns", section: "File Search", anchor: "fs_excluded", keywords: "ignore patterns skip folders exclude", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::FileSearch, title: "Include Hidden Files", section: "File Search", anchor: "fs_hidden", keywords: "dotfiles hidden show", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::FileSearch, title: "Use Ignore Files", section: "File Search", anchor: "fs_gitignore", keywords: "gitignore ignore indexing", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::FileSearch, title: "Index Stats", section: "File Search", anchor: "fs_index", keywords: "stats disk usage files directories rebuild ntfs mft usn", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Emoji, title: "Column Count", section: "Emoji & Symbols", anchor: "emoji_cols", keywords: "grid columns density 6 7 8 9 10", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Emoji, title: "Primary Action", section: "Emoji & Symbols", anchor: "emoji_primary", keywords: "paste copy emoji active app", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Emoji, title: "Emoji Skin Tone", section: "Emoji & Symbols", anchor: "emoji_skin", keywords: "skin tone light medium dark fitzpatrick", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Emoji, title: "Save Smart Search custom keywords", section: "Emoji & Symbols", anchor: "emoji_smart", keywords: "ai smart semantic natural language keywords", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::WindowManagement, title: "Window Gap", section: "Window Management", anchor: "wm_gap", keywords: "gap spacing between windows padding", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::WindowManagement, title: "Screen Gap", section: "Window Management", anchor: "wm_screen_gap", keywords: "gap screen edge margin padding", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::WindowManagement, title: "Cycling", section: "Window Management", anchor: "wm_cycling", keywords: "cycle halves thirds displays", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::WindowManagement, title: "Presets", section: "Window Management", anchor: "wm_presets", keywords: "magnet rectangle spectacle hotkey preset", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::WindowManagement, title: "Create Command", section: "Window Management", anchor: "wm_custom", keywords: "custom window command size offset position", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::WindowManagement, title: "Create Layout", section: "Window Management", anchor: "wm_custom", keywords: "window layout multi app workspace", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Backup, title: "Export Backup", section: "Export", anchor: "backup_export", keywords: "export save json archive", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Backup, title: "Import Backup", section: "Import", anchor: "backup_import", keywords: "import restore load json", is_pane: false },
    SearchCatalogEntry { tab: SettingsTab::Backup, title: "Settings File", section: "Settings File", anchor: "settings_file", keywords: "settings.json explorer open reload factory reset", is_pane: false },
];

#[derive(Clone, Debug)]
pub enum SettingsAction {
    None,
    Close,
    Changed {
        chrome_changed: bool,
        hotkey_changed: bool,
        launch_login_changed: bool,
        clipboard_changed: bool,
        indexer_changed: bool,
        apps_changed: bool,
    },
    ResetFrecency,
    ClearClipboardHistory,
    ClearCalculatorHistory,
    RefreshExchangeRates,
    ResetEmojiUsage,
    RebuildFileIndex,
    ReloadAllFromDisk,
    ResetDefaults,
    OpenFeedback,
    Toast(String),
    ErrorToast(String),
}

impl SettingsAction {
    fn simple_changed() -> Self {
        Self::Changed {
            chrome_changed: false,
            hotkey_changed: false,
            launch_login_changed: false,
            clipboard_changed: false,
            indexer_changed: false,
            apps_changed: false,
        }
    }
}

pub enum PendingDialogResult {
    FileSearchScope(String),
    AppSearchScope(String),
    ExportBackup(PathBuf),
    ImportBackup(PathBuf),
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ContributorInfo {
    pub login: String,
    pub contributions: u32,
    pub avatar_url: String,
    pub html_url: String,
}

#[derive(Clone, Debug, Default)]
pub struct ContributorsState {
    pub entries: Vec<ContributorInfo>,
    pub avatar_pixels: HashMap<String, (u32, u32, Vec<u8>)>,
    pub fetched: bool,
    pub loading: bool,
}

#[derive(Clone, Debug)]
pub struct WmCommandDraft {
    pub editing_id: Option<String>,
    pub name: String,
    pub width_text: String,
    pub height_text: String,
    pub offset_x_text: String,
    pub offset_y_text: String,
    pub anchor: WindowAnchor,
    pub use_preferred_gaps: bool,
}

impl Default for WmCommandDraft {
    fn default() -> Self {
        Self {
            editing_id: None,
            name: String::new(),
            width_text: String::new(),
            height_text: String::new(),
            offset_x_text: "0".into(),
            offset_y_text: "0".into(),
            anchor: WindowAnchor::Center,
            use_preferred_gaps: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct WmLayoutDraft {
    pub editing_id: Option<String>,
    pub name: String,
    pub use_preferred_gaps: bool,
    pub entries: Vec<WindowLayoutEntry>,
    pub selected_entry: usize,
    pub app_picker_open: bool,
    pub app_search: String,
    pub width_text: String,
    pub height_text: String,
    pub offset_x_text: String,
    pub offset_y_text: String,
}

impl Default for WmLayoutDraft {
    fn default() -> Self {
        Self {
            editing_id: None,
            name: String::new(),
            use_preferred_gaps: true,
            entries: Vec::new(),
            selected_entry: 0,
            app_picker_open: false,
            app_search: String::new(),
            width_text: "50".into(),
            height_text: "100".into(),
            offset_x_text: "0".into(),
            offset_y_text: "0".into(),
        }
    }
}

impl WmLayoutDraft {
    fn load_selected_fields(&mut self) {
        if let Some(e) = self.entries.get(self.selected_entry) {
            self.width_text = e.width_pct.map(|v| format!("{}", v.round() as i32)).unwrap_or_default();
            self.height_text = e.height_pct.map(|v| format!("{}", v.round() as i32)).unwrap_or_default();
            self.offset_x_text = e.offset_x.to_string();
            self.offset_y_text = e.offset_y.to_string();
        }
    }

    fn sync_selected_fields(&mut self) {
        if let Some(e) = self.entries.get_mut(self.selected_entry) {
            e.width_pct = parse_opt_pct(&self.width_text);
            e.height_pct = parse_opt_pct(&self.height_text);
            e.offset_x = self.offset_x_text.trim().parse::<i32>().unwrap_or(0);
            e.offset_y = self.offset_y_text.trim().parse::<i32>().unwrap_or(0);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub enum WmSubView {
    #[default]
    Main,
    CreateCommand(WmCommandDraft),
    CreateLayout(WmLayoutDraft),
}

pub struct SettingsUiState {
    pub tab: SettingsTab,
    pub back_stack: Vec<SettingsTab>,
    pub forward_stack: Vec<SettingsTab>,
    pub sidebar_search: String,
    pub list_filter: String,
    pub focus: SettingsFocus,
    pub hotkey_recorder: Option<HotkeyRecorderState>,
    pub expanded_commands: HashSet<String>,
    pub show_add_disabled_app: bool,
    pub alias_draft: String,
    pub calc_rem_draft: String,
    pub exclude_draft: String,
    pub clip_exclude_draft: String,
    pub new_ql_name: String,
    pub new_ql_target: String,
    pub new_sn_name: String,
    pub new_sn_kw: String,
    pub new_sn_content: String,
    pub wm_subview: WmSubView,
    pub open_dropdown: Option<SettingsDropdown>,
    pub detail_scroll: f32,
    pub detail_scroll_target: f32,
    pub backup_sel: BackupSelection,
    pub backup_status: Option<(bool, String)>,
    pub confirm_clear_clip: bool,
    pub confirm_clear_calc: bool,
    pub confirm_reset_frecency: bool,
    pub confirm_reset_emoji: bool,
    pub confirm_reset_defaults: bool,
    pub pending_anchor: Option<&'static str>,
    pub flash_anchor: Option<(&'static str, Instant)>,
    pub dialog_open: Arc<AtomicBool>,
    pub pending_dialog_results: Arc<Mutex<Vec<PendingDialogResult>>>,
    pub contributors: Arc<Mutex<ContributorsState>>,
    pub gpu_contrib_avatars: HashMap<String, ImageId>,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        let mut expanded_commands = HashSet::new();
        expanded_commands.insert("cmd:ClipboardHistory".to_string());
        Self {
            tab: SettingsTab::General,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            sidebar_search: String::new(),
            list_filter: String::new(),
            focus: SettingsFocus::None,
            hotkey_recorder: None,
            expanded_commands,
            show_add_disabled_app: false,
            alias_draft: String::new(),
            calc_rem_draft: "16".into(),
            exclude_draft: String::new(),
            clip_exclude_draft: String::new(),
            new_ql_name: String::new(),
            new_ql_target: String::new(),
            new_sn_name: String::new(),
            new_sn_kw: String::new(),
            new_sn_content: String::new(),
            wm_subview: WmSubView::Main,
            open_dropdown: None,
            detail_scroll: 0.0,
            detail_scroll_target: 0.0,
            backup_sel: BackupSelection::default(),
            backup_status: None,
            confirm_clear_clip: false,
            confirm_clear_calc: false,
            confirm_reset_frecency: false,
            confirm_reset_emoji: false,
            confirm_reset_defaults: false,
            pending_anchor: None,
            flash_anchor: None,
            dialog_open: Arc::new(AtomicBool::new(false)),
            pending_dialog_results: Arc::new(Mutex::new(Vec::new())),
            contributors: Arc::new(Mutex::new(ContributorsState::default())),
            gpu_contrib_avatars: HashMap::new(),
        }
    }
}

impl SettingsUiState {
    pub fn is_dialog_open(&self) -> bool {
        self.dialog_open.load(Ordering::Acquire)
    }

    pub fn is_recording_hotkey(&self) -> bool {
        self.hotkey_recorder.is_some()
    }

    pub fn open_hotkey_recorder(
        &mut self,
        target_key: String,
        target_label: String,
        icon_key: Option<String>,
        anchor: Rect,
    ) {
        self.open_dropdown = None;
        self.focus = SettingsFocus::None;
        self.hotkey_recorder = Some(HotkeyRecorderState {
            target_key,
            target_label,
            icon_key,
            anchor,
            feedback: HotkeyFeedback::Idle,
            opened_at: Instant::now(),
            last_mod_tap: None,
            held_vks: HashSet::new(),
        });
        crate::platform::os::set_hotkey_recording(true);
    }

    pub fn close_hotkey_recorder(&mut self) {
        self.hotkey_recorder = None;
        crate::platform::os::set_hotkey_recording(false);
    }

    pub fn open_wm_create_command(&mut self, existing: Option<&CustomWindowCommand>) {
        self.select_tab(SettingsTab::WindowManagement, None);
        let draft = if let Some(c) = existing {
            WmCommandDraft {
                editing_id: Some(c.id.clone()),
                name: c.name.clone(),
                width_text: c.width_pct.map(|v| format!("{}", v.round() as i32)).unwrap_or_default(),
                height_text: c.height_pct.map(|v| format!("{}", v.round() as i32)).unwrap_or_default(),
                offset_x_text: c.offset_x.to_string(),
                offset_y_text: c.offset_y.to_string(),
                anchor: c.anchor,
                use_preferred_gaps: c.use_preferred_gaps,
            }
        } else {
            WmCommandDraft::default()
        };
        self.wm_subview = WmSubView::CreateCommand(draft);
        self.focus = SettingsFocus::WmCmdName;
    }

    pub fn open_wm_create_layout(&mut self, existing: Option<&WindowLayout>) {
        self.select_tab(SettingsTab::WindowManagement, None);
        let mut draft = if let Some(l) = existing {
            WmLayoutDraft {
                editing_id: Some(l.id.clone()),
                name: l.name.clone(),
                use_preferred_gaps: l.use_preferred_gaps,
                entries: l.entries.clone(),
                selected_entry: 0,
                app_picker_open: false,
                app_search: String::new(),
                ..Default::default()
            }
        } else {
            WmLayoutDraft::default()
        };
        draft.load_selected_fields();
        self.wm_subview = WmSubView::CreateLayout(draft);
        self.focus = SettingsFocus::WmLayoutName;
    }

    pub fn select_tab(&mut self, next: SettingsTab, anchor: Option<&'static str>) {
        if next != self.tab {
            self.back_stack.push(self.tab);
            self.forward_stack.clear();
            self.tab = next;
            self.detail_scroll = 0.0;
            self.detail_scroll_target = 0.0;
            self.list_filter.clear();
        }
        self.wm_subview = WmSubView::Main;
        self.open_dropdown = None;
        self.focus = SettingsFocus::None;
        self.close_hotkey_recorder();
        self.confirm_clear_clip = false;
        self.confirm_clear_calc = false;
        self.confirm_reset_frecency = false;
        self.confirm_reset_emoji = false;
        self.confirm_reset_defaults = false;
        if let Some(a) = anchor
            && !a.is_empty()
        {
            self.pending_anchor = Some(a);
            self.flash_anchor = Some((a, Instant::now()));
        }
    }

    pub fn go_back(&mut self) {
        if let Some(prev) = self.back_stack.pop() {
            self.forward_stack.push(self.tab);
            self.tab = prev;
            self.detail_scroll = 0.0;
            self.detail_scroll_target = 0.0;
            self.open_dropdown = None;
            self.focus = SettingsFocus::None;
            self.close_hotkey_recorder();
            self.list_filter.clear();
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(next) = self.forward_stack.pop() {
            self.back_stack.push(self.tab);
            self.tab = next;
            self.detail_scroll = 0.0;
            self.detail_scroll_target = 0.0;
            self.open_dropdown = None;
            self.focus = SettingsFocus::None;
            self.close_hotkey_recorder();
            self.list_filter.clear();
        }
    }

    fn flash_alpha(&mut self, anchor: &str) -> f32 {
        let Some((a, started)) = self.flash_anchor else {
            return 0.0;
        };
        if a != anchor {
            return 0.0;
        }
        let elapsed = started.elapsed().as_secs_f32();
        if elapsed < 2.0 {
            1.0
        } else if elapsed < 2.6 {
            1.0 - (elapsed - 2.0) / 0.6
        } else {
            self.flash_anchor = None;
            0.0
        }
    }
}

/// Handles keyboard input inside the Settings window (`Ctrl+F`, `Esc`, inline Hotkey Recorder, `AliasField`, text inputs).
pub fn handle_settings_keyboard(
    ctx: &mut Context,
    ui_state: &mut SettingsUiState,
    settings: &mut AtlasSettings,
    apps: &[AppEntry],
    commands: &[BuiltinCommand],
    caret_anchor: &mut f64,
) -> SettingsAction {
    let mods = ctx.input.modifiers;

    // 1. Raycast-style Anchored Hotkey Recorder Popover keyboard capture
    if let Some(rec) = ui_state.hotkey_recorder.clone() {
        if ctx.input.take_key(Key::Escape) {
            ui_state.close_hotkey_recorder();
            return SettingsAction::None;
        }
        if ctx.input.take_key(Key::Enter) && !matches!(rec.feedback, HotkeyFeedback::Conflict { .. })
        {
            ui_state.close_hotkey_recorder();
            return SettingsAction::None;
        }
        if ctx.input.take_key(Key::Backspace) {
            if rec.target_key == "__launcher__" {
                settings.hotkey = "Alt+Space".into();
                if let Some(r) = &mut ui_state.hotkey_recorder {
                    r.feedback = HotkeyFeedback::Success("Alt+Space".into());
                }
            } else {
                settings.set_hotkey(&rec.target_key, "");
                if let Some(r) = &mut ui_state.hotkey_recorder {
                    r.feedback = HotkeyFeedback::Idle;
                }
            }
            ctx.input.text.clear();
            return SettingsAction::Changed {
                chrome_changed: false,
                hotkey_changed: true,
                launch_login_changed: false,
                clipboard_changed: false,
                indexer_changed: false,
                apps_changed: false,
            };
        }

        // 0. Drain raw low-level Win32 WH_KEYBOARD_LL events (captures Copilot, LWin/RWin, CapsLock,
        //    F1-F24, Numpad, and system shortcuts cleanly before Windows/other apps intercept them!)
        let raw_events = crate::platform::os::drain_recorded_keys();
        if !raw_events.is_empty() {
            for ev in raw_events {
                if !ev.down {
                    if let Some(r) = &mut ui_state.hotkey_recorder {
                        r.held_vks.remove(&ev.vk);
                    }
                    continue;
                }
                let already_held = ui_state
                    .hotkey_recorder
                    .as_ref()
                    .is_some_and(|r| r.held_vks.contains(&ev.vk));
                if let Some(r) = &mut ui_state.hotkey_recorder {
                    r.held_vks.insert(ev.vk);
                }
                if already_held {
                    continue;
                }
                let held = ui_state
                    .hotkey_recorder
                    .as_ref()
                    .map(|r| r.held_vks.clone())
                    .unwrap_or_default();
                let lctrl = held.contains(&0xA2);
                let rctrl = held.contains(&0xA3);
                let lalt = held.contains(&0xA4);
                let ralt = held.contains(&0xA5);
                let lshift = held.contains(&0xA0);
                let rshift = held.contains(&0xA1);
                let lwin = held.contains(&0x5B);
                let rwin = held.contains(&0x5C);

                // Side-specific modifier press (dual-side combos or double-tap)
                if let Some(mk) = vk_to_modifier_key(ev.vk) {
                    let dual_spec: Option<&'static str> = match mk {
                        ModifierKey::LSuper if rwin => Some("LWin+RWin"),
                        ModifierKey::RSuper if lwin => Some("LWin+RWin"),
                        ModifierKey::LCtrl if rctrl => Some("LCtrl+RCtrl"),
                        ModifierKey::RCtrl if lctrl => Some("LCtrl+RCtrl"),
                        ModifierKey::LAlt if ralt => Some("LAlt+RAlt"),
                        ModifierKey::RAlt if lalt => Some("LAlt+RAlt"),
                        ModifierKey::LShift if rshift => Some("LShift+RShift"),
                        ModifierKey::RShift if lshift => Some("LShift+RShift"),
                        _ => None,
                    };
                    let prev_tap = ui_state
                        .hotkey_recorder
                        .as_ref()
                        .and_then(|r| r.last_mod_tap);
                    let double_tap_spec: Option<&'static str> = if dual_spec.is_none()
                        && let Some((prev_mk, prev_t)) = prev_tap
                        && prev_mk == mk
                        && prev_t.elapsed().as_millis() <= 400
                    {
                        match mk {
                            ModifierKey::LCtrl | ModifierKey::RCtrl => Some("Ctrl+Ctrl"),
                            ModifierKey::LAlt | ModifierKey::RAlt => Some("Alt+Alt"),
                            ModifierKey::LShift | ModifierKey::RShift => Some("Shift+Shift"),
                            ModifierKey::LSuper | ModifierKey::RSuper => Some("Win+Win"),
                        }
                    } else {
                        None
                    };
                    if let Some(spec) = dual_spec.or(double_tap_spec) {
                        if let Some(r) = &mut ui_state.hotkey_recorder {
                            r.last_mod_tap = None;
                        }
                        return commit_recorded_hotkey(
                            ui_state,
                            settings,
                            apps,
                            commands,
                            &rec.target_key,
                            spec.to_string(),
                        );
                    } else if let Some(r) = &mut ui_state.hotkey_recorder {
                        r.last_mod_tap = Some((mk, Instant::now()));
                    }
                    continue;
                }

                // Main key via raw VK
                if let Some((kl, single_ok)) = vk_to_key_label(ev.vk, ev.is_extended) {
                    if let Some(r) = &mut ui_state.hotkey_recorder {
                        r.last_mod_tap = None;
                    }
                    let has_ctrl = lctrl || rctrl;
                    let has_alt = lalt || ralt;
                    let has_shift = lshift || rshift;
                    let has_win = lwin || rwin;
                    let has_non_shift_mod = has_ctrl || has_alt || has_win;
                    if !single_ok && !has_non_shift_mod {
                        if let Some(r) = &mut ui_state.hotkey_recorder {
                            r.feedback = HotkeyFeedback::Conflict {
                                attempted: kl,
                                message: "Modifier key required (Ctrl / Alt / Win)".into(),
                            };
                        }
                        return SettingsAction::None;
                    }
                    // Copilot hardware key sends LWin + LShift + F23 (0x86)
                    let spec = if ev.vk == 0x86 && has_win && has_shift && !has_ctrl && !has_alt {
                        "Copilot".to_string()
                    } else {
                        let mut parts: Vec<String> = Vec::new();
                        if has_ctrl {
                            parts.push("Ctrl".into());
                        }
                        if has_alt {
                            parts.push("Alt".into());
                        }
                        if has_shift {
                            parts.push("Shift".into());
                        }
                        if has_win {
                            if lwin && !rwin {
                                parts.push("LWin".into());
                            } else if rwin && !lwin {
                                parts.push("RWin".into());
                            } else {
                                parts.push("Win".into());
                            }
                        }
                        parts.push(kl);
                        parts.join("+")
                    };
                    return commit_recorded_hotkey(
                        ui_state,
                        settings,
                        apps,
                        commands,
                        &rec.target_key,
                        spec,
                    );
                }
            }
            ctx.input.keys.clear();
            ctx.input.text.clear();
            return SettingsAction::None;
        }

        let keys_copy = ctx.input.keys.clone();
        for (k, km) in keys_copy {
            // 1. Side-specific modifier press: detect dual-side combos (e.g. LWin+RWin, LCtrl+RCtrl)
            //    or double-tap modifiers (e.g. Ctrl+Ctrl, Alt+Alt, Shift+Shift, Win+Win)
            if let Key::Modifier(mk) = k {
                let _ = ctx.input.take_key(k);
                ctx.input.text.clear();
                let dual_spec: Option<&'static str> = match mk {
                    ModifierKey::LSuper if km.right_super => Some("LWin+RWin"),
                    ModifierKey::RSuper if km.left_super => Some("LWin+RWin"),
                    ModifierKey::LCtrl if km.right_ctrl => Some("LCtrl+RCtrl"),
                    ModifierKey::RCtrl if km.left_ctrl => Some("LCtrl+RCtrl"),
                    ModifierKey::LAlt if km.right_alt => Some("LAlt+RAlt"),
                    ModifierKey::RAlt if km.left_alt => Some("LAlt+RAlt"),
                    ModifierKey::LShift if km.right_shift => Some("LShift+RShift"),
                    ModifierKey::RShift if km.left_shift => Some("LShift+RShift"),
                    _ => None,
                };
                let double_tap_spec: Option<&'static str> = if dual_spec.is_none()
                    && let Some((prev_mk, prev_t)) = rec.last_mod_tap
                    && prev_mk == mk
                    && prev_t.elapsed().as_millis() <= 400
                {
                    match mk {
                        ModifierKey::LCtrl | ModifierKey::RCtrl => Some("Ctrl+Ctrl"),
                        ModifierKey::LAlt | ModifierKey::RAlt => Some("Alt+Alt"),
                        ModifierKey::LShift | ModifierKey::RShift => Some("Shift+Shift"),
                        ModifierKey::LSuper | ModifierKey::RSuper => Some("Win+Win"),
                    }
                } else {
                    None
                };

                if let Some(spec) = dual_spec.or(double_tap_spec) {
                    if let Some(r) = &mut ui_state.hotkey_recorder {
                        r.last_mod_tap = None;
                    }
                    let spec = spec.to_string();
                    if let Some(owner) =
                        settings.find_hotkey_conflict_resolved(&spec, Some(&rec.target_key), |key| {
                            resolve_hotkey_owner_label(key, apps, commands)
                        })
                    {
                        if let Some(r) = &mut ui_state.hotkey_recorder {
                            r.feedback = HotkeyFeedback::Conflict {
                                attempted: spec,
                                message: format!("Already used by {owner}"),
                            };
                        }
                        return SettingsAction::None;
                    }
                    if rec.target_key == "__launcher__" {
                        settings.hotkey = spec.clone();
                    } else {
                        settings.set_hotkey(&rec.target_key, &spec);
                    }
                    if let Some(r) = &mut ui_state.hotkey_recorder {
                        r.feedback = HotkeyFeedback::Success(spec);
                    }
                    return SettingsAction::Changed {
                        chrome_changed: false,
                        hotkey_changed: true,
                        launch_login_changed: false,
                        clipboard_changed: false,
                        indexer_changed: false,
                        apps_changed: false,
                    };
                } else if let Some(r) = &mut ui_state.hotkey_recorder {
                    r.last_mod_tap = Some((mk, Instant::now()));
                }
                continue;
            }

            // 2. Main keys: letters, digits, punctuation, F1-F24, Copilot, CapsLock, Numpad, Navigation
            let (key_label, single_key_ok) = match k {
                Key::Space => (Some("Space".to_string()), false),
                Key::Tab => (Some("Tab".to_string()), false),
                Key::Delete => (Some("Delete".to_string()), false),
                Key::Home => (Some("Home".to_string()), false),
                Key::End => (Some("End".to_string()), false),
                Key::PageUp => (Some("PageUp".to_string()), false),
                Key::PageDown => (Some("PageDown".to_string()), false),
                Key::Left => (Some("Left".to_string()), false),
                Key::Right => (Some("Right".to_string()), false),
                Key::Up => (Some("Up".to_string()), false),
                Key::Down => (Some("Down".to_string()), false),
                Key::CapsLock => (Some("CapsLock".to_string()), true),
                Key::Insert => (Some("Insert".to_string()), true),
                Key::PrintScreen => (Some("PrintScreen".to_string()), true),
                Key::Pause => (Some("Pause".to_string()), true),
                Key::ScrollLock => (Some("ScrollLock".to_string()), true),
                Key::Fn(n) if (1..=24).contains(&n) => (Some(format!("F{n}")), true),
                Key::Numpad(c) => (Some(format!("Num{c}")), true),
                Key::NumpadEnter => (Some("NumEnter".to_string()), true),
                Key::Char(c)
                    if c.is_ascii_alphanumeric()
                        || matches!(
                            c,
                            '-' | '=' | '[' | ']' | '\\' | ';' | '\'' | ',' | '.' | '/' | '`'
                        ) =>
                {
                    (Some(c.to_ascii_uppercase().to_string()), false)
                }
                _ => (None, false),
            };
            if let Some(kl) = key_label {
                let _ = ctx.input.take_key(k);
                ctx.input.text.clear();
                if let Some(r) = &mut ui_state.hotkey_recorder {
                    r.last_mod_tap = None;
                }
                let has_mod = km.alt || km.ctrl || km.command || km.super_key || km.shift;
                let has_non_shift_mod = km.alt || km.ctrl || km.command || km.super_key;
                if !single_key_ok && !has_non_shift_mod {
                    if let Some(r) = &mut ui_state.hotkey_recorder {
                        r.feedback = HotkeyFeedback::Conflict {
                            attempted: kl,
                            message: "Modifier key required (Ctrl / Alt / Win)".into(),
                        };
                    }
                    return SettingsAction::None;
                }

                // Windows 11 Copilot hardware key emits LWin + Shift + F23
                let spec = if k == Key::Fn(23) && km.super_key && km.shift && !km.ctrl && !km.alt {
                    "Copilot".to_string()
                } else {
                    let mut parts: Vec<String> = Vec::new();
                    if km.ctrl || km.command {
                        parts.push("Ctrl".into());
                    }
                    if km.alt {
                        parts.push("Alt".into());
                    }
                    if km.shift {
                        parts.push("Shift".into());
                    }
                    if km.super_key {
                        if km.left_super && !km.right_super {
                            parts.push("LWin".into());
                        } else if km.right_super && !km.left_super {
                            parts.push("RWin".into());
                        } else {
                            parts.push("Win".into());
                        }
                    }
                    if has_mod || single_key_ok {
                        parts.push(kl);
                    }
                    parts.join("+")
                };

                if let Some(owner) =
                    settings.find_hotkey_conflict_resolved(&spec, Some(&rec.target_key), |key| {
                        resolve_hotkey_owner_label(key, apps, commands)
                    })
                {
                    if let Some(r) = &mut ui_state.hotkey_recorder {
                        r.feedback = HotkeyFeedback::Conflict {
                            attempted: spec,
                            message: format!("Already used by {owner}"),
                        };
                    }
                    return SettingsAction::None;
                }

                if rec.target_key == "__launcher__" {
                    settings.hotkey = spec.clone();
                } else {
                    settings.set_hotkey(&rec.target_key, &spec);
                }
                if let Some(r) = &mut ui_state.hotkey_recorder {
                    r.feedback = HotkeyFeedback::Success(spec);
                }
                return SettingsAction::Changed {
                    chrome_changed: false,
                    hotkey_changed: true,
                    launch_login_changed: false,
                    clipboard_changed: false,
                    indexer_changed: false,
                    apps_changed: false,
                };
            }
        }
        ctx.input.text.clear();
        return SettingsAction::None;
    }

    // 2. Ctrl+F focuses Global Settings Search
    if mods.command && ctx.input.take_key(Key::Char('f')) {
        ui_state.focus = SettingsFocus::SidebarSearch;
        ui_state.open_dropdown = None;
        *caret_anchor = ctx.time;
        return SettingsAction::None;
    }

    // 3. Escape closes dropdown -> clears focus/search -> closes Settings back to Launcher
    if ctx.input.take_key(Key::Escape) {
        if ui_state.open_dropdown.is_some() {
            ui_state.open_dropdown = None;
            return SettingsAction::None;
        }
        if !ui_state.sidebar_search.is_empty() {
            ui_state.sidebar_search.clear();
            ui_state.focus = SettingsFocus::None;
            return SettingsAction::None;
        }
        if ui_state.focus != SettingsFocus::None {
            ui_state.focus = SettingsFocus::None;
            return SettingsAction::None;
        }
        return SettingsAction::Close;
    }

    // 4. Active text input field editing
    match ui_state.focus.clone() {
        SettingsFocus::None => {}
        SettingsFocus::SidebarSearch => {
            edit_single_line(ctx, &mut ui_state.sidebar_search, caret_anchor);
            if ctx.input.take_key(Key::Enter) {
                let hits = search_catalog(&ui_state.sidebar_search);
                if let Some(first) = hits.first() {
                    let anchor = (!first.anchor.is_empty()).then_some(first.anchor);
                    ui_state.select_tab(first.tab, anchor);
                }
            }
        }
        SettingsFocus::ListFilter => {
            edit_single_line(ctx, &mut ui_state.list_filter, caret_anchor);
        }
        SettingsFocus::Alias(key) => {
            let prev = ui_state.alias_draft.clone();
            edit_single_line(ctx, &mut ui_state.alias_draft, caret_anchor);
            if ctx.input.take_key(Key::Enter) {
                settings.set_alias(&key, &ui_state.alias_draft);
                ui_state.focus = SettingsFocus::None;
                return SettingsAction::simple_changed();
            }
            if ui_state.alias_draft != prev {
                settings.set_alias(&key, &ui_state.alias_draft);
                return SettingsAction::simple_changed();
            }
        }
        SettingsFocus::CalcRemBase => {
            let prev = ui_state.calc_rem_draft.clone();
            if ctx.input.take_key(Key::Backspace) {
                if mods.command {
                    ui_state.calc_rem_draft.clear();
                } else {
                    ui_state.calc_rem_draft.pop();
                }
                *caret_anchor = ctx.time;
            }
            if !ctx.input.text.is_empty() {
                let typed = std::mem::take(&mut ctx.input.text);
                for ch in typed.chars() {
                    if ui_state.calc_rem_draft.len() < 7
                        && (ch.is_ascii_digit()
                            || (ch == '.' && !ui_state.calc_rem_draft.contains('.')))
                    {
                        ui_state.calc_rem_draft.push(ch);
                        *caret_anchor = ctx.time;
                    }
                }
            }
            if ctx.input.take_key(Key::Enter) {
                if let Ok(v) = ui_state.calc_rem_draft.trim().parse::<f32>()
                    && (4.0..=128.0).contains(&v)
                {
                    settings.calc_rem_base_px = v;
                    ui_state.calc_rem_draft = format_rem_px(v);
                    ui_state.focus = SettingsFocus::None;
                    return SettingsAction::simple_changed();
                }
                ui_state.calc_rem_draft = format_rem_px(settings.calc_rem_base_px);
                ui_state.focus = SettingsFocus::None;
            } else if ui_state.calc_rem_draft != prev
                && let Ok(v) = ui_state.calc_rem_draft.trim().parse::<f32>()
                && (4.0..=128.0).contains(&v)
                && (v - settings.calc_rem_base_px).abs() > f32::EPSILON
            {
                settings.calc_rem_base_px = v;
                return SettingsAction::simple_changed();
            }
        }
        SettingsFocus::ExcludeInput => {
            edit_single_line(ctx, &mut ui_state.exclude_draft, caret_anchor);
            if ctx.input.take_key(Key::Enter) {
                let val = ui_state.exclude_draft.trim().to_string();
                if !val.is_empty() && !settings.excluded_paths.contains(&val) {
                    settings.excluded_paths.push(val);
                    ui_state.exclude_draft.clear();
                    return SettingsAction::Changed {
                        chrome_changed: false,
                        hotkey_changed: false,
                        launch_login_changed: false,
                        clipboard_changed: false,
                        indexer_changed: true,
                        apps_changed: false,
                    };
                }
            }
        }
        SettingsFocus::ClipExcludeAppInput => {
            edit_single_line(ctx, &mut ui_state.clip_exclude_draft, caret_anchor);
            if ctx.input.take_key(Key::Enter) {
                let val = ui_state.clip_exclude_draft.trim().to_string();
                if !val.is_empty()
                    && !settings
                        .clipboard_excluded_apps
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case(&val))
                {
                    settings.clipboard_excluded_apps.push(val);
                    ui_state.clip_exclude_draft.clear();
                    return SettingsAction::Changed {
                        chrome_changed: false,
                        hotkey_changed: false,
                        launch_login_changed: false,
                        clipboard_changed: true,
                        indexer_changed: false,
                        apps_changed: false,
                    };
                }
            }
        }
        SettingsFocus::NewQuicklinkName => {
            edit_single_line(ctx, &mut ui_state.new_ql_name, caret_anchor);
            if ctx.input.take_key(Key::Tab) {
                ui_state.focus = SettingsFocus::NewQuicklinkTarget;
            }
        }
        SettingsFocus::NewQuicklinkTarget => {
            edit_single_line(ctx, &mut ui_state.new_ql_target, caret_anchor);
        }
        SettingsFocus::NewSnippetName => {
            edit_single_line(ctx, &mut ui_state.new_sn_name, caret_anchor);
            if ctx.input.take_key(Key::Tab) {
                ui_state.focus = SettingsFocus::NewSnippetKeyword;
            }
        }
        SettingsFocus::NewSnippetKeyword => {
            edit_single_line(ctx, &mut ui_state.new_sn_kw, caret_anchor);
            if ctx.input.take_key(Key::Tab) {
                ui_state.focus = SettingsFocus::NewSnippetContent;
            }
        }
        SettingsFocus::NewSnippetContent => {
            edit_single_line(ctx, &mut ui_state.new_sn_content, caret_anchor);
        }
        SettingsFocus::WmCmdName => {
            if let WmSubView::CreateCommand(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.name, caret_anchor);
                if ctx.input.take_key(Key::Tab) {
                    ui_state.focus = SettingsFocus::WmCmdWidth;
                }
            }
        }
        SettingsFocus::WmCmdWidth => {
            if let WmSubView::CreateCommand(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.width_text, caret_anchor);
                d.width_text.retain(|c| c.is_ascii_digit() || c == '.');
                if ctx.input.take_key(Key::Tab) {
                    ui_state.focus = SettingsFocus::WmCmdHeight;
                }
            }
        }
        SettingsFocus::WmCmdHeight => {
            if let WmSubView::CreateCommand(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.height_text, caret_anchor);
                d.height_text.retain(|c| c.is_ascii_digit() || c == '.');
                if ctx.input.take_key(Key::Tab) {
                    ui_state.focus = SettingsFocus::WmCmdOffsetX;
                }
            }
        }
        SettingsFocus::WmCmdOffsetX => {
            if let WmSubView::CreateCommand(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.offset_x_text, caret_anchor);
                d.offset_x_text.retain(|c| c.is_ascii_digit() || c == '-');
                if ctx.input.take_key(Key::Tab) {
                    ui_state.focus = SettingsFocus::WmCmdOffsetY;
                }
            }
        }
        SettingsFocus::WmCmdOffsetY => {
            if let WmSubView::CreateCommand(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.offset_y_text, caret_anchor);
                d.offset_y_text.retain(|c| c.is_ascii_digit() || c == '-');
            }
        }
        SettingsFocus::WmLayoutName => {
            if let WmSubView::CreateLayout(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.name, caret_anchor);
            }
        }
        SettingsFocus::WmLayoutAppSearch => {
            if let WmSubView::CreateLayout(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.app_search, caret_anchor);
            }
        }
        SettingsFocus::WmLayoutEntryW => {
            if let WmSubView::CreateLayout(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.width_text, caret_anchor);
                d.width_text.retain(|c| c.is_ascii_digit() || c == '.');
                d.sync_selected_fields();
                if ctx.input.take_key(Key::Tab) {
                    ui_state.focus = SettingsFocus::WmLayoutEntryH;
                }
            }
        }
        SettingsFocus::WmLayoutEntryH => {
            if let WmSubView::CreateLayout(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.height_text, caret_anchor);
                d.height_text.retain(|c| c.is_ascii_digit() || c == '.');
                d.sync_selected_fields();
                if ctx.input.take_key(Key::Tab) {
                    ui_state.focus = SettingsFocus::WmLayoutEntryOx;
                }
            }
        }
        SettingsFocus::WmLayoutEntryOx => {
            if let WmSubView::CreateLayout(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.offset_x_text, caret_anchor);
                d.offset_x_text.retain(|c| c.is_ascii_digit() || c == '-');
                d.sync_selected_fields();
                if ctx.input.take_key(Key::Tab) {
                    ui_state.focus = SettingsFocus::WmLayoutEntryOy;
                }
            }
        }
        SettingsFocus::WmLayoutEntryOy => {
            if let WmSubView::CreateLayout(d) = &mut ui_state.wm_subview {
                edit_single_line(ctx, &mut d.offset_y_text, caret_anchor);
                d.offset_y_text.retain(|c| c.is_ascii_digit() || c == '-');
                d.sync_selected_fields();
            }
        }
    }

    SettingsAction::None
}

fn edit_single_line(ctx: &mut Context, buf: &mut String, caret_anchor: &mut f64) {
    let mods = ctx.input.modifiers;
    if ctx.input.take_key(Key::Backspace) {
        if mods.command {
            buf.clear();
        } else {
            buf.pop();
        }
        *caret_anchor = ctx.time;
    }
    if !ctx.input.text.is_empty() {
        let typed = std::mem::take(&mut ctx.input.text);
        let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
        if !clean.is_empty() {
            buf.push_str(&clean);
            *caret_anchor = ctx.time;
        }
    }
}

fn search_catalog(query: &str) -> Vec<&'static SearchCatalogEntry> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    let mut scored: Vec<(i32, usize, &'static SearchCatalogEntry)> = Vec::new();
    for (idx, entry) in SEARCH_CATALOG.iter().enumerate() {
        let t_low = entry.title.to_ascii_lowercase();
        let s_low = entry.section.to_ascii_lowercase();
        let mut all_hit = true;
        let mut title_hits = 0usize;
        let mut total_score = 0i32;
        for term in &terms {
            if let Some(sc) = fuzzy_score(term, &t_low) {
                title_hits += 1;
                total_score += sc + 200;
            } else if let Some(sc) = fuzzy_score(term, entry.keywords) {
                total_score += sc;
            } else if let Some(sc) = fuzzy_score(term, &s_low) {
                total_score += sc;
            } else {
                all_hit = false;
                break;
            }
        }
        if all_hit {
            let band = if title_hits == terms.len() {
                2_000_000
            } else if title_hits > 0 {
                1_000_000
            } else {
                0
            };
            let pane_bonus = if entry.is_pane { 500_000 } else { 0 };
            scored.push((band + pane_bonus + total_score, idx, entry));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().take(24).map(|(_, _, e)| e).collect()
}

/// Main Settings window renderer (`900×700`, `232pt` sidebar / `668pt` detail).
#[allow(clippy::too_many_arguments)]
pub fn draw_settings_window(
    ctx: &mut Context,
    ui_state: &mut SettingsUiState,
    settings: &mut AtlasSettings,
    data_dir: &Path,
    apps: &[AppEntry],
    commands: &[BuiltinCommand],
    gpu_icons: &HashMap<String, ImageId>,
    emoji_raster: &EmojiRasterCache,
    gpu_emojis: &mut HashMap<String, ImageId>,
    frecency_empty: bool,
    calc_rates_status: &str,
    tokens: PaletteTokens,
    dark: bool,
    caret_anchor: f64,
    waker_slot: &Arc<Mutex<Option<Waker>>>,
) -> SettingsAction {
    // 0. Drain completed native Windows file/folder dialog results
    let pending: Vec<PendingDialogResult> = ui_state
        .pending_dialog_results
        .lock()
        .unwrap()
        .drain(..)
        .collect();
    for res in pending {
        match res {
            PendingDialogResult::FileSearchScope(path) => {
                if !settings
                    .file_search_scopes
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&path))
                {
                    settings.file_search_scopes.push(path);
                    return SettingsAction::Changed {
                        chrome_changed: false,
                        hotkey_changed: false,
                        launch_login_changed: false,
                        clipboard_changed: false,
                        indexer_changed: true,
                        apps_changed: false,
                    };
                }
            }
            PendingDialogResult::AppSearchScope(path) => {
                if !settings
                    .app_search_scopes
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&path))
                {
                    settings.app_search_scopes.push(path);
                    return SettingsAction::Changed {
                        chrome_changed: false,
                        hotkey_changed: false,
                        launch_login_changed: false,
                        clipboard_changed: false,
                        indexer_changed: false,
                        apps_changed: true,
                    };
                }
            }
            PendingDialogResult::ExportBackup(dest) => {
                match export_backup_to_file(&dest, data_dir, settings, ui_state.backup_sel) {
                    Ok(n) => {
                        let fname = dest
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("backup.atlas.json");
                        ui_state.backup_status =
                            Some((true, format!("Exported {n} sections to {fname}")));
                        return SettingsAction::Toast(format!("Exported backup ({fname})"));
                    }
                    Err(e) => {
                        ui_state.backup_status = Some((false, format!("Export failed: {e}")));
                        return SettingsAction::ErrorToast("Backup export failed".into());
                    }
                }
            }
            PendingDialogResult::ImportBackup(src) => {
                match import_backup_from_file(&src, data_dir, settings) {
                    Ok(n) => {
                        ui_state.backup_status =
                            Some((true, format!("Imported {n} sections from backup")));
                        return SettingsAction::ReloadAllFromDisk;
                    }
                    Err(e) => {
                        ui_state.backup_status = Some((false, format!("Import failed: {e}")));
                        return SettingsAction::ErrorToast("Invalid backup file".into());
                    }
                }
            }
        }
    }

    let screen = ctx.screen;
    let sidebar_rect = rect(0.0, 0.0, SIDEBAR_WIDTH, screen.height());
    let detail_rect = rect(SIDEBAR_WIDTH, 0.0, screen.width() - SIDEBAR_WIDTH, screen.height());
    let toolbar_rect = rect(SIDEBAR_WIDTH, 0.0, detail_rect.width(), TOOLBAR_HEIGHT);
    let body_rect = rect(
        SIDEBAR_WIDTH,
        TOOLBAR_HEIGHT,
        detail_rect.width(),
        screen.height() - TOOLBAR_HEIGHT,
    );

    let bg_layer = ctx.layer(Id::new("settings_chrome"), Order::Content);
    let bar_layer = ctx.layer(Id::new("settings_toolbar"), Order::Bar);
    let popup_open_start = ui_state.open_dropdown;
    let rec_open_start = ui_state.hotkey_recorder.is_some();
    let interactive = popup_open_start.is_none() && !rec_open_start;
    let blink = ((ctx.time - caret_anchor) % 1.06) < 0.56;

    // Two-column surface wash + divider
    {
        let mut p = ctx.painter(bg_layer, screen);
        let sidebar_wash = if dark {
            Color::rgba(0.06, 0.065, 0.075, 0.34)
        } else {
            Color::rgba(0.0, 0.0, 0.0, 0.035)
        };
        p.fill(sidebar_rect, Corner::Radius(0.0), sidebar_wash);
        p.line(
            vec2(SIDEBAR_WIDTH, 0.0),
            vec2(SIDEBAR_WIDTH, screen.height()),
            1.0,
            tokens.separator(),
        );
    }

    // ==================== 1. LEFT SIDEBAR (232 pt, 100% Duotone Nucleo Icons) ====================
    let sb_pad = 12.0;
    let search_r = rect(sb_pad, 14.0, SIDEBAR_WIDTH - sb_pad * 2.0, 30.0);
    let search_resp =
        ctx.interact(Id::new("set_sb_search"), search_r, sidebar_rect, bar_layer, Sense::Click);
    if search_resp.hovered && interactive {
        ctx.cursor = Cursor::Text;
    }
    if search_resp.clicked && interactive {
        ui_state.focus = SettingsFocus::SidebarSearch;
    }
    let clear_r = rect(search_r.max.x - 24.0, search_r.center().y - 9.0, 18.0, 18.0);
    let clear_resp = (!ui_state.sidebar_search.is_empty()).then(|| {
        ctx.interact(Id::new("set_sb_search_clr"), clear_r, sidebar_rect, bar_layer, Sense::Click)
    });
    if let Some(cr) = &clear_resp {
        if cr.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        if cr.clicked {
            ui_state.sidebar_search.clear();
            ui_state.focus = SettingsFocus::None;
        }
    }
    {
        let ph = if ui_state.sidebar_search.is_empty() {
            "Search settings..."
        } else {
            &ui_state.sidebar_search
        };
        let sl = ctx.text.layout(ph, &TextStyle::new(13.0).weight(Weight::Medium));
        let mut p = ctx.painter(bar_layer, sidebar_rect);
        let focused = ui_state.focus == SettingsFocus::SidebarSearch;
        p.fill(search_r, Corner::Radius(8.0), tokens.card_fill());
        p.stroke(
            search_r,
            Corner::Radius(8.0),
            1.0,
            if focused { Color::hex(0x0A84FF).fade(0.85) } else { tokens.border() },
        );
        p.icon(
            vec2(search_r.min.x + 14.0, search_r.center().y),
            13.5,
            Icon::Search,
            tokens.text_tertiary(),
        );
        let tx = search_r.min.x + 28.0;
        let ty = search_r.center().y - sl.size.y * 0.5;
        p.text(
            vec2(tx, ty),
            &sl,
            if ui_state.sidebar_search.is_empty() {
                tokens.text_tertiary()
            } else {
                tokens.text_primary()
            },
        );
        if focused && blink {
            let cx = if ui_state.sidebar_search.is_empty() {
                tx
            } else {
                tx + sl.size.x + 1.0
            };
            p.fill(
                rect(cx, ty + 1.0, 1.5, sl.size.y - 2.0),
                Corner::Radius(0.75),
                tokens.text_primary(),
            );
        }
        if !ui_state.sidebar_search.is_empty() {
            p.icon(clear_r.center(), 10.5, Icon::Close, tokens.text_secondary());
        }
    }

    let sb_list_r = rect(0.0, 54.0, SIDEBAR_WIDTH, screen.height() - 58.0);
    if !ui_state.sidebar_search.trim().is_empty() {
        let hits = search_catalog(&ui_state.sidebar_search);
        let mut sy = sb_list_r.min.y + 4.0;
        let hdr_l = ctx.text.layout("Results", &TextStyle::new(11.5).weight(Weight::Semibold));
        ctx.painter(bg_layer, sb_list_r)
            .text(vec2(18.0, sy), &hdr_l, tokens.text_tertiary());
        sy += 22.0;

        if hits.is_empty() {
            let no_l = ctx
                .text
                .layout("No matching settings", &TextStyle::new(12.5).weight(Weight::Medium));
            ctx.painter(bg_layer, sb_list_r)
                .text(vec2(18.0, sy + 8.0), &no_l, tokens.text_tertiary());
        } else {
            for (i, entry) in hits.iter().enumerate() {
                let row_r = rect(10.0, sy, SIDEBAR_WIDTH - 20.0, 42.0);
                if row_r.max.y > sb_list_r.max.y {
                    break;
                }
                let resp = ctx.interact(
                    Id::new(("set_srch_row", i)),
                    row_r,
                    sb_list_r,
                    bg_layer,
                    Sense::Click,
                );
                if resp.hovered && interactive {
                    ctx.cursor = Cursor::Pointer;
                }
                if resp.clicked && interactive {
                    let anchor = (!entry.anchor.is_empty()).then_some(entry.anchor);
                    ui_state.select_tab(entry.tab, anchor);
                }
                let tl = ctx
                    .text
                    .layout(entry.title, &TextStyle::new(13.0).weight(Weight::Medium));
                let crumb = if entry.is_pane {
                    entry.tab.title().to_string()
                } else {
                    format!("{} › {}", entry.tab.title(), entry.section)
                };
                let bl = ctx
                    .text
                    .layout(&crumb, &TextStyle::new(11.0).weight(Weight::Regular));
                let mut p = ctx.painter(bg_layer, sb_list_r);
                if resp.hovered && interactive {
                    p.fill(row_r, Corner::Radius(8.0), tokens.row_hover());
                }
                let icon_r =
                    Rect::from_center_size(vec2(row_r.min.x + 18.0, row_r.center().y), vec2(20.0, 20.0));
                draw_duotone_icon(
                    &mut p,
                    icon_r,
                    gpu_icons.get(entry.tab.duotone_icon_key()).copied(),
                    entry.tab.fallback_icon(),
                    tokens,
                );
                p.text(vec2(row_r.min.x + 36.0, row_r.min.y + 6.0), &tl, tokens.text_primary());
                p.text(
                    vec2(row_r.min.x + 36.0, row_r.min.y + 23.0),
                    &bl,
                    tokens.text_tertiary(),
                );
                sy += 44.0;
            }
        }
    } else {
        let mut sy = sb_list_r.min.y + 4.0;
        let sec_style = TextStyle::new(11.5).weight(Weight::Semibold);
        let tab_style = TextStyle::new(13.0).weight(Weight::Medium);
        let tab_sel_style = TextStyle::new(13.0).weight(Weight::Semibold);

        for tab in SettingsTab::ALL {
            if let Some(sec) = tab.section_header() {
                sy += 10.0;
                let sl = ctx.text.layout(sec, &sec_style);
                ctx.painter(bg_layer, sb_list_r)
                    .text(vec2(18.0, sy), &sl, tokens.text_tertiary());
                sy += 20.0;
            }
            let row_r = rect(10.0, sy, SIDEBAR_WIDTH - 20.0, 32.0);
            let resp =
                ctx.interact(Id::new(("set_tab", tab)), row_r, sb_list_r, bg_layer, Sense::Click);
            if resp.hovered && interactive {
                ctx.cursor = Cursor::Pointer;
            }
            if resp.clicked && interactive {
                ui_state.select_tab(tab, None);
            }
            let selected = ui_state.tab == tab;
            let tl = ctx
                .text
                .layout(tab.title(), if selected { &tab_sel_style } else { &tab_style });
            let mut p = ctx.painter(bg_layer, sb_list_r);
            if selected {
                // Refined Raycast-style glass selection pill so the crisp Duotone icon pops cleanly
                let sel_fill = if dark {
                    Color::rgba(0.24, 0.30, 0.42, 0.62)
                } else {
                    Color::rgba(0.11, 0.45, 0.96, 0.16)
                };
                p.fill(row_r, Corner::Radius(8.0), sel_fill);
                p.stroke(
                    row_r,
                    Corner::Radius(8.0),
                    0.8,
                    if dark { Color::white(0.10) } else { Color::hex(0x0A84FF).fade(0.26) },
                );
            } else if resp.hovered && interactive {
                p.fill(row_r, Corner::Radius(8.0), tokens.row_hover());
            }
            let icon_r =
                Rect::from_center_size(vec2(row_r.min.x + 17.0, row_r.center().y), vec2(20.0, 20.0));
            draw_duotone_icon(
                &mut p,
                icon_r,
                gpu_icons.get(tab.duotone_icon_key()).copied(),
                tab.fallback_icon(),
                tokens,
            );
            p.text(
                vec2(row_r.min.x + 34.0, row_r.center().y - tl.size.y * 0.5),
                &tl,
                tokens.text_primary(),
            );
            sy += 35.0;
        }
    }

    // ==================== 2. RIGHT UNIFIED TOOLBAR (52 pt + Minimize/Close + Extension Master Toggle!) ====================
    let mut action = SettingsAction::None;
    let nav_pill_r = rect(SIDEBAR_WIDTH + 18.0, 12.0, 62.0, 28.0);
    let back_r = rect(nav_pill_r.min.x, nav_pill_r.min.y, 31.0, 28.0);
    let fwd_r = rect(nav_pill_r.min.x + 31.0, nav_pill_r.min.y, 31.0, 28.0);
    let close_r = rect(screen.max.x - 42.0, 12.0, 28.0, 28.0);
    let min_r = rect(close_r.min.x - 34.0, 12.0, 28.0, 28.0);

    let can_back = !ui_state.back_stack.is_empty();
    let can_fwd = !ui_state.forward_stack.is_empty();
    let back_resp =
        ctx.interact(Id::new("set_nav_back"), back_r, toolbar_rect, bar_layer, Sense::Click);
    let fwd_resp =
        ctx.interact(Id::new("set_nav_fwd"), fwd_r, toolbar_rect, bar_layer, Sense::Click);
    let min_resp =
        ctx.interact(Id::new("set_min_btn"), min_r, toolbar_rect, bar_layer, Sense::Click);
    let close_resp =
        ctx.interact(Id::new("set_close_btn"), close_r, toolbar_rect, bar_layer, Sense::Click);
    let drag_r = rect(nav_pill_r.max.x + 8.0, 0.0, (min_r.min.x - nav_pill_r.max.x - 104.0).max(40.0), TOOLBAR_HEIGHT);
    let drag_resp =
        ctx.interact(Id::new("set_tb_drag"), drag_r, toolbar_rect, bar_layer, Sense::Click);
    if drag_resp.pressed && interactive {
        ctx.drag_window();
    }
    if ((back_resp.hovered && can_back)
        || (fwd_resp.hovered && can_fwd)
        || min_resp.hovered
        || close_resp.hovered)
        && interactive
    {
        ctx.cursor = Cursor::Pointer;
    }
    if back_resp.clicked && can_back && interactive {
        ui_state.go_back();
    }
    if fwd_resp.clicked && can_fwd && interactive {
        ui_state.go_forward();
    }
    if min_resp.clicked && interactive {
        ctx.minimize_window();
    }
    if close_resp.clicked && interactive {
        ui_state.close_hotkey_recorder();
        return SettingsAction::Close;
    }

    {
        let title_l = ctx
            .text
            .layout(ui_state.tab.title(), &TextStyle::new(15.5).weight(Weight::Semibold));
        let mut p = ctx.painter(bar_layer, toolbar_rect);
        p.fill(nav_pill_r, Corner::Capsule, tokens.card_fill());
        p.stroke(nav_pill_r, Corner::Capsule, 0.9, tokens.border());
        if back_resp.hovered && can_back && interactive {
            p.fill(back_r, Corner::Capsule, tokens.row_hover());
        }
        if fwd_resp.hovered && can_fwd && interactive {
            p.fill(fwd_r, Corner::Capsule, tokens.row_hover());
        }
        p.line(
            vec2(nav_pill_r.center().x, nav_pill_r.min.y + 6.0),
            vec2(nav_pill_r.center().x, nav_pill_r.max.y - 6.0),
            1.0,
            tokens.separator(),
        );
        p.icon(
            back_r.center(),
            13.0,
            Icon::ChevronLeft,
            if can_back { tokens.text_primary() } else { tokens.text_tertiary().fade(0.45) },
        );
        p.icon(
            fwd_r.center(),
            13.0,
            Icon::ChevronRight,
            if can_fwd { tokens.text_primary() } else { tokens.text_tertiary().fade(0.45) },
        );
        p.text(
            vec2(nav_pill_r.max.x + 14.0, toolbar_rect.center().y - title_l.size.y * 0.5),
            &title_l,
            tokens.text_primary(),
        );
        if min_resp.hovered && interactive {
            p.fill(min_r, Corner::Radius(7.0), tokens.row_hover());
        }
        p.line(
            vec2(min_r.center().x - 5.5, min_r.center().y + 1.0),
            vec2(min_r.center().x + 5.5, min_r.center().y + 1.0),
            1.6,
            tokens.text_secondary(),
        );
        if close_resp.hovered && interactive {
            p.fill(close_r, Corner::Radius(7.0), tokens.row_hover());
        }
        p.icon(close_r.center(), 14.0, Icon::Close, tokens.text_secondary());
        p.line(
            vec2(SIDEBAR_WIDTH, TOOLBAR_HEIGHT),
            vec2(screen.width(), TOOLBAR_HEIGHT),
            1.0,
            tokens.separator(),
        );
    }

    // Raycast-style Master Enable Toggle directly inside the Top Toolbar for every Extension tab!
    let master_toggle_target = match ui_state.tab {
        SettingsTab::Applications => Some(("tb_en_apps", &mut settings.enabled_apps, false)),
        SettingsTab::Calculator => Some(("tb_en_calc", &mut settings.enabled_calculator, false)),
        SettingsTab::Commands => Some(("tb_en_cmds", &mut settings.enabled_commands, false)),
        SettingsTab::Quicklinks => Some(("tb_en_ql", &mut settings.enabled_quicklinks, false)),
        SettingsTab::Clipboard => Some(("tb_en_clip", &mut settings.enabled_clipboard, true)),
        SettingsTab::FileSearch => Some(("tb_en_fs", &mut settings.enabled_file_search, false)),
        SettingsTab::Emoji => Some(("tb_en_emoji", &mut settings.enabled_emoji, false)),
        SettingsTab::Snippets => Some(("tb_en_sn", &mut settings.enabled_snippets, false)),
        SettingsTab::WindowManagement => Some(("tb_en_wm", &mut settings.enabled_window_mgmt, false)),
        _ => None,
    };
    if let Some((tid, flag, is_clip)) = master_toggle_target {
        let tb_row = rect(min_r.min.x - 84.0, 0.0, 74.0, TOOLBAR_HEIGHT);
        if draw_glass_toggle(ctx, bar_layer, toolbar_rect, tb_row, tid, flag, interactive) {
            action = SettingsAction::Changed {
                chrome_changed: false,
                hotkey_changed: false,
                launch_login_changed: false,
                clipboard_changed: is_clip,
                indexer_changed: false,
                apps_changed: false,
            };
        }
    }

    // ==================== 3. SCROLLABLE RIGHT DETAIL PANE (668 pt) ====================
    let mut dropdown_anchor = Rect::default();
    let pad_x = 24.0;
    let content_x = body_rect.min.x + pad_x;
    let content_w = body_rect.width() - pad_x * 2.0;
    let scroll = ui_state.detail_scroll;
    let mut y = body_rect.min.y + 18.0 - scroll;

    let mut anchor_y_found: Option<f32> = None;
    let mut mark_anchor = |id: &str, cur_y: f32, ui_st: &mut SettingsUiState| -> f32 {
        if ui_st.pending_anchor == Some(id) {
            anchor_y_found = Some(cur_y + scroll - body_rect.min.y);
        }
        ui_st.flash_alpha(id)
    };

    let detail_layer = ctx.layer(Id::new("settings_detail"), Order::Content);

    match ui_state.tab {
        SettingsTab::General => {
            // --- Global Shortcuts ---
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Global Shortcuts", tokens);
            let row_r = rect(content_x, y, content_w, ROW_H);
            let flash = mark_anchor("hotkey", y, ui_state);
            draw_card_bg(ctx, detail_layer, body_rect, row_r, tokens);
            draw_row_title_sub(ctx, detail_layer, body_rect, row_r, "Show Launcher", None, flash, tokens);

            let rec_r = rect(row_r.max.x - 134.0, row_r.center().y - 12.0, 120.0, 24.0);
            let is_rec = ui_state
                .hotkey_recorder
                .as_ref()
                .is_some_and(|r| r.target_key == "__launcher__");
            let rec_resp =
                ctx.interact(Id::new("set_hk_rec"), rec_r, body_rect, detail_layer, Sense::Click);
            if rec_resp.hovered && interactive {
                ctx.cursor = Cursor::Pointer;
            }
            if rec_resp.clicked && interactive {
                ui_state.open_hotkey_recorder(
                    "__launcher__".into(),
                    "Show Launcher".into(),
                    Some("nucleo:AtlasSettings".into()),
                    rec_r,
                );
            }
            draw_shortcut_well(ctx, detail_layer, body_rect, rec_r, &settings.hotkey, is_rec, tokens);
            y = row_r.max.y + 20.0;

            // --- General ---
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "General", tokens);
            let g_rows = [ROW_H, 54.0, 54.0, ROW_H];
            let g_card = rect(content_x, y, content_w, g_rows.iter().sum());
            draw_card_bg(ctx, detail_layer, body_rect, g_card, tokens);

            let r1 = rect(content_x, y, content_w, g_rows[0]);
            let f1 = mark_anchor("launch_login", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, r1, "Launch at login", None, f1, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, r1, "tog_login", &mut settings.launch_at_login, interactive) {
                action = SettingsAction::Changed {
                    chrome_changed: false,
                    hotkey_changed: false,
                    launch_login_changed: true,
                    clipboard_changed: false,
                    indexer_changed: false,
                    apps_changed: false,
                };
            }
            y += g_rows[0];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let r2 = rect(content_x, y, content_w, g_rows[1]);
            let f2 = mark_anchor("pop_root", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, r2, "Pop to Root Search", Some("Reset back to Root Search after hiding the launcher."), f2, tokens);
            let pop_btn = draw_dropdown_pill(ctx, detail_layer, body_rect, r2, "dd_pop_root", pop_to_root_label(settings.pop_to_root_secs), ui_state.open_dropdown == Some(SettingsDropdown::PopToRoot), interactive, tokens);
            if pop_btn.1 {
                ui_state.open_dropdown = if popup_open_start == Some(SettingsDropdown::PopToRoot) { None } else { Some(SettingsDropdown::PopToRoot) };
            }
            if ui_state.open_dropdown == Some(SettingsDropdown::PopToRoot) {
                dropdown_anchor = pop_btn.0;
            }
            y += g_rows[1];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let r3 = rect(content_x, y, content_w, g_rows[2]);
            let f3 = mark_anchor("esc_behavior", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, r3, "Escape Key Behavior", Some("When the search field is empty."), f3, tokens);
            let esc_lbl = if settings.escape_closes_window { "Close and pop to root" } else { "Navigate back or close" };
            let esc_btn = draw_dropdown_pill(ctx, detail_layer, body_rect, r3, "dd_esc_beh", esc_lbl, ui_state.open_dropdown == Some(SettingsDropdown::EscapeBehavior), interactive, tokens);
            if esc_btn.1 {
                ui_state.open_dropdown = if popup_open_start == Some(SettingsDropdown::EscapeBehavior) { None } else { Some(SettingsDropdown::EscapeBehavior) };
            }
            if ui_state.open_dropdown == Some(SettingsDropdown::EscapeBehavior) {
                dropdown_anchor = esc_btn.0;
            }
            y += g_rows[2];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let r4 = rect(content_x, y, content_w, g_rows[3]);
            let f4 = mark_anchor("dismiss_blur", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, r4, "Auto-dismiss when clicking outside", None, f4, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, r4, "tog_blur", &mut settings.dismiss_on_blur, interactive) {
                action = SettingsAction::simple_changed();
            }
            y = g_card.max.y + 20.0;

            // --- Appearance ---
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Appearance", tokens);
            let a_rows = [ROW_H, ROW_H, ROW_H, 50.0, 126.0];
            let a_card = rect(content_x, y, content_w, a_rows.iter().sum());
            draw_card_bg(ctx, detail_layer, body_rect, a_card, tokens);

            let ar1 = rect(content_x, y, content_w, a_rows[0]);
            let af1 = mark_anchor("appearance", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, ar1, "Appearance", None, af1, tokens);
            let appearance_label = match (settings.dark, settings.theme_style) {
                (true, ThemeStyle::Glass) => "Dark Glass",
                (false, ThemeStyle::Glass) => "Light Glass",
                (true, ThemeStyle::Opaque) => "Dark Opaque",
                (false, ThemeStyle::Opaque) => "Light Opaque",
            };
            let app_btn = draw_dropdown_pill(ctx, detail_layer, body_rect, ar1, "dd_appear", appearance_label, ui_state.open_dropdown == Some(SettingsDropdown::Appearance), interactive, tokens);
            if app_btn.1 {
                ui_state.open_dropdown = if popup_open_start == Some(SettingsDropdown::Appearance) { None } else { Some(SettingsDropdown::Appearance) };
            }
            if ui_state.open_dropdown == Some(SettingsDropdown::Appearance) {
                dropdown_anchor = app_btn.0;
            }
            y += a_rows[0];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let ar2 = rect(content_x, y, content_w, a_rows[1]);
            let af2 = mark_anchor("corner_style", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, ar2, "Corner Style", None, af2, tokens);
            let mut c_idx = match settings.corner_style { CornerStyle::Squircle => 0, CornerStyle::Rounded => 1 };
            let seg_r = rect(ar2.max.x - 178.0, ar2.center().y - 14.0, 164.0, 28.0);
            if draw_inline_segment(ctx, detail_layer, body_rect, seg_r, "seg_corner", &mut c_idx, &["Squircle", "Rounded"], interactive, tokens) {
                settings.corner_style = if c_idx == 0 { CornerStyle::Squircle } else { CornerStyle::Rounded };
                action = SettingsAction::Changed {
                    chrome_changed: true,
                    hotkey_changed: false,
                    launch_login_changed: false,
                    clipboard_changed: false,
                    indexer_changed: false,
                    apps_changed: false,
                };
            }
            y += a_rows[1];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let ar3 = rect(content_x, y, content_w, a_rows[2]);
            let af3 = mark_anchor("animations", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, ar3, "Show animations", None, af3, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, ar3, "tog_anim", &mut settings.animations_enabled, interactive) {
                action = SettingsAction::simple_changed();
            }
            y += a_rows[2];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let ar4 = rect(content_x, y, content_w, a_rows[3]);
            let af4 = mark_anchor("glass_tint", y, ui_state);
            let tint_sub = if tokens.is_opaque() {
                "Unused in Opaque theme".to_string()
            } else {
                format!("{:.0}% frost density", settings.glass_tint * 100.0)
            };
            draw_row_title_sub(ctx, detail_layer, body_rect, ar4, "Glass Tint", Some(&tint_sub), af4, tokens);
            if !tokens.is_opaque() {
                let sl_box = rect(ar4.max.x - 204.0, ar4.center().y - 15.0, 190.0, 30.0);
                let mut t = settings.glass_tint;
                let mut ui = Ui::new(ctx, detail_layer, Id::new("set_tint_sl"), sl_box);
                ui.clip = body_rect;
                if ui.add(Slider::new(&mut t, 0.0..=1.0).width(186.0)).changed() && interactive {
                    settings.glass_tint = t;
                    action = SettingsAction::simple_changed();
                }
            }
            y += a_rows[3];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let ar5 = rect(content_x, y, content_w, a_rows[4]);
            let af5 = mark_anchor("window_mode", y, ui_state);
            draw_row_title_sub_top(ctx, detail_layer, body_rect, ar5, "Window Mode", Some("Choose your preferred mode when opening Atlas."), af5, tokens);
            let exp_r = rect(ar5.max.x - 14.0 - 135.0, ar5.min.y + 14.0, 135.0, 80.0);
            let cmp_r = rect(exp_r.min.x - 10.0 - 135.0, ar5.min.y + 14.0, 135.0, 80.0);
            if draw_window_mode_card(ctx, detail_layer, body_rect, cmp_r, "Compact", true, settings.compact_mode, interactive, tokens, dark) {
                settings.compact_mode = true;
                action = SettingsAction::simple_changed();
            }
            if draw_window_mode_card(ctx, detail_layer, body_rect, exp_r, "Expanded", false, !settings.compact_mode, interactive, tokens, dark) {
                settings.compact_mode = false;
                action = SettingsAction::simple_changed();
            }
            y = a_card.max.y + 20.0;

            // --- Search ---
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Search", tokens);
            let s_rows = [54.0, 54.0, 54.0, 54.0];
            let s_card = rect(content_x, y, content_w, s_rows.iter().sum());
            draw_card_bg(ctx, detail_layer, body_rect, s_card, tokens);

            let sr1 = rect(content_x, y, content_w, s_rows[0]);
            let sf1 = mark_anchor("suggestions", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, sr1, "Show suggestions", Some("Shows your most-used apps and commands when search is empty."), sf1, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, sr1, "tog_sugg", &mut settings.show_suggestions, interactive) {
                action = SettingsAction::simple_changed();
            }
            y += s_rows[0];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let sr2 = rect(content_x, y, content_w, s_rows[1]);
            let sf2 = mark_anchor("files_root", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, sr2, "Include Files in Root Search", Some("Surface matching NTFS files directly in the root search bar."), sf2, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, sr2, "tog_files_root", &mut settings.include_files_in_root, interactive) {
                action = SettingsAction::simple_changed();
            }
            y += s_rows[1];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let sr3 = rect(content_x, y, content_w, s_rows[2]);
            let sf3 = mark_anchor("sensitivity", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, sr3, "Root Search Sensitivity", Some("A lower value allows less exact fuzzy matches."), sf3, tokens);
            let sens_btn = draw_dropdown_pill(ctx, detail_layer, body_rect, sr3, "dd_sens", settings.search_sensitivity.label(), ui_state.open_dropdown == Some(SettingsDropdown::SearchSensitivity), interactive, tokens);
            if sens_btn.1 {
                ui_state.open_dropdown = if popup_open_start == Some(SettingsDropdown::SearchSensitivity) { None } else { Some(SettingsDropdown::SearchSensitivity) };
            }
            if ui_state.open_dropdown == Some(SettingsDropdown::SearchSensitivity) {
                dropdown_anchor = sens_btn.0;
            }
            y += s_rows[2];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let sr4 = rect(content_x, y, content_w, s_rows[3]);
            let sf4 = mark_anchor("reset_ranking", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, sr4, "Learned ranking", Some("Learned privately from the apps and commands you launch."), sf4, tokens);
            if ui_state.confirm_reset_frecency {
                if draw_pill_button(ctx, detail_layer, body_rect, rect(sr4.max.x - 196.0, sr4.center().y - 13.0, 74.0, 26.0), "btn_rf_no", "Cancel", false, true, interactive, tokens) {
                    ui_state.confirm_reset_frecency = false;
                }
                if draw_pill_button(ctx, detail_layer, body_rect, rect(sr4.max.x - 114.0, sr4.center().y - 13.0, 100.0, 26.0), "btn_rf_yes", "Confirm Reset", true, true, interactive, tokens) {
                    ui_state.confirm_reset_frecency = false;
                    action = SettingsAction::ResetFrecency;
                }
            } else if draw_pill_button(ctx, detail_layer, body_rect, rect(sr4.max.x - 94.0, sr4.center().y - 13.0, 80.0, 26.0), "btn_rf", "Reset...", true, !frecency_empty, interactive, tokens) {
                ui_state.confirm_reset_frecency = true;
            }
            y = s_card.max.y + 24.0;
        }

        // ==================== RAYCAST EXTENSION: APPLICATIONS ====================
        SettingsTab::Applications => {
            y = draw_extension_hero(
                ctx, detail_layer, body_rect, content_x, y, content_w,
                gpu_icons.get("set_icon:Applications").copied(), Icon::Grid,
                "Applications", "Quickly launch your installed applications.",
                tokens,
            );

            // Card 1: Hotkey Action
            let hk_row = rect(content_x, y, content_w, 54.0);
            let af = mark_anchor("app_hotkey_act", y, ui_state);
            draw_card_bg(ctx, detail_layer, body_rect, hk_row, tokens);
            draw_row_title_sub(ctx, detail_layer, body_rect, hk_row, "Hotkey Action", Some("Behavior when triggering an application hotkey."), af, tokens);
            let act_btn = draw_dropdown_pill(ctx, detail_layer, body_rect, hk_row, "dd_app_hk", settings.app_hotkey_action.label(), ui_state.open_dropdown == Some(SettingsDropdown::AppHotkeyAction), interactive && settings.enabled_apps, tokens);
            if act_btn.1 {
                ui_state.open_dropdown = if popup_open_start == Some(SettingsDropdown::AppHotkeyAction) { None } else { Some(SettingsDropdown::AppHotkeyAction) };
            }
            if ui_state.open_dropdown == Some(SettingsDropdown::AppHotkeyAction) {
                dropdown_anchor = act_btn.0;
            }
            y = hk_row.max.y + 16.0;

            // Card 2: Search Scopes (with `+` folder picker button)
            let _ = mark_anchor("app_scopes", y, ui_state);
            let default_scopes = default_app_scopes_display();
            let extra_n = settings.app_search_scopes.len();
            let scope_card_h = 54.0 + (default_scopes.len() + extra_n) as f32 * 34.0 + 6.0;
            let scope_card = rect(content_x, y, content_w, scope_card_h);
            draw_card_bg(ctx, detail_layer, body_rect, scope_card, tokens);
            let sh_r = rect(content_x, y, content_w, 54.0);
            draw_row_title_sub(ctx, detail_layer, body_rect, sh_r, "Search Scopes", Some("Pick additional directories to be included when searching for Applications."), 0.0, tokens);
            if draw_plus_icon_btn(ctx, detail_layer, body_rect, rect(sh_r.max.x - 40.0, sh_r.center().y - 13.0, 26.0, 26.0), "app_sc_plus", interactive && settings.enabled_apps, tokens) {
                spawn_folder_picker(ui_state, waker_slot, PendingDialogResult::AppSearchScope);
            }
            y += 54.0;
            for sc in &default_scopes {
                draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                let rr = rect(content_x, y, content_w, 34.0);
                let tl = ctx.text.layout(&truncate_str(sc, 64), &TextStyle::new(12.5).weight(Weight::Medium));
                let mut p = ctx.painter(detail_layer, body_rect);
                p.icon(vec2(rr.min.x + 20.0, rr.center().y), 13.5, Icon::Folder, tokens.text_tertiary());
                p.text(vec2(rr.min.x + 36.0, rr.center().y - tl.size.y * 0.5), &tl, tokens.text_secondary());
                y += 34.0;
            }
            let mut rm_sc = None;
            for (i, sc) in settings.app_search_scopes.iter().enumerate() {
                draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                let rr = rect(content_x, y, content_w, 34.0);
                if draw_removable_scope_row(ctx, detail_layer, body_rect, rr, ("app_sc_rm", i), sc, interactive && settings.enabled_apps, tokens) {
                    rm_sc = Some(i);
                }
                y += 34.0;
            }
            if let Some(i) = rm_sc {
                settings.app_search_scopes.remove(i);
                action = SettingsAction::Changed {
                    chrome_changed: false,
                    hotkey_changed: false,
                    launch_login_changed: false,
                    clipboard_changed: false,
                    indexer_changed: false,
                    apps_changed: true,
                };
            }
            y = scope_card.max.y + 18.0;

            // Section: Applications table with Alias + Add Hotkey + Enabled
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Applications", tokens);
            let q = ui_state.list_filter.trim().to_ascii_lowercase();
            let filtered: Vec<&AppEntry> = apps
                .iter()
                .filter(|a| q.is_empty() || fuzzy_score(&q, &a.name.to_ascii_lowercase()).is_some())
                .collect();
            let filter_h = 38.0;
            let list_h = (filtered.len().max(1) as f32) * ROW_H;
            let card_r = rect(content_x, y, content_w, filter_h + list_h);
            draw_card_bg(ctx, detail_layer, body_rect, card_r, tokens);
            draw_inline_filter_bar(ctx, detail_layer, body_rect, rect(content_x, y, content_w, filter_h), "Search applications...", ui_state, interactive, blink, tokens);
            y += filter_h;

            if filtered.is_empty() {
                let empty_l = ctx.text.layout("No matching applications", &TextStyle::new(13.0).weight(Weight::Medium));
                ctx.painter(detail_layer, body_rect).text(vec2(content_x + 14.0, y + 14.0), &empty_l, tokens.text_tertiary());
                y += ROW_H;
            } else {
                for (i, app) in filtered.iter().enumerate() {
                    let row_r = rect(content_x, y, content_w, ROW_H);
                    if row_r.max.y >= body_rect.min.y - 40.0 && row_r.min.y <= body_rect.max.y + 40.0 {
                        draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                        let icon_img = gpu_icons.get(&app.icon_key).copied();
                        let res = draw_raycast_command_row(
                            ctx, detail_layer, body_rect, row_r,
                            &app.icon_key, &app.name, Some(&app.icon_key),
                            icon_img, Icon::Grid, None,
                            settings, ui_state, interactive && settings.enabled_apps, blink, tokens, i,
                        );
                        if res.hotkey_changed {
                            action = SettingsAction::Changed {
                                chrome_changed: false, hotkey_changed: true, launch_login_changed: false,
                                clipboard_changed: false, indexer_changed: false, apps_changed: false,
                            };
                        } else if res.changed {
                            action = SettingsAction::simple_changed();
                        }
                    }
                    y += ROW_H;
                }
            }
            y += 24.0;
        }

        // ==================== RAYCAST EXTENSION: CALCULATOR ====================
        SettingsTab::Calculator => {
            y = draw_extension_hero(
                ctx, detail_layer, body_rect, content_x, y, content_w,
                gpu_icons.get("set_icon:Calculator").copied(), Icon::Sliders,
                "Calculator", "Calculate numbers and expressions.",
                tokens,
            );
            let en = settings.enabled_calculator;

            // Main 5-row settings card
            let c_card = rect(content_x, y, content_w, 54.0 * 5.0);
            draw_card_bg(ctx, detail_layer, body_rect, c_card, tokens);

            let cr1 = rect(content_x, y, content_w, 54.0);
            let cf1 = mark_anchor("calc_syntax", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, cr1, "Syntax highlighting", None, cf1, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, cr1, "tog_calc_syn", &mut settings.calc_syntax_highlighting, interactive && en) {
                action = SettingsAction::simple_changed();
            }
            y += 54.0;
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let cr2 = rect(content_x, y, content_w, 54.0);
            let cf2 = mark_anchor("calc_color", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, cr2, "Enable Color Conversion", Some("Preview and convert color values from Root Search."), cf2, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, cr2, "tog_calc_col", &mut settings.calc_color_conversion, interactive && en) {
                action = SettingsAction::simple_changed();
            }
            y += 54.0;
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let cr3 = rect(content_x, y, content_w, 54.0);
            let cf3 = mark_anchor("calc_weather", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, cr3, "Enable Weather", Some("Show weather forecasts and calculations in Root Search."), cf3, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, cr3, "tog_calc_wx", &mut settings.calc_weather_enabled, interactive && en) {
                action = SettingsAction::simple_changed();
            }
            y += 54.0;
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let cr4 = rect(content_x, y, content_w, 54.0);
            let cf4 = mark_anchor("calc_stocks", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, cr4, "Enable Stock Quotes", Some("Show stock prices for references such as $AAPL in Root Search."), cf4, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, cr4, "tog_calc_stk", &mut settings.calc_stocks_enabled, interactive && en) {
                action = SettingsAction::simple_changed();
            }
            y += 54.0;
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let cr5 = rect(content_x, y, content_w, 54.0);
            let cf5 = mark_anchor("calc_rem", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, cr5, "REM/EM to Pixel Conversion", Some("Input the desired number of pixels equivalent to 1 rem/em."), cf5, tokens);
            let rem_focused = ui_state.focus == SettingsFocus::CalcRemBase;
            let rem_disp = if rem_focused {
                ui_state.calc_rem_draft.clone()
            } else {
                format_rem_px(settings.calc_rem_base_px)
            };
            let rem_r = rect(cr5.max.x - 14.0 - 68.0, cr5.center().y - 14.0, 68.0, 28.0);
            draw_text_input_box(
                ctx, detail_layer, body_rect, rem_r, "calc_rem_in", "16", &rem_disp,
                rem_focused, blink, interactive && en, tokens,
                || {
                    ui_state.calc_rem_draft = format_rem_px(settings.calc_rem_base_px);
                    ui_state.focus = SettingsFocus::CalcRemBase;
                },
            );
            y = c_card.max.y + 16.0;

            // Exchange Rates card
            let er = rect(content_x, y, content_w, 54.0);
            let erf = mark_anchor("calc_rates", y, ui_state);
            let rates_sub = if calc_rates_status.is_empty() {
                "Refresh fiat and crypto quotes from online feeds."
            } else {
                calc_rates_status
            };
            draw_card_bg(ctx, detail_layer, body_rect, er, tokens);
            draw_row_title_sub(ctx, detail_layer, body_rect, er, "Live Currency & Crypto Rates", Some(rates_sub), erf, tokens);
            if draw_pill_button(ctx, detail_layer, body_rect, rect(er.max.x - 122.0, er.center().y - 13.0, 108.0, 26.0), "calc_rates_btn", "Refresh Rates", false, en, interactive, tokens) {
                action = SettingsAction::RefreshExchangeRates;
            }
            y = er.max.y + 18.0;

            // Commands section
            let _ = mark_anchor("calc_cmds", y, ui_state);
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Commands", tokens);
            let cmd_r = rect(content_x, y, content_w, ROW_H);
            draw_card_bg(ctx, detail_layer, body_rect, cmd_r, tokens);
            let res = draw_raycast_command_row(
                ctx, detail_layer, body_rect, cmd_r,
                "cmd:CalculatorHistory", "Calculator History", Some("nucleo:CalculatorHistory"),
                gpu_icons.get("nucleo:CalculatorHistory").copied(), Icon::Sliders,
                None, settings, ui_state, interactive && en, blink, tokens, 0,
            );
            if res.hotkey_changed {
                action = SettingsAction::Changed {
                    chrome_changed: false, hotkey_changed: true, launch_login_changed: false,
                    clipboard_changed: false, indexer_changed: false, apps_changed: false,
                };
            } else if res.changed {
                action = SettingsAction::simple_changed();
            }
            y = cmd_r.max.y + 18.0;

            // Clear History card
            let clr_r = rect(content_x, y, content_w, 54.0);
            let cf = mark_anchor("calc_clear", y, ui_state);
            draw_card_bg(ctx, detail_layer, body_rect, clr_r, tokens);
            draw_row_title_sub(ctx, detail_layer, body_rect, clr_r, "Clear Calculator History", Some("Removes every saved calculation from history."), cf, tokens);
            if ui_state.confirm_clear_calc {
                if draw_pill_button(ctx, detail_layer, body_rect, rect(clr_r.max.x - 196.0, clr_r.center().y - 13.0, 74.0, 26.0), "calc_clr_no", "Cancel", false, true, interactive, tokens) {
                    ui_state.confirm_clear_calc = false;
                }
                if draw_pill_button(ctx, detail_layer, body_rect, rect(clr_r.max.x - 114.0, clr_r.center().y - 13.0, 100.0, 26.0), "calc_clr_yes", "Clear History", true, true, interactive, tokens) {
                    ui_state.confirm_clear_calc = false;
                    action = SettingsAction::ClearCalculatorHistory;
                }
            } else if draw_pill_button(ctx, detail_layer, body_rect, rect(clr_r.max.x - 94.0, clr_r.center().y - 13.0, 80.0, 26.0), "calc_clr_btn", "Clear...", true, true, interactive, tokens) {
                ui_state.confirm_clear_calc = true;
            }
            y = clr_r.max.y + 24.0;
        }

        // ==================== RAYCAST EXTENSION: COMMANDS ====================
        SettingsTab::Commands => {
            y = draw_extension_hero(
                ctx, detail_layer, body_rect, content_x, y, content_w,
                gpu_icons.get("set_icon:Commands").copied(), Icon::Keyboard,
                "Commands", "Assign global hotkeys, short aliases, and visibility to built-in commands.",
                tokens,
            );

            let q = ui_state.list_filter.trim().to_ascii_lowercase();
            let filtered: Vec<&BuiltinCommand> = commands
                .iter()
                .filter(|c| q.is_empty() || fuzzy_score(&q, &c.title.to_ascii_lowercase()).is_some())
                .collect();
            let filter_h = 38.0;
            let list_h = (filtered.len().max(1) as f32) * ROW_H;
            let card_r = rect(content_x, y, content_w, filter_h + list_h);
            draw_card_bg(ctx, detail_layer, body_rect, card_r, tokens);
            draw_inline_filter_bar(ctx, detail_layer, body_rect, rect(content_x, y, content_w, filter_h), "Search commands...", ui_state, interactive, blink, tokens);
            y += filter_h;

            for (i, cmd) in filtered.iter().enumerate() {
                let row_r = rect(content_x, y, content_w, ROW_H);
                draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                let item_key = format!("cmd:{:?}", cmd.id);
                let icon_k = format!("nucleo:{:?}", cmd.id);
                let res = draw_raycast_command_row(
                    ctx, detail_layer, body_rect, row_r,
                    &item_key, cmd.title, Some(&icon_k),
                    gpu_icons.get(&icon_k).copied(), cmd.icon, None,
                    settings, ui_state, interactive && settings.enabled_commands, blink, tokens, i,
                );
                if res.hotkey_changed {
                    action = SettingsAction::Changed {
                        chrome_changed: false, hotkey_changed: true, launch_login_changed: false,
                        clipboard_changed: false, indexer_changed: false, apps_changed: false,
                    };
                } else if res.changed {
                    action = SettingsAction::simple_changed();
                }
                y += ROW_H;
            }
            y += 24.0;
        }

        // ==================== RAYCAST EXTENSION: QUICKLINKS ====================
        SettingsTab::Quicklinks => {
            y = draw_extension_hero(
                ctx, detail_layer, body_rect, content_x, y, content_w,
                gpu_icons.get("set_icon:Quicklinks").copied(), Icon::Link,
                "Quicklinks", "Open saved websites, folders, and shortcuts directly from Root Search.",
                tokens,
            );

            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "New Quicklink", tokens);
            let add_card = rect(content_x, y, content_w, 54.0);
            draw_card_bg(ctx, detail_layer, body_rect, add_card, tokens);
            let name_r = rect(content_x + 12.0, y + 12.0, 175.0, 30.0);
            let url_r = rect(name_r.max.x + 8.0, y + 12.0, content_w - 175.0 - 94.0, 30.0);
            let add_btn_r = rect(url_r.max.x + 8.0, y + 12.0, 62.0, 30.0);
            draw_text_input_box(ctx, detail_layer, body_rect, name_r, "ql_new_name", "Name (e.g. Docs)", &ui_state.new_ql_name, ui_state.focus == SettingsFocus::NewQuicklinkName, blink, interactive, tokens, || ui_state.focus = SettingsFocus::NewQuicklinkName);
            draw_text_input_box(ctx, detail_layer, body_rect, url_r, "ql_new_url", "https://... or C:\\Path", &ui_state.new_ql_target, ui_state.focus == SettingsFocus::NewQuicklinkTarget, blink, interactive, tokens, || ui_state.focus = SettingsFocus::NewQuicklinkTarget);
            let can_add = !ui_state.new_ql_name.trim().is_empty() && !ui_state.new_ql_target.trim().is_empty();
            if draw_pill_button(ctx, detail_layer, body_rect, add_btn_r, "ql_add_btn", "Add", false, can_add, interactive, tokens) {
                settings.quicklinks.push(QuicklinkEntry {
                    name: ui_state.new_ql_name.trim().to_string(),
                    target: ui_state.new_ql_target.trim().to_string(),
                    alias: String::new(),
                });
                ui_state.new_ql_name.clear();
                ui_state.new_ql_target.clear();
                action = SettingsAction::simple_changed();
            }
            y = add_card.max.y + 18.0;

            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Library", tokens);
            let n = settings.quicklinks.len();
            let lib_card = rect(content_x, y, content_w, (n.max(1) as f32) * 52.0);
            draw_card_bg(ctx, detail_layer, body_rect, lib_card, tokens);
            if n == 0 {
                let el = ctx.text.layout("No quicklinks yet. Add one above or save links from Clipboard History.", &TextStyle::new(13.0).weight(Weight::Medium));
                ctx.painter(detail_layer, body_rect).text(vec2(content_x + 14.0, y + 18.0), &el, tokens.text_tertiary());
                y += 52.0;
            } else {
                let mut rm_idx = None;
                for (i, ql) in settings.quicklinks.iter().enumerate() {
                    let rr = rect(content_x, y, content_w, 52.0);
                    if i > 0 {
                        draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                    }
                    let sub = truncate_str(&ql.target, 54);
                    draw_row_title_sub(ctx, detail_layer, body_rect, rr, &ql.name, Some(&sub), 0.0, tokens);
                    let del_r = rect(rr.max.x - 38.0, rr.center().y - 12.0, 24.0, 24.0);
                    let d_resp = ctx.interact(Id::new(("ql_del", i)), del_r, body_rect, detail_layer, Sense::Click);
                    if d_resp.hovered && interactive {
                        ctx.cursor = Cursor::Pointer;
                    }
                    if d_resp.clicked && interactive {
                        rm_idx = Some(i);
                    }
                    let mut p = ctx.painter(detail_layer, body_rect);
                    if d_resp.hovered && interactive {
                        p.fill(del_r, Corner::Radius(6.0), tokens.row_hover());
                    }
                    p.icon(del_r.center(), 14.0, Icon::Trash, if d_resp.hovered { Color::hex(0xF87171) } else { tokens.text_secondary() });
                    y += 52.0;
                }
                if let Some(i) = rm_idx {
                    settings.quicklinks.remove(i);
                    action = SettingsAction::simple_changed();
                }
            }
            y += 24.0;
        }

        // ==================== RAYCAST EXTENSION: CLIPBOARD HISTORY ====================
        SettingsTab::Clipboard => {
            y = draw_extension_hero(
                ctx, detail_layer, body_rect, content_x, y, content_w,
                gpu_icons.get("nucleo:ClipboardHistory").copied(), Icon::Copy,
                "Clipboard History", "Search for text, images, links and colors you copied earlier and paste it again.",
                tokens,
            );
            let en = settings.enabled_clipboard;

            // Card 1: Keep history for
            let ret_r = rect(content_x, y, content_w, ROW_H);
            let hf1 = mark_anchor("clip_retention", y, ui_state);
            draw_card_bg(ctx, detail_layer, body_rect, ret_r, tokens);
            draw_row_title_sub(ctx, detail_layer, body_rect, ret_r, "Keep history for", None, hf1, tokens);
            let ret_btn = draw_dropdown_pill(ctx, detail_layer, body_rect, ret_r, "dd_clip_ret", retention_label(settings.clipboard_retention_days), ui_state.open_dropdown == Some(SettingsDropdown::ClipboardRetention), interactive && en, tokens);
            if ret_btn.1 {
                ui_state.open_dropdown = if popup_open_start == Some(SettingsDropdown::ClipboardRetention) { None } else { Some(SettingsDropdown::ClipboardRetention) };
            }
            if ui_state.open_dropdown == Some(SettingsDropdown::ClipboardRetention) {
                dropdown_anchor = ret_btn.0;
            }
            y = ret_r.max.y + 14.0;

            // Card 2: Text Recognition (OCR)
            let ocr_r = rect(content_x, y, content_w, 54.0);
            let hf2 = mark_anchor("clip_ocr", y, ui_state);
            draw_card_bg(ctx, detail_layer, body_rect, ocr_r, tokens);
            draw_row_title_sub(ctx, detail_layer, body_rect, ocr_r, "Text Recognition", Some("Text content in images will be automatically extracted and can be searched."), hf2, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, ocr_r, "tog_clip_ocr", &mut settings.clipboard_ocr_enabled, interactive && en) {
                action = SettingsAction::Changed {
                    chrome_changed: false, hotkey_changed: false, launch_login_changed: false,
                    clipboard_changed: true, indexer_changed: false, apps_changed: false,
                };
            }
            y = ocr_r.max.y + 14.0;

            // Card 3: Disabled Applications (Raycast exact card with `+` button on top-right)
            let _ = mark_anchor("clip_excluded", y, ui_state);
            let ex_n = settings.clipboard_excluded_apps.len();
            let add_h = if ui_state.show_add_disabled_app { 46.0 } else { 0.0 };
            let ex_card = rect(content_x, y, content_w, 54.0 + (ex_n as f32) * 36.0 + add_h);
            draw_card_bg(ctx, detail_layer, body_rect, ex_card, tokens);
            let ex_hdr = rect(content_x, y, content_w, 54.0);
            draw_row_title_sub(ctx, detail_layer, body_rect, ex_hdr, "Disabled Applications", Some("Clipboard changes from these applications will not be recorded."), 0.0, tokens);
            if draw_plus_icon_btn(ctx, detail_layer, body_rect, rect(ex_hdr.max.x - 40.0, ex_hdr.center().y - 13.0, 26.0, 26.0), "clip_ex_plus", interactive && en, tokens) {
                ui_state.show_add_disabled_app = !ui_state.show_add_disabled_app;
                if ui_state.show_add_disabled_app {
                    ui_state.focus = SettingsFocus::ClipExcludeAppInput;
                }
            }
            y += 54.0;
            let mut rm_app = None;
            for (i, app) in settings.clipboard_excluded_apps.iter().enumerate() {
                draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                let rr = rect(content_x, y, content_w, 36.0);
                if draw_removable_scope_row(ctx, detail_layer, body_rect, rr, ("clip_ex_rm", i), app, interactive && en, tokens) {
                    rm_app = Some(i);
                }
                y += 36.0;
            }
            if let Some(i) = rm_app {
                settings.clipboard_excluded_apps.remove(i);
                action = SettingsAction::Changed {
                    chrome_changed: false, hotkey_changed: false, launch_login_changed: false,
                    clipboard_changed: true, indexer_changed: false, apps_changed: false,
                };
            }
            if ui_state.show_add_disabled_app {
                draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                let inp_r = rect(content_x + 12.0, y + 8.0, content_w - 94.0, 30.0);
                let add_r = rect(inp_r.max.x + 8.0, y + 8.0, 62.0, 30.0);
                draw_text_input_box(ctx, detail_layer, body_rect, inp_r, "clip_ex_in", "App name (e.g. 1Password, KeePass)...", &ui_state.clip_exclude_draft, ui_state.focus == SettingsFocus::ClipExcludeAppInput, blink, interactive && en, tokens, || ui_state.focus = SettingsFocus::ClipExcludeAppInput);
                if draw_pill_button(ctx, detail_layer, body_rect, add_r, "clip_ex_add", "Add", false, !ui_state.clip_exclude_draft.trim().is_empty(), interactive && en, tokens) {
                    let v = ui_state.clip_exclude_draft.trim().to_string();
                    if !settings.clipboard_excluded_apps.iter().any(|a| a.eq_ignore_ascii_case(&v)) {
                        settings.clipboard_excluded_apps.push(v);
                    }
                    ui_state.clip_exclude_draft.clear();
                    action = SettingsAction::Changed {
                        chrome_changed: false, hotkey_changed: false, launch_login_changed: false,
                        clipboard_changed: true, indexer_changed: false, apps_changed: false,
                    };
                }
            }
            y = ex_card.max.y + 18.0;

            // --- Expandable `Commands` Section (EXACT Raycast Screenshots 4 & 5!) ---
            let _ = mark_anchor("clip_cmds", y, ui_state);
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Commands", tokens);

            let exp_hist = ui_state.expanded_commands.contains("cmd:ClipboardHistory");
            let exp_seq = ui_state.expanded_commands.contains("cmd:PasteSequentially");
            let hist_sub_h = if exp_hist { ROW_H + 54.0 + 54.0 + 54.0 } else { 0.0 };
            let seq_sub_h = if exp_seq { ROW_H + ROW_H } else { 0.0 };
            let cmds_h = ROW_H + hist_sub_h + ROW_H + seq_sub_h + ROW_H;
            let cmds_card = rect(content_x, y, content_w, cmds_h);
            draw_card_bg(ctx, detail_layer, body_rect, cmds_card, tokens);

            // Command 1: Clipboard History (expandable)
            let cr1 = rect(content_x, y, content_w, ROW_H);
            let r1 = draw_raycast_command_row(
                ctx, detail_layer, body_rect, cr1,
                "cmd:ClipboardHistory", "Clipboard History", Some("nucleo:ClipboardHistory"),
                gpu_icons.get("nucleo:ClipboardHistory").copied(), Icon::Copy,
                Some(exp_hist), settings, ui_state, interactive && en, blink, tokens, 0,
            );
            if r1.toggled_expand {
                toggle_set(&mut ui_state.expanded_commands, "cmd:ClipboardHistory");
            }
            if r1.hotkey_changed {
                action = SettingsAction::Changed { chrome_changed: false, hotkey_changed: true, launch_login_changed: false, clipboard_changed: false, indexer_changed: false, apps_changed: false };
            } else if r1.changed {
                action = SettingsAction::simple_changed();
            }
            y += ROW_H;

            if exp_hist {
                let indent_x = content_x + 28.0;
                let indent_w = content_w - 28.0;
                // Sub 1: Primary Action
                let s1 = rect(indent_x, y, indent_w, ROW_H);
                draw_row_title_sub(ctx, detail_layer, body_rect, s1, "Primary Action", None, 0.0, tokens);
                let pa_btn = draw_dropdown_pill(ctx, detail_layer, body_rect, s1, "dd_clip_pa", settings.clipboard_default_action.label(), ui_state.open_dropdown == Some(SettingsDropdown::ClipboardPrimaryAction), interactive && en, tokens);
                if pa_btn.1 {
                    ui_state.open_dropdown = if popup_open_start == Some(SettingsDropdown::ClipboardPrimaryAction) { None } else { Some(SettingsDropdown::ClipboardPrimaryAction) };
                }
                if ui_state.open_dropdown == Some(SettingsDropdown::ClipboardPrimaryAction) {
                    dropdown_anchor = pa_btn.0;
                }
                y += ROW_H;

                // Sub 2: Prefer pasting as plain text
                let s2 = rect(indent_x, y, indent_w, 54.0);
                draw_row_title_sub(ctx, detail_layer, body_rect, s2, "Prefer pasting as plain text", Some("When enabled, pasting will prioritise plain text over restoring original formats."), 0.0, tokens);
                if draw_glass_toggle(ctx, detail_layer, body_rect, s2, "tog_clip_plain", &mut settings.clipboard_prefer_plain_text, interactive && en) {
                    action = SettingsAction::simple_changed();
                }
                y += 54.0;

                // Sub 3: Show visual information for links
                let s3 = rect(indent_x, y, indent_w, 54.0);
                draw_row_title_sub(ctx, detail_layer, body_rect, s3, "Show visual information for links", Some("When enabled, social card images and favicons are fetched and displayed for links."), 0.0, tokens);
                if draw_glass_toggle(ctx, detail_layer, body_rect, s3, "tog_clip_og", &mut settings.clipboard_show_link_previews, interactive && en) {
                    action = SettingsAction::Changed { chrome_changed: false, hotkey_changed: false, launch_login_changed: false, clipboard_changed: true, indexer_changed: false, apps_changed: false };
                }
                y += 54.0;

                // Sub 4: Update history after action
                let s4 = rect(indent_x, y, indent_w, 54.0);
                draw_row_title_sub(ctx, detail_layer, body_rect, s4, "Update history after action", Some("When enabled, clipboard items are moved to the top of the history after a copy or paste action."), 0.0, tokens);
                if draw_glass_toggle(ctx, detail_layer, body_rect, s4, "tog_clip_upd", &mut settings.clipboard_update_history_after_action, interactive && en) {
                    action = SettingsAction::simple_changed();
                }
                y += 54.0;
            }

            // Command 2: Paste Sequentially (expandable)
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
            let cr2 = rect(content_x, y, content_w, ROW_H);
            let r2 = draw_raycast_command_row(
                ctx, detail_layer, body_rect, cr2,
                "cmd:PasteSequentially", "Paste Sequentially", Some("nucleo:PasteSequentially"),
                gpu_icons.get("nucleo:PasteSequentially").copied(), Icon::Copy,
                Some(exp_seq), settings, ui_state, interactive && en, blink, tokens, 1,
            );
            if r2.toggled_expand {
                toggle_set(&mut ui_state.expanded_commands, "cmd:PasteSequentially");
            }
            if r2.hotkey_changed {
                action = SettingsAction::Changed { chrome_changed: false, hotkey_changed: true, launch_login_changed: false, clipboard_changed: false, indexer_changed: false, apps_changed: false };
            } else if r2.changed {
                action = SettingsAction::simple_changed();
            }
            y += ROW_H;

            if exp_seq {
                let indent_x = content_x + 28.0;
                let indent_w = content_w - 28.0;
                let sq1 = rect(indent_x, y, indent_w, ROW_H);
                draw_row_title_sub(ctx, detail_layer, body_rect, sq1, "Sequence Timeout", None, 0.0, tokens);
                let st_btn = draw_dropdown_pill(ctx, detail_layer, body_rect, sq1, "dd_clip_seq", seq_timeout_label(settings.clipboard_seq_timeout_secs), ui_state.open_dropdown == Some(SettingsDropdown::ClipboardSeqTimeout), interactive && en, tokens);
                if st_btn.1 {
                    ui_state.open_dropdown = if popup_open_start == Some(SettingsDropdown::ClipboardSeqTimeout) { None } else { Some(SettingsDropdown::ClipboardSeqTimeout) };
                }
                if ui_state.open_dropdown == Some(SettingsDropdown::ClipboardSeqTimeout) {
                    dropdown_anchor = st_btn.0;
                }
                y += ROW_H;

                let sq2 = rect(indent_x, y, indent_w, ROW_H);
                draw_row_title_sub(ctx, detail_layer, body_rect, sq2, "Add a new line after pasting text", None, 0.0, tokens);
                if draw_glass_toggle(ctx, detail_layer, body_rect, sq2, "tog_clip_nl", &mut settings.clipboard_seq_add_newline, interactive && en) {
                    action = SettingsAction::simple_changed();
                }
                y += ROW_H;
            }

            // Command 3: Reset Paste Sequence
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
            let cr3 = rect(content_x, y, content_w, ROW_H);
            let r3 = draw_raycast_command_row(
                ctx, detail_layer, body_rect, cr3,
                "cmd:ResetPasteSequence", "Reset Paste Sequence", Some("nucleo:ResetPasteSequence"),
                gpu_icons.get("nucleo:ResetPasteSequence").copied(), Icon::Sliders,
                None, settings, ui_state, interactive && en, blink, tokens, 2,
            );
            if r3.hotkey_changed {
                action = SettingsAction::Changed { chrome_changed: false, hotkey_changed: true, launch_login_changed: false, clipboard_changed: false, indexer_changed: false, apps_changed: false };
            } else if r3.changed {
                action = SettingsAction::simple_changed();
            }
            y = cmds_card.max.y + 18.0;

            // Clear History card
            let clr_r = rect(content_x, y, content_w, 54.0);
            let cf = mark_anchor("clip_clear", y, ui_state);
            draw_card_bg(ctx, detail_layer, body_rect, clr_r, tokens);
            draw_row_title_sub(ctx, detail_layer, body_rect, clr_r, "Clear History", Some("Removes every entry except pinned ones."), cf, tokens);
            if ui_state.confirm_clear_clip {
                if draw_pill_button(ctx, detail_layer, body_rect, rect(clr_r.max.x - 196.0, clr_r.center().y - 13.0, 74.0, 26.0), "clip_clr_no", "Cancel", false, true, interactive, tokens) {
                    ui_state.confirm_clear_clip = false;
                }
                if draw_pill_button(ctx, detail_layer, body_rect, rect(clr_r.max.x - 114.0, clr_r.center().y - 13.0, 100.0, 26.0), "clip_clr_yes", "Clear History", true, true, interactive, tokens) {
                    ui_state.confirm_clear_clip = false;
                    action = SettingsAction::ClearClipboardHistory;
                }
            } else if draw_pill_button(ctx, detail_layer, body_rect, rect(clr_r.max.x - 94.0, clr_r.center().y - 13.0, 80.0, 26.0), "clip_clr_btn", "Clear...", true, true, interactive, tokens) {
                ui_state.confirm_clear_clip = true;
            }
            y = clr_r.max.y + 24.0;
        }

        // ==================== RAYCAST EXTENSION: FILE SEARCH ====================
        SettingsTab::FileSearch => {
            y = draw_extension_hero(
                ctx, detail_layer, body_rect, content_x, y, content_w,
                gpu_icons.get("nucleo:SearchFiles").copied(), Icon::Folder,
                "File Search", "Search for files and folders on your computer.",
                tokens,
            );
            let en = settings.enabled_file_search;

            // Card 1: Search Scopes (Raycast 06:24)
            let _ = mark_anchor("fs_scopes", y, ui_state);
            let home_dir = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\Users".into());
            let sc_n = settings.file_search_scopes.len();
            let sc_card = rect(content_x, y, content_w, 54.0 + (1 + sc_n) as f32 * 36.0);
            draw_card_bg(ctx, detail_layer, body_rect, sc_card, tokens);
            let sc_hdr = rect(content_x, y, content_w, 54.0);
            draw_row_title_sub(ctx, detail_layer, body_rect, sc_hdr, "Search Scopes", Some("Pick additional directories to be included when searching for files."), 0.0, tokens);
            if draw_plus_icon_btn(ctx, detail_layer, body_rect, rect(sc_hdr.max.x - 40.0, sc_hdr.center().y - 13.0, 26.0, 26.0), "fs_sc_plus", interactive && en, tokens) {
                spawn_folder_picker(ui_state, waker_slot, PendingDialogResult::FileSearchScope);
            }
            y += 54.0;
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
            {
                let rr = rect(content_x, y, content_w, 36.0);
                let tl = ctx.text.layout(&home_dir, &TextStyle::new(12.5).weight(Weight::Medium));
                let mut p = ctx.painter(detail_layer, body_rect);
                p.icon(vec2(rr.min.x + 20.0, rr.center().y), 14.0, Icon::Folder, tokens.text_secondary());
                p.text(vec2(rr.min.x + 38.0, rr.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
            }
            y += 36.0;
            let mut rm_sc = None;
            for (i, sc) in settings.file_search_scopes.iter().enumerate() {
                draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                let rr = rect(content_x, y, content_w, 36.0);
                if draw_removable_scope_row(ctx, detail_layer, body_rect, rr, ("fs_sc_rm", i), sc, interactive && en, tokens) {
                    rm_sc = Some(i);
                }
                y += 36.0;
            }
            if let Some(i) = rm_sc {
                settings.file_search_scopes.remove(i);
                action = SettingsAction::Changed {
                    chrome_changed: false, hotkey_changed: false, launch_login_changed: false,
                    clipboard_changed: false, indexer_changed: true, apps_changed: false,
                };
            }
            y = sc_card.max.y + 16.0;

            // Card 2: Ignore Patterns (Raycast 06:26)
            let _ = mark_anchor("fs_excluded", y, ui_state);
            let ex_n = settings.excluded_paths.len();
            let ig_card = rect(content_x, y, content_w, 56.0 + (ex_n as f32) * 36.0);
            draw_card_bg(ctx, detail_layer, body_rect, ig_card, tokens);
            let ig_hdr = rect(content_x, y, content_w, 56.0);
            draw_row_title_sub(ctx, detail_layer, body_rect, ig_hdr, "Ignore Patterns", Some("Exclude folders or paths matching these names."), 0.0, tokens);
            let pat_r = rect(ig_hdr.max.x - 196.0, ig_hdr.center().y - 14.0, 182.0, 28.0);
            draw_text_input_box(ctx, detail_layer, body_rect, pat_r, "fs_pat_in", "Add pattern (Enter)...", &ui_state.exclude_draft, ui_state.focus == SettingsFocus::ExcludeInput, blink, interactive && en, tokens, || ui_state.focus = SettingsFocus::ExcludeInput);
            y += 56.0;
            let mut rm_p = None;
            for (i, pat) in settings.excluded_paths.iter().enumerate() {
                draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                let rr = rect(content_x, y, content_w, 36.0);
                if draw_removable_scope_row(ctx, detail_layer, body_rect, rr, ("fs_ex_rm", i), pat, interactive && en, tokens) {
                    rm_p = Some(i);
                }
                y += 36.0;
            }
            if let Some(i) = rm_p {
                settings.excluded_paths.remove(i);
                action = SettingsAction::Changed {
                    chrome_changed: false, hotkey_changed: false, launch_login_changed: false,
                    clipboard_changed: false, indexer_changed: true, apps_changed: false,
                };
            }
            y = ig_card.max.y + 16.0;

            // Card 3: Toggles & Reset to Defaults (Raycast 06:48)
            let t_rows = [54.0, 54.0, 54.0, 54.0, 54.0];
            let t_card = rect(content_x, y, content_w, t_rows.iter().sum());
            draw_card_bg(ctx, detail_layer, body_rect, t_card, tokens);

            let tr1 = rect(content_x, y, content_w, t_rows[0]);
            let f1 = mark_anchor("fs_hidden", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, tr1, "Include Hidden Files", Some("Show files and folders whose names start with a dot."), f1, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, tr1, "tog_fs_hid", &mut settings.show_hidden_files, interactive && en) {
                action = SettingsAction::simple_changed();
            }
            y += t_rows[0];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let tr2 = rect(content_x, y, content_w, t_rows[1]);
            let f2 = mark_anchor("fs_gitignore", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, tr2, "Use Ignore Files", Some("Respect .gitignore and .ignore files found while indexing."), f2, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, tr2, "tog_fs_ign", &mut settings.file_use_ignore_files, interactive && en) {
                action = SettingsAction::Changed {
                    chrome_changed: false, hotkey_changed: false, launch_login_changed: false,
                    clipboard_changed: false, indexer_changed: true, apps_changed: false,
                };
            }
            y += t_rows[1];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let tr3 = rect(content_x, y, content_w, t_rows[2]);
            draw_row_title_sub(ctx, detail_layer, body_rect, tr3, "Show Information Panel", Some("Display rich media previews and file metadata in the right pane."), 0.0, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, tr3, "tog_fs_info", &mut settings.show_info_panel, interactive && en) {
                action = SettingsAction::simple_changed();
            }
            y += t_rows[2];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let tr4 = rect(content_x, y, content_w, t_rows[3]);
            draw_row_title_sub(ctx, detail_layer, body_rect, tr4, "Include Files in Root Search", Some("Surface matching files directly in the root search bar."), 0.0, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, tr4, "tog_fs_root", &mut settings.include_files_in_root, interactive && en) {
                action = SettingsAction::simple_changed();
            }
            y += t_rows[3];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let tr5 = rect(content_x, y, content_w, t_rows[4]);
            draw_row_title_sub(ctx, detail_layer, body_rect, tr5, "Reset to Defaults", Some("Reset all File Search settings, scopes, and ignore patterns to defaults."), 0.0, tokens);
            if draw_pill_button(ctx, detail_layer, body_rect, rect(tr5.max.x - 84.0, tr5.center().y - 13.0, 70.0, 26.0), "fs_rst_def", "Reset", false, true, interactive && en, tokens) {
                settings.show_hidden_files = false;
                settings.show_info_panel = true;
                settings.file_use_ignore_files = true;
                settings.include_files_in_root = true;
                settings.file_search_scopes.clear();
                settings.excluded_paths.clear();
                action = SettingsAction::Changed {
                    chrome_changed: false, hotkey_changed: false, launch_login_changed: false,
                    clipboard_changed: false, indexer_changed: true, apps_changed: false,
                };
            }
            y = t_card.max.y + 18.0;

            // Commands section
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Commands", tokens);
            let fs_cmd = rect(content_x, y, content_w, ROW_H);
            draw_card_bg(ctx, detail_layer, body_rect, fs_cmd, tokens);
            let res = draw_raycast_command_row(
                ctx, detail_layer, body_rect, fs_cmd,
                "cmd:SearchFiles", "Search Files", Some("nucleo:SearchFiles"),
                gpu_icons.get("nucleo:SearchFiles").copied(), Icon::Folder,
                None, settings, ui_state, interactive && en, blink, tokens, 0,
            );
            if res.hotkey_changed {
                action = SettingsAction::Changed { chrome_changed: false, hotkey_changed: true, launch_login_changed: false, clipboard_changed: false, indexer_changed: false, apps_changed: false };
            } else if res.changed {
                action = SettingsAction::simple_changed();
            }
            y = fs_cmd.max.y + 18.0;

            // Index Stats card (EXACT Raycast table at 06:52!)
            let _ = mark_anchor("fs_index", y, ui_state);
            let st = atlas_indexer::status();
            let stats_rows: [(&str, String); 6] = [
                ("Disk Usage", if st.disk_usage_bytes > 0 { format_byte_count(st.disk_usage_bytes) } else { "—".into() }),
                ("Total Entries", format_num(st.file_count)),
                ("Files", format_num(st.files_count)),
                ("Directories", format_num(st.dirs_count)),
                ("Source / Watcher", format!(
                    "{} · {}",
                    match st.source.as_str() { "usn" => "NTFS USN/MFT", "walker" => "Directory Walker", "snapshot" => "Snapshot", _ => "Starting" },
                    match st.watch.as_str() { "usn-journal" => "USN Journal", "rdcw" => "Live Watcher", _ => "Pending" }
                )),
                ("Last Duration", if st.build_ms >= 1000 { format!("{:.2}s", st.build_ms as f64 / 1000.0) } else { format!("{}ms", st.build_ms) }),
            ];
            let st_card = rect(content_x, y, content_w, 46.0 + stats_rows.len() as f32 * 34.0);
            draw_card_bg(ctx, detail_layer, body_rect, st_card, tokens);
            let hdr_r = rect(content_x, y, content_w, 46.0);
            draw_row_title_sub(ctx, detail_layer, body_rect, hdr_r, "Index Stats", None, 0.0, tokens);
            if draw_pill_button(ctx, detail_layer, body_rect, rect(hdr_r.max.x - 118.0, hdr_r.center().y - 13.0, 104.0, 26.0), "btn_rebuild_idx", "Rebuild Index", false, en, interactive, tokens) {
                action = SettingsAction::RebuildFileIndex;
            }
            y += 46.0;
            let k_style = TextStyle::new(12.5).weight(Weight::Medium);
            let v_style = TextStyle::new(12.5).weight(Weight::Medium);
            for (k, v) in &stats_rows {
                draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                let rr = rect(content_x, y, content_w, 34.0);
                let kl = ctx.text.layout(k, &k_style);
                let vl = ctx.text.layout(v, &v_style);
                let mut p = ctx.painter(detail_layer, body_rect);
                p.text(vec2(rr.min.x + 14.0, rr.center().y - kl.size.y * 0.5), &kl, tokens.text_secondary());
                p.text(vec2(rr.max.x - 14.0 - vl.size.x, rr.center().y - vl.size.y * 0.5), &vl, tokens.text_primary());
                y += 34.0;
            }
            y = st_card.max.y + 24.0;
        }

        // ==================== RAYCAST EXTENSION: EMOJI & SYMBOLS ====================
        SettingsTab::Emoji => {
            y = draw_extension_hero(
                ctx, detail_layer, body_rect, content_x, y, content_w,
                gpu_icons.get("nucleo:SearchEmoji").copied(), Icon::Star,
                "Emoji & Symbols", "Search emoji & symbols from Atlas.",
                tokens,
            );
            let en = settings.enabled_emoji;

            // Card 1: Column Count (5 visual grid tiles 6..10 matching 06:04!)
            let col_card = rect(content_x, y, content_w, 134.0);
            let cf = mark_anchor("emoji_cols", y, ui_state);
            draw_card_bg(ctx, detail_layer, body_rect, col_card, tokens);
            draw_row_title_sub_top(ctx, detail_layer, body_rect, col_card, "Column Count", None, cf, tokens);
            let tile_gap = 12.0;
            let tile_w = (content_w - 28.0 - tile_gap * 4.0) / 5.0;
            let tile_h = 64.0;
            let tile_y = y + 40.0;
            for (idx, cols) in [6u8, 7, 8, 9, 10].iter().enumerate() {
                let tr = rect(content_x + 14.0 + idx as f32 * (tile_w + tile_gap), tile_y, tile_w, tile_h);
                let active = settings.emoji_columns == *cols;
                let resp = ctx.interact(Id::new(("em_col", *cols)), tr, body_rect, detail_layer, Sense::Click);
                if resp.hovered && interactive && en {
                    ctx.cursor = Cursor::Pointer;
                }
                if resp.clicked && interactive && en {
                    settings.emoji_columns = *cols;
                    action = SettingsAction::simple_changed();
                }
                let lbl = ctx.text.layout(&cols.to_string(), &TextStyle::new(11.5).weight(if active { Weight::Semibold } else { Weight::Medium }));
                let mut p = ctx.painter(detail_layer, body_rect);
                p.fill(tr, Corner::Radius(8.0), if active { tokens.selection() } else if resp.hovered { tokens.row_hover() } else { tokens.card_fill() });
                p.stroke(tr, Corner::Radius(8.0), if active { 1.5 } else { 0.9 }, if active { Color::hex(0x0A84FF) } else { tokens.border() });

                // Crisp Raycast-style grid mesh inside each preview tile
                let n_cols = *cols as usize;
                let n_rows = 4usize;
                let pad_in = 8.0;
                let grid_w = tr.width() - pad_in * 2.0;
                let grid_h = tr.height() - pad_in * 2.0;
                let line_c = if active { tokens.text_secondary().fade(0.55) } else { tokens.text_tertiary().fade(0.32) };
                for c in 0..=n_cols {
                    let gx = tr.min.x + pad_in + (c as f32 / n_cols as f32) * grid_w;
                    p.line(vec2(gx, tr.min.y + pad_in), vec2(gx, tr.max.y - pad_in), 0.75, line_c);
                }
                for r in 0..=n_rows {
                    let gy = tr.min.y + pad_in + (r as f32 / n_rows as f32) * grid_h;
                    p.line(vec2(tr.min.x + pad_in, gy), vec2(tr.max.x - pad_in, gy), 0.75, line_c);
                }
                p.text(vec2(tr.center().x - lbl.size.x * 0.5, tr.max.y + 6.0), &lbl, if active { tokens.text_primary() } else { tokens.text_secondary() });
            }
            y = col_card.max.y + 14.0;

            // Card 2: Primary Action, Skin Tone, Smart Search, Save Custom Keywords, Ranking Reset
            let p_rows = [ROW_H, 52.0, 54.0, 54.0, 54.0];
            let p_card = rect(content_x, y, content_w, p_rows.iter().sum());
            draw_card_bg(ctx, detail_layer, body_rect, p_card, tokens);

            // Primary Action
            let pr1 = rect(content_x, y, content_w, p_rows[0]);
            let pf1 = mark_anchor("emoji_primary", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, pr1, "Primary Action", None, pf1, tokens);
            let epa_btn = draw_dropdown_pill(ctx, detail_layer, body_rect, pr1, "dd_em_pa", settings.emoji_primary_action.label(), ui_state.open_dropdown == Some(SettingsDropdown::EmojiPrimaryAction), interactive && en, tokens);
            if epa_btn.1 {
                ui_state.open_dropdown = if popup_open_start == Some(SettingsDropdown::EmojiPrimaryAction) { None } else { Some(SettingsDropdown::EmojiPrimaryAction) };
            }
            if ui_state.open_dropdown == Some(SettingsDropdown::EmojiPrimaryAction) {
                dropdown_anchor = epa_btn.0;
            }
            y += p_rows[0];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            // Emoji Skin Tone
            let pr2 = rect(content_x, y, content_w, p_rows[1]);
            let sf = mark_anchor("emoji_skin", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, pr2, "Emoji Skin Tone", None, sf, tokens);
            let hand_variants = ["👋", "👋🏻", "👋🏼", "👋🏽", "👋🏾", "👋🏿"];
            let btn_s = 32.0;
            let btn_gap = 6.0;
            let st_x = pr2.max.x - 14.0 - (6.0 * btn_s + 5.0 * btn_gap);
            for (i, hand) in hand_variants.iter().enumerate() {
                let br = rect(st_x + i as f32 * (btn_s + btn_gap), pr2.center().y - btn_s * 0.5, btn_s, btn_s);
                let active = settings.emoji_skin_tone as usize == i;
                let resp = ctx.interact(Id::new(("em_tone", i)), br, body_rect, detail_layer, Sense::Click);
                if resp.hovered && interactive && en {
                    ctx.cursor = Cursor::Pointer;
                }
                if resp.clicked && interactive && en {
                    settings.emoji_skin_tone = i as u8;
                    action = SettingsAction::simple_changed();
                }
                let img_id = {
                    let key = EmojiRasterCache::cache_key(hand, false);
                    if let Some(&id) = gpu_emojis.get(&key) {
                        Some(id)
                    } else if let Some(bmp) = emoji_raster.request(hand, false) {
                        let id = ctx.add_image(bmp.width, bmp.height, bmp.rgba);
                        gpu_emojis.insert(key, id);
                        Some(id)
                    } else {
                        None
                    }
                };
                let mut p = ctx.painter(detail_layer, body_rect);
                p.fill(br, Corner::Radius(8.0), if active { tokens.selection() } else if resp.hovered { tokens.row_hover() } else { tokens.card_fill() });
                p.stroke(br, Corner::Radius(8.0), if active { 1.3 } else { 0.8 }, if active { Color::hex(0x0A84FF) } else { tokens.border() });
                if let Some(id) = img_id {
                    p.image(Rect::from_center_size(br.center(), vec2(20.0, 20.0)), Corner::Radius(0.0), id, Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)), Color::WHITE);
                } else {
                    let dot_c = match SkinTone::from_u8(i as u8) {
                        SkinTone::Default => Color::hex(0xFBBF24),
                        SkinTone::Light => Color::hex(0xFDE2C8),
                        SkinTone::MediumLight => Color::hex(0xE8BE96),
                        SkinTone::Medium => Color::hex(0xC68E5D),
                        SkinTone::MediumDark => Color::hex(0x8D5A36),
                        SkinTone::Dark => Color::hex(0x4E301D),
                    };
                    p.fill(Rect::from_center_size(br.center(), vec2(14.0, 14.0)), Corner::Capsule, dot_c);
                }
            }
            y += p_rows[1];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            // Natural Language Smart Search
            let pr3 = rect(content_x, y, content_w, p_rows[2]);
            let ef1 = mark_anchor("emoji_smart", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, pr3, "Natural Language Smart Search", Some("Automatically suggest emojis for descriptive phrases offline."), ef1, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, pr3, "tog_em_smart", &mut settings.emoji_smart_search, interactive && en) {
                action = SettingsAction::simple_changed();
            }
            y += p_rows[2];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            // Save Smart Search custom keywords (Raycast 06:10!)
            let pr4 = rect(content_x, y, content_w, p_rows[3]);
            draw_row_title_sub(ctx, detail_layer, body_rect, pr4, "Save Smart Search custom keywords", Some("Saves your search term on the emoji you paste so future searches find it instantly."), 0.0, tokens);
            if draw_glass_toggle(ctx, detail_layer, body_rect, pr4, "tog_em_savekw", &mut settings.emoji_save_smart_keywords, interactive && en) {
                action = SettingsAction::simple_changed();
            }
            y += p_rows[3];
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            // Frequently Used Ranking reset
            let pr5 = rect(content_x, y, content_w, p_rows[4]);
            draw_row_title_sub(ctx, detail_layer, body_rect, pr5, "Frequently Used Ranking", Some("Clear all learned emoji frequency counts."), 0.0, tokens);
            if ui_state.confirm_reset_emoji {
                if draw_pill_button(ctx, detail_layer, body_rect, rect(pr5.max.x - 196.0, pr5.center().y - 13.0, 74.0, 26.0), "em_rst_no", "Cancel", false, true, interactive, tokens) {
                    ui_state.confirm_reset_emoji = false;
                }
                if draw_pill_button(ctx, detail_layer, body_rect, rect(pr5.max.x - 114.0, pr5.center().y - 13.0, 100.0, 26.0), "em_rst_yes", "Confirm Reset", true, true, interactive, tokens) {
                    ui_state.confirm_reset_emoji = false;
                    action = SettingsAction::ResetEmojiUsage;
                }
            } else if draw_pill_button(ctx, detail_layer, body_rect, rect(pr5.max.x - 94.0, pr5.center().y - 13.0, 80.0, 26.0), "em_rst_btn", "Reset...", true, true, interactive, tokens) {
                ui_state.confirm_reset_emoji = true;
            }
            y = p_card.max.y + 18.0;

            // Commands section
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Commands", tokens);
            let em_cmd = rect(content_x, y, content_w, ROW_H);
            draw_card_bg(ctx, detail_layer, body_rect, em_cmd, tokens);
            let res = draw_raycast_command_row(
                ctx, detail_layer, body_rect, em_cmd,
                "cmd:SearchEmoji", "Search Emoji & Symbols", Some("nucleo:SearchEmoji"),
                gpu_icons.get("nucleo:SearchEmoji").copied(), Icon::Star,
                None, settings, ui_state, interactive && en, blink, tokens, 0,
            );
            if res.hotkey_changed {
                action = SettingsAction::Changed { chrome_changed: false, hotkey_changed: true, launch_login_changed: false, clipboard_changed: false, indexer_changed: false, apps_changed: false };
            } else if res.changed {
                action = SettingsAction::simple_changed();
            }
            y = em_cmd.max.y + 24.0;
        }

        // ==================== RAYCAST EXTENSION: SNIPPETS ====================
        SettingsTab::Snippets => {
            y = draw_extension_hero(
                ctx, detail_layer, body_rect, content_x, y, content_w,
                gpu_icons.get("set_icon:Snippets").copied(), Icon::Pencil,
                "Snippets", "Reuse saved text templates from Root Search or Clipboard History.",
                tokens,
            );

            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "New Snippet", tokens);
            let add_card = rect(content_x, y, content_w, 92.0);
            draw_card_bg(ctx, detail_layer, body_rect, add_card, tokens);
            let n_r = rect(content_x + 12.0, y + 10.0, 240.0, 30.0);
            let kw_r = rect(n_r.max.x + 8.0, y + 10.0, content_w - 240.0 - 102.0, 30.0);
            let add_r = rect(kw_r.max.x + 8.0, y + 10.0, 62.0, 30.0);
            let c_r = rect(content_x + 12.0, y + 48.0, content_w - 24.0, 32.0);
            draw_text_input_box(ctx, detail_layer, body_rect, n_r, "sn_new_name", "Snippet Name", &ui_state.new_sn_name, ui_state.focus == SettingsFocus::NewSnippetName, blink, interactive, tokens, || ui_state.focus = SettingsFocus::NewSnippetName);
            draw_text_input_box(ctx, detail_layer, body_rect, kw_r, "sn_new_kw", "Keyword (e.g. !sig)", &ui_state.new_sn_kw, ui_state.focus == SettingsFocus::NewSnippetKeyword, blink, interactive, tokens, || ui_state.focus = SettingsFocus::NewSnippetKeyword);
            draw_text_input_box(ctx, detail_layer, body_rect, c_r, "sn_new_body", "Template text content...", &ui_state.new_sn_content, ui_state.focus == SettingsFocus::NewSnippetContent, blink, interactive, tokens, || ui_state.focus = SettingsFocus::NewSnippetContent);
            let can_add = !ui_state.new_sn_name.trim().is_empty() && !ui_state.new_sn_content.trim().is_empty();
            if draw_pill_button(ctx, detail_layer, body_rect, add_r, "sn_add_btn", "Add", false, can_add, interactive, tokens) {
                settings.snippets.push(SnippetEntry {
                    name: ui_state.new_sn_name.trim().to_string(),
                    keyword: ui_state.new_sn_kw.trim().to_string(),
                    content: ui_state.new_sn_content.trim().to_string(),
                });
                ui_state.new_sn_name.clear();
                ui_state.new_sn_kw.clear();
                ui_state.new_sn_content.clear();
                action = SettingsAction::simple_changed();
            }
            y = add_card.max.y + 18.0;

            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Library", tokens);
            let n = settings.snippets.len();
            let lib_card = rect(content_x, y, content_w, (n.max(1) as f32) * 52.0);
            draw_card_bg(ctx, detail_layer, body_rect, lib_card, tokens);
            if n == 0 {
                let el = ctx.text.layout("No snippets yet. Create one above or use Ctrl+S in Clipboard History.", &TextStyle::new(13.0).weight(Weight::Medium));
                ctx.painter(detail_layer, body_rect).text(vec2(content_x + 14.0, y + 18.0), &el, tokens.text_tertiary());
                y += 52.0;
            } else {
                let mut rm_idx = None;
                for (i, sn) in settings.snippets.iter().enumerate() {
                    let rr = rect(content_x, y, content_w, 52.0);
                    if i > 0 {
                        draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                    }
                    let sub = if sn.keyword.is_empty() {
                        truncate_str(&sn.content, 52)
                    } else {
                        format!("{} · {}", sn.keyword, truncate_str(&sn.content, 40))
                    };
                    draw_row_title_sub(ctx, detail_layer, body_rect, rr, &sn.name, Some(&sub), 0.0, tokens);
                    let del_r = rect(rr.max.x - 38.0, rr.center().y - 12.0, 24.0, 24.0);
                    let d_resp = ctx.interact(Id::new(("sn_del", i)), del_r, body_rect, detail_layer, Sense::Click);
                    if d_resp.hovered && interactive {
                        ctx.cursor = Cursor::Pointer;
                    }
                    if d_resp.clicked && interactive {
                        rm_idx = Some(i);
                    }
                    let mut p = ctx.painter(detail_layer, body_rect);
                    if d_resp.hovered && interactive {
                        p.fill(del_r, Corner::Radius(6.0), tokens.row_hover());
                    }
                    p.icon(del_r.center(), 14.0, Icon::Trash, if d_resp.hovered { Color::hex(0xF87171) } else { tokens.text_secondary() });
                    y += 52.0;
                }
                if let Some(i) = rm_idx {
                    settings.snippets.remove(i);
                    action = SettingsAction::simple_changed();
                }
            }
            y += 24.0;
        }

        // ==================== RAYCAST EXTENSION: WINDOW MANAGEMENT ====================
        SettingsTab::WindowManagement => {
            let wm_act = draw_window_management_pane(
                ctx,
                detail_layer,
                body_rect,
                content_x,
                &mut y,
                content_w,
                &mut dropdown_anchor,
                ui_state,
                settings,
                apps,
                gpu_icons,
                interactive,
                blink,
                tokens,
                &mut mark_anchor,
            );
            if !matches!(wm_act, SettingsAction::None) {
                action = wm_act;
            }
        }

        // ==================== BACKUP ====================
        SettingsTab::Backup => {
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Export", tokens);
            let exp_h = 56.0 + 114.0 + if ui_state.backup_status.is_some() { 34.0 } else { 0.0 };
            let exp_card = rect(content_x, y, content_w, exp_h);
            draw_card_bg(ctx, detail_layer, body_rect, exp_card, tokens);

            let er1 = rect(content_x, y, content_w, 56.0);
            let ef1 = mark_anchor("backup_export", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, er1, "Export Backup", Some("The ticked items, as one .atlas.json file."), ef1, tokens);
            if draw_pill_button(ctx, detail_layer, body_rect, rect(er1.max.x - 102.0, er1.center().y - 13.0, 88.0, 26.0), "bk_exp_btn", "Export...", false, ui_state.backup_sel.any(), interactive, tokens) {
                let flag = ui_state.dialog_open.clone();
                let sink = ui_state.pending_dialog_results.clone();
                let waker_ref = waker_slot.clone();
                flag.store(true, Ordering::Release);
                crate::platform::os::pick_json_save_dialog("Atlas-Backup.atlas.json".into(), move |picked| {
                    if let Some(p) = picked {
                        sink.lock_ok().push(PendingDialogResult::ExportBackup(PathBuf::from(p)));
                    }
                    flag.store(false, Ordering::Release);
                    if let Some(w) = waker_ref.lock_ok().as_ref() {
                        w.wake();
                    }
                });
            }
            y += 56.0;
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);

            let col_w = (content_w - 28.0) * 0.5;
            let checks: [(&str, Icon, bool, usize); 6] = [
                ("Settings & Aliases", Icon::Sliders, ui_state.backup_sel.settings, 0),
                ("Clipboard History", Icon::Copy, ui_state.backup_sel.clipboard, 1),
                ("Snippets", Icon::Pencil, ui_state.backup_sel.snippets, 2),
                ("Quicklinks", Icon::Link, ui_state.backup_sel.quicklinks, 3),
                ("Emoji Pins & Keywords", Icon::Star, ui_state.backup_sel.emoji, 4),
                ("Launcher Ranking", Icon::Grid, ui_state.backup_sel.frecency, 5),
            ];
            let grid_y = y + 10.0;
            for (lbl, ic, checked, idx) in checks {
                let col = idx % 2;
                let row = idx / 2;
                let cr = rect(content_x + 14.0 + col as f32 * col_w, grid_y + row as f32 * 26.0, col_w - 8.0, 24.0);
                let resp = ctx.interact(Id::new(("bk_chk", idx)), cr, body_rect, detail_layer, Sense::Click);
                if resp.hovered && interactive {
                    ctx.cursor = Cursor::Pointer;
                }
                if resp.clicked && interactive {
                    match idx {
                        0 => ui_state.backup_sel.settings = !ui_state.backup_sel.settings,
                        1 => ui_state.backup_sel.clipboard = !ui_state.backup_sel.clipboard,
                        2 => ui_state.backup_sel.snippets = !ui_state.backup_sel.snippets,
                        3 => ui_state.backup_sel.quicklinks = !ui_state.backup_sel.quicklinks,
                        4 => ui_state.backup_sel.emoji = !ui_state.backup_sel.emoji,
                        _ => ui_state.backup_sel.frecency = !ui_state.backup_sel.frecency,
                    }
                }
                let tl = ctx.text.layout(lbl, &TextStyle::new(12.5).weight(Weight::Medium));
                let mut p = ctx.painter(detail_layer, body_rect);
                let box_r = rect(cr.min.x, cr.center().y - 7.5, 15.0, 15.0);
                p.fill(box_r, Corner::Radius(4.0), if checked { Color::hex(0x0A84FF) } else { tokens.card_fill() });
                if !checked {
                    p.stroke(box_r, Corner::Radius(4.0), 1.0, tokens.border());
                } else {
                    p.icon(box_r.center(), 10.5, Icon::Check, Color::WHITE);
                }
                p.icon(vec2(box_r.max.x + 14.0, cr.center().y), 13.0, ic, tokens.text_secondary());
                p.text(vec2(box_r.max.x + 26.0, cr.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
            }
            let all_on = ui_state.backup_sel.all();
            let toggle_txt = if all_on { "Deselect All" } else { "Select All" };
            let tl = ctx.text.layout(toggle_txt, &TextStyle::new(11.5).weight(Weight::Medium));
            let link_r = rect(content_x + 14.0, grid_y + 82.0, tl.size.x + 4.0, 18.0);
            let l_resp = ctx.interact(Id::new("bk_sel_all"), link_r, body_rect, detail_layer, Sense::Click);
            if l_resp.hovered && interactive {
                ctx.cursor = Cursor::Pointer;
            }
            if l_resp.clicked && interactive {
                ui_state.backup_sel.set_all(!all_on);
            }
            ctx.painter(detail_layer, body_rect).text(link_r.min, &tl, Color::hex(0x3B82F6));
            y += 114.0;

            if let Some((ok, msg)) = &ui_state.backup_status {
                draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                let ml = ctx.text.layout(msg, &TextStyle::new(12.0).weight(Weight::Medium));
                let mut p = ctx.painter(detail_layer, body_rect);
                p.icon(vec2(content_x + 20.0, y + 17.0), 13.0, if *ok { Icon::Check } else { Icon::Info }, if *ok { Color::hex(0x34D399) } else { Color::hex(0xF59E0B) });
                p.text(vec2(content_x + 34.0, y + 17.0 - ml.size.y * 0.5), &ml, tokens.text_secondary());
            }
            y = exp_card.max.y + 18.0;

            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Import", tokens);
            let imp_r = rect(content_x, y, content_w, 56.0);
            let imf = mark_anchor("backup_import", y, ui_state);
            draw_card_bg(ctx, detail_layer, body_rect, imp_r, tokens);
            draw_row_title_sub(ctx, detail_layer, body_rect, imp_r, "Backup File", Some("An .atlas.json file exported from Atlas."), imf, tokens);
            if draw_pill_button(ctx, detail_layer, body_rect, rect(imp_r.max.x - 102.0, imp_r.center().y - 13.0, 88.0, 26.0), "bk_imp_btn", "Choose...", false, true, interactive, tokens) {
                let flag = ui_state.dialog_open.clone();
                let sink = ui_state.pending_dialog_results.clone();
                let waker_ref = waker_slot.clone();
                flag.store(true, Ordering::Release);
                crate::platform::os::pick_json_open_dialog(move |picked| {
                    if let Some(p) = picked {
                        sink.lock_ok().push(PendingDialogResult::ImportBackup(PathBuf::from(p)));
                    }
                    flag.store(false, Ordering::Release);
                    if let Some(w) = waker_ref.lock_ok().as_ref() {
                        w.wake();
                    }
                });
            }
            y = imp_r.max.y + 18.0;

            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Settings File", tokens);
            let sf_card = rect(content_x, y, content_w, 56.0 + ROW_H + 54.0);
            draw_card_bg(ctx, detail_layer, body_rect, sf_card, tokens);
            let sf_path = AtlasSettings::file_path(data_dir);
            let sf_disp = sf_path.display().to_string();
            let sf1 = rect(content_x, y, content_w, 56.0);
            let sff = mark_anchor("settings_file", y, ui_state);
            draw_row_title_sub(ctx, detail_layer, body_rect, sf1, "Local Settings JSON", Some(&truncate_str(&sf_disp, 58)), sff, tokens);
            if draw_pill_button(ctx, detail_layer, body_rect, rect(sf1.max.x - 154.0, sf1.center().y - 13.0, 140.0, 26.0), "sf_reveal_btn", "Show in File Explorer", false, true, interactive, tokens) {
                crate::platform::os::reveal_in_explorer(&sf_disp);
            }
            y += 56.0;
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
            let sf2 = rect(content_x, y, content_w, ROW_H);
            draw_row_title_sub(ctx, detail_layer, body_rect, sf2, "Reload edits made directly to settings.json", None, 0.0, tokens);
            if draw_pill_button(ctx, detail_layer, body_rect, rect(sf2.max.x - 102.0, sf2.center().y - 13.0, 88.0, 26.0), "sf_reload_btn", "Reload", false, true, interactive, tokens) {
                action = SettingsAction::ReloadAllFromDisk;
            }
            y += ROW_H;
            draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
            let sf3 = rect(content_x, y, content_w, 54.0);
            draw_row_title_sub(ctx, detail_layer, body_rect, sf3, "Factory Reset", Some("Restore all preferences, aliases, hotkeys, and toggles to defaults."), 0.0, tokens);
            if ui_state.confirm_reset_defaults {
                if draw_pill_button(ctx, detail_layer, body_rect, rect(sf3.max.x - 196.0, sf3.center().y - 13.0, 74.0, 26.0), "sf_rst_no", "Cancel", false, true, interactive, tokens) {
                    ui_state.confirm_reset_defaults = false;
                }
                if draw_pill_button(ctx, detail_layer, body_rect, rect(sf3.max.x - 114.0, sf3.center().y - 13.0, 100.0, 26.0), "sf_rst_yes", "Confirm Reset", true, true, interactive, tokens) {
                    ui_state.confirm_reset_defaults = false;
                    action = SettingsAction::ResetDefaults;
                }
            } else if draw_pill_button(ctx, detail_layer, body_rect, rect(sf3.max.x - 102.0, sf3.center().y - 13.0, 88.0, 26.0), "sf_rst_btn", "Reset...", true, true, interactive, tokens) {
                ui_state.confirm_reset_defaults = true;
            }
            y = sf_card.max.y + 24.0;
        }

        // ==================== ABOUT ====================
        SettingsTab::About => {
            let hero_card = rect(content_x, y, content_w, 224.0);
            draw_card_bg(ctx, detail_layer, body_rect, hero_card, tokens);
            let cx = hero_card.center().x;
            let badge_r = Rect::from_center_size(vec2(cx, hero_card.min.y + 54.0), vec2(68.0, 68.0));
            let wm_style = TextStyle::new(24.0).weight(Weight::Bold);
            let wm_a = ctx.text.layout("A", &wm_style);
            let wm_t = ctx.text.layout("t", &wm_style);
            let wm_las = ctx.text.layout("las", &wm_style);
            let wm_total_w = wm_a.size.x + wm_t.size.x + wm_las.size.x;
            let motto_l = ctx.text.layout(
                "Map Everything Find Anything",
                &TextStyle::new(13.0).weight(Weight::Medium),
            );
            let ver_s = format!("Version {} (Windows & Linux)", env!("CARGO_PKG_VERSION"));
            let ver_l = ctx.text.layout(&ver_s, &TextStyle::new(12.0).weight(Weight::Medium));
            let ver_r = Rect::from_center_size(vec2(cx, hero_card.min.y + 162.0), vec2(ver_l.size.x + 22.0, 24.0));
            let tag_l = ctx.text.layout(
                "Native Windows & Linux command palette built in 100% Rust with Liquid Glass.",
                &TextStyle::new(12.5).weight(Weight::Medium),
            );
            let brand_icon_key = if tokens.dark { "brand:icon_dark" } else { "brand:icon_light" };
            {
                let mut p = ctx.painter(detail_layer, body_rect);
                if let Some(&img_id) = gpu_icons.get(brand_icon_key) {
                    p.image(
                        badge_r,
                        Corner::Radius(16.0),
                        img_id,
                        Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                        Color::WHITE,
                    );
                    p.stroke(badge_r, Corner::Radius(16.0), 0.9, tokens.border());
                } else {
                    draw_duotone_icon(&mut p, badge_r, gpu_icons.get("set_icon:About").copied(), Icon::Info, tokens);
                }
                let wx = cx - wm_total_w * 0.5;
                let wy = hero_card.min.y + 96.0;
                p.text(vec2(wx, wy), &wm_a, tokens.text_primary());
                p.text(vec2(wx + wm_a.size.x, wy), &wm_t, Color::hex(0xFF1616));
                p.text(vec2(wx + wm_a.size.x + wm_t.size.x, wy), &wm_las, tokens.text_primary());
                p.text(vec2(cx - motto_l.size.x * 0.5, hero_card.min.y + 126.0), &motto_l, tokens.text_secondary());
                p.fill(ver_r, Corner::Capsule, tokens.card_fill());
                p.stroke(ver_r, Corner::Capsule, 0.9, tokens.border());
                p.text_centered(ver_r, &ver_l, tokens.text_secondary(), 1.0);
                p.text(vec2(cx - tag_l.size.x * 0.5, hero_card.min.y + 186.0), &tag_l, tokens.text_tertiary());
            }
            y = hero_card.max.y + 18.0;

            // Trigger live GitHub contributors & latest profile avatar fetch once per session
            ensure_contributors_loaded(&ui_state.contributors, data_dir, waker_slot);

            // Upload newly fetched circular avatar bitmaps to GPU
            let (contrib_list, contrib_loading) = {
                let st = ui_state.contributors.lock().unwrap_or_else(|e| e.into_inner());
                for (login, (w, h, rgba)) in &st.avatar_pixels {
                    if !ui_state.gpu_contrib_avatars.contains_key(login) {
                        let id = ctx.add_image(*w, *h, rgba.clone());
                        ui_state.gpu_contrib_avatars.insert(login.clone(), id);
                    }
                }
                (st.entries.clone(), st.loading)
            };

            let contrib_header = if contrib_list.is_empty() && contrib_loading {
                "Contributors (Loading…)"
            } else {
                "Contributors"
            };
            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, contrib_header, tokens);
            if contrib_list.is_empty() {
                let empty_card = rect(content_x, y, content_w, ROW_H);
                draw_card_bg(ctx, detail_layer, body_rect, empty_card, tokens);
                let msg = if contrib_loading {
                    "Fetching live contributors from GitHub…"
                } else {
                    "Unable to load contributors right now"
                };
                let ml = ctx.text.layout(msg, &TextStyle::new(12.5).weight(Weight::Medium));
                ctx.painter(detail_layer, body_rect).text(
                    vec2(empty_card.min.x + 16.0, empty_card.center().y - ml.size.y * 0.5),
                    &ml,
                    tokens.text_tertiary(),
                );
                y = empty_card.max.y + 18.0;
            } else {
                let c_card = rect(content_x, y, content_w, contrib_list.len() as f32 * ROW_H);
                draw_card_bg(ctx, detail_layer, body_rect, c_card, tokens);
                for (i, contrib) in contrib_list.iter().enumerate() {
                    let rr = rect(content_x, y, content_w, ROW_H);
                    if i > 0 {
                        draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                    }
                    let resp = ctx.interact(
                        Id::new(("about_contrib", i)),
                        rr,
                        body_rect,
                        detail_layer,
                        Sense::Click,
                    );
                    if resp.hovered && interactive {
                        ctx.cursor = Cursor::Pointer;
                    }
                    if resp.clicked && interactive {
                        crate::platform::os::open_path_or_app(&contrib.html_url);
                    }
                    let rank_s = format!("#{}", i + 1);
                    let rank_l = ctx.text.layout(&rank_s, &TextStyle::new(11.0).weight(Weight::Semibold));
                    let handle_s = format!("@{}", contrib.login);
                    let nl = ctx.text.layout(&handle_s, &TextStyle::new(13.0).weight(Weight::Semibold));
                    let commits_s = if contrib.contributions == 1 {
                        "1 commit".to_string()
                    } else {
                        format!("{} commits", format_num(contrib.contributions as usize))
                    };
                    let cl = ctx.text.layout(&commits_s, &TextStyle::new(12.0).weight(Weight::Medium));
                    let init = contrib.login.chars().next().unwrap_or('A').to_ascii_uppercase().to_string();
                    let il = ctx.text.layout(&init, &TextStyle::new(11.0).weight(Weight::Semibold));
                    let avatar_id = ui_state.gpu_contrib_avatars.get(&contrib.login).copied();

                    let mut p = ctx.painter(detail_layer, body_rect);
                    if resp.hovered && interactive {
                        p.fill(rr, Corner::Radius(8.0), tokens.row_hover());
                    }
                    p.text(
                        vec2(rr.min.x + 14.0, rr.center().y - rank_l.size.y * 0.5),
                        &rank_l,
                        tokens.text_tertiary(),
                    );
                    let av_r = Rect::from_center_size(vec2(rr.min.x + 48.0, rr.center().y), vec2(24.0, 24.0));
                    if let Some(img_id) = avatar_id {
                        p.image(
                            av_r,
                            Corner::Capsule,
                            img_id,
                            Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                            Color::WHITE,
                        );
                        p.stroke(av_r, Corner::Capsule, 0.8, tokens.border());
                    } else {
                        p.fill(av_r, Corner::Capsule, tokens.control_surface());
                        p.stroke(av_r, Corner::Capsule, 0.8, tokens.border());
                        p.text_centered(av_r, &il, tokens.text_primary(), 1.0);
                    }
                    p.text(
                        vec2(av_r.max.x + 10.0, rr.center().y - nl.size.y * 0.5),
                        &nl,
                        tokens.text_primary(),
                    );
                    p.text(
                        vec2(rr.max.x - 32.0 - cl.size.x, rr.center().y - cl.size.y * 0.5),
                        &cl,
                        tokens.text_secondary(),
                    );
                    p.icon(
                        vec2(rr.max.x - 18.0, rr.center().y),
                        12.0,
                        Icon::ChevronRight,
                        if resp.hovered { tokens.text_secondary() } else { tokens.text_tertiary() },
                    );
                    y += ROW_H;
                }
                y = c_card.max.y + 18.0;
            }

            y = draw_section_header(ctx, detail_layer, body_rect, content_x, y, "Links", tokens);
            let links = [
                ("GitHub Repository", "github.com/JyotirmoyDas05/Atlas", Icon::Link, "https://github.com/JyotirmoyDas05/Atlas"),
                ("Live Progress Map", "jyotirmoydas05.github.io/Atlas/progress.html", Icon::Layers, "https://jyotirmoydas05.github.io/Atlas/progress.html"),
                ("Send Feedback", "Report bugs or request features on GitHub", Icon::Info, "feedback"),
            ];
            let l_card = rect(content_x, y, content_w, links.len() as f32 * ROW_H);
            draw_card_bg(ctx, detail_layer, body_rect, l_card, tokens);
            for (i, (title, detail, ic, target)) in links.iter().enumerate() {
                let rr = rect(content_x, y, content_w, ROW_H);
                if i > 0 {
                    draw_card_sep(ctx, detail_layer, body_rect, content_x, y, content_w, tokens);
                }
                let resp = ctx.interact(Id::new(("about_lnk", i)), rr, body_rect, detail_layer, Sense::Click);
                if resp.hovered && interactive {
                    ctx.cursor = Cursor::Pointer;
                }
                if resp.clicked && interactive {
                    if *target == "feedback" {
                        action = SettingsAction::OpenFeedback;
                    } else {
                        crate::platform::os::open_path_or_app(target);
                    }
                }
                let tl = ctx.text.layout(title, &TextStyle::new(13.0).weight(Weight::Medium));
                let dl = ctx.text.layout(detail, &TextStyle::new(12.0).weight(Weight::Medium));
                let mut p = ctx.painter(detail_layer, body_rect);
                if resp.hovered && interactive {
                    p.fill(rr, Corner::Radius(8.0), tokens.row_hover());
                }
                p.icon(vec2(rr.min.x + 22.0, rr.center().y), 15.0, *ic, tokens.text_secondary());
                p.text(vec2(rr.min.x + 40.0, rr.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
                p.text(vec2(rr.max.x - 32.0 - dl.size.x, rr.center().y - dl.size.y * 0.5), &dl, tokens.text_tertiary());
                p.icon(vec2(rr.max.x - 18.0, rr.center().y), 12.0, Icon::ChevronRight, if resp.hovered { tokens.text_secondary() } else { tokens.text_tertiary() });
                y += ROW_H;
            }
            y = l_card.max.y + 22.0;

            let foot_l = ctx.text.layout("Atlas · Released under GNU GPL-3.0", &TextStyle::new(11.5).weight(Weight::Medium));
            ctx.painter(detail_layer, body_rect).text(vec2(content_x + (content_w - foot_l.size.x) * 0.5, y), &foot_l, tokens.text_tertiary());
            y += 30.0;
        }
    }

    // Apply Search-Arrival scroll target
    if let Some(target_y) = anchor_y_found {
        ui_state.pending_anchor = None;
        ui_state.detail_scroll_target = (target_y - body_rect.height() * 0.35).max(0.0);
    }
    if ui_state.flash_anchor.is_some() {
        ctx.request_repaint();
    }

    // Smooth vertical scroll & overlay scrollbar
    let total_content_h = (y + scroll) - body_rect.min.y;
    let max_scroll = (total_content_h - body_rect.height()).max(0.0);
    if interactive
        && max_scroll > 0.5
        && ctx.input.scroll.y.abs() > 0.01
        && ctx.input.pointer.is_some_and(|pt| body_rect.contains(pt))
    {
        ui_state.detail_scroll_target =
            (ui_state.detail_scroll_target - ctx.input.scroll.y).clamp(0.0, max_scroll);
    }
    ui_state.detail_scroll_target = ui_state.detail_scroll_target.clamp(0.0, max_scroll);
    let sdiff = ui_state.detail_scroll_target - ui_state.detail_scroll;
    if sdiff.abs() > 0.3 {
        let k = 1.0 - (-ctx.dt * 24.0).exp();
        ui_state.detail_scroll += sdiff * k;
        ctx.request_repaint();
    } else {
        ui_state.detail_scroll = ui_state.detail_scroll_target;
    }
    if max_scroll > 1.0 && body_rect.height() > 40.0 {
        let track_top = body_rect.min.y + 8.0;
        let track_h = (body_rect.height() - 16.0).max(28.0);
        let thumb_h = (track_h * (body_rect.height() / total_content_h)).clamp(28.0, track_h);
        let frac = (ui_state.detail_scroll / max_scroll).clamp(0.0, 1.0);
        let thumb_y = track_top + (track_h - thumb_h) * frac;
        ctx.painter(bar_layer, body_rect).fill(
            rect(screen.max.x - 7.0, thumb_y, 3.5, thumb_h),
            Corner::Capsule,
            tokens.text_tertiary().fade(0.45),
        );
    }

    // ==================== 4. DROPDOWN POPOVER OVERLAY ====================
    if let Some(dd) = ui_state.open_dropdown
        && dropdown_anchor.width() > 0.0
    {
        let opts: Vec<(&str, bool)> = match dd {
            SettingsDropdown::PopToRoot => vec![
                ("Immediately", settings.pop_to_root_secs == Some(0)),
                ("After 5 seconds", settings.pop_to_root_secs == Some(5)),
                ("After 15 seconds", settings.pop_to_root_secs == Some(15)),
                ("After 30 seconds", settings.pop_to_root_secs == Some(30)),
                ("After 60 seconds", settings.pop_to_root_secs == Some(60)),
                ("After 90 seconds", settings.pop_to_root_secs == Some(90)),
                ("Never", settings.pop_to_root_secs.is_none()),
            ],
            SettingsDropdown::EscapeBehavior => vec![
                ("Navigate back or close", !settings.escape_closes_window),
                ("Close and pop to root", settings.escape_closes_window),
            ],
            SettingsDropdown::Appearance => vec![
                ("Dark Glass", settings.dark && settings.theme_style == ThemeStyle::Glass),
                ("Light Glass", !settings.dark && settings.theme_style == ThemeStyle::Glass),
                ("Dark Opaque", settings.dark && settings.theme_style == ThemeStyle::Opaque),
                ("Light Opaque", !settings.dark && settings.theme_style == ThemeStyle::Opaque),
            ],
            SettingsDropdown::SearchSensitivity => SearchSensitivity::ALL
                .iter()
                .map(|&s| (s.label(), settings.search_sensitivity == s))
                .collect(),
            SettingsDropdown::AppHotkeyAction => AppHotkeyAction::ALL
                .iter()
                .map(|&a| (a.label(), settings.app_hotkey_action == a))
                .collect(),
            SettingsDropdown::ClipboardRetention => vec![
                ("1 Day", settings.clipboard_retention_days == Some(1)),
                ("1 Week", settings.clipboard_retention_days == Some(7)),
                ("1 Month", settings.clipboard_retention_days == Some(30)),
                ("3 Months", settings.clipboard_retention_days == Some(90)),
                ("6 Months", settings.clipboard_retention_days == Some(180)),
                ("1 Year", settings.clipboard_retention_days == Some(365)),
                ("Unlimited", settings.clipboard_retention_days.is_none()),
            ],
            SettingsDropdown::ClipboardPrimaryAction => ClipboardDefaultAction::ALL
                .iter()
                .map(|&a| (a.label(), settings.clipboard_default_action == a))
                .collect(),
            SettingsDropdown::ClipboardSeqTimeout => vec![
                ("1 Minute", settings.clipboard_seq_timeout_secs == Some(60)),
                ("5 Minutes", settings.clipboard_seq_timeout_secs == Some(300)),
                ("15 Minutes", settings.clipboard_seq_timeout_secs == Some(900)),
                ("30 Minutes", settings.clipboard_seq_timeout_secs == Some(1800)),
                ("1 Hour", settings.clipboard_seq_timeout_secs == Some(3600)),
                ("Never", settings.clipboard_seq_timeout_secs.is_none()),
            ],
            SettingsDropdown::EmojiPrimaryAction => EmojiPrimaryAction::ALL
                .iter()
                .map(|&a| (a.label(), settings.emoji_primary_action == a))
                .collect(),
            SettingsDropdown::WmWindowGap => WindowGap::ALL
                .iter()
                .map(|&g| (g.label(), settings.wm_window_gap == g))
                .collect(),
            SettingsDropdown::WmScreenGap => WindowGap::ALL
                .iter()
                .map(|&g| (g.label(), settings.wm_screen_gap == g))
                .collect(),
            SettingsDropdown::WmCycling => WindowCycling::ALL
                .iter()
                .map(|&c| (c.label(), settings.wm_cycling == c))
                .collect(),
            SettingsDropdown::WmPreset => WindowPreset::ALL
                .iter()
                .map(|&p| (p.label(), false))
                .collect(),
            SettingsDropdown::WmAlmostMaximizePct => vec![
                ("60%", settings.wm_almost_maximize_pct == 60),
                ("70%", settings.wm_almost_maximize_pct == 70),
                ("80%", settings.wm_almost_maximize_pct == 80),
                ("90%  (Default)", settings.wm_almost_maximize_pct == 90),
            ],
            SettingsDropdown::WmResizeStepPct => vec![
                ("5%", settings.wm_resize_step_pct == 5),
                ("10%  (Default)", settings.wm_resize_step_pct == 10),
                ("15%", settings.wm_resize_step_pct == 15),
                ("20%", settings.wm_resize_step_pct == 20),
            ],
            SettingsDropdown::WmMoveStepPct => vec![
                ("5%", settings.wm_move_step_pct == 5),
                ("10%  (Default)", settings.wm_move_step_pct == 10),
                ("15%", settings.wm_move_step_pct == 15),
                ("20%", settings.wm_move_step_pct == 20),
            ],
        };

        let pop_layer = ctx.layer(Id::new("settings_dd_pop"), Order::Popup);
        let row_h = 30.0;
        let pop_w = dropdown_anchor.width().max(186.0);
        let pop_h = opts.len() as f32 * row_h + 10.0;
        let mut pop_y = dropdown_anchor.max.y + 4.0;
        if pop_y + pop_h > screen.max.y - 10.0 {
            pop_y = (dropdown_anchor.min.y - pop_h - 4.0).max(10.0);
        }
        let pop_x = (dropdown_anchor.max.x - pop_w).max(SIDEBAR_WIDTH + 10.0);
        let pop_r = rect(pop_x, pop_y, pop_w, pop_h);

        if popup_open_start == Some(dd)
            && ctx.input.pressed
            && ctx.input.pointer.is_some_and(|pt| !pop_r.contains(pt) && !dropdown_anchor.contains(pt))
        {
            ui_state.open_dropdown = None;
        } else {
            let mut picked = None;
            let mut row_info = Vec::with_capacity(opts.len());
            for (i, (lbl, active)) in opts.iter().enumerate() {
                let rr = rect(pop_r.min.x + 5.0, pop_r.min.y + 5.0 + i as f32 * row_h, pop_r.width() - 10.0, row_h);
                let resp = ctx.interact(Id::new(("set_dd_opt", i)), rr, pop_r, pop_layer, Sense::Click);
                if resp.hovered {
                    ctx.cursor = Cursor::Pointer;
                }
                if resp.clicked {
                    picked = Some(i);
                }
                let tl = ctx.text.layout(lbl, &TextStyle::new(13.0).weight(Weight::Medium));
                let badge = match dd {
                    SettingsDropdown::WmWindowGap | SettingsDropdown::WmScreenGap => {
                        let b = WindowGap::ALL[i.min(5)].px_badge();
                        (!b.is_empty()).then(|| ctx.text.layout(b, &TextStyle::new(11.5).weight(Weight::Medium)))
                    }
                    _ => None,
                };
                row_info.push((rr, tl, badge, resp.hovered, *active));
            }
            {
                let mut p = ctx.painter(pop_layer, screen);
                p.shadow(pop_r.translate(vec2(0.0, 5.0)), Corner::Radius(10.0), 16.0, Color::black(0.32));
                p.fill(
                    pop_r,
                    Corner::Radius(10.0),
                    if tokens.is_opaque() {
                        tokens.elevated_surface()
                    } else if dark {
                        Color::rgba(0.11, 0.12, 0.13, 0.96)
                    } else {
                        Color::white(0.97)
                    },
                );
                p.stroke(pop_r, Corner::Radius(10.0), 1.0, tokens.border());
                for (rr, tl, badge, hov, act) in row_info {
                    if hov {
                        p.fill(rr, Corner::Radius(7.0), tokens.selection());
                    }
                    p.text(vec2(rr.min.x + 10.0, rr.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
                    let mut right_edge = rr.max.x - 10.0;
                    if act {
                        p.icon(vec2(rr.max.x - 14.0, rr.center().y), 12.5, Icon::Check, Color::hex(0x0A84FF));
                        right_edge -= 18.0;
                    }
                    if let Some(bl) = badge {
                        p.text(vec2(right_edge - bl.size.x, rr.center().y - bl.size.y * 0.5), &bl, tokens.text_tertiary());
                    }
                }
            }
            if let Some(i) = picked {
                ui_state.open_dropdown = None;
                match dd {
                    SettingsDropdown::PopToRoot => {
                        settings.pop_to_root_secs = match i {
                            0 => Some(0), 1 => Some(5), 2 => Some(15), 3 => Some(30),
                            4 => Some(60), 5 => Some(90), _ => None,
                        };
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::EscapeBehavior => {
                        settings.escape_closes_window = i == 1;
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::Appearance => {
                        match i {
                            0 => {
                                settings.dark = true;
                                settings.theme_style = ThemeStyle::Glass;
                            }
                            1 => {
                                settings.dark = false;
                                settings.theme_style = ThemeStyle::Glass;
                            }
                            2 => {
                                settings.dark = true;
                                settings.theme_style = ThemeStyle::Opaque;
                            }
                            _ => {
                                settings.dark = false;
                                settings.theme_style = ThemeStyle::Opaque;
                            }
                        }
                        action = SettingsAction::Changed {
                            chrome_changed: true, hotkey_changed: false, launch_login_changed: false,
                            clipboard_changed: false, indexer_changed: false, apps_changed: false,
                        };
                    }
                    SettingsDropdown::SearchSensitivity => {
                        settings.search_sensitivity = SearchSensitivity::ALL[i.min(2)];
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::AppHotkeyAction => {
                        settings.app_hotkey_action = AppHotkeyAction::ALL[i.min(1)];
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::ClipboardRetention => {
                        settings.clipboard_retention_days = match i {
                            0 => Some(1), 1 => Some(7), 2 => Some(30), 3 => Some(90),
                            4 => Some(180), 5 => Some(365), _ => None,
                        };
                        action = SettingsAction::Changed {
                            chrome_changed: false, hotkey_changed: false, launch_login_changed: false,
                            clipboard_changed: true, indexer_changed: false, apps_changed: false,
                        };
                    }
                    SettingsDropdown::ClipboardPrimaryAction => {
                        settings.clipboard_default_action = ClipboardDefaultAction::ALL[i.min(1)];
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::ClipboardSeqTimeout => {
                        settings.clipboard_seq_timeout_secs = match i {
                            0 => Some(60), 1 => Some(300), 2 => Some(900),
                            3 => Some(1800), 4 => Some(3600), _ => None,
                        };
                        action = SettingsAction::Changed {
                            chrome_changed: false, hotkey_changed: false, launch_login_changed: false,
                            clipboard_changed: true, indexer_changed: false, apps_changed: false,
                        };
                    }
                    SettingsDropdown::EmojiPrimaryAction => {
                        settings.emoji_primary_action = EmojiPrimaryAction::ALL[i.min(1)];
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::WmWindowGap => {
                        settings.wm_window_gap = WindowGap::ALL[i.min(5)];
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::WmScreenGap => {
                        settings.wm_screen_gap = WindowGap::ALL[i.min(5)];
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::WmCycling => {
                        settings.wm_cycling = WindowCycling::ALL[i.min(2)];
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::WmPreset => {
                        let preset = WindowPreset::ALL[i.min(3)];
                        settings.hotkeys.retain(|k, _| !k.starts_with("wm:"));
                        for (k, spec) in preset.bindings() {
                            settings.set_hotkey(k, spec);
                        }
                        action = SettingsAction::Changed {
                            chrome_changed: false,
                            hotkey_changed: true,
                            launch_login_changed: false,
                            clipboard_changed: false,
                            indexer_changed: false,
                            apps_changed: false,
                        };
                    }
                    SettingsDropdown::WmAlmostMaximizePct => {
                        settings.wm_almost_maximize_pct = [60, 70, 80, 90][i.min(3)];
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::WmResizeStepPct => {
                        settings.wm_resize_step_pct = [5, 10, 15, 20][i.min(3)];
                        action = SettingsAction::simple_changed();
                    }
                    SettingsDropdown::WmMoveStepPct => {
                        settings.wm_move_step_pct = [5, 10, 15, 20][i.min(3)];
                        action = SettingsAction::simple_changed();
                    }
                }
            }
        }
    }

    // ==================== 5. RAYCAST INLINE ANCHORED HOTKEY RECORDER POPOVER ====================
    // Compact card anchored directly above/below the target pill — ZERO full-screen dim scrim!
    // Uses Raycast's top-down emerald green gradient on success & crimson red gradient on conflict.
    if let Some(rec) = ui_state.hotkey_recorder.clone() {
        let pop_layer = ctx.layer(Id::new("settings_hk_pop"), Order::Popup);
        let pop_w = (304.0_f32).min((screen.width() - SIDEBAR_WIDTH - 24.0).max(240.0));
        let pop_h = 136.0;
        let gap = 8.0;
        let mut pop_x = rec.anchor.center().x - pop_w * 0.5;
        pop_x = pop_x.clamp(SIDEBAR_WIDTH + 12.0, screen.width() - pop_w - 12.0);
        let mut pop_y = rec.anchor.min.y - pop_h - gap;
        if pop_y < TOOLBAR_HEIGHT + 8.0 {
            pop_y = (rec.anchor.max.y + gap).min(screen.height() - pop_h - 10.0);
        }
        let card_r = rect(pop_x, pop_y, pop_w, pop_h);

        if rec_open_start
            && ctx.input.pressed
            && ctx.input.pointer.is_some_and(|pt| !card_r.contains(pt) && !rec.anchor.contains(pt))
        {
            ui_state.close_hotkey_recorder();
        } else {
            let cur_bound = if rec.target_key == "__launcher__" {
                settings.hotkey.clone()
            } else {
                settings.hotkey_for(&rec.target_key).to_string()
            };
            let mods = ctx.input.modifiers;
            let mut held_parts: Vec<&'static str> = Vec::new();
            let hl_ctrl = mods.left_ctrl || rec.held_vks.contains(&0xA2);
            let hr_ctrl = mods.right_ctrl || rec.held_vks.contains(&0xA3);
            let hl_alt = mods.left_alt || rec.held_vks.contains(&0xA4);
            let hr_alt = mods.right_alt || rec.held_vks.contains(&0xA5);
            let hl_shift = mods.left_shift || rec.held_vks.contains(&0xA0);
            let hr_shift = mods.right_shift || rec.held_vks.contains(&0xA1);
            let hl_win = mods.left_super || rec.held_vks.contains(&0x5B);
            let hr_win = mods.right_super || rec.held_vks.contains(&0x5C);
            if hl_ctrl {
                held_parts.push(if hr_ctrl { "LCtrl" } else { "Ctrl" });
            }
            if hr_ctrl {
                held_parts.push(if hl_ctrl { "RCtrl" } else { "Ctrl" });
            } else if !hl_ctrl && (mods.ctrl || mods.command) {
                held_parts.push("Ctrl");
            }
            if hl_alt {
                held_parts.push(if hr_alt { "LAlt" } else { "Alt" });
            }
            if hr_alt {
                held_parts.push(if hl_alt { "RAlt" } else { "Alt" });
            } else if !hl_alt && mods.alt {
                held_parts.push("Alt");
            }
            if hl_shift {
                held_parts.push(if hr_shift { "LShift" } else { "Shift" });
            }
            if hr_shift {
                held_parts.push(if hl_shift { "RShift" } else { "Shift" });
            } else if !hl_shift && mods.shift {
                held_parts.push("Shift");
            }
            if hl_win {
                held_parts.push("LWin");
            }
            if hr_win {
                held_parts.push("RWin");
            } else if !hl_win && mods.super_key {
                held_parts.push("Win");
            }

            let footer_h = 32.0;
            let body_r = rect(card_r.min.x, card_r.min.y, card_r.width(), card_r.height() - footer_h);
            let footer_r = rect(card_r.min.x, card_r.max.y - footer_h, card_r.width(), footer_h);

            let (top_grad, bot_grad, border_col) = match &rec.feedback {
                HotkeyFeedback::Success(_) => (
                    Color::rgba(0.13, 0.78, 0.42, if dark { 0.30 } else { 0.22 }),
                    Color::rgba(0.13, 0.78, 0.42, 0.02),
                    Color::rgba(0.22, 0.85, 0.50, 0.52),
                ),
                HotkeyFeedback::Conflict { .. } => (
                    Color::rgba(0.94, 0.27, 0.27, if dark { 0.34 } else { 0.24 }),
                    Color::rgba(0.94, 0.27, 0.27, 0.02),
                    Color::rgba(0.97, 0.35, 0.35, 0.60),
                ),
                HotkeyFeedback::Idle => (
                    Color::TRANSPARENT,
                    Color::TRANSPARENT,
                    if dark { Color::white(0.16) } else { tokens.border() },
                ),
            };

            let base_bg = if dark {
                Color::rgba(0.14, 0.15, 0.17, 0.97)
            } else {
                Color::rgba(0.97, 0.97, 0.99, 0.98)
            };

            // Prepare centered content based on state
            let mut top_text: Option<(String, Color)> = None;
            let caps: Vec<String>;
            let mut sub_text: Option<String> = None;

            if !held_parts.is_empty() && matches!(rec.feedback, HotkeyFeedback::Idle) {
                caps = held_parts.iter().map(|s| s.to_string()).collect();
            } else {
                match &rec.feedback {
                    HotkeyFeedback::Success(spec) => {
                        top_text = Some(("Press Backspace to delete".into(), tokens.text_secondary()));
                        caps = split_hotkey_parts(spec);
                        sub_text = Some("or press keys to edit further".into());
                    }
                    HotkeyFeedback::Conflict { attempted, message } => {
                        top_text = Some((message.clone(), Color::hex(0xF87171)));
                        caps = split_hotkey_parts(attempted);
                        sub_text = Some("Discard or record a new hotkey".into());
                    }
                    HotkeyFeedback::Idle => {
                        if !cur_bound.is_empty() {
                            top_text = Some(("Press Backspace to delete".into(), tokens.text_secondary()));
                            caps = split_hotkey_parts(&cur_bound);
                            sub_text = Some("or press keys to edit further".into());
                        } else {
                            // Subtle cycling Raycast examples
                            let cycle = ((rec.opened_at.elapsed().as_secs() / 2) % 2) as usize;
                            top_text = Some(("e.g.".into(), tokens.text_tertiary()));
                            caps = if cycle == 0 {
                                vec!["Ctrl".into(), "Alt".into(), "A".into()]
                            } else {
                                vec!["Alt".into(), "Shift".into(), "V".into()]
                            };
                            sub_text = Some("Single Step".into());
                            ctx.request_repaint_after(Duration::from_millis(600));
                        }
                    }
                }
            }

            let max_pop_text_w = (pop_w - 24.0).max(120.0);
            let top_style = TextStyle::new(11.5).weight(Weight::Medium);
            let sub_style = TextStyle::new(11.0).weight(Weight::Medium);
            let top_l = top_text
                .as_ref()
                .map(|(t, col)| (layout_fitted_text(ctx, t, &top_style, max_pop_text_w), *col));
            let sub_l = sub_text
                .as_ref()
                .map(|s| layout_fitted_text(ctx, s, &sub_style, max_pop_text_w));
            let cap_style = TextStyle::new(12.0).weight(Weight::Semibold);
            let sub_cap_style = TextStyle::new(8.5).weight(Weight::Bold);
            let cap_items: Vec<_> = caps
                .iter()
                .map(|c| {
                    let (side, label, is_win) = parse_keycap_visual(c);
                    let side_l = side.map(|s| ctx.text.layout(s, &sub_cap_style));
                    let main_l = if is_win {
                        None
                    } else {
                        Some(ctx.text.layout(label, &cap_style))
                    };
                    (side_l, main_l, is_win)
                })
                .collect();
            let close_l = ctx.text.layout("Close", &TextStyle::new(10.5).weight(Weight::Medium));
            let esc_l = ctx.text.layout("Esc", &TextStyle::new(10.0).weight(Weight::Medium));
            let or_l = ctx.text.layout("or", &TextStyle::new(10.0).weight(Weight::Regular));
            let ent_l = ctx.text.layout("↵", &TextStyle::new(10.5).weight(Weight::Medium));
            let show_enter = !matches!(rec.feedback, HotkeyFeedback::Conflict { .. });
            let right_hints_w = 10.0
                + if show_enter { 18.0 + 4.0 + or_l.size.x + 4.0 } else { 0.0 }
                + (esc_l.size.x + 8.0).max(24.0)
                + 5.0
                + close_l.size.x
                + 10.0;
            let max_tgt_w = (pop_w - 32.0 - right_hints_w).max(40.0);
            let tgt_l = layout_fitted_text(
                ctx,
                &rec.target_label,
                &TextStyle::new(11.0).weight(Weight::Medium),
                max_tgt_w,
            );

            let mut p = ctx.painter(pop_layer, screen);
            p.shadow(card_r.translate(vec2(0.0, 5.0)), Corner::Radius(12.0), 18.0, Color::black(0.36));
            p.fill(card_r, Corner::Radius(12.0), base_bg);
            if top_grad.a > 0.001 {
                p.gradient(body_r, Corner::Radius(12.0), top_grad, bot_grad, vec2(0.0, 1.0));
            }
            p.stroke(card_r, Corner::Radius(12.0), 1.1, border_col);

            // Center keycaps + top/bottom hints
            let cy = body_r.center().y;
            if let Some((tl, col)) = &top_l {
                p.text(vec2(body_r.center().x - tl.size.x * 0.5, body_r.min.y + 16.0), tl, *col);
            }
            if !cap_items.is_empty() {
                let cap_widths: Vec<f32> = cap_items
                    .iter()
                    .map(|(side_l, main_l, is_win)| {
                        let sw = side_l.as_ref().map(|l| l.size.x + 3.0).unwrap_or(0.0);
                        let mw = if *is_win {
                            11.0
                        } else {
                            main_l.as_ref().map(|l| l.size.x).unwrap_or(10.0)
                        };
                        (sw + mw + 14.0).max(26.0)
                    })
                    .collect();
                let total_w: f32 = cap_widths.iter().sum::<f32>()
                    + (cap_widths.len().saturating_sub(1)) as f32 * 6.0;
                let mut kx = body_r.center().x - total_w * 0.5;
                let cap_h = 24.0;
                for ((side_l, main_l, is_win), cw) in cap_items.iter().zip(cap_widths.iter()) {
                    let kr = rect(kx, cy - cap_h * 0.5, *cw, cap_h);
                    p.fill(kr, Corner::Radius(5.5), tokens.control_surface());
                    p.stroke(kr, Corner::Radius(5.5), 0.9, tokens.border());
                    let sw = side_l.as_ref().map(|l| l.size.x + 3.0).unwrap_or(0.0);
                    let mw = if *is_win {
                        10.5
                    } else {
                        main_l.as_ref().map(|l| l.size.x).unwrap_or(0.0)
                    };
                    let mut ix = kr.center().x - (sw + mw) * 0.5;
                    if let Some(sl) = side_l {
                        p.text(
                            vec2(ix, kr.max.y - sl.size.y - 3.5),
                            sl,
                            tokens.text_tertiary(),
                        );
                        ix += sl.size.x + 3.0;
                    }
                    if *is_win {
                        // Crisp 4-pane Windows logo glyph
                        let sq = 4.4;
                        let g = 1.4;
                        let wx = ix;
                        let wy = kr.center().y - (sq + g * 0.5);
                        let col = tokens.text_primary();
                        p.fill(rect(wx, wy, sq, sq), Corner::Radius(0.8), col);
                        p.fill(rect(wx + sq + g, wy, sq, sq), Corner::Radius(0.8), col);
                        p.fill(rect(wx, wy + sq + g, sq, sq), Corner::Radius(0.8), col);
                        p.fill(rect(wx + sq + g, wy + sq + g, sq, sq), Corner::Radius(0.8), col);
                    } else if let Some(ml) = main_l {
                        p.text(
                            vec2(ix, kr.center().y - ml.size.y * 0.5),
                            ml,
                            tokens.text_primary(),
                        );
                    }
                    kx += *cw + 6.0;
                }
            }
            if let Some(sl) = &sub_l {
                p.text(
                    vec2(body_r.center().x - sl.size.x * 0.5, body_r.max.y - 24.0),
                    sl,
                    tokens.text_tertiary(),
                );
            }

            // Footer strip: [Target Icon + Name] ... [Close Esc or ↵]
            p.line(
                vec2(card_r.min.x, footer_r.min.y),
                vec2(card_r.max.x, footer_r.min.y),
                1.0,
                tokens.separator(),
            );
            let fcy = footer_r.center().y;
            let icon_r = Rect::from_center_size(vec2(footer_r.min.x + 18.0, fcy), vec2(15.0, 15.0));
            let icon_id = rec.icon_key.as_deref().and_then(|k| gpu_icons.get(k).copied());
            draw_duotone_icon(&mut p, icon_r, icon_id, Icon::Keyboard, tokens);
            p.text(vec2(icon_r.max.x + 6.0, fcy - tgt_l.size.y * 0.5), &tgt_l, tokens.text_secondary());

            let mut rx = footer_r.max.x - 10.0;
            if show_enter {
                let er = rect(rx - 18.0, fcy - 8.5, 18.0, 17.0);
                p.fill(er, Corner::Radius(4.0), tokens.control_surface());
                p.stroke(er, Corner::Radius(4.0), 0.8, tokens.border());
                p.text_centered(er, &ent_l, tokens.text_secondary(), 1.0);
                rx = er.min.x - 4.0 - or_l.size.x;
                p.text(vec2(rx, fcy - or_l.size.y * 0.5), &or_l, tokens.text_tertiary());
                rx -= 4.0;
            }
            let esc_w = (esc_l.size.x + 8.0).max(24.0);
            let escr = rect(rx - esc_w, fcy - 8.5, esc_w, 17.0);
            p.fill(escr, Corner::Radius(4.0), tokens.control_surface());
            p.stroke(escr, Corner::Radius(4.0), 0.8, tokens.border());
            p.text_centered(escr, &esc_l, tokens.text_secondary(), 1.0);
            p.text(
                vec2(escr.min.x - 5.0 - close_l.size.x, fcy - close_l.size.y * 0.5),
                &close_l,
                tokens.text_secondary(),
            );
        }
    }

    if ui_state.focus != SettingsFocus::None {
        ctx.request_repaint_after(Duration::from_millis(530));
    }

    action
}

// ==================== REUSABLE RAYCAST & DUOTONE PRIMITIVES ====================

fn draw_duotone_icon(
    p: &mut rust_glass::Painter,
    r: Rect,
    img: Option<ImageId>,
    fallback: Icon,
    tokens: PaletteTokens,
) {
    if let Some(id) = img {
        p.image(
            r,
            Corner::Radius(r.width() * 0.24),
            id,
            Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
            Color::WHITE,
        );
    } else {
        p.fill(r, Corner::Radius(r.width() * 0.24), tokens.control_surface());
        p.icon(r.center(), r.width() * 0.58, fallback, tokens.text_secondary());
    }
}

/// Centered Raycast Extension Hero (`56×56` Duotone Icon + `22pt Bold` Title + `13pt` Subtitle).
#[allow(clippy::too_many_arguments)]
fn draw_extension_hero(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    x: f32,
    y: f32,
    w: f32,
    icon_img: Option<ImageId>,
    fallback: Icon,
    title: &str,
    subtitle: &str,
    tokens: PaletteTokens,
) -> f32 {
    let cx = x + w * 0.5;
    let icon_r = Rect::from_center_size(vec2(cx, y + 36.0), vec2(56.0, 56.0));
    let tl = ctx.text.layout(title, &TextStyle::new(22.0).weight(Weight::Bold));
    let sl = ctx.text.layout(subtitle, &TextStyle::new(13.0).weight(Weight::Medium));
    let mut p = ctx.painter(layer, clip);
    draw_duotone_icon(&mut p, icon_r, icon_img, fallback, tokens);
    p.text(vec2(cx - tl.size.x * 0.5, icon_r.max.y + 12.0), &tl, tokens.text_primary());
    p.text(
        vec2(cx - sl.size.x * 0.5, icon_r.max.y + 16.0 + tl.size.y),
        &sl,
        tokens.text_secondary(),
    );
    icon_r.max.y + 16.0 + tl.size.y + sl.size.y + 24.0
}

struct CmdRowOutcome {
    changed: bool,
    hotkey_changed: bool,
    toggled_expand: bool,
}

/// Raycast-style Command / Application Row:
/// `[Icon 22x22] [Title] [> / v?]  ...  [Alias]  [Add Hotkey / Keycaps (×)]  [☑]`
#[allow(clippy::too_many_arguments)]
fn draw_raycast_command_row(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    item_key: &str,
    name: &str,
    icon_key: Option<&str>,
    icon_img: Option<ImageId>,
    fallback_icon: Icon,
    expanded: Option<bool>,
    settings: &mut AtlasSettings,
    ui_state: &mut SettingsUiState,
    interactive: bool,
    blink: bool,
    tokens: PaletteTokens,
    salt: usize,
) -> CmdRowOutcome {
    let mut out = CmdRowOutcome {
        changed: false,
        hotkey_changed: false,
        toggled_expand: false,
    };
    let enabled = settings.is_item_enabled(item_key);
    let editing_alias = matches!(&ui_state.focus, SettingsFocus::Alias(k) if k == item_key);
    let recording_hk = ui_state
        .hotkey_recorder
        .as_ref()
        .is_some_and(|rec| rec.target_key == item_key);

    // 1. Rightmost Enabled Checkbox
    let chk_r = rect(r.max.x - 30.0, r.center().y - 8.0, 16.0, 16.0);
    let chk_resp = ctx.interact(Id::new(("rc_chk", salt, item_key)), chk_r, clip, layer, Sense::Click);
    if chk_resp.hovered && interactive {
        ctx.cursor = Cursor::Pointer;
    }
    if chk_resp.clicked && interactive {
        settings.set_item_enabled(item_key, !enabled);
        out.changed = true;
    }

    // 2. Inline Hotkey Well (`124 × 24`) + Hover Trashbin Delete
    let hk_str = settings.hotkey_for(item_key).to_string();
    let hk_w = 124.0;
    let hk_r = rect(chk_r.min.x - 14.0 - hk_w, r.center().y - 12.0, hk_w, 24.0);
    let clr_r = rect(hk_r.max.x - 23.0, hk_r.center().y - 10.0, 20.0, 20.0);
    let hk_hover_area = hk_r;
    let pointer_in_hk = ctx.input.pointer.is_some_and(|pt| hk_hover_area.contains(pt));
    let show_clear = !hk_str.is_empty() && (pointer_in_hk || recording_hk) && interactive;

    let (clr_clicked, clr_hovered) = if show_clear {
        let cr = ctx.interact(Id::new(("rc_hk_clr", salt, item_key)), clr_r, clip, layer, Sense::Click);
        if cr.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        (cr.clicked, cr.hovered)
    } else {
        (false, false)
    };

    let hk_resp = ctx.interact(Id::new(("rc_hk", salt, item_key)), hk_r, clip, layer, Sense::Click);
    if hk_resp.hovered && interactive {
        ctx.cursor = Cursor::Pointer;
    }
    if clr_clicked {
        settings.set_hotkey(item_key, "");
        out.hotkey_changed = true;
    } else if hk_resp.clicked && interactive {
        ui_state.open_hotkey_recorder(
            item_key.to_string(),
            name.to_string(),
            icon_key.map(str::to_string),
            hk_r,
        );
    }

    // 3. Inline Alias Well (`84 × 24`)
    let alias_r = rect(hk_r.min.x - 10.0 - 84.0, r.center().y - 12.0, 84.0, 24.0);
    let alias_resp = ctx.interact(Id::new(("rc_al", salt, item_key)), alias_r, clip, layer, Sense::Click);
    if alias_resp.hovered && interactive {
        ctx.cursor = Cursor::Text;
    }
    if alias_resp.clicked && interactive && !editing_alias {
        if let SettingsFocus::Alias(prev_k) = ui_state.focus.clone() {
            settings.set_alias(&prev_k, &ui_state.alias_draft);
            out.changed = true;
        }
        ui_state.alias_draft = settings.alias_for(item_key).to_string();
        ui_state.focus = SettingsFocus::Alias(item_key.to_string());
    }

    // 4. Optional Expandable Title Area (`>` / `v` accordion)
    if expanded.is_some() {
        let left_hit = rect(r.min.x + 8.0, r.min.y + 4.0, (alias_r.min.x - r.min.x - 14.0).max(80.0), r.height() - 8.0);
        let exp_resp = ctx.interact(Id::new(("rc_exp", salt, item_key)), left_hit, clip, layer, Sense::Click);
        if exp_resp.hovered && interactive {
            ctx.cursor = Cursor::Pointer;
        }
        if exp_resp.clicked && interactive {
            out.toggled_expand = true;
        }
    }

    let alias_val = if editing_alias {
        ui_state.alias_draft.as_str()
    } else {
        settings.alias_for(item_key)
    };
    let alias_disp = if alias_val.is_empty() { "Alias" } else { alias_val };
    let al = ctx.text.layout(&truncate_str(alias_disp, 10), &TextStyle::new(11.5).weight(Weight::Medium));
    let nl = ctx.text.layout(&truncate_str(name, 30), &TextStyle::new(13.0).weight(Weight::Medium));
    let add_hk_l = if hk_str.is_empty() {
        Some(ctx.text.layout("Add Hotkey", &TextStyle::new(11.5).weight(Weight::Medium)))
    } else {
        None
    };
    let hk_parts = if !hk_str.is_empty() {
        split_hotkey_parts(&hk_str)
    } else {
        Vec::new()
    };
    let hk_cap_style = TextStyle::new(10.5).weight(Weight::Medium);
    let hk_layouts: Vec<_> = hk_parts.iter().map(|s| ctx.text.layout(s, &hk_cap_style)).collect();

    let mut p = ctx.painter(layer, clip);
    let alpha = if enabled { 1.0 } else { 0.42 };
    let ir = Rect::from_center_size(vec2(r.min.x + 24.0, r.center().y), vec2(22.0, 22.0));
    if let Some(id) = icon_img {
        p.image(ir, Corner::Radius(5.5), id, Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)), Color::WHITE.fade(alpha));
    } else {
        p.fill(ir, Corner::Radius(5.5), tokens.control_surface().fade(alpha));
        p.icon(ir.center(), 13.0, fallback_icon, tokens.text_primary().fade(alpha));
    }
    let tx = ir.max.x + 10.0;
    let ty = r.center().y - nl.size.y * 0.5;
    p.text(vec2(tx, ty), &nl, tokens.text_primary().fade(alpha));
    if let Some(is_open) = expanded {
        let chev_x = tx + nl.size.x + 10.0;
        let cy = r.center().y;
        if is_open {
            p.line(vec2(chev_x - 3.2, cy - 1.4), vec2(chev_x, cy + 1.8), 1.35, tokens.text_secondary());
            p.line(vec2(chev_x, cy + 1.8), vec2(chev_x + 3.2, cy - 1.4), 1.35, tokens.text_secondary());
        } else {
            p.line(vec2(chev_x - 1.4, cy - 3.2), vec2(chev_x + 1.8, cy), 1.35, tokens.text_tertiary());
            p.line(vec2(chev_x + 1.8, cy), vec2(chev_x - 1.4, cy + 3.2), 1.35, tokens.text_tertiary());
        }
    }

    // Alias pill
    if editing_alias || alias_resp.hovered || !alias_val.is_empty() {
        p.fill(alias_r, Corner::Radius(6.0), tokens.card_fill());
        p.stroke(alias_r, Corner::Radius(6.0), 0.9, if editing_alias { Color::hex(0x0A84FF) } else { tokens.border() });
    }
    let ax = alias_r.min.x + 8.0;
    let ay = alias_r.center().y - al.size.y * 0.5;
    p.text(vec2(ax, ay), &al, if alias_val.is_empty() { tokens.text_tertiary() } else { tokens.text_primary() });
    if editing_alias && blink {
        let cx = if alias_val.is_empty() { ax } else { (ax + al.size.x + 1.0).min(alias_r.max.x - 5.0) };
        p.fill(rect(cx, ay + 1.0, 1.4, al.size.y - 2.0), Corner::Radius(0.7), tokens.text_primary());
    }

    // Hotkey well
    if recording_hk || hk_resp.hovered || !hk_str.is_empty() {
        p.fill(hk_r, Corner::Radius(6.0), if recording_hk { tokens.selection() } else { tokens.card_fill() });
        p.stroke(hk_r, Corner::Radius(6.0), 0.9, if recording_hk { Color::hex(0x0A84FF) } else { tokens.border() });
    }
    if let Some(lbl) = &add_hk_l {
        p.text(vec2(hk_r.min.x + 8.0, hk_r.center().y - lbl.size.y * 0.5), lbl, tokens.text_tertiary());
    } else {
        let mut kx = hk_r.min.x + 6.0;
        for l in &hk_layouts {
            let cw = (l.size.x + 8.0).max(18.0);
            if kx + cw > hk_r.max.x - (if show_clear { 24.0 } else { 4.0 }) {
                break;
            }
            let kr = rect(kx, hk_r.center().y - 8.0, cw, 16.0);
            p.fill(kr, Corner::Radius(3.8), tokens.control_surface());
            p.text_centered(kr, l, tokens.text_primary(), 1.0);
            kx += cw + 3.0;
        }
        if show_clear {
            if clr_hovered {
                p.fill(clr_r, Corner::Radius(4.5), Color::hex(0xEF4444).fade(0.18));
            }
            p.icon(
                clr_r.center(),
                12.5,
                Icon::Trash,
                if clr_hovered { Color::hex(0xF87171) } else { tokens.text_secondary() },
            );
        }
    }

    // Enabled checkbox
    p.fill(chk_r, Corner::Radius(4.0), if enabled { Color::hex(0x0A84FF) } else { tokens.card_fill() });
    if !enabled {
        p.stroke(chk_r, Corner::Radius(4.0), 1.0, tokens.border());
    } else {
        p.icon(chk_r.center(), 11.0, Icon::Check, Color::WHITE);
    }

    out
}

fn draw_plus_icon_btn(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    id: &str,
    interactive: bool,
    tokens: PaletteTokens,
) -> bool {
    let resp = ctx.interact(Id::new(id), r, clip, layer, Sense::Click);
    if resp.hovered && interactive {
        ctx.cursor = Cursor::Pointer;
    }
    let mut p = ctx.painter(layer, clip);
    p.fill(r, Corner::Radius(6.0), if resp.hovered && interactive { tokens.selection() } else { tokens.control_surface() });
    p.stroke(r, Corner::Radius(6.0), 0.9, tokens.border());
    let c = r.center();
    let ink = tokens.text_primary();
    p.line(vec2(c.x - 4.5, c.y), vec2(c.x + 4.5, c.y), 1.4, ink);
    p.line(vec2(c.x, c.y - 4.5), vec2(c.x, c.y + 4.5), 1.4, ink);
    resp.clicked && interactive
}

#[allow(clippy::too_many_arguments)]
fn draw_removable_scope_row(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    rr: Rect,
    id: impl std::hash::Hash,
    label: &str,
    interactive: bool,
    tokens: PaletteTokens,
) -> bool {
    let tl = ctx.text.layout(&truncate_str(label, 62), &TextStyle::new(12.5).weight(Weight::Medium));
    let rm_r = rect(rr.max.x - 36.0, rr.center().y - 12.0, 24.0, 24.0);
    let rm_resp = ctx.interact(Id::new(id), rm_r, clip, layer, Sense::Click);
    if rm_resp.hovered && interactive {
        ctx.cursor = Cursor::Pointer;
    }
    let mut p = ctx.painter(layer, clip);
    p.icon(vec2(rr.min.x + 20.0, rr.center().y), 13.5, Icon::Folder, tokens.text_secondary());
    p.text(vec2(rr.min.x + 38.0, rr.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
    if rm_resp.hovered && interactive {
        p.fill(rm_r, Corner::Radius(6.0), Color::hex(0xEF4444).fade(0.16));
    }
    p.icon(
        rm_r.center(),
        13.5,
        Icon::Trash,
        if rm_resp.hovered && interactive { Color::hex(0xF87171) } else { tokens.text_secondary() },
    );
    rm_resp.clicked && interactive
}

fn spawn_folder_picker(
    ui_state: &mut SettingsUiState,
    waker_slot: &Arc<Mutex<Option<Waker>>>,
    make_res: fn(String) -> PendingDialogResult,
) {
    let flag = ui_state.dialog_open.clone();
    let sink = ui_state.pending_dialog_results.clone();
    let waker_ref = waker_slot.clone();
    flag.store(true, Ordering::Release);
    crate::platform::os::pick_folder_dialog(move |picked| {
        if let Some(p) = picked {
            sink.lock_ok().push(make_res(p));
        }
        flag.store(false, Ordering::Release);
        if let Some(w) = waker_ref.lock_ok().as_ref() {
            w.wake();
        }
    });
}

fn toggle_set(set: &mut HashSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.to_string());
    }
}

fn default_app_scopes_display() -> Vec<String> {
    vec![
        "~\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu".into(),
        "C:\\ProgramData\\Microsoft\\Windows\\Start Menu".into(),
    ]
}

fn split_hotkey_parts(spec: &str) -> Vec<String> {
    spec.split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn draw_section_header(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    x: f32,
    y: f32,
    title: &str,
    tokens: PaletteTokens,
) -> f32 {
    let l = ctx.text.layout(title, &TextStyle::new(12.5).weight(Weight::Semibold));
    ctx.painter(layer, clip).text(vec2(x + 4.0, y), &l, tokens.text_secondary());
    y + l.size.y + 8.0
}

fn draw_card_bg(ctx: &mut Context, layer: usize, clip: Rect, r: Rect, tokens: PaletteTokens) {
    let mut p = ctx.painter(layer, clip);
    p.fill(r, Corner::Radius(CARD_RADIUS), tokens.card_fill());
    p.stroke(r, Corner::Radius(CARD_RADIUS), 1.0, tokens.border());
}

fn draw_card_sep(ctx: &mut Context, layer: usize, clip: Rect, x: f32, y: f32, w: f32, tokens: PaletteTokens) {
    ctx.painter(layer, clip).line(vec2(x + 14.0, y), vec2(x + w - 14.0, y), 1.0, tokens.separator());
}

#[allow(clippy::too_many_arguments)]
fn draw_row_title_sub(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    title: &str,
    sub: Option<&str>,
    flash: f32,
    tokens: PaletteTokens,
) {
    let tl = ctx.text.layout(title, &TextStyle::new(13.0).weight(Weight::Medium));
    let sl = sub.map(|s| ctx.text.layout(s, &TextStyle::new(11.5).weight(Weight::Regular)));
    let mut p = ctx.painter(layer, clip);
    let tx = r.min.x + 14.0;
    let ty = if let Some(s) = &sl {
        r.center().y - (tl.size.y + s.size.y + 2.0) * 0.5
    } else {
        r.center().y - tl.size.y * 0.5
    };
    if flash > 0.01 {
        let pill = rect(tx - 6.0, ty - 2.0, tl.size.x + 12.0, tl.size.y + 4.0);
        p.fill(pill, Corner::Capsule, Color::hex(0x0A84FF).fade(0.35 * flash));
    }
    p.text(vec2(tx, ty), &tl, tokens.text_primary());
    if let Some(s) = &sl {
        p.text(vec2(tx, ty + tl.size.y + 2.0), s, tokens.text_tertiary());
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_row_title_sub_top(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    title: &str,
    sub: Option<&str>,
    flash: f32,
    tokens: PaletteTokens,
) {
    let tl = ctx.text.layout(title, &TextStyle::new(13.0).weight(Weight::Medium));
    let sl = sub.map(|s| ctx.text.layout(s, &TextStyle::new(11.5).weight(Weight::Regular)));
    let mut p = ctx.painter(layer, clip);
    let tx = r.min.x + 14.0;
    let ty = r.min.y + 14.0;
    if flash > 0.01 {
        let pill = rect(tx - 6.0, ty - 2.0, tl.size.x + 12.0, tl.size.y + 4.0);
        p.fill(pill, Corner::Capsule, Color::hex(0x0A84FF).fade(0.35 * flash));
    }
    p.text(vec2(tx, ty), &tl, tokens.text_primary());
    if let Some(s) = &sl {
        p.text(vec2(tx, ty + tl.size.y + 3.0), s, tokens.text_tertiary());
    }
}

fn draw_glass_toggle(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    row_r: Rect,
    id: impl std::hash::Hash,
    val: &mut bool,
    interactive: bool,
) -> bool {
    let scale = 0.84;
    let tw = 60.0 * scale;
    let th = 27.0 * scale + 4.0;
    let tbox = rect(row_r.max.x - 14.0 - tw, row_r.center().y - th * 0.5, tw, th);
    let prev = *val;
    let mut tmp = *val;
    let mut ui = Ui::new(ctx, layer, Id::new(id), tbox);
    ui.clip = clip;
    ui.add(Toggle::new(&mut tmp).tint(Color::hex(0x0A84FF)).scale(scale));
    if interactive && tmp != prev {
        *val = tmp;
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn draw_dropdown_pill(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    row_r: Rect,
    id: &str,
    label: &str,
    is_open: bool,
    interactive: bool,
    tokens: PaletteTokens,
) -> (Rect, bool) {
    let tl = ctx.text.layout(label, &TextStyle::new(12.5).weight(Weight::Medium));
    let w = (tl.size.x + 36.0).max(108.0);
    let r = rect(row_r.max.x - 14.0 - w, row_r.center().y - 13.5, w, 27.0);
    let resp = ctx.interact(Id::new(id), r, clip, layer, Sense::Click);
    if resp.hovered && interactive {
        ctx.cursor = Cursor::Pointer;
    }
    let mut p = ctx.painter(layer, clip);
    p.fill(
        r,
        Corner::Radius(7.0),
        if is_open || (resp.hovered && interactive) {
            tokens.selection()
        } else {
            tokens.control_surface()
        },
    );
    p.stroke(r, Corner::Radius(7.0), 0.9, if is_open { Color::hex(0x0A84FF).fade(0.75) } else { tokens.border() });
    p.text(vec2(r.min.x + 10.0, r.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
    let cx = r.max.x - 13.0;
    let cy = r.center().y;
    p.line(vec2(cx - 3.0, cy - 1.2), vec2(cx, cy + 1.8), 1.3, tokens.text_secondary());
    p.line(vec2(cx, cy + 1.8), vec2(cx + 3.0, cy - 1.2), 1.3, tokens.text_secondary());
    (r, resp.clicked && interactive)
}

#[allow(clippy::too_many_arguments)]
fn draw_pill_button(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    id: &str,
    label: &str,
    destructive: bool,
    enabled: bool,
    interactive: bool,
    tokens: PaletteTokens,
) -> bool {
    let resp = ctx.interact(Id::new(id), r, clip, layer, Sense::Click);
    let active = enabled && interactive;
    if resp.hovered && active {
        ctx.cursor = Cursor::Pointer;
    }
    let tl = ctx.text.layout(label, &TextStyle::new(12.5).weight(Weight::Medium));
    let mut p = ctx.painter(layer, clip);
    let bg = if destructive && active && resp.hovered {
        Color::hex(0xEF4444).fade(0.24)
    } else if resp.hovered && active {
        tokens.selection()
    } else {
        tokens.control_surface().fade(if enabled { 1.0 } else { 0.45 })
    };
    let ink = if !enabled {
        tokens.text_tertiary()
    } else if destructive {
        Color::hex(0xF87171)
    } else {
        tokens.text_primary()
    };
    p.fill(r, Corner::Radius(7.0), bg);
    p.stroke(r, Corner::Radius(7.0), 0.9, tokens.border().fade(if enabled { 1.0 } else { 0.45 }));
    p.text_centered(r, &tl, ink, 1.0);
    resp.clicked && active
}

#[allow(clippy::too_many_arguments)]
fn draw_inline_segment(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    id: &str,
    selected: &mut usize,
    labels: &[&str],
    interactive: bool,
    tokens: PaletteTokens,
) -> bool {
    let n = labels.len().max(1);
    let cell_w = (r.width() - 4.0) / n as f32;
    let mut changed = false;
    {
        let mut p = ctx.painter(layer, clip);
        p.fill(r, Corner::Radius(8.0), tokens.card_fill());
        p.stroke(r, Corner::Radius(8.0), 0.9, tokens.border());
    }
    for (i, lbl) in labels.iter().enumerate() {
        let cr = rect(r.min.x + 2.0 + i as f32 * cell_w, r.min.y + 2.0, cell_w, r.height() - 4.0);
        let resp = ctx.interact(Id::new((id, i)), cr, clip, layer, Sense::Click);
        if resp.hovered && interactive {
            ctx.cursor = Cursor::Pointer;
        }
        if resp.clicked && interactive && *selected != i {
            *selected = i;
            changed = true;
        }
        let tl = ctx.text.layout(lbl, &TextStyle::new(12.0).weight(if *selected == i { Weight::Semibold } else { Weight::Medium }));
        let mut p = ctx.painter(layer, clip);
        if *selected == i {
            p.fill(cr, Corner::Radius(6.0), tokens.selection());
        } else if resp.hovered && interactive {
            p.fill(cr, Corner::Radius(6.0), tokens.row_hover());
        }
        p.text_centered(cr, &tl, if *selected == i { tokens.text_primary() } else { tokens.text_secondary() }, 1.0);
    }
    changed
}

fn draw_shortcut_well(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    hotkey: &str,
    recording: bool,
    tokens: PaletteTokens,
) {
    let parts = split_hotkey_parts(hotkey);
    let cap_style = TextStyle::new(11.0).weight(Weight::Medium);
    let layouts: Vec<_> = parts.iter().map(|s| ctx.text.layout(s, &cap_style)).collect();
    let mut p = ctx.painter(layer, clip);
    p.fill(r, Corner::Radius(6.0), if recording { tokens.selection() } else { tokens.card_fill() });
    p.stroke(r, Corner::Radius(6.0), 1.0, if recording { Color::hex(0x0A84FF) } else { tokens.border() });
    let total_w: f32 = layouts.iter().map(|l| (l.size.x + 10.0).max(20.0)).sum::<f32>()
        + if layouts.len() > 1 { (layouts.len() - 1) as f32 * 4.0 } else { 0.0 };
    let mut x = r.center().x - total_w * 0.5;
    for l in &layouts {
        let cw = (l.size.x + 10.0).max(20.0);
        let cr = rect(x, r.center().y - 8.5, cw, 17.0);
        p.fill(cr, Corner::Radius(4.0), tokens.control_surface());
        p.text_centered(cr, l, tokens.text_primary(), 1.0);
        x += cw + 4.0;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_window_mode_card(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    label: &str,
    compact_preview: bool,
    selected: bool,
    interactive: bool,
    tokens: PaletteTokens,
    dark: bool,
) -> bool {
    let resp = ctx.interact(Id::new(("wm_card", label)), r, clip, layer, Sense::Click);
    if resp.hovered && interactive {
        ctx.cursor = Cursor::Pointer;
    }
    let lbl = ctx.text.layout(label, &TextStyle::new(11.5).weight(if selected { Weight::Semibold } else { Weight::Medium }));
    let mut p = ctx.painter(layer, clip);
    let (top_c, bot_c) = if selected {
        (Color::hex(0x3B82F6).fade(0.55), Color::hex(0x1E1B4B).fade(0.85))
    } else if dark {
        (Color::white(0.08), Color::white(0.03))
    } else {
        (Color::black(0.09), Color::black(0.04))
    };
    p.gradient(r, Corner::Radius(8.0), top_c, bot_c, vec2(0.4, 1.0));
    p.stroke(r, Corner::Radius(8.0), if selected { 1.8 } else { 1.0 }, if selected { Color::hex(0x0A84FF) } else { tokens.border() });

    if compact_preview {
        let pill = Rect::from_center_size(r.center(), vec2(88.0, 16.0));
        p.fill(pill, Corner::Capsule, Color::rgba(0.10, 0.11, 0.13, 0.88));
        p.stroke(pill, Corner::Capsule, 0.8, Color::white(0.28));
        p.fill(Rect::from_center_size(vec2(pill.min.x + 10.0, pill.center().y), vec2(5.0, 5.0)), Corner::Capsule, Color::white(0.45));
    } else {
        let panel = Rect::from_center_size(r.center(), vec2(88.0, 52.0));
        p.fill(panel, Corner::Radius(7.0), Color::rgba(0.10, 0.11, 0.13, 0.90));
        p.stroke(panel, Corner::Radius(7.0), 0.8, Color::white(0.28));
        p.line(vec2(panel.min.x + 6.0, panel.min.y + 13.0), vec2(panel.max.x - 6.0, panel.min.y + 13.0), 0.7, Color::white(0.14));
        for row_i in 0..3 {
            let ry = panel.min.y + 19.0 + row_i as f32 * 9.0;
            p.fill(rect(panel.min.x + 8.0, ry, 50.0 - row_i as f32 * 8.0, 4.0), Corner::Capsule, Color::white(if row_i == 0 { 0.45 } else { 0.18 }));
        }
    }
    p.text(vec2(r.center().x - lbl.size.x * 0.5, r.max.y + 6.0), &lbl, if selected { tokens.text_primary() } else { tokens.text_secondary() });
    resp.clicked && interactive
}

#[allow(clippy::too_many_arguments)]
fn draw_inline_filter_bar(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    placeholder: &str,
    ui_state: &mut SettingsUiState,
    interactive: bool,
    blink: bool,
    tokens: PaletteTokens,
) {
    let resp = ctx.interact(Id::new("set_list_filter"), r, clip, layer, Sense::Click);
    if resp.hovered && interactive {
        ctx.cursor = Cursor::Text;
    }
    if resp.clicked && interactive {
        ui_state.focus = SettingsFocus::ListFilter;
    }
    let disp = if ui_state.list_filter.is_empty() { placeholder } else { &ui_state.list_filter };
    let tl = ctx.text.layout(disp, &TextStyle::new(13.0).weight(Weight::Medium));
    let col_alias = ctx.text.layout("Alias", &TextStyle::new(11.0).weight(Weight::Semibold));
    let col_hk = ctx.text.layout("Hotkey", &TextStyle::new(11.0).weight(Weight::Semibold));
    let mut p = ctx.painter(layer, clip);
    p.icon(vec2(r.min.x + 20.0, r.center().y), 13.5, Icon::Search, tokens.text_tertiary());
    let tx = r.min.x + 34.0;
    let ty = r.center().y - tl.size.y * 0.5;
    p.text(vec2(tx, ty), &tl, if ui_state.list_filter.is_empty() { tokens.text_tertiary() } else { tokens.text_primary() });
    if ui_state.focus == SettingsFocus::ListFilter && blink {
        let cx = if ui_state.list_filter.is_empty() { tx } else { tx + tl.size.x + 1.0 };
        p.fill(rect(cx, ty + 1.0, 1.5, tl.size.y - 2.0), Corner::Radius(0.75), tokens.text_primary());
    }
    p.text(vec2(r.max.x - 254.0, r.center().y - col_alias.size.y * 0.5), &col_alias, tokens.text_tertiary());
    p.text(vec2(r.max.x - 160.0, r.center().y - col_hk.size.y * 0.5), &col_hk, tokens.text_tertiary());
}

#[allow(clippy::too_many_arguments)]
fn draw_text_input_box(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    id: &str,
    placeholder: &str,
    value: &str,
    focused: bool,
    blink: bool,
    interactive: bool,
    tokens: PaletteTokens,
    on_focus: impl FnOnce(),
) {
    let resp = ctx.interact(Id::new(id), r, clip, layer, Sense::Click);
    if resp.hovered && interactive {
        ctx.cursor = Cursor::Text;
    }
    if resp.clicked && interactive {
        on_focus();
    }
    let disp = if value.is_empty() { placeholder } else { value };
    let tl = ctx.text.layout(&truncate_str(disp, 48), &TextStyle::new(12.5).weight(Weight::Medium));
    let mut p = ctx.painter(layer, clip);
    p.fill(r, Corner::Radius(7.0), tokens.control_surface());
    p.stroke(r, Corner::Radius(7.0), 0.9, if focused { Color::hex(0x0A84FF) } else { tokens.border() });
    let tx = r.min.x + 9.0;
    let ty = r.center().y - tl.size.y * 0.5;
    p.text(vec2(tx, ty), &tl, if value.is_empty() { tokens.text_tertiary() } else { tokens.text_primary() });
    if focused && blink {
        let cx = if value.is_empty() { tx } else { (tx + tl.size.x + 1.0).min(r.max.x - 6.0) };
        p.fill(rect(cx, ty + 1.0, 1.5, tl.size.y - 2.0), Corner::Radius(0.75), tokens.text_primary());
    }
}

fn pop_to_root_label(secs: Option<u64>) -> &'static str {
    match secs {
        Some(0) => "Immediately",
        Some(5) => "After 5 seconds",
        Some(15) => "After 15 seconds",
        Some(30) => "After 30 seconds",
        Some(60) => "After 60 seconds",
        Some(90) => "After 90 seconds",
        Some(_) => "After 90 seconds",
        None => "Never",
    }
}

fn retention_label(days: Option<u32>) -> &'static str {
    match days {
        Some(1) => "1 Day",
        Some(7) => "1 Week",
        Some(30) => "1 Month",
        Some(90) => "3 Months",
        Some(180) => "6 Months",
        Some(365) => "1 Year",
        Some(_) => "3 Months",
        None => "Unlimited",
    }
}

fn seq_timeout_label(secs: Option<u64>) -> &'static str {
    match secs {
        Some(60) => "1 Minute",
        Some(300) => "5 Minutes",
        Some(900) => "15 Minutes",
        Some(1800) => "30 Minutes",
        Some(3600) => "1 Hour",
        Some(_) => "5 Minutes",
        None => "Never",
    }
}

fn ensure_contributors_loaded(
    state: &Arc<Mutex<ContributorsState>>,
    data_dir: &Path,
    waker_slot: &Arc<Mutex<Option<Waker>>>,
) {
    let should_spawn = {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        if st.fetched || st.loading {
            false
        } else {
            st.loading = true;
            // Seed from disk cache immediately so the UI isn't blank while refreshing live data
            let cache_path = data_dir.join("contributors_cache.json");
            if let Ok(raw) = std::fs::read_to_string(&cache_path)
                && let Ok(mut cached) = serde_json::from_str::<Vec<ContributorInfo>>(&raw)
            {
                cached.sort_by(|a, b| b.contributions.cmp(&a.contributions).then_with(|| a.login.cmp(&b.login)));
                st.entries = cached;
            }
            let av_dir = data_dir.join("avatars");
            for c in &st.entries.clone() {
                let p = av_dir.join(format!("{}.png", c.login));
                if let Ok(bytes) = std::fs::read(&p)
                    && let Ok(img) = image::load_from_memory(&bytes)
                {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    st.avatar_pixels.insert(c.login.clone(), (w, h, rgba.into_raw()));
                }
            }
            true
        }
    };
    if !should_spawn {
        return;
    }

    let st_bg = Arc::clone(state);
    let dir = data_dir.to_path_buf();
    let waker_ref = Arc::clone(waker_slot);
    std::thread::spawn(move || {
        let url = "https://api.github.com/repos/JyotirmoyDas05/Atlas/contributors?per_page=25";
        let mut fresh: Option<Vec<ContributorInfo>> = None;
        if let Some(body) = crate::services::opengraph::fetch_http_json_text(url, 256 * 1024)
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&body)
            && let Some(arr) = val.as_array()
        {
            let mut list: Vec<ContributorInfo> = arr
                .iter()
                .filter_map(|item| {
                    let login = item.get("login")?.as_str()?.to_string();
                    let contributions = item.get("contributions")?.as_u64()? as u32;
                    let avatar_url = item.get("avatar_url")?.as_str()?.to_string();
                    let html_url = item.get("html_url")?.as_str()?.to_string();
                    Some(ContributorInfo {
                        login,
                        contributions,
                        avatar_url,
                        html_url,
                    })
                })
                .collect();
            list.sort_by(|a, b| {
                b.contributions
                    .cmp(&a.contributions)
                    .then_with(|| a.login.to_ascii_lowercase().cmp(&b.login.to_ascii_lowercase()))
            });
            if !list.is_empty() {
                if let Ok(json) = serde_json::to_string(&list) {
                    let _ = std::fs::write(dir.join("contributors_cache.json"), json);
                }
                fresh = Some(list);
            }
        }

        let entries_to_fetch = {
            let mut st = st_bg.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(list) = fresh {
                st.entries = list;
            }
            st.fetched = true;
            st.loading = false;
            st.entries.clone()
        };
        if let Some(w) = waker_ref.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            w.wake();
        }

        // Fetch latest profile pictures for every contributor and cache as 64×64 PNGs
        let av_dir = dir.join("avatars");
        let _ = std::fs::create_dir_all(&av_dir);
        for c in entries_to_fetch {
            let sep = if c.avatar_url.contains('?') { '&' } else { '?' };
            let av_url = format!("{}{sep}s=96", c.avatar_url);
            if let Some(bytes) = crate::services::opengraph::fetch_http_image_bytes(&av_url, 512 * 1024)
                && let Ok(img) = image::load_from_memory(&bytes)
            {
                let resized = img
                    .resize_to_fill(64, 64, image::imageops::FilterType::Lanczos3)
                    .to_rgba8();
                let (w, h) = resized.dimensions();
                let _ = resized.save(av_dir.join(format!("{}.png", c.login)));
                st_bg
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .avatar_pixels
                    .insert(c.login.clone(), (w, h, resized.into_raw()));
                if let Some(w) = waker_ref.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    w.wake();
                }
            }
        }
    });
}

fn commit_recorded_hotkey(
    ui_state: &mut SettingsUiState,
    settings: &mut AtlasSettings,
    apps: &[AppEntry],
    commands: &[BuiltinCommand],
    target_key: &str,
    spec: String,
) -> SettingsAction {
    if let Some(owner) =
        settings.find_hotkey_conflict_resolved(&spec, Some(target_key), |key| {
            resolve_hotkey_owner_label(key, apps, commands)
        })
    {
        if let Some(r) = &mut ui_state.hotkey_recorder {
            r.feedback = HotkeyFeedback::Conflict {
                attempted: spec,
                message: format!("Already used by {owner}"),
            };
        }
        return SettingsAction::None;
    }
    if target_key == "__launcher__" {
        settings.hotkey = spec.clone();
    } else {
        settings.set_hotkey(target_key, &spec);
    }
    if let Some(r) = &mut ui_state.hotkey_recorder {
        r.feedback = HotkeyFeedback::Success(spec);
    }
    SettingsAction::Changed {
        chrome_changed: false,
        hotkey_changed: true,
        launch_login_changed: false,
        clipboard_changed: false,
        indexer_changed: false,
        apps_changed: false,
    }
}

fn vk_to_modifier_key(vk: u32) -> Option<ModifierKey> {
    match vk {
        0xA2 => Some(ModifierKey::LCtrl),
        0xA3 => Some(ModifierKey::RCtrl),
        0xA4 => Some(ModifierKey::LAlt),
        0xA5 => Some(ModifierKey::RAlt),
        0xA0 => Some(ModifierKey::LShift),
        0xA1 => Some(ModifierKey::RShift),
        0x5B => Some(ModifierKey::LSuper),
        0x5C => Some(ModifierKey::RSuper),
        _ => None,
    }
}

fn vk_to_key_label(vk: u32, is_extended: bool) -> Option<(String, bool)> {
    let res = match vk {
        0x20 => ("Space".into(), false),
        0x09 => ("Tab".into(), false),
        0x14 => ("CapsLock".into(), true),
        0x13 => ("Pause".into(), true),
        0x21 => ("PageUp".into(), false),
        0x22 => ("PageDown".into(), false),
        0x23 => ("End".into(), false),
        0x24 => ("Home".into(), false),
        0x25 => ("Left".into(), false),
        0x26 => ("Up".into(), false),
        0x27 => ("Right".into(), false),
        0x28 => ("Down".into(), false),
        0x2C => ("PrintScreen".into(), true),
        0x2D => ("Insert".into(), true),
        0x2E => ("Delete".into(), false),
        0x91 => ("ScrollLock".into(), true),
        0x60..=0x69 => (format!("Num{}", vk - 0x60), true),
        0x6A => ("Num*".into(), true),
        0x6B => ("Num+".into(), true),
        0x6D => ("Num-".into(), true),
        0x6E => ("Num.".into(), true),
        0x6F => ("Num/".into(), true),
        0x0D if is_extended => ("NumEnter".into(), true),
        0x70..=0x87 => (format!("F{}", vk - 0x6F), true),
        0x30..=0x39 => (char::from_u32(vk)?.to_string(), false),
        0x41..=0x5A => (char::from_u32(vk)?.to_string(), false),
        0xBA => (";".into(), false),
        0xBB => ("=".into(), false),
        0xBC => (",".into(), false),
        0xBD => ("-".into(), false),
        0xBE => (".".into(), false),
        0xBF => ("/".into(), false),
        0xC0 => ("`".into(), false),
        0xDB => ("[".into(), false),
        0xDC => ("\\".into(), false),
        0xDD => ("]".into(), false),
        0xDE => ("'".into(), false),
        _ => return None,
    };
    Some(res)
}

fn resolve_hotkey_owner_label(
    key: &str,
    apps: &[AppEntry],
    commands: &[BuiltinCommand],
) -> Option<String> {
    if let Some(app) = apps
        .iter()
        .find(|a| a.icon_key == key || format!("app:{}", a.launch_target) == key)
    {
        return Some(app.name.clone());
    }
    if let Some(cmd) = commands.iter().find(|c| format!("cmd:{:?}", c.id) == key) {
        return Some(match cmd.id {
            BuiltinCommandId::AtlasSettings => "Atlas Settings".into(),
            BuiltinCommandId::WindowsSettings => "System Settings".into(),
            _ => cmd.title.to_string(),
        });
    }
    if let Some(slug) = key.strip_prefix("wm:")
        && let Some(wm) = WindowCommandId::from_slug(slug)
    {
        return Some(wm.title().to_string());
    }
    if let Some(rest) = key.strip_prefix("wm_custom:") {
        return Some(format!("Custom Command ({rest})"));
    }
    if let Some(rest) = key.strip_prefix("wm_layout:") {
        return Some(format!("Window Layout ({rest})"));
    }
    None
}

fn parse_keycap_visual(token: &str) -> (Option<&'static str>, &str, bool) {
    match token {
        "LWin" => (Some("L"), "Win", true),
        "RWin" => (Some("R"), "Win", true),
        "Win" | "Super" | "Meta" => (None, "Win", true),
        "LCtrl" => (Some("L"), "Ctrl", false),
        "RCtrl" => (Some("R"), "Ctrl", false),
        "LAlt" => (Some("L"), "Alt", false),
        "RAlt" => (Some("R"), "Alt", false),
        "LShift" => (Some("L"), "Shift", false),
        "RShift" => (Some("R"), "Shift", false),
        other => (None, other, false),
    }
}

fn layout_fitted_text(
    ctx: &mut Context,
    text: &str,
    style: &TextStyle,
    max_width: f32,
) -> std::rc::Rc<rust_glass::text::TextLayout> {
    let full = ctx.text.layout(text, style);
    if full.size.x <= max_width {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 1usize;
    let mut hi = chars.len();
    let mut best = ctx.text.layout("…", style);
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let cand = format!("{}…", chars[..mid].iter().collect::<String>().trim_end());
        let laid = ctx.text.layout(&cand, style);
        if laid.size.x <= max_width {
            best = laid;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    best
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max_chars.saturating_sub(1)).collect::<String>())
    }
}

fn format_rem_px(v: f32) -> String {
    if (v - v.round()).abs() < 0.001 {
        format!("{}", v.round() as i32)
    } else {
        format!("{v:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

fn format_num(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn parse_opt_pct(raw: &str) -> Option<f32> {
    let t = raw.trim();
    if t.is_empty() {
        None
    } else {
        t.parse::<f32>().ok().map(|v| v.clamp(5.0, 100.0))
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_window_management_pane(
    ctx: &mut Context,
    detail_layer: usize,
    body_rect: Rect,
    content_x: f32,
    y: &mut f32,
    content_w: f32,
    dropdown_anchor: &mut Rect,
    ui_state: &mut SettingsUiState,
    settings: &mut AtlasSettings,
    apps: &[AppEntry],
    gpu_icons: &HashMap<String, ImageId>,
    interactive: bool,
    blink: bool,
    tokens: PaletteTokens,
    mark_anchor: &mut impl FnMut(&str, f32, &mut SettingsUiState) -> f32,
) -> SettingsAction {
    // Handle sub-views (Create Command / Create Layout) with live Monitor Preview
    match ui_state.wm_subview.clone() {
        WmSubView::CreateCommand(mut draft) => {
            let act = draw_wm_create_command_view(
                ctx,
                detail_layer,
                body_rect,
                content_x,
                y,
                content_w,
                &mut draft,
                ui_state,
                settings,
                gpu_icons,
                interactive,
                blink,
                tokens,
            );
            if matches!(ui_state.wm_subview, WmSubView::CreateCommand(_)) {
                ui_state.wm_subview = WmSubView::CreateCommand(draft);
            }
            return act;
        }
        WmSubView::CreateLayout(mut draft) => {
            let act = draw_wm_create_layout_view(
                ctx,
                detail_layer,
                body_rect,
                content_x,
                y,
                content_w,
                &mut draft,
                ui_state,
                settings,
                apps,
                gpu_icons,
                interactive,
                blink,
                tokens,
            );
            if matches!(ui_state.wm_subview, WmSubView::CreateLayout(_)) {
                ui_state.wm_subview = WmSubView::CreateLayout(draft);
            }
            return act;
        }
        WmSubView::Main => {}
    }

    let mut action = SettingsAction::None;

    *y = draw_extension_hero(
        ctx,
        detail_layer,
        body_rect,
        content_x,
        *y,
        content_w,
        gpu_icons.get("set_icon:WindowManagement").copied(),
        Icon::Window,
        "Window Management",
        "Move and resize your application windows.",
        tokens,
    );

    // 1. General Window Management Options Card (Window Gap, Screen Gap, Cycling, Presets)
    let cfg_h = 56.0 * 4.0;
    let cfg_card = rect(content_x, *y, content_w, cfg_h);
    draw_card_bg(ctx, detail_layer, body_rect, cfg_card, tokens);

    // Row 1: Window Gap
    let r1 = rect(content_x, *y, content_w, 56.0);
    let fl1 = mark_anchor("wm_gap", *y, ui_state);
    draw_row_title_sub(ctx, detail_layer, body_rect, r1, "Window Gap", Some("Gap between windows"), fl1, tokens);
    let (a1, c1) = draw_dropdown_pill(
        ctx, detail_layer, body_rect, r1, "wm_dd_gap",
        settings.wm_window_gap.label(),
        ui_state.open_dropdown == Some(SettingsDropdown::WmWindowGap),
        interactive, tokens,
    );
    if ui_state.open_dropdown == Some(SettingsDropdown::WmWindowGap) {
        *dropdown_anchor = a1;
    }
    if c1 {
        ui_state.open_dropdown = if ui_state.open_dropdown == Some(SettingsDropdown::WmWindowGap) {
            None
        } else {
            Some(SettingsDropdown::WmWindowGap)
        };
    }
    *y += 56.0;

    // Row 2: Screen Gap
    draw_card_sep(ctx, detail_layer, body_rect, content_x, *y, content_w, tokens);
    let r2 = rect(content_x, *y, content_w, 56.0);
    let fl2 = mark_anchor("wm_screen_gap", *y, ui_state);
    draw_row_title_sub(ctx, detail_layer, body_rect, r2, "Screen Gap", Some("Gap from windows to the screen edge"), fl2, tokens);
    let (a2, c2) = draw_dropdown_pill(
        ctx, detail_layer, body_rect, r2, "wm_dd_sgap",
        settings.wm_screen_gap.label(),
        ui_state.open_dropdown == Some(SettingsDropdown::WmScreenGap),
        interactive, tokens,
    );
    if ui_state.open_dropdown == Some(SettingsDropdown::WmScreenGap) {
        *dropdown_anchor = a2;
    }
    if c2 {
        ui_state.open_dropdown = if ui_state.open_dropdown == Some(SettingsDropdown::WmScreenGap) {
            None
        } else {
            Some(SettingsDropdown::WmScreenGap)
        };
    }
    *y += 56.0;

    // Row 3: Cycling
    draw_card_sep(ctx, detail_layer, body_rect, content_x, *y, content_w, tokens);
    let r3 = rect(content_x, *y, content_w, 56.0);
    let fl3 = mark_anchor("wm_cycling", *y, ui_state);
    draw_row_title_sub(ctx, detail_layer, body_rect, r3, "Cycling", Some("Cycle sizes when using half commands"), fl3, tokens);
    let (a3, c3) = draw_dropdown_pill(
        ctx, detail_layer, body_rect, r3, "wm_dd_cyc",
        settings.wm_cycling.label(),
        ui_state.open_dropdown == Some(SettingsDropdown::WmCycling),
        interactive, tokens,
    );
    if ui_state.open_dropdown == Some(SettingsDropdown::WmCycling) {
        *dropdown_anchor = a3;
    }
    if c3 {
        ui_state.open_dropdown = if ui_state.open_dropdown == Some(SettingsDropdown::WmCycling) {
            None
        } else {
            Some(SettingsDropdown::WmCycling)
        };
    }
    *y += 56.0;

    // Row 4: Presets
    draw_card_sep(ctx, detail_layer, body_rect, content_x, *y, content_w, tokens);
    let r4 = rect(content_x, *y, content_w, 56.0);
    let fl4 = mark_anchor("wm_presets", *y, ui_state);
    draw_row_title_sub(ctx, detail_layer, body_rect, r4, "Presets", Some("Apply hotkeys from other window management apps"), fl4, tokens);
    let (a4, c4) = draw_dropdown_pill(
        ctx, detail_layer, body_rect, r4, "wm_dd_preset",
        "Apply Preset",
        ui_state.open_dropdown == Some(SettingsDropdown::WmPreset),
        interactive, tokens,
    );
    if ui_state.open_dropdown == Some(SettingsDropdown::WmPreset) {
        *dropdown_anchor = a4;
    }
    if c4 {
        ui_state.open_dropdown = if ui_state.open_dropdown == Some(SettingsDropdown::WmPreset) {
            None
        } else {
            Some(SettingsDropdown::WmPreset)
        };
    }
    *y = cfg_card.max.y + 16.0;

    // 2. Create Command & Create Layout Quick Action Card
    let _fl_c = mark_anchor("wm_custom", *y, ui_state);
    let create_card = rect(content_x, *y, content_w, ROW_H * 2.0);
    draw_card_bg(ctx, detail_layer, body_rect, create_card, tokens);
    let cc_r = rect(content_x, *y, content_w, ROW_H);
    if draw_wm_action_row(
        ctx, detail_layer, body_rect, cc_r, "wm_act_create_cmd",
        "Create Command",
        gpu_icons.get("wm_icon:create-command").copied(),
        interactive, tokens,
    ) {
        ui_state.open_wm_create_command(None);
        return SettingsAction::None;
    }
    *y += ROW_H;
    draw_card_sep(ctx, detail_layer, body_rect, content_x, *y, content_w, tokens);
    let cl_r = rect(content_x, *y, content_w, ROW_H);
    if draw_wm_action_row(
        ctx, detail_layer, body_rect, cl_r, "wm_act_create_lay",
        "Create Layout",
        gpu_icons.get("wm_icon:create-layout").copied(),
        interactive, tokens,
    ) {
        ui_state.open_wm_create_layout(None);
        return SettingsAction::None;
    }
    *y = create_card.max.y + 16.0;

    // 3. Saved Custom Commands & Layouts
    if !settings.wm_custom_commands.is_empty() || !settings.wm_layouts.is_empty() {
        *y = draw_section_header(ctx, detail_layer, body_rect, content_x, *y, "Custom Commands & Layouts", tokens);
        let total_custom = settings.wm_custom_commands.len() + settings.wm_layouts.len();
        let cust_card = rect(content_x, *y, content_w, total_custom as f32 * ROW_H);
        draw_card_bg(ctx, detail_layer, body_rect, cust_card, tokens);

        let mut edit_cmd: Option<CustomWindowCommand> = None;
        let mut del_cmd_idx: Option<usize> = None;
        let mut row_i = 0usize;
        let cmds_clone = settings.wm_custom_commands.clone();
        for (i, custom) in cmds_clone.iter().enumerate() {
            let rr = rect(content_x, *y, content_w, ROW_H);
            if row_i > 0 {
                draw_card_sep(ctx, detail_layer, body_rect, content_x, *y, content_w, tokens);
            }
            let key = custom.item_key();
            let row_for_rc = rect(rr.min.x, rr.min.y, rr.width() - 56.0, rr.height());
            let res = draw_raycast_command_row(
                ctx, detail_layer, body_rect, row_for_rc,
                &key, &custom.name,
                Some("wm_icon:custom"), gpu_icons.get("wm_icon:custom").copied(), Icon::Window,
                None, settings, ui_state, interactive, blink, tokens, 600 + i,
            );
            if res.hotkey_changed {
                action = SettingsAction::Changed {
                    chrome_changed: false, hotkey_changed: true, launch_login_changed: false,
                    clipboard_changed: false, indexer_changed: false, apps_changed: false,
                };
            } else if res.changed {
                action = SettingsAction::simple_changed();
            }
            let edit_r = rect(rr.max.x - 54.0, rr.center().y - 11.0, 22.0, 22.0);
            let del_r = rect(rr.max.x - 28.0, rr.center().y - 11.0, 22.0, 22.0);
            let er = ctx.interact(Id::new(("wm_cc_ed", i)), edit_r, body_rect, detail_layer, Sense::Click);
            let dr = ctx.interact(Id::new(("wm_cc_dl", i)), del_r, body_rect, detail_layer, Sense::Click);
            if (er.hovered || dr.hovered) && interactive {
                ctx.cursor = Cursor::Pointer;
            }
            if er.clicked && interactive {
                edit_cmd = Some(custom.clone());
            }
            if dr.clicked && interactive {
                del_cmd_idx = Some(i);
            }
            let mut p = ctx.painter(detail_layer, body_rect);
            if er.hovered && interactive {
                p.fill(edit_r, Corner::Radius(6.0), tokens.row_hover());
            }
            p.icon(edit_r.center(), 13.0, Icon::Pencil, tokens.text_secondary());
            if dr.hovered && interactive {
                p.fill(del_r, Corner::Radius(6.0), tokens.row_hover());
            }
            p.icon(del_r.center(), 13.0, Icon::Trash, if dr.hovered { Color::hex(0xF87171) } else { tokens.text_secondary() });
            *y += ROW_H;
            row_i += 1;
        }
        if let Some(c) = edit_cmd {
            ui_state.open_wm_create_command(Some(&c));
            return SettingsAction::None;
        }
        if let Some(i) = del_cmd_idx {
            let k = settings.wm_custom_commands[i].item_key();
            settings.wm_custom_commands.remove(i);
            settings.hotkeys.remove(&k);
            settings.aliases.remove(&k);
            action = SettingsAction::Changed {
                chrome_changed: false, hotkey_changed: true, launch_login_changed: false,
                clipboard_changed: false, indexer_changed: false, apps_changed: false,
            };
        }

        let mut edit_lay: Option<WindowLayout> = None;
        let mut del_lay_idx: Option<usize> = None;
        let lays_clone = settings.wm_layouts.clone();
        for (i, layout) in lays_clone.iter().enumerate() {
            let rr = rect(content_x, *y, content_w, ROW_H);
            if row_i > 0 {
                draw_card_sep(ctx, detail_layer, body_rect, content_x, *y, content_w, tokens);
            }
            let key = layout.item_key();
            let row_for_rc = rect(rr.min.x, rr.min.y, rr.width() - 56.0, rr.height());
            let res = draw_raycast_command_row(
                ctx, detail_layer, body_rect, row_for_rc,
                &key, &layout.name,
                Some("wm_icon:layout"), gpu_icons.get("wm_icon:layout").copied(), Icon::Grid,
                None, settings, ui_state, interactive, blink, tokens, 700 + i,
            );
            if res.hotkey_changed {
                action = SettingsAction::Changed {
                    chrome_changed: false, hotkey_changed: true, launch_login_changed: false,
                    clipboard_changed: false, indexer_changed: false, apps_changed: false,
                };
            } else if res.changed {
                action = SettingsAction::simple_changed();
            }
            let edit_r = rect(rr.max.x - 54.0, rr.center().y - 11.0, 22.0, 22.0);
            let del_r = rect(rr.max.x - 28.0, rr.center().y - 11.0, 22.0, 22.0);
            let er = ctx.interact(Id::new(("wm_ly_ed", i)), edit_r, body_rect, detail_layer, Sense::Click);
            let dr = ctx.interact(Id::new(("wm_ly_dl", i)), del_r, body_rect, detail_layer, Sense::Click);
            if (er.hovered || dr.hovered) && interactive {
                ctx.cursor = Cursor::Pointer;
            }
            if er.clicked && interactive {
                edit_lay = Some(layout.clone());
            }
            if dr.clicked && interactive {
                del_lay_idx = Some(i);
            }
            let mut p = ctx.painter(detail_layer, body_rect);
            if er.hovered && interactive {
                p.fill(edit_r, Corner::Radius(6.0), tokens.row_hover());
            }
            p.icon(edit_r.center(), 13.0, Icon::Pencil, tokens.text_secondary());
            if dr.hovered && interactive {
                p.fill(del_r, Corner::Radius(6.0), tokens.row_hover());
            }
            p.icon(del_r.center(), 13.0, Icon::Trash, if dr.hovered { Color::hex(0xF87171) } else { tokens.text_secondary() });
            *y += ROW_H;
            row_i += 1;
        }
        if let Some(l) = edit_lay {
            ui_state.open_wm_create_layout(Some(&l));
            return SettingsAction::None;
        }
        if let Some(i) = del_lay_idx {
            let k = settings.wm_layouts[i].item_key();
            settings.wm_layouts.remove(i);
            settings.hotkeys.remove(&k);
            settings.aliases.remove(&k);
            action = SettingsAction::Changed {
                chrome_changed: false, hotkey_changed: true, launch_login_changed: false,
                clipboard_changed: false, indexer_changed: false, apps_changed: false,
            };
        }
        *y = cust_card.max.y + 18.0;
    }

    // 4. Built-in Commands List ("Commands" -> "Move & Resize")
    *y = draw_section_header(ctx, detail_layer, body_rect, content_x, *y, "Commands · Move & Resize", tokens);
    let flt_r = rect(content_x, *y, content_w, 32.0);
    draw_text_input_box(
        ctx, detail_layer, body_rect, flt_r, "wm_cmd_filter",
        "Filter window management commands...",
        &ui_state.list_filter,
        ui_state.focus == SettingsFocus::ListFilter,
        blink, interactive, tokens,
        || ui_state.focus = SettingsFocus::ListFilter,
    );
    *y += 42.0;

    let q = ui_state.list_filter.trim();
    let visible_cmds: Vec<WindowCommandId> = WindowCommandId::ALL
        .iter()
        .copied()
        .filter(|c| {
            q.is_empty()
                || fuzzy_score(q, c.title()).is_some()
                || fuzzy_score(q, c.keywords()).is_some()
        })
        .collect();

    let mut card_h = 0.0_f32;
    for &c in &visible_cmds {
        card_h += ROW_H;
        if c.configurable().is_some() && ui_state.expanded_commands.contains(&c.item_key()) {
            card_h += 44.0;
        }
    }
    let cmds_card = rect(content_x, *y, content_w, card_h.max(ROW_H));
    draw_card_bg(ctx, detail_layer, body_rect, cmds_card, tokens);

    let mut hover_tooltip: Option<(Rect, &'static str)> = None;
    for (i, &cmd) in visible_cmds.iter().enumerate() {
        let rr = rect(content_x, *y, content_w, ROW_H);
        if i > 0 {
            draw_card_sep(ctx, detail_layer, body_rect, content_x, *y, content_w, tokens);
        }
        let key = cmd.item_key();
        let icon_key = cmd.icon_key();
        let cfg_kind = cmd.configurable();
        let exp = cfg_kind.map(|_| ui_state.expanded_commands.contains(&key));

        let res = draw_raycast_command_row(
            ctx, detail_layer, body_rect, rr,
            &key, cmd.title(),
            Some(&icon_key), gpu_icons.get(&icon_key).copied(), Icon::Window,
            exp, settings, ui_state, interactive, blink, tokens, 800 + i,
        );
        if res.toggled_expand {
            if ui_state.expanded_commands.contains(&key) {
                ui_state.expanded_commands.remove(&key);
            } else {
                ui_state.expanded_commands.insert(key.clone());
            }
        }
        if res.hotkey_changed {
            action = SettingsAction::Changed {
                chrome_changed: false, hotkey_changed: true, launch_login_changed: false,
                clipboard_changed: false, indexer_changed: false, apps_changed: false,
            };
        } else if res.changed {
            action = SettingsAction::simple_changed();
        }

        // Hover `i` info badge & tooltip (exact Raycast style!)
        if interactive && ctx.input.pointer.is_some_and(|pt| rr.contains(pt) && body_rect.contains(pt)) {
            let info_r = rect(rr.max.x - 278.0, rr.center().y - 9.0, 18.0, 18.0);
            let i_resp = ctx.interact(Id::new(("wm_info", i)), info_r, body_rect, detail_layer, Sense::Hover);
            ctx.painter(detail_layer, body_rect).icon(
                info_r.center(),
                13.5,
                Icon::Info,
                if i_resp.hovered { tokens.text_primary() } else { tokens.text_tertiary() },
            );
            if i_resp.hovered {
                hover_tooltip = Some((info_r, cmd.description()));
            }
        }
        *y += ROW_H;

        // Expandable sub-row for Almost Maximize / Make Larger / Make Smaller / Move *
        if let Some(kind) = cfg_kind
            && ui_state.expanded_commands.contains(&key)
        {
            draw_card_sep(ctx, detail_layer, body_rect, content_x + 28.0, *y, content_w - 28.0, tokens);
            let sub_r = rect(content_x + 18.0, *y, content_w - 18.0, 44.0);
            let (lbl, val_str, dd_kind, dd_id) = match kind {
                WmCommandConfigKind::AlmostMaximize => (
                    "Percentage",
                    format!("{}%", settings.wm_almost_maximize_pct),
                    SettingsDropdown::WmAlmostMaximizePct,
                    "wm_dd_am_pct",
                ),
                WmCommandConfigKind::ResizeStep => (
                    "Resize Step",
                    format!("{}%", settings.wm_resize_step_pct),
                    SettingsDropdown::WmResizeStepPct,
                    "wm_dd_rs_pct",
                ),
                WmCommandConfigKind::MoveStep => (
                    "Move Step",
                    format!("{}%", settings.wm_move_step_pct),
                    SettingsDropdown::WmMoveStepPct,
                    "wm_dd_mv_pct",
                ),
            };
            draw_row_title_sub(ctx, detail_layer, body_rect, sub_r, lbl, None, 0.0, tokens);
            let (da, dc) = draw_dropdown_pill(
                ctx, detail_layer, body_rect, sub_r, dd_id,
                &val_str,
                ui_state.open_dropdown == Some(dd_kind),
                interactive, tokens,
            );
            if ui_state.open_dropdown == Some(dd_kind) {
                *dropdown_anchor = da;
            }
            if dc {
                ui_state.open_dropdown = if ui_state.open_dropdown == Some(dd_kind) {
                    None
                } else {
                    Some(dd_kind)
                };
            }
            *y += 44.0;
        }
    }
    *y = cmds_card.max.y + 24.0;

    // Render floating `i` description tooltip on Popup layer
    if let Some((anchor, desc)) = hover_tooltip {
        let tip_layer = ctx.layer(Id::new("wm_info_tip"), Order::Popup);
        let style = TextStyle::new(11.5).weight(Weight::Medium);
        let tl = ctx.text.layout(desc, &style);
        let tw = (tl.size.x + 18.0).min(340.0);
        let th = tl.size.y + 12.0;
        let tx = (anchor.center().x - tw * 0.5).clamp(SIDEBAR_WIDTH + 12.0, ctx.screen.max.x - tw - 12.0);
        let ty = (anchor.min.y - th - 6.0).max(TOOLBAR_HEIGHT + 8.0);
        let tr = rect(tx, ty, tw, th);
        let mut p = ctx.painter(tip_layer, ctx.screen);
        p.shadow(tr.translate(vec2(0.0, 3.0)), Corner::Radius(8.0), 10.0, Color::black(0.30));
        p.fill(tr, Corner::Radius(8.0), Color::rgba(0.11, 0.12, 0.14, 0.96));
        p.stroke(tr, Corner::Radius(8.0), 0.9, tokens.border());
        p.text(vec2(tr.min.x + 9.0, tr.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
    }

    action
}

#[allow(clippy::too_many_arguments)]
fn draw_wm_action_row(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    r: Rect,
    id: &str,
    title: &str,
    icon_img: Option<ImageId>,
    interactive: bool,
    tokens: PaletteTokens,
) -> bool {
    let resp = ctx.interact(Id::new(id), r, clip, layer, Sense::Click);
    if resp.hovered && interactive {
        ctx.cursor = Cursor::Pointer;
    }
    let tl = ctx.text.layout(title, &TextStyle::new(13.0).weight(Weight::Medium));
    let mut p = ctx.painter(layer, clip);
    if resp.hovered && interactive {
        p.fill(r, Corner::Radius(8.0), tokens.row_hover());
    }
    let ir = Rect::from_center_size(vec2(r.min.x + 24.0, r.center().y), vec2(22.0, 22.0));
    draw_duotone_icon(&mut p, ir, icon_img, Icon::Plus, tokens);
    p.text(vec2(r.min.x + 44.0, r.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
    let plus_c = vec2(r.max.x - 22.0, r.center().y);
    p.stroke(Rect::from_center_size(plus_c, vec2(17.0, 17.0)), Corner::Capsule, 1.1, tokens.text_tertiary());
    p.line(vec2(plus_c.x - 3.6, plus_c.y), vec2(plus_c.x + 3.6, plus_c.y), 1.3, tokens.text_secondary());
    p.line(vec2(plus_c.x, plus_c.y - 3.6), vec2(plus_c.x, plus_c.y + 3.6), 1.3, tokens.text_secondary());
    resp.clicked && interactive
}

#[allow(clippy::too_many_arguments)]
fn draw_anchor_grid(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    x: f32,
    y: f32,
    w: f32,
    id_salt: &str,
    selected: &mut WindowAnchor,
    interactive: bool,
    tokens: PaletteTokens,
) -> bool {
    let mut changed = false;
    let gap = 8.0;
    let cell_w = ((w - gap * 2.0) / 3.0).min(86.0);
    let cell_h = 34.0;
    for (row_i, row) in WindowAnchor::GRID.iter().enumerate() {
        for (col_i, &anc) in row.iter().enumerate() {
            let cr = rect(
                x + col_i as f32 * (cell_w + gap),
                y + row_i as f32 * (cell_h + gap),
                cell_w,
                cell_h,
            );
            let resp = ctx.interact(Id::new((id_salt, row_i, col_i)), cr, clip, layer, Sense::Click);
            if resp.hovered && interactive {
                ctx.cursor = Cursor::Pointer;
            }
            if resp.clicked && interactive {
                *selected = anc;
                changed = true;
            }
            let active = *selected == anc;
            let mut p = ctx.painter(layer, clip);
            p.fill(
                cr,
                Corner::Radius(7.0),
                if active {
                    Color::hex(0x0A84FF).fade(0.24)
                } else if resp.hovered && interactive {
                    tokens.row_hover()
                } else {
                    tokens.control_surface()
                },
            );
            p.stroke(
                cr,
                Corner::Radius(7.0),
                if active { 1.3 } else { 0.85 },
                if active { Color::hex(0x3B82F6) } else { tokens.border() },
            );
            // Mini window indicator positioned inside the cell according to anchor
            let mw = 14.0;
            let mh = 10.0;
            let inner = rect(cr.center().x - 15.0, cr.center().y - 9.5, 30.0, 19.0);
            p.stroke(inner, Corner::Radius(3.0), 0.9, tokens.text_tertiary().fade(0.55));
            let bx = match col_i {
                0 => inner.min.x + 2.0,
                1 => inner.center().x - mw * 0.5,
                _ => inner.max.x - mw - 2.0,
            };
            let by = match row_i {
                0 => inner.min.y + 2.0,
                1 => inner.center().y - mh * 0.5,
                _ => inner.max.y - mh - 2.0,
            };
            p.fill(
                rect(bx, by, mw, mh),
                Corner::Radius(2.0),
                if active { Color::hex(0x60A5FA) } else { tokens.text_secondary() },
            );
        }
    }
    changed
}

fn draw_monitor_preview_box(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    preview_r: Rect,
    windows: &[(ScreenRect, String, Color)],
    work: ScreenRect,
    tokens: PaletteTokens,
) {
    let label_style = TextStyle::new(10.5).weight(Weight::Semibold);
    let layouts: Vec<_> = windows
        .iter()
        .map(|(_, label, _)| {
            if label.is_empty() {
                None
            } else {
                Some(ctx.text.layout(&truncate_str(label, 14), &label_style))
            }
        })
        .collect();
    let mut p = ctx.painter(layer, clip);
    p.gradient(
        preview_r,
        Corner::Radius(10.0),
        Color::rgba(0.11, 0.12, 0.15, 0.96),
        Color::rgba(0.05, 0.06, 0.08, 0.98),
        vec2(0.3, 1.0),
    );
    p.stroke(preview_r, Corner::Radius(10.0), 1.0, tokens.border());
    let sx = preview_r.width() / work.w.max(1) as f32;
    let sy = preview_r.height() / work.h.max(1) as f32;
    for ((wr, _, tint), tl_opt) in windows.iter().zip(layouts.iter()) {
        let rx = preview_r.min.x + ((wr.x - work.x) as f32 * sx);
        let ry = preview_r.min.y + ((wr.y - work.y) as f32 * sy);
        let rw = (wr.w as f32 * sx).max(16.0);
        let rh = (wr.h as f32 * sy).max(14.0);
        let r = rect(rx, ry, rw, rh);
        p.shadow(r.translate(vec2(0.0, 3.0)), Corner::Radius(6.0), 10.0, Color::black(0.35));
        p.fill(r, Corner::Radius(6.0), tint.fade(0.84));
        p.stroke(r, Corner::Radius(6.0), 1.0, Color::white(0.45));
        if let Some(tl) = tl_opt
            && rw > 36.0
        {
            p.text_centered(r, tl, Color::white(0.92), 1.0);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_wm_create_command_view(
    ctx: &mut Context,
    detail_layer: usize,
    body_rect: Rect,
    content_x: f32,
    y: &mut f32,
    content_w: f32,
    draft: &mut WmCommandDraft,
    ui_state: &mut SettingsUiState,
    settings: &mut AtlasSettings,
    gpu_icons: &HashMap<String, ImageId>,
    interactive: bool,
    blink: bool,
    tokens: PaletteTokens,
) -> SettingsAction {
    // Header with Back + Title
    let hdr_r = rect(content_x, *y, content_w, 34.0);
    let title_str = if draft.editing_id.is_some() {
        "Edit Command"
    } else {
        "Create Command"
    };
    {
        let tl = ctx.text.layout(title_str, &TextStyle::new(16.0).weight(Weight::Semibold));
        let mut p = ctx.painter(detail_layer, body_rect);
        let ir = Rect::from_center_size(vec2(hdr_r.min.x + 12.0, hdr_r.center().y), vec2(22.0, 22.0));
        draw_duotone_icon(&mut p, ir, gpu_icons.get("wm_icon:create-command").copied(), Icon::Plus, tokens);
        p.text(vec2(ir.max.x + 10.0, hdr_r.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
    }
    *y += 46.0;

    let left_w = 276.0;
    let right_x = content_x + left_w + 22.0;
    let right_w = (content_w - left_w - 22.0).max(260.0);

    // Left: Live Monitor Preview
    let (dw, dh) = crate::platform::os::active_display_work_size();
    let work = ScreenRect { x: 0, y: 0, w: dw, h: dh };
    let cur = ScreenRect {
        x: dw / 4,
        y: dh / 4,
        w: dw / 2,
        h: dh / 2,
    };
    let preview_rect = compute_custom_rect(
        work,
        cur,
        parse_opt_pct(&draft.width_text),
        parse_opt_pct(&draft.height_text),
        draft.offset_x_text.trim().parse::<i32>().unwrap_or(0),
        draft.offset_y_text.trim().parse::<i32>().unwrap_or(0),
        draft.anchor,
        draft.use_preferred_gaps,
        &settings.wm_config(),
    );
    let mon_h = (left_w * (dh as f32 / dw.max(1) as f32)).clamp(150.0, 210.0);
    let mon_r = rect(content_x, *y + 18.0, left_w, mon_h);
    draw_monitor_preview_box(
        ctx,
        detail_layer,
        body_rect,
        mon_r,
        &[(preview_rect, draft.name.clone(), Color::rgba(0.76, 0.80, 0.86, 1.0))],
        work,
        tokens,
    );
    let cap_l = ctx.text.layout(
        &format!("Display · {dw} × {dh}"),
        &TextStyle::new(11.0).weight(Weight::Medium),
    );
    ctx.painter(detail_layer, body_rect).text(
        vec2(mon_r.min.x + 2.0, mon_r.max.y + 10.0),
        &cap_l,
        tokens.text_tertiary(),
    );

    // Right: Form Fields
    let mut ry = *y;
    let lbl_style = TextStyle::new(12.0).weight(Weight::Medium);
    let nl = ctx.text.layout("Name", &lbl_style);
    ctx.painter(detail_layer, body_rect).text(vec2(right_x, ry), &nl, tokens.text_secondary());
    ry += 20.0;
    draw_text_input_box(
        ctx, detail_layer, body_rect, rect(right_x, ry, right_w, 30.0),
        "wm_cc_name", "e.g. Balanced Center", &draft.name,
        ui_state.focus == SettingsFocus::WmCmdName, blink, interactive, tokens,
        || ui_state.focus = SettingsFocus::WmCmdName,
    );
    ry += 42.0;

    let sl = ctx.text.layout("Size (% — blank = Auto)", &lbl_style);
    ctx.painter(detail_layer, body_rect).text(vec2(right_x, ry), &sl, tokens.text_secondary());
    ry += 20.0;
    let half_w = (right_w - 10.0) * 0.5;
    draw_text_input_box(
        ctx, detail_layer, body_rect, rect(right_x, ry, half_w, 30.0),
        "wm_cc_w", "W Auto %", &draft.width_text,
        ui_state.focus == SettingsFocus::WmCmdWidth, blink, interactive, tokens,
        || ui_state.focus = SettingsFocus::WmCmdWidth,
    );
    draw_text_input_box(
        ctx, detail_layer, body_rect, rect(right_x + half_w + 10.0, ry, half_w, 30.0),
        "wm_cc_h", "H Auto %", &draft.height_text,
        ui_state.focus == SettingsFocus::WmCmdHeight, blink, interactive, tokens,
        || ui_state.focus = SettingsFocus::WmCmdHeight,
    );
    ry += 42.0;

    let ol = ctx.text.layout("Offset (pt)", &lbl_style);
    ctx.painter(detail_layer, body_rect).text(vec2(right_x, ry), &ol, tokens.text_secondary());
    ry += 20.0;
    draw_text_input_box(
        ctx, detail_layer, body_rect, rect(right_x, ry, half_w, 30.0),
        "wm_cc_ox", "X 0", &draft.offset_x_text,
        ui_state.focus == SettingsFocus::WmCmdOffsetX, blink, interactive, tokens,
        || ui_state.focus = SettingsFocus::WmCmdOffsetX,
    );
    draw_text_input_box(
        ctx, detail_layer, body_rect, rect(right_x + half_w + 10.0, ry, half_w, 30.0),
        "wm_cc_oy", "Y 0", &draft.offset_y_text,
        ui_state.focus == SettingsFocus::WmCmdOffsetY, blink, interactive, tokens,
        || ui_state.focus = SettingsFocus::WmCmdOffsetY,
    );
    ry += 40.0;

    // Use preferred gap settings toggle
    let gap_row = rect(right_x, ry, right_w, 34.0);
    let gl = ctx.text.layout("Use preferred gap settings", &lbl_style);
    ctx.painter(detail_layer, body_rect).text(vec2(right_x, gap_row.center().y - gl.size.y * 0.5), &gl, tokens.text_secondary());
    draw_glass_toggle(ctx, detail_layer, body_rect, gap_row, "wm_cc_gaps", &mut draft.use_preferred_gaps, interactive);
    ry += 42.0;

    let pl = ctx.text.layout("Position", &lbl_style);
    ctx.painter(detail_layer, body_rect).text(vec2(right_x, ry), &pl, tokens.text_secondary());
    ry += 22.0;
    draw_anchor_grid(ctx, detail_layer, body_rect, right_x, ry, right_w, "wm_cc_anc", &mut draft.anchor, interactive, tokens);
    ry += 34.0 * 3.0 + 16.0 + 18.0;

    // Footer buttons: Cancel | Create / Save
    let btn_y = ry.max(mon_r.max.y + 44.0);
    let save_r = rect(content_x + content_w - 92.0, btn_y, 92.0, 32.0);
    let cancel_r = rect(save_r.min.x - 90.0, btn_y, 80.0, 32.0);
    if draw_pill_button(ctx, detail_layer, body_rect, cancel_r, "wm_cc_cancel", "Cancel", false, true, interactive, tokens) {
        ui_state.wm_subview = WmSubView::Main;
        ui_state.focus = SettingsFocus::None;
        return SettingsAction::None;
    }
    let can_save = !draft.name.trim().is_empty();
    let save_lbl = if draft.editing_id.is_some() { "Save" } else { "Create" };
    if draw_pill_button(ctx, detail_layer, body_rect, save_r, "wm_cc_save", save_lbl, false, can_save, interactive, tokens) {
        let id = draft.editing_id.clone().unwrap_or_else(|| {
            format!(
                "cmd_{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            )
        });
        let entry = CustomWindowCommand {
            id: id.clone(),
            name: draft.name.trim().to_string(),
            width_pct: parse_opt_pct(&draft.width_text),
            height_pct: parse_opt_pct(&draft.height_text),
            offset_x: draft.offset_x_text.trim().parse::<i32>().unwrap_or(0),
            offset_y: draft.offset_y_text.trim().parse::<i32>().unwrap_or(0),
            anchor: draft.anchor,
            use_preferred_gaps: draft.use_preferred_gaps,
        };
        if let Some(slot) = settings.wm_custom_commands.iter_mut().find(|c| c.id == id) {
            *slot = entry;
        } else {
            settings.wm_custom_commands.push(entry);
        }
        ui_state.wm_subview = WmSubView::Main;
        ui_state.focus = SettingsFocus::None;
        return SettingsAction::simple_changed();
    }

    *y = btn_y + 52.0;
    SettingsAction::None
}

#[allow(clippy::too_many_arguments)]
fn draw_wm_create_layout_view(
    ctx: &mut Context,
    detail_layer: usize,
    body_rect: Rect,
    content_x: f32,
    y: &mut f32,
    content_w: f32,
    draft: &mut WmLayoutDraft,
    ui_state: &mut SettingsUiState,
    settings: &mut AtlasSettings,
    apps: &[AppEntry],
    gpu_icons: &HashMap<String, ImageId>,
    interactive: bool,
    blink: bool,
    tokens: PaletteTokens,
) -> SettingsAction {
    let hdr_r = rect(content_x, *y, content_w, 34.0);
    let title_str = if draft.editing_id.is_some() {
        "Edit Window Layout"
    } else {
        "Create Window Layout"
    };
    {
        let tl = ctx.text.layout(title_str, &TextStyle::new(16.0).weight(Weight::Semibold));
        let mut p = ctx.painter(detail_layer, body_rect);
        let ir = Rect::from_center_size(vec2(hdr_r.min.x + 12.0, hdr_r.center().y), vec2(22.0, 22.0));
        draw_duotone_icon(&mut p, ir, gpu_icons.get("wm_icon:create-layout").copied(), Icon::Grid, tokens);
        p.text(vec2(ir.max.x + 10.0, hdr_r.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
    }
    *y += 46.0;

    let left_w = 276.0;
    let right_x = content_x + left_w + 22.0;
    let right_w = (content_w - left_w - 22.0).max(260.0);

    let (dw, dh) = crate::platform::os::active_display_work_size();
    let work = ScreenRect { x: 0, y: 0, w: dw, h: dh };
    let cfg = settings.wm_config();
    let palette_colors = [
        Color::hex(0x60A5FA),
        Color::hex(0x34D399),
        Color::hex(0xFBBF24),
        Color::hex(0xC084FC),
        Color::hex(0xF472B6),
    ];
    let preview_wins: Vec<(ScreenRect, String, Color)> = draft
        .entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let cur = ScreenRect { x: 0, y: 0, w: dw / 2, h: dh };
            let r = compute_custom_rect(
                work, cur, e.width_pct, e.height_pct, e.offset_x, e.offset_y,
                e.anchor, draft.use_preferred_gaps, &cfg,
            );
            (r, e.app_name.clone(), palette_colors[i % palette_colors.len()])
        })
        .collect();
    let mon_h = (left_w * (dh as f32 / dw.max(1) as f32)).clamp(150.0, 210.0);
    let mon_r = rect(content_x, *y + 18.0, left_w, mon_h);
    draw_monitor_preview_box(ctx, detail_layer, body_rect, mon_r, &preview_wins, work, tokens);
    let cap_l = ctx.text.layout(
        &format!("Display · {dw} × {dh}"),
        &TextStyle::new(11.0).weight(Weight::Medium),
    );
    ctx.painter(detail_layer, body_rect).text(
        vec2(mon_r.min.x + 2.0, mon_r.max.y + 10.0),
        &cap_l,
        tokens.text_tertiary(),
    );

    let mut ry = *y;
    let lbl_style = TextStyle::new(12.0).weight(Weight::Medium);
    let nl = ctx.text.layout("Name", &lbl_style);
    ctx.painter(detail_layer, body_rect).text(vec2(right_x, ry), &nl, tokens.text_secondary());
    ry += 20.0;
    draw_text_input_box(
        ctx, detail_layer, body_rect, rect(right_x, ry, right_w, 30.0),
        "wm_ly_name", "e.g. Coding Workspace", &draft.name,
        ui_state.focus == SettingsFocus::WmLayoutName, blink, interactive, tokens,
        || ui_state.focus = SettingsFocus::WmLayoutName,
    );
    ry += 38.0;

    let gap_row = rect(right_x, ry, right_w, 32.0);
    let gl = ctx.text.layout("Use preferred gap settings", &lbl_style);
    ctx.painter(detail_layer, body_rect).text(vec2(right_x, gap_row.center().y - gl.size.y * 0.5), &gl, tokens.text_secondary());
    draw_glass_toggle(ctx, detail_layer, body_rect, gap_row, "wm_ly_gaps", &mut draft.use_preferred_gaps, interactive);
    ry += 38.0;

    // Applications Header + "+ Add" button
    let ll = ctx.text.layout("Layout Applications", &lbl_style);
    ctx.painter(detail_layer, body_rect).text(vec2(right_x, ry + 5.0), &ll, tokens.text_secondary());
    if draw_pill_button(
        ctx, detail_layer, body_rect, rect(right_x + right_w - 76.0, ry, 76.0, 26.0),
        "wm_ly_add_btn", if draft.app_picker_open { "Done" } else { "+ Add" },
        false, true, interactive, tokens,
    ) {
        draft.app_picker_open = !draft.app_picker_open;
        if draft.app_picker_open {
            draft.app_search.clear();
            ui_state.focus = SettingsFocus::WmLayoutAppSearch;
        }
    }
    ry += 34.0;

    // Searchable installed app picker
    if draft.app_picker_open {
        draw_text_input_box(
            ctx, detail_layer, body_rect, rect(right_x, ry, right_w, 28.0),
            "wm_ly_app_q", "Search installed applications...", &draft.app_search,
            ui_state.focus == SettingsFocus::WmLayoutAppSearch, blink, interactive, tokens,
            || ui_state.focus = SettingsFocus::WmLayoutAppSearch,
        );
        ry += 34.0;
        let q = draft.app_search.trim();
        let picks: Vec<&AppEntry> = apps
            .iter()
            .filter(|a| q.is_empty() || fuzzy_score(q, &a.name).is_some())
            .take(5)
            .collect();
        let box_r = rect(right_x, ry, right_w, (picks.len().max(1) as f32) * 30.0);
        draw_card_bg(ctx, detail_layer, body_rect, box_r, tokens);
        for (i, app) in picks.iter().enumerate() {
            let pr = rect(right_x, ry + i as f32 * 30.0, right_w, 30.0);
            let resp = ctx.interact(Id::new(("wm_ly_pick", i)), pr, body_rect, detail_layer, Sense::Click);
            if resp.hovered && interactive {
                ctx.cursor = Cursor::Pointer;
            }
            if resp.clicked && interactive {
                let default_anchor = if draft.entries.is_empty() {
                    WindowAnchor::MiddleLeft
                } else {
                    WindowAnchor::MiddleRight
                };
                draft.entries.push(WindowLayoutEntry {
                    app_name: app.name.clone(),
                    launch_target: app.launch_target.clone(),
                    exe_hint: app.file_path.clone().unwrap_or_default(),
                    width_pct: Some(50.0),
                    height_pct: Some(100.0),
                    offset_x: 0,
                    offset_y: 0,
                    anchor: default_anchor,
                });
                draft.selected_entry = draft.entries.len() - 1;
                draft.load_selected_fields();
                draft.app_picker_open = false;
                ui_state.focus = SettingsFocus::None;
            }
            let al = ctx.text.layout(&truncate_str(&app.name, 28), &TextStyle::new(12.5).weight(Weight::Medium));
            let mut p = ctx.painter(detail_layer, body_rect);
            if resp.hovered && interactive {
                p.fill(pr, Corner::Radius(6.0), tokens.selection());
            }
            p.text(vec2(pr.min.x + 10.0, pr.center().y - al.size.y * 0.5), &al, tokens.text_primary());
        }
        ry = box_r.max.y + 10.0;
    }

    // Selected App Chips
    if !draft.entries.is_empty() {
        let mut cx = right_x;
        let mut rm_entry = None;
        for i in 0..draft.entries.len() {
            let name = truncate_str(&draft.entries[i].app_name, 14);
            let tl = ctx.text.layout(&name, &TextStyle::new(11.5).weight(Weight::Medium));
            let cw = (tl.size.x + 34.0).min(right_w);
            if cx + cw > right_x + right_w + 1.0 && cx > right_x {
                cx = right_x;
                ry += 30.0;
            }
            let cr = rect(cx, ry, cw, 26.0);
            let del_r = rect(cr.max.x - 20.0, cr.center().y - 8.0, 16.0, 16.0);
            let dr = ctx.interact(Id::new(("wm_ly_rm", i)), del_r, body_rect, detail_layer, Sense::Click);
            let resp = ctx.interact(Id::new(("wm_ly_sel", i)), cr, body_rect, detail_layer, Sense::Click);
            if (resp.hovered || dr.hovered) && interactive {
                ctx.cursor = Cursor::Pointer;
            }
            if dr.clicked && interactive {
                rm_entry = Some(i);
            } else if resp.clicked && interactive {
                draft.sync_selected_fields();
                draft.selected_entry = i;
                draft.load_selected_fields();
            }
            let sel = draft.selected_entry == i;
            let mut p = ctx.painter(detail_layer, body_rect);
            p.fill(cr, Corner::Radius(7.0), if sel { Color::hex(0x0A84FF).fade(0.26) } else { tokens.control_surface() });
            p.stroke(cr, Corner::Radius(7.0), 0.9, if sel { Color::hex(0x3B82F6) } else { tokens.border() });
            p.text(vec2(cr.min.x + 8.0, cr.center().y - tl.size.y * 0.5), &tl, tokens.text_primary());
            p.icon(del_r.center(), 10.5, Icon::Close, if dr.hovered { Color::hex(0xF87171) } else { tokens.text_tertiary() });
            cx += cw + 6.0;
        }
        if let Some(rm) = rm_entry {
            draft.entries.remove(rm);
            draft.selected_entry = draft.selected_entry.min(draft.entries.len().saturating_sub(1));
            draft.load_selected_fields();
        }
        ry += 36.0;
    }

    // Per-entry geometry controls for the active app
    if draft.selected_entry < draft.entries.len() {
        let half_w = (right_w - 10.0) * 0.5;
        let sl = ctx.text.layout("Size (% — blank = Auto)", &lbl_style);
        ctx.painter(detail_layer, body_rect).text(vec2(right_x, ry), &sl, tokens.text_secondary());
        ry += 18.0;
        draw_text_input_box(
            ctx, detail_layer, body_rect, rect(right_x, ry, half_w, 28.0),
            "wm_ly_ew", "W %", &draft.width_text,
            ui_state.focus == SettingsFocus::WmLayoutEntryW, blink, interactive, tokens,
            || ui_state.focus = SettingsFocus::WmLayoutEntryW,
        );
        draw_text_input_box(
            ctx, detail_layer, body_rect, rect(right_x + half_w + 10.0, ry, half_w, 28.0),
            "wm_ly_eh", "H %", &draft.height_text,
            ui_state.focus == SettingsFocus::WmLayoutEntryH, blink, interactive, tokens,
            || ui_state.focus = SettingsFocus::WmLayoutEntryH,
        );
        ry += 36.0;

        let ol = ctx.text.layout("Offset (pt)", &lbl_style);
        ctx.painter(detail_layer, body_rect).text(vec2(right_x, ry), &ol, tokens.text_secondary());
        ry += 18.0;
        draw_text_input_box(
            ctx, detail_layer, body_rect, rect(right_x, ry, half_w, 28.0),
            "wm_ly_eox", "X 0", &draft.offset_x_text,
            ui_state.focus == SettingsFocus::WmLayoutEntryOx, blink, interactive, tokens,
            || ui_state.focus = SettingsFocus::WmLayoutEntryOx,
        );
        draw_text_input_box(
            ctx, detail_layer, body_rect, rect(right_x + half_w + 10.0, ry, half_w, 28.0),
            "wm_ly_eoy", "Y 0", &draft.offset_y_text,
            ui_state.focus == SettingsFocus::WmLayoutEntryOy, blink, interactive, tokens,
            || ui_state.focus = SettingsFocus::WmLayoutEntryOy,
        );
        ry += 36.0;

        let pl = ctx.text.layout("Position", &lbl_style);
        ctx.painter(detail_layer, body_rect).text(vec2(right_x, ry), &pl, tokens.text_secondary());
        ry += 20.0;
        let mut anc = draft.entries[draft.selected_entry].anchor;
        if draw_anchor_grid(ctx, detail_layer, body_rect, right_x, ry, right_w, "wm_ly_anc", &mut anc, interactive, tokens) {
            draft.entries[draft.selected_entry].anchor = anc;
        }
        ry += 34.0 * 3.0 + 16.0 + 14.0;
    } else {
        let hint_l = ctx.text.layout("Add an application to get started", &TextStyle::new(12.5).weight(Weight::Medium));
        ctx.painter(detail_layer, body_rect).text(vec2(right_x, ry + 8.0), &hint_l, tokens.text_tertiary());
        ry += 44.0;
    }

    let btn_y = ry.max(mon_r.max.y + 44.0);
    let save_r = rect(content_x + content_w - 92.0, btn_y, 92.0, 32.0);
    let cancel_r = rect(save_r.min.x - 90.0, btn_y, 80.0, 32.0);
    if draw_pill_button(ctx, detail_layer, body_rect, cancel_r, "wm_ly_cancel", "Cancel", false, true, interactive, tokens) {
        ui_state.wm_subview = WmSubView::Main;
        ui_state.focus = SettingsFocus::None;
        return SettingsAction::None;
    }
    let can_save = !draft.name.trim().is_empty() && !draft.entries.is_empty();
    let save_lbl = if draft.editing_id.is_some() { "Save" } else { "Create" };
    if draw_pill_button(ctx, detail_layer, body_rect, save_r, "wm_ly_save", save_lbl, false, can_save, interactive, tokens) {
        draft.sync_selected_fields();
        let id = draft.editing_id.clone().unwrap_or_else(|| {
            format!(
                "layout_{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            )
        });
        let layout = WindowLayout {
            id: id.clone(),
            name: draft.name.trim().to_string(),
            use_preferred_gaps: draft.use_preferred_gaps,
            entries: draft.entries.clone(),
        };
        if let Some(slot) = settings.wm_layouts.iter_mut().find(|l| l.id == id) {
            *slot = layout;
        } else {
            settings.wm_layouts.push(layout);
        }
        ui_state.wm_subview = WmSubView::Main;
        ui_state.focus = SettingsFocus::None;
        return SettingsAction::simple_changed();
    }

    *y = btn_y + 52.0;
    SettingsAction::None
}
