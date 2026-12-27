//! Atlas file indexer: NTFS USN/MFT + parallel directory walk + Nucleo fuzzy search.

mod engine;
mod store;
#[cfg(windows)]
mod usn;
mod walker;
#[cfg(windows)]
mod watch;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Instant;

fn lock_ok<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn read_ok<T>(m: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    m.read().unwrap_or_else(|e| e.into_inner())
}

fn write_ok<T>(m: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    m.write().unwrap_or_else(|e| e.into_inner())
}

use serde::{Deserialize, Serialize};

use engine::FileIndex;
use store::Frecency;

#[derive(Clone, Debug, Deserialize, Default)]
pub struct IndexConfig {
    pub data_dir: PathBuf,
    #[serde(default)]
    pub roots: Vec<PathBuf>,
    #[serde(default)]
    pub skip_dirs: Vec<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct IndexStatus {
    pub state: String,  // "starting" | "indexing" | "ready" | "error"
    pub source: String, // "snapshot" | "usn" | "walker" | ""
    pub watch: String,  // "usn-journal" | "rdcw" | "none" | ""
    pub file_count: usize,
    pub files_count: usize,
    pub dirs_count: usize,
    pub disk_usage_bytes: u64,
    pub build_ms: u64,
    pub generation: u64,
    pub error: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct SearchHit {
    pub title: String,
    pub path: String,
    pub is_dir: bool,
    pub score: u32,
}

struct LiveConfig {
    roots: Vec<PathBuf>,
    skip_dirs: Vec<String>,
    use_ignore_files: bool,
}

struct EngineState {
    index: RwLock<Arc<FileIndex>>,
    frecency: Mutex<Frecency>,
    status: Mutex<IndexStatus>,
    data_dir: PathBuf,
    live_cfg: Mutex<LiveConfig>,
    on_update: Option<Arc<dyn Fn() + Send + Sync>>,
    rebuilding: AtomicBool,
}

static ENGINE: OnceLock<Arc<EngineState>> = OnceLock::new();

fn set_status(state: &EngineState, status: IndexStatus) {
    let mut current = lock_ok(&state.status);
    let watch = std::mem::take(&mut current.watch);
    let generation = current.generation;
    *current = status;
    current.watch = watch;
    current.generation = generation;
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .ok()
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var("HOME")
            .ok()
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
    }
}

fn default_roots() -> Vec<PathBuf> {
    home_dir().into_iter().collect()
}

fn snapshot_disk_bytes(data_dir: &std::path::Path) -> u64 {
    std::fs::metadata(data_dir.join("file_index.bin"))
        .map(|m| m.len())
        .unwrap_or(0)
}

fn rebuild(state: &EngineState, on_update: &Option<Arc<dyn Fn() + Send + Sync>>) {
    let started = Instant::now();
    let (roots, skip_dirs, use_ignore_files) = {
        let cfg = lock_ok(&state.live_cfg);
        (cfg.roots.clone(), cfg.skip_dirs.clone(), cfg.use_ignore_files)
    };
    let (cur_files, cur_dirs) = read_ok(&state.index).count_breakdown();
    set_status(
        state,
        IndexStatus {
            state: "indexing".into(),
            file_count: cur_files + cur_dirs,
            files_count: cur_files,
            dirs_count: cur_dirs,
            disk_usage_bytes: snapshot_disk_bytes(&state.data_dir),
            ..Default::default()
        },
    );
    if let Some(cb) = on_update {
        cb();
    }

    #[cfg(windows)]
    let usn_result = usn::build_all();
    #[cfg(not(windows))]
    let usn_result: Result<FileIndex, String> = Err("not windows".into());

    let (index, source) = match usn_result {
        Ok(index) if index.len() > 0 => (index, "usn"),
        _ => {
            let skip: Vec<String> = if skip_dirs.is_empty() {
                walker::DEFAULT_SKIP_DIRS.iter().map(|s| s.to_string()).collect()
            } else {
                skip_dirs
            };
            (walker::build(&roots, &skip, use_ignore_files), "walker")
        }
    };

    let build_ms = started.elapsed().as_millis() as u64;
    let count = index.len();
    let (files_count, dirs_count) = index.count_breakdown();
    let index = Arc::new(index);
    *write_ok(&state.index) = index.clone();
    let _ = store::save_snapshot(&state.data_dir, &index);
    set_status(
        state,
        IndexStatus {
            state: "ready".into(),
            source: source.into(),
            file_count: count,
            files_count,
            dirs_count,
            disk_usage_bytes: snapshot_disk_bytes(&state.data_dir),
            build_ms,
            ..Default::default()
        },
    );
    lock_ok(&state.status).generation += 1;
    if let Some(cb) = on_update {
        cb();
    }
}

/// Start the background indexer once. `on_update` is invoked when snapshot/rebuild finishes.
pub fn start(config: IndexConfig, on_update: Option<Arc<dyn Fn() + Send + Sync>>) {
    let roots = if config.roots.is_empty() { default_roots() } else { config.roots };
    let skip_dirs = config.skip_dirs;

    let state = Arc::new(EngineState {
        index: RwLock::new(Arc::new(FileIndex::empty())),
        frecency: Mutex::new(Frecency::load(&config.data_dir)),
        status: Mutex::new(IndexStatus {
            state: "starting".into(),
            ..Default::default()
        }),
        data_dir: config.data_dir,
        live_cfg: Mutex::new(LiveConfig {
            roots: roots.clone(),
            skip_dirs,
            use_ignore_files: true,
        }),
        on_update: on_update.clone(),
        rebuilding: AtomicBool::new(false),
    });

    if ENGINE.set(state.clone()).is_err() {
        return;
    }

    std::thread::spawn(move || {
        if let Ok(snapshot) = store::load_snapshot(&state.data_dir) {
            let count = snapshot.len();
            let (files_count, dirs_count) = snapshot.count_breakdown();
            *write_ok(&state.index) = Arc::new(snapshot);
            set_status(
                &state,
                IndexStatus {
                    state: "ready".into(),
                    source: "snapshot".into(),
                    file_count: count,
                    files_count,
                    dirs_count,
                    disk_usage_bytes: snapshot_disk_bytes(&state.data_dir),
                    ..Default::default()
                },
            );
            if let Some(cb) = &on_update {
                cb();
            }
        }
        rebuild(&state, &on_update);

        #[cfg(windows)]
        {
            use std::sync::mpsc::{channel, RecvTimeoutError};
            use std::time::Duration;

            let (tx, rx) = channel();
            let mode = watch::spawn(tx, &roots);
            lock_ok(&state.status).watch = mode.into();
            if mode == "none" {
                return;
            }
            loop {
                if rx.recv().is_err() {
                    return;
                }
                let drain_started = Instant::now();
                loop {
                    match rx.recv_timeout(Duration::from_secs(15)) {
                        Ok(()) if drain_started.elapsed() < Duration::from_secs(120) => continue,
                        Ok(()) => break,
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                rebuild(&state, &on_update);
            }
        }
    });
}

pub fn search(query: &str, limit: usize) -> Vec<SearchHit> {
    let Some(state) = ENGINE.get() else {
        return Vec::new();
    };
    let limit = limit.clamp(1, 500);
    let index = read_ok(&state.index).clone();
    let hits = engine::search(&index, query, limit);

    let frecency = lock_ok(&state.frecency);
    let mut items: Vec<SearchHit> = hits
        .into_iter()
        .filter_map(|hit| {
            let path = index.path(hit.idx)?;
            let score = hit.score + frecency.bonus(&path);
            Some(SearchHit {
                title: index.name(hit.idx).to_string(),
                path,
                is_dir: index.is_dir(hit.idx),
                score,
            })
        })
        .collect();
    drop(frecency);

    items.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.path.len().cmp(&b.path.len()))
    });
    items.truncate(limit);
    items
}

