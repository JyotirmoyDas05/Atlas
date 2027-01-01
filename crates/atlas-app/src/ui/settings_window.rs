//! Standalone taskbar Settings window (`atlas --settings [--tab <tab>]`),
//! matching Raycast's independent Settings app window with taskbar presence,
//! minimize/close controls, and live `settings.json` sync with the main launcher.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rust_glass::{Options, Waker, prelude::*, run};

use crate::platform::emoji::EmojiRasterCache;
use crate::platform::icons::ShellIconCache;
use crate::services::apps::{AppEntry, scan_extra_app_scopes, scan_installed_apps};
use crate::services::calculator::{CalculatorHistoryStore, CurrencyRateCache};
use crate::services::clipboard::ClipboardStore;
use crate::services::commands::{BuiltinCommand, BuiltinCommandId, builtin_commands};
use crate::services::emoji::EmojiStore;
use crate::services::frecency::FrecencyStore;
use crate::services::settings::{AtlasSettings, CornerStyle, ThemeStyle};
use crate::services::window_mgmt::{WindowCommandId, WmIconGlyph};
use crate::sync::MutexExt;
use crate::theme::{
    LINUX_ROUNDED_RADIUS, PaletteTokens, SF_PRO_BOLD, SF_PRO_MEDIUM, SF_PRO_REGULAR,
    SF_PRO_SEMIBOLD, WINDOW_RADIUS,
};
use crate::ui::nucleo_icons::{
    BrandAsset, SettingsIconKind, render_brand_asset, render_command_icon, render_settings_icon,
    render_wm_command_icon,
};
use crate::ui::settings_view::{
    SETTINGS_HEIGHT, SETTINGS_WIDTH, SettingsAction, SettingsTab, SettingsUiState,
    draw_settings_window, handle_settings_keyboard,
};

pub fn parse_settings_tab_arg(s: &str) -> Option<SettingsTab> {
    match s.trim().to_ascii_lowercase().as_str() {
        "general" => Some(SettingsTab::General),
        "apps" | "applications" => Some(SettingsTab::Applications),
        "calculator" | "calc" => Some(SettingsTab::Calculator),
        "clipboard" => Some(SettingsTab::Clipboard),
        "files" | "filesearch" | "file-search" => Some(SettingsTab::FileSearch),
        "emoji" => Some(SettingsTab::Emoji),
        "commands" => Some(SettingsTab::Commands),
        "quicklinks" => Some(SettingsTab::Quicklinks),
        "snippets" => Some(SettingsTab::Snippets),
        "window-management" | "window-management:create-command" | "window-management:create-layout" | "wm" => {
            Some(SettingsTab::WindowManagement)
        }
        "backup" => Some(SettingsTab::Backup),
        "about" => Some(SettingsTab::About),
        _ => None,
    }
}

pub fn settings_tab_slug(tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::General => "general",
        SettingsTab::Applications => "apps",
        SettingsTab::Calculator => "calculator",
        SettingsTab::Clipboard => "clipboard",
        SettingsTab::FileSearch => "files",
        SettingsTab::Emoji => "emoji",
        SettingsTab::Commands => "commands",
        SettingsTab::Quicklinks => "quicklinks",
        SettingsTab::Snippets => "snippets",
        SettingsTab::WindowManagement => "window-management",
        SettingsTab::Backup => "backup",
        SettingsTab::About => "about",
    }
}

