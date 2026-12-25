//! Persisted calculator history (`calculator_history.json`), newest-first.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::{CalcPayload, CalcResult};

const MAX_HISTORY_ENTRIES: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalcHistoryEntry {
    pub id: u64,
    pub expression: String,
    pub result: String,
    pub copy_text: String,
    #[serde(default)]
    pub source_badge: Option<String>,
    #[serde(default)]
    pub target_badge: Option<String>,
    pub created_at: u64,
}

pub struct CalculatorHistoryStore {
    path: PathBuf,
    entries: Vec<CalcHistoryEntry>,
    next_id: u64,
    generation: u64,
}

impl CalculatorHistoryStore {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("calculator_history.json");
        let entries: Vec<CalcHistoryEntry> = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let next_id = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        Self {
            path,
            entries,
            next_id,
            generation: 1,
        }
    }

    pub fn reload(&mut self) {
        let entries: Vec<CalcHistoryEntry> = fs::read_to_string(&self.path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        self.next_id = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        self.entries = entries;
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[allow(dead_code)]
    pub fn entries(&self) -> &[CalcHistoryEntry] {
        &self.entries
    }

    pub fn record(&mut self, answer: &CalcResult) -> Option<CalcHistoryEntry> {
        let (display, copy_text) = match &answer.payload {
            CalcPayload::Value { display, copy_text } => (display.clone(), copy_text.clone()),
            _ => return None,
        };
        if let Some(first) = self.entries.first()
            && first.expression == answer.expression
            && first.result == display
            && first.copy_text == copy_text
        {
            return Some(first.clone());
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let entry = CalcHistoryEntry {
            id: self.next_id,
            expression: answer.expression.clone(),
            result: display,
            copy_text,
            source_badge: answer.source_badge.clone(),
            target_badge: answer.target_badge.clone(),
            created_at: now,
        };
        self.next_id += 1;
        self.entries.insert(0, entry.clone());
        if self.entries.len() > MAX_HISTORY_ENTRIES {
            self.entries.truncate(MAX_HISTORY_ENTRIES);
        }
        self.persist();
        Some(entry)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        if self.entries.len() != before {
            self.persist();
            true
        } else {
            false
        }
    }

    pub fn clear_all(&mut self) {
        if !self.entries.is_empty() {
            self.entries.clear();
            self.persist();
        }
    }

    pub fn search(&self, query: &str) -> Vec<CalcHistoryEntry> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.entries.clone();
        }
        self.entries
            .iter()
            .filter(|e| {
                e.expression.to_ascii_lowercase().contains(&q)
                    || e.result.to_ascii_lowercase().contains(&q)
                    || e.copy_text.to_ascii_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }

    fn persist(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.entries) {
            let _ = fs::write(&self.path, json);
        }
    }
}
