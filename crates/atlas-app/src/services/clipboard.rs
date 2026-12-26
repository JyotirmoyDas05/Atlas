//! Unlimited, disk-persisted Windows clipboard history service supporting Text, Images,
//! Files (CF_HDROP), Links (with live OpenGraph cards & favicons), Emails, and Colors.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rust_glass::Icon;
use serde::{Deserialize, Serialize};

use crate::services::opengraph;

/// Raycast-matching Clipboard History type filters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipboardFilter {
    #[default]
    All,
    Text,
    Images,
    Files,
    Links,
    Emails,
    Colors,
}

impl ClipboardFilter {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Text,
        Self::Images,
        Self::Files,
        Self::Links,
        Self::Emails,
        Self::Colors,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::All => "All Types",
            Self::Text => "Text Only",
            Self::Images => "Images Only",
            Self::Files => "Files Only",
            Self::Links => "Links Only",
            Self::Emails => "Emails Only",
            Self::Colors => "Colors Only",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::All => Icon::Sliders,
            Self::Text => Icon::Copy,
            Self::Images => Icon::Photo,
            Self::Files => Icon::Layers,
            Self::Links => Icon::Link,
            Self::Emails => Icon::Mail,
            Self::Colors => Icon::Palette,
        }
    }

    pub fn matches(self, kind: &ClipboardKind) -> bool {
        match self {
            Self::All => true,
            Self::Text => matches!(kind, ClipboardKind::Text),
            Self::Images => matches!(kind, ClipboardKind::Image { .. }),
            Self::Files => matches!(kind, ClipboardKind::Files { .. }),
            Self::Links => matches!(kind, ClipboardKind::Link { .. }),
            Self::Emails => matches!(kind, ClipboardKind::Email { .. }),
            Self::Colors => matches!(kind, ClipboardKind::Color { .. }),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ClipboardKind {
    Text,
    Image {
        image_path: String,
        width: u32,
        height: u32,
        byte_size: u64,
    },
    Files {
        paths: Vec<String>,
    },
    Link {
        url: String,
        title: Option<String>,
        og_image_path: Option<String>,
        favicon_path: Option<String>,
        #[serde(default)]
        og_fetched: bool,
    },
    Email {
        address: String,
    },
    Color {
        raw: String,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    },
}

impl ClipboardKind {
    pub fn type_label(&self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Image { .. } => "Image",
            Self::Files { paths } => {
                if paths.len() > 1 { "Files" } else { "File" }
            }
            Self::Link { .. } => "Link",
            Self::Email { .. } => "Email",
            Self::Color { .. } => "Color",
        }
    }
}

fn default_copy_count() -> u32 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: u64,
    pub kind: ClipboardKind,
    /// Canonical text / URL / email / color / joined paths for search and clipboard copy.
    pub text: String,
    /// Compact single-line display title.
    pub preview: String,
    /// Optional user-assigned display name via "Rename Entry...".
    #[serde(default)]
    pub custom_title: Option<String>,
    /// Extracted OCR text for copied images (searchable in Clipboard History).
    #[serde(default)]
    pub ocr_text: Option<String>,
    #[serde(default)]
    pub ocr_done: bool,
    pub chars: usize,
    #[serde(default)]
    pub words: usize,
    pub lines: usize,
    #[serde(default)]
    pub source_app: Option<String>,
    #[serde(default)]
    pub source_exe: Option<String>,
    #[serde(default)]
    pub copied_at: u64,
    #[serde(default)]
    pub first_copied_at: u64,
    #[serde(default = "default_copy_count")]
    pub copy_count: u32,
    pub pinned: bool,
    /// Content hash for fast deduplication (especially images).
    #[serde(default)]
    pub content_hash: u64,
}

type OgSenderSlot = Arc<Mutex<Option<Sender<(u64, String)>>>>;
type OcrSenderSlot = Arc<Mutex<Option<Sender<(u64, String)>>>>;

#[derive(Clone)]
pub struct ClipboardStore {
    root_dir: PathBuf,
    entries: Arc<Mutex<Vec<ClipboardEntry>>>,
    next_id: Arc<Mutex<u64>>,
    generation: Arc<AtomicU64>,
    retention_days: Arc<Mutex<Option<u32>>>,
    ocr_enabled: Arc<std::sync::atomic::AtomicBool>,
    show_link_previews: Arc<std::sync::atomic::AtomicBool>,
    enabled: Arc<std::sync::atomic::AtomicBool>,
    excluded_apps: Arc<Mutex<Vec<String>>>,
    seq_cursor: Arc<Mutex<usize>>,
    seq_last_used: Arc<Mutex<Option<std::time::Instant>>>,
    seq_timeout_secs: Arc<Mutex<Option<u64>>>,
    og_tx: OgSenderSlot,
    ocr_tx: OcrSenderSlot,
}

