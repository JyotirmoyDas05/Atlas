//! Raycast-style "Search Emoji & Symbols" 8-column grid UI, cycling geometric skeleton loader
//! for Natural Language Smart Search, Skin Tone selector, and `Edit Custom Keywords` sub-view.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::prelude::*;

#[cfg(windows)]
use crate::platform::emoji_render::EmojiRasterCache;
use crate::services::emoji::{EmojiCategory, EmojiSection, EmojiStore, SkinTone};
use crate::theme::{BOTTOM_BAR_HEIGHT, HEADER_HEIGHT, PaletteTokens};

pub const DEFAULT_GRID_COLS: usize = 8;
const GRID_PAD_X: f32 = 16.0;
const GRID_GAP: f32 = 8.0;
const TILE_H: f32 = 82.0;
const SECTION_HDR_H: f32 = 30.0;
const SECTION_GAP: f32 = 10.0;

#[derive(Clone, Debug)]
pub struct EmojiPickerState {
    pub cols: usize,
    pub smart_enabled: bool,
    pub filter: EmojiCategory,
    pub sections: Vec<EmojiSection>,
    pub selected_sec: usize,
    pub selected_idx: usize,
    pub scroll_y: f32,
    pub scroll_target: f32,
    pub last_query: String,
    pub last_filter: Option<EmojiCategory>,
    pub dirty: bool,
    /// Smart (natural language) search state + cycling skeleton thinking window
    pub smart_forced: bool,
    pub smart_thinking_until: Option<Instant>,
    pub smart_results_ready: bool,
    pub smart_cached_query: String,
    pub smart_results: Vec<usize>,
    /// Inline `Edit Custom Keywords` sub-view (`Ctrl+E`)
    pub editing_keywords_for: Option<usize>,
    pub keywords_buf: String,
    pub keywords_cursor: usize,
    /// Inline `Skin Tone Variant` modal (`Ctrl+T`)
    pub skin_tone_for: Option<usize>,
    pub skin_tone_selected: usize,
}

impl Default for EmojiPickerState {
    fn default() -> Self {
        Self {
            cols: DEFAULT_GRID_COLS,
            smart_enabled: true,
            filter: EmojiCategory::All,
            sections: Vec::new(),
            selected_sec: 0,
            selected_idx: 0,
            scroll_y: 0.0,
            scroll_target: 0.0,
            last_query: String::new(),
            last_filter: None,
            dirty: false,
            smart_forced: false,
            smart_thinking_until: None,
            smart_results_ready: false,
            smart_cached_query: String::new(),
            smart_results: Vec::new(),
            editing_keywords_for: None,
            keywords_buf: String::new(),
            keywords_cursor: 0,
            skin_tone_for: None,
            skin_tone_selected: 0,
        }
    }
}

impl EmojiPickerState {
    pub fn reset_view(&mut self) {
        self.selected_sec = 0;
        self.selected_idx = 0;
        self.scroll_y = 0.0;
        self.scroll_target = 0.0;
        self.smart_forced = false;
        self.smart_thinking_until = None;
        self.smart_results_ready = false;
        self.smart_cached_query.clear();
        self.smart_results.clear();
        self.editing_keywords_for = None;
        self.skin_tone_for = None;
        self.dirty = true;
    }

    pub fn is_subview_open(&self) -> bool {
        self.editing_keywords_for.is_some() || self.skin_tone_for.is_some()
    }

    pub fn is_thinking(&self) -> bool {
        self.smart_thinking_until
            .is_some_and(|until| Instant::now() < until)
    }

    pub fn selected_item_idx(&self) -> Option<usize> {
        self.sections
            .get(self.selected_sec)
            .and_then(|s| s.items.get(self.selected_idx))
            .copied()
    }

    pub fn trigger_smart_search(&mut self, query: &str, store: &EmojiStore) {
        let q = query.trim();
        if q.is_empty() {
            return;
        }
        self.smart_forced = true;
        self.smart_cached_query = q.to_string();
        self.smart_results = store.search_smart(q, self.filter);
        self.smart_results_ready = false;
        // Brief silky skeleton showcase (320ms) matching Raycast's thinking feedback
        self.smart_thinking_until = Some(Instant::now() + Duration::from_millis(320));
        self.dirty = true;
    }

    pub fn open_keywords_editor(&mut self, store: &EmojiStore) {
        if let Some(idx) = self.selected_item_idx() {
            self.keywords_buf = store.custom_keywords_string(idx);
            self.keywords_cursor = self.keywords_buf.len();
            self.editing_keywords_for = Some(idx);
            self.skin_tone_for = None;
        }
    }

    pub fn open_skin_tone_picker(&mut self, store: &EmojiStore, default_tone: SkinTone) -> bool {
        if let Some(idx) = self.selected_item_idx()
            && store.get(idx).is_some_and(|it| it.has_skin_tones)
        {
            self.skin_tone_for = Some(idx);
            self.skin_tone_selected = default_tone as usize;
            self.editing_keywords_for = None;
            return true;
        }
        false
    }