pub fn run_settings_window(
    data_dir: PathBuf,
    initial_tab_slug: Option<String>,
) -> Result<(), String> {
    let settings = AtlasSettings::load(&data_dir);
    let waker_slot: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
    let wake: Arc<dyn Fn() + Send + Sync> = {
        let slot = waker_slot.clone();
        Arc::new(move || {
            if let Some(w) = slot.lock_ok().as_ref() {
                w.wake();
            }
        })
    };

    let apps: Arc<Mutex<Arc<[AppEntry]>>> = Arc::new(Mutex::new(Arc::from(Vec::new())));
    {
        let apps_ref = apps.clone();
        let wake_apps = wake.clone();
        let extra_scopes = settings.app_search_scopes.clone();
        std::thread::spawn(move || {
            let mut scanned = scan_installed_apps();
            for extra in scan_extra_app_scopes(&extra_scopes) {
                if !scanned
                    .iter()
                    .any(|a| a.launch_target.eq_ignore_ascii_case(&extra.launch_target))
                {
                    scanned.push(extra);
                }
            }
            *apps_ref.lock_ok() = Arc::from(scanned);
            wake_apps();
        });
    }

    let clipboard = ClipboardStore::load(&data_dir, settings.clipboard_retention_days);
    let emoji_store = EmojiStore::load(&data_dir);
    let frecency = FrecencyStore::load(&data_dir);
    let calc_history = CalculatorHistoryStore::load(&data_dir);
    let calc_rates = CurrencyRateCache::load(&data_dir);
    let shell_icons = ShellIconCache::new(wake.clone());
    let emoji_raster = EmojiRasterCache::new(wake);

    let options = Options {
        title: "Atlas Settings".into(),
        size: (SETTINGS_WIDTH, SETTINGS_HEIGHT),
        min_size: (SETTINGS_WIDTH, SETTINGS_HEIGHT),
        vsync: true,
        low_power: true,
        visible: true,
        decorations: false,
        transparent: true,
        resizable: false,
        always_on_top: false,
        center_on_screen: true,
        title_bar_follows_theme: false,
        icon: crate::platform::build_app_window_icon(),
        ..Options::default()
    };

    let mut ui_state = SettingsUiState::default();
    if let Some(slug) = initial_tab_slug.as_deref() {
        if slug.eq_ignore_ascii_case("window-management:create-command") {
            ui_state.open_wm_create_command(None);
        } else if slug.eq_ignore_ascii_case("window-management:create-layout") {
            ui_state.open_wm_create_layout(None);
        } else if let Some(tab) = parse_settings_tab_arg(slug) {
            ui_state.select_tab(tab, None);
        }
    }

    let app = SettingsWindowApp {
        data_dir,
        settings,
        ui_state,
        apps,
        commands: builtin_commands(),
        clipboard,
        emoji_store,
        frecency,
        calc_history,
        calc_rates,
        shell_icons,
        emoji_raster,
        gpu_icons: HashMap::new(),
        gpu_emojis: HashMap::new(),
        fonts_loaded: false,
        brand_loaded: false,
        pending_chrome_sync: false,
        caret_blink_anchor: 0.0,
        toast: None,
        last_tab_poll: 0.0,
        waker_registered: false,
        waker_slot,
    };

    run(options, app)
}

struct ToastBanner {
    message: String,
    accent: Color,
    until: f64,
}

struct SettingsWindowApp {
    data_dir: PathBuf,
    settings: AtlasSettings,
    ui_state: SettingsUiState,
    apps: Arc<Mutex<Arc<[AppEntry]>>>,
    commands: Vec<BuiltinCommand>,
    clipboard: ClipboardStore,
    emoji_store: EmojiStore,
    frecency: FrecencyStore,
    calc_history: CalculatorHistoryStore,
    calc_rates: CurrencyRateCache,
    shell_icons: ShellIconCache,
    emoji_raster: EmojiRasterCache,
    gpu_icons: HashMap<String, ImageId>,
    gpu_emojis: HashMap<String, ImageId>,
    fonts_loaded: bool,
    brand_loaded: bool,
    pending_chrome_sync: bool,
    caret_blink_anchor: f64,
    toast: Option<ToastBanner>,
    last_tab_poll: f64,
    waker_registered: bool,
    waker_slot: Arc<Mutex<Option<Waker>>>,
}

impl SettingsWindowApp {
    fn show_toast(&mut self, msg: impl Into<String>, accent: Color, now: f64) {
        self.toast = Some(ToastBanner {
            message: msg.into(),
            accent,
            until: now + 2.4,
        });
    }

