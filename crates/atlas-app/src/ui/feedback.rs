//! Raycast-style "Send Feedback" form routed directly to GitHub Issues on `JyotirmoyDas05/Atlas`.

use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::text::TextLayout;
use rust_glass::Waker;
use serde::{Deserialize, Serialize};

use crate::services::apps::fuzzy_score;
use crate::theme::PaletteTokens;

pub const FEEDBACK_WIDTH: f32 = 500.0;
pub const FEEDBACK_HEIGHT: f32 = 656.0;
const FOOTER_HEIGHT: f32 = 56.0;
const MAX_ATTACHED_FILES: usize = 5;
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
const DRAFT_FILENAME: &str = "feedback_draft.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FeedbackCategory {
    FeatureRequest,
    BugReport,
    Windows,
    Other,
}

impl FeedbackCategory {
    pub const ALL: [Self; 4] = [
        Self::FeatureRequest,
        Self::BugReport,
        Self::Windows,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FeatureRequest => "Feature Request",
            Self::BugReport => "Bug Report",
            Self::Windows => "Windows",
            Self::Other => "Other",
        }
    }

    pub fn github_label(self) -> &'static str {
        match self {
            Self::FeatureRequest => "enhancement",
            Self::BugReport => "bug",
            Self::Windows => "windows",
            Self::Other => "feedback",
        }
    }
}

pub const BUG_TYPES: [&str; 3] = [
    "Not working as expected",
    "Atlas Crashing",
    "Atlas Freezing",
];

