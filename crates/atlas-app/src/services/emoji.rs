//! Zero-model, offline Natural Language Semantic Emoji & Symbol Indexing Engine.
//! Combines full Unicode 16 emoji metadata (`emojis` crate), curated Unicode symbols,
//! persisted pins/frecency/custom keywords, and a lightweight 4-layer semantic BM25+ engine
//! (stop-word stripping, negation flipping, stemming, idiom/concept graph, and typo recovery).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rust_glass::Icon;
use serde::{Deserialize, Serialize};

use crate::services::apps::fuzzy_score;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EmojiCategory {
    #[default]
    All,
    SmileysAndPeople,
    AnimalsAndNature,
    FoodAndDrink,
    Activity,
    TravelAndPlaces,
    Objects,
    Symbols,
    Flags,
    Arrows,
    Currency,
    Math,
    Punctuation,
    Pictographs,
    Digits,
}

impl EmojiCategory {
    pub const ALL: [Self; 15] = [
        Self::All,
        Self::SmileysAndPeople,
        Self::AnimalsAndNature,
        Self::FoodAndDrink,
        Self::Activity,
        Self::TravelAndPlaces,
        Self::Objects,
        Self::Symbols,
        Self::Flags,
        Self::Arrows,
        Self::Currency,
        Self::Math,
        Self::Punctuation,
        Self::Pictographs,
        Self::Digits,
    ];

    pub const SECTIONS: [Self; 14] = [
        Self::SmileysAndPeople,
        Self::AnimalsAndNature,
        Self::FoodAndDrink,
        Self::Activity,
        Self::TravelAndPlaces,
        Self::Objects,
        Self::Symbols,
        Self::Flags,
        Self::Arrows,
        Self::Currency,
        Self::Math,
        Self::Punctuation,
        Self::Pictographs,
        Self::Digits,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::SmileysAndPeople => "Smileys & People",
            Self::AnimalsAndNature => "Animals & Nature",
            Self::FoodAndDrink => "Food & Drink",
            Self::Activity => "Activity",
            Self::TravelAndPlaces => "Travel & Places",
            Self::Objects => "Objects",
            Self::Symbols => "Symbols",
            Self::Flags => "Flags",
            Self::Arrows => "Arrows",
            Self::Currency => "Currency",
            Self::Math => "Math",
            Self::Punctuation => "Punctuation",
            Self::Pictographs => "Pictographs",
            Self::Digits => "Digits",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::All => Icon::Layers,
            Self::SmileysAndPeople => Icon::Star,
            Self::AnimalsAndNature => Icon::Sun,
            Self::FoodAndDrink => Icon::Heart,
            Self::Activity => Icon::Play,
            Self::TravelAndPlaces => Icon::Home,
            Self::Objects => Icon::Folder,
            Self::Symbols => Icon::Info,
            Self::Flags => Icon::Bell,
            Self::Arrows => Icon::ChevronRight,
            Self::Currency => Icon::Star,
            Self::Math => Icon::Sliders,
            Self::Punctuation => Icon::Pencil,
            Self::Pictographs => Icon::Palette,
            Self::Digits => Icon::Keyboard,
        }
    }

    pub fn starts_dropdown_group(self) -> bool {
        matches!(self, Self::SmileysAndPeople | Self::Arrows)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkinTone {
    Default = 0,
    Light = 1,
    MediumLight = 2,
    Medium = 3,
    MediumDark = 4,
    Dark = 5,
}

impl SkinTone {
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Light,
        Self::MediumLight,
        Self::Medium,
        Self::MediumDark,
        Self::Dark,
    ];

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Light,
            2 => Self::MediumLight,
            3 => Self::Medium,
            4 => Self::MediumDark,
            5 => Self::Dark,
            _ => Self::Default,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Light => "Light",
            Self::MediumLight => "Medium-Light",
            Self::Medium => "Medium",
            Self::MediumDark => "Medium-Dark",
            Self::Dark => "Dark",
        }
    }
}

#[derive(Clone, Debug)]
pub struct EmojiItem {
    pub glyph: String,
    pub name: String,
    pub name_lower: String,
    pub category: EmojiCategory,
    pub is_symbol: bool,
    pub has_skin_tones: bool,
    pub shortcodes: Vec<String>,
    pub unicode_hex: String,
}

impl EmojiItem {
    /// Returns the glyph adjusted for `tone` if this emoji supports skin tones.
    pub fn glyph_with_tone(&self, tone: SkinTone) -> String {
        if !self.has_skin_tones || tone == SkinTone::Default {
            return self.glyph.clone();
        }
        if let Some(e) = emojis::get(&self.glyph)
            && let Some(mut tones) = e.skin_tones()
            && let Some(variant) = tones.nth(tone as usize)
        {
            return variant.as_str().to_string();
        }
        self.glyph.clone()
    }

    /// Returns all 6 skin-tone variants if supported.
    pub fn skin_tone_variants(&self) -> Vec<(SkinTone, String)> {
        if !self.has_skin_tones {
            return Vec::new();
        }
        if let Some(e) = emojis::get(&self.glyph)
            && let Some(tones) = e.skin_tones()
        {
            return SkinTone::ALL
                .into_iter()
                .zip(tones.map(|t| t.as_str().to_string()))
                .collect();
        }
        Vec::new()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EmojiUsage {
    pub count: u32,
    pub last_used: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct EmojiPersistData {
    pinned: Vec<String>,
    usage: HashMap<String, EmojiUsage>,
    custom_keywords: HashMap<String, Vec<String>>,
}

#[derive(Clone, Debug)]
pub struct EmojiSection {
    pub title: String,
    pub is_smart: bool,
    pub items: Vec<usize>,
}

pub struct EmojiStore {
    items: Vec<EmojiItem>,
    glyph_to_idx: HashMap<String, usize>,
    /// Inverted BM25 index: stemmed token -> (item_idx, term_weight)
    inverted: HashMap<String, Vec<(usize, f32)>>,
    idf: HashMap<String, f32>,
    vocab: Vec<String>,
    persist: EmojiPersistData,
    data_path: Option<PathBuf>,
}

impl EmojiStore {
    pub fn load(data_dir: &Path) -> Self {
        let data_path = data_dir.join("emoji_state.json");
        let persist = fs::read_to_string(&data_path)
            .ok()
            .and_then(|s| serde_json::from_str::<EmojiPersistData>(&s).ok())
            .unwrap_or_default();
        Self::build(persist, Some(data_path))
    }

    #[cfg(test)]
    pub fn new_in_memory() -> Self {
        Self::build(EmojiPersistData::default(), None)
    }

    fn build(persist: EmojiPersistData, data_path: Option<PathBuf>) -> Self {
        let mut items = Vec::with_capacity(2200);
        let mut glyph_to_idx = HashMap::with_capacity(2200);

        // 1. Populate all Unicode 16 emojis from `emojis` crate (base glyphs; skin tones applied dynamically)
        for e in emojis::iter() {
            let glyph = e.as_str().to_string();
            let category = match e.group() {
                emojis::Group::SmileysAndEmotion | emojis::Group::PeopleAndBody => {
                    EmojiCategory::SmileysAndPeople
                }
                emojis::Group::AnimalsAndNature => EmojiCategory::AnimalsAndNature,
                emojis::Group::FoodAndDrink => EmojiCategory::FoodAndDrink,
                emojis::Group::Activities => EmojiCategory::Activity,
                emojis::Group::TravelAndPlaces => EmojiCategory::TravelAndPlaces,
                emojis::Group::Objects => EmojiCategory::Objects,
                emojis::Group::Symbols => EmojiCategory::Symbols,
                emojis::Group::Flags => EmojiCategory::Flags,
            };
            let name = title_case_unicode(e.name());
            let name_lower = name.to_ascii_lowercase();
            let shortcodes: Vec<String> = e.shortcodes().map(|s| s.to_string()).collect();
            let has_skin_tones = e.skin_tones().is_some();
            let unicode_hex = format_unicode_hex(&glyph);
            let idx = items.len();
            glyph_to_idx.insert(glyph.clone(), idx);
            items.push(EmojiItem {
                glyph,
                name,
                name_lower,
                category,
                is_symbol: false,
                has_skin_tones,
                shortcodes,
                unicode_hex,
            });
        }

        // 2. Append curated Unicode Symbols (Arrows, Currency, Math, Punctuation, Pictographs, Digits)
        for &(glyph, name, cat, tags) in UNICODE_SYMBOLS {
            if glyph_to_idx.contains_key(glyph) {
                continue;
            }
            let idx = items.len();
            glyph_to_idx.insert(glyph.to_string(), idx);
            let shortcodes: Vec<String> = tags.split_whitespace().map(str::to_string).collect();
            items.push(EmojiItem {
                glyph: glyph.to_string(),
                name: name.to_string(),
                name_lower: name.to_ascii_lowercase(),
                category: cat,
                is_symbol: true,
                has_skin_tones: false,
                shortcodes,
                unicode_hex: format_unicode_hex(glyph),
            });
        }

        // 3. Build compact inverted BM25+ semantic index (< 3ms, zero ML weights)
        let mut postings: HashMap<String, HashMap<usize, f32>> = HashMap::with_capacity(4096);
        let mut add_term = |term: &str, idx: usize, weight: f32| {
            let s = stem_word(term);
            if s.len() < 2 {
                return;
            }
            let entry = postings.entry(s).or_default().entry(idx).or_insert(0.0);
            *entry = (*entry).max(weight);
        };

        for (idx, item) in items.iter().enumerate() {
            for tok in tokenize_alnum(&item.name_lower) {
                add_term(&tok, idx, 3.2);
            }
            // Also index hyphen/space-collapsed form for compound names like "Yo-yo" -> "yoyo", "T-shirt" -> "tshirt"
            let collapsed_name: String = item
                .name_lower
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect();
            if collapsed_name.len() >= 3 && item.name_lower.contains(['-', ' ']) && collapsed_name.len() <= 14 {
                add_term(&collapsed_name, idx, 3.4);
            }
            for sc in &item.shortcodes {
                let sc_l = sc.to_ascii_lowercase();
                for tok in tokenize_alnum(&sc_l) {
                    add_term(&tok, idx, 2.8);
                }
                if sc_l.contains('_') {
                    let sc_flat = sc_l.replace('_', "");
                    if sc_flat.len() >= 3 && sc_flat.len() <= 14 {
                        add_term(&sc_flat, idx, 3.1);
                    }
                }
            }
            for tok in tokenize_alnum(&item.category.title().to_ascii_lowercase()) {
                add_term(&tok, idx, 0.7);
            }
        }

        // Inject curated semantic concept tags directly into anchor emojis so natural-language
        // feelings, idioms, and contexts hit exact emojis even when zero Unicode name words match!
        for &(glyphs, concepts) in SEMANTIC_EMOJI_ANNOTATIONS {
            let concept_tokens: Vec<String> = tokenize_alnum(concepts);
            for g in glyphs.split_whitespace() {
                if let Some(&idx) = glyph_to_idx.get(g) {
                    for tok in &concept_tokens {
                        add_term(tok, idx, 2.9);
                    }
                }
            }
        }

        let n_docs = items.len().max(1) as f32;
        let mut inverted: HashMap<String, Vec<(usize, f32)>> = HashMap::with_capacity(postings.len());
        let mut idf: HashMap<String, f32> = HashMap::with_capacity(postings.len());
        let mut vocab: Vec<String> = Vec::with_capacity(postings.len());
        for (term, doc_map) in postings {
            let df = doc_map.len() as f32;
            let term_idf = ((n_docs - df + 0.5) / (df + 0.5) + 1.0).ln();
            idf.insert(term.clone(), term_idf);
            vocab.push(term.clone());
            inverted.insert(term, doc_map.into_iter().collect());
        }

        Self {
            items,
            glyph_to_idx,
            inverted,
            idf,
            vocab,
            persist,
            data_path,
        }
    }

    pub fn get(&self, idx: usize) -> Option<&EmojiItem> {
        self.items.get(idx)
    }

    pub fn is_pinned(&self, idx: usize) -> bool {
        self.items
            .get(idx)
            .is_some_and(|item| self.persist.pinned.iter().any(|g| g == &item.glyph))
    }

    pub fn toggle_pin(&mut self, idx: usize) -> bool {
        let Some(glyph) = self.items.get(idx).map(|i| i.glyph.clone()) else {
            return false;
        };
        let pinned = if let Some(pos) = self.persist.pinned.iter().position(|g| g == &glyph) {
            self.persist.pinned.remove(pos);
            false
        } else {
            self.persist.pinned.insert(0, glyph);
            true
        };
        self.save();
        pinned
    }

    pub fn record_use(&mut self, idx: usize) {
        let Some(glyph) = self.items.get(idx).map(|i| i.glyph.clone()) else {
            return;
        };
        let now = now_unix();
        let entry = self.persist.usage.entry(glyph).or_default();
        entry.count = entry.count.saturating_add(1);
        entry.last_used = now;
        self.save();
    }

    pub fn reset_ranking(&mut self, idx: usize) -> bool {
        let Some(glyph) = self.items.get(idx).map(|i| i.glyph.clone()) else {
            return false;
        };
        let removed = self.persist.usage.remove(&glyph).is_some();
        if removed {
            self.save();
        }
        removed
    }

    pub fn clear_all_usage(&mut self) {
        self.persist.usage.clear();
        self.save();
    }

    pub fn reload_from_disk(&mut self, data_dir: &Path) {
        let path = data_dir.join("emoji_state.json");
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(persist) = serde_json::from_str::<EmojiPersistData>(&raw)
        {
            self.persist = persist;
        }
    }

    pub fn custom_keywords_string(&self, idx: usize) -> String {
        self.items
            .get(idx)
            .and_then(|item| self.persist.custom_keywords.get(&item.glyph))
            .map(|list| list.join(", "))
            .unwrap_or_default()
    }

    pub fn set_custom_keywords(&mut self, idx: usize, raw_csv: &str) {
        let Some(glyph) = self.items.get(idx).map(|i| i.glyph.clone()) else {
            return;
        };
        let parsed: Vec<String> = raw_csv
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if parsed.is_empty() {
            self.persist.custom_keywords.remove(&glyph);
        } else {
            self.persist.custom_keywords.insert(glyph, parsed);
        }
        self.save();
    }

    pub fn append_custom_keyword(&mut self, idx: usize, term: &str) {
        let clean = term.trim();
        if clean.len() < 2 {
            return;
        }
        let Some(glyph) = self.items.get(idx).map(|i| i.glyph.clone()) else {
            return;
        };
        let list = self.persist.custom_keywords.entry(glyph).or_default();
        if !list.iter().any(|k| k.eq_ignore_ascii_case(clean)) {
            list.push(clean.to_string());
            self.save();
        }
    }

    fn save(&self) {
        let Some(path) = &self.data_path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.persist) {
            let _ = fs::write(path, json);
        }
    }

    fn frecency_score(&self, glyph: &str) -> f32 {
        let Some(u) = self.persist.usage.get(glyph) else {
            return 0.0;
        };
        let age_days = now_unix().saturating_sub(u.last_used) as f32 / 86_400.0;
        let recency = 1.0 / (1.0 + age_days * 0.15);
        (u.count as f32).ln_1p() * 10.0 * recency
    }

    /// Default browse sections (Pinned + Frequently Used + Category sections) when search query is empty.
    pub fn browse_sections(&self, category: EmojiCategory) -> Vec<EmojiSection> {
        let mut sections = Vec::new();
        let matches_cat = |idx: usize| {
            category == EmojiCategory::All || self.items[idx].category == category
        };

        // 1. Pinned section
        let pinned_indices: Vec<usize> = self
            .persist
            .pinned
            .iter()
            .filter_map(|g| self.glyph_to_idx.get(g).copied())
            .filter(|&i| matches_cat(i))
            .collect();
        if !pinned_indices.is_empty() {
            sections.push(EmojiSection {
                title: "Pinned".into(),
                is_smart: false,
                items: pinned_indices,
            });
        }

        // 2. Frequently Used section (top 16 by frecency; seeds sensible Raycast defaults on first run)
        let mut freq: Vec<(usize, f32)> = self
            .persist
            .usage
            .keys()
            .filter_map(|g| self.glyph_to_idx.get(g).copied().map(|i| (i, self.frecency_score(g))))
            .filter(|&(i, s)| s > 0.0 && matches_cat(i))
            .collect();
        freq.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut freq_items: Vec<usize> = freq.into_iter().take(16).map(|(i, _)| i).collect();
        if freq_items.is_empty() && category == EmojiCategory::All {
            // Starter frequently-used strip on brand-new install so picker feels alive immediately
            for g in [
                "😂", "❤️", "👍", "🔥", "🎉", "🙏", "✨", "🚀", "😊", "🥳", "🤔", "👏", "💀", "💯",
                "👀", "☕",
            ] {
                if let Some(&idx) = self.glyph_to_idx.get(g) {
                    freq_items.push(idx);
                }
            }
        }
        if !freq_items.is_empty() {
            sections.push(EmojiSection {
                title: "Frequently Used".into(),
                is_smart: false,
                items: freq_items,
            });
        }

        // 3. Category sections
        if category == EmojiCategory::All {
            for cat in EmojiCategory::SECTIONS {
                let list: Vec<usize> = self
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| it.category == cat)
                    .map(|(i, _)| i)
                    .collect();
                if !list.is_empty() {
                    sections.push(EmojiSection {
                        title: cat.title().into(),
                        is_smart: false,
                        items: list,
                    });
                }
            }
        } else {
            let list: Vec<usize> = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, it)| it.category == category)
                .map(|(i, _)| i)
                .collect();
            if !list.is_empty() {
                sections.push(EmojiSection {
                    title: category.title().into(),
                    is_smart: false,
                    items: list,
                });
            }
        }