    pub fn rebuild_if_needed(&mut self, query: &str, store: &EmojiStore) {
        let now = Instant::now();
        // Transition from skeleton thinking -> smart results once timer finishes
        if let Some(until) = self.smart_thinking_until
            && now >= until
        {
            self.smart_thinking_until = None;
            self.smart_results_ready = true;
            self.dirty = true;
        }

        let query_changed = self.last_query != query || self.last_filter != Some(self.filter);
        if !query_changed && !self.dirty {
            return;
        }
        if query_changed {
            self.last_query = query.to_string();
            self.last_filter = Some(self.filter);
            self.smart_forced = false;
            self.smart_thinking_until = None;
            self.smart_results_ready = false;
            self.smart_results.clear();
            self.selected_sec = 0;
            self.selected_idx = 0;
            self.scroll_target = 0.0;
        }
        self.dirty = false;

        let trimmed = query.trim();
        if trimmed.is_empty() {
            self.sections = store.browse_sections(self.filter);
            self.clamp_selection();
            return;
        }

        let std_hits = store.search_standard(trimmed, self.filter);

        // Auto-trigger natural language Smart Search when lexical search comes up empty or sparse on phrases
        if query_changed
            && self.smart_enabled
            && EmojiStore::should_auto_smart_search(trimmed, std_hits.len())
        {
            self.smart_cached_query = trimmed.to_string();
            self.smart_results = store.search_smart(trimmed, self.filter);
            if !self.smart_results.is_empty() {
                self.smart_thinking_until = Some(now + Duration::from_millis(340));
                self.smart_results_ready = false;
            }
        }

        let mut secs = Vec::new();
        if !self.smart_forced && !std_hits.is_empty() {
            secs.push(EmojiSection {
                title: "Results".into(),
                is_smart: false,
                items: std_hits,
            });
        }

        if self.smart_results_ready && !self.smart_results.is_empty() {
            // Avoid duplicating exact items already shown in top standard Results
            let existing: std::collections::HashSet<usize> = secs
                .iter()
                .flat_map(|s| s.items.iter().copied())
                .collect();
            let filtered_smart: Vec<usize> = self
                .smart_results
                .iter()
                .copied()
                .filter(|id| self.smart_forced || !existing.contains(id))
                .collect();
            if !filtered_smart.is_empty() {
                secs.push(EmojiSection {
                    title: "Smart Suggestions".into(),
                    is_smart: true,
                    items: filtered_smart,
                });
            }
        }

        self.sections = secs;
        self.clamp_selection();
    }

    fn clamp_selection(&mut self) {
        if self.sections.is_empty() {
            self.selected_sec = 0;
            self.selected_idx = 0;
            return;
        }
        if self.selected_sec >= self.sections.len() {
            self.selected_sec = self.sections.len() - 1;
        }
        let len = self.sections[self.selected_sec].items.len();
        if len == 0 {
            self.selected_idx = 0;
        } else if self.selected_idx >= len {
            self.selected_idx = len - 1;
        }
    }

    pub fn move_selection(&mut self, key: Key, view_h: f32) -> bool {
        if self.sections.is_empty() {
            return false;
        }
        let cur_len = self.sections[self.selected_sec].items.len();
        if cur_len == 0 {
            return false;
        }
        let cols = self.cols.clamp(6, 10);
        match key {
            Key::Right => {
                if self.selected_idx + 1 < cur_len {
                    self.selected_idx += 1;
                } else if self.selected_sec + 1 < self.sections.len() {
                    self.selected_sec += 1;
                    self.selected_idx = 0;
                }
            }
            Key::Left => {
                if self.selected_idx > 0 {
                    self.selected_idx -= 1;
                } else if self.selected_sec > 0 {
                    self.selected_sec -= 1;
                    self.selected_idx = self.sections[self.selected_sec].items.len().saturating_sub(1);
                }
            }
            Key::Down => {
                let col = self.selected_idx % cols;
                let next_row_idx = self.selected_idx + cols;
                if next_row_idx < cur_len {
                    self.selected_idx = next_row_idx;
                } else {
                    let cur_row = self.selected_idx / cols;
                    let last_row = (cur_len - 1) / cols;
                    if cur_row < last_row {
                        self.selected_idx = cur_len - 1;
                    } else if self.selected_sec + 1 < self.sections.len() {
                        self.selected_sec += 1;
                        let next_len = self.sections[self.selected_sec].items.len();
                        self.selected_idx = col.min(next_len.saturating_sub(1));
                    }
                }
            }
            Key::Up => {
                let col = self.selected_idx % cols;
                if self.selected_idx >= cols {
                    self.selected_idx -= cols;
                } else if self.selected_sec > 0 {
                    self.selected_sec -= 1;
                    let prev_len = self.sections[self.selected_sec].items.len();
                    let last_row_start = ((prev_len - 1) / cols) * cols;
                    self.selected_idx = (last_row_start + col).min(prev_len - 1);
                }
            }
            Key::Home => {
                self.selected_sec = 0;
                self.selected_idx = 0;
            }
            Key::End => {
                self.selected_sec = self.sections.len() - 1;
                self.selected_idx = self.sections[self.selected_sec].items.len().saturating_sub(1);
            }
            Key::PageDown => {
                for _ in 0..3 {
                    self.move_selection(Key::Down, view_h);
                }
                return true;
            }
            Key::PageUp => {
                for _ in 0..3 {
                    self.move_selection(Key::Up, view_h);
                }
                return true;
            }
            _ => return false,
        }
        self.ensure_selected_visible(view_h);
        true
    }

    pub fn ensure_selected_visible(&mut self, view_h: f32) {
        let Some((top, bot)) = self.selected_tile_y_range() else {
            return;
        };
        let pad = 12.0;
        if top < self.scroll_target + pad {
            self.scroll_target = (top - SECTION_HDR_H - pad).max(0.0);
        } else if bot > self.scroll_target + view_h - pad {
            self.scroll_target = (bot - view_h + pad).max(0.0);
        }
    }

    fn selected_tile_y_range(&self) -> Option<(f32, f32)> {
        let cols = self.cols.clamp(6, 10);
        let mut y = 8.0;
        for (si, sec) in self.sections.iter().enumerate() {
            y += SECTION_HDR_H;
            let rows = sec.items.len().div_ceil(cols);
            if si == self.selected_sec {
                let row = self.selected_idx / cols;
                let top = y + row as f32 * (TILE_H + GRID_GAP);
                return Some((top, top + TILE_H));
            }
            y += rows as f32 * (TILE_H + GRID_GAP) + SECTION_GAP;
        }
        None
    }
}

pub enum EmojiSubViewOutcome {
    None,
    Closed,
    SavedKeywords { item_idx: usize, csv: String },
    PickedSkinTone { item_idx: usize, tone: SkinTone },
}