    fn apply_action(&mut self, act: SettingsAction, ctx: &mut Context) {
        match act {
            SettingsAction::None => {}
            SettingsAction::Close => ctx.close_window(),
            SettingsAction::Changed {
                chrome_changed,
                launch_login_changed,
                apps_changed,
                ..
            } => {
                self.settings.save(&self.data_dir);
                if chrome_changed {
                    self.pending_chrome_sync = true;
                }
                if launch_login_changed {
                    crate::platform::os::set_launch_at_login(self.settings.launch_at_login);
                }
                if apps_changed {
                    let apps_ref = self.apps.clone();
                    let extra_scopes = self.settings.app_search_scopes.clone();
                    let slot = self.waker_slot.clone();
                    std::thread::spawn(move || {
                        let mut scanned = scan_installed_apps();
                        for extra in scan_extra_app_scopes(&extra_scopes) {
                            if !scanned
                                .iter()
                                .any(|a| a.launch_target.eq_ignore_ascii_case(&extra.launch_target))
                            {
                                scanned.push(extra);
                            }
                        }
                        *apps_ref.lock_ok() = Arc::from(scanned);
                        if let Some(w) = slot.lock_ok().as_ref() {
                            w.wake();
                        }
                    });
                }
            }
            SettingsAction::ResetFrecency => {
                self.frecency.clear();
                self.show_toast("Reset learned ranking", Color::hex(0x34D399), ctx.time);
            }
            SettingsAction::ClearClipboardHistory => {
                self.clipboard.clear_unpinned();
                self.show_toast("Cleared unpinned clipboard history", Color::hex(0x34D399), ctx.time);
            }
            SettingsAction::ClearCalculatorHistory => {
                self.calc_history.clear_all();
                self.show_toast("Cleared calculator history", Color::hex(0x34D399), ctx.time);
            }
            SettingsAction::RefreshExchangeRates => {
                self.calc_rates.force_refresh_async();
                self.show_toast("Refreshing exchange rates…", Color::hex(0x60A5FA), ctx.time);
            }
            SettingsAction::ResetEmojiUsage => {
                self.emoji_store.clear_all_usage();
                self.show_toast("Reset emoji frequency & pins", Color::hex(0x34D399), ctx.time);
            }
            SettingsAction::RebuildFileIndex => {
                self.settings.save(&self.data_dir);
                self.show_toast("Saved search scopes", Color::hex(0x60A5FA), ctx.time);
            }
            SettingsAction::ReloadAllFromDisk => {
                self.settings = AtlasSettings::load(&self.data_dir);
                self.pending_chrome_sync = true;
                self.show_toast("Reloaded settings from disk", Color::hex(0x34D399), ctx.time);
            }
            SettingsAction::ResetDefaults => {
                self.settings = AtlasSettings::default();
                self.settings.save(&self.data_dir);
                crate::platform::os::set_launch_at_login(self.settings.launch_at_login);
                self.pending_chrome_sync = true;
                self.show_toast("Restored factory defaults", Color::hex(0x34D399), ctx.time);
            }
            SettingsAction::OpenFeedback => {
                crate::platform::os::open_path_or_app(
                    "https://github.com/JyotirmoyDas05/Atlas/issues/new/choose",
                );
            }
            SettingsAction::Toast(msg) => self.show_toast(msg, Color::hex(0x34D399), ctx.time),
            SettingsAction::ErrorToast(msg) => self.show_toast(msg, Color::hex(0xF87171), ctx.time),
        }
    }

    fn poll_tab_request(&mut self, now: f64) {
        if now - self.last_tab_poll < 0.35 {
            return;
        }
        self.last_tab_poll = now;
        let tab_file = self.data_dir.join("settings_tab.txt");
        if let Ok(raw) = std::fs::read_to_string(&tab_file) {
            let _ = std::fs::remove_file(&tab_file);
            let trimmed = raw.trim();
            if trimmed.eq_ignore_ascii_case("window-management:create-command") {
                self.ui_state.open_wm_create_command(None);
            } else if trimmed.eq_ignore_ascii_case("window-management:create-layout") {
                self.ui_state.open_wm_create_layout(None);
            } else if let Some(tab) = parse_settings_tab_arg(trimmed) {
                self.ui_state.select_tab(tab, None);
            }
        }
    }