        sections
    }

    /// Stage 1: Fast instant lexical / shortcode / custom-keyword / fuzzy search (< 0.5ms).
    pub fn search_standard(&self, query: &str, category: EmojiCategory) -> Vec<usize> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let q_tokens = tokenize_alnum(&q);
        let mut scored: Vec<(usize, i32)> = Vec::new();

        for (idx, item) in self.items.iter().enumerate() {
            if category != EmojiCategory::All && item.category != category {
                continue;
            }
            let mut best: i32 = 0;

            // 1. Direct glyph match
            if item.glyph == query.trim() {
                best = best.max(2000);
            }

            // 2. User custom keywords (highest priority!)
            if let Some(kws) = self.persist.custom_keywords.get(&item.glyph) {
                for kw in kws {
                    let kw_l = kw.to_ascii_lowercase();
                    if kw_l == q {
                        best = best.max(1500);
                    } else if kw_l.starts_with(&q) {
                        best = best.max(1150);
                    } else if let Some(fs) = fuzzy_score(&q, &kw_l) {
                        best = best.max(700 + fs);
                    }
                }
                // Multi-word query hitting multiple custom keywords (e.g. "chill music")
                if q_tokens.len() >= 2 {
                    let joined = kws.join(" ").to_ascii_lowercase();
                    if q_tokens.iter().all(|t| joined.contains(t.as_str())) {
                        best = best.max(1250);
                    }
                }
            }

            // 3. Exact/prefix shortcode match (including underscore-collapsed e.g. "yoyo" -> "yo_yo")
            let q_clean = q.trim_matches(':');
            let q_flat: String = q_clean.chars().filter(|c| c.is_alphanumeric()).collect();
            for sc in &item.shortcodes {
                let sc_flat = sc.replace('_', "");
                if sc == q_clean || (!q_flat.is_empty() && sc_flat == q_flat) {
                    best = best.max(1050);
                } else if sc.starts_with(q_clean) || (!q_flat.is_empty() && sc_flat.starts_with(&q_flat)) {
                    best = best.max(740 - (sc.len().saturating_sub(q_clean.len()) as i32 * 4).min(120));
                } else if sc.contains(q_clean) && q_clean.len() >= 3 {
                    best = best.max(460);
                }
            }

            // 4. Official Unicode name exact/collapsed/word match (no cross-word subsequence garbage like "yoyo" -> "family: ... boy, boy")
            let name_flat: String = item
                .name_lower
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect();
            if item.name_lower == q || (!q_flat.is_empty() && name_flat == q_flat) {
                best = best.max(1020);
            } else if item.name_lower.starts_with(&q)
                || (!q_flat.is_empty() && q_flat.len() >= 3 && name_flat.starts_with(&q_flat))
            {
                best = best.max(800);
            } else if q_tokens.len() >= 2
                && q_tokens.iter().all(|t| {
                    item.name_lower
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|w| w.starts_with(t.as_str()))
                })
            {
                best = best.max(660);
            } else if !q.contains(' ') && q.len() >= 3 {
                // Only match against individual words inside the emoji's name (never scattered across 4 words!)
                for word in item.name_lower.split(|c: char| !c.is_alphanumeric()) {
                    if word == q {
                        best = best.max(820);
                    } else if word.starts_with(&q) {
                        best = best.max(620);
                    } else if q.len() >= 4
                        && word.len() >= q.len()
                        && let Some(fs) = fuzzy_score(&q, word)
                        && fs >= 150
                    {
                        best = best.max(fs + 140);
                    }
                }
            }

            if best > 0 {
                // Gently boost pinned & frequently used emojis on ties
                let usage_boost = (self.frecency_score(&item.glyph) * 3.0) as i32;
                let pin_boost = if self.persist.pinned.iter().any(|g| g == &item.glyph) {
                    45
                } else {
                    0
                };
                scored.push((idx, best + usage_boost + pin_boost));
            }
        }

        scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        scored.into_iter().take(64).map(|(i, _)| i).collect()
    }

    /// Decides when natural-language Smart Search should engage automatically (matching Raycast's UX).
    pub fn should_auto_smart_search(query: &str, standard_hits: usize) -> bool {
        let q = query.trim();
        if q.len() < 3 {
            return false;
        }
        let words = q.split_whitespace().count();
        standard_hits == 0 || (words >= 2 && standard_hits < 4)
    }

    /// Stage 2: Zero-Model Natural Language Semantic Search (< 1ms).
    /// Understands full sentences, interjections/slang, human emotions, negation, compound names, and typos.
    pub fn search_smart(&self, query: &str, category: EmojiCategory) -> Vec<usize> {
        let q_lower = query.trim().to_ascii_lowercase();
        if q_lower.is_empty() {
            return Vec::new();
        }

        let mut scores: HashMap<usize, f32> = HashMap::new();
        let mut concept_hits: HashMap<usize, u32> = HashMap::new();

        // 0. Fold in strong direct/collapsed lexical hits so forcing Smart Search on concrete words
        //    (e.g. "yoyo", "rocket", "tshirt") never returns empty!
        let std_hits = self.search_standard(&q_lower, category);
        for (rank, &idx) in std_hits.iter().take(6).enumerate() {
            let boost = (20.0 - rank as f32 * 2.5).max(6.0);
            self.add_score(idx, boost, category, &mut scores);
        }

        // 1. Multi-word Idiom / Slang / Context Phrase Detection
        let norm_phrase = normalize_spaces(&q_lower);
        for &(phrase, anchor_glyphs, expansion_terms) in IDIOM_PHRASES {
            if norm_phrase.contains(phrase) {
                for (rank, g) in anchor_glyphs.split_whitespace().enumerate() {
                    if let Some(&idx) = self.glyph_to_idx.get(g) {
                        let decay = (1.0 - rank as f32 * 0.08).max(0.45);
                        self.add_score(idx, 24.0 * decay, category, &mut scores);
                        *concept_hits.entry(idx).or_insert(0) += 1;
                    }
                }
                for term in tokenize_alnum(expansion_terms) {
                    self.score_inverted_term(&term, 1.3, category, &mut scores);
                }
            }
        }

        // 2. Tokenize, detect negation scope, and strip natural-language filler stop-words
        let raw_tokens = tokenize_alnum(&q_lower);
        let mut neg_window = 0usize;
        let mut meaningful_stems: Vec<(String, bool)> = Vec::new();
        for tok in &raw_tokens {
            if is_negation_word(tok) {
                neg_window = 2;
                continue;
            }
            if is_stop_word(tok) {
                continue;
            }
            let negated = neg_window > 0;
            neg_window = neg_window.saturating_sub(1);
            meaningful_stems.push((stem_word(tok), negated));
        }

        let mut has_emotion_intent = false;
        let mut has_food_or_place_intent = false;

        // 3. Score each meaningful token via Inverted BM25 + Semantic Concept Graph + Negation Flip + Safe Typo Recovery
        for (stem, negated) in &meaningful_stems {
            if is_emotion_stem(stem) {
                has_emotion_intent = true;
            }
            if is_food_or_place_stem(stem) {
                has_food_or_place_intent = true;
            }

            let mut touched_this_token: Vec<usize> = Vec::new();

            if *negated
                && let Some((antonym_glyphs, antonym_terms)) = lookup_negation(stem)
            {
                has_emotion_intent = true;
                for (rank, g) in antonym_glyphs.split_whitespace().enumerate() {
                    if let Some(&idx) = self.glyph_to_idx.get(g) {
                        self.add_score(idx, (20.0 - rank as f32 * 1.5).max(8.0), category, &mut scores);
                        touched_this_token.push(idx);
                    }
                }
                for t in tokenize_alnum(antonym_terms) {
                    self.score_inverted_term(&t, 2.0, category, &mut scores);
                }
                self.score_inverted_term(stem, -4.0, category, &mut scores);
                for idx in touched_this_token {
                    *concept_hits.entry(idx).or_insert(0) += 1;
                }
                continue;
            }

            // Concept-Graph Synonym & Emotional Association Expansion (runs BEFORE generic typo recovery!)
            let mut concept_matched = false;
            for &(trigger, anchors, related) in CONCEPT_GRAPH {
                let trig_stem = stem_word(trigger);
                let exact = trig_stem == *stem;
                let safe_typo = !exact
                    && stem.len() >= 5
                    && trig_stem.len() >= 5
                    && safe_typo_match(stem, &trig_stem);
                if exact || safe_typo {
                    concept_matched = true;
                    let mult = if exact { 1.0 } else { 0.85 };
                    for (rank, g) in anchors.split_whitespace().enumerate() {
                        if let Some(&idx) = self.glyph_to_idx.get(g) {
                            let decay = (1.0 - rank as f32 * 0.07).max(0.45);
                            self.add_score(idx, 16.0 * decay * mult, category, &mut scores);
                            touched_this_token.push(idx);
                        }
                    }
                    for rel in tokenize_alnum(related) {
                        self.score_inverted_term(&rel, 1.15 * mult, category, &mut scores);
                    }
                }
            }

            // Direct BM25 hit (or safe typo fallback ONLY for >= 5-char tokens with matching first char / transposition)
            let direct_hits = self.score_inverted_term_track(
                stem,
                2.8,
                category,
                &mut scores,
                &mut touched_this_token,
            );
            if direct_hits == 0 && !concept_matched && stem.len() >= 5 {
                for cand in self.fuzzy_vocab_matches(stem) {
                    self.score_inverted_term_track(
                        &cand,
                        1.8,
                        category,
                        &mut scores,
                        &mut touched_this_token,
                    );
                }
            }

            // Deduplicate per-token touches so multi-concept synergy counts distinct query terms
            touched_this_token.sort_unstable();
            touched_this_token.dedup();
            for idx in touched_this_token {
                *concept_hits.entry(idx).or_insert(0) += 1;
            }
        }

        // 4. User custom keywords also participate in Smart Search with top boost
        for (glyph, kws) in &self.persist.custom_keywords {
            if let Some(&idx) = self.glyph_to_idx.get(glyph) {
                for kw in kws {
                    let kw_s = stem_word(&kw.to_ascii_lowercase());
                    if meaningful_stems.iter().any(|(s, neg)| !neg && *s == kw_s) {
                        self.add_score(idx, 22.0, category, &mut scores);
                        *concept_hits.entry(idx).or_insert(0) += 1;
                    }
                }
            }
        }

        let wants_symbol = matches!(
            category,
            EmojiCategory::Arrows
                | EmojiCategory::Currency
                | EmojiCategory::Math
                | EmojiCategory::Punctuation
                | EmojiCategory::Pictographs
                | EmojiCategory::Digits
        ) || raw_tokens.iter().any(|t| {
            matches!(
                t.as_str(),
                "arrow" | "arrows" | "math" | "symbol" | "currency" | "sign" | "number" | "digit" | "punctuation"
            )
        });

        let mut ranked: Vec<(usize, f32)> = scores
            .into_iter()
            .filter(|&(_, sc)| sc > 2.0)
            .map(|(idx, mut sc)| {
                let item = &self.items[idx];
                // Multi-concept co-match synergy (e.g. "embarrassed melting" -> 🫠 matches BOTH!)
                let hits = concept_hits.get(&idx).copied().unwrap_or(0);
                if meaningful_stems.len() >= 2 && hits >= 2 {
                    sc *= 1.0 + 0.65 * (hits - 1).min(3) as f32;
                }
                // Emotion-face domain prior: keep emotional queries focused on faces/people,
                // preventing accidental food/place leaks like 🌭 Hot Dog or ♨️ Hot Springs!
                if has_emotion_intent && !has_food_or_place_intent {
                    match item.category {
                        EmojiCategory::SmileysAndPeople => sc *= 1.38,
                        EmojiCategory::FoodAndDrink | EmojiCategory::TravelAndPlaces => sc *= 0.40,
                        _ => {}
                    }
                }
                if !wants_symbol && item.is_symbol {
                    sc *= 0.60;
                }
                sc += self.frecency_score(&item.glyph) * 0.15;
                (idx, sc)
            })
            .collect();

        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        // Relative relevance cutoff: drop noisy low-scoring tail items so suggestions stay crisp like Raycast
        let top_score = ranked.first().map(|(_, s)| *s).unwrap_or(0.0);
        let min_keep = (top_score * 0.28).max(2.5);
        ranked
            .into_iter()
            .enumerate()
            .filter(|&(rank, (_, sc))| rank == 0 || sc >= min_keep)
            .take(12)
            .map(|(_, (i, _))| i)
            .collect()
    }

    fn add_score(
        &self,
        idx: usize,
        pts: f32,
        category: EmojiCategory,
        scores: &mut HashMap<usize, f32>,
    ) {
        if category == EmojiCategory::All || self.items[idx].category == category {
            *scores.entry(idx).or_insert(0.0) += pts;
        }
    }

    fn score_inverted_term(
        &self,
        raw: &str,
        mult: f32,
        category: EmojiCategory,
        scores: &mut HashMap<usize, f32>,
    ) -> usize {
        let stem = stem_word(raw);
        let Some(postings) = self.inverted.get(&stem) else {
            return 0;
        };
        let idf = self.idf.get(&stem).copied().unwrap_or(1.0);
        let mut hits = 0usize;
        for &(idx, tf_w) in postings {
            if category == EmojiCategory::All || self.items[idx].category == category {
                *scores.entry(idx).or_insert(0.0) += tf_w * idf * mult;
                hits += 1;
            }
        }
        hits
    }

    fn score_inverted_term_track(
        &self,
        raw: &str,
        mult: f32,
        category: EmojiCategory,
        scores: &mut HashMap<usize, f32>,
        touched: &mut Vec<usize>,
    ) -> usize {
        let stem = stem_word(raw);
        let Some(postings) = self.inverted.get(&stem) else {
            return 0;
        };
        let idf = self.idf.get(&stem).copied().unwrap_or(1.0);
        let mut hits = 0usize;
        for &(idx, tf_w) in postings {
            if category == EmojiCategory::All || self.items[idx].category == category {
                *scores.entry(idx).or_insert(0.0) += tf_w * idf * mult;
                touched.push(idx);
                hits += 1;
            }
        }
        hits
    }

    fn fuzzy_vocab_matches(&self, needle: &str) -> Vec<String> {
        if needle.len() < 5 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for v in &self.vocab {
            if v.len() >= 5 && v.len().abs_diff(needle.len()) <= 1 && safe_typo_match(needle, v) {
                out.push(v.clone());
                if out.len() >= 3 {
                    break;
                }
            }
        }
        out
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn format_unicode_hex(s: &str) -> String {
    s.chars()
        .map(|c| format!("U+{:04X}", c as u32))
        .collect::<Vec<_>>()
        .join(" ")
}

fn title_case_unicode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let minor = ["of", "with", "and", "in", "on", "to", "for", "at", "by", "the", "a", "an"];
    for (i, word) in s.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let lower = word.to_ascii_lowercase();
        if i > 0 && minor.contains(&lower.as_str()) {
            out.push_str(&lower);
        } else {
            let mut chars = lower.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(chars.as_str());
            }
        }
    }
    out
}