pub fn status() -> IndexStatus {
    match ENGINE.get() {
        Some(state) => lock_ok(&state.status).clone(),
        None => IndexStatus {
            state: "stopped".into(),
            ..Default::default()
        },
    }
}

/// Updates live indexer roots/skip rules/ignore-file setting and triggers a rebuild.
pub fn update_config(roots: Vec<PathBuf>, skip_dirs: Vec<String>, use_ignore_files: bool) {
    let Some(state) = ENGINE.get() else {
        return;
    };
    {
        let mut cfg = lock_ok(&state.live_cfg);
        cfg.roots = if roots.is_empty() { default_roots() } else { roots };
        cfg.skip_dirs = skip_dirs;
        cfg.use_ignore_files = use_ignore_files;
    }
    let _ = trigger_rebuild();
}

/// Triggers an immediate non-blocking background rebuild of the file index.
pub fn trigger_rebuild() -> bool {
    let Some(state) = ENGINE.get().cloned() else {
        return false;
    };
    if state.rebuilding.swap(true, Ordering::AcqRel) {
        return false;
    }
    std::thread::spawn(move || {
        rebuild(&state, &state.on_update);
        state.rebuilding.store(false, Ordering::Release);
    });
    true
}

pub fn record_open(path: &str) {
    let Some(state) = ENGINE.get() else {
        return;
    };
    let mut frecency = lock_ok(&state.frecency);
    frecency.record(path);
    frecency.save(&state.data_dir);
}

/// Recent user files/folders sorted by modification time for empty-query File Search.
pub fn recent_files(limit: usize) -> Vec<SearchHit> {
    let mut dirs = Vec::new();
    if let Some(base) = home_dir() {
        for sub in ["Desktop", "Downloads", "Documents"] {
            let p = base.join(sub);
            if p.is_dir() {
                dirs.push(p);
            }
        }
    }
    let mut entries: Vec<(std::time::SystemTime, SearchHit)> = Vec::new();
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            let path = entry.path().to_string_lossy().into_owned();
            entries.push((
                mtime,
                SearchHit {
                    title: name,
                    path,
                    is_dir: meta.is_dir(),
                    score: 0,
                },
            ));
        }
    }
    entries.sort_by_key(|b| std::cmp::Reverse(b.0));
    entries.into_iter().take(limit).map(|(_, h)| h).collect()
}