/// Handles keyboard input when either `Edit Custom Keywords` or `Skin Tone` subview is open.
pub fn handle_emoji_subview_keyboard(
    ctx: &mut Context,
    state: &mut EmojiPickerState,
    caret_anchor: &mut f64,
) -> EmojiSubViewOutcome {
    let mods = ctx.input.modifiers;

    // 1. Skin Tone Picker modal
    if let Some(item_idx) = state.skin_tone_for {
        if ctx.input.take_key(Key::Escape) {
            state.skin_tone_for = None;
            return EmojiSubViewOutcome::Closed;
        }
        if ctx.input.take_key(Key::Right) || ctx.input.take_key(Key::Down) {
            state.skin_tone_selected = (state.skin_tone_selected + 1) % SkinTone::ALL.len();
            return EmojiSubViewOutcome::None;
        }
        if ctx.input.take_key(Key::Left) || ctx.input.take_key(Key::Up) {
            state.skin_tone_selected = if state.skin_tone_selected == 0 {
                SkinTone::ALL.len() - 1
            } else {
                state.skin_tone_selected - 1
            };
            return EmojiSubViewOutcome::None;
        }
        if ctx.input.take_key(Key::Enter) {
            let tone = SkinTone::ALL[state.skin_tone_selected];
            state.skin_tone_for = None;
            return EmojiSubViewOutcome::PickedSkinTone { item_idx, tone };
        }
        ctx.input.text.clear();
        return EmojiSubViewOutcome::None;
    }

    // 2. Edit Custom Keywords screen (`Ctrl+E`)
    if let Some(item_idx) = state.editing_keywords_for {
        if ctx.input.take_key(Key::Escape) {
            state.editing_keywords_for = None;
            return EmojiSubViewOutcome::Closed;
        }
        if mods.command && ctx.input.take_key(Key::Enter) {
            let csv = state.keywords_buf.clone();
            state.editing_keywords_for = None;
            return EmojiSubViewOutcome::SavedKeywords { item_idx, csv };
        }
        state.keywords_cursor = state.keywords_cursor.min(state.keywords_buf.len());
        while state.keywords_cursor > 0 && !state.keywords_buf.is_char_boundary(state.keywords_cursor) {
            state.keywords_cursor -= 1;
        }
        if ctx.input.take_key(Key::Left) && state.keywords_cursor > 0 {
            let prev = state.keywords_buf[..state.keywords_cursor]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
            state.keywords_cursor = prev;
            *caret_anchor = ctx.time;
        } else if ctx.input.take_key(Key::Right) && state.keywords_cursor < state.keywords_buf.len() {
            if let Some(ch) = state.keywords_buf[state.keywords_cursor..].chars().next() {
                state.keywords_cursor += ch.len_utf8();
            }
            *caret_anchor = ctx.time;
        } else if ctx.input.take_key(Key::Home) {
            state.keywords_cursor = 0;
            *caret_anchor = ctx.time;
        } else if ctx.input.take_key(Key::End) {
            state.keywords_cursor = state.keywords_buf.len();
            *caret_anchor = ctx.time;
        } else if ctx.input.take_key(Key::Backspace) {
            if mods.command {
                state.keywords_buf.clear();
                state.keywords_cursor = 0;
            } else if state.keywords_cursor > 0 {
                let prev = state.keywords_buf[..state.keywords_cursor]
                    .char_indices()
                    .next_back()
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                state.keywords_buf.drain(prev..state.keywords_cursor);
                state.keywords_cursor = prev;
            }
            *caret_anchor = ctx.time;
        } else if ctx.input.take_key(Key::Delete) && state.keywords_cursor < state.keywords_buf.len() {
            if let Some(ch) = state.keywords_buf[state.keywords_cursor..].chars().next() {
                state.keywords_buf.drain(state.keywords_cursor..state.keywords_cursor + ch.len_utf8());
            }
            *caret_anchor = ctx.time;
        }
        if !ctx.input.text.is_empty() {
            let typed = std::mem::take(&mut ctx.input.text);
            let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
            if !clean.is_empty() {
                state.keywords_buf.insert_str(state.keywords_cursor, &clean);
                state.keywords_cursor += clean.len();
                *caret_anchor = ctx.time;
            }
        }
    }

    EmojiSubViewOutcome::None
}

pub enum GridInteraction {
    None,
    ActivateSelected,
    TriggerSmartSearch,
}

