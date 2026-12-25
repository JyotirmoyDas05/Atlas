//! File Search filters, metadata loading, text preview extraction, and timestamp formatting.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rust_glass::Icon;

use crate::platform::preview_media::{MediaKind, classify_media};
use crate::services::syntax::{HighlightedLine, highlight_code};

/// Exact Tinycast File Search type filters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileSearchFilter {
    #[default]
    All,
    Folders,
    Documents,
    Images,
    Audio,
    Videos,
    Archives,
}

impl FileSearchFilter {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Folders,
        Self::Documents,
        Self::Images,
        Self::Audio,
        Self::Videos,
        Self::Archives,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::All => "All Types",
            Self::Folders => "Folders",
            Self::Documents => "Documents",
            Self::Images => "Images",
            Self::Audio => "Audio",
            Self::Videos => "Videos",
            Self::Archives => "Archives",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::All => Icon::Sliders,
            Self::Folders => Icon::Folder,
            Self::Documents => Icon::Layers,
            Self::Images => Icon::Photo,
            Self::Audio => Icon::Music,
            Self::Videos => Icon::Play,
            Self::Archives => Icon::Download,
        }
    }

    #[allow(dead_code)]
    pub fn empty_message(self) -> &'static str {
        match self {
            Self::All => "No files found",
            Self::Folders => "No folders found",
            Self::Documents => "No documents found",
            Self::Images => "No images found",
            Self::Audio => "No audio found",
            Self::Videos => "No videos found",
            Self::Archives => "No archives found",
        }
    }

    pub fn matches(self, path: &str, is_dir: bool) -> bool {
        match self {
            Self::All => true,
            Self::Folders => is_dir,
            _ if is_dir => false,
            _ => {
                let ext = Path::new(path)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                match self {
                    Self::Documents => matches!(
                        ext.as_str(),
                        "pdf" | "doc" | "docx" | "rtf" | "odt" | "txt" | "md" | "markdown"
                            | "csv" | "xls" | "xlsx" | "ppt" | "pptx" | "json" | "toml" | "yaml"
                            | "yml" | "xml" | "html" | "htm" | "css" | "js" | "ts" | "tsx"
                            | "jsx" | "rs" | "py" | "swift" | "c" | "cpp" | "h" | "hpp" | "go"
                            | "java" | "cs" | "sh" | "ps1" | "bat" | "sql" | "ini" | "cfg"
                            | "log" | "env"
                    ),
                    Self::Images => matches!(
                        ext.as_str(),
                        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg"
                            | "tiff" | "tif" | "heic" | "heif" | "avif" | "psd"
                    ),
                    Self::Audio => matches!(
                        ext.as_str(),
                        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "opus" | "wma" | "aiff"
                    ),
                    Self::Videos => matches!(
                        ext.as_str(),
                        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" | "flv"
                    ),
                    Self::Archives => matches!(
                        ext.as_str(),
                        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst"
                            | "cab" | "iso"
                    ),
                    Self::All | Self::Folders => true,
                }
            }
        }
    }
}

/// Cached preview & metadata for the currently selected file/folder in File Search.
#[derive(Clone, Debug)]
pub struct FilePreviewData {
    pub path: String,
    pub name: String,
    pub parent_display: String,
    pub is_dir: bool,
    pub type_name: String,
    pub size_display: Option<String>,
    pub created_display: Option<String>,
    pub modified_display: Option<String>,
    pub highlighted_lines: Option<Vec<HighlightedLine>>,
    pub media_kind: Option<MediaKind>,
}

