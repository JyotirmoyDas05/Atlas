//! XDG `.desktop` application discovery and asynchronous system icon theme loader
//! (`resvg` for SVGs, `image` for PNG/WebP/ICO/JPEG/BMP -> straight-alpha RGBA8).
//! Mirrors the exact public API of `shell_icons.rs`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use image::imageops::FilterType;
use crate::sync::MutexExt;

#[derive(Clone)]
pub struct IconPixels {
    pub width: u32,
    pub height: u32,
    /// Straight (non-premultiplied) RGBA8 pixels ready for `rust_glass::Context::add_image`.
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
pub struct ShellAppRecord {
    pub name: String,
    pub launch_target: String,
    pub file_path: Option<String>,
    pub category: String,
}

static APP_ICON_NAMES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
static ICON_SEARCH_DIRS: OnceLock<IconSearchDirs> = OnceLock::new();

fn app_icon_map() -> &'static Mutex<HashMap<String, String>> {
    APP_ICON_NAMES.get_or_init(|| Mutex::new(HashMap::new()))
}

struct IconSearchDirs {
    app_dirs: Vec<PathBuf>,
    file_dirs: Vec<PathBuf>,
    pixmap_dirs: Vec<PathBuf>,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn xdg_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".local/share")))
}

fn xdg_data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(val) = std::env::var_os("XDG_DATA_DIRS") {
        for p in std::env::split_paths(&val) {
            if !p.as_os_str().is_empty() && !dirs.contains(&p) {
                dirs.push(p);
            }
        }
    }
    if dirs.is_empty() {
        dirs.push(PathBuf::from("/usr/local/share"));
        dirs.push(PathBuf::from("/usr/share"));
    }
    dirs
}

fn desktop_entry_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |p: PathBuf| {
        if p.is_dir() && !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    if let Some(dh) = xdg_data_home() {
        push(dh.join("applications"));
    }
    for d in xdg_data_dirs() {
        push(d.join("applications"));
    }
    if let Some(home) = home_dir() {
        push(home.join(".local/share/flatpak/exports/share/applications"));
    }
    push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    push(PathBuf::from("/usr/local/share/applications"));
    push(PathBuf::from("/usr/share/applications"));
    dirs
}

fn collect_desktop_files(dir: &Path, base: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() && depth < 2 {
            collect_desktop_files(&path, base, depth + 1, out);
        } else if (ft.is_file() || ft.is_symlink())
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("desktop"))
        {
            let id = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('/', "-");
            out.push((id, path));
        }
    }
}

struct ParsedDesktop {
    name: String,
    exec: String,
    icon: Option<String>,
    categories: Vec<String>,
    app_type: String,
    no_display: bool,
    hidden: bool,
}

fn parse_desktop_file(path: &Path) -> Option<ParsedDesktop> {
    let text = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut name: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut icon: Option<String> = None;
    let mut categories: Vec<String> = Vec::new();
    let mut app_type = String::from("Application");
    let mut no_display = false;
    let mut hidden = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_entry {
                break;
            }
            in_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match key {
            "Name" => name = Some(val.to_string()),
            "Exec" => exec = Some(val.to_string()),
            "Icon" => {
                if !val.is_empty() {
                    icon = Some(val.to_string());
                }
            }
            "Categories" => {
                categories = val
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "Type" => app_type = val.to_string(),
            "NoDisplay" => no_display = val.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = val.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    Some(ParsedDesktop {
        name: name?,
        exec: exec?,
        icon,
        categories,
        app_type,
        no_display,
        hidden,
    })
}

fn parse_exec_binary(exec: &str) -> Option<String> {
    let mut chars = exec.trim().chars().peekable();
    let mut bin = String::new();
    let mut quote: Option<char> = None;
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    break;
                }
                if ch == '\\'
                    && q == '"'
                    && let Some(next) = chars.next()
                {
                    bin.push(next);
                } else {
                    bin.push(ch);
                }
            }
            None => match ch {
                '"' | '\'' if bin.is_empty() => quote = Some(ch),
                c if c.is_ascii_whitespace() => {
                    if !bin.is_empty() {
                        break;
                    }
                }
                _ => bin.push(ch),
            },
        }
    }
    if bin.is_empty() {
        return None;
    }
    if bin.contains('/') {
        return Some(bin);
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(&bin);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    Some(bin)
}