fn normalize_spaces(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn tokenize_alnum(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_ascii_lowercase())
        .collect()
}

fn is_negation_word(w: &str) -> bool {
    matches!(
        w,
        "not" | "no" | "never" | "dont" | "cant" | "cannot" | "wont" | "without" | "isnt" | "arent"
    )
}

fn is_stop_word(w: &str) -> bool {
    matches!(
        w,
        "a" | "an"
            | "the"
            | "to"
            | "for"
            | "of"
            | "in"
            | "on"
            | "at"
            | "by"
            | "with"
            | "from"
            | "into"
            | "about"
            | "after"
            | "before"
            | "something"
            | "someone"
            | "anything"
            | "thing"
            | "represent"
            | "represents"
            | "representing"
            | "express"
            | "expressing"
            | "describe"
            | "describing"
            | "show"
            | "showing"
            | "emoji"
            | "emojis"
            | "symbol"
            | "symbols"
            | "icon"
            | "icons"
            | "when"
            | "where"
            | "what"
            | "which"
            | "who"
            | "how"
            | "you"
            | "your"
            | "i"
            | "im"
            | "me"
            | "my"
            | "we"
            | "our"
            | "they"
            | "their"
            | "it"
            | "its"
            | "that"
            | "this"
            | "these"
            | "those"
            | "is"
            | "am"
            | "are"
            | "was"
            | "were"
            | "be"
            | "been"
            | "being"
            | "have"
            | "has"
            | "had"
            | "do"
            | "does"
            | "did"
            | "feel"
            | "feels"
            | "feeling"
            | "like"
            | "very"
            | "really"
            | "super"
            | "so"
            | "too"
            | "just"
            | "kind"
            | "sort"
            | "get"
            | "getting"
            | "got"
            | "make"
            | "makes"
            | "making"
            | "want"
            | "need"
            | "use"
            | "used"
            | "using"
            | "and"
            | "or"
            | "but"
            | "if"
            | "as"
            | "all"
            | "some"
            | "more"
            | "much"
            | "day"
            | "long"
    )
}