/// Draws the 8-column Raycast Emoji & Symbols grid (plus cycling skeleton thinking state).
#[allow(clippy::too_many_arguments)]
pub fn draw_emoji_grid(
    ctx: &mut Context,
    state: &mut EmojiPickerState,
    store: &EmojiStore,
    default_tone: SkinTone,
    #[cfg(windows)] raster_cache: &EmojiRasterCache,
    gpu_emojis: &mut HashMap<String, ImageId>,
    skeleton_imgs: &[ImageId],
    empty_img: Option<ImageId>,
    tokens: PaletteTokens,
    dark: bool,
    popup_open: bool,
) -> GridInteraction {
    let screen = ctx.screen;
    let body_r = rect(
        0.0,
        HEADER_HEIGHT,
        screen.width(),
        screen.height() - HEADER_HEIGHT - BOTTOM_BAR_HEIGHT,
    );
    let layer = ctx.layer(Id::new("emoji_grid_body"), Order::Content);
    let thinking = state.is_thinking();

    // Compute total content height
    let cols = state.cols.clamp(6, 10);
    let tile_w = (screen.width() - GRID_PAD_X * 2.0 - GRID_GAP * (cols as f32 - 1.0))
        / cols as f32;
    let mut total_h = 8.0_f32;
    if thinking {
        total_h += SECTION_HDR_H + TILE_H + GRID_GAP + SECTION_GAP;
    }
    for sec in &state.sections {
        let rows = sec.items.len().div_ceil(cols);
        total_h += SECTION_HDR_H + rows as f32 * (TILE_H + GRID_GAP) + SECTION_GAP;
    }
    total_h += 10.0;

    let max_scroll = (total_h - body_r.height()).max(0.0);
    if !popup_open
        && !state.is_subview_open()
        && max_scroll > 0.5
        && ctx.input.scroll.y.abs() > 0.01
        && ctx.input.pointer.is_some_and(|pt| body_r.contains(pt))
    {
        state.scroll_target = (state.scroll_target - ctx.input.scroll.y).clamp(0.0, max_scroll);
    }
    state.scroll_target = state.scroll_target.clamp(0.0, max_scroll);
    let diff = state.scroll_target - state.scroll_y;
    if diff.abs() > 0.3 {
        let k = 1.0 - (-ctx.dt * 24.0).exp();
        state.scroll_y += diff * k;
        ctx.request_repaint();
    } else {
        state.scroll_y = state.scroll_target;
    }

    let mut outcome = GridInteraction::None;

    // Empty state when no results and not thinking
    if state.sections.is_empty() && !thinking {
        let cx = body_r.center().x;
        let cy = body_r.center().y - 14.0;
        let title_l = ctx.text.layout("No Emoji Found", &TextStyle::new(15.0).weight(Weight::Semibold));
        let sub_l = ctx.text.layout(
            "Press Tab to run Natural Language Smart Search",
            &TextStyle::new(13.0).weight(Weight::Medium),
        );
        let btn_l = ctx.text.layout("Search with Smart AI", &TextStyle::new(13.0).weight(Weight::Medium));
        let btn_r = Rect::from_center_size(vec2(cx, cy + 78.0), vec2(btn_l.size.x + 36.0, 32.0));
        let btn_resp = ctx.interact(Id::new("emoji_empty_ai_btn"), btn_r, body_r, layer, Sense::Click);
        if btn_resp.hovered && !popup_open {
            ctx.cursor = Cursor::Pointer;
        }
        if btn_resp.clicked && !popup_open {
            outcome = GridInteraction::TriggerSmartSearch;
        }
        let mut p = ctx.painter(layer, body_r);
        if let Some(img) = empty_img {
            p.image(
                Rect::from_center_size(vec2(cx, cy - 36.0), vec2(120.0, 94.0)),
                Corner::Radius(0.0),
                img,
                Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                Color::WHITE,
            );
        }
        p.text(vec2(cx - title_l.size.x * 0.5, cy + 16.0), &title_l, tokens.text_primary());
        p.text(vec2(cx - sub_l.size.x * 0.5, cy + 38.0), &sub_l, tokens.text_secondary());
        p.fill(
            btn_r,
            Corner::Radius(8.0),
            if btn_resp.hovered { tokens.selection() } else { tokens.card_fill() },
        );
        p.stroke(btn_r, Corner::Radius(8.0), 0.9, tokens.border());
        p.text_centered(btn_r, &btn_l, tokens.text_primary(), 1.0);
        return outcome;
    }

    let mut y = body_r.min.y + 8.0 - state.scroll_y;
    let hdr_style = TextStyle::new(12.5).weight(Weight::Semibold);
    let cnt_style = TextStyle::new(12.0).weight(Weight::Medium);
    let sel_border = if dark { Color::white(0.56) } else { Color::black(0.38) };
    let tile_idle = if dark { Color::white(0.042) } else { Color::black(0.038) };
    let tile_hover = if dark { Color::white(0.082) } else { Color::black(0.072) };

    // 1. Raycast Cycling Geometric Skeleton Row while Natural Language Smart Search thinks!
    if thinking {
        let hdr_l = ctx.text.layout("Thinking...", &hdr_style);
        let now = ctx.time;
        {
            let mut p = ctx.painter(layer, body_r);
            // Tiny animated sparkle glyph next to "Thinking..."
            let sp_c = vec2(GRID_PAD_X + 7.0, y + SECTION_HDR_H * 0.5);
            let pulse = (0.55 + 0.45 * (now as f32 * 5.0).sin()).clamp(0.25, 1.0);
            if let Some(&sp_img) = skeleton_imgs.get(4) {
                p.image(
                    Rect::from_center_size(sp_c, vec2(14.0, 14.0)),
                    Corner::Radius(0.0),
                    sp_img,
                    Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                    Color::hex(0xA78BFA).fade(pulse),
                );
            }
            p.text(
                vec2(GRID_PAD_X + 19.0, y + SECTION_HDR_H * 0.5 - hdr_l.size.y * 0.5),
                &hdr_l,
                tokens.text_secondary(),
            );
        }
        y += SECTION_HDR_H;

        let shape_count = skeleton_imgs.len().max(1);
        let mut p = ctx.painter(layer, body_r);
        for col in 0..cols {
            let tx = GRID_PAD_X + col as f32 * (tile_w + GRID_GAP);
            let tile_r = rect(tx, y, tile_w, TILE_H);
            let wave = (now as f32 * 2.2 - col as f32 * 0.28).rem_euclid(shape_count as f32);
            let idx_a = (wave.floor() as usize) % shape_count;
            let idx_b = (idx_a + 1) % shape_count;
            let frac = wave.fract();
            // Smoothstep crossfade between geometric silhouettes (circle -> heart -> star -> cloud -> sparkle -> gem)
            let blend = frac * frac * (3.0 - 2.0 * frac);
            let breath = 0.5 + 0.5 * (now as f32 * 3.8 - col as f32 * 0.45).sin();
            let card_bg = if dark {
                Color::white(0.038 + 0.028 * breath)
            } else {
                Color::black(0.032 + 0.022 * breath)
            };
            p.fill(tile_r, Corner::Radius(10.0), card_bg);
            p.stroke(tile_r, Corner::Radius(10.0), 0.75, tokens.border().fade(0.45));

            let base_tint = if dark { Color::white(0.16 + 0.11 * breath) } else { Color::black(0.12 + 0.08 * breath) };
            let sz_a = 32.0 + 4.0 * (1.0 - blend);
            let sz_b = 32.0 + 4.0 * blend;
            if let Some(&img_a) = skeleton_imgs.get(idx_a) {
                p.image(
                    Rect::from_center_size(tile_r.center(), vec2(sz_a, sz_a)),
                    Corner::Radius(0.0),
                    img_a,
                    Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                    base_tint.fade(1.0 - blend),
                );
            }
            if let Some(&img_b) = skeleton_imgs.get(idx_b) {
                p.image(
                    Rect::from_center_size(tile_r.center(), vec2(sz_b, sz_b)),
                    Corner::Radius(0.0),
                    img_b,
                    Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                    base_tint.fade(blend),
                );
            }
        }
        ctx.request_repaint();
        y += TILE_H + GRID_GAP + SECTION_GAP;
    }

    // 2. Render visible Emoji & Symbol sections (virtualized by row for effortless 120 FPS!)
    let mut clicked_cell: Option<(usize, usize, bool)> = None;
    let sections_len = state.sections.len();
    for si in 0..sections_len {
        let sec_title = state.sections[si].title.clone();
        let sec_is_smart = state.sections[si].is_smart;
        let item_count = state.sections[si].items.len();
        let rows = item_count.div_ceil(cols);
        let sec_total_h = SECTION_HDR_H + rows as f32 * (TILE_H + GRID_GAP) + SECTION_GAP;

        if y + sec_total_h < body_r.min.y - 40.0 {
            y += sec_total_h;
            continue;
        }
        if y > body_r.max.y + 40.0 {
            break;
        }

        // Section Header (`Smileys & People   488`)
        if y + SECTION_HDR_H >= body_r.min.y && y <= body_r.max.y {
            let title_l = ctx.text.layout(&sec_title, &hdr_style);
            let cnt_s = item_count.to_string();
            let cnt_l = ctx.text.layout(&cnt_s, &cnt_style);
            let mut p = ctx.painter(layer, body_r);
            let mut tx = GRID_PAD_X;
            if sec_is_smart
                && let Some(&sp_img) = skeleton_imgs.get(4)
            {
                p.image(
                    Rect::from_center_size(vec2(tx + 6.5, y + SECTION_HDR_H * 0.5), vec2(13.0, 13.0)),
                    Corner::Radius(0.0),
                    sp_img,
                    Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                    Color::hex(0xA78BFA),
                );
                tx += 18.0;
            }
            p.text(
                vec2(tx, y + SECTION_HDR_H * 0.5 - title_l.size.y * 0.5),
                &title_l,
                tokens.text_secondary(),
            );
            p.text(
                vec2(tx + title_l.size.x + 8.0, y + SECTION_HDR_H * 0.5 - cnt_l.size.y * 0.5),
                &cnt_l,
                tokens.text_tertiary(),
            );
        }
        y += SECTION_HDR_H;

        for r in 0..rows {
            let row_y = y + r as f32 * (TILE_H + GRID_GAP);
            if row_y + TILE_H < body_r.min.y {
                continue;
            }
            if row_y > body_r.max.y {
                break;
            }
            for col in 0..cols {
                let local_i = r * cols + col;
                if local_i >= item_count {
                    break;
                }
                let item_idx = state.sections[si].items[local_i];
                let Some(item) = store.get(item_idx) else {
                    continue;
                };
                let tx = GRID_PAD_X + col as f32 * (tile_w + GRID_GAP);
                let tile_r = rect(tx, row_y, tile_w, TILE_H);
                let is_selected = si == state.selected_sec && local_i == state.selected_idx;

                let resp = ctx.interact(
                    Id::new(("emoji_tile", si, local_i)),
                    tile_r,
                    body_r,
                    layer,
                    Sense::Click,
                );
                if resp.hovered && !popup_open && !state.is_subview_open() {
                    ctx.cursor = Cursor::Pointer;
                }
                if resp.clicked && !popup_open && !state.is_subview_open() {
                    clicked_cell = Some((si, local_i, resp.double_clicked));
                }

                let display_glyph = item.glyph_with_tone(default_tone);
                let img_id = resolve_emoji_gpu_image(
                    ctx,
                    &display_glyph,
                    item.is_symbol,
                    #[cfg(windows)]
                    raster_cache,
                    gpu_emojis,
                );

                let mut p = ctx.painter(layer, body_r);
                let bg = if is_selected {
                    tokens.selection()
                } else if resp.hovered && !popup_open && !state.is_subview_open() {
                    tile_hover
                } else {
                    tile_idle
                };
                p.fill(tile_r, Corner::Radius(10.0), bg);
                if is_selected {
                    p.stroke(tile_r, Corner::Radius(10.0), 1.5, sel_border);
                }

                if let Some(id) = img_id {
                    let g_sz = if item.is_symbol { 44.0 } else { 48.0 };
                    let tint = if item.is_symbol {
                        tokens.text_primary()
                    } else {
                        Color::WHITE
                    };
                    p.image(
                        Rect::from_center_size(tile_r.center(), vec2(g_sz, g_sz)),
                        Corner::Radius(0.0),
                        id,
                        Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                        tint,
                    );
                }
            }
        }
        y += rows as f32 * (TILE_H + GRID_GAP) + SECTION_GAP;
    }

    if let Some((si, li, dbl)) = clicked_cell {
        let already = state.selected_sec == si && state.selected_idx == li;
        state.selected_sec = si;
        state.selected_idx = li;
        if dbl || already {
            outcome = GridInteraction::ActivateSelected;
        }
    }

    // Subtle right-edge scrollbar when grid overflows
    if max_scroll > 1.0 {
        let track_top = body_r.min.y + 6.0;
        let track_h = (body_r.height() - 12.0).max(24.0);
        let thumb_h = (track_h * (body_r.height() / total_h)).clamp(28.0, track_h);
        let frac = (state.scroll_y / max_scroll).clamp(0.0, 1.0);
        let thumb_y = track_top + (track_h - thumb_h) * frac;
        let mut p = ctx.painter(layer, body_r);
        p.fill(
            rect(screen.max.x - 6.0, thumb_y, 3.5, thumb_h),
            Corner::Capsule,
            tokens.text_tertiary().fade(0.45),
        );
    }

    outcome
}

