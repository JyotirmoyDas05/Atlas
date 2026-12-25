#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod platform;
mod services;
mod theme;
mod ui;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use directories::ProjectDirs;
use rust_glass::{Options, Waker, run};

#[cfg(windows)]
use platform::shell_icons::ShellIconCache;
use services::apps::{scan_extra_app_scopes, scan_installed_apps};
use services::clipboard::ClipboardStore;
use services::frecency::FrecencyStore;
use services::settings::AtlasSettings;
use theme::{COMPACT_HEIGHT, PANEL_HEIGHT, PANEL_WIDTH};
use ui::palette::AtlasApp;

fn data_dir() -> PathBuf {
    ProjectDirs::from("dev", "atlas", "Atlas")
        .map(|d| d.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".atlas-data"))
}

fn main() -> Result<(), String> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let dir = data_dir();
    let settings = AtlasSettings::load(&dir);

    // Floating Picture-in-Picture child mode (`atlas.exe --pip <video_path> [--pos <secs>]`)
    let args: Vec<String> = std::env::args().collect();
    if let Some(idx) = args.iter().position(|a| a == "--pip")
        && let Some(video_path) = args.get(idx + 1)
    {
        let start_pos = args
            .iter()
            .position(|a| a == "--pos")
            .and_then(|i| args.get(i + 1))
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        return ui::pip::run_pip_window(video_path.clone(), start_pos, settings.dark);
    }

    let frecency = FrecencyStore::load(&dir);

    let waker_slot: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
    let wake: Arc<dyn Fn() + Send + Sync> = {
        let slot = waker_slot.clone();
        Arc::new(move || {
            if let Some(w) = slot.lock().unwrap().as_ref() {
                w.wake();
            }
        })
    };

    // 1. Fast native Windows Shell app discovery (shell:AppsFolder + user Search Scopes)
    let apps = Arc::new(Mutex::new(Vec::new()));
    {
        let apps_ref = apps.clone();
        let wake_apps = wake.clone();
        let extra_scopes = settings.app_search_scopes.clone();
        std::thread::spawn(move || {
            let t0 = std::time::Instant::now();
            let mut scanned = scan_installed_apps();
            if !extra_scopes.is_empty() {
                for extra in scan_extra_app_scopes(&extra_scopes) {
                    if !scanned
                        .iter()
                        .any(|a| a.launch_target.eq_ignore_ascii_case(&extra.launch_target))
                    {
                        scanned.push(extra);
                    }
                }
            }
            log::info!(
                "Scanned {} native Windows apps from shell:AppsFolder in {:?}",
                scanned.len(),
                t0.elapsed()
            );
            *apps_ref.lock().unwrap() = scanned;
            wake_apps();
        });
    }

    // 2. Background NTFS USN/MFT + Nucleo file indexer
    let idx_roots: Vec<PathBuf> = settings.file_search_scopes.iter().map(PathBuf::from).collect();
    atlas_indexer::start(
        atlas_indexer::IndexConfig {
            data_dir: dir.clone(),
            roots: idx_roots,
            skip_dirs: settings.excluded_paths.clone(),
        },
        Some(wake.clone()),
    );

    // 3. Background clipboard history watcher (unlimited & disk-persisted by default)
    let clipboard = ClipboardStore::load(&dir, settings.clipboard_retention_days);
    clipboard.set_ocr_enabled(settings.clipboard_ocr_enabled);
    clipboard.set_show_link_previews(settings.clipboard_show_link_previews);
    clipboard.set_sequence_timeout_secs(settings.clipboard_seq_timeout_secs);
    clipboard.set_enabled(settings.enabled_clipboard);
    clipboard.set_excluded_apps(settings.clipboard_excluded_apps.clone());
    clipboard.start_watcher(Some(wake.clone()));

    // 4. Global configurable hotkeys (launcher + per-command / per-app custom shortcuts)
    let toggle_requested = Arc::new(AtomicBool::new(false));
    #[cfg(windows)]
    {
        platform::win32::update_global_hotkey(&settings.hotkey);
        platform::win32::update_command_hotkeys(&settings.hotkeys);
        let flag = toggle_requested.clone();
        let wake_hk = wake.clone();
        platform::win32::start_global_hotkey(Arc::new(move || {
            flag.store(true, Ordering::Release);
            wake_hk();
        }));
    }

    // 5. Launch borderless, transparent, Windows 11 Acrylic + Liquid Glass palette
    let initial_h = if settings.compact_mode {
        COMPACT_HEIGHT
    } else {
        PANEL_HEIGHT
    };
    let options = Options {
        title: "Atlas".into(),
        size: (PANEL_WIDTH, initial_h),
        min_size: (PANEL_WIDTH, COMPACT_HEIGHT),
        vsync: true,
        low_power: true,
        visible: true,
        decorations: false,
        transparent: true,
        resizable: false,
        always_on_top: true,
        center_on_screen: false,
        title_bar_follows_theme: false,
        ..Options::default()
    };

    #[cfg(windows)]
    let shell_icons = ShellIconCache::new(wake.clone());

    let app = AtlasApp::new(
        dir,
        settings,
        frecency,
        apps,
        clipboard,
        #[cfg(windows)]
        shell_icons,
        toggle_requested,
        waker_slot,
    );
    run(options, app)
}