fn categorize_app(name: &str, categories: &[String], exe_hint: &str) -> String {
    let has_cat = |want: &[&str]| {
        categories
            .iter()
            .any(|c| want.iter().any(|w| c.eq_ignore_ascii_case(w)))
    };

    if has_cat(&["WebBrowser"]) {
        return "Browser".into();
    }
    if has_cat(&[
        "Development",
        "IDE",
        "Building",
        "Debugger",
        "RevisionControl",
        "TerminalEmulator",
        "TextEditor",
    ]) {
        return "Developer".into();
    }
    if has_cat(&[
        "Graphics",
        "2DGraphics",
        "3DGraphics",
        "VectorGraphics",
        "RasterGraphics",
        "Photography",
        "Design",
    ]) {
        return "Design".into();
    }
    if has_cat(&[
        "Settings",
        "System",
        "Monitor",
        "HardwareSettings",
        "PackageManager",
        "DesktopSettings",
    ]) {
        return "System".into();
    }

    let n = name.to_ascii_lowercase();
    let p = exe_hint.to_ascii_lowercase();
    if n.contains("code")
        || n.contains("codium")
        || n.contains("zed")
        || n.contains("studio")
        || n.contains("terminal")
        || n.contains("foot")
        || n.contains("kitty")
        || n.contains("alacritty")
        || n.contains("ghostty")
        || n.contains("wezterm")
        || n.contains("git")
        || n.contains("docker")
        || n.contains("cursor")
        || n.contains("antigravity")
        || n.contains("t3 code")
        || n.contains("postman")
        || p.contains("/code")
    {
        return "Developer".into();
    }
    if n.contains("chrome")
        || n.contains("chromium")
        || n.contains("brave")
        || n.contains("edge")
        || n.contains("firefox")
        || n.contains("zen")
        || n.contains("opera")
    {
        return "Browser".into();
    }
    if n.contains("gimp")
        || n.contains("inkscape")
        || n.contains("figma")
        || n.contains("blender")
        || n.contains("krita")
    {
        return "Design".into();
    }
    if n.contains("settings") || n.contains("system monitor") || n.contains("btop") {
        return "System".into();
    }
    "Application".into()
}

/// Scans XDG `.desktop` directories (user local, system, Flatpak exports) and caches `Icon=` lookups.
pub fn scan_shell_apps_fast() -> Vec<ShellAppRecord> {
    let mut apps = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut seen_names = HashSet::new();
    let mut icon_updates = Vec::new();

    for dir in desktop_entry_dirs() {
        let mut files = Vec::new();
        collect_desktop_files(&dir, &dir, 0, &mut files);
        files.sort_by(|a, b| a.0.cmp(&b.0));

        for (desktop_id, path) in files {
            let id_low = desktop_id.to_ascii_lowercase();
            if !seen_ids.insert(id_low) {
                continue;
            }
            let Some(parsed) = parse_desktop_file(&path) else {
                continue;
            };
            if parsed.app_type != "Application" || parsed.no_display || parsed.hidden {
                continue;
            }
            let name_trim = parsed.name.trim();
            let name_low = name_trim.to_ascii_lowercase();
            if name_trim.is_empty()
                || name_low.contains("url handler")
                || !seen_names.insert(name_low)
            {
                continue;
            }
            let launch_target = path.to_string_lossy().into_owned();
            let file_path = parse_exec_binary(&parsed.exec);
            let category = categorize_app(
                name_trim,
                &parsed.categories,
                file_path.as_deref().unwrap_or(&parsed.exec),
            );
            if let Some(icon) = parsed.icon {
                icon_updates.push((launch_target.clone(), icon));
            }
            apps.push(ShellAppRecord {
                name: name_trim.to_string(),
                launch_target,
                file_path,
                category,
            });
        }
    }

    if let Ok(mut map) = app_icon_map().lock() {
        for (k, v) in icon_updates {
            map.insert(k, v);
        }
    }

    apps
}

