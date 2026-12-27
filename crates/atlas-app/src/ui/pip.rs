//! Floating always-on-top Picture-in-Picture (PiP) video window with Liquid Glass controls.
//! Spawned via `atlas.exe --pip <video_path> [--pos <secs>]` so it floats independently
//! outside the Atlas command palette even when Atlas is hidden.

use std::sync::{Arc, Mutex};

use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::popup::popup;
use rust_glass::{Options, Waker, run};

use crate::platform::media_player::{InlineMediaPlayer, format_duration};
use crate::services::settings::{CornerStyle, ThemeStyle};
use crate::theme::PaletteTokens;

pub const PIP_WIDTH: f32 = 432.0;
pub const PIP_HEIGHT: f32 = 252.0;

const PIP_SPEED_POPUP: &str = "atlas_pip_speed_popup";
const SF_PRO_REGULAR: &[u8] = include_bytes!("../../assets/fonts/SF-Pro-Display-Regular.otf");
const SF_PRO_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/SF-Pro-Display-Medium.otf");
const SF_PRO_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/SF-Pro-Display-Semibold.otf");

pub fn run_pip_window(
    path: String,
    start_pos: f64,
    dark: bool,
    theme_style: ThemeStyle,
) -> Result<(), String> {
    let waker_slot: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
    let options = Options {
        title: "Atlas Picture-in-Picture".into(),
        size: (PIP_WIDTH, PIP_HEIGHT),
        min_size: (320.0, 190.0),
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
    let app = PipApp::new(path, start_pos, dark, theme_style, waker_slot);
    run(options, app)
}

struct PipApp {
    path: String,
    start_pos: f64,
    dark: bool,
    theme_style: ThemeStyle,
    waker_slot: Arc<Mutex<Option<Waker>>>,
    waker_registered: bool,
    player: Option<InlineMediaPlayer>,
    frame_img: Option<(ImageId, u32, u32)>,
    last_seq: u64,
    #[cfg(windows)]
    hwnd: isize,
}

impl PipApp {
    fn new(
        path: String,
        start_pos: f64,
        dark: bool,
        theme_style: ThemeStyle,
        waker_slot: Arc<Mutex<Option<Waker>>>,
    ) -> Self {
        Self {
            path,
            start_pos,
            dark,
            theme_style,
            waker_slot,
            waker_registered: false,
            player: None,
            frame_img: None,
            last_seq: 0,
            #[cfg(windows)]
            hwnd: 0,
        }
    }
}

impl App for PipApp {
    fn setup(&mut self, ctx: &mut Context) {
        ctx.capture_tab = false;
        ctx.add_font(SF_PRO_REGULAR.to_vec());
        ctx.add_font(SF_PRO_MEDIUM.to_vec());
        ctx.add_font(SF_PRO_SEMIBOLD.to_vec());
    }

    fn window_created(&mut self, window: &rust_glass::winit::window::Window) {
        let opaque = self.theme_style == ThemeStyle::Opaque;
        crate::platform::os::apply_window_chrome(window, self.dark, false, opaque);
        crate::platform::os::position_bottom_right(window);
        #[cfg(windows)]
        {
            self.hwnd = crate::platform::os::window_hwnd(window);
        }
    }

    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        if let Some(p) = self.player.take() {
            p.stop();
        }
        true
    }

    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        if !self.waker_registered
            && let Some(w) = ctx.waker()
        {
            *self.waker_slot.lock().unwrap() = Some(w);
            self.waker_registered = true;
        }
        if self.player.is_none() {
            let player = InlineMediaPlayer::open(&self.path, true, self.waker_slot.clone());
            if self.start_pos > 0.1 {
                player.seek(self.start_pos);
            }
            player.toggle_play();
            self.player = Some(player);
        }

        let tokens = PaletteTokens::new(self.dark, CornerStyle::Squircle, self.theme_style);
        ctx.theme.dark = self.dark;
        ctx.theme.reduce_transparency = tokens.is_opaque();
        ctx.theme.regular = tokens.floating_glass();
        ctx.clear_color = if tokens.is_opaque() {
            Color::hex(0x0A0A0C)
        } else {
            Color::rgba(0.04, 0.04, 0.05, 0.94)
        };

        if ctx.input.take_key(Key::Escape) {
            if let Some(p) = self.player.take() {
                p.stop();
            }
            ctx.close_window();
            return;
        }
        if ctx.input.take_key(Key::Space)
            && let Some(p) = &self.player
        {
            p.toggle_play();
        }

        if let Some(p) = &self.player {
            if let Some((seq, fw, fh, rgba)) = p.take_new_frame(self.last_seq) {
                if let Some((old, _, _)) = self.frame_img.take() {
                    ctx.remove_image(old);
                }
                self.frame_img = Some((ctx.add_image(fw, fh, rgba), fw, fh));
                self.last_seq = seq;
            }
            if p.is_playing() {
                ctx.request_repaint_after(std::time::Duration::from_millis(33));
            }
        }

        let screen = ctx.screen;
        let bg_layer = ctx.layer(Id::new("pip_video"), Order::Content);

        // Video surface (draggable to reposition the floating PiP window!)
        let drag_r = rect(0.0, 0.0, screen.width(), screen.height() - 48.0);
        let drag_resp = ctx.interact(Id::new("pip_drag"), drag_r, screen, bg_layer, Sense::Drag);
        if drag_resp.pressed {
            #[cfg(windows)]
            if self.hwnd != 0 {
                crate::platform::os::start_window_drag(self.hwnd);
            }
            #[cfg(not(windows))]
            ctx.drag_window();
        }

        if let Some((img, iw, ih)) = self.frame_img {
            let scale = (screen.width() / iw as f32).min(screen.height() / ih as f32);
            let fitted = Rect::from_center_size(screen.center(), vec2(iw as f32 * scale, ih as f32 * scale));
            let mut p = ctx.painter(bg_layer, screen);
            p.image(
                fitted,
                Corner::Radius(0.0),
                img,
                Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                Color::WHITE,
            );
        }

        let bar_layer = ctx.layer(Id::new("pip_controls"), Order::Bar);

        // Top-right Liquid Glass close button
        let close_r = rect(screen.max.x - 36.0, 10.0, 26.0, 26.0);
        let close_resp = ctx.interact(Id::new("pip_close"), close_r, screen, bar_layer, Sense::Click);
        if close_resp.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        {
            let mut g = Glass::new(close_r, Corner::Capsule, tokens.floating_glass());
            g.darkness = if self.dark { 1.0 } else { 0.0 };
            ctx.prepare_glass(Id::new("glass_pip_close"), &mut g, false);
            let mut p = ctx.painter(bar_layer, screen);
            tokens.draw_glass_surface(&mut p, &g, close_r, Corner::Capsule);
            p.icon(close_r.center(), 12.5, Icon::Close, tokens.text_primary());
        }
        if close_resp.clicked {
            if let Some(p) = self.player.take() {
                p.stop();
            }
            ctx.close_window();
            return;
        }

        // Bottom floating Liquid Glass control bar (Play/Pause, Scrubber, Time, Mute, Speed)
        let speed_id = Id::new(PIP_SPEED_POPUP);
        let bar_r = rect(14.0, screen.max.y - 42.0, screen.width() - 28.0, 32.0);
        let cy = bar_r.center().y;
        let play_r = Rect::from_center_size(vec2(bar_r.min.x + 17.0, cy), vec2(24.0, 24.0));
        let dots_r = Rect::from_center_size(vec2(bar_r.max.x - 16.0, cy), vec2(24.0, 24.0));
        let mute_r = Rect::from_center_size(vec2(bar_r.max.x - 40.0, cy), vec2(24.0, 24.0));

        let (playing, muted, dur, pos, cur_speed) = match &self.player {
            Some(p) => (p.is_playing(), p.is_muted(), p.duration_secs(), p.position_secs(), p.speed()),
            None => (false, false, 0.0, 0.0, 1.0),
        };
        let frac = if dur > 0.05 { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let time_str = if dur > 0.0 {
            format!("{}/{}", format_duration(pos), format_duration(dur))
        } else {
            format_duration(pos)
        };
        let time_l = ctx.text.layout(&time_str, &TextStyle::new(10.0).weight(Weight::Medium));
        let time_x = mute_r.min.x - time_l.size.x - 6.0;
        let scrub_left = play_r.max.x + 4.0;
        let scrub_right = (time_x - 8.0).max(scrub_left + 20.0);
        let scrub_hit = rect(scrub_left, bar_r.min.y, scrub_right - scrub_left, bar_r.height());

        let play_resp = ctx.interact(Id::new("pip_play"), play_r, screen, bar_layer, Sense::Click);
        let scrub_resp = ctx.interact(Id::new("pip_scrub"), scrub_hit, screen, bar_layer, Sense::Drag);
        let mute_resp = ctx.interact(Id::new("pip_mute"), mute_r, screen, bar_layer, Sense::Click);
        let dots_resp = ctx.interact(Id::new("pip_dots"), dots_r, screen, bar_layer, Sense::Click);

        if play_resp.hovered || scrub_resp.hovered || mute_resp.hovered || dots_resp.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        if play_resp.clicked
            && let Some(p) = &self.player
        {
            p.toggle_play();
        }
        if (scrub_resp.pressed || scrub_resp.held)
            && dur > 0.05
            && let (Some(pt), Some(p)) = (scrub_resp.pointer, &self.player)
        {
            let t = ((pt.x - scrub_left) / (scrub_right - scrub_left).max(1.0)).clamp(0.0, 1.0) as f64;
            p.seek(t * dur);
        }
        if mute_resp.clicked
            && let Some(p) = &self.player
        {
            p.toggle_mute();
        }
        if dots_resp.clicked {
            let next = !ctx.popup_open(speed_id);
            ctx.set_popup(speed_id, next);
        }

        {
            let mut g = Glass::new(bar_r, Corner::Capsule, tokens.floating_glass());
            g.darkness = if self.dark { 1.0 } else { 0.0 };
            ctx.prepare_glass(Id::new("glass_pip_bar"), &mut g, false);
            let mut p = ctx.painter(bar_layer, screen);
            tokens.draw_glass_surface(&mut p, &g, bar_r, Corner::Capsule);
            p.icon(
                play_r.center(),
                13.5,
                if playing { Icon::Pause } else { Icon::Play },
                tokens.text_primary(),
            );
            let track_r = rect(scrub_left, cy - 1.75, scrub_right - scrub_left, 3.5);
            p.fill(track_r, Corner::Capsule, tokens.text_tertiary().fade(0.45));
            let fill_w = (track_r.width() * frac).max(0.0);
            if fill_w > 0.5 {
                p.fill(rect(track_r.min.x, track_r.min.y, fill_w, track_r.height()), Corner::Capsule, tokens.text_primary());
            }
            p.fill(Rect::from_center_size(vec2(track_r.min.x + fill_w, cy), vec2(7.0, 7.0)), Corner::Capsule, tokens.text_primary());
            p.text(vec2(time_x, cy - time_l.size.y * 0.5), &time_l, tokens.text_secondary());
            p.icon(mute_r.center(), 13.0, Icon::Volume, if muted { tokens.text_tertiary() } else { tokens.text_secondary() });
            if muted {
                let c = mute_r.center();
                p.line(vec2(c.x - 5.5, c.y + 5.5), vec2(c.x + 5.5, c.y - 5.5), 1.4, Color::RED.fade(0.88));
            }
            let dc = dots_r.center();
            for dx in [-4.0_f32, 0.0, 4.0] {
                p.fill(Rect::from_center_size(vec2(dc.x + dx, dc.y), vec2(2.3, 2.3)), Corner::Capsule, tokens.text_secondary());
            }
        }

        let mut picked_speed: Option<f32> = None;
        popup(ctx, speed_id, dots_r, 150.0, |ui| {
            for &(spd, lbl) in &[
                (0.5_f32, "Speed 0.5×"),
                (1.0_f32, "Speed 1×"),
                (1.25_f32, "Speed 1.25×"),
                (1.5_f32, "Speed 1.5×"),
                (2.0_f32, "Speed 2×"),
            ] {
                let mut item = MenuItem::new(lbl);
                if (cur_speed - spd).abs() < 0.05 {
                    item = item.checked(true);
                }
                if ui.add(item).clicked() {
                    picked_speed = Some(spd);
                }
            }
        });
        if let Some(spd) = picked_speed {
            ctx.set_popup(speed_id, false);
            if let Some(p) = &self.player {
                p.set_speed(spd);
            }
        }
    }
}
