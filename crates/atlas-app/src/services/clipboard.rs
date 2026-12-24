//! Background Windows clipboard history service using GetClipboardSequenceNumber.

use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct ClipboardEntry {
    pub id: u64,
    pub text: String,
    pub preview: String,
    pub chars: usize,
    pub lines: usize,
    pub pinned: bool,
}

#[derive(Clone)]
pub struct ClipboardStore {
    entries: Arc<Mutex<Vec<ClipboardEntry>>>,
    next_id: Arc<Mutex<u64>>,
}

impl ClipboardStore {
    pub fn new() -> Self {
        Self {
            entries: Arc::new(Mutex::new(Vec::new())),
            next_id: Arc::new(Mutex::new(1)),
        }
    }

    pub fn start_watcher(&self, on_change: Option<Arc<dyn Fn() + Send + Sync>>) {
        let store = self.clone();
        std::thread::spawn(move || {
            let mut last_seq = 0u32;
            let mut cb = arboard::Clipboard::new().ok();
            loop {
                #[cfg(windows)]
                let seq = crate::platform::win32::clipboard_sequence();
                #[cfg(not(windows))]
                let seq = last_seq.wrapping_add(1);

                if seq != last_seq {
                    last_seq = seq;
                    if cb.is_none() {
                        cb = arboard::Clipboard::new().ok();
                    }
                    if let Some(c) = cb.as_mut()
                        && let Ok(text) = c.get_text()
                        && !text.trim().is_empty()
                        && store.push_text(text)
                        && let Some(wake) = &on_change
                    {
                        wake();
                    }
                }
                std::thread::sleep(Duration::from_millis(350));
            }
        });
    }

    pub fn push_text(&self, text: String) -> bool {
        let mut list = self.entries.lock().unwrap();
        if list.first().is_some_and(|e| e.text == text) {
            return false;
        }
        let was_pinned = list
            .iter()
            .find(|e| e.text == text)
            .map(|e| e.pinned)
            .unwrap_or(false);
        list.retain(|e| e.text != text);

        let mut id_guard = self.next_id.lock().unwrap();
        let id = *id_guard;
        *id_guard += 1;

        let preview = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let chars = text.chars().count();
        let lines = text.lines().count().max(1);

        list.insert(
            0,
            ClipboardEntry {
                id,
                text,
                preview,
                chars,
                lines,
                pinned: was_pinned,
            },
        );
        // Keep pinned items first, cap history at 200 items
        list.sort_by_key(|e| !e.pinned);
        if list.len() > 200 {
            list.truncate(200);
        }
        true
    }

    pub fn snapshot(&self) -> Vec<ClipboardEntry> {
        self.entries.lock().unwrap().clone()
    }

    pub fn toggle_pin(&self, id: u64) {
        let mut list = self.entries.lock().unwrap();
        if let Some(e) = list.iter_mut().find(|e| e.id == id) {
            e.pinned = !e.pinned;
        }
        list.sort_by_key(|e| !e.pinned);
    }

    pub fn delete(&self, id: u64) {
        self.entries.lock().unwrap().retain(|e| e.id != id);
    }

    pub fn clear_unpinned(&self) {
        self.entries.lock().unwrap().retain(|e| e.pinned);
    }
}