fn detect_preferred_icon_theme() -> Option<String> {
    if let Ok(env) = std::env::var("ICON_THEME") {
        let t = env.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    if let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout)
            .trim()
            .trim_matches('\'')
            .trim_matches('"')
            .to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    let cfg_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".config")));
    if let Some(cfg) = cfg_home {
        for sub in ["gtk-3.0/settings.ini", "gtk-4.0/settings.ini"] {
            if let Ok(text) = fs::read_to_string(cfg.join(sub)) {
                for line in text.lines() {
                    if let Some((k, v)) = line.split_once('=')
                        && k.trim() == "gtk-icon-theme-name"
                    {
                        let t = v.trim().trim_matches('"').trim_matches('\'');
                        if !t.is_empty() {
                            return Some(t.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

fn icon_base_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |p: PathBuf| {
        if p.is_dir() && !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    if let Some(dh) = xdg_data_home() {
        push(dh.join("icons"));
    }
    if let Some(home) = home_dir() {
        push(home.join(".icons"));
        push(home.join(".local/share/flatpak/exports/share/icons"));
    }
    for d in xdg_data_dirs() {
        push(d.join("icons"));
    }
    push(PathBuf::from("/var/lib/flatpak/exports/share/icons"));
    push(PathBuf::from("/usr/local/share/icons"));
    push(PathBuf::from("/usr/share/icons"));
    dirs
}

fn parse_theme_inherits(theme_name: &str, base_dirs: &[PathBuf]) -> Vec<String> {
    for base in base_dirs {
        let index = base.join(theme_name).join("index.theme");
        let Ok(text) = fs::read_to_string(index) else {
            continue;
        };
        let mut in_main = false;
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with('[') && t.ends_with(']') {
                in_main = t == "[Icon Theme]";
                continue;
            }
            if in_main
                && let Some((k, v)) = t.split_once('=')
                && k.trim() == "Inherits"
            {
                return v
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
        }
    }
    Vec::new()
}

fn build_icon_search_dirs() -> IconSearchDirs {
    let base_dirs = icon_base_dirs();
    let mut seeds = Vec::new();
    if let Some(pref) = detect_preferred_icon_theme() {
        seeds.push(pref);
    }
    for fallback in ["Papirus-Dark", "Papirus", "breeze-dark", "breeze", "Adwaita", "hicolor"] {
        if !seeds.iter().any(|s| s == fallback) {
            seeds.push(fallback.to_string());
        }
    }

    // BFS across theme Inherits chains
    let mut themes = Vec::new();
    let mut seen = HashSet::new();
    let mut queue: VecDeque<String> = seeds.into_iter().collect();
    while let Some(theme) = queue.pop_front() {
        if !seen.insert(theme.clone()) {
            continue;
        }
        if base_dirs.iter().any(|b| b.join(&theme).is_dir()) {
            for parent in parse_theme_inherits(&theme, &base_dirs) {
                if !seen.contains(&parent) {
                    queue.push_back(parent);
                }
            }
            themes.push(theme);
        }
    }

    const SIZES: &[&str] = &[
        "64x64", "48x48", "96x96", "128x128", "scalable", "256x256", "32x32", "24x24", "22x22",
        "16x16",
    ];
    const APP_CATS: &[&str] = &["apps", "categories", "devices", "actions", "places", "mimetypes"];
    const FILE_CATS: &[&str] = &["mimetypes", "places", "apps", "devices"];

    let mut app_dirs = Vec::new();
    let mut file_dirs = Vec::new();
    for theme in &themes {
        for base in &base_dirs {
            let tdir = base.join(theme);
            if !tdir.is_dir() {
                continue;
            }
            for cat in APP_CATS {
                for sz in SIZES {
                    let candidate = tdir.join(sz).join(cat);
                    if candidate.is_dir() && !app_dirs.contains(&candidate) {
                        app_dirs.push(candidate);
                    }
                    // Also handle KDE/Breeze style `<cat>/<sz>` (e.g. `apps/48`, `mimetypes/64`)
                    let short_sz = sz.split('x').next().unwrap_or(sz);
                    let alt = tdir.join(cat).join(short_sz);
                    if alt.is_dir() && !app_dirs.contains(&alt) {
                        app_dirs.push(alt);
                    }
                }
            }
            for cat in FILE_CATS {
                for sz in SIZES {
                    let candidate = tdir.join(sz).join(cat);
                    if candidate.is_dir() && !file_dirs.contains(&candidate) {
                        file_dirs.push(candidate);
                    }
                    let short_sz = sz.split('x').next().unwrap_or(sz);
                    let alt = tdir.join(cat).join(short_sz);
                    if alt.is_dir() && !file_dirs.contains(&alt) {
                        file_dirs.push(alt);
                    }
                }
            }
        }
    }

    let mut pixmap_dirs = Vec::new();
    for p in ["/usr/share/pixmaps", "/usr/local/share/pixmaps"] {
        let pb = PathBuf::from(p);
        if pb.is_dir() {
            pixmap_dirs.push(pb);
        }
    }

    IconSearchDirs {
        app_dirs,
        file_dirs,
        pixmap_dirs,
    }
}

fn search_dirs() -> &'static IconSearchDirs {
    ICON_SEARCH_DIRS.get_or_init(build_icon_search_dirs)
}

fn resolve_icon_path(icon_name: &str, is_file_icon: bool) -> Option<PathBuf> {
    let trimmed = icon_name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let as_path = Path::new(trimmed);
    if as_path.is_absolute() {
        if as_path.is_file() {
            return Some(as_path.to_path_buf());
        }
        for ext in ["svg", "png", "webp", "ico"] {
            let p = PathBuf::from(format!("{trimmed}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
        return None;
    }

    let stem = trimmed
        .strip_suffix(".svg")
        .or_else(|| trimmed.strip_suffix(".png"))
        .or_else(|| trimmed.strip_suffix(".xpm"))
        .unwrap_or(trimmed);

    let dirs = search_dirs();
    let ordered = if is_file_icon {
        &dirs.file_dirs
    } else {
        &dirs.app_dirs
    };
    for dir in ordered {
        for ext in ["svg", "png"] {
            let p = dir.join(format!("{stem}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    for dir in &dirs.pixmap_dirs {
        for ext in ["svg", "png", "ico", "webp"] {
            let p = dir.join(format!("{stem}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn decode_svg_icon(path: &Path, target_size: u32) -> Option<IconPixels> {
    let data = fs::read(path).ok()?;
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(&data, &opt).ok()?;
    let sz = tree.size();
    let sw = sz.width().max(1.0);
    let sh = sz.height().max(1.0);
    let dst = target_size as f32;
    let scale = (dst / sw).min(dst / sh);
    let inner_w = (sw * scale).max(1.0);
    let inner_h = (sh * scale).max(1.0);
    let tx = (dst - inner_w) * 0.5;
    let ty = (dst - inner_h) * 0.5;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(target_size, target_size)?;
    let tf = resvg::tiny_skia::Transform::from_scale(inner_w / sw, inner_h / sh)
        .post_translate(tx, ty);
    resvg::render(&tree, tf, &mut pixmap.as_mut());

    // tiny_skia renders premultiplied RGBA; convert back to straight RGBA8 for wgpu.
    let mut rgba = pixmap.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            px[0] = ((px[0] as u32 * 255 + a / 2) / a).min(255) as u8;
            px[1] = ((px[1] as u32 * 255 + a / 2) / a).min(255) as u8;
            px[2] = ((px[2] as u32 * 255 + a / 2) / a).min(255) as u8;
        }
    }
    if !rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 8) {
        return None;
    }
    Some(IconPixels {
        width: target_size,
        height: target_size,
        rgba,
    })
}

fn decode_raster_icon(path: &Path, target_size: u32) -> Option<IconPixels> {
    let img = image::open(path).ok()?;
    let resized = if img.width() > target_size || img.height() > target_size {
        img.resize(target_size, target_size, FilterType::Lanczos3)
    } else {
        img
    };
    let rgba_img = resized.to_rgba8();
    let (w, h) = rgba_img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let rgba = rgba_img.into_raw();
    if !rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 8) {
        return None;
    }
    Some(IconPixels {
        width: w,
        height: h,
        rgba,
    })
}

fn load_icon_from_path(path: &Path, target_size: u32) -> Option<IconPixels> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "svg" {
        decode_svg_icon(path, target_size)
    } else {
        decode_raster_icon(path, target_size)
    }
}

fn extract_app_icon(launch_target: &str, file_path: Option<&str>) -> Option<IconPixels> {
    let mut icon_name = app_icon_map()
        .lock()
        .ok()
        .and_then(|m| m.get(launch_target).cloned());

    if icon_name.is_none()
        && launch_target.ends_with(".desktop")
        && let Some(parsed) = parse_desktop_file(Path::new(launch_target))
    {
        icon_name = parsed.icon;
    }

    if let Some(name) = icon_name
        && let Some(path) = resolve_icon_path(&name, false)
        && let Some(px) = load_icon_from_path(&path, 64)
    {
        return Some(px);
    }

    // Fallback: try binary stem as icon name
    if let Some(fp) = file_path
        && let Some(stem) = Path::new(fp).file_stem().and_then(|s| s.to_str())
        && let Some(path) = resolve_icon_path(stem, false)
        && let Some(px) = load_icon_from_path(&path, 64)
    {
        return Some(px);
    }

    None
}

fn mime_icon_candidates(ext: &str) -> &'static [&'static str] {
    match ext {
        "pdf" => &["application-pdf", "x-office-document"],
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "ico" => {
            &["image-x-generic", "image-png"]
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" => &["video-x-generic"],
        "mp3" | "wav" | "flac" | "ogg" | "opus" | "m4a" | "aac" => &["audio-x-generic"],
        "zip" | "tar" | "gz" | "xz" | "bz2" | "zst" | "7z" | "rar" => {
            &["application-zip", "package-x-generic"]
        }
        "rs" => &["text-rust", "text-x-rust", "text-x-script", "text-x-generic"],
        "py" => &["text-x-python", "text-x-script", "text-x-generic"],
        "js" | "mjs" | "cjs" => &["text-x-javascript", "application-javascript", "text-x-script"],
        "ts" | "tsx" | "jsx" => &["text-x-typescript", "text-x-javascript", "text-x-script"],
        "c" | "h" => &["text-x-csrc", "text-x-c", "text-x-generic"],
        "cpp" | "cc" | "cxx" | "hpp" => &["text-x-c++src", "text-x-c++", "text-x-generic"],
        "go" => &["text-x-go", "text-x-script", "text-x-generic"],
        "sh" | "bash" | "zsh" => &["application-x-shellscript", "text-x-script"],
        "json" => &["application-json", "text-x-script", "text-x-generic"],
        "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" => {
            &["text-x-script", "text-x-generic"]
        }
        "html" | "htm" => &["text-html", "text-x-generic"],
        "css" | "scss" => &["text-css", "text-x-generic"],
        "md" | "txt" | "log" | "csv" => &["text-x-generic", "text-plain"],
        "doc" | "docx" | "odt" | "rtf" => &["x-office-document", "application-msword"],
        "xls" | "xlsx" | "ods" => &["x-office-spreadsheet", "application-vnd.ms-excel"],
        "ppt" | "pptx" | "odp" => &["x-office-presentation", "application-vnd.ms-powerpoint"],
        "appimage" | "desktop" => &["application-x-executable", "application-x-desktop"],
        _ => &["text-x-generic", "application-octet-stream"],
    }
}

fn extract_file_icon(path: &str, is_dir: bool) -> Option<IconPixels> {
    if is_dir {
        for name in ["folder", "inode-directory", "folder-blue"] {
            if let Some(p) = resolve_icon_path(name, true)
                && let Some(px) = load_icon_from_path(&p, 48)
            {
                return Some(px);
            }
        }
        return None;
    }

    let p = Path::new(path);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if p.exists() && matches!(ext.as_str(), "ico" | "png" | "jpg" | "jpeg" | "webp" | "svg")
        && let Some(px) = load_icon_from_path(p, 48)
    {
        return Some(px);
    }

    for name in mime_icon_candidates(&ext) {
        if let Some(icon_path) = resolve_icon_path(name, true)
            && let Some(px) = load_icon_from_path(&icon_path, 48)
        {
            return Some(px);
        }
    }
    None
}

enum IconRequest {
    App {
        key: String,
        launch_target: String,
        file_path: Option<String>,
    },
    File {
        key: String,
        path: String,
        is_dir: bool,
    },
}

/// On-demand Linux system theme icon cache backed by a dedicated background worker thread.
#[derive(Clone)]
pub struct ShellIconCache {
    map: Arc<Mutex<HashMap<String, Option<IconPixels>>>>,
    pending: Arc<Mutex<HashSet<String>>>,
    tx: Sender<IconRequest>,
}

impl ShellIconCache {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let map = Arc::new(Mutex::new(HashMap::new()));
        let pending = Arc::new(Mutex::new(HashSet::new()));
        let (tx, rx) = mpsc::channel::<IconRequest>();

        let map_w = map.clone();
        let pending_w = pending.clone();
        std::thread::spawn(move || {
            while let Ok(req) = rx.recv() {
                let (key, px) = match req {
                    IconRequest::App {
                        key,
                        launch_target,
                        file_path,
                    } => {
                        let px = extract_app_icon(&launch_target, file_path.as_deref());
                        (key, px)
                    }
                    IconRequest::File { key, path, is_dir } => {
                        let px = extract_file_icon(&path, is_dir);
                        (key, px)
                    }
                };
                map_w.lock_ok().insert(key.clone(), px);
                pending_w.lock_ok().remove(&key);
                wake();
            }
        });

        Self { map, pending, tx }
    }

    pub fn key_for_file(path: &str, is_dir: bool) -> String {
        if is_dir {
            return "folder".into();
        }
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "ico" | "png" | "jpg" | "jpeg" | "webp" | "svg") {
            format!("file:{path}")
        } else if ext.is_empty() {
            "ext:none".into()
        } else {
            format!("ext:{ext}")
        }
    }

    pub fn get_or_request_app(
        &self,
        key: &str,
        launch_target: &str,
        file_path: Option<&str>,
    ) -> Option<IconPixels> {
        if let Some(cached) = self.map.lock_ok().get(key) {
            return cached.clone();
        }
        if self.pending.lock_ok().insert(key.to_string()) {
            let _ = self.tx.send(IconRequest::App {
                key: key.to_string(),
                launch_target: launch_target.to_string(),
                file_path: file_path.map(str::to_string),
            });
        }
        None
    }

    pub fn get_or_request_file(&self, path: &str, is_dir: bool) -> Option<IconPixels> {
        let key = Self::key_for_file(path, is_dir);
        if let Some(cached) = self.map.lock_ok().get(&key) {
            return cached.clone();
        }
        if self.pending.lock_ok().insert(key.clone()) {
            let _ = self.tx.send(IconRequest::File {
                key,
                path: path.to_string(),
                is_dir,
            });
        }
        None
    }
}