impl FilePreviewData {
    pub fn load(path: &str, name: &str, is_dir: bool) -> Self {
        let p = Path::new(path);
        let parent_raw = p
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default();
        let parent_display = shorten_home(&parent_raw);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        let meta = fs::metadata(p).ok();
        let size_display = if is_dir {
            None
        } else {
            meta.as_ref().map(|m| format_byte_count(m.len()))
        };
        let created_display = meta
            .as_ref()
            .and_then(|m| m.created().ok())
            .map(format_timestamp);
        let modified_display = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(format_timestamp);

        let type_name = if is_dir {
            "Folder".to_string()
        } else {
            describe_extension(&ext)
        };

        let media_kind = classify_media(path, is_dir);
        let highlighted_lines = if !is_dir && media_kind.is_none() {
            read_text_snippet(p, is_text_previewable(&ext, name))
                .map(|src| highlight_code(&src, &ext, 58, 13))
        } else {
            None
        };

        Self {
            path: path.to_string(),
            name: name.to_string(),
            parent_display,
            is_dir,
            type_name,
            size_display,
            created_display,
            modified_display,
            highlighted_lines,
            media_kind,
        }
    }
}

/// Returns `(parent_name, name)` for Tinycast's `parent/folder` left-list styling.
pub fn split_parent_folder(path: &str) -> Option<String> {
    Path::new(path)
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn shorten_home(path: &str) -> String {
    if let Ok(home) = std::env::var("USERPROFILE")
        && let Some(rest) = path.strip_prefix(&home)
    {
        return format!("~{}", rest.replace('\\', "/"));
    }
    path.replace('\\', "/")
}

fn is_text_previewable(ext: &str, name: &str) -> bool {
    if matches!(
        ext,
        "txt" | "md" | "mdx" | "markdown" | "json" | "jsonc" | "toml" | "yaml" | "yml" | "xml"
            | "svg" | "html" | "htm" | "css" | "scss" | "less" | "js" | "mjs" | "cjs" | "ts"
            | "tsx" | "jsx" | "vue" | "svelte" | "astro" | "rs" | "py" | "swift" | "c" | "cc"
            | "cpp" | "h" | "hpp" | "go" | "java" | "kt" | "cs" | "rb" | "php" | "lua" | "zig"
            | "dart" | "sh" | "bash" | "zsh" | "ps1" | "bat" | "cmd" | "sql" | "graphql"
            | "proto" | "prisma" | "ini" | "cfg" | "conf" | "log" | "csv" | "env" | "gitignore"
            | "wgsl" | "glsl" | "lock" | "cmake" | "gradle"
    ) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "readme" | "license" | "dockerfile" | "makefile" | "cargo.toml" | ".gitignore" | ".env"
    )
}

fn read_text_snippet(path: &Path, known_text: bool) -> Option<String> {
    if !known_text {
        // Auto-detect unknown small text files (< 256 KB) without reading huge binaries
        let len = fs::metadata(path).ok()?.len();
        if len == 0 || len > 256 * 1024 {
            return None;
        }
    }
    let mut file = File::open(path).ok()?;
    let mut buf = [0u8; 3072];
    let n = file.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    let slice = &buf[..n];
    // Reject binary files containing NUL or excessive non-text control bytes
    if slice.contains(&0) {
        return None;
    }
    let ctrl_count = slice
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t'))
        .count();
    if ctrl_count > n / 16 {
        return None;
    }
    let raw = String::from_utf8_lossy(slice).into_owned();
    if raw.trim().is_empty() { None } else { Some(raw) }
}

pub fn format_byte_count(bytes: u64) -> String {
    const KB: f64 = 1000.0;
    const MB: f64 = 1_000_000.0;
    const GB: f64 = 1_000_000_000.0;
    let b = bytes as f64;
    if bytes < 1000 {
        format!("{bytes} bytes")
    } else if b < MB {
        let v = b / KB;
        if v >= 10.0 { format!("{v:.0} KB") } else { format!("{v:.1} KB") }
    } else if b < GB {
        let v = b / MB;
        if v >= 10.0 { format!("{v:.0} MB") } else { format!("{v:.1} MB") }
    } else {
        format!("{:.2} GB", b / GB)
    }
}