impl ClipboardStore {
    pub fn load(data_dir: &Path, retention_days: Option<u32>) -> Self {
        let root_dir = data_dir.join("clipboard");
        let _ = fs::create_dir_all(root_dir.join("images"));
        let _ = fs::create_dir_all(root_dir.join("og"));

        let hist_path = root_dir.join("history.json");
        let mut entries: Vec<ClipboardEntry> = fs::read_to_string(&hist_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        prune_expired(&mut entries, retention_days);
        let max_id = entries.iter().map(|e| e.id).max().unwrap_or(0);

        Self {
            root_dir,
            entries: Arc::new(Mutex::new(entries)),
            next_id: Arc::new(Mutex::new(max_id + 1)),
            generation: Arc::new(AtomicU64::new(1)),
            retention_days: Arc::new(Mutex::new(retention_days)),
            ocr_enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            show_link_previews: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            excluded_apps: Arc::new(Mutex::new(Vec::new())),
            seq_cursor: Arc::new(Mutex::new(0)),
            seq_last_used: Arc::new(Mutex::new(None)),
            seq_timeout_secs: Arc::new(Mutex::new(Some(60))),
            og_tx: Arc::new(Mutex::new(None)),
            ocr_tx: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_retention_days(&self, days: Option<u32>) {
        *self.retention_days.lock().unwrap() = days;
        let mut list = self.entries.lock().unwrap();
        let before = list.len();
        prune_expired(&mut list, days);
        if list.len() != before {
            self.bump_and_save(&list);
        }
    }

    pub fn set_ocr_enabled(&self, enabled: bool) {
        self.ocr_enabled.store(enabled, Ordering::Release);
    }

    pub fn set_show_link_previews(&self, enabled: bool) {
        self.show_link_previews.store(enabled, Ordering::Release);
    }

    pub fn set_sequence_timeout_secs(&self, secs: Option<u64>) {
        *self.seq_timeout_secs.lock().unwrap() = secs;
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
    }

    pub fn set_excluded_apps(&self, apps: Vec<String>) {
        *self.excluded_apps.lock().unwrap() = apps;
    }

    fn is_app_excluded(&self, app_name: &str) -> bool {
        let lower = app_name.to_ascii_lowercase();
        self.excluded_apps
            .lock()
            .unwrap()
            .iter()
            .any(|a| !a.trim().is_empty() && lower.contains(&a.trim().to_ascii_lowercase()))
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    fn bump_and_save(&self, list: &[ClipboardEntry]) {
        self.generation.fetch_add(1, Ordering::Release);
        let path = self.root_dir.join("history.json");
        if let Ok(json) = serde_json::to_string(list) {
            let _ = fs::write(path, json);
        }
    }

    pub fn start_watcher(&self, on_change: Option<Arc<dyn Fn() + Send + Sync>>) {
        // 1. Background OpenGraph + Favicon fetcher thread
        let (tx, rx) = mpsc::channel::<(u64, String)>();
        *self.og_tx.lock().unwrap() = Some(tx.clone());
        {
            let store = self.clone();
            let wake_og = on_change.clone();
            let og_dir = self.root_dir.join("og");
            std::thread::spawn(move || {
                while let Ok((entry_id, url)) = rx.recv() {
                    if !store.show_link_previews.load(Ordering::Acquire) {
                        continue;
                    }
                    let res = opengraph::fetch_link_metadata(&url, &og_dir);
                    let mut changed = false;
                    {
                        let mut list = store.entries.lock().unwrap();
                        if let Some(e) = list.iter_mut().find(|e| e.id == entry_id)
                            && let ClipboardKind::Link {
                                title,
                                og_image_path,
                                favicon_path,
                                og_fetched,
                                ..
                            } = &mut e.kind
                        {
                            if res.title.is_some() {
                                *title = res.title;
                            }
                            if res.og_image_path.is_some() {
                                *og_image_path = res.og_image_path;
                            }
                            if res.favicon_path.is_some() {
                                *favicon_path = res.favicon_path;
                            }
                            *og_fetched = true;
                            changed = true;
                        }
                        if changed {
                            store.bump_and_save(&list);
                        }
                    }
                    if changed && let Some(wake) = &wake_og {
                        wake();
                    }
                }
            });
        }

        // Queue OG fetch for persisted links not yet fetched or still using old low-res cache
        {
            let list = self.entries.lock().unwrap();
            for e in list.iter() {
                if let ClipboardKind::Link {
                    url,
                    og_fetched,
                    og_image_path,
                    ..
                } = &e.kind
                {
                    let legacy_lowres = og_image_path
                        .as_deref()
                        .is_some_and(|p| p.ends_with("_og.png"));
                    if !*og_fetched || legacy_lowres {
                        let _ = tx.send((e.id, url.clone()));
                    }
                }
            }
        }

        // 1b. Background Windows WinRT OCR worker so copied images are searchable by text!
        let (ocr_tx, ocr_rx) = mpsc::channel::<(u64, String)>();
        *self.ocr_tx.lock().unwrap() = Some(ocr_tx.clone());
        {
            let store = self.clone();
            let wake_ocr = on_change.clone();
            std::thread::spawn(move || {
                while let Ok((entry_id, img_path)) = ocr_rx.recv() {
                    if !store.ocr_enabled.load(Ordering::Acquire) {
                        continue;
                    }
                    let recognized = crate::platform::os::ocr_image_file(&img_path);
                    let mut changed = false;
                    {
                        let mut list = store.entries.lock().unwrap();
                        if let Some(e) = list.iter_mut().find(|e| e.id == entry_id) {
                            e.ocr_text = recognized;
                            e.ocr_done = true;
                            changed = true;
                        }
                        if changed {
                            store.bump_and_save(&list);
                        }
                    }
                    if changed && let Some(wake) = &wake_ocr {
                        wake();
                    }
                }
            });
        }
        // Queue OCR for persisted images that haven't been indexed yet
        {
            let list = self.entries.lock().unwrap();
            for e in list.iter() {
                if !e.ocr_done
                    && let ClipboardKind::Image { image_path, .. } = &e.kind
                {
                    let _ = ocr_tx.send((e.id, image_path.clone()));
                }
            }
        }

        // 2. Background OS clipboard sequence watcher
        let store = self.clone();
        std::thread::spawn(move || {
            let mut last_seq = 0u32;
            let mut cb = arboard::Clipboard::new().ok();
            loop {
                let seq = crate::platform::os::clipboard_sequence();

                if seq != last_seq {
                    last_seq = seq;
                    if !store.enabled.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(260));
                        continue;
                    }
                    let source = crate::platform::os::active_clipboard_source();

                    if let Some((ref app_name, _)) = source
                        && store.is_app_excluded(app_name)
                    {
                        std::thread::sleep(Duration::from_millis(260));
                        continue;
                    }

                    let mut captured = false;

                    // Priority 1: Copied Files (CF_HDROP / text/uri-list)
                    if let Some(paths) = crate::platform::os::clipboard_drop_files() {
                        captured = store.push_files(paths, source.clone());
                    }

                    // Priority 2: Copied Image / Text (prefer wl-paste on Wayland since
                    // unfocused clients or XWayland-only arboard may miss or lag Wayland selections)
                    #[cfg(unix)]
                    if !captured && is_wayland_session() {
                        if let Some((w, h, rgba)) = wayland_paste_image() {
                            captured = store.push_image(w, h, &rgba, source.clone());
                        } else if let Some(text) = wayland_paste_text()
                            && !text.trim().is_empty()
                        {
                            captured = store.push_text(text, source.clone());
                        }
                    }

                    if !captured {
                        if cb.is_none() {
                            cb = arboard::Clipboard::new().ok();
                        }
                        if let Some(c) = cb.as_mut() {
                            if let Ok(img) = c.get_image()
                                && img.width > 0
                                && img.height > 0
                            {
                                captured = store.push_image(
                                    img.width as u32,
                                    img.height as u32,
                                    &img.bytes,
                                    source.clone(),
                                );
                            } else if let Ok(text) = c.get_text()
                                && !text.trim().is_empty()
                            {
                                captured = store.push_text(text, source);
                            }
                        }
                    }

                    if captured && let Some(wake) = &on_change {
                        wake();
                    }
                }
                std::thread::sleep(Duration::from_millis(350));
            }
        });
    }

    pub fn request_og_refresh(&self, id: u64) {
        let url = {
            let list = self.entries.lock().unwrap();
            list.iter().find_map(|e| {
                if e.id == id
                    && let ClipboardKind::Link { url, .. } = &e.kind
                {
                    Some(url.clone())
                } else {
                    None
                }
            })
        };
        if let (Some(url), Some(tx)) = (url, self.og_tx.lock().unwrap().as_ref()) {
            let _ = tx.send((id, url));
        }
    }

    pub fn push_files(&self, paths: Vec<String>, source: Option<(String, Option<String>)>) -> bool {
        if paths.is_empty() {
            return false;
        }
        let joined = paths.join("\n");
        let hash = hash_bytes(joined.as_bytes());
        let preview = if paths.len() == 1 {
            Path::new(&paths[0])
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&paths[0])
                .to_string()
        } else {
            let first = Path::new(&paths[0])
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&paths[0]);
            format!("{first} (+{} more)", paths.len() - 1)
        };
        let chars = joined.chars().count();
        let lines = paths.len();
        self.insert_entry(
            ClipboardKind::Files { paths },
            joined,
            preview,
            chars,
            0,
            lines,
            hash,
            source,
        )
    }