pub const FEATURE_AREAS: [&str; 10] = [
    "Applications",
    "Calculator",
    "Clipboard History",
    "Emoji & Symbols",
    "File Search",
    "Quicklinks",
    "Settings",
    "Snippets",
    "Window Management",
    "Other",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedbackDropdown {
    Category,
    BugType,
    Feature,
}

#[derive(Clone, Debug)]
pub struct AttachedFile {
    pub path: String,
    pub ready: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct FeedbackDraft {
    category: Option<FeedbackCategory>,
    bug_type: Option<String>,
    feature: Option<String>,
    description: String,
    attached_files: Vec<String>,
    include_logs: bool,
}

#[derive(Clone, Debug)]
pub struct FeedbackState {
    pub category: Option<FeedbackCategory>,
    pub bug_type: Option<&'static str>,
    pub feature: Option<&'static str>,
    pub description: String,
    pub desc_cursor: usize,
    pub desc_scroll: f32,
    pub attached_files: Arc<Mutex<Vec<AttachedFile>>>,
    pub file_dialog_open: Arc<AtomicBool>,
    pub include_logs: bool,
    pub open_dropdown: Option<FeedbackDropdown>,
    pub dropdown_search: String,
    pub dropdown_selected: usize,
    pub dropdown_scroll: f32,
    pub dropdown_hover_armed: bool,
    pub dropdown_last_pointer: Option<Vec2>,
    pub desc_focused: bool,
    pub scroll_y: f32,
    pub scroll_target: f32,
}

impl Default for FeedbackState {
    fn default() -> Self {
        Self {
            category: None,
            bug_type: Some(BUG_TYPES[0]),
            feature: None,
            description: String::new(),
            desc_cursor: 0,
            desc_scroll: 0.0,
            attached_files: Arc::new(Mutex::new(Vec::new())),
            file_dialog_open: Arc::new(AtomicBool::new(false)),
            include_logs: true,
            open_dropdown: None,
            dropdown_search: String::new(),
            dropdown_selected: 0,
            dropdown_scroll: 0.0,
            dropdown_hover_armed: false,
            dropdown_last_pointer: None,
            desc_focused: false,
            scroll_y: 0.0,
            scroll_target: 0.0,
        }
    }
}

impl FeedbackState {
    pub fn load_draft(data_dir: &Path) -> Self {
        let mut state = Self::default();
        let path = data_dir.join(DRAFT_FILENAME);
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(draft) = serde_json::from_str::<FeedbackDraft>(&raw)
        {
            state.category = draft.category;
            if let Some(bt) = draft.bug_type {
                state.bug_type = BUG_TYPES.iter().copied().find(|&b| b == bt).or(Some(BUG_TYPES[0]));
            }
            if let Some(feat) = draft.feature {
                state.feature = FEATURE_AREAS.iter().copied().find(|&f| f == feat);
            }
            state.description = draft.description;
            state.desc_cursor = state.description.len();
            state.include_logs = draft.include_logs;
            let valid_files: Vec<AttachedFile> = draft
                .attached_files
                .into_iter()
                .filter(|p| Path::new(p).is_file())
                .take(MAX_ATTACHED_FILES)
                .map(|path| AttachedFile { path, ready: true })
                .collect();
            *state.attached_files.lock().unwrap() = valid_files;
        }
        state
    }

    pub fn save_draft(&self, data_dir: &Path) {
        let files: Vec<String> = self
            .attached_files
            .lock()
            .unwrap()
            .iter()
            .map(|f| f.path.clone())
            .collect();
        let is_empty = self.category.is_none()
            && self.description.is_empty()
            && files.is_empty()
            && self.feature.is_none()
            && self.include_logs;
        let path = data_dir.join(DRAFT_FILENAME);
        if is_empty {
            let _ = std::fs::remove_file(path);
            return;
        }
        let draft = FeedbackDraft {
            category: self.category,
            bug_type: self.bug_type.map(str::to_string),
            feature: self.feature.map(str::to_string),
            description: self.description.clone(),
            attached_files: files,
            include_logs: self.include_logs,
        };
        let _ = std::fs::create_dir_all(data_dir);
        if let Ok(json) = serde_json::to_string_pretty(&draft) {
            let _ = std::fs::write(path, json);
        }
    }

    /// Reopens the form while preserving any unfinished draft (matches Raycast).
    pub fn prepare_open(&mut self, default_feature: Option<&'static str>) {
        if self.feature.is_none() && self.category.is_none() && self.description.is_empty() {
            self.feature = default_feature;
        }
        self.open_dropdown = None;
        self.dropdown_search.clear();
        self.dropdown_scroll = 0.0;
        self.dropdown_hover_armed = false;
        self.file_dialog_open.store(false, Ordering::Release);
        self.scroll_y = 0.0;
        self.scroll_target = 0.0;
        self.clamp_cursor();
    }

    /// Clears draft completely after a successful submission.
    pub fn clear_draft(&mut self, data_dir: &Path) {
        self.category = None;
        self.bug_type = Some(BUG_TYPES[0]);
        self.feature = None;
        self.description.clear();
        self.desc_cursor = 0;
        self.desc_scroll = 0.0;
        self.attached_files.lock().unwrap().clear();
        self.file_dialog_open.store(false, Ordering::Release);
        self.include_logs = true;
        self.open_dropdown = None;
        self.dropdown_search.clear();
        self.dropdown_selected = 0;
        self.dropdown_scroll = 0.0;
        self.dropdown_hover_armed = false;
        self.dropdown_last_pointer = None;
        self.desc_focused = false;
        self.scroll_y = 0.0;
        self.scroll_target = 0.0;
        let _ = std::fs::remove_file(data_dir.join(DRAFT_FILENAME));
    }

    pub fn is_file_dialog_open(&self) -> bool {
        self.file_dialog_open.load(Ordering::Acquire)
    }

    pub fn attach_file(
        &self,
        path: &Path,
        waker_slot: &Arc<Mutex<Option<Waker>>>,
    ) -> Result<(), String> {
        let meta = std::fs::metadata(path).map_err(|_| "Could not read dropped file".to_string())?;
        if !meta.is_file() {
            return Err("Only files can be attached".into());
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err("File exceeds 20MB limit".into());
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let accepted = matches!(
            ext.as_str(),
            "txt"
                | "log"
                | "md"
                | "json"
                | "csv"
                | "pdf"
                | "png"
                | "jpg"
                | "jpeg"
                | "webp"
                | "gif"
                | "bmp"
                | "svg"
                | "mp4"
                | "mov"
                | "webm"
                | "mkv"
                | "avi"
        );
        if !accepted {
            return Err("Unsupported file type".into());
        }
        let path_str = path.to_string_lossy().into_owned();
        {
            let mut guard = self.attached_files.lock().unwrap();
            if guard.iter().any(|f| f.path == path_str) {
                return Ok(());
            }
            if guard.len() >= MAX_ATTACHED_FILES {
                return Err("Up to 5 files can be attached".into());
            }
            guard.push(AttachedFile {
                path: path_str.clone(),
                ready: false,
            });
        }
        spawn_file_loader(self.attached_files.clone(), path_str, meta.len(), waker_slot.clone());
        Ok(())
    }

    pub fn all_files_ready(&self) -> bool {
        self.attached_files.lock().unwrap().iter().all(|f| f.ready)
    }

    pub fn can_submit(&self) -> bool {
        self.category.is_some() && self.description.trim().len() >= 4 && self.all_files_ready()
    }

    fn open_dropdown_menu(&mut self, dd: FeedbackDropdown, pointer: Option<Vec2>) {
        self.open_dropdown = Some(dd);
        self.dropdown_search.clear();
        self.desc_focused = false;
        let items = filtered_dropdown_items(self, dd);
        let active_label = match dd {
            FeedbackDropdown::Category => self.category.map(FeedbackCategory::label),
            FeedbackDropdown::BugType => self.bug_type,
            FeedbackDropdown::Feature => self.feature,
        };
        self.dropdown_selected = active_label
            .and_then(|lbl| items.iter().position(|&item| item == lbl))
            .unwrap_or(0);
        let row_h = 34.0;
        let max_list_h = 204.0;
        let sel_top = self.dropdown_selected as f32 * row_h;
        self.dropdown_scroll = (sel_top + row_h - max_list_h).max(0.0);
        self.dropdown_hover_armed = false;
        self.dropdown_last_pointer = pointer;
    }

    fn close_dropdown(&mut self) {
        self.open_dropdown = None;
        self.dropdown_search.clear();
        self.dropdown_scroll = 0.0;
        self.dropdown_hover_armed = false;
    }

    fn clamp_cursor(&mut self) {
        self.desc_cursor = self.desc_cursor.min(self.description.len());
        while self.desc_cursor > 0 && !self.description.is_char_boundary(self.desc_cursor) {
            self.desc_cursor -= 1;
        }
    }

    pub fn build_github_issue_url(&self) -> String {
        let cat = self.category.unwrap_or(FeedbackCategory::Other);
        let sub_tag = match cat {
            FeedbackCategory::BugReport => self.feature.or(self.bug_type).unwrap_or("Bug"),
            FeedbackCategory::FeatureRequest => self.feature.unwrap_or("Feature"),
            _ => cat.label(),
        };
        let first_line = self
            .description
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("User feedback");
        let summary: String = first_line.chars().take(72).collect();
        let title = format!("[{sub_tag}] {summary}");

        let files: Vec<String> = self
            .attached_files
            .lock()
            .unwrap()
            .iter()
            .map(|f| f.path.clone())
            .collect();
        let mut body = format!("### Category\n{}\n", cat.label());
        if cat == FeedbackCategory::BugReport {
            if let Some(bt) = self.bug_type {
                body.push_str(&format!("\n### Bug Type\n{bt}\n"));
            }
            if let Some(feat) = self.feature {
                body.push_str(&format!("\n### Feature\n{feat}\n"));
            }
        } else if cat == FeedbackCategory::FeatureRequest
            && let Some(feat) = self.feature
        {
            body.push_str(&format!("\n### Feature\n{feat}\n"));
        }
        body.push_str(&format!("\n### Description\n{}\n", self.description.trim()));

        if !files.is_empty() {
            body.push_str("\n### Attachments (drag & drop these files onto this GitHub issue)\n");
            for f in &files {
                body.push_str(&format!("- `{f}`\n"));
            }
        }

        body.push_str(&format!(
            "\n### Environment\n- **App**: Atlas v{}\n- **OS**: Windows\n",
            env!("CARGO_PKG_VERSION")
        ));

        if self.include_logs
            && let Ok(log_txt) = std::fs::read_to_string("atlas_debug.log")
        {
            let tail: Vec<&str> = log_txt.lines().rev().take(20).collect();
            if !tail.is_empty() {
                let snippet = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
                let clipped: String = snippet.chars().take(1200).collect();
                body.push_str(&format!("\n### Atlas Logs (recent)\n```\n{clipped}\n```\n"));
            }
        }

        format!(
            "https://github.com/JyotirmoyDas05/Atlas/issues/new?title={}&labels={}&body={}",
            url_encode(&title),
            url_encode(cat.github_label()),
            url_encode(&body),
        )
    }
}

/// Validates and stages an attached file in the background, keeping the Raycast radial loader
/// smoothly visible while reading/preparing large files.
fn spawn_file_loader(
    files_ref: Arc<Mutex<Vec<AttachedFile>>>,
    path: String,
    size_bytes: u64,
    waker_slot: Arc<Mutex<Option<Waker>>>,
) {
    std::thread::spawn(move || {
        let start = Instant::now();
        // Verify readability (for large files, stream in chunks so we catch I/O errors too)
        if let Ok(mut f) = std::fs::File::open(&path) {
            let mut buf = [0u8; 64 * 1024];
            let mut read_total = 0u64;
            while read_total < 4 * 1024 * 1024 {
                match std::io::Read::read(&mut f, &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => read_total += n as u64,
                }
            }
        }
        // Subtle minimum loader duration (450ms for small files, up to 900ms for larger files)
        let target_ms = if size_bytes > 5 * 1024 * 1024 {
            900
        } else if size_bytes > 1024 * 1024 {
            650
        } else {
            450
        };
        let target = Duration::from_millis(target_ms);
        if let Some(rem) = target.checked_sub(start.elapsed()) {
            std::thread::sleep(rem);
        }
        if let Ok(mut guard) = files_ref.lock()
            && let Some(entry) = guard.iter_mut().find(|e| e.path == path)
        {
            entry.ready = true;
        }
        if let Some(w) = waker_slot.lock().unwrap().as_ref() {
            w.wake();
        }
    });
}

pub enum FeedbackOutcome {
    None,
    Cancel,
    Minimize,
    Submit(String),
}

pub fn handle_feedback_keyboard(
    ctx: &mut Context,
    state: &mut FeedbackState,
    caret_anchor: &mut f64,
) -> FeedbackOutcome {
    let mods = ctx.input.modifiers;

    // Ctrl+Enter submits when valid
    if mods.command && ctx.input.take_key(Key::Enter) && state.can_submit() {
        return FeedbackOutcome::Submit(state.build_github_issue_url());
    }

    // Active dropdown keyboard handling
    if let Some(dd) = state.open_dropdown {
        if ctx.input.take_key(Key::Escape) {
            state.close_dropdown();
            return FeedbackOutcome::None;
        }
        let items = filtered_dropdown_items(state, dd);
        if ctx.input.take_key(Key::Down) && !items.is_empty() {
            state.dropdown_selected = (state.dropdown_selected + 1) % items.len();
            state.dropdown_hover_armed = false;
            state.dropdown_last_pointer = ctx.input.pointer;
            ensure_dropdown_row_visible(state, items.len());
            return FeedbackOutcome::None;
        }
        if ctx.input.take_key(Key::Up) && !items.is_empty() {
            state.dropdown_selected = if state.dropdown_selected == 0 {
                items.len() - 1
            } else {
                state.dropdown_selected - 1
            };
            state.dropdown_hover_armed = false;
            state.dropdown_last_pointer = ctx.input.pointer;
            ensure_dropdown_row_visible(state, items.len());
            return FeedbackOutcome::None;
        }
        if ctx.input.take_key(Key::Enter) {
            if let Some(&chosen) = items.get(state.dropdown_selected) {
                apply_dropdown_choice(state, dd, chosen);
            }
            return FeedbackOutcome::None;
        }
        if ctx.input.take_key(Key::Backspace) {
            if mods.command {
                state.dropdown_search.clear();
            } else {
                state.dropdown_search.pop();
            }
            state.dropdown_selected = 0;
            state.dropdown_scroll = 0.0;
            *caret_anchor = ctx.time;
            return FeedbackOutcome::None;
        }
        if !ctx.input.text.is_empty() {
            let typed = std::mem::take(&mut ctx.input.text);
            let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
            if !clean.is_empty() {
                state.dropdown_search.push_str(&clean);
                state.dropdown_selected = 0;
                state.dropdown_scroll = 0.0;
                *caret_anchor = ctx.time;
            }
        }
        return FeedbackOutcome::None;
    }

    if ctx.input.take_key(Key::Escape) {
        return FeedbackOutcome::Cancel;
    }

    state.clamp_cursor();

    if ctx.input.take_key(Key::Left) && state.desc_cursor > 0 {
        state.desc_focused = true;
        let prev = state.description[..state.desc_cursor]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0);
        state.desc_cursor = prev;
        *caret_anchor = ctx.time;
    } else if ctx.input.take_key(Key::Right) && state.desc_cursor < state.description.len() {
        state.desc_focused = true;
        if let Some(ch) = state.description[state.desc_cursor..].chars().next() {
            state.desc_cursor += ch.len_utf8();
        }
        *caret_anchor = ctx.time;
    } else if ctx.input.take_key(Key::Home) {
        state.desc_focused = true;
        let line_start = state.description[..state.desc_cursor]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        state.desc_cursor = line_start;
        *caret_anchor = ctx.time;
    } else if ctx.input.take_key(Key::End) {
        state.desc_focused = true;
        let line_end = state.description[state.desc_cursor..]
            .find('\n')
            .map(|i| state.desc_cursor + i)
            .unwrap_or(state.description.len());
        state.desc_cursor = line_end;
        *caret_anchor = ctx.time;
    } else if ctx.input.take_key(Key::Enter) {
        state.desc_focused = true;
        state.description.insert(state.desc_cursor, '\n');
        state.desc_cursor += 1;
        *caret_anchor = ctx.time;
    } else if ctx.input.take_key(Key::Backspace) {
        state.desc_focused = true;
        if mods.command {
            let cut = prev_word_boundary(&state.description, state.desc_cursor);
            state.description.drain(cut..state.desc_cursor);
            state.desc_cursor = cut;
        } else if state.desc_cursor > 0 {
            let prev = state.description[..state.desc_cursor]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
            state.description.drain(prev..state.desc_cursor);
            state.desc_cursor = prev;
        }
        *caret_anchor = ctx.time;
    } else if ctx.input.take_key(Key::Delete) && state.desc_cursor < state.description.len() {
        state.desc_focused = true;
        if let Some(ch) = state.description[state.desc_cursor..].chars().next() {
            state.description.drain(state.desc_cursor..state.desc_cursor + ch.len_utf8());
        }
        *caret_anchor = ctx.time;
    }

    if !ctx.input.text.is_empty() {
        let typed = std::mem::take(&mut ctx.input.text);
        let clean: String = typed
            .replace("\r\n", "\n")
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .collect();
        if !clean.is_empty() {
            state.desc_focused = true;
            state.description.insert_str(state.desc_cursor, &clean);
            state.desc_cursor += clean.len();
            *caret_anchor = ctx.time;
        }
    }

    FeedbackOutcome::None
}

#[allow(clippy::too_many_arguments)]
pub fn draw_feedback_view(
    ctx: &mut Context,
    state: &mut FeedbackState,
    badge_img: Option<ImageId>,
    tokens: PaletteTokens,
    dark: bool,
    caret_anchor: f64,
    waker_slot: &Arc<Mutex<Option<Waker>>>,
) -> FeedbackOutcome {
    let screen = ctx.screen;
    let footer_y = screen.max.y - FOOTER_HEIGHT;
    let viewport = rect(0.0, 0.0, screen.width(), footer_y);
    let layer = ctx.layer(Id::new("feedback_main"), Order::Content);
    let bar_layer = ctx.layer(Id::new("feedback_bars"), Order::Bar);

    let pad_x = 24.0;
    let inner_w = screen.width() - pad_x * 2.0;
    let dropdown_open_at_start = state.open_dropdown;
    let form_interactive = dropdown_open_at_start.is_none();
    let pointer = ctx.input.pointer;
    let focus_border = if dark { Color::white(0.28) } else { Color::black(0.28) };

    // Top-right Minimize (`—`) & Close (`×`) buttons pinned above scrolled body
    let close_r = rect(screen.max.x - 40.0, 12.0, 28.0, 28.0);
    let min_r = rect(close_r.min.x - 32.0, 12.0, 28.0, 28.0);
    let min_resp = ctx.interact(Id::new("fb_minimize"), min_r, screen, bar_layer, Sense::Click);
    let close_resp = ctx.interact(Id::new("fb_close"), close_r, screen, bar_layer, Sense::Click);
    if (min_resp.hovered || close_resp.hovered) && form_interactive {
        ctx.cursor = Cursor::Pointer;
    }
    if min_resp.clicked && form_interactive {
        return FeedbackOutcome::Minimize;
    }
    if close_resp.clicked && form_interactive {
        return FeedbackOutcome::Cancel;
    }

    // Track current scroll offset for layout
    let scroll = state.scroll_y;
    let cx = screen.center().x;
    let content_top = 30.0;
    let mut y = content_top - scroll;

    // 1. Centered metallic speech-bubble `!` header badge + Title + Subtitle
    let badge_r = Rect::from_center_size(vec2(cx, y + 24.0), vec2(48.0, 48.0));
    y += 62.0;
    let title_l = ctx.text.layout("Send Feedback", &TextStyle::new(22.0).weight(Weight::Bold));
    let sub_style = TextStyle::new(13.0)
        .weight(Weight::Medium)
        .wrap(inner_w - 40.0)
        .align(TextAlign::Center);
    let sub_l = ctx.text.layout(
        "We're all ears! Let us know how we can make your experience even better.",
        &sub_style,
    );

    {
        let mut p = ctx.painter(layer, viewport);
        if let Some(img) = badge_img {
            p.image(
                badge_r,
                Corner::Radius(11.0),
                img,
                Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                Color::WHITE,
            );
        }
        p.text(vec2(cx - title_l.size.x * 0.5, y), &title_l, tokens.text_primary());
        p.text(
            vec2(cx - sub_l.size.x * 0.5, y + title_l.size.y + 6.0),
            &sub_l,
            tokens.text_secondary(),
        );
    }
    y += title_l.size.y + sub_l.size.y + 20.0;

    let lbl_style = TextStyle::new(12.0).weight(Weight::Medium);
    let field_style = TextStyle::new(13.5).weight(Weight::Medium);
    let hint_style = TextStyle::new(11.5).weight(Weight::Medium);

    // 2. Category dropdown
    let cat_lbl = ctx.text.layout("Category", &lbl_style);
    let cat_r = rect(pad_x, y + cat_lbl.size.y + 6.0, inner_w, 38.0);
    let cat_text = state
        .category
        .map(FeedbackCategory::label)
        .unwrap_or("Select a Category");
    let cat_val_l = ctx.text.layout(cat_text, &field_style);
    let cat_resp = ctx.interact(Id::new("fb_cat_btn"), cat_r, viewport, layer, Sense::Click);
    if cat_resp.hovered && (form_interactive || dropdown_open_at_start == Some(FeedbackDropdown::Category)) {
        ctx.cursor = Cursor::Pointer;
    }
    let mut toggled_trigger_this_frame = false;
    if cat_resp.clicked {
        toggled_trigger_this_frame = true;
        if dropdown_open_at_start == Some(FeedbackDropdown::Category) {
            state.close_dropdown();
        } else {
            state.open_dropdown_menu(FeedbackDropdown::Category, pointer);
        }
    }
    draw_dropdown_field(
        ctx,
        layer,
        viewport,
        pad_x,
        y,
        &cat_lbl,
        cat_r,
        &cat_val_l,
        state.category.is_some(),
        state.open_dropdown == Some(FeedbackDropdown::Category),
        tokens,
        focus_border,
    );
    y = cat_r.max.y + 14.0;

    // 3. Conditional Bug Type dropdown (Bug Report)
    let mut bug_anchor = Rect::default();
    if state.category == Some(FeedbackCategory::BugReport) {
        let bug_lbl = ctx.text.layout("What type of bug are you experiencing?", &lbl_style);
        bug_anchor = rect(pad_x, y + bug_lbl.size.y + 6.0, inner_w, 38.0);
        let bug_val = state.bug_type.unwrap_or(BUG_TYPES[0]);
        let bug_val_l = ctx.text.layout(bug_val, &field_style);
        let bug_resp = ctx.interact(Id::new("fb_bug_btn"), bug_anchor, viewport, layer, Sense::Click);
        if bug_resp.hovered && (form_interactive || dropdown_open_at_start == Some(FeedbackDropdown::BugType)) {
            ctx.cursor = Cursor::Pointer;
        }
        if bug_resp.clicked && (form_interactive || dropdown_open_at_start == Some(FeedbackDropdown::BugType)) {
            toggled_trigger_this_frame = true;
            if dropdown_open_at_start == Some(FeedbackDropdown::BugType) {
                state.close_dropdown();
            } else {
                state.open_dropdown_menu(FeedbackDropdown::BugType, pointer);
            }
        }
        draw_dropdown_field(
            ctx,
            layer,
            viewport,
            pad_x,
            y,
            &bug_lbl,
            bug_anchor,
            &bug_val_l,
            true,
            state.open_dropdown == Some(FeedbackDropdown::BugType),
            tokens,
            focus_border,
        );
        y = bug_anchor.max.y + 14.0;
    }

    // 4. Conditional Feature dropdown (Bug Report & Feature Request, matching Raycast)
    let mut feat_anchor = Rect::default();
    if matches!(
        state.category,
        Some(FeedbackCategory::BugReport | FeedbackCategory::FeatureRequest)
    ) {
        let feat_lbl = ctx.text.layout("Feature", &lbl_style);
        feat_anchor = rect(pad_x, y + feat_lbl.size.y + 6.0, inner_w, 38.0);
        let feat_val = state.feature.unwrap_or("Select a Feature");
        let feat_val_l = ctx.text.layout(feat_val, &field_style);
        let feat_resp = ctx.interact(Id::new("fb_feat_btn"), feat_anchor, viewport, layer, Sense::Click);
        if feat_resp.hovered && (form_interactive || dropdown_open_at_start == Some(FeedbackDropdown::Feature)) {
            ctx.cursor = Cursor::Pointer;
        }
        if feat_resp.clicked && (form_interactive || dropdown_open_at_start == Some(FeedbackDropdown::Feature)) {
            toggled_trigger_this_frame = true;
            if dropdown_open_at_start == Some(FeedbackDropdown::Feature) {
                state.close_dropdown();
            } else {
                state.open_dropdown_menu(FeedbackDropdown::Feature, pointer);
            }
        }
        draw_dropdown_field(
            ctx,
            layer,
            viewport,
            pad_x,
            y,
            &feat_lbl,
            feat_anchor,
            &feat_val_l,
            state.feature.is_some(),
            state.open_dropdown == Some(FeedbackDropdown::Feature),
            tokens,
            focus_border,
        );
        y = feat_anchor.max.y + 14.0;
    }

    // 5. Description multiline box (clipped + scrollable + full caret)
    let desc_lbl = ctx.text.layout("Description", &lbl_style);
    let desc_h = 110.0;
    let desc_r = rect(pad_x, y + desc_lbl.size.y + 6.0, inner_w, desc_h);
    let desc_inner = rect(
        desc_r.min.x + 12.0,
        desc_r.min.y + 10.0,
        desc_r.width() - 24.0,
        desc_r.height() - 20.0,
    );
    let desc_resp = ctx.interact(Id::new("fb_desc_box"), desc_r, viewport, layer, Sense::Click);
    if desc_resp.hovered && form_interactive {
        ctx.cursor = Cursor::Text;
    }
    if desc_resp.clicked && form_interactive {
        state.desc_focused = true;
    }

    state.clamp_cursor();
    let desc_text_style = TextStyle::new(13.5)
        .weight(Weight::Medium)
        .wrap(desc_inner.width());
    let desc_disp = if state.description.is_empty() {
        "Please provide details about your feedback..."
    } else {
        &state.description
    };
    let desc_l = ctx.text.layout(desc_disp, &desc_text_style);
    let desc_max_scroll = (desc_l.size.y - desc_inner.height()).max(0.0);
    let mut wheel_consumed_by_desc = false;
    if form_interactive
        && desc_max_scroll > 0.5
        && ctx.input.scroll.y.abs() > 0.01
        && pointer.is_some_and(|pt| desc_r.contains(pt))
    {
        let next = (state.desc_scroll - ctx.input.scroll.y).clamp(0.0, desc_max_scroll);
        if (next - state.desc_scroll).abs() > 0.01 {
            state.desc_scroll = next;
            wheel_consumed_by_desc = true;
        }
    }
    state.desc_scroll = state.desc_scroll.clamp(0.0, desc_max_scroll);

    // Keep caret visible inside textarea
    let (cx_off, cy_off, ch) = if state.description.is_empty() {
        (0.0, 0.0, 17.0)
    } else {
        desc_l.caret(state.desc_cursor)
    };
    if state.desc_focused && state.open_dropdown.is_none() {
        if cy_off < state.desc_scroll {
            state.desc_scroll = cy_off;
        } else if cy_off + ch > state.desc_scroll + desc_inner.height() {
            state.desc_scroll = (cy_off + ch - desc_inner.height()).clamp(0.0, desc_max_scroll);
        }
    }

    let hint_text = if state.description.trim().len() < 4 {
        "Required. Please add a bit more detail..."
    } else {
        "Required"
    };
    let req_hint = ctx.text.layout(hint_text, &hint_style);
    let blink = ((ctx.time - caret_anchor) % 1.06) < 0.56;
    {
        let mut p = ctx.painter(layer, viewport);
        p.text(vec2(pad_x, y), &desc_lbl, tokens.text_secondary());
        p.fill(desc_r, Corner::Radius(8.0), tokens.card_fill());
        p.stroke(
            desc_r,
            Corner::Radius(8.0),
            1.0,
            if state.desc_focused && state.open_dropdown.is_none() {
                focus_border
            } else {
                tokens.border()
            },
        );
        p.text(vec2(pad_x, desc_r.max.y + 5.0), &req_hint, tokens.text_tertiary());
    }
    // Paint description text strictly clipped to desc_inner ∩ viewport
    let desc_clip = intersect_rect(desc_inner, viewport);
    if desc_clip.width() > 0.0 && desc_clip.height() > 0.0 {
        let mut p = ctx.painter(layer, desc_clip);
        let text_origin = vec2(desc_inner.min.x, desc_inner.min.y - state.desc_scroll);
        p.text(
            text_origin,
            &desc_l,
            if state.description.is_empty() {
                tokens.text_tertiary()
            } else {
                tokens.text_primary()
            },
        );
        if state.desc_focused && state.open_dropdown.is_none() && blink {
            p.fill(
                rect(text_origin.x + cx_off + 0.5, text_origin.y + cy_off + 1.0, 1.6, ch - 2.0),
                Corner::Radius(0.8),
                tokens.text_primary(),
            );
        }
    }
    ctx.request_repaint_after(Duration::from_millis(530));
    y = desc_r.max.y + 28.0;

    // 6. Attach Files header + `+` button + dropzone OR Raycast vertical file rows with radial spinner + trash
    let attach_lbl = ctx.text.layout("Attach Files", &lbl_style);
    let plus_r = rect(pad_x + inner_w - 24.0, y - 4.0, 24.0, 24.0);
    let plus_resp = ctx.interact(Id::new("fb_attach_plus"), plus_r, viewport, layer, Sense::Click);
    if plus_resp.hovered && form_interactive {
        ctx.cursor = Cursor::Pointer;
    }

    let files_snapshot = state.attached_files.lock().unwrap().clone();
    let mut open_picker = plus_resp.clicked && form_interactive;

    {
        let mut p = ctx.painter(layer, viewport);
        p.text(vec2(pad_x, y), &attach_lbl, tokens.text_secondary());
        p.fill(
            plus_r,
            Corner::Radius(6.0),
            if plus_resp.hovered && form_interactive {
                tokens.selection()
            } else {
                tokens.card_fill()
            },
        );
        p.stroke(plus_r, Corner::Radius(6.0), 0.9, tokens.border());
        p.icon(plus_r.center(), 12.5, Icon::Plus, tokens.text_primary());
    }

    let mut remove_idx: Option<usize> = None;
    let mut any_loading = false;
    let attach_body_y = y + attach_lbl.size.y + 8.0;

    if files_snapshot.is_empty() {
        let drop_r = rect(pad_x, attach_body_y, inner_w, 86.0);
        let drop_resp = ctx.interact(Id::new("fb_attach_drop"), drop_r, viewport, layer, Sense::Click);
        if drop_resp.hovered && form_interactive {
            ctx.cursor = Cursor::Pointer;
        }
        if drop_resp.clicked && form_interactive {
            open_picker = true;
        }
        let drop_t1 = ctx.text.layout(
            "Browse files, or drop them here",
            &TextStyle::new(13.0).weight(Weight::Medium),
        );
        let drop_t2 = ctx.text.layout(
            "Accepted file types: text, PDFs, images, and videos\nUp to 5 files, 20MB each",
            &TextStyle::new(11.5)
                .weight(Weight::Regular)
                .wrap(inner_w - 24.0)
                .align(TextAlign::Center),
        );
        let mut p = ctx.painter(layer, viewport);
        p.fill(
            drop_r,
            Corner::Radius(9.0),
            tokens.card_fill().fade(if drop_resp.hovered && form_interactive { 1.3 } else { 0.85 }),
        );
        draw_dashed_rect(&mut p, drop_r, tokens.border());
        p.text(
            vec2(drop_r.center().x - drop_t1.size.x * 0.5, drop_r.min.y + 18.0),
            &drop_t1,
            tokens.text_primary(),
        );
        p.text(
            vec2(drop_r.center().x - drop_t2.size.x * 0.5, drop_r.min.y + 39.0),
            &drop_t2,
            tokens.text_tertiary(),
        );
        y = drop_r.max.y + 16.0;
    } else {
        // Raycast-style vertical file list: filename on left, radial spinner (if loading) + trash icon on right
        let row_h = 32.0;
        let mut ry = attach_body_y;
        for (idx, file) in files_snapshot.iter().enumerate() {
            if !file.ready {
                any_loading = true;
            }
            let row_r = rect(pad_x, ry, inner_w, row_h);
            let trash_r = rect(row_r.max.x - 26.0, row_r.center().y - 12.0, 24.0, 24.0);
            let rm_resp = ctx.interact(Id::new(("fb_rm_file", idx)), trash_r, viewport, layer, Sense::Click);
            if rm_resp.hovered && form_interactive {
                ctx.cursor = Cursor::Pointer;
            }
            if rm_resp.clicked && form_interactive {
                remove_idx = Some(idx);
            }
            let fname = Path::new(&file.path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&file.path);
            let max_chars = if file.ready { 46 } else { 42 };
            let short: String = if fname.chars().count() > max_chars {
                format!("{}…", fname.chars().take(max_chars - 1).collect::<String>())
            } else {
                fname.to_string()
            };
            let name_l = ctx.text.layout(&short, &TextStyle::new(13.5).weight(Weight::Medium));
            let now = ctx.time;
            let mut p = ctx.painter(layer, viewport);
            p.text(
                vec2(row_r.min.x, row_r.center().y - name_l.size.y * 0.5),
                &name_l,
                tokens.text_primary(),
            );
            if !file.ready {
                let spin_c = vec2(trash_r.min.x - 14.0, row_r.center().y);
                draw_radial_spinner(&mut p, spin_c, 6.5, now, tokens.text_secondary());
            }
            if rm_resp.hovered && form_interactive {
                p.fill(trash_r, Corner::Radius(6.0), tokens.row_hover());
            }
            p.icon(
                trash_r.center(),
                14.5,
                Icon::Trash,
                if rm_resp.hovered && form_interactive {
                    Color::hex(0xF87171)
                } else {
                    tokens.text_secondary()
                },
            );
            ry += row_h;
        }
        y = ry + 10.0;
    }

    if any_loading {
        ctx.request_repaint();
    }

    if open_picker {
        #[cfg(windows)]
        {
            let files_ref = state.attached_files.clone();
            let dialog_flag = state.file_dialog_open.clone();
            let waker_ref = waker_slot.clone();
            dialog_flag.store(true, Ordering::Release);
            crate::platform::win32::pick_feedback_files_dialog(move |picked| {
                let mut added: Vec<(String, u64)> = Vec::new();
                {
                    let mut g = files_ref.lock().unwrap();
                    for p in picked {
                        let size = std::fs::metadata(&p)
                            .ok()
                            .filter(|m| m.is_file() && m.len() <= MAX_FILE_BYTES)
                            .map(|m| m.len());
                        if let Some(sz) = size
                            && g.len() < MAX_ATTACHED_FILES
                            && !g.iter().any(|f| f.path == p)
                        {
                            g.push(AttachedFile {
                                path: p.clone(),
                                ready: false,
                            });
                            added.push((p, sz));
                        }
                    }
                }
                for (p, sz) in added {
                    spawn_file_loader(files_ref.clone(), p, sz, waker_ref.clone());
                }
                dialog_flag.store(false, Ordering::Release);
                if let Some(w) = waker_ref.lock().unwrap().as_ref() {
                    w.wake();
                }
            });
        }
        #[cfg(not(windows))]
        let _ = waker_slot;
    }

    if let Some(i) = remove_idx {
        let mut g = state.attached_files.lock().unwrap();
        if i < g.len() {
            g.remove(i);
        }
    }

    // 7. Include Atlas Logs toggle row (real rust-glass Liquid Glass Toggle, clipped above footer)
    let logs_r = rect(pad_x, y, inner_w, 34.0);
    let logs_l = ctx.text.layout("Include Atlas Logs", &TextStyle::new(13.5).weight(Weight::Medium));
    let toggle_scale = 0.84;
    let toggle_w = 60.0 * toggle_scale;
    let toggle_h = 27.0 * toggle_scale + 4.0;
    let toggle_box = rect(
        logs_r.max.x - toggle_w,
        logs_r.center().y - toggle_h * 0.5,
        toggle_w,
        toggle_h,
    );
    let logs_label_r = rect(
        logs_r.min.x,
        logs_r.min.y,
        (inner_w - toggle_w - 8.0).max(0.0),
        logs_r.height(),
    );
    let tog_lbl_resp = ctx.interact(Id::new("fb_logs_lbl"), logs_label_r, viewport, layer, Sense::Click);
    if tog_lbl_resp.hovered && form_interactive {
        ctx.cursor = Cursor::Pointer;
    }
    if tog_lbl_resp.clicked && form_interactive {
        state.include_logs = !state.include_logs;
    }
    {
        let mut p = ctx.painter(layer, viewport);
        let ic_r = rect(logs_r.min.x, logs_r.center().y - 11.0, 22.0, 22.0);
        p.fill(ic_r, Corner::Radius(6.0), tokens.control_surface());
        p.stroke(ic_r, Corner::Radius(6.0), 0.8, tokens.border());
        p.icon(ic_r.center(), 13.0, Icon::Layers, tokens.text_primary());
        p.text(
            vec2(ic_r.max.x + 10.0, logs_r.center().y - logs_l.size.y * 0.5),
            &logs_l,
            tokens.text_primary(),
        );
    }
    {
        let prev_logs = state.include_logs;
        let mut tog_val = state.include_logs;
        let mut ui = Ui::new(ctx, layer, Id::new("fb_logs_ui"), toggle_box);
        ui.clip = viewport;
        ui.add(Toggle::new(&mut tog_val).tint(Color::hex(0x0A84FF)).scale(toggle_scale));
        if form_interactive && tog_val != prev_logs {
            state.include_logs = tog_val;
        }
    }

    // Update form scroll range & smooth damping
    let total_content_h = (logs_r.max.y + scroll) + 20.0;
    let max_scroll = (total_content_h - viewport.height()).max(0.0);
    if form_interactive
        && !wheel_consumed_by_desc
        && max_scroll > 0.5
        && ctx.input.scroll.y.abs() > 0.01
        && pointer.is_some_and(|pt| viewport.contains(pt))
    {
        state.scroll_target = (state.scroll_target - ctx.input.scroll.y).clamp(0.0, max_scroll);
    }
    state.scroll_target = state.scroll_target.clamp(0.0, max_scroll);
    let sdiff = state.scroll_target - state.scroll_y;
    if sdiff.abs() > 0.3 {
        let k = 1.0 - (-ctx.dt * 24.0).exp();
        state.scroll_y += sdiff * k;
        ctx.request_repaint();
    } else {
        state.scroll_y = state.scroll_target;
    }

    // Sleek overlay scrollbar when form overflows viewport
    if max_scroll > 1.0 {
        let track_top = 46.0;
        let track_h = (viewport.height() - track_top - 10.0).max(24.0);
        let thumb_h = (track_h * (viewport.height() / total_content_h)).clamp(28.0, track_h);
        let frac = (state.scroll_y / max_scroll).clamp(0.0, 1.0);
        let thumb_y = track_top + (track_h - thumb_h) * frac;
        let thumb_r = rect(screen.max.x - 7.0, thumb_y, 3.5, thumb_h);
        let mut p = ctx.painter(bar_layer, viewport);
        p.fill(thumb_r, Corner::Capsule, tokens.text_tertiary().fade(0.45));
    }

    // 8. Pinned Top-Right (`—` & `×`) + Pinned Bottom Footer Bar (`Cancel [Esc]` | `Submit Feedback [Ctrl ↵]`)
    let can_sub = state.can_submit();
    let cancel_l = ctx.text.layout("Cancel", &TextStyle::new(13.0).weight(Weight::Medium));
    let esc_l = ctx.text.layout("Esc", &TextStyle::new(10.5).weight(Weight::Medium));
    let submit_l = ctx.text.layout("Submit Feedback", &TextStyle::new(13.0).weight(Weight::Medium));
    let ctrl_l = ctx.text.layout("Ctrl", &TextStyle::new(10.5).weight(Weight::Medium));

    let submit_w = submit_l.size.x + 76.0;
    let submit_r = rect(screen.max.x - pad_x - submit_w, footer_y + 11.0, submit_w, 34.0);
    let cancel_w = cancel_l.size.x + 44.0;
    let cancel_r = rect(submit_r.min.x - 10.0 - cancel_w, footer_y + 11.0, cancel_w, 34.0);

    let cancel_resp = ctx.interact(Id::new("fb_cancel_btn"), cancel_r, screen, bar_layer, Sense::Click);
    let submit_resp = ctx.interact(Id::new("fb_submit_btn"), submit_r, screen, bar_layer, Sense::Click);
    if (cancel_resp.hovered || (submit_resp.hovered && can_sub)) && form_interactive {
        ctx.cursor = Cursor::Pointer;
    }
    {
        let mut p = ctx.painter(bar_layer, screen);
        // Top-right Minimize (`—`) & Close (`×`) buttons
        if min_resp.hovered && form_interactive {
            p.fill(min_r, Corner::Radius(7.0), tokens.row_hover());
        }
        p.line(
            vec2(min_r.center().x - 5.0, min_r.center().y),
            vec2(min_r.center().x + 5.0, min_r.center().y),
            1.4,
            tokens.text_secondary(),
        );
        if close_resp.hovered && form_interactive {
            p.fill(close_r, Corner::Radius(7.0), tokens.row_hover());
        }
        p.icon(close_r.center(), 14.0, Icon::Close, tokens.text_secondary());

        // Footer separator & controls
        p.line(vec2(0.0, footer_y), vec2(screen.width(), footer_y), 1.0, tokens.separator());
        if cancel_resp.hovered && form_interactive {
            p.fill(cancel_r, Corner::Radius(8.0), tokens.row_hover());
        }
        p.text(
            vec2(cancel_r.min.x + 8.0, cancel_r.center().y - cancel_l.size.y * 0.5),
            &cancel_l,
            tokens.text_primary(),
        );
        let esc_r = rect(cancel_r.max.x - 32.0, cancel_r.center().y - 10.0, 26.0, 20.0);
        p.fill(esc_r, tokens.keycap_corner(), tokens.control_surface());
        p.stroke(esc_r, tokens.keycap_corner(), 0.85, tokens.border());
        p.text_centered(esc_r, &esc_l, tokens.text_secondary(), 1.0);

        // Raycast neutral glass Submit Feedback pill
        let sub_bg = if can_sub {
            if submit_resp.hovered && form_interactive {
                if dark { Color::white(0.16) } else { Color::black(0.12) }
            } else if dark {
                Color::white(0.10)
            } else {
                Color::black(0.07)
            }
        } else {
            tokens.card_fill().fade(0.75)
        };
        let sub_ink = if can_sub { tokens.text_primary() } else { tokens.text_tertiary() };
        p.fill(submit_r, Corner::Radius(8.0), sub_bg);
        p.stroke(
            submit_r,
            Corner::Radius(8.0),
            0.9,
            tokens.border().fade(if can_sub { 1.0 } else { 0.5 }),
        );
        p.text(
            vec2(submit_r.min.x + 12.0, submit_r.center().y - submit_l.size.y * 0.5),
            &submit_l,
            sub_ink,
        );
        let ret_r = rect(submit_r.max.x - 28.0, submit_r.center().y - 10.0, 20.0, 20.0);
        let ctrl_r = rect(ret_r.min.x - 31.0, submit_r.center().y - 10.0, 27.0, 20.0);
        let cap_bg = tokens.control_surface().fade(if can_sub { 1.0 } else { 0.45 });
        let cap_border = tokens.border().fade(if can_sub { 0.9 } else { 0.4 });
        let cap_ink = if can_sub {
            tokens.text_secondary()
        } else {
            tokens.text_tertiary().fade(0.7)
        };
        p.fill(ctrl_r, tokens.keycap_corner(), cap_bg);
        p.stroke(ctrl_r, tokens.keycap_corner(), 0.8, cap_border);
        p.text_centered(ctrl_r, &ctrl_l, cap_ink, 1.0);
        p.fill(ret_r, tokens.keycap_corner(), cap_bg);
        p.stroke(ret_r, tokens.keycap_corner(), 0.8, cap_border);
        let rc = ret_r.center();
        let sw = 1.25;
        p.line(vec2(rc.x + 3.0, rc.y - 2.6), vec2(rc.x + 3.0, rc.y + 1.2), sw, cap_ink);
        p.line(vec2(rc.x + 3.0, rc.y + 1.2), vec2(rc.x - 3.3, rc.y + 1.2), sw, cap_ink);
        p.line(vec2(rc.x - 3.3, rc.y + 1.2), vec2(rc.x - 1.0, rc.y - 1.0), sw, cap_ink);
        p.line(vec2(rc.x - 3.3, rc.y + 1.2), vec2(rc.x - 1.0, rc.y + 3.4), sw, cap_ink);
    }

    if cancel_resp.clicked && form_interactive {
        return FeedbackOutcome::Cancel;
    }
    if submit_resp.clicked && can_sub && form_interactive {
        return FeedbackOutcome::Submit(state.build_github_issue_url());
    }

    // 9. Searchable Dropdown Popover Overlay (single active highlight, blinking caret, scrollable, click-outside dismiss)
    if let Some(dd) = state.open_dropdown {
        let anchor = match dd {
            FeedbackDropdown::Category => cat_r,
            FeedbackDropdown::BugType => bug_anchor,
            FeedbackDropdown::Feature => feat_anchor,
        };
        let pop_layer = ctx.layer(Id::new("fb_dropdown_pop"), Order::Popup);
        let items = filtered_dropdown_items(state, dd);
        if state.dropdown_selected >= items.len() {
            state.dropdown_selected = items.len().saturating_sub(1);
        }

        let row_h = 34.0;
        let search_h = 38.0;
        let hdr_h = 26.0;
        let total_list_h = (items.len().max(1) as f32) * row_h;
        let list_h = total_list_h.clamp(row_h, 204.0);
        let pop_h = search_h + hdr_h + list_h + 10.0;
        let mut pop_y = anchor.max.y + 6.0;
        if pop_y + pop_h > screen.max.y - 12.0 {
            pop_y = (anchor.min.y - pop_h - 6.0).max(12.0);
        }
        let pop_r = rect(anchor.min.x, pop_y, anchor.width(), pop_h);

        // Close when clicking outside popover and trigger
        if dropdown_open_at_start == Some(dd)
            && !toggled_trigger_this_frame
            && ctx.input.pressed
            && pointer.is_some_and(|pt| !pop_r.contains(pt) && !anchor.contains(pt))
        {
            state.close_dropdown();
            return FeedbackOutcome::None;
        }

        // Arm mouse hover only after real pointer movement so keyboard/open selection stays exact
        if let Some(pt) = pointer {
            let moved = state
                .dropdown_last_pointer
                .map(|last| (pt - last).length() > 1.5)
                .unwrap_or(true);
            if moved {
                state.dropdown_hover_armed = true;
                state.dropdown_last_pointer = Some(pt);
            }
        }

        // Scroll inside dropdown popover when items overflow (e.g. Feature list)
        let dd_max_scroll = (total_list_h - list_h).max(0.0);
        if dd_max_scroll > 0.5
            && ctx.input.scroll.y.abs() > 0.01
            && pointer.is_some_and(|pt| pop_r.contains(pt))
        {
            state.dropdown_scroll = (state.dropdown_scroll - ctx.input.scroll.y).clamp(0.0, dd_max_scroll);
        }
        state.dropdown_scroll = state.dropdown_scroll.clamp(0.0, dd_max_scroll);

        let mut g = Glass::new(pop_r, Corner::Radius(10.0), tokens.floating_glass());
        g.darkness = if dark { 1.0 } else { 0.0 };
        ctx.prepare_glass(Id::new("glass_fb_dd"), &mut g, false);

        let search_disp = if state.dropdown_search.is_empty() {
            "Search..."
        } else {
            &state.dropdown_search
        };
        let search_l = ctx.text.layout(search_disp, &TextStyle::new(13.0).weight(Weight::Medium));
        let hdr_text = match dd {
            FeedbackDropdown::Category => "Select a Category",
            FeedbackDropdown::BugType => "Select Bug Type",
            FeedbackDropdown::Feature => "Select a Feature",
        };
        let hdr_l = ctx.text.layout(hdr_text, &TextStyle::new(12.0).weight(Weight::Medium));
        let item_layouts: Vec<_> = items
            .iter()
            .map(|s| ctx.text.layout(s, &TextStyle::new(13.5).weight(Weight::Medium)))
            .collect();

        let list_clip = rect(
            pop_r.min.x + 2.0,
            pop_r.min.y + search_h + hdr_h + 2.0,
            pop_r.width() - 4.0,
            list_h + 4.0,
        );
        let list_top = pop_r.min.y + search_h + hdr_h + 4.0 - state.dropdown_scroll;

        let mut picked: Option<&'static str> = None;
        let mut row_rects = Vec::with_capacity(items.len());
        for (i, _) in items.iter().enumerate() {
            let rr = rect(pop_r.min.x + 6.0, list_top + i as f32 * row_h, pop_r.width() - 12.0, row_h);
            row_rects.push(rr);
            if rr.max.y < list_clip.min.y || rr.min.y > list_clip.max.y {
                continue;
            }
            let resp = ctx.interact(Id::new(("fb_dd_row", i)), rr, list_clip, pop_layer, Sense::Click);
            if resp.hovered {
                ctx.cursor = Cursor::Pointer;
                if state.dropdown_hover_armed {
                    state.dropdown_selected = i;
                }
            }
            if resp.clicked {
                picked = Some(items[i]);
            }
        }

        {
            let mut p = ctx.painter(pop_layer, screen);
            p.glass(&g);
            p.fill(
                pop_r,
                Corner::Radius(10.0),
                if dark { Color::rgba(0.11, 0.12, 0.13, 0.94) } else { Color::white(0.95) },
            );
            p.stroke(pop_r, Corner::Radius(10.0), 1.0, tokens.border());
            let sx = pop_r.min.x + 14.0;
            let sy = pop_r.min.y + search_h * 0.5 - search_l.size.y * 0.5;
            p.text(
                vec2(sx, sy),
                &search_l,
                if state.dropdown_search.is_empty() {
                    tokens.text_tertiary()
                } else {
                    tokens.text_primary()
                },
            );
            if blink {
                let caret_x = if state.dropdown_search.is_empty() {
                    sx - 0.5
                } else {
                    sx + search_l.size.x + 1.0
                };
                p.fill(
                    rect(caret_x, sy + 1.0, 1.5, search_l.size.y - 2.0),
                    Corner::Radius(0.75),
                    tokens.text_primary(),
                );
            }
            p.line(
                vec2(pop_r.min.x, pop_r.min.y + search_h),
                vec2(pop_r.max.x, pop_r.min.y + search_h),
                1.0,
                tokens.separator(),
            );
            p.text(
                vec2(pop_r.min.x + 14.0, pop_r.min.y + search_h + 8.0),
                &hdr_l,
                tokens.text_tertiary(),
            );
        }
        let empty_l = items
            .is_empty()
            .then(|| ctx.text.layout("No matches", &TextStyle::new(13.0).weight(Weight::Medium)));
        {
            let mut p = ctx.painter(pop_layer, list_clip);
            if let Some(empty_l) = &empty_l {
                p.text(
                    vec2(list_clip.min.x + 14.0, list_clip.min.y + 10.0),
                    empty_l,
                    tokens.text_tertiary(),
                );
            } else {
                for (i, (rr, il)) in row_rects.iter().zip(&item_layouts).enumerate() {
                    if rr.max.y < list_clip.min.y || rr.min.y > list_clip.max.y {
                        continue;
                    }
                    if i == state.dropdown_selected {
                        p.fill(*rr, Corner::Radius(7.0), tokens.selection());
                    }
                    p.text(
                        vec2(rr.min.x + 10.0, rr.center().y - il.size.y * 0.5),
                        il,
                        tokens.text_primary(),
                    );
                }
            }
        }
        if let Some(choice) = picked {
            apply_dropdown_choice(state, dd, choice);
        }
    }

    FeedbackOutcome::None
}

/// Draws a crisp 8-spoke Raycast/macOS radial spinner.
fn draw_radial_spinner(p: &mut rust_glass::Painter, center: Vec2, radius: f32, time: f64, color: Color) {
    let spokes = 8usize;
    let phase = ((time * 9.0) as usize) % spokes;
    for i in 0..spokes {
        let ang = (i as f32 / spokes as f32) * std::f32::consts::TAU;
        let dist = (spokes + phase - i) % spokes;
        let alpha = (1.0 - dist as f32 / spokes as f32).clamp(0.18, 1.0);
        let dir = vec2(ang.cos(), ang.sin());
        let p0 = center + dir * (radius * 0.45);
        let p1 = center + dir * radius;
        p.line(p0, p1, 1.45, color.fade(alpha));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_dropdown_field(
    ctx: &mut Context,
    layer: usize,
    clip: Rect,
    pad_x: f32,
    y: f32,
    lbl: &Rc<TextLayout>,
    field_r: Rect,
    val_l: &Rc<TextLayout>,
    has_value: bool,
    is_open: bool,
    tokens: PaletteTokens,
    focus_border: Color,
) {
    let mut p = ctx.painter(layer, clip);
    p.text(vec2(pad_x, y), lbl, tokens.text_secondary());
    p.fill(field_r, Corner::Radius(8.0), tokens.card_fill());
    p.stroke(
        field_r,
        Corner::Radius(8.0),
        1.0,
        if is_open { focus_border } else { tokens.border() },
    );
    p.text(
        vec2(field_r.min.x + 12.0, field_r.center().y - val_l.size.y * 0.5),
        val_l,
        if has_value {
            tokens.text_primary()
        } else {
            tokens.text_secondary()
        },
    );
    let chx = field_r.max.x - 16.0;
    let chy = field_r.center().y;
    let dy = if is_open { -2.0 } else { 2.0 };
    p.line(vec2(chx - 4.0, chy - dy), vec2(chx, chy + dy), 1.4, tokens.text_secondary());
    p.line(vec2(chx, chy + dy), vec2(chx + 4.0, chy - dy), 1.4, tokens.text_secondary());
}

fn filtered_dropdown_items(state: &FeedbackState, dd: FeedbackDropdown) -> Vec<&'static str> {
    let q = state.dropdown_search.trim();
    let all: Vec<&'static str> = match dd {
        FeedbackDropdown::Category => FeedbackCategory::ALL.iter().map(|c| c.label()).collect(),
        FeedbackDropdown::BugType => BUG_TYPES.to_vec(),
        FeedbackDropdown::Feature => FEATURE_AREAS.to_vec(),
    };
    if q.is_empty() {
        all
    } else {
        all.into_iter()
            .filter(|item| fuzzy_score(q, item).is_some())
            .collect()
    }
}

fn ensure_dropdown_row_visible(state: &mut FeedbackState, count: usize) {
    let row_h = 34.0;
    let total_h = (count.max(1) as f32) * row_h;
    let list_h = total_h.clamp(row_h, 204.0);
    let max_scroll = (total_h - list_h).max(0.0);
    let top = state.dropdown_selected as f32 * row_h;
    let bot = top + row_h;
    if top < state.dropdown_scroll {
        state.dropdown_scroll = top;
    } else if bot > state.dropdown_scroll + list_h {
        state.dropdown_scroll = (bot - list_h).clamp(0.0, max_scroll);
    }
}

fn apply_dropdown_choice(state: &mut FeedbackState, dd: FeedbackDropdown, choice: &'static str) {
    match dd {
        FeedbackDropdown::Category => {
            state.category = FeedbackCategory::ALL.iter().copied().find(|c| c.label() == choice);
        }
        FeedbackDropdown::BugType => {
            state.bug_type = Some(choice);
        }
        FeedbackDropdown::Feature => {
            state.feature = Some(choice);
        }
    }
    state.close_dropdown();
}

fn prev_word_boundary(s: &str, cursor: usize) -> usize {
    let mut i = cursor.min(s.len());
    while i > 0 {
        if let Some((idx, ch)) = s[..i].char_indices().next_back()
            && ch.is_whitespace()
        {
            i = idx;
        } else {
            break;
        }
    }
    while i > 0 {
        if let Some((idx, ch)) = s[..i].char_indices().next_back()
            && !ch.is_whitespace()
        {
            i = idx;
        } else {
            break;
        }
    }
    i
}

fn intersect_rect(a: Rect, b: Rect) -> Rect {
    let min_x = a.min.x.max(b.min.x);
    let min_y = a.min.y.max(b.min.y);
    let max_x = a.max.x.min(b.max.x);
    let max_y = a.max.y.min(b.max.y);
    if max_x <= min_x || max_y <= min_y {
        Rect::default()
    } else {
        rect(min_x, min_y, max_x - min_x, max_y - min_y)
    }
}

fn draw_dashed_rect(p: &mut rust_glass::Painter, r: Rect, col: Color) {
    let dash = 6.0;
    let gap = 4.0;
    let inset = 6.0;
    let mut x = r.min.x + inset;
    while x < r.max.x - inset {
        let x2 = (x + dash).min(r.max.x - inset);
        p.line(vec2(x, r.min.y), vec2(x2, r.min.y), 1.0, col);
        p.line(vec2(x, r.max.y), vec2(x2, r.max.y), 1.0, col);
        x += dash + gap;
    }
    let mut y = r.min.y + inset;
    while y < r.max.y - inset {
        let y2 = (y + dash).min(r.max.y - inset);
        p.line(vec2(r.min.x, y), vec2(r.min.x, y2), 1.0, col);
        p.line(vec2(r.max.x, y), vec2(r.max.x, y2), 1.0, col);
        y += dash + gap;
    }
    p.line(vec2(r.min.x + 2.0, r.min.y + 2.0), vec2(r.min.x + inset - 1.0, r.min.y), 1.0, col);
    p.line(vec2(r.max.x - 2.0, r.min.y + 2.0), vec2(r.max.x - inset + 1.0, r.min.y), 1.0, col);
    p.line(vec2(r.min.x + 2.0, r.max.y - 2.0), vec2(r.min.x + inset - 1.0, r.max.y), 1.0, col);
    p.line(vec2(r.max.x - 2.0, r.max.y - 2.0), vec2(r.max.x - inset + 1.0, r.max.y), 1.0, col);
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