    fn load_static_icons(&mut self, ctx: &mut Context) {
        for kind in [
            SettingsIconKind::Applications,
            SettingsIconKind::Calculator,
            SettingsIconKind::Commands,
            SettingsIconKind::Quicklinks,
            SettingsIconKind::Snippets,
            SettingsIconKind::WindowManagement,
            SettingsIconKind::Backup,
            SettingsIconKind::About,
        ] {
            let (w, h, rgba) = render_settings_icon(kind);
            let id = ctx.add_image(w, h, rgba);
            self.gpu_icons.insert(format!("set_icon:{kind:?}"), id);
        }
        for &wm_cmd in WindowCommandId::ALL {
            let (w, h, rgba) = render_wm_command_icon(wm_cmd.icon_glyph());
            let id = ctx.add_image(w, h, rgba);
            self.gpu_icons.insert(wm_cmd.icon_key(), id);
        }
        {
            let (w, h, rgba) =
                render_wm_command_icon(WmIconGlyph::Box(0.16, 0.16, 0.68, 0.68));
            let id = ctx.add_image(w, h, rgba);
            self.gpu_icons.insert("wm_icon:custom".into(), id);
            let (w, h, rgba) = render_wm_command_icon(WmIconGlyph::CreateLayout);
            let id = ctx.add_image(w, h, rgba);
            self.gpu_icons.insert("wm_icon:layout".into(), id);
        }
        for cmd_id in [
            BuiltinCommandId::ClipboardHistory,
            BuiltinCommandId::CalculatorHistory,
            BuiltinCommandId::PasteSequentially,
            BuiltinCommandId::ResetPasteSequence,
            BuiltinCommandId::SearchEmoji,
            BuiltinCommandId::SearchFiles,
            BuiltinCommandId::AtlasSettings,
            BuiltinCommandId::SendFeedback,
            BuiltinCommandId::ToggleCompactMode,
            BuiltinCommandId::ToggleAppearance,
            BuiltinCommandId::LockScreen,
            BuiltinCommandId::EmptyRecycleBin,
            BuiltinCommandId::WindowsSettings,
            BuiltinCommandId::QuitAtlas,
        ] {
            let (w, h, rgba) = render_command_icon(cmd_id);
            let id = ctx.add_image(w, h, rgba);
            self.gpu_icons.insert(format!("nucleo:{cmd_id:?}"), id);
        }
        if let Some((w, h, rgba)) = render_brand_asset(BrandAsset::IconDark, 128) {
            let id = ctx.add_image(w, h, rgba);
            self.gpu_icons.insert("brand:icon_dark".into(), id);
        }
        if let Some((w, h, rgba)) = render_brand_asset(BrandAsset::IconLight, 128) {
            let id = ctx.add_image(w, h, rgba);
            self.gpu_icons.insert("brand:icon_light".into(), id);
        }
    }
}

impl Drop for SettingsWindowApp {
    fn drop(&mut self) {
        self.ui_state.close_hotkey_recorder();
    }
}