    pub fn push_image(
        &self,
        width: u32,
        height: u32,
        rgba: &[u8],
        source: Option<(String, Option<String>)>,
    ) -> bool {
        let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
        if rgba.len() < expected || expected == 0 {
            return false;
        }
        let hash = hash_bytes(&rgba[..expected]);
        let img_path = self.root_dir.join("images").join(format!("{hash:016x}.png"));
        if !img_path.exists() {
            let Some(buf) = image::RgbaImage::from_raw(width, height, rgba[..expected].to_vec())
            else {
                return false;
            };
            if buf.save(&img_path).is_err() {
                return false;
            }
        }
        let byte_size = fs::metadata(&img_path).map(|m| m.len()).unwrap_or(expected as u64);
        let path_str = img_path.to_string_lossy().into_owned();
        let preview = format!("Image ({width}×{height})");

        let inserted = self.insert_entry(
            ClipboardKind::Image {
                image_path: path_str.clone(),
                width,
                height,
                byte_size,
            },
            preview.clone(),
            preview,
            0,
            0,
            1,
            hash,
            source,
        );
        if inserted && self.ocr_enabled.load(Ordering::Acquire) {
            let entry_id = self.entries.lock().unwrap().iter().find_map(|e| {
                if e.content_hash == hash { Some(e.id) } else { None }
            });
            if let (Some(id), Some(tx)) = (entry_id, self.ocr_tx.lock().unwrap().as_ref()) {
                let _ = tx.send((id, path_str));
            }
        }
        inserted
    }