/// Fast English morphological stemmer + irregular lemmatizer for natural language emoji queries.
fn stem_word(word: &str) -> String {
    let w = word.to_ascii_lowercase();
    let irregular = match w.as_str() {
        "celebrating" | "celebration" | "celebrations" | "celebrated" | "celebrate" => Some("celebrat"),
        "congratulations" | "congrats" | "congratulate" => Some("congrat"),
        "crying" | "cried" | "cries" => Some("cry"),
        "dying" | "died" | "dead" => Some("dead"),
        "laughing" | "laughed" | "laughs" | "laughter" | "hilarious" => Some("laugh"),
        "smiling" | "smiled" | "smiles" | "smiley" => Some("smile"),
        "happier" | "happiest" | "happiness" | "happily" => Some("happy"),
        "angrier" | "angriest" | "angrily" => Some("angry"),
        "tiredness" | "exhausted" | "exhausting" | "exhaustion" => Some("tired"),
        "sleeping" | "sleepy" | "asleep" | "slept" => Some("sleep"),
        "coding" | "coded" | "coder" | "programming" | "developer" | "developing" => Some("code"),
        "working" | "worked" | "worker" => Some("work"),
        "parties" | "partying" | "partied" => Some("party"),
        "loving" | "loved" | "lovely" | "lover" | "loves" => Some("love"),
        "running" | "ran" | "runner" => Some("run"),
        "flying" | "flew" | "flies" => Some("fly"),
        "eating" | "ate" | "eaten" => Some("eat"),
        "drinking" | "drank" | "drunk" => Some("drink"),
        "thinking" | "thought" | "thoughtful" => Some("think"),
        "winning" | "won" | "winner" => Some("win"),
        "losing" | "lost" | "loser" => Some("lose"),
        "raining" | "rainy" | "rained" => Some("rain"),
        "snowing" | "snowy" | "snowed" => Some("snow"),
        "freezing" | "frozen" | "froze" => Some("cold"),
        "burning" | "burned" | "burnt" => Some("fire"),
        "melting" | "melted" => Some("melt"),
        "sweating" | "sweaty" => Some("sweat"),
        "blushing" | "blushed" => Some("blush"),
        "winking" | "winked" => Some("wink"),
        "yawning" | "yawned" => Some("yawn"),
        "shipping" | "shipped" | "launching" | "launched" | "deploying" | "deployed" => Some("launch"),
        "breaking" | "broken" | "broke" => Some("broken"),
        "fixing" | "fixed" => Some("fix"),
        "crashing" | "crashed" => Some("crash"),
        "chilling" | "chilled" | "relaxing" | "relaxed" => Some("chill"),
        "headphones" | "headphone" | "earbuds" | "airpods" => Some("headphone"),
        "excited" | "exciting" | "excitement" => Some("excit"),
        "stressed" | "stressful" | "stressing" => Some("stress"),
        "anxious" | "anxiety" | "worried" | "worrying" => Some("anxi"),
        "confused" | "confusing" | "confusion" => Some("confus"),
        "surprised" | "surprising" | "shocked" | "shocking" => Some("shock"),
        "grateful" | "thankful" | "thanks" | "thanking" => Some("thank"),
        "apologies" | "apology" | "apologize" => Some("sorry"),
        "sarcastic" | "sarcasm" => Some("sarcast"),
        "romantic" | "romance" => Some("romanc"),
        "delicious" | "tasty" | "yummy" => Some("yummy"),
        "hungry" | "starving" | "appetite" => Some("hungry"),
        "caffeinated" | "espresso" | "latte" | "cappuccino" => Some("coffee"),
        "ghosted" | "ghosting" => Some("ghost"),
        "procrastinating" | "procrastination" => Some("procrastin"),
        "overwhelmed" | "overwhelming" => Some("overwhelm"),
        "relieved" | "relief" => Some("relief"),
        "nervous" | "nervously" => Some("nervous"),
        "embarrassed" | "embarrassing" | "embarassed" | "embarassing" | "embarrassment" => Some("embarrass"),
        "awkward" | "cringe" => Some("awkward"),
        "psst" | "pssst" | "shh" | "shhh" | "shhhh" | "hush" | "whisper" | "whispering" => Some("psst"),
        "yoyo" => Some("yoyo"),
        "wholesome" | "heartwarming" => Some("wholesome"),
        "leaves" => Some("leaf"),
        _ => None,
    };
    if let Some(res) = irregular {
        return res.to_string();
    }
    if w.len() > 5 && w.ends_with("ies") {
        return format!("{}y", &w[..w.len() - 3]);
    }
    if w.len() > 5 && w.ends_with("ing") {
        let base = &w[..w.len() - 3];
        // Handle doubled consonant like "clapping" -> "clap"
        let bytes = base.as_bytes();
        if bytes.len() >= 3 && bytes[bytes.len() - 1] == bytes[bytes.len() - 2] {
            return base[..base.len() - 1].to_string();
        }
        return base.to_string();
    }
    if w.len() > 4 && w.ends_with("ed") {
        return w[..w.len() - 2].to_string();
    }
    if w.len() > 4 && w.ends_with("es") && !w.ends_with("ses") {
        return w[..w.len() - 2].to_string();
    }
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
        return w[..w.len() - 1].to_string();
    }
    if w.len() > 5 && w.ends_with("ly") {
        return w[..w.len() - 2].to_string();
    }
    w
}

/// Safe typo match: requires edit distance <= 1 AND matching first character (or adjacent swap at start)
/// so short unrelated words never collide.
fn safe_typo_match(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() < 5 || bb.len() < 5 {
        return false;
    }
    let starts_ok = ab[0] == bb[0] || (ab[0] == bb[1] && ab[1] == bb[0]);
    starts_ok && edit_distance_le_1(a, b)
}

fn is_emotion_stem(stem: &str) -> bool {
    matches!(
        stem,
        "embarrass"
            | "awkward"
            | "melt"
            | "shy"
            | "blush"
            | "happy"
            | "joy"
            | "laugh"
            | "sad"
            | "cry"
            | "angry"
            | "mad"
            | "rage"
            | "annoy"
            | "frustrat"
            | "tired"
            | "sleep"
            | "bored"
            | "love"
            | "crush"
            | "shock"
            | "nervous"
            | "anxi"
            | "stress"
            | "overwhelm"
            | "scared"
            | "fear"
            | "confus"
            | "sarcast"
            | "smug"
            | "flirt"
            | "proud"
            | "relief"
            | "psst"
            | "secret"
            | "ugh"
            | "meh"
            | "yikes"
            | "oof"
            | "oops"
            | "ew"
            | "aww"
            | "hmm"
            | "bruh"
            | "phew"
            | "whew"
            | "wholesome"
            | "sus"
    )
}

fn is_food_or_place_stem(stem: &str) -> bool {
    matches!(
        stem,
        "food"
            | "eat"
            | "drink"
            | "coffee"
            | "tea"
            | "spicy"
            | "sweet"
            | "hungry"
            | "yummy"
            | "pizza"
            | "burger"
            | "pepper"
            | "dog"
            | "soup"
            | "cake"
            | "ice"
            | "cream"
            | "travel"
            | "vacation"
            | "beach"
            | "hotel"
            | "office"
            | "home"
            | "house"
            | "spring"
            | "restaurant"
    )
}

/// Damerau-Levenshtein edit distance <= 1 check (handles single typo, omission, insertion, or adjacent swap).
fn edit_distance_le_1(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let la = ab.len();
    let lb = bb.len();
    if la.abs_diff(lb) > 1 {
        return false;
    }
    if la == lb {
        let mut diffs = Vec::new();
        for i in 0..la {
            if ab[i] != bb[i] {
                diffs.push(i);
                if diffs.len() > 2 {
                    return false;
                }
            }
        }
        return match diffs.len() {
            0 | 1 => true,
            2 => {
                let (i, j) = (diffs[0], diffs[1]);
                j == i + 1 && ab[i] == bb[j] && ab[j] == bb[i]
            }
            _ => false,
        };
    }
    let (shorter, longer) = if la < lb { (ab, bb) } else { (bb, ab) };
    let (mut i, mut j, mut skipped) = (0usize, 0usize, false);
    while i < shorter.len() && j < longer.len() {
        if shorter[i] == longer[j] {
            i += 1;
            j += 1;
        } else if skipped {
            return false;
        } else {
            skipped = true;
            j += 1;
        }
    }
    true
}

fn lookup_negation(stem: &str) -> Option<(&'static str, &'static str)> {
    match stem {
        "happy" | "glad" | "good" | "great" | "smile" | "joy" | "fun" => {
            Some(("😞 😔 😒 ☹️ 👎 😕", "sad disappointed unamused frown bad"))
        }
        "money" | "rich" | "afford" | "cash" => {
            Some(("💸 😭 📉 🪙 😓", "broke empty wallet loss"))
        }
        "sleep" | "rest" => {
            Some(("🥱 😵‍💫 🦉 🌙 ☕ 😫", "insomnia awake tired exhausted night"))
        }
        "work" | "run" | "load" | "connect" => {
            Some(("💥 ❌ 🐛 🔧 😤 ⚠️", "broken bug error crash fail"))
        }
        "like" | "love" | "agree" | "yes" | "ok" => {
            Some(("👎 ❌ 😒 🙅 🚫", "dislike disagree reject no bad"))
        }
        "time" | "early" | "ready" => {
            Some(("⏳ ⏰ 🏃 😰 💨", "late hurry deadline rush"))
        }
        "energy" | "battery" | "power" => {
            Some(("🪫 😴 🥱 😩 😮‍💨", "exhausted drained tired low"))
        }
        "sure" | "know" | "clear" => {
            Some(("🤷 🤔 😕 ❓ 🤨", "confused uncertain unsure shrug"))
        }
        "fair" | "cool" => Some(("😤 😒 🙄 😠", "unfair annoyed mad")),
        _ => None,
    }
}

/// Multi-word human phrases, idioms, memes, and everyday expressions -> (anchor emojis, expansion tags).
const IDIOM_PHRASES: &[(&str, &str, &str)] = &[
    ("mind blown", "🤯 💥 🧠 ✨ 😮", "explode shock amazed genius"),
    ("chef kiss", "🤌 👌 💯 ✨ 🌟", "perfect delicious masterpiece"),
    ("chef's kiss", "🤌 👌 💯 ✨ 🌟", "perfect delicious masterpiece"),
    ("side eye", "😒 👀 🙄 🤨 😏", "suspicious judge skeptical"),
    ("no cap", "🧢 💯 ✅ 🗣️ 🔥", "honest truth real facts"),
    ("touch grass", "🌱 🌿 🌳 🏞️ 🚶 ☀️", "outside nature walk fresh"),
    ("red flag", "🚩 ⚠️ ❌ 🚨 🛑", "warning danger toxic stop"),
    ("green flag", "✅ 💚 🟢 🌟 👍", "good healthy approve safe"),
    ("big brain", "🧠 💡 🤯 🎓 ✨", "smart genius clever idea"),
    ("dumpster fire", "🗑️ 🔥 🚒 💀 😱", "disaster chaos mess fail"),
    ("this is fine", "🔥 🙂 ☕ 😅 🫠", "chaos calm stress burn"),
    ("ship it", "🚀 📦 ✅ 🎉 🔥 🚢", "launch deploy release done"),
    ("to production", "🚀 🎉 ✅ 🔥 📦 💯", "launch deploy release"),
    ("pull request", "🔀 💻 👀 ✅ 🚀", "code review git merge"),
    ("code review", "👀 💻 🔍 ✅ 📝", "check inspect code"),
    ("merge conflict", "💥 🔀 😫 🔥 🐛", "git error crash conflict"),
    ("bug fix", "🐛 🔧 ✅ 🛠️ 💻", "repair patch code"),
    ("burn out", "😮‍💨 😩 🪫 🫠 🥱 😴", "exhausted tired stress"),
    ("burned out", "😮‍💨 😩 🪫 🫠 🥱 😴", "exhausted tired stress"),
    ("burnt out", "😮‍💨 😩 🪫 🫠 🥱 😴", "exhausted tired stress"),
    ("long day", "😮‍💨 😩 🥱 😴 🛌 🪫", "tired exhausted rest"),
    ("after work", "😮‍💨 🍻 🛋️ 😌 🏠", "relax unwind evening"),
    ("work from home", "🏠 💻 ☕ 🧑‍💻 🛋️", "remote desk laptop"),
    ("out of office", "🏖️ ✈️ 🌴 📵 😎", "vacation away holiday"),
    ("low battery", "🪫 😴 🥱 😩 🔌", "tired drained recharge"),
    ("deep breath", "😮‍💨 🧘 😌 🌬️ 🍃", "calm exhale relax peace"),
    ("peace out", "✌️ 💨 😎 👋 🕊️", "bye goodbye leave"),
    ("mic drop", "🎤 ⬇️ 😎 🔥 👏", "win nailed done boss"),
    ("spill the tea", "🫖 ☕ 👀 🫢 🗣️", "gossip drama secret"),
    ("let him cook", "👨‍🍳 🔥 🍳 💯 😎", "cooking genius skill"),
    ("let her cook", "👩‍🍳 🔥 🍳 💯 😎", "cooking genius skill"),
    ("good morning", "🌅 ☀️ ☕ 👋 😊 🌤️", "sunrise coffee wake"),
    ("good night", "🌙 ✨ 😴 🛌 💤 🌃", "sleep moon bedtime"),
    ("sweet dreams", "🌙 ✨ 💤 😴 ☁️ 🛌", "sleep dream night"),
    ("thank you", "🙏 ❤️ 😊 💐 🫶 ✨", "grateful thanks appreciate"),
    ("good luck", "🤞 🍀 ✨ 🌟 🙌", "fortune hope wish"),
    ("fingers crossed", "🤞 🍀 🙏 ✨", "hope luck wish"),
    ("well done", "👏 🎉 🏆 💯 👍 ✨", "congrats proud bravo"),
    ("good job", "👏 👍 🎉 💯 🏆 ⭐", "congrats bravo proud"),
    ("broken heart", "💔 😢 😭 🥀 😔", "sad heartbreak pain"),
    ("on fire", "🔥 🚀 💯 ⚡ 😎", "hot streak unstoppable"),
    ("chill music", "🎧 🎵 🎶 😌 🛋️ ☕", "lofi relax headphone"),
    ("cozy rain", "🌧️ ☕ 🛋️ 🕯️ 📖 🧣", "weather warm comfort"),
    ("rainy day", "🌧️ ☔ ☕ 🛋️ 🕯️ 📖", "weather rain cozy"),
    ("late night", "🌙 🦉 💻 ☕ ✨ 🌃", "midnight night awake"),
    ("monday morning", "😩 ☕ 😴 🪫 🗓️", "tired work week coffee"),
    ("friday night", "🥳 🎉 🍻 🪩 🎶 🍕", "weekend party fun"),
    ("happy birthday", "🎂 🎉 🥳 🎈 🎁 🕯️", "birthday cake celebrate"),
    ("happy new year", "🎆 🎇 🥂 🍾 🎉 🥳", "fireworks champagne"),
    ("dead laughing", "💀 😭 😂 🤣 ⚰️", "hilarious funny lmao"),
    ("awkward silence", "😬 🫠 🫣 😅 👀 🦗", "cringe uncomfortable"),
    ("coffee break", "☕ 🥐 😌 ⏱️ 💬", "break cafe drink"),
    ("high five", "🙌 🙏 👏 🎉 🤝", "celebrate team agree"),
    ("thumbs up", "👍 ✅ 👌 💯", "approve yes good"),
    ("thumbs down", "👎 ❌ 😒", "bad reject dislike"),
    ("plot twist", "😱 🤯 🌀 🎭 👀", "surprise shock turn"),
    ("hot take", "🔥 🌶️ 🗣️ 👀 😬", "opinion spicy bold"),
    ("game over", "🎮 💀 🕹️ 🏁 😭", "gaming lose end"),
    ("level up", "⬆️ 🎮 🏆 ⚡ 🚀 ✨", "upgrade growth win"),
    ("my bad", "😅 🙏 😬 🤦 🙇", "sorry oops mistake"),
    ("you got this", "💪 🙌 ✨ 🔥 👏 💯", "encourage support strong"),
    ("miss you", "🥺 💔 🫂 💭 ❤️", "longing love hug"),
    ("love you", "❤️ 🥰 😍 🫶 😘 💕", "affection heart kiss"),
    ("date night", "🍷 🕯️ 🍽️ ❤️ 🌹 ✨", "dinner romance evening"),
    ("road trip", "🚗 🛣️ 🗺️ 🏔️ 🎶 🕶️", "travel drive adventure"),
    ("brain freeze", "🥶 🧠 🍦 ❄️ 😵", "cold ice cream"),
    ("food coma", "😴 🍽️ 🍔 🤤 🛋️", "full sleepy eat"),
    ("wake up", "⏰ 🌅 ☕ 🥱 ☀️", "alarm morning"),
    ("running late", "🏃 ⏰ 💨 😰 ⌚", "hurry rush clock"),
    ("face palm", "🤦 🤦‍♂️ 🤦‍♀️ 😩 🙄", "oops mistake disbelief"),
    ("rolling eyes", "🙄 😒 😤", "annoyed sarcastic"),
    ("cold brew", "🧊 ☕ 🥤 ⚡", "iced coffee drink"),
    ("ice cream", "🍦 🍨 🍧 ☀️ 😋", "dessert sweet cold"),
    ("fast food", "🍔 🍟 🍕 🌭 🥤", "burger fries eat"),
    ("outer space", "🚀 🪐 🌌 👽 🛸 ⭐", "galaxy planet cosmos"),
    ("shooting star", "🌠 ✨ ⭐ 💫", "wish night sky"),
    ("top secret", "🤫 🕵️ 🔒 📁 🤐", "confidential hidden"),
    ("breaking news", "🚨 📰 📢 📺 ⚡", "alert headline announce"),
    ("first place", "🥇 🏆 👑 🎉 💯", "winner gold champion"),
    ("happy hour", "🍻 🍸 🍷 🥂 🎉", "drinks bar cheers"),
    ("dark mode", "🌙 🖤 🕶️ 💻 🌑", "night theme black"),
    ("light mode", "☀️ 🤍 💡 🔆", "day bright white"),
    ("wifi down", "📶 ❌ 🔌 😫 💻", "offline internet error"),
    ("no signal", "📵 📶 ❌ 📡", "offline phone"),
    ("in love", "🥰 😍 💘 ❤️ 💞 💓", "crush romance heart"),
    ("best friend", "👯 🫂 ❤️ ✨ 🤝", "bff buddy pal"),
    ("save money", "🐷 💰 🏦 💵 📈", "bank finance budget"),
    ("hang in there", "💪 🫂 🐱 🌟 ❤️", "support encourage"),
    ("proud of you", "🥹 👏 🏆 ❤️ 🌟 🙌", "congrats happy admire"),
    ("sorry not sorry", "🤷 😏 💅 😎", "sassy shrug"),
    ("time flies", "⏳ 🪽 ⏰ 💨 🕰️", "fast clock passing"),
];

