//! Persisted user preferences (`settings.json`) and portable Atlas Backup bundles (`.atlas.json`).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::services::window_mgmt::{
    CustomWindowCommand, WindowCycling, WindowGap, WindowLayout, WindowMgmtConfig,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CornerStyle {
    #[default]
    Squircle,
    Rounded,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeStyle {
    #[default]
    Glass,
    Opaque,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchSensitivity {
    Low,
    #[default]
    Medium,
    High,
}

impl SearchSensitivity {
    pub const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    pub fn min_fuzzy_score(self) -> i32 {
        match self {
            Self::Low => 1,
            Self::Medium => 40,
            Self::High => 110,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardDefaultAction {
    #[default]
    Paste,
    Copy,
    PastePlainText,
}

impl ClipboardDefaultAction {
    pub const ALL: [Self; 2] = [Self::Paste, Self::Copy];

    pub fn label(self) -> &'static str {
        match self {
            Self::Paste => "Paste to Active App",
            Self::Copy => "Copy to Clipboard",
            Self::PastePlainText => "Paste as Plain Text",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmojiPrimaryAction {
    #[default]
    PasteToActiveApp,
    CopyToClipboard,
}

impl EmojiPrimaryAction {
    pub const ALL: [Self; 2] = [Self::PasteToActiveApp, Self::CopyToClipboard];

    pub fn label(self) -> &'static str {
        match self {
            Self::PasteToActiveApp => "Paste to Active App",
            Self::CopyToClipboard => "Copy to Clipboard",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppHotkeyAction {
    #[default]
    ToggleVisibility,
    OpenOrFocus,
}

impl AppHotkeyAction {
    pub const ALL: [Self; 2] = [Self::ToggleVisibility, Self::OpenOrFocus];

    pub fn label(self) -> &'static str {
        match self {
            Self::ToggleVisibility => "Toggle Visibility",
            Self::OpenOrFocus => "Open / Focus",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuicklinkEntry {
    pub name: String,
    pub target: String,
    #[serde(default)]
    pub alias: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnippetEntry {
    pub name: String,
    pub content: String,
    #[serde(default)]
    pub keyword: String,
}

fn default_true() -> bool {
    true
}

fn default_hotkey() -> String {
    "Alt+Space".into()
}

fn default_emoji_cols() -> u8 {
    8
}

fn default_calc_rem_base() -> f32 {
    16.0
}

fn default_seq_timeout() -> Option<u64> {
    Some(60)
}

fn default_clipboard_retention() -> Option<u32> {
    Some(30)
}

fn default_wm_almost_max_pct() -> u8 {
    90
}

fn default_wm_step_pct() -> u8 {
    10
}

fn default_clipboard_excluded() -> Vec<String> {
    vec![
        "1Password".into(),
        "Bitwarden".into(),
        "KeePassXC".into(),
    ]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AtlasSettings {
    // Appearance & Window
    pub dark: bool,
    pub theme_style: ThemeStyle,
    pub corner_style: CornerStyle,
    pub compact_mode: bool,
    pub dismiss_on_blur: bool,
    pub animations_enabled: bool,
    pub glass_tint: f32,

    // General & Shortcuts
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    pub launch_at_login: bool,
    /// Seconds after hiding before Atlas resets to Root Search (`Some(0)` = Immediately, `None` = Never).
    pub pop_to_root_secs: Option<u64>,
    /// `false` = Navigate back or close window; `true` = Close window and pop to root.
    pub escape_closes_window: bool,

    // Root Search & Ranking
    #[serde(default = "default_true")]
    pub show_suggestions: bool,
    #[serde(default = "default_true")]
    pub include_files_in_root: bool,
    pub search_sensitivity: SearchSensitivity,

    // Master Feature Toggles
    #[serde(default = "default_true")]
    pub enabled_apps: bool,
    #[serde(default = "default_true")]
    pub enabled_calculator: bool,
    #[serde(default = "default_true")]
    pub enabled_commands: bool,
    #[serde(default = "default_true")]
    pub enabled_quicklinks: bool,
    #[serde(default = "default_true")]
    pub enabled_clipboard: bool,
    #[serde(default = "default_true")]
    pub enabled_file_search: bool,
    #[serde(default = "default_true")]
    pub enabled_emoji: bool,
    #[serde(default = "default_true")]
    pub enabled_snippets: bool,
    #[serde(default = "default_true")]
    pub enabled_window_mgmt: bool,

    // Window Management
    pub wm_window_gap: WindowGap,
    pub wm_screen_gap: WindowGap,
    pub wm_cycling: WindowCycling,
    #[serde(default = "default_wm_almost_max_pct")]
    pub wm_almost_maximize_pct: u8,
    #[serde(default = "default_wm_step_pct")]
    pub wm_resize_step_pct: u8,
    #[serde(default = "default_wm_step_pct")]
    pub wm_move_step_pct: u8,
    #[serde(default)]
    pub wm_custom_commands: Vec<CustomWindowCommand>,
    #[serde(default)]
    pub wm_layouts: Vec<WindowLayout>,

    // Applications
    pub app_hotkey_action: AppHotkeyAction,
    pub app_search_scopes: Vec<String>,

    // Calculator
    #[serde(default = "default_true")]
    pub calc_syntax_highlighting: bool,
    #[serde(default = "default_true")]
    pub calc_color_conversion: bool,
    #[serde(default = "default_true")]
    pub calc_weather_enabled: bool,
    #[serde(default = "default_true")]
    pub calc_stocks_enabled: bool,
    #[serde(default = "default_calc_rem_base")]
    pub calc_rem_base_px: f32,

    // File Search
    pub show_hidden_files: bool,
    pub show_info_panel: bool,
    #[serde(default = "default_true")]
    pub file_use_ignore_files: bool,
    pub file_search_scopes: Vec<String>,
    pub excluded_paths: Vec<String>,

    // Quicklinks & Snippets
    pub quicklinks: Vec<QuicklinkEntry>,
    pub snippets: Vec<SnippetEntry>,

    // Clipboard History
    /// Optional retention window in days for unpinned clipboard items (default 30 days; `None` = unlimited).
    #[serde(default = "default_clipboard_retention")]
    pub clipboard_retention_days: Option<u32>,
    /// Automatically extract searchable text from copied images via native Windows OCR.
    pub clipboard_ocr_enabled: bool,
    pub clipboard_default_action: ClipboardDefaultAction,
    pub clipboard_prefer_plain_text: bool,
    #[serde(default = "default_true")]
    pub clipboard_show_link_previews: bool,
    #[serde(default = "default_true")]
    pub clipboard_update_history_after_action: bool,
    #[serde(default = "default_seq_timeout")]
    pub clipboard_seq_timeout_secs: Option<u64>,
    #[serde(default = "default_true")]
    pub clipboard_seq_add_newline: bool,
    #[serde(default = "default_clipboard_excluded")]
    pub clipboard_excluded_apps: Vec<String>,

    // Emoji & Symbols
    /// Default emoji skin tone index: 0=Default, 1=Light, 2=Medium-Light, 3=Medium, 4=Medium-Dark, 5=Dark.
    pub emoji_skin_tone: u8,
    /// Grid columns in Emoji & Symbols (6..=10, default 8).
    #[serde(default = "default_emoji_cols")]
    pub emoji_columns: u8,
    pub emoji_primary_action: EmojiPrimaryAction,
    #[serde(default = "default_true")]
    pub emoji_smart_search: bool,
    #[serde(default = "default_true")]
    pub emoji_save_smart_keywords: bool,

    // Per-Item Aliases, Global Hotkeys & Search Visibility
    pub aliases: HashMap<String, String>,
    pub hotkeys: HashMap<String, String>,
    pub disabled_items: Vec<String>,
}

impl Default for AtlasSettings {
    fn default() -> Self {
        Self {
            dark: true,
            theme_style: ThemeStyle::Glass,
            corner_style: CornerStyle::Squircle,
            compact_mode: false,
            dismiss_on_blur: true,
            animations_enabled: true,
            glass_tint: 0.35,
            hotkey: default_hotkey(),
            launch_at_login: false,
            pop_to_root_secs: Some(90),
            escape_closes_window: false,
            show_suggestions: true,
            include_files_in_root: true,
            search_sensitivity: SearchSensitivity::Medium,
            enabled_apps: true,
            enabled_calculator: true,
            enabled_commands: true,
            enabled_quicklinks: true,
            enabled_clipboard: true,
            enabled_file_search: true,
            enabled_emoji: true,
            enabled_snippets: true,
            enabled_window_mgmt: true,
            wm_window_gap: WindowGap::None,
            wm_screen_gap: WindowGap::None,
            wm_cycling: WindowCycling::None,
            wm_almost_maximize_pct: default_wm_almost_max_pct(),
            wm_resize_step_pct: default_wm_step_pct(),
            wm_move_step_pct: default_wm_step_pct(),
            wm_custom_commands: Vec::new(),
            wm_layouts: Vec::new(),
            app_hotkey_action: AppHotkeyAction::ToggleVisibility,
            app_search_scopes: Vec::new(),
            calc_syntax_highlighting: true,
            calc_color_conversion: true,
            calc_weather_enabled: true,
            calc_stocks_enabled: true,
            calc_rem_base_px: default_calc_rem_base(),
            show_hidden_files: false,
            show_info_panel: true,
            file_use_ignore_files: true,
            file_search_scopes: Vec::new(),
            excluded_paths: Vec::new(),
            quicklinks: Vec::new(),
            snippets: Vec::new(),
            clipboard_retention_days: default_clipboard_retention(),
            clipboard_ocr_enabled: true,
            clipboard_default_action: ClipboardDefaultAction::Paste,
            clipboard_prefer_plain_text: false,
            clipboard_show_link_previews: true,
            clipboard_update_history_after_action: true,
            clipboard_seq_timeout_secs: default_seq_timeout(),
            clipboard_seq_add_newline: true,
            clipboard_excluded_apps: default_clipboard_excluded(),
            emoji_skin_tone: 0,
            emoji_columns: 8,
            emoji_primary_action: EmojiPrimaryAction::PasteToActiveApp,
            emoji_smart_search: true,
            emoji_save_smart_keywords: true,
            aliases: HashMap::new(),
            hotkeys: HashMap::new(),
            disabled_items: Vec::new(),
        }
    }
}

impl AtlasSettings {
    pub fn load(data_dir: &Path) -> Self {
        let path = Self::file_path(data_dir);
        fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) {
        let path = Self::file_path(data_dir);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn file_path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    pub fn is_item_enabled(&self, key: &str) -> bool {
        !self.disabled_items.iter().any(|k| k == key)
    }

    pub fn set_item_enabled(&mut self, key: &str, enabled: bool) {
        if enabled {
            self.disabled_items.retain(|k| k != key);
        } else if !self.disabled_items.iter().any(|k| k == key) {
            self.disabled_items.push(key.to_string());
        }
    }

    pub fn hotkey_for(&self, key: &str) -> &str {
        self.hotkeys.get(key).map(String::as_str).unwrap_or("")
    }

    pub fn set_hotkey(&mut self, key: &str, spec: &str) {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            self.hotkeys.remove(key);
        } else {
            self.hotkeys.insert(key.to_string(), trimmed.to_string());
        }
    }

    /// Returns a human-readable conflict owner if `spec` is reserved by the OS or already bound,
    /// resolving internal `app:` / `cmd:` keys into friendly names.
    pub fn find_hotkey_conflict_resolved(
        &self,
        spec: &str,
        ignore_key: Option<&str>,
        resolve_label: impl Fn(&str) -> Option<String>,
    ) -> Option<String> {
        let norm = spec.trim().to_ascii_lowercase();
        if matches!(
            norm.as_str(),
            "ctrl+c" | "ctrl+v" | "ctrl+x" | "ctrl+z" | "ctrl+a" | "alt+f4" | "alt+tab" | "ctrl+alt+delete"
        ) {
            return Some("System".into());
        }
        if ignore_key != Some("__launcher__") && self.hotkey.eq_ignore_ascii_case(spec.trim()) {
            return Some("Show Atlas".into());
        }
        for (k, v) in &self.hotkeys {
            if Some(k.as_str()) != ignore_key && v.eq_ignore_ascii_case(spec.trim()) {
                if let Some(label) = resolve_label(k) {
                    return Some(label);
                }
                let raw = k
                    .strip_prefix("cmd:")
                    .or_else(|| k.strip_prefix("app:"))
                    .unwrap_or(k);
                let short = raw
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(raw)
                    .trim_end_matches(".desktop")
                    .trim_end_matches(".exe");
                return Some(short.to_string());
            }
        }
        None
    }

    pub fn wm_config(&self) -> WindowMgmtConfig {
        WindowMgmtConfig {
            window_gap: self.wm_window_gap,
            screen_gap: self.wm_screen_gap,
            cycling: self.wm_cycling,
            almost_maximize_pct: self.wm_almost_maximize_pct,
            resize_step_pct: self.wm_resize_step_pct,
            move_step_pct: self.wm_move_step_pct,
        }
    }

    pub fn alias_for(&self, key: &str) -> &str {
        self.aliases.get(key).map(String::as_str).unwrap_or("")
    }

    pub fn set_alias(&mut self, key: &str, alias: &str) {
        let trimmed = alias.trim();
        if trimmed.is_empty() {
            self.aliases.remove(key);
        } else {
            self.aliases.insert(key.to_string(), trimmed.to_string());
        }
    }
}

/// Portable `.atlas.json` backup archive supporting selective export/import.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AtlasBackupBundle {
    pub version: u32,
    pub settings: Option<AtlasSettings>,
    pub quicklinks: Option<Vec<QuicklinkEntry>>,
    pub snippets: Option<Vec<SnippetEntry>>,
    pub clipboard_json: Option<String>,
    pub emoji_json: Option<String>,
    pub frecency_json: Option<String>,
    #[serde(default)]
    pub calculator_history_json: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct BackupSelection {
    pub settings: bool,
    pub clipboard: bool,
    pub snippets: bool,
    pub quicklinks: bool,
    pub emoji: bool,
    pub frecency: bool,
}

impl Default for BackupSelection {
    fn default() -> Self {
        Self {
            settings: true,
            clipboard: true,
            snippets: true,
            quicklinks: true,
            emoji: true,
            frecency: true,
        }
    }
}

impl BackupSelection {
    pub fn any(&self) -> bool {
        self.settings
            || self.clipboard
            || self.snippets
            || self.quicklinks
            || self.emoji
            || self.frecency
    }

    pub fn all(&self) -> bool {
        self.settings
            && self.clipboard
            && self.snippets
            && self.quicklinks
            && self.emoji
            && self.frecency
    }

    pub fn set_all(&mut self, val: bool) {
        self.settings = val;
        self.clipboard = val;
        self.snippets = val;
        self.quicklinks = val;
        self.emoji = val;
        self.frecency = val;
    }
}

pub fn export_backup_to_file(
    dest: &Path,
    data_dir: &Path,
    settings: &AtlasSettings,
    sel: BackupSelection,
) -> Result<usize, String> {
    let mut sections = 0usize;
    let mut bundle = AtlasBackupBundle {
        version: 1,
        ..Default::default()
    };
    if sel.settings {
        bundle.settings = Some(settings.clone());
        sections += 1;
        if let Ok(raw) = fs::read_to_string(data_dir.join("calculator_history.json")) {
            bundle.calculator_history_json = Some(raw);
            sections += 1;
        }
    }
    if sel.quicklinks {
        bundle.quicklinks = Some(settings.quicklinks.clone());
        sections += 1;
    }
    if sel.snippets {
        bundle.snippets = Some(settings.snippets.clone());
        sections += 1;
    }
    if sel.clipboard
        && let Ok(raw) = fs::read_to_string(data_dir.join("clipboard").join("history.json"))
    {
        bundle.clipboard_json = Some(raw);
        sections += 1;
    }
    if sel.emoji
        && let Ok(raw) = fs::read_to_string(data_dir.join("emoji_state.json"))
    {
        bundle.emoji_json = Some(raw);
        sections += 1;
    }
    if sel.frecency
        && let Ok(raw) = fs::read_to_string(data_dir.join("frecency.json"))
    {
        bundle.frecency_json = Some(raw);
        sections += 1;
    }
    let json = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
    fs::write(dest, json).map_err(|e| e.to_string())?;
    Ok(sections)
}

pub fn import_backup_from_file(
    src: &Path,
    data_dir: &Path,
    settings: &mut AtlasSettings,
) -> Result<usize, String> {
    let raw = fs::read_to_string(src).map_err(|e| e.to_string())?;
    let bundle: AtlasBackupBundle = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let mut imported = 0usize;
    if let Some(s) = bundle.settings {
        *settings = s;
        imported += 1;
    }
    if let Some(ql) = bundle.quicklinks {
        settings.quicklinks = ql;
        imported += 1;
    }
    if let Some(sn) = bundle.snippets {
        settings.snippets = sn;
        imported += 1;
    }
    settings.save(data_dir);
    if let Some(clip) = bundle.clipboard_json {
        let dir = data_dir.join("clipboard");
        let _ = fs::create_dir_all(&dir);
        if fs::write(dir.join("history.json"), clip).is_ok() {
            imported += 1;
        }
    }
    if let Some(emj) = bundle.emoji_json
        && fs::write(data_dir.join("emoji_state.json"), emj).is_ok()
    {
        imported += 1;
    }
    if let Some(fr) = bundle.frecency_json
        && fs::write(data_dir.join("frecency.json"), fr).is_ok()
    {
        imported += 1;
    }
    if let Some(calc_h) = bundle.calculator_history_json
        && fs::write(data_dir.join("calculator_history.json"), calc_h).is_ok()
    {
        imported += 1;
    }
    Ok(imported)
}