impl App for SettingsWindowApp {
    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        self.ui_state.close_hotkey_recorder();
        true
    }

    fn window_created(&mut self, window: &rust_glass::winit::window::Window) {
        let squircle = self.settings.corner_style == CornerStyle::Squircle;
        let opaque = self.settings.theme_style == ThemeStyle::Opaque;
        crate::platform::os::apply_app_window_chrome(window, self.settings.dark, squircle, opaque);
    }

    fn window_shown(&mut self, window: &rust_glass::winit::window::Window) {
        let squircle = self.settings.corner_style == CornerStyle::Squircle;
        let opaque = self.settings.theme_style == ThemeStyle::Opaque;
        crate::platform::os::apply_app_window_chrome(window, self.settings.dark, squircle, opaque);
    }

    fn window_resized(&mut self, window: &rust_glass::winit::window::Window) {
        if window.is_minimized() == Some(true) || window.inner_size().width == 0 {
            return;
        }
        let squircle = self.settings.corner_style == CornerStyle::Squircle;
        let opaque = self.settings.theme_style == ThemeStyle::Opaque;
        crate::platform::os::apply_app_window_chrome(window, self.settings.dark, squircle, opaque);
    }

    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        if !self.waker_registered
            && let Some(w) = ctx.waker()
        {
            *self.waker_slot.lock_ok() = Some(w.clone());
            self.calc_rates.set_waker(w.clone());
            crate::platform::os::set_hotkey_recording_wake(Some(Arc::new(move || w.wake())));
            self.waker_registered = true;
        }
        // Safety: if Settings loses focus while recording, unhook WH_KEYBOARD_LL immediately
        if !ctx.input.focused && self.ui_state.is_recording_hotkey() {
            self.ui_state.close_hotkey_recorder();
        }
        if !self.fonts_loaded {
            ctx.add_font(SF_PRO_REGULAR.to_vec());
            ctx.add_font(SF_PRO_MEDIUM.to_vec());
            ctx.add_font(SF_PRO_SEMIBOLD.to_vec());
            ctx.add_font(SF_PRO_BOLD.to_vec());
            self.fonts_loaded = true;
        }
        if !self.brand_loaded {
            self.load_static_icons(ctx);
            self.brand_loaded = true;
        }

        if self.pending_chrome_sync {
            self.pending_chrome_sync = false;
            ctx.theme.dark = self.settings.dark;
            ctx.show_window();
        }

        self.poll_tab_request(ctx.time);
        ctx.request_repaint_after(Duration::from_millis(500));

        let tokens = PaletteTokens::new(
            self.settings.dark,
            self.settings.corner_style,
            self.settings.theme_style,
        )
        .with_glass_tint(self.settings.glass_tint);
        ctx.theme.dark = self.settings.dark;
        ctx.theme.windows_rounded = tokens.is_rounded();
        ctx.theme.reduce_motion = !self.settings.animations_enabled;
        ctx.theme.reduce_transparency = tokens.is_opaque();
        ctx.theme.glass_tint = self.settings.glass_tint;
        ctx.theme.regular = tokens.floating_glass();
        ctx.clear_color = tokens.panel_scrim();

        let screen = ctx.screen;
        if screen.width() < 100.0 || screen.height() < 100.0 {
            return;
        }
        if !tokens.is_rounded() || cfg!(unix) {
            ctx.clear_color = Color::TRANSPARENT;
            let corner = if tokens.is_rounded() {
                Corner::Circular(LINUX_ROUNDED_RADIUS)
            } else {
                Corner::Radius(WINDOW_RADIUS)
            };
            let fill_color = if tokens.is_rounded() {
                tokens.panel_scrim()
            } else {
                tokens.squircle_scrim()
            };
            let bg_layer = ctx.layer(Id::new("settings_win_bg"), Order::Background);
            ctx.painter(bg_layer, screen).fill(screen, corner, fill_color);
            let rim_layer = ctx.layer(Id::new("settings_win_rim"), Order::Tooltip);
            ctx.painter(rim_layer, screen).stroke(screen, corner, 1.0, tokens.border());
        }

        let apps_snap = Arc::clone(&self.apps.lock_ok());

        // Pre-resolve native app icons for the Applications tab
        for app in apps_snap.iter().take(64) {
            if !self.gpu_icons.contains_key(&app.icon_key)
                && let Some(px) = self.shell_icons.get_or_request_app(
                    &app.icon_key,
                    &app.launch_target,
                    app.file_path.as_deref(),
                )
            {
                let id = ctx.add_image(px.width, px.height, px.rgba);
                self.gpu_icons.insert(app.icon_key.clone(), id);
            }
        }

        let kb_act = handle_settings_keyboard(
            ctx,
            &mut self.ui_state,
            &mut self.settings,
            &apps_snap,
            &self.commands,
            &mut self.caret_blink_anchor,
        );
        self.apply_action(kb_act, ctx);

        let rates_status = self.calc_rates.freshness_label(true, false);
        let frec_empty = self.frecency.is_empty();
        let dark = self.settings.dark;
        let ui_act = draw_settings_window(
            ctx,
            &mut self.ui_state,
            &mut self.settings,
            &self.data_dir,
            &apps_snap,
            &self.commands,
            &self.gpu_icons,
            &self.emoji_raster,
            &mut self.gpu_emojis,
            frec_empty,
            &rates_status,
            tokens,
            dark,
            self.caret_blink_anchor,
            &self.waker_slot,
        );
        self.apply_action(ui_act, ctx);

        if let Some(t) = &self.toast {
            if ctx.time >= t.until {
                self.toast = None;
            } else {
                let toast_layer = ctx.layer(Id::new("settings_win_toast"), Order::Toast);
                let style = TextStyle::new(13.0).weight(Weight::Medium);
                let lbl = ctx.text.layout(&t.message, &style);
                let pill_w = (lbl.size.x + 42.0).min(screen.width() - 24.0);
                let pill_r = Rect::from_center_size(
                    vec2(screen.center().x, screen.max.y - 34.0),
                    vec2(pill_w, 34.0),
                );
                let mut p = ctx.painter(toast_layer, screen);
                p.fill(pill_r, Corner::Capsule, tokens.elevated_surface());
                p.stroke(pill_r, Corner::Capsule, 1.0, t.accent.fade(0.42));
                p.fill(
                    Rect::from_center_size(
                        vec2(pill_r.min.x + 17.0, pill_r.center().y),
                        vec2(7.0, 7.0),
                    ),
                    Corner::Capsule,
                    t.accent,
                );
                p.text(
                    vec2(pill_r.min.x + 30.0, pill_r.center().y - lbl.size.y * 0.5),
                    &lbl,
                    tokens.text_primary(),
                );
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
    }
}