    pub fn push_text(&self, text: String, source: Option<(String, Option<String>)>) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return false;
        }
        let hash = hash_bytes(text.as_bytes());
        let chars = text.chars().count();
        let words = text.split_whitespace().count();
        let lines = text.lines().count().max(1);
        let preview = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");

        let kind = classify_text(trimmed);
        let is_link_url = match &kind {
            ClipboardKind::Link { url, .. } => Some(url.clone()),
            _ => None,
        };

        let inserted = self.insert_entry(kind, text, preview, chars, words, lines, hash, source);
        if inserted && let Some(url) = is_link_url {
            let entry_id = self.entries.lock().unwrap().iter().find_map(|e| {
                if e.content_hash == hash { Some(e.id) } else { None }
            });
            if let (Some(id), Some(tx)) = (entry_id, self.og_tx.lock().unwrap().as_ref()) {
                let _ = tx.send((id, url));
            }
        }
        inserted
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_entry(
        &self,
        mut kind: ClipboardKind,
        text: String,
        preview: String,
        chars: usize,
        words: usize,
        lines: usize,
        content_hash: u64,
        source: Option<(String, Option<String>)>,
    ) -> bool {
        let mut list = self.entries.lock().unwrap();
        // Skip if identical to the most recent unpinned/top entry
        if list.first().is_some_and(|e| e.content_hash == content_hash && e.text == text) {
            return false;
        }
        // Preserve pin state, custom title, OCR text, copy count, and cached OG metadata if re-copying
        let mut was_pinned = false;
        let mut prev_custom_title = None;
        let mut prev_ocr_text = None;
        let mut prev_ocr_done = false;
        let mut prev_copy_count = 0u32;
        let mut prev_first_copied = 0u64;
        if let Some(existing) = list
            .iter()
            .find(|e| e.content_hash == content_hash && e.text == text)
        {
            was_pinned = existing.pinned;
            prev_custom_title = existing.custom_title.clone();
            prev_ocr_text = existing.ocr_text.clone();
            prev_ocr_done = existing.ocr_done;
            prev_copy_count = existing.copy_count.max(1);
            prev_first_copied = if existing.first_copied_at > 0 {
                existing.first_copied_at
            } else {
                existing.copied_at
            };
            if let (
                ClipboardKind::Link {
                    title,
                    og_image_path,
                    favicon_path,
                    og_fetched,
                    ..
                },
                ClipboardKind::Link {
                    title: old_t,
                    og_image_path: old_og,
                    favicon_path: old_fav,
                    og_fetched: old_f,
                    ..
                },
            ) = (&mut kind, &existing.kind)
            {
                *title = old_t.clone();
                *og_image_path = old_og.clone();
                *favicon_path = old_fav.clone();
                *og_fetched = *old_f;
            }
        }
        list.retain(|e| !(e.content_hash == content_hash && e.text == text));

        let mut id_guard = self.next_id.lock().unwrap();
        let id = *id_guard;
        *id_guard += 1;

        let (source_app, source_exe) = match source {
            Some((app, exe)) => (Some(app), exe),
            None => (None, None),
        };

        let now = now_unix_secs();
        let first_copied_at = if prev_first_copied > 0 { prev_first_copied } else { now };
        let copy_count = prev_copy_count.saturating_add(1);

        list.insert(
            0,
            ClipboardEntry {
                id,
                kind,
                text,
                preview,
                custom_title: prev_custom_title,
                ocr_text: prev_ocr_text,
                ocr_done: prev_ocr_done,
                chars,
                words,
                lines,
                source_app,
                source_exe,
                copied_at: now,
                first_copied_at,
                copy_count,
                pinned: was_pinned,
                content_hash,
            },
        );
        // Reset Paste Sequentially cursor whenever a new item is copied
        *self.seq_cursor.lock().unwrap() = 0;

        let retention = *self.retention_days.lock().unwrap();
        prune_expired(&mut list, retention);
        // Keep pinned items first while preserving reverse-chronological order within each group
        list.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.copied_at.cmp(&a.copied_at)));
        self.bump_and_save(&list);
        true
    }

    pub fn snapshot(&self) -> Vec<ClipboardEntry> {
        self.entries.lock().unwrap().clone()
    }

    /// Moves an entry to the top of its section and bumps `copied_at` + `copy_count`.
    pub fn touch_copied(&self, id: u64) {
        let mut list = self.entries.lock().unwrap();
        if let Some(e) = list.iter_mut().find(|e| e.id == id) {
            if e.first_copied_at == 0 {
                e.first_copied_at = e.copied_at;
            }
            e.copied_at = now_unix_secs();
            e.copy_count = e.copy_count.max(1).saturating_add(1);
            list.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.copied_at.cmp(&a.copied_at)));
            self.bump_and_save(&list);
        }
    }

    /// Returns the next clipboard entry in sequential paste order and advances the cursor.
    pub fn paste_sequentially_next(&self) -> Option<(ClipboardEntry, usize, usize)> {
        let list = self.entries.lock().unwrap();
        if list.is_empty() {
            return None;
        }
        let mut cur = self.seq_cursor.lock().unwrap();
        let mut last = self.seq_last_used.lock().unwrap();
        if let Some(timeout) = *self.seq_timeout_secs.lock().unwrap()
            && let Some(prev_t) = *last
            && prev_t.elapsed().as_secs() >= timeout
        {
            *cur = 0;
        }
        *last = Some(std::time::Instant::now());
        let idx = *cur % list.len();
        let entry = list[idx].clone();
        *cur = (idx + 1) % list.len();
        Some((entry, idx + 1, list.len()))
    }

    pub fn reset_paste_sequence(&self) {
        *self.seq_cursor.lock().unwrap() = 0;
        *self.seq_last_used.lock().unwrap() = None;
    }

    pub fn toggle_pin(&self, id: u64) -> Option<bool> {
        let mut list = self.entries.lock().unwrap();
        let mut new_state = None;
        if let Some(e) = list.iter_mut().find(|e| e.id == id) {
            e.pinned = !e.pinned;
            new_state = Some(e.pinned);
        }
        list.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.copied_at.cmp(&a.copied_at)));
        self.bump_and_save(&list);
        new_state
    }

    pub fn rename_entry(&self, id: u64, new_title: String) {
        let mut list = self.entries.lock().unwrap();
        if let Some(e) = list.iter_mut().find(|e| e.id == id) {
            let trimmed = new_title.trim().to_string();
            e.custom_title = if trimmed.is_empty() { None } else { Some(trimmed) };
            self.bump_and_save(&list);
        }
    }

    pub fn edit_text(&self, id: u64, new_text: String) {
        let trimmed = new_text.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut og_url: Option<String> = None;
        {
            let mut list = self.entries.lock().unwrap();
            if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                let kind = classify_text(trimmed);
                if let ClipboardKind::Link { url, .. } = &kind {
                    og_url = Some(url.clone());
                }
                e.kind = kind;
                e.chars = new_text.chars().count();
                e.words = new_text.split_whitespace().count();
                e.lines = new_text.lines().count().max(1);
                e.preview = new_text
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                e.content_hash = hash_bytes(new_text.as_bytes());
                e.text = new_text;
                self.bump_and_save(&list);
            }
        }
        if let (Some(url), Some(tx)) = (og_url, self.og_tx.lock().unwrap().as_ref()) {
            let _ = tx.send((id, url));
        }
    }

    pub fn delete(&self, id: u64) -> bool {
        let mut list = self.entries.lock().unwrap();
        let before = list.len();
        list.retain(|e| e.id != id);
        if list.len() != before {
            self.bump_and_save(&list);
            true
        } else {
            false
        }
    }

    pub fn delete_recent_secs(&self, within_secs: u64) -> usize {
        let mut list = self.entries.lock().unwrap();
        let cutoff = now_unix_secs().saturating_sub(within_secs);
        let before = list.len();
        list.retain(|e| e.pinned || e.copied_at < cutoff);
        let removed = before.saturating_sub(list.len());
        if removed > 0 {
            self.bump_and_save(&list);
        }
        removed
    }

    pub fn clear_unpinned(&self) -> usize {
        let mut list = self.entries.lock().unwrap();
        let before = list.len();
        list.retain(|e| e.pinned);
        let removed = before.saturating_sub(list.len());
        if removed > 0 {
            self.bump_and_save(&list);
        }
        removed
    }
}