/// Draws the exact Raycast `Edit Custom Keywords` screen (`Ctrl+E`, Video 05:26 & 05:41–05:45).
#[allow(clippy::too_many_arguments)]
pub fn draw_edit_keywords_view(
    ctx: &mut Context,
    state: &mut EmojiPickerState,
    store: &EmojiStore,
    default_tone: SkinTone,
    #[cfg(windows)] raster_cache: &EmojiRasterCache,
    gpu_emojis: &mut HashMap<String, ImageId>,
    tokens: PaletteTokens,
    dark: bool,
    caret_anchor: f64,
) -> EmojiSubViewOutcome {
    let Some(item_idx) = state.editing_keywords_for else {
        return EmojiSubViewOutcome::None;
    };
    let screen = ctx.screen;
    let layer = ctx.layer(Id::new("emoji_kw_view"), Order::Content);
    let bar_layer = ctx.layer(Id::new("emoji_kw_bar"), Order::Bar);

    // Top-left `←` back button
    let back_r = rect(16.0, 14.0, 28.0, 28.0);
    let back_resp = ctx.interact(Id::new("kw_back_btn"), back_r, screen, bar_layer, Sense::Click);
    if back_resp.hovered {
        ctx.cursor = Cursor::Pointer;
    }
    if back_resp.clicked {
        state.editing_keywords_for = None;
        return EmojiSubViewOutcome::Closed;
    }

    // Centered `Custom Keywords` form row matching Raycast Video 05:26
    let box_w = 390.0;
    let box_h = 84.0;
    let box_x = screen.center().x - box_w * 0.5 + 36.0;
    let box_y = HEADER_HEIGHT + 34.0;
    let box_r = rect(box_x, box_y, box_w, box_h);
    let lbl_l = ctx.text.layout("Custom Keywords", &TextStyle::new(13.5).weight(Weight::Medium));
    let info_r = Rect::from_center_size(vec2(box_r.max.x + 22.0, box_r.min.y + 18.0), vec2(22.0, 22.0));
    let info_resp = ctx.interact(Id::new("kw_info_btn"), info_r, screen, layer, Sense::Hover);

    let text_style = TextStyle::new(14.0).weight(Weight::Medium).wrap(box_w - 24.0);
    let disp = if state.keywords_buf.is_empty() {
        "e.g. chill, music, airpods max"
    } else {
        &state.keywords_buf
    };
    let text_l = ctx.text.layout(disp, &text_style);
    let blink = ((ctx.time - caret_anchor) % 1.06) < 0.56;
    let focus_border = if dark { Color::white(0.32) } else { Color::black(0.30) };

    {
        let mut p = ctx.painter(bar_layer, screen);
        p.fill(back_r, Corner::Radius(7.0), if back_resp.hovered { tokens.selection() } else { tokens.card_fill() });
        p.icon(back_r.center(), 15.0, Icon::ChevronLeft, tokens.text_primary());
        p.line(vec2(0.0, HEADER_HEIGHT), vec2(screen.width(), HEADER_HEIGHT), 1.0, tokens.separator());
    }
    {
        let mut p = ctx.painter(layer, screen);
        p.text(
            vec2(box_r.min.x - lbl_l.size.x - 16.0, box_r.min.y + 12.0),
            &lbl_l,
            tokens.text_secondary(),
        );
        p.fill(box_r, Corner::Radius(9.0), tokens.card_fill());
        p.stroke(box_r, Corner::Radius(9.0), 1.1, focus_border);
        let origin = vec2(box_r.min.x + 12.0, box_r.min.y + 12.0);
        p.text(
            origin,
            &text_l,
            if state.keywords_buf.is_empty() {
                tokens.text_tertiary()
            } else {
                tokens.text_primary()
            },
        );
        if blink {
            let (cx, cy, ch) = if state.keywords_buf.is_empty() {
                (0.0, 0.0, 17.0)
            } else {
                text_l.caret(state.keywords_cursor.min(state.keywords_buf.len()))
            };
            p.fill(
                rect(origin.x + cx + 0.5, origin.y + cy + 1.0, 1.6, ch - 2.0),
                Corner::Radius(0.8),
                tokens.text_primary(),
            );
        }
        p.icon(info_r.center(), 15.0, Icon::Info, tokens.text_secondary());
    }
    ctx.request_repaint_after(Duration::from_millis(530));

    // Info icon hover tooltip
    if info_resp.hovered {
        draw_shortcut_tooltip(
            ctx,
            info_r,
            "Separate multiple keywords with commas",
            &[],
            tokens,
            dark,
            true,
        );
    }

    // Bottom bar (`<Emoji> Edit Keywords - <Name>` | `Update Emoji [Ctrl][↵]`)
    let footer_y = screen.max.y - BOTTOM_BAR_HEIGHT;
    let upd_l = ctx.text.layout("Update Emoji", &TextStyle::new(13.0).weight(Weight::Medium));
    let ctrl_l = ctx.text.layout("Ctrl", &TextStyle::new(10.5).weight(Weight::Medium));
    let btn_w = upd_l.size.x + 76.0;
    let btn_r = rect(screen.max.x - 14.0 - btn_w, footer_y + (BOTTOM_BAR_HEIGHT - 30.0) * 0.5, btn_w, 30.0);
    let btn_resp = ctx.interact(Id::new("kw_update_btn"), btn_r, screen, bar_layer, Sense::Click);
    if btn_resp.hovered {
        ctx.cursor = Cursor::Pointer;
    }

    let item = store.get(item_idx);
    let left_title = item
        .map(|it| format!("Edit Custom Keywords - {}", it.name))
        .unwrap_or_else(|| "Edit Custom Keywords".into());
    let left_l = ctx.text.layout(&left_title, &TextStyle::new(13.0).weight(Weight::Medium));
    let emoji_img = item.and_then(|it| {
        let g = it.glyph_with_tone(default_tone);
        resolve_emoji_gpu_image(
            ctx,
            &g,
            it.is_symbol,
            #[cfg(windows)]
            raster_cache,
            gpu_emojis,
        )
    });

    {
        let mut p = ctx.painter(bar_layer, screen);
        p.line(vec2(0.0, footer_y), vec2(screen.width(), footer_y), 1.0, tokens.separator());
        let mut lx = 16.0;
        if let Some(id) = emoji_img {
            let tint = if item.is_some_and(|i| i.is_symbol) {
                tokens.text_primary()
            } else {
                Color::WHITE
            };
            p.image(
                Rect::from_center_size(vec2(lx + 10.0, footer_y + BOTTOM_BAR_HEIGHT * 0.5), vec2(20.0, 20.0)),
                Corner::Radius(0.0),
                id,
                Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                tint,
            );
            lx += 26.0;
        }
        p.text(
            vec2(lx, footer_y + BOTTOM_BAR_HEIGHT * 0.5 - left_l.size.y * 0.5),
            &left_l,
            tokens.text_secondary(),
        );
        if btn_resp.hovered {
            p.fill(btn_r, Corner::Radius(7.0), tokens.row_hover());
        }
        p.text(
            vec2(btn_r.min.x + 10.0, btn_r.center().y - upd_l.size.y * 0.5),
            &upd_l,
            tokens.text_primary(),
        );
        let ret_r = rect(btn_r.max.x - 26.0, btn_r.center().y - 10.0, 20.0, 20.0);
        let ctrl_r = rect(ret_r.min.x - 30.0, btn_r.center().y - 10.0, 26.0, 20.0);
        p.fill(ctrl_r, tokens.keycap_corner(), tokens.control_surface());
        p.stroke(ctrl_r, tokens.keycap_corner(), 0.8, tokens.border());
        p.text_centered(ctrl_r, &ctrl_l, tokens.text_secondary(), 1.0);
        p.fill(ret_r, tokens.keycap_corner(), tokens.control_surface());
        p.stroke(ret_r, tokens.keycap_corner(), 0.8, tokens.border());
        let rc = ret_r.center();
        let sw = 1.25;
        p.line(vec2(rc.x + 3.0, rc.y - 2.6), vec2(rc.x + 3.0, rc.y + 1.2), sw, tokens.text_secondary());
        p.line(vec2(rc.x + 3.0, rc.y + 1.2), vec2(rc.x - 3.3, rc.y + 1.2), sw, tokens.text_secondary());
        p.line(vec2(rc.x - 3.3, rc.y + 1.2), vec2(rc.x - 1.0, rc.y - 1.0), sw, tokens.text_secondary());
        p.line(vec2(rc.x - 3.3, rc.y + 1.2), vec2(rc.x - 1.0, rc.y + 3.4), sw, tokens.text_secondary());
    }

    if btn_resp.clicked {
        let csv = state.keywords_buf.clone();
        state.editing_keywords_for = None;
        return EmojiSubViewOutcome::SavedKeywords { item_idx, csv };
    }
    EmojiSubViewOutcome::None
}