/// Compact Concept-Graph: single stemmed concept -> (direct anchor emojis, related stems).
const CONCEPT_GRAPH: &[(&str, &str, &str)] = &[
    ("celebrat", "🎉 🥳 🎊 🥂 🍾 🎆 🎈 🏆 👏", "party confetti champagne firework balloon trophy"),
    ("congrat", "🎉 🥳 👏 🏆 🥇 🥂 🙌 ✨", "celebrat party trophy clap"),
    ("party", "🥳 🎉 🎊 🪩 🎈 🍾 🥂 🎶", "celebrat confetti dance drink"),
    ("happy", "😊 😄 😁 😃 🥰 🥳 ✨ 🌞", "smile joy grin glad cheerful"),
    ("joy", "😂 🤣 😊 😄 🥳 ✨ 🎉", "happy laugh smile delight"),
    ("laugh", "😂 🤣 💀 😭 😆 😹", "funny humor joke lol hilarious"),
    ("lol", "😂 🤣 💀 😭 😆", "laugh funny joke"),
    ("lmao", "💀 😂 🤣 😭", "laugh funny dead"),
    ("funny", "😂 🤣 😆 🤡 🤪 💀", "laugh humor comedy joke"),
    ("sad", "😢 😭 😔 😞 ☹️ 💔 🥺 🌧️", "cry tear frown grief lonely"),
    ("cry", "😭 😢 😿 🥺 💧", "sad tear sob weep"),
    ("angry", "😡 🤬 😤 😠 💢 🔥 🌋", "mad furious rage annoyed"),
    ("mad", "😡 🤬 😠 😤 💢", "angry furious rage"),
    ("rage", "🤬 😡 🌋 🔥 💥 💢", "angry furious mad"),
    ("annoy", "😒 🙄 😤 😠 😑", "irritated frustrated sigh"),
    ("frustrat", "😤 😫 😩 🤬 🤦 💢", "annoyed stress angry"),
    ("tired", "😴 🥱 😩 😮‍💨 🛌 🪫 😪", "sleep exhausted weary drained"),
    ("sleep", "😴 💤 🛌 🥱 🌙 😪", "tired nap bed night rest"),
    ("bored", "🥱 😐 😑 🙄 💤", "dull unamused tired"),
    ("love", "❤️ 🥰 😍 💕 💘 💖 🫶 😘 🌹", "heart romance crush affection"),
    ("romanc", "❤️ 🌹 🕯️ 🍷 💘 😘 🥰", "love heart kiss date"),
    ("crush", "🥰 😍 💘 💓 😳 🫶", "love heart blush"),
    ("hug", "🫂 🤗 ❤️ 🫶", "comfort support warmth"),
    ("thank", "🙏 💐 ❤️ 😊 🫶 🙌", "grateful appreciate bless"),
    ("sorry", "🥺 🙏 😔 🙇 💐 😥", "apology regret forgive"),
    ("please", "🥺 🙏 ✨ 🙇", "beg hope wish"),
    ("shock", "😱 🤯 😮 😲 🙀 💥", "surprise amazed omg wow"),
    ("omg", "😱 🤯 😮 🙀 👀", "shock surprise wow"),
    ("wow", "🤩 😮 🤯 ✨ 😲 🔥", "amazed impressed star"),
    ("cool", "😎 🧊 🤙 ✨ 🔥 ❄️", "awesome chill slick sunglasses"),
    ("chill", "😌 😎 🎧 🛋️ ☕ 🧊 🌿", "relax calm cozy music vibe"),
    ("relax", "😌 🧘 🛋️ ☕ 🛁 🌿 🏖️", "calm chill peace rest"),
    ("cozy", "🛋️ ☕ 🕯️ 🧣 📖 🌧️ 🧸", "warm comfort home blanket"),
    ("calm", "😌 🧘 🕊️ 🌊 🌿 😮‍💨", "peace relax serene breath"),
    ("peace", "✌️ 🕊️ ☮️ 🧘 😌 🌿", "calm harmony zen"),
    ("awkward", "😬 🫠 🫣 😅 🙃 😶", "cringe nervous sheepish"),
    ("embarrass", "😳 😅 🙈 🫣 🫠 😓 😖 😬", "blush shy awkward cringe flushed"),
    ("melt", "🫠 🥵 😅 😳 🫣 😓", "melting blush sweat shy awkward"),
    ("psst", "🤫 🤐 🔇 🤭 👀 🫢 🕵️", "shush quiet whisper hush secret"),
    ("ugh", "😒 🙄 😑 😩 😮‍💨 😐", "annoyed tired sigh"),
    ("meh", "😐 😑 😒 🤷 😶", "indifferent bored whatever"),
    ("phew", "😮‍💨 😅 😌 😥", "relief whew exhale"),
    ("whew", "😮‍💨 😅 😌 😥", "relief phew exhale"),
    ("oops", "🤭 😅 😬 🫣 🙈 😮", "whoops mistake sorry"),
    ("whoops", "🤭 😅 😬 🫣 🙈", "oops mistake sorry"),
    ("yikes", "😬 🫣 😰 😖 🫠 😱", "awkward cringe shock"),
    ("oof", "😬 😣 🤕 💀 😫 🫠", "ouch hurt awkward"),
    ("ew", "🤢 🤮 😖 😒 🙅", "gross disgust yuck"),
    ("eww", "🤢 🤮 😖 😒 🙅", "gross disgust yuck"),
    ("aww", "🥹 🥰 🥺 ❤️ 🫶 😊", "cute sweet wholesome"),
    ("awww", "🥹 🥰 🥺 ❤️ 🫶 😊", "cute sweet wholesome"),
    ("hmm", "🤔 🤨 😕 🧐 🤷", "think wonder ponder"),
    ("hmmm", "🤔 🤨 😕 🧐 🤷", "think wonder ponder"),
    ("huh", "😕 🤨 🤔 ❓ 🤷", "confused what question"),
    ("bruh", "😑 💀 😐 🙄 🤦 🗿", "disbelief deadpan seriously"),
    ("welp", "🤷 😅 🙃 😕", "shrug oh well"),
    ("sheesh", "😮‍💨 🔥 😳 🤯 😎 🥶", "impressed wow damn"),
    ("yay", "🎉 🥳 🙌 ✨ 🎊 👏", "celebrate happy hooray"),
    ("woohoo", "🎉 🥳 🙌 ✨ 🎊 🚀", "celebrate excited happy"),
    ("tada", "🎉 ✨ 🎊 🪄 🥳", "reveal surprise magic"),
    ("voila", "✨ 🎉 🤌 🪄 👨‍🍳", "done reveal magic"),
    ("ouch", "🤕 😖 😣 😫 🩹 😭", "pain hurt ow"),
    ("zzz", "😴 💤 🛌 🥱 😪", "sleep nap tired"),
    ("achoo", "🤧 🤒 😷 🧻", "sneeze sick cold"),
    ("cheers", "🥂 🍻 🍾 🎉 🍷", "toast celebrate drink"),
    ("bravo", "👏 🎉 🙌 🏆 🌟 💯", "applause congrats great"),
    ("bingo", "💡 🎯 ✨ 🙌 🥳 ✅", "exact correct hit"),
    ("aha", "💡 ☝️ ✨ 🧠 😮", "idea eureka realize"),
    ("eureka", "💡 🧠 ✨ 🤩 ⚡", "idea discovery genius"),
    ("smh", "🤦 🙄 😒 😑 😔", "disappointed facepalm"),
    ("rip", "💀 ⚰️ 🪦 💐 😢", "dead gone over"),
    ("gg", "🤝 🎮 👏 🏆 💯", "good game respect"),
    ("tgif", "🥳 🎉 🍻 🪩 😎 🙌", "friday weekend party"),
    ("yeet", "🚀 💨 💥 😂 🙌", "throw launch fast"),
    ("salty", "🧂 😒 😤 🙄 😠", "bitter annoyed mad"),
    ("mid", "😐 😑 😒 👎 🤷", "average boring meh"),
    ("based", "💯 🗣️ 🗿 ✅ 🔥 👑", "facts true agree"),
    ("nervous", "😰 😬 😥 😓 🫣 🫨", "anxious worry sweat stress"),
    ("anxi", "😰 😥 😓 🫨 😫 🫠", "nervous stress worry panic"),
    ("stress", "😫 😩 😰 🤯 😤 🪫", "overwhelmed anxious pressure"),
    ("overwhelm", "🤯 😵‍💫 😩 🫠 😰 🌊", "stress busy panic"),
    ("scared", "😱 😨 😰 🫣 👻 💀", "fear afraid horror spooky"),
    ("fear", "😨 😱 😰 🫣 🕷️", "scared afraid terror"),
    ("confus", "😕 🤔 🤨 😵‍💫 🤷 ❓", "puzzle unsure question huh"),
    ("think", "🤔 💭 🧠 💡 🧐", "wonder ponder idea consider"),
    ("idea", "💡 🧠 ✨ ⚡ 📝 💭", "bright genius brainstorm spark"),
    ("smart", "🧠 🤓 💡 🎓 🦉 ✨", "genius clever intelligent"),
    ("sarcast", "🙄 😒 😏 🤨 🙃", "irony dry eye roll"),
    ("smug", "😏 😎 💅 😌", "confident cheeky sly"),
    ("flirt", "😉 😘 😏 🥰 💋 🌹", "wink kiss cheeky charm"),
    ("wink", "😉 😜 😏", "flirt playful joke"),
    ("blush", "😊 😳 ☺️ 🤭 🥰", "shy cute embarrassed"),
    ("shy", "🫣 👉 👈 😳 ☺️ 🙈", "blush timid bashful"),
    ("proud", "😌 🥹 🏆 🥇 👏 💪 🌟", "accomplish achieve win"),
    ("relief", "😮‍💨 😌 😅 🕊️", "exhale whew calm"),
    ("sick", "🤒 🤧 🤢 🤮 😷 💊 🩺", "ill fever flu doctor"),
    ("cold", "🥶 ❄️ 🧊 ☃️ 🧣 🌬️", "freeze winter chill snow"),
    ("hot", "🥵 🔥 ☀️ 🌶️ 💦 🌡️", "heat warm spicy summer"),
    ("sweat", "😅 😰 😓 🥵 💦", "nervous workout"),
    ("dead", "💀 ☠️ ⚰️ 😭 👻", "laughing rip done"),
    ("ghost", "👻 🫥 💨 🎃", "spooky disappear vanish"),
    ("sus", "🤨 👀 🕵️ 🧐 😬", "suspicious doubt shady"),
    ("vibe", "✨ 🎧 😎 🪩 🌊 🎶", "mood chill music groove"),
    ("slay", "💅 👑 ✨ 🔥 💖 😎", "fierce iconic awesome"),
    ("goat", "🐐 👑 🏆 🔥 💯", "greatest legend champion"),
    ("lit", "🔥 🪩 🎉 ⚡ 💯 😎", "awesome fire hype party"),
    ("hype", "🔥 🚀 🤩 🎉 ⚡ 🙌", "excited energy pumped"),
    ("flex", "💪 🏋️ 😎 🔥 🏆", "strong muscle showoff"),
    ("wholesome", "🥹 ❤️ 🫶 🤗 ✨ 🌻 🐶", "sweet kind cute warm"),
    ("cute", "🥺 🥰 🐱 🐶 🌸 🎀 ✨", "adorable sweet lovely"),
    ("code", "💻 🧑‍💻 ⌨️ 🖥️ 🐛 🚀 ☕", "program dev tech software"),
    ("bug", "🐛 🐞 🪲 💥 🔧 ❌", "error glitch defect insect"),
    ("crash", "💥 💣 ❌ 🚨 🔥 😵", "error fail broken boom"),
    ("fix", "🔧 🛠️ 🔨 ✅ 🩹 💻", "repair patch solve tool"),
    ("work", "💼 💻 📊 📅 ☕ 🧑‍💻", "office job business task"),
    ("launch", "🚀 🎉 🔥 ✨ 📦 🛸", "ship deploy rocket takeoff"),
    ("fast", "⚡ 🚀 💨 🏃 🏎️ 🐆", "quick speed rapid rush"),
    ("slow", "🐢 🐌 🦥 ⏳", "wait sluggish delay"),
    ("wait", "⏳ ⌛ 🕰️ ⏱️ 🧘", "loading patience time"),
    ("time", "⏰ ⌚ 🕰️ ⏳ 📅 ⏱️", "clock schedule deadline"),
    ("deadline", "⏰ 🚨 🔥 😰 📅 ⏳", "urgent rush time due"),
    ("money", "💰 💵 💸 🤑 💳 💎 🏦 🪙", "cash rich dollar finance pay"),
    ("rich", "🤑 💰 💎 👑 💵 🥂", "money wealth luxury"),
    ("broke", "💸 😭 🪙 📉 😓", "poor empty money"),
    ("growth", "📈 🚀 🌱 💰 📊 ✨", "chart up success profit"),
    ("loss", "📉 💸 😭 💀", "chart down drop fail"),
    ("music", "🎵 🎶 🎧 🎸 🎹 🎤 🎷 🥁", "song audio sound rhythm"),
    ("headphone", "🎧 🎵 🎶 😌", "music audio listen podcast"),
    ("coffee", "☕ 🧋 🥐 🌅 ⚡ 😌", "cafe espresso morning drink"),
    ("tea", "🍵 🫖 ☕ 🌿 😌", "drink herbal matcha cozy"),
    ("drink", "🍻 🥂 🍷 🍸 🍹 ☕ 🧋 🥤", "beverage bar cheers party"),
    ("food", "🍕 🍔 🍜 🌮 🍣 🍟 🍰 🥗", "eat meal hungry dinner"),
    ("hungry", "😋 🤤 🍔 🍕 🍜 🍽️", "food eat starving"),
    ("yummy", "😋 🤤 🤌 🍕 🍰 ✨", "delicious tasty food"),
    ("spicy", "🌶️ 🔥 🥵 🌮 🍜", "hot pepper fire"),
    ("sweet", "🍰 🧁 🍩 🍪 🍫 🍦 🍬", "dessert candy sugar cake"),
    ("healthy", "🥗 🥑 🥦 🍎 🏃 🧘 💧", "fitness green salad gym"),
    ("gym", "💪 🏋️ 🏃 🚴 🥊 💦 🔥", "workout fitness exercise"),
    ("sport", "⚽ 🏀 🏈 🎾 ⚾ 🏆 🏅", "game match play athletic"),
    ("win", "🏆 🥇 🎉 👑 💯 👏 🥳", "victory champion success"),
    ("lose", "😭 💔 🏳️ 💀 📉", "defeat fail game over"),
    ("travel", "✈️ 🧳 🌍 🗺️ 🏖️ 🚆 🚗", "trip vacation flight journey"),
    ("vacation", "🏖️ 🌴 ✈️ 🕶️ 🍹 🌊 🧳", "holiday beach summer trip"),
    ("nature", "🌿 🌳 🌲 🏔️ 🌸 🌻 🌊 🦋", "forest plant outdoors earth"),
    ("weather", "☀️ 🌧️ ⛈️ ❄️ 🌈 ⛅ 🌪️", "sun rain storm cloud sky"),
    ("rain", "🌧️ ☔ 💧 ⛈️ 🌦️ 🌂", "wet storm weather cloud"),
    ("sun", "☀️ 🌞 🌅 🌤️ 🌻 😎", "sunny bright warm day"),
    ("moon", "🌙 🌕 🌛 ✨ 🌃 🦉", "night dark lunar space"),
    ("star", "⭐ 🌟 ✨ 💫 🌠", "shine bright sparkle magic"),
    ("magic", "✨ 🪄 🔮 🌟 💫 🧙", "sparkle wizard wonder"),
    ("fire", "🔥 💥 🌶️ 🌋 🧨", "flame hot lit burn"),
    ("water", "💧 🌊 💦 🫧 🏊 🌧️", "ocean rain splash liquid"),
    ("warning", "⚠️ 🚨 🛑 ❗ 🚩 ☢️", "alert caution danger stop"),
    ("error", "❌ 🚫 💥 ⚠️ 🐛 🚨", "fail wrong cross stop"),
    ("success", "✅ 🎉 🏆 💯 🌟 👏", "done check pass win"),
    ("check", "✅ ✔️ ☑️ 👍 📋", "done verify complete tick"),
    ("secret", "🤫 🤐 🕵️ 🔒 🗝️", "quiet hidden private hush"),
    ("lock", "🔒 🔐 🗝️ 🛡️ 🔑", "secure password safe"),
    ("search", "🔍 🔎 🕵️ 👀 🧭", "find look inspect magnifier"),
    ("mail", "📧 ✉️ 📩 📬 💌 📮", "email message letter inbox"),
    ("chat", "💬 💭 🗣️ 📱 🗨️", "message talk speak bubble"),
    ("call", "📞 📱 ☎️ 🤙 📲", "phone ring dial"),
    ("book", "📖 📚 📓 📝 🔖 🎓", "read study learn library"),
    ("study", "📚 📖 ✏️ 🎓 🧠 💻 📝", "learn school exam read"),
    ("art", "🎨 🖌️ 🖼️ ✏️ ✨ 🎭", "design paint draw creative"),
    ("photo", "📸 📷 🖼️ 🎞️ ✨", "camera picture snapshot"),
    ("video", "🎬 🎥 📹 🎞️ 📺 ▶️", "movie film record clip"),
    ("game", "🎮 🕹️ 🎲 ♟️ 👾 🏆", "play gaming console"),
    ("home", "🏠 🏡 🛋️ 🛏️ 🔑", "house apartment cozy"),
    ("gift", "🎁 🎀 🎈 🎉 💝 🎂", "present birthday surprise"),
    ("birthday", "🎂 🎉 🥳 🎈 🎁 🕯️", "cake celebrate age"),
    ("holiday", "🎄 🎅 🎆 🎃 🦃 🕎 🪔", "festival celebration season"),
    ("animal", "🐶 🐱 🦊 🐻 🐼 🦁 🐸 🦋", "pet wildlife cute"),
    ("dog", "🐶 🐕 🐾 🦴 🐕‍🦺", "puppy pet cute"),
    ("cat", "🐱 🐈 😺 😸 🐾 😻", "kitty pet cute"),
    ("robot", "🤖 🦾 ⚙️ 💻 🧠", "ai bot machine tech"),
    ("ai", "🤖 ✨ 🧠 🪄 💡 ⚡", "robot magic smart sparkle"),
    ("alien", "👽 🛸 🌌 🪐 🚀", "space ufo sci-fi"),
    ("king", "👑 🤴 🦁 🏆", "royal crown boss"),
    ("queen", "👑 👸 💅 ✨ 💖", "royal crown boss"),
    ("doctor", "🩺 💊 🏥 🩹 🤒 👨‍⚕️", "health medical hospital"),
    ("danger", "⚠️ 💀 ☢️ ☣️ 🚨 🧨", "hazard toxic warning"),
    ("yes", "✅ 👍 🙌 💯 👌 🟢", "agree ok approve"),
    ("no", "❌ 👎 🚫 🙅 🛑 🔴", "nope reject stop deny"),
    ("help", "🆘 🙏 🛟 ❓ 🤝 💡", "sos rescue support assist"),
    ("pin", "📌 📍 📎 ⭐ 🔖", "bookmark save highlight"),
    ("trash", "🗑️ 🚮 🧹 ♻️", "delete bin garbage clean"),
    ("clean", "✨ 🧹 🫧 🧼 🧽 💎", "tidy wash fresh sparkle"),
    ("strong", "💪 🏋️ 🔥 🦁 🛡️", "power muscle brave tough"),
    ("pray", "🙏 🕊️ ✨ ⛪ 🫶", "hope bless wish thank"),
    ("clap", "👏 🙌 🎉 🥳", "applause bravo cheer"),
    ("wave", "👋 🌊 🤙 😊", "hello hi bye greet"),
    ("hello", "👋 😊 🙌 ✨", "hi hey greet welcome"),
    ("bye", "👋 ✌️ 💨 🚪", "goodbye farewell leave"),
    ("procrastin", "🦥 🛋️ 📱 ⏳ 😅 🙃", "delay lazy scroll wait"),
    ("eyes", "👀 👁️ 🧐 🫣 🕶️", "look watch see peek"),
    ("listen", "👂 🎧 🎵 🔊 🎙️", "hear audio sound"),
    ("speak", "🗣️ 📢 📣 💬 🎤", "talk announce voice"),
    ("write", "✍️ 📝 ✏️ 🖊️ 📄", "note edit pen type"),
    ("link", "🔗 🌐 📎 ⛓️", "url web connect chain"),
    ("world", "🌍 🌎 🌏 🌐 🗺️", "earth globe planet global"),
    ("rainbow", "🌈 ✨ 🦄 🏳️‍🌈 ☀️", "colorful pride bright"),
    ("flower", "🌸 🌹 🌻 🌷 💐 🌺 🌼", "blossom bouquet plant"),
];