/// Copies any clipboard entry (Text, Link, Email, Color, Image, or Files) back to the OS clipboard.
pub fn copy_entry_to_clipboard(entry: &ClipboardEntry) -> bool {
    match &entry.kind {
        ClipboardKind::Files { paths } => crate::platform::os::copy_files_to_clipboard(paths),
        ClipboardKind::Image { image_path, .. } => {
            #[cfg(unix)]
            if is_wayland_session()
                && let Ok(bytes) = fs::read(image_path)
            {
                let is_png = Path::new(image_path)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"));
                if is_png && wayland_copy_bytes(Some("image/png"), &bytes) {
                    return true;
                }
            }
            let Ok(img) = image::open(image_path) else {
                return false;
            };
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            #[cfg(unix)]
            if is_wayland_session() {
                let mut png_bytes = std::io::Cursor::new(Vec::new());
                if image::DynamicImage::ImageRgba8(rgba.clone())
                    .write_to(&mut png_bytes, image::ImageFormat::Png)
                    .is_ok()
                    && wayland_copy_bytes(Some("image/png"), &png_bytes.into_inner())
                {
                    return true;
                }
            }
            let Ok(mut cb) = arboard::Clipboard::new() else {
                return false;
            };
            cb.set_image(arboard::ImageData {
                width: w as usize,
                height: h as usize,
                bytes: std::borrow::Cow::Owned(rgba.into_raw()),
            })
            .is_ok()
        }
        ClipboardKind::Text
        | ClipboardKind::Link { .. }
        | ClipboardKind::Email { .. }
        | ClipboardKind::Color { .. } => {
            #[cfg(unix)]
            if is_wayland_session() && wayland_copy_bytes(None, entry.text.as_bytes()) {
                return true;
            }
            let Ok(mut cb) = arboard::Clipboard::new() else {
                return false;
            };
            cb.set_text(entry.text.clone()).is_ok()
        }
    }
}

