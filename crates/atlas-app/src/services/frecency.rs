//! Persisted frecency ranking store for apps and commands (`frecency.json`).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct FrecencyEntry {
    count: u32,
    last_used_secs: u64,
}

#[derive(Clone, Debug)]
pub struct FrecencyStore {
    path: PathBuf,
    entries: HashMap<String, FrecencyEntry>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl FrecencyStore {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("frecency.json");
        let entries = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self { path, entries }
    }

    pub fn record(&mut self, key: &str) {
        let entry = self.entries.entry(key.to_string()).or_default();
        entry.count = entry.count.saturating_add(1);
        entry.last_used_secs = now_secs();
        self.save();
    }

    /// Returns a ranking bonus combining frequency and recency decay.
    pub fn bonus(&self, key: &str) -> i32 {
        let Some(e) = self.entries.get(key) else {
            return 0;
        };
        let freq = (e.count.min(25) * 16) as i32;
        let age = now_secs().saturating_sub(e.last_used_secs);
        let recency = match age {
            0..=3_600 => 220,         // last hour
            3_601..=86_400 => 140,    // last day
            86_401..=604_800 => 70,   // last week
            604_801..=2_592_000 => 25, // last month
            _ => 0,
        };
        freq + recency
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }

    fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.entries) {
            let _ = fs::write(&self.path, json);
        }
    }
}