/// Direct emoji semantic annotations indexed into the BM25 inverted table at startup.
const SEMANTIC_EMOJI_ANNOTATIONS: &[(&str, &str)] = &[
    ("🎉 🥳 🎊 🥂 🍾 🎆 🎈", "celebrating celebration congrats congratulations party hooray woohoo festive milestone launch win"),
    ("😂 🤣 💀 😭", "lol lmao hilarious funny cracking up dead laughing humor joke comedy"),
    ("😊 😄 😁 😃 🥰", "happy glad cheerful warm smile wholesome friendly pleasant"),
    ("😢 😭 😔 😞 💔 🥺", "sad crying upset heartbroken lonely disappointed grief sorry"),
    ("😡 🤬 😠 😤 💢", "angry mad furious rage annoyed frustrated upset furious"),
    ("😴 🥱 😩 😮‍💨 🪫 🛌", "tired exhausted sleepy burnout drained fatigued long day yawn nap rest"),
    ("😌 🧘 🛋️ 🌿 🕊️", "chill calm relax peaceful zen unwind serene cozy comfortable"),
    ("🎧 🎵 🎶 🎸 🎹", "chill music lofi playlist song audio listen headphones beats"),
    ("🤯 💥 🧠 💡", "mind blown genius smart idea brainstorm epiphany amazed shocked"),
    ("🚀 📦 ✅ 🔥 💯", "ship launch deploy production release fast unstoppable lit hype"),
    ("💻 🧑‍💻 ⌨️ 🖥️ 🐛 🔧", "coding programming developer software tech debug bug fix engineering"),
    ("☕ 🧋 🍵 🥐", "coffee caffeine espresso latte morning break cafe tea cozy"),
    ("😬 🫠 🫣 😅 🙃", "awkward cringe embarrassed uncomfortable nervous oops sheepish"),
    ("😒 🙄 🤨 😏 👀", "side eye sarcastic skeptical unimpressed doubt suspicious shade"),
    ("🙏 🫶 ❤️ 💐 🤗 🫂", "thank you grateful appreciate hug support love kindness"),
    ("🤞 🍀 ✨ 🌟 🪄", "good luck fingers crossed hope wish magic sparkle awesome"),
    ("🤌 👌 💯 ✨", "chefs kiss perfect masterpiece flawless exquisite"),
    ("💰 💵 💸 🤑 💎 💳", "money cash rich wealth expensive broke payday finance budget"),
    ("🌧️ ☔ 🕯️ 📖 🧣", "rainy day cozy weather storm comfort reading blanket"),
    ("🔥 🌶️ 🥵", "hot spicy lit fire flame intense streak"),
    ("🥶 ❄️ 🧊 ☃️", "cold freezing winter chill ice frost"),
    ("👻 🫥 💨", "ghosted disappear vanish invisible spooky"),
    ("🚩 ⚠️ 🚨 🛑 ❌", "red flag warning danger error stop alert bug caution"),
    ("✅ 👍 👏 🏆 🥇 👑", "green flag approve success win champion first place well done proud"),
    ("⏰ ⏳ ⌛ 🏃 💨", "deadline hurry running late urgent time waiting loading"),
    ("🤔 😕 🤷 ❓ 🧐", "thinking confused unsure idk wonder question inspect"),
    ("🤫 🤐 🕵️ 🔒", "secret hush quiet confidential private lock"),
    ("🏖️ ✈️ 🌴 🕶️ 🧳", "vacation holiday travel beach out of office trip summer"),
];