#[cfg(unix)]
fn is_wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

#[cfg(unix)]
fn wayland_paste_stdout(args: &[&str]) -> Option<Vec<u8>> {
    use std::process::{Command, Stdio};
    let out = Command::new("wl-paste")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

#[cfg(unix)]
fn wayland_paste_image() -> Option<(u32, u32, Vec<u8>)> {
    let types_raw = wayland_paste_stdout(&["--list-types"])?;
    let types = std::str::from_utf8(&types_raw).ok()?;
    let mime = types
        .lines()
        .map(str::trim)
        .find(|t| *t == "image/png")
        .or_else(|| types.lines().map(str::trim).find(|t| t.starts_with("image/")))?;
    let bytes = wayland_paste_stdout(&["--type", mime])?;
    let img = image::load_from_memory(&bytes).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    (w > 0 && h > 0).then_some((w, h, rgba.into_raw()))
}

#[cfg(unix)]
fn wayland_paste_text() -> Option<String> {
    let types_raw = wayland_paste_stdout(&["--list-types"])?;
    let types = std::str::from_utf8(&types_raw).ok()?;
    let has_text = types.lines().any(|l| {
        let t = l.trim();
        t.starts_with("text/plain") || t == "UTF8_STRING" || t == "STRING"
    });
    if !has_text {
        return None;
    }
    let bytes = wayland_paste_stdout(&["--no-newline"])?;
    String::from_utf8(bytes).ok()
}

#[cfg(unix)]
fn wayland_copy_bytes(mime: Option<&str>, data: &[u8]) -> bool {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("wl-copy");
    if let Some(m) = mime {
        cmd.args(["--type", m]);
    }
    let Ok(mut child) = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take()
        && stdin.write_all(data).is_err()
    {
        return false;
    }
    child.wait().is_ok_and(|s| s.success())
}

fn prune_expired(list: &mut Vec<ClipboardEntry>, retention_days: Option<u32>) {
    let Some(days) = retention_days else {
        return; // Unlimited by default!
    };
    let cutoff = now_unix_secs().saturating_sub(days as u64 * 86_400);
    list.retain(|e| e.pinned || e.copied_at >= cutoff);
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn classify_text(trimmed: &str) -> ClipboardKind {
    if !trimmed.contains('\n') && !trimmed.contains('\r') {
        if let Some((r, g, b, a)) = parse_color(trimmed) {
            return ClipboardKind::Color {
                raw: trimmed.to_string(),
                r,
                g,
                b,
                a,
            };
        }
        if is_valid_url(trimmed) {
            return ClipboardKind::Link {
                url: trimmed.to_string(),
                title: None,
                og_image_path: None,
                favicon_path: None,
                og_fetched: false,
            };
        }
        if is_valid_email(trimmed) {
            return ClipboardKind::Email {
                address: trimmed.to_string(),
            };
        }
    }
    ClipboardKind::Text
}

fn is_valid_url(s: &str) -> bool {
    if s.chars().any(char::is_whitespace) || s.len() > 2048 {
        return false;
    }
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    !host.is_empty() && (host.contains('.') || host.eq_ignore_ascii_case("localhost"))
}

fn is_valid_email(s: &str) -> bool {
    if s.chars().any(char::is_whitespace) || s.len() > 254 {
        return false;
    }
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && domain.split('.').next_back().is_some_and(|tld| tld.len() >= 2)
}

/// Parses CSS hex (`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`), `rgb(...)`, `rgba(...)`,
/// `hsl(...)`, and `hsla(...)` color strings.
pub fn parse_color(s: &str) -> Option<(u8, u8, u8, u8)> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix('#') {
        let bytes: Vec<u8> = match hex.len() {
            3 => hex
                .chars()
                .map(|c| c.to_digit(16).map(|d| (d * 17) as u8))
                .collect::<Option<_>>()?,
            4 => hex
                .chars()
                .map(|c| c.to_digit(16).map(|d| (d * 17) as u8))
                .collect::<Option<_>>()?,
            6 | 8 => (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
                .collect::<Option<_>>()?,
            _ => return None,
        };
        return match bytes.as_slice() {
            [r, g, b] => Some((*r, *g, *b, 255)),
            [r, g, b, a] => Some((*r, *g, *b, *a)),
            _ => None,
        };
    }

    let lower = t.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgb(")
        .or_else(|| lower.strip_prefix("rgba("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split([',', '/']).map(str::trim).filter(|p| !p.is_empty()).collect();
        if parts.len() == 3 || parts.len() == 4 {
            let r = parts[0].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
            let g = parts[1].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
            let b = parts[2].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
            let a = if parts.len() == 4 {
                let av = parts[3].strip_suffix('%').and_then(|v| v.parse::<f32>().ok().map(|p| p / 100.0))
                    .or_else(|| parts[3].parse::<f32>().ok())?;
                (av.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                255
            };
            return Some((r, g, b, a));
        }
    }

    if let Some(inner) = lower
        .strip_prefix("hsl(")
        .or_else(|| lower.strip_prefix("hsla("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split([',', '/']).map(str::trim).filter(|p| !p.is_empty()).collect();
        if parts.len() == 3 || parts.len() == 4 {
            let h = parts[0].strip_suffix("deg").unwrap_or(parts[0]).parse::<f32>().ok()?;
            let s = parts[1].strip_suffix('%')?.parse::<f32>().ok()?.clamp(0.0, 100.0) / 100.0;
            let l = parts[2].strip_suffix('%')?.parse::<f32>().ok()?.clamp(0.0, 100.0) / 100.0;
            let a = if parts.len() == 4 {
                (parts[3].parse::<f32>().ok()?.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                255
            };
            let (r, g, b) = hsl_to_rgb(h.rem_euclid(360.0), s, l);
            return Some((r, g, b, a));
        }
    }

    None
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    (
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

pub fn format_color_hex(r: u8, g: u8, b: u8, a: u8) -> String {
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

pub fn format_color_rgb(r: u8, g: u8, b: u8, a: u8) -> String {
    if a == 255 {
        format!("rgb({r}, {g}, {b})")
    } else {
        format!("rgba({r}, {g}, {b}, {:.2})", a as f32 / 255.0)
    }
}

pub fn format_color_hsl(r: u8, g: u8, b: u8) -> String {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let l = (max + min) * 0.5;
    let s = if d == 0.0 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs())
    };
    let h = if d == 0.0 {
        0.0
    } else if (max - rf).abs() < f32::EPSILON {
        60.0 * (((gf - bf) / d).rem_euclid(6.0))
    } else if (max - gf).abs() < f32::EPSILON {
        60.0 * (((bf - rf) / d) + 2.0)
    } else {
        60.0 * (((rf - gf) / d) + 4.0)
    };
    format!("hsl({:.0}, {:.0}%, {:.0}%)", h.round(), (s * 100.0).round(), (l * 100.0).round())
}

/// Raycast-style date section label (`"Today"`, `"Yesterday"`, `"This Week"`, `"Older"`).
pub fn date_group_label(copied_at: u64) -> &'static str {
    let offset = local_utc_offset_secs();
    let days = (copied_at as i64 + offset).div_euclid(86_400);
    let now_days = (now_unix_secs() as i64 + offset).div_euclid(86_400);
    let diff = now_days - days;
    if diff <= 0 {
        "Today"
    } else if diff == 1 {
        "Yesterday"
    } else if diff < 7 {
        "This Week"
    } else {
        "Older"
    }
}

/// Formats a Unix timestamp like Raycast: `"Today, 10:49:24 AM"` or `"Yesterday, 11:14:35 PM"`.
pub fn format_copied_timestamp(copied_at: u64) -> String {
    if copied_at == 0 {
        return "Just now".into();
    }
    let offset = local_utc_offset_secs();
    let local = copied_at as i64 + offset;
    let now_local = now_unix_secs() as i64 + offset;
    let days = local.div_euclid(86_400);
    let now_days = now_local.div_euclid(86_400);
    let sod = local.rem_euclid(86_400);
    let hour24 = (sod / 3600) as u32;
    let minute = ((sod % 3600) / 60) as u32;
    let second = (sod % 60) as u32;
    let ampm = if hour24 < 12 { "AM" } else { "PM" };
    let hour12 = match hour24 % 12 {
        0 => 12,
        h => h,
    };

    if days == now_days {
        format!("Today, {hour12}:{minute:02}:{second:02} {ampm}")
    } else if days == now_days - 1 {
        format!("Yesterday, {hour12}:{minute:02}:{second:02} {ampm}")
    } else {
        let (y, m, d) = civil_from_days(days);
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let mon = MONTHS[(m.saturating_sub(1) as usize).min(11)];
        format!("{d} {mon}, {y}, {hour12}:{minute:02}:{second:02} {ampm}")
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_links_emails_colors_and_text() {
        assert!(matches!(
            classify_text("https://github.com/boykopovar/AnyPS5"),
            ClipboardKind::Link { .. }
        ));
        assert!(matches!(
            classify_text("hello@atlas.dev"),
            ClipboardKind::Email { .. }
        ));
        assert_eq!(parse_color("#FF6B87"), Some((0xFF, 0x6B, 0x87, 255)));
        assert_eq!(parse_color("#0f8"), Some((0x00, 0xFF, 0x88, 255)));
        assert_eq!(parse_color("rgb(12, 34, 56)"), Some((12, 34, 56, 255)));
        assert!(matches!(classify_text("just plain text"), ClipboardKind::Text));
    }
}