/// Draws the floating Skin Tone Variant picker overlay (`Ctrl+T`).
#[allow(clippy::too_many_arguments)]
pub fn draw_skin_tone_overlay(
    ctx: &mut Context,
    state: &mut EmojiPickerState,
    store: &EmojiStore,
    #[cfg(windows)] raster_cache: &EmojiRasterCache,
    gpu_emojis: &mut HashMap<String, ImageId>,
    tokens: PaletteTokens,
    dark: bool,
) -> EmojiSubViewOutcome {
    let Some(item_idx) = state.skin_tone_for else {
        return EmojiSubViewOutcome::None;
    };
    let Some(item) = store.get(item_idx) else {
        state.skin_tone_for = None;
        return EmojiSubViewOutcome::Closed;
    };
    let variants = item.skin_tone_variants();
    if variants.is_empty() {
        state.skin_tone_for = None;
        return EmojiSubViewOutcome::Closed;
    }

    let screen = ctx.screen;
    let pop_layer = ctx.layer(Id::new("emoji_skin_tone_pop"), Order::Popup);
    let card_w = 416.0;
    let card_h = 128.0;
    let card_r = Rect::from_center_size(screen.center(), vec2(card_w, card_h));

    if ctx.input.pressed && ctx.input.pointer.is_some_and(|pt| !card_r.contains(pt)) {
        state.skin_tone_for = None;
        return EmojiSubViewOutcome::Closed;
    }

    let mut g = Glass::new(card_r, Corner::Radius(12.0), tokens.floating_glass());
    g.darkness = if dark { 1.0 } else { 0.0 };
    ctx.prepare_glass(Id::new("glass_skin_tone"), &mut g, false);

    let title_l = ctx.text.layout(
        &format!("Skin Tone — {}", item.name),
        &TextStyle::new(13.0).weight(Weight::Semibold),
    );
    let tone_lbl = ctx.text.layout(
        SkinTone::ALL[state.skin_tone_selected].label(),
        &TextStyle::new(11.5).weight(Weight::Medium),
    );

    let mut picked: Option<SkinTone> = None;
    let tile_s = 56.0;
    let gap = 10.0;
    let start_x = card_r.center().x - (6.0 * tile_s + 5.0 * gap) * 0.5;
    let tile_y = card_r.min.y + 42.0;
    let mut cell_data = Vec::with_capacity(6);

    for (i, (tone, glyph)) in variants.iter().enumerate() {
        let r = rect(start_x + i as f32 * (tile_s + gap), tile_y, tile_s, tile_s);
        let resp = ctx.interact(Id::new(("skin_tone_cell", i)), r, card_r, pop_layer, Sense::Click);
        if resp.hovered {
            ctx.cursor = Cursor::Pointer;
            state.skin_tone_selected = i;
        }
        if resp.clicked {
            picked = Some(*tone);
        }
        let img = resolve_emoji_gpu_image(
            ctx,
            glyph,
            false,
            #[cfg(windows)]
            raster_cache,
            gpu_emojis,
        );
        cell_data.push((i, r, img));
    }

    {
        let mut p = ctx.painter(pop_layer, screen);
        p.fill(screen, Corner::Radius(0.0), Color::black(0.32));
        p.glass(&g);
        p.fill(
            card_r,
            Corner::Radius(12.0),
            if dark { Color::rgba(0.11, 0.12, 0.13, 0.94) } else { Color::white(0.95) },
        );
        p.stroke(card_r, Corner::Radius(12.0), 1.0, tokens.border());
        p.text(vec2(card_r.min.x + 16.0, card_r.min.y + 14.0), &title_l, tokens.text_primary());
        p.text(
            vec2(card_r.max.x - 16.0 - tone_lbl.size.x, card_r.min.y + 16.0),
            &tone_lbl,
            tokens.text_secondary(),
        );
        let sel_border = if dark { Color::white(0.6) } else { Color::black(0.4) };
        for (i, r, img) in cell_data {
            let sel = i == state.skin_tone_selected;
            p.fill(r, Corner::Radius(9.0), if sel { tokens.selection() } else { tokens.card_fill() });
            if sel {
                p.stroke(r, Corner::Radius(9.0), 1.4, sel_border);
            }
            if let Some(id) = img {
                p.image(
                    Rect::from_center_size(r.center(), vec2(38.0, 38.0)),
                    Corner::Radius(0.0),
                    id,
                    Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                    Color::WHITE,
                );
            }
        }
    }

    if let Some(tone) = picked {
        state.skin_tone_for = None;
        return EmojiSubViewOutcome::PickedSkinTone { item_idx, tone };
    }
    EmojiSubViewOutcome::None
}