/// Curated Unicode Symbols across Raycast's exact 6 symbol categories.
const UNICODE_SYMBOLS: &[(&str, &str, EmojiCategory, &str)] = &[
    // Arrows
    ("→", "Rightwards Arrow", EmojiCategory::Arrows, "right arrow next forward"),
    ("←", "Leftwards Arrow", EmojiCategory::Arrows, "left arrow back previous"),
    ("↑", "Upwards Arrow", EmojiCategory::Arrows, "up arrow top increase"),
    ("↓", "Downwards Arrow", EmojiCategory::Arrows, "down arrow bottom decrease"),
    ("↗", "North East Arrow", EmojiCategory::Arrows, "up right diagonal external link"),
    ("↘", "South East Arrow", EmojiCategory::Arrows, "down right diagonal"),
    ("↙", "South West Arrow", EmojiCategory::Arrows, "down left diagonal"),
    ("↖", "North West Arrow", EmojiCategory::Arrows, "up left diagonal"),
    ("↔", "Left Right Arrow", EmojiCategory::Arrows, "horizontal bidirectional both"),
    ("↕", "Up Down Arrow", EmojiCategory::Arrows, "vertical bidirectional"),
    ("⇒", "Rightwards Double Arrow", EmojiCategory::Arrows, "implies double right arrow"),
    ("⇐", "Leftwards Double Arrow", EmojiCategory::Arrows, "double left arrow"),
    ("⇔", "Left Right Double Arrow", EmojiCategory::Arrows, "iff equivalent double arrow"),
    ("↵", "Downwards Arrow with Corner Leftwards", EmojiCategory::Arrows, "return enter newline key"),
    ("↩", "Leftwards Arrow with Hook", EmojiCategory::Arrows, "undo reply back return"),
    ("↪", "Rightwards Arrow with Hook", EmojiCategory::Arrows, "redo forward indent"),
    ("⇥", "Rightwards Arrow to Bar", EmojiCategory::Arrows, "tab indent key"),
    ("⇤", "Leftwards Arrow to Bar", EmojiCategory::Arrows, "backtab shift tab"),
    ("⇧", "Upwards White Arrow", EmojiCategory::Arrows, "shift key capslock"),
    ("↻", "Clockwise Open Circle Arrow", EmojiCategory::Arrows, "refresh reload rotate repeat"),
    ("↺", "Anticlockwise Open Circle Arrow", EmojiCategory::Arrows, "undo rotate back"),
    ("➜", "Heavy Round-Tipped Rightwards Arrow", EmojiCategory::Arrows, "right arrow pointer"),
    ("➤", "Black Rightwards Arrowhead", EmojiCategory::Arrows, "arrow play pointer"),
    ("➔", "Heavy Wide-Headed Rightwards Arrow", EmojiCategory::Arrows, "arrow right next"),
    // Currency
    ("$", "Dollar Sign", EmojiCategory::Currency, "usd dollar money currency cash"),
    ("€", "Euro Sign", EmojiCategory::Currency, "eur euro europe money currency"),
    ("£", "Pound Sign", EmojiCategory::Currency, "gbp pound sterling uk money"),
    ("¥", "Yen Sign", EmojiCategory::Currency, "jpy cny yen yuan japan china money"),
    ("₹", "Indian Rupee Sign", EmojiCategory::Currency, "inr rupee india money currency"),
    ("₿", "Bitcoin Sign", EmojiCategory::Currency, "btc bitcoin crypto currency"),
    ("¢", "Cent Sign", EmojiCategory::Currency, "cent coin money"),
    ("₩", "Won Sign", EmojiCategory::Currency, "krw won korea currency"),
    ("₽", "Ruble Sign", EmojiCategory::Currency, "rub ruble currency"),
    ("₺", "Turkish Lira Sign", EmojiCategory::Currency, "try lira currency"),
    ("₴", "Hryvnia Sign", EmojiCategory::Currency, "uah hryvnia currency"),
    ("₱", "Peso Sign", EmojiCategory::Currency, "php peso currency"),
    ("฿", "Thai Baht Sign", EmojiCategory::Currency, "thb baht currency"),
    ("₪", "New Sheqel Sign", EmojiCategory::Currency, "ils shekel currency"),
    ("₫", "Dong Sign", EmojiCategory::Currency, "vnd dong currency"),
    ("¤", "Currency Sign", EmojiCategory::Currency, "generic currency money"),
    // Math
    ("±", "Plus-Minus Sign", EmojiCategory::Math, "plus minus tolerance approx"),
    ("×", "Multiplication Sign", EmojiCategory::Math, "multiply times cross"),
    ("÷", "Division Sign", EmojiCategory::Math, "divide division"),
    ("≠", "Not Equal To", EmojiCategory::Math, "not equal different neq"),
    ("≈", "Almost Equal To", EmojiCategory::Math, "approx approximately nearly"),
    ("≡", "Identical To", EmojiCategory::Math, "equivalent identical congruent"),
    ("≤", "Less-Than or Equal To", EmojiCategory::Math, "lte less equal"),
    ("≥", "Greater-Than or Equal To", EmojiCategory::Math, "gte greater equal"),
    ("∞", "Infinity", EmojiCategory::Math, "infinite forever endless loop"),
    ("√", "Square Root", EmojiCategory::Math, "sqrt radical root"),
    ("∑", "N-Ary Summation", EmojiCategory::Math, "sum sigma total"),
    ("∏", "N-Ary Product", EmojiCategory::Math, "product pi math"),
    ("∫", "Integral", EmojiCategory::Math, "calculus integral"),
    ("∂", "Partial Differential", EmojiCategory::Math, "derivative partial calculus"),
    ("∆", "Increment Delta", EmojiCategory::Math, "delta change difference triangle"),
    ("π", "Greek Small Letter Pi", EmojiCategory::Math, "pi circle 3.14"),
    ("µ", "Micro Sign", EmojiCategory::Math, "mu micro"),
    ("°", "Degree Sign", EmojiCategory::Math, "degree angle temperature celsius fahrenheit"),
    ("‰", "Per Mille Sign", EmojiCategory::Math, "permille thousand"),
    ("∈", "Element Of", EmojiCategory::Math, "in set member"),
    ("∉", "Not an Element Of", EmojiCategory::Math, "not in set"),
    ("⊂", "Subset Of", EmojiCategory::Math, "subset set"),
    ("∪", "Union", EmojiCategory::Math, "union set or"),
    ("∩", "Intersection", EmojiCategory::Math, "intersection set and"),
    ("∀", "For All", EmojiCategory::Math, "forall universal logic"),
    ("∃", "There Exists", EmojiCategory::Math, "exists logic"),
    ("∅", "Empty Set", EmojiCategory::Math, "null empty void zero"),
    ("¬", "Not Sign", EmojiCategory::Math, "negation logic not"),
    ("∧", "Logical And", EmojiCategory::Math, "and conjunction"),
    ("∨", "Logical Or", EmojiCategory::Math, "or disjunction"),
    ("∴", "Therefore", EmojiCategory::Math, "therefore conclusion"),
    ("∠", "Angle", EmojiCategory::Math, "angle geometry"),
    // Punctuation
    ("•", "Bullet", EmojiCategory::Punctuation, "bullet dot list point"),
    ("·", "Middle Dot", EmojiCategory::Punctuation, "interpunct dot separator"),
    ("…", "Horizontal Ellipsis", EmojiCategory::Punctuation, "ellipsis dots more"),
    ("—", "Em Dash", EmojiCategory::Punctuation, "emdash long dash"),
    ("–", "En Dash", EmojiCategory::Punctuation, "endash range dash"),
    ("§", "Section Sign", EmojiCategory::Punctuation, "section legal paragraph"),
    ("¶", "Pilcrow Sign", EmojiCategory::Punctuation, "paragraph pilcrow"),
    ("†", "Dagger", EmojiCategory::Punctuation, "dagger footnote"),
    ("‡", "Double Dagger", EmojiCategory::Punctuation, "double dagger footnote"),
    ("©", "Copyright Sign", EmojiCategory::Punctuation, "copyright legal"),
    ("®", "Registered Sign", EmojiCategory::Punctuation, "registered trademark"),
    ("™", "Trade Mark Sign", EmojiCategory::Punctuation, "trademark tm brand"),
    ("№", "Numero Sign", EmojiCategory::Punctuation, "number no"),
    ("«", "Left-Pointing Double Angle Quotation Mark", EmojiCategory::Punctuation, "guillemet quote left"),
    ("»", "Right-Pointing Double Angle Quotation Mark", EmojiCategory::Punctuation, "guillemet quote right"),
    ("“", "Left Double Quotation Mark", EmojiCategory::Punctuation, "quote open smart"),
    ("”", "Right Double Quotation Mark", EmojiCategory::Punctuation, "quote close smart"),
    ("‘", "Left Single Quotation Mark", EmojiCategory::Punctuation, "single quote open"),
    ("’", "Right Single Quotation Mark", EmojiCategory::Punctuation, "apostrophe single quote"),
    ("‽", "Interrobang", EmojiCategory::Punctuation, "interrobang question exclamation"),
    ("¡", "Inverted Exclamation Mark", EmojiCategory::Punctuation, "spanish exclamation"),
    ("¿", "Inverted Question Mark", EmojiCategory::Punctuation, "spanish question"),
    ("※", "Reference Mark", EmojiCategory::Punctuation, "reference note"),
    ("⌘", "Place of Interest Sign", EmojiCategory::Punctuation, "command cmd mac key shortcut"),
    ("⌥", "Option Key", EmojiCategory::Punctuation, "option alt mac key"),
    ("⌃", "Up Arrowhead Control Key", EmojiCategory::Punctuation, "control ctrl key"),
    ("⌫", "Erase to the Left", EmojiCategory::Punctuation, "backspace delete key"),
    ("⌦", "Erase to the Right", EmojiCategory::Punctuation, "forward delete key"),
    ("⎋", "Broken Circle with Northwest Arrow", EmojiCategory::Punctuation, "escape esc key"),
    ("␣", "Open Box", EmojiCategory::Punctuation, "space spacebar key"),
    // Pictographs
    ("★", "Black Star", EmojiCategory::Pictographs, "star filled rating favorite"),
    ("☆", "White Star", EmojiCategory::Pictographs, "star outline empty"),
    ("✦", "Black Four Pointed Star", EmojiCategory::Pictographs, "sparkle star ai diamond"),
    ("✧", "White Four Pointed Star", EmojiCategory::Pictographs, "sparkle outline star"),
    ("✓", "Check Mark", EmojiCategory::Pictographs, "check tick done ok"),
    ("✔", "Heavy Check Mark", EmojiCategory::Pictographs, "check bold done yes"),
    ("✕", "Multiplication X", EmojiCategory::Pictographs, "cross close cancel x"),
    ("✗", "Ballot X", EmojiCategory::Pictographs, "cross wrong fail no"),
    ("✘", "Heavy Ballot X", EmojiCategory::Pictographs, "cross bold no"),
    ("♥", "Black Heart Suit", EmojiCategory::Pictographs, "heart love card suit"),
    ("♡", "White Heart Suit", EmojiCategory::Pictographs, "heart outline"),
    ("♦", "Black Diamond Suit", EmojiCategory::Pictographs, "diamond card suit"),
    ("♣", "Black Club Suit", EmojiCategory::Pictographs, "club card suit"),
    ("♠", "Black Spade Suit", EmojiCategory::Pictographs, "spade card suit"),
    ("♪", "Eighth Note", EmojiCategory::Pictographs, "music note song"),
    ("♫", "Beamed Eighth Notes", EmojiCategory::Pictographs, "music notes song"),
    ("☀", "Black Sun with Rays", EmojiCategory::Pictographs, "sun bright light"),
    ("☁", "Cloud", EmojiCategory::Pictographs, "cloud weather"),
    ("☂", "Umbrella", EmojiCategory::Pictographs, "umbrella rain"),
    ("☃", "Snowman", EmojiCategory::Pictographs, "snowman winter"),
    ("⚡", "High Voltage", EmojiCategory::Pictographs, "lightning bolt fast electric"),
    ("⚠", "Warning Sign", EmojiCategory::Pictographs, "warning caution alert"),
    ("☎", "Black Telephone", EmojiCategory::Pictographs, "phone call"),
    ("✉", "Envelope", EmojiCategory::Pictographs, "mail email letter"),
    ("✂", "Black Scissors", EmojiCategory::Pictographs, "scissors cut"),
    ("✎", "Lower Right Pencil", EmojiCategory::Pictographs, "pencil edit write"),
    ("●", "Black Circle", EmojiCategory::Pictographs, "dot circle filled"),
    ("○", "White Circle", EmojiCategory::Pictographs, "circle ring outline"),
    ("■", "Black Square", EmojiCategory::Pictographs, "square filled block"),
    ("□", "White Square", EmojiCategory::Pictographs, "square box checkbox"),
    ("▲", "Black Up-Pointing Triangle", EmojiCategory::Pictographs, "triangle up play"),
    ("▼", "Black Down-Pointing Triangle", EmojiCategory::Pictographs, "triangle down dropdown"),
    // Digits
    ("①", "Circled Digit One", EmojiCategory::Digits, "1 one circle number"),
    ("②", "Circled Digit Two", EmojiCategory::Digits, "2 two circle number"),
    ("③", "Circled Digit Three", EmojiCategory::Digits, "3 three circle number"),
    ("④", "Circled Digit Four", EmojiCategory::Digits, "4 four circle number"),
    ("⑤", "Circled Digit Five", EmojiCategory::Digits, "5 five circle number"),
    ("⑥", "Circled Digit Six", EmojiCategory::Digits, "6 six circle number"),
    ("⑦", "Circled Digit Seven", EmojiCategory::Digits, "7 seven circle number"),
    ("⑧", "Circled Digit Eight", EmojiCategory::Digits, "8 eight circle number"),
    ("⑨", "Circled Digit Nine", EmojiCategory::Digits, "9 nine circle number"),
    ("⑩", "Circled Number Ten", EmojiCategory::Digits, "10 ten circle number"),
    ("½", "Vulgar Fraction One Half", EmojiCategory::Digits, "half 1/2 fraction"),
    ("¼", "Vulgar Fraction One Quarter", EmojiCategory::Digits, "quarter 1/4 fraction"),
    ("¾", "Vulgar Fraction Three Quarters", EmojiCategory::Digits, "three quarters 3/4 fraction"),
    ("⅓", "Vulgar Fraction One Third", EmojiCategory::Digits, "third 1/3 fraction"),
    ("⅔", "Vulgar Fraction Two Thirds", EmojiCategory::Digits, "two thirds 2/3 fraction"),
    ("⁰", "Superscript Zero", EmojiCategory::Digits, "0 superscript power"),
    ("¹", "Superscript One", EmojiCategory::Digits, "1 superscript power"),
    ("²", "Superscript Two", EmojiCategory::Digits, "2 squared superscript"),
    ("³", "Superscript Three", EmojiCategory::Digits, "3 cubed superscript"),
    ("⁴", "Superscript Four", EmojiCategory::Digits, "4 superscript power"),
    ("Ⅰ", "Roman Numeral One", EmojiCategory::Digits, "roman 1 i"),
    ("Ⅱ", "Roman Numeral Two", EmojiCategory::Digits, "roman 2 ii"),
    ("Ⅲ", "Roman Numeral Three", EmojiCategory::Digits, "roman 3 iii"),
    ("Ⅳ", "Roman Numeral Four", EmojiCategory::Digits, "roman 4 iv"),
    ("Ⅴ", "Roman Numeral Five", EmojiCategory::Digits, "roman 5 v"),
    ("Ⅹ", "Roman Numeral Ten", EmojiCategory::Digits, "roman 10 x"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_language_celebrating_returns_party_emojis() {
        let store = EmojiStore::new_in_memory();
        let hits = store.search_smart("something to represent celebrating", EmojiCategory::All);
        let glyphs: Vec<&str> = hits.iter().map(|&i| store.get(i).unwrap().glyph.as_str()).collect();
        assert!(
            glyphs.iter().any(|g| matches!(*g, "🎉" | "🥳" | "🎊" | "🥂")),
            "expected celebration emojis, got {glyphs:?}"
        );
    }

    #[test]
    fn natural_language_idioms_and_negation_work() {
        let store = EmojiStore::new_in_memory();

        let blown = store.search_smart("mind blown", EmojiCategory::All);
        let blown_g: Vec<&str> = blown.iter().take(5).map(|&i| store.get(i).unwrap().glyph.as_str()).collect();
        assert!(blown_g.contains(&"🤯"), "expected 🤯 for 'mind blown', got {blown_g:?}");

        let tired = store.search_smart("feeling exhausted after a long day", EmojiCategory::All);
        let tired_g: Vec<&str> = tired.iter().take(6).map(|&i| store.get(i).unwrap().glyph.as_str()).collect();
        assert!(
            tired_g.iter().any(|g| matches!(*g, "😴" | "🥱" | "😩" | "😮‍💨" | "🪫")),
            "expected tired emojis, got {tired_g:?}"
        );

        let not_happy = store.search_smart("not happy", EmojiCategory::All);
        let nh_g: Vec<&str> = not_happy.iter().take(6).map(|&i| store.get(i).unwrap().glyph.as_str()).collect();
        assert!(
            nh_g.iter().any(|g| matches!(*g, "😞" | "😔" | "😒" | "☹️" | "👎")),
            "expected sad/unamused emojis for 'not happy', got {nh_g:?}"
        );
    }

    #[test]
    fn typo_tolerance_and_custom_keywords_work() {
        let mut store = EmojiStore::new_in_memory();

        // Typo: "celbrating" -> still resolves to celebration emojis
        let typo = store.search_smart("celbrating", EmojiCategory::All);
        let typo_g: Vec<&str> = typo.iter().take(6).map(|&i| store.get(i).unwrap().glyph.as_str()).collect();
        assert!(
            typo_g.iter().any(|g| matches!(*g, "🎉" | "🥳" | "🎊")),
            "expected typo recovery for 'celbrating', got {typo_g:?}"
        );

        // Custom keywords rank #1 immediately
        let hp_idx = *store.glyph_to_idx.get("🎧").unwrap();
        store.set_custom_keywords(hp_idx, "chill, music, airpods max");
        let res = store.search_standard("airpods max", EmojiCategory::All);
        assert_eq!(res.first().copied(), Some(hp_idx));
    }

    #[test]
    fn regression_psst_yoyo_and_embarrassed_melting() {
        let store = EmojiStore::new_in_memory();

        // 1. "psst" must return shushing/secret faces, NEVER Japanese Post Office!
        let psst = store.search_smart("psst", EmojiCategory::All);
        let psst_g: Vec<&str> = psst.iter().map(|&i| store.get(i).unwrap().glyph.as_str()).collect();
        assert_eq!(psst_g.first().copied(), Some("🤫"), "expected 🤫 first for 'psst', got {psst_g:?}");
        assert!(!psst_g.contains(&"🏣"), "must not hallucinate post office for 'psst': {psst_g:?}");

        // 2. "yoyo" must return ONLY 🪀 in standard search (no random Family emojis) AND still find 🪀 in Smart Search!
        let yoyo_std = store.search_standard("yoyo", EmojiCategory::All);
        let yoyo_std_g: Vec<&str> = yoyo_std.iter().map(|&i| store.get(i).unwrap().glyph.as_str()).collect();
        assert_eq!(yoyo_std_g, vec!["🪀"], "expected only 🪀 for standard 'yoyo', got {yoyo_std_g:?}");

        let yoyo_smart = store.search_smart("yoyo", EmojiCategory::All);
        let yoyo_smart_g: Vec<&str> = yoyo_smart.iter().map(|&i| store.get(i).unwrap().glyph.as_str()).collect();
        assert_eq!(yoyo_smart_g.first().copied(), Some("🪀"), "expected 🪀 first for smart 'yoyo', got {yoyo_smart_g:?}");

        // 3. "embarassed Melting" (with typo!) must return 🫠 + emotional faces, NOT Hot Dog / Hot Pepper / Hot Springs!
        let em = store.search_smart("embarassed Melting", EmojiCategory::All);
        let em_g: Vec<&str> = em.iter().map(|&i| store.get(i).unwrap().glyph.as_str()).collect();
        assert_eq!(em_g.first().copied(), Some("🫠"), "expected 🫠 first for 'embarassed Melting', got {em_g:?}");
        assert!(
            !em_g.iter().any(|g| matches!(*g, "🌭" | "🌶️" | "♨️")),
            "must not leak food/springs into 'embarassed Melting': {em_g:?}"
        );
    }

    #[test]
    fn skin_tone_variants_and_unicode_symbols_available() {
        let store = EmojiStore::new_in_memory();
        let wave_idx = *store.glyph_to_idx.get("👋").unwrap();
        let wave = store.get(wave_idx).unwrap();
        assert!(wave.has_skin_tones);
        assert_eq!(wave.skin_tone_variants().len(), 6);
        assert_ne!(wave.glyph_with_tone(SkinTone::Medium), wave.glyph);

        let arrows = store.browse_sections(EmojiCategory::Arrows);
        assert!(!arrows.is_empty());
        assert!(arrows[0].items.len() >= 10);
    }
}