fn describe_extension(ext: &str) -> String {
    match ext {
        "" => "File".into(),
        "json" => "JSON".into(),
        "md" | "markdown" => "Markdown Document".into(),
        "txt" => "Plain Text Document".into(),
        "rs" => "Rust Source Code".into(),
        "swift" => "Swift Source Code".into(),
        "ts" | "tsx" => "TypeScript Source".into(),
        "js" | "jsx" | "mjs" => "JavaScript Source".into(),
        "py" => "Python Script".into(),
        "c" | "h" => "C Source Code".into(),
        "cpp" | "cc" | "hpp" => "C++ Source Code".into(),
        "go" => "Go Source Code".into(),
        "html" | "htm" => "HTML Document".into(),
        "css" | "scss" => "CSS Stylesheet".into(),
        "toml" => "TOML Configuration".into(),
        "yaml" | "yml" => "YAML Document".into(),
        "xml" => "XML Document".into(),
        "pdf" => "PDF Document".into(),
        "doc" | "docx" => "Word Document".into(),
        "xls" | "xlsx" => "Excel Spreadsheet".into(),
        "ppt" | "pptx" => "PowerPoint Presentation".into(),
        "csv" => "CSV Spreadsheet".into(),
        "png" => "PNG Image".into(),
        "jpg" | "jpeg" => "JPEG Image".into(),
        "webp" => "WebP Image".into(),
        "gif" => "GIF Image".into(),
        "svg" => "SVG Image".into(),
        "mp4" | "mkv" | "mov" | "webm" => "Video".into(),
        "mp3" | "wav" | "flac" | "m4a" | "ogg" => "Audio".into(),
        "zip" | "rar" | "7z" | "tar" | "gz" => "Archive".into(),
        "exe" => "Application".into(),
        "lnk" => "Shortcut".into(),
        "ps1" => "PowerShell Script".into(),
        "bat" | "cmd" => "Batch Script".into(),
        "wgsl" | "glsl" => "Shader Source".into(),
        other => format!("{} File", other.to_ascii_uppercase()),
    }
}

/// Formats a `SystemTime` in Tinycast style: `"Today at 1:47 AM"` or `"24 Sep, 2026 at 1:10 PM"`.
fn format_timestamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(secs);

    let offset = local_utc_offset_secs();
    let local = secs + offset;
    let now_local = now_secs + offset;

    let days = local.div_euclid(86_400);
    let now_days = now_local.div_euclid(86_400);
    let sod = local.rem_euclid(86_400);
    let hour24 = (sod / 3600) as u32;
    let minute = ((sod % 3600) / 60) as u32;
    let ampm = if hour24 < 12 { "AM" } else { "PM" };
    let hour12 = match hour24 % 12 {
        0 => 12,
        h => h,
    };

    if days == now_days {
        format!("Today at {hour12}:{minute:02} {ampm}")
    } else if days == now_days - 1 {
        format!("Yesterday at {hour12}:{minute:02} {ampm}")
    } else {
        let (y, m, d) = civil_from_days(days);
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let mon = MONTHS[(m.saturating_sub(1) as usize).min(11)];
        format!("{d} {mon}, {y} at {hour12}:{minute:02} {ampm}")
    }
}

/// Howard Hinnant's civil-from-days algorithm (zero external chrono dependency).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

#[cfg(windows)]
fn local_utc_offset_secs() -> i64 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut tzi = TIME_ZONE_INFORMATION::default();
    let mode = unsafe { GetTimeZoneInformation(&mut tzi) };
    // Bias is in minutes: UTC = local + bias => local = UTC - bias
    let mut bias = tzi.Bias;
    if mode == 2 {
        bias += tzi.DaylightBias;
    } else if mode == 1 {
        bias += tzi.StandardBias;
    }
    -(bias as i64) * 60
}

#[cfg(not(windows))]
fn local_utc_offset_secs() -> i64 {
    0
}