/// Raycast-style dark floating tooltip pill with optional inline keyboard shortcut keycaps
/// (e.g. `Filter  [Ctrl] [P]` or `Command Menu`). Reusable across ALL Extensions!
pub fn draw_shortcut_tooltip(
    ctx: &mut Context,
    anchor: Rect,
    label: &str,
    keys: &[&str],
    tokens: PaletteTokens,
    dark: bool,
    prefer_above: bool,
) {
    let screen = ctx.screen;
    let tip_layer = ctx.layer(Id::new(("atlas_tooltip", label)), Order::Tooltip);
    let lbl = ctx.text.layout(label, &TextStyle::new(12.0).weight(Weight::Medium));
    let key_style = TextStyle::new(10.5).weight(Weight::Medium);
    let key_layouts: Vec<_> = keys.iter().map(|k| ctx.text.layout(k, &key_style)).collect();

    let keys_w: f32 = key_layouts
        .iter()
        .map(|kl| (kl.size.x + 10.0).max(20.0))
        .sum::<f32>()
        + if key_layouts.len() > 1 {
            (key_layouts.len() - 1) as f32 * 4.0
        } else {
            0.0
        };
    let gap = if keys.is_empty() { 0.0 } else { 8.0 };
    let tip_w = 20.0 + lbl.size.x + gap + keys_w;
    let tip_h = 28.0;

    let mut tx = (anchor.center().x - tip_w * 0.5).clamp(10.0, screen.width() - tip_w - 10.0);
    // Keep right-aligned controls aligned gracefully near the edge
    if anchor.max.x > screen.width() - 40.0 {
        tx = (anchor.max.x - tip_w).clamp(10.0, screen.width() - tip_w - 10.0);
    }
    let ty = if prefer_above {
        let above = anchor.min.y - tip_h - 6.0;
        if above >= 6.0 { above } else { anchor.max.y + 6.0 }
    } else {
        let below = anchor.max.y + 6.0;
        if below + tip_h <= screen.height() - 6.0 {
            below
        } else {
            anchor.min.y - tip_h - 6.0
        }
    };
    let tip_r = rect(tx, ty, tip_w, tip_h);

    let mut p = ctx.painter(tip_layer, screen);
    p.fill(
        tip_r,
        Corner::Radius(7.0),
        if dark {
            Color::rgba(0.11, 0.12, 0.13, 0.96)
        } else {
            Color::rgba(0.98, 0.98, 0.99, 0.97)
        },
    );
    p.stroke(tip_r, Corner::Radius(7.0), 0.9, tokens.border());
    p.text(
        vec2(tip_r.min.x + 10.0, tip_r.center().y - lbl.size.y * 0.5),
        &lbl,
        tokens.text_primary(),
    );
    if !key_layouts.is_empty() {
        let mut kx = tip_r.min.x + 10.0 + lbl.size.x + gap;
        for kl in &key_layouts {
            let kw = (kl.size.x + 10.0).max(20.0);
            let kr = rect(kx, tip_r.center().y - 9.5, kw, 19.0);
            p.fill(kr, tokens.keycap_corner(), tokens.control_surface());
            p.stroke(kr, tokens.keycap_corner(), 0.75, tokens.border());
            p.text_centered(kr, kl, tokens.text_secondary(), 1.0);
            kx += kw + 4.0;
        }
    }
}

fn resolve_emoji_gpu_image(
    ctx: &mut Context,
    glyph: &str,
    is_symbol: bool,
    #[cfg(windows)] raster_cache: &EmojiRasterCache,
    gpu_emojis: &mut HashMap<String, ImageId>,
) -> Option<ImageId> {
    #[cfg(windows)]
    {
        let key = EmojiRasterCache::cache_key(glyph, is_symbol);
        if let Some(&id) = gpu_emojis.get(&key) {
            return Some(id);
        }
        if let Some(bmp) = raster_cache.request(glyph, is_symbol) {
            let id = ctx.add_image(bmp.width, bmp.height, bmp.rgba);
            gpu_emojis.insert(key, id);
            return Some(id);
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = (ctx, glyph, is_symbol, gpu_emojis);
        None
    }
}
