//! Persisted user preferences (`settings.json`).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CornerStyle {
    #[default]
    Squircle,
    Rounded,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuicklinkEntry {
    pub name: String,
    pub target: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnippetEntry {
    pub name: String,
    pub content: String,
    #[serde(default)]
    pub keyword: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AtlasSettings {
    pub dark: bool,
    pub corner_style: CornerStyle,
    pub compact_mode: bool,
    pub dismiss_on_blur: bool,
    pub animations_enabled: bool,
    pub glass_tint: f32,
    pub show_hidden_files: bool,
    pub show_info_panel: bool,
    pub excluded_paths: Vec<String>,
    pub quicklinks: Vec<QuicklinkEntry>,
    pub snippets: Vec<SnippetEntry>,
    /// Optional retention window in days for unpinned clipboard items (`None` = unlimited).
    pub clipboard_retention_days: Option<u32>,
    /// Automatically extract searchable text from copied images via native Windows OCR.
    pub clipboard_ocr_enabled: bool,
    /// Default emoji skin tone index: 0=Default, 1=Light, 2=Medium-Light, 3=Medium, 4=Medium-Dark, 5=Dark.
    pub emoji_skin_tone: u8,
}

impl Default for AtlasSettings {
    fn default() -> Self {
        Self {
            dark: true,
            corner_style: CornerStyle::Squircle,
            compact_mode: false,
            dismiss_on_blur: true,
            animations_enabled: true,
            glass_tint: 0.35,
            show_hidden_files: false,
            show_info_panel: true,
            excluded_paths: Vec::new(),
            quicklinks: Vec::new(),
            snippets: Vec::new(),
            clipboard_retention_days: None,
            clipboard_ocr_enabled: true,
            emoji_skin_tone: 0,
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

    fn file_path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }
}
