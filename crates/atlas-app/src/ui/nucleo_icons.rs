//! Nucleo-style multi-layer Glass / Duotone 64x64 vector icons rasterized with `zeno`.
//! Each icon combines a rich gradient origin layer, a translucent frosted-glass front layer,
//! and a top-fading specular rim highlight so built-in commands match native OS app icon weight.

use rust_glass::zeno::{Cap, Fill, Join, Mask, Stroke, Transform};

use crate::services::commands::BuiltinCommandId;
use crate::services::window_mgmt::WmIconGlyph;

const SIZE: u32 = 64;

struct Canvas {
    /// Premultiplied linear-ish RGBA during compositing, converted to straight RGBA8 on finish.
    buf: Vec<[f32; 4]>,
}

impl Canvas {
    fn new() -> Self {
        Self {
            buf: vec![[0.0; 4]; (SIZE * SIZE) as usize],
        }
    }

    fn raster_fill(path: &str) -> Vec<u8> {
        let mut mask = vec![0u8; (SIZE * SIZE) as usize];
        let scale = Transform::scale(SIZE as f32 / 24.0, SIZE as f32 / 24.0);
        Mask::new(path)
            .size(SIZE, SIZE)
            .transform(Some(scale))
            .style(Fill::NonZero)
            .render_into(&mut mask, None);
        mask
    }

    fn raster_stroke(path: &str, width: f32) -> Vec<u8> {
        let mut mask = vec![0u8; (SIZE * SIZE) as usize];
        let scale = Transform::scale(SIZE as f32 / 24.0, SIZE as f32 / 24.0);
        Mask::new(path)
            .size(SIZE, SIZE)
            .transform(Some(scale))
            .style(Stroke::new(width).cap(Cap::Round).join(Join::Round))
            .render_into(&mut mask, None);
        mask
    }

    /// Blends a coverage mask with a vertical gradient `top -> bot` (straight RGBA 0..1).
    fn composite_gradient(&mut self, mask: &[u8], top: [f32; 4], bot: [f32; 4]) {
        for y in 0..SIZE {
            let t = y as f32 / (SIZE - 1) as f32;
            let sr = top[0] + (bot[0] - top[0]) * t;
            let sg = top[1] + (bot[1] - top[1]) * t;
            let sb = top[2] + (bot[2] - top[2]) * t;
            let sa_base = top[3] + (bot[3] - top[3]) * t;
            let row = (y * SIZE) as usize;
            for x in 0..SIZE as usize {
                let cov = mask[row + x] as f32 / 255.0;
                if cov <= 0.001 {
                    continue;
                }
                let sa = sa_base * cov;
                let dst = &mut self.buf[row + x];
                let inv = 1.0 - sa;
                dst[0] = sr * sa + dst[0] * inv;
                dst[1] = sg * sa + dst[1] * inv;
                dst[2] = sb * sa + dst[2] * inv;
                dst[3] = sa + dst[3] * inv;
            }
        }
    }

    fn fill_grad(&mut self, path: &str, top: [f32; 4], bot: [f32; 4]) {
        let mask = Self::raster_fill(path);
        self.composite_gradient(&mask, top, bot);
    }

    fn stroke_grad(&mut self, path: &str, width: f32, top: [f32; 4], bot: [f32; 4]) {
        let mask = Self::raster_stroke(path, width);
        self.composite_gradient(&mask, top, bot);
    }

    /// Draws the signature Nucleo frosted glass layer + top-fading specular rim stroke.
    fn glass_layer(&mut self, path: &str, tint: [f32; 3]) {
        // Subtle drop shadow directly behind glass layer for physical separation
        let shadow_mask = Self::raster_fill(path);
        self.composite_gradient(&shadow_mask, [0.0, 0.0, 0.0, 0.22], [0.0, 0.0, 0.0, 0.34]);

        // Translucent frosted glass fill (tinted softly toward the accent)
        let top = [
            0.92 * 0.72 + tint[0] * 0.28,
            0.93 * 0.72 + tint[1] * 0.28,
            0.96 * 0.72 + tint[2] * 0.28,
            0.74,
        ];
        let bot = [
            0.74 * 0.65 + tint[0] * 0.35,
            0.75 * 0.65 + tint[1] * 0.35,
            0.80 * 0.65 + tint[2] * 0.35,
            0.48,
        ];
        self.composite_gradient(&shadow_mask, top, bot);

        // Specular top-fading white rim light
        self.stroke_grad(path, 0.85, [1.0, 1.0, 1.0, 0.92], [1.0, 1.0, 1.0, 0.08]);
    }

    /// Returns straight (non-premultiplied) RGBA8 pixels ready for `Context::add_image`.
    fn into_rgba(self) -> (u32, u32, Vec<u8>) {
        let mut out = Vec::with_capacity((SIZE * SIZE * 4) as usize);
        for px in self.buf {
            let a = px[3].clamp(0.0, 1.0);
            let (r, g, b) = if a > 0.001 {
                (
                    (px[0] / a).clamp(0.0, 1.0),
                    (px[1] / a).clamp(0.0, 1.0),
                    (px[2] / a).clamp(0.0, 1.0),
                )
            } else {
                (0.0, 0.0, 0.0)
            };
            out.push((r * 255.0).round() as u8);
            out.push((g * 255.0).round() as u8);
            out.push((b * 255.0).round() as u8);
            out.push((a * 255.0).round() as u8);
        }
        (SIZE, SIZE, out)
    }
}

fn hex(v: u32, a: f32) -> [f32; 4] {
    [
        ((v >> 16) & 0xFF) as f32 / 255.0,
        ((v >> 8) & 0xFF) as f32 / 255.0,
        (v & 0xFF) as f32 / 255.0,
        a,
    ]
}

fn hex3(v: u32) -> [f32; 3] {
    [
        ((v >> 16) & 0xFF) as f32 / 255.0,
        ((v >> 8) & 0xFF) as f32 / 255.0,
        (v & 0xFF) as f32 / 255.0,
    ]
}

/// Renders a high-DPI 64x64 Nucleo-style Glass / Duotone icon for Settings tabs without a command icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsIconKind {
    Applications,
    Calculator,
    Commands,
    Quicklinks,
    Snippets,
    WindowManagement,
    Backup,
    About,
}

fn draw_calculator_icon(c: &mut Canvas) {
    let bg = "M5.8 2.0 C3.7 2.0 2.0 3.7 2.0 5.8 L2.0 18.2 C2.0 20.3 3.7 22.0 5.8 22.0 L18.2 22.0 C20.3 22.0 22.0 20.3 22.0 18.2 L22.0 5.8 C22.0 3.7 20.3 2.0 18.2 2.0 Z";
    c.fill_grad(bg, hex(0x363C4A, 1.0), hex(0x181C26, 1.0));
    c.stroke_grad(bg, 0.75, [1.0, 1.0, 1.0, 0.34], [1.0, 1.0, 1.0, 0.06]);

    // 2x2 tactile mini-buttons
    let tl = "M6.4 4.8 L9.8 4.8 C10.7 4.8 11.3 5.4 11.3 6.3 L11.3 9.7 C11.3 10.6 10.7 11.2 9.8 11.2 L6.4 11.2 C5.5 11.2 4.9 10.6 4.9 9.7 L4.9 6.3 C4.9 5.4 5.5 4.8 6.4 4.8 Z";
    let tr = "M14.2 4.8 L17.6 4.8 C18.5 4.8 19.1 5.4 19.1 6.3 L19.1 9.7 C19.1 10.6 18.5 11.2 17.6 11.2 L14.2 11.2 C13.3 11.2 12.7 10.6 12.7 9.7 L12.7 6.3 C12.7 5.4 13.3 4.8 14.2 4.8 Z";
    let bl = "M6.4 12.8 L9.8 12.8 C10.7 12.8 11.3 13.4 11.3 14.3 L11.3 17.7 C11.3 18.6 10.7 19.2 9.8 19.2 L6.4 19.2 C5.5 19.2 4.9 18.6 4.9 17.7 L4.9 14.3 C4.9 13.4 5.5 12.8 6.4 12.8 Z";
    let br = "M14.2 12.8 L17.6 12.8 C18.5 12.8 19.1 13.4 19.1 14.3 L19.1 17.7 C19.1 18.6 18.5 19.2 17.6 19.2 L14.2 19.2 C13.3 19.2 12.7 18.6 12.7 17.7 L12.7 14.3 C12.7 13.4 13.3 12.8 14.2 12.8 Z";

    for btn in [tl, tr, bl] {
        c.fill_grad(btn, hex(0x525B70, 0.92), hex(0x333A4A, 0.92));
        c.stroke_grad(btn, 0.55, [1.0, 1.0, 1.0, 0.36], [1.0, 1.0, 1.0, 0.08]);
    }
    c.fill_grad(br, hex(0xFBBF24, 1.0), hex(0xEA580C, 1.0));
    c.stroke_grad(br, 0.55, [1.0, 1.0, 1.0, 0.45], [1.0, 1.0, 1.0, 0.10]);

    // Operators: +, -, x, =
    c.stroke_grad("M8.1 6.3 L8.1 9.7 M6.4 8.0 L9.8 8.0", 1.35, [1.0, 1.0, 1.0, 0.98], [1.0, 1.0, 1.0, 0.88]);
    c.stroke_grad("M14.2 8.0 L17.6 8.0", 1.35, [1.0, 1.0, 1.0, 0.98], [1.0, 1.0, 1.0, 0.88]);
    c.stroke_grad("M6.8 14.7 L9.4 17.3 M9.4 14.7 L6.8 17.3", 1.35, [1.0, 1.0, 1.0, 0.98], [1.0, 1.0, 1.0, 0.88]);
    c.stroke_grad("M14.3 15.0 L17.5 15.0 M14.3 17.0 L17.5 17.0", 1.35, [1.0, 1.0, 1.0, 0.98], [1.0, 1.0, 1.0, 0.90]);
}

pub fn render_settings_icon(kind: SettingsIconKind) -> (u32, u32, Vec<u8>) {
    let mut c = Canvas::new();
    match kind {
        SettingsIconKind::Applications => {
            // Obsidian-slate frosted squircle with 2x2 glowing colorful mini app tiles (Raycast Applications style)
            let bg = "M5.8 2.0 C3.7 2.0 2.0 3.7 2.0 5.8 L2.0 18.2 C2.0 20.3 3.7 22.0 5.8 22.0 L18.2 22.0 C20.3 22.0 22.0 20.3 22.0 18.2 L22.0 5.8 C22.0 3.7 20.3 2.0 18.2 2.0 Z";
            c.fill_grad(bg, hex(0x3B4252, 1.0), hex(0x161922, 1.0));
            c.stroke_grad(bg, 0.75, [1.0, 1.0, 1.0, 0.34], [1.0, 1.0, 1.0, 0.06]);
            // Top-left coral app tile
            let tl = "M6.4 4.8 L9.8 4.8 C10.7 4.8 11.3 5.4 11.3 6.3 L11.3 9.7 C11.3 10.6 10.7 11.2 9.8 11.2 L6.4 11.2 C5.5 11.2 4.9 10.6 4.9 9.7 L4.9 6.3 C4.9 5.4 5.5 4.8 6.4 4.8 Z";
            c.fill_grad(tl, hex(0xFB7185, 1.0), hex(0xE11D48, 1.0));
            // Top-right sky-blue app tile
            let tr = "M14.2 4.8 L17.6 4.8 C18.5 4.8 19.1 5.4 19.1 6.3 L19.1 9.7 C19.1 10.6 18.5 11.2 17.6 11.2 L14.2 11.2 C13.3 11.2 12.7 10.6 12.7 9.7 L12.7 6.3 C12.7 5.4 13.3 4.8 14.2 4.8 Z";
            c.fill_grad(tr, hex(0x38BDF8, 1.0), hex(0x0284C7, 1.0));
            // Bottom-left warm amber app tile
            let bl = "M6.4 12.8 L9.8 12.8 C10.7 12.8 11.3 13.4 11.3 14.3 L11.3 17.7 C11.3 18.6 10.7 19.2 9.8 19.2 L6.4 19.2 C5.5 19.2 4.9 18.6 4.9 17.7 L4.9 14.3 C4.9 13.4 5.5 12.8 6.4 12.8 Z";
            c.fill_grad(bl, hex(0xFDE047, 1.0), hex(0xEA580C, 1.0));
            // Bottom-right emerald app tile
            let br = "M14.2 12.8 L17.6 12.8 C18.5 12.8 19.1 13.4 19.1 14.3 L19.1 17.7 C19.1 18.6 18.5 19.2 17.6 19.2 L14.2 19.2 C13.3 19.2 12.7 18.6 12.7 17.7 L12.7 14.3 C12.7 13.4 13.3 12.8 14.2 12.8 Z";
            c.fill_grad(br, hex(0x34D399, 1.0), hex(0x059669, 1.0));
        }
        SettingsIconKind::Calculator => draw_calculator_icon(&mut c),
        SettingsIconKind::Commands => {
            // Back steel-indigo keycap base + frosted top keycap with crisp terminal/command glyph
            let base = "M5.5 3.2 C3.6 3.2 2.2 4.6 2.2 6.5 L2.2 18.5 C2.2 20.4 3.6 21.8 5.5 21.8 L18.5 21.8 C20.4 21.8 21.8 20.4 21.8 18.5 L21.8 6.5 C21.8 4.6 20.4 3.2 18.5 3.2 Z";
            c.fill_grad(base, hex(0x64748B, 1.0), hex(0x1E293B, 1.0));
            let keycap = "M6.5 4.8 C5.1 4.8 4.0 5.9 4.0 7.3 L4.0 16.5 C4.0 17.9 5.1 19.0 6.5 19.0 L17.5 19.0 C18.9 19.0 20.0 17.9 20.0 16.5 L20.0 7.3 C20.0 5.9 18.9 4.8 17.5 4.8 Z";
            c.glass_layer(keycap, hex3(0x94A3B8));
            c.stroke_grad("M7.6 9.2 L10.8 12.0 L7.6 14.8 M12.2 14.8 L16.2 14.8", 1.7, [1.0, 1.0, 1.0, 0.96], [1.0, 1.0, 1.0, 0.80]);
        }
        SettingsIconKind::Quicklinks => {
            // Back azure chain link + overlapping frosted-glass front chain link
            let back = "M9.0 4.5 C6.2 4.5 4.0 6.7 4.0 9.5 C4.0 12.3 6.2 14.5 9.0 14.5 L12.5 14.5 C15.3 14.5 17.5 12.3 17.5 9.5 C17.5 6.7 15.3 4.5 12.5 4.5 Z";
            c.fill_grad(back, hex(0x38BDF8, 1.0), hex(0x0284C7, 1.0));
            let front = "M11.5 9.5 C8.7 9.5 6.5 11.7 6.5 14.5 C6.5 17.3 8.7 19.5 11.5 19.5 L15.0 19.5 C17.8 19.5 20.0 17.3 20.0 14.5 C20.0 11.7 17.8 9.5 15.0 9.5 Z";
            c.glass_layer(front, hex3(0x38BDF8));
            c.stroke_grad("M9.6 12.0 L14.4 12.0", 1.8, [1.0, 1.0, 1.0, 0.96], [1.0, 1.0, 1.0, 0.80]);
        }
        SettingsIconKind::Snippets => {
            // Warm amber/terracotta back page + frosted-glass overlapping snippet card with crisp lines
            let back = "M5.2 3.0 C3.7 3.0 2.5 4.2 2.5 5.7 L2.5 17.8 C2.5 19.3 3.7 20.5 5.2 20.5 L15.2 20.5 C16.7 20.5 17.9 19.3 17.9 17.8 L17.9 5.7 C17.9 4.2 16.7 3.0 15.2 3.0 Z";
            c.fill_grad(back, hex(0xFBBF24, 1.0), hex(0xD97706, 1.0));
            let front = "M9.0 7.2 C7.6 7.2 6.5 8.3 6.5 9.7 L6.5 19.3 C6.5 20.7 7.6 21.8 9.0 21.8 L18.8 21.8 C20.2 21.8 21.3 20.7 21.3 19.3 L21.3 9.7 C21.3 8.3 20.2 7.2 18.8 7.2 Z";
            c.glass_layer(front, hex3(0xFBBF24));
            c.stroke_grad("M10.2 11.8 L17.6 11.8 M10.2 15.0 L17.6 15.0 M10.2 18.2 L14.8 18.2", 1.5, [1.0, 1.0, 1.0, 0.95], [1.0, 1.0, 1.0, 0.78]);
        }
        SettingsIconKind::WindowManagement => {
            // Vibrant blue Raycast Window Management squircle with 3 top toolbar dots + frosted split panes
            let bg = "M5.8 2.0 C3.7 2.0 2.0 3.7 2.0 5.8 L2.0 18.2 C2.0 20.3 3.7 22.0 5.8 22.0 L18.2 22.0 C20.3 22.0 22.0 20.3 22.0 18.2 L22.0 5.8 C22.0 3.7 20.3 2.0 18.2 2.0 Z";
            c.fill_grad(bg, hex(0x52A9FF, 1.0), hex(0x1D63ED, 1.0));
            c.stroke_grad(bg, 0.85, [1.0, 1.0, 1.0, 0.50], [1.0, 1.0, 1.0, 0.10]);
            // Top 3 window dots
            for cx in [6.0f32, 8.8, 11.6] {
                let dot = format!(
                    "M{} 5.3 A0.9 0.9 0 1 1 {} 5.3 A0.9 0.9 0 1 1 {} 5.3 Z",
                    cx + 0.9,
                    cx - 0.9,
                    cx + 0.9
                );
                c.fill_grad(&dot, [1.0, 1.0, 1.0, 0.92], [1.0, 1.0, 1.0, 0.78]);
            }
            // Left frosted pane + right bright glass pane
            let left_pane = "M5.2 8.2 L10.8 8.2 C11.5 8.2 12.0 8.7 12.0 9.4 L12.0 18.2 C12.0 18.9 11.5 19.4 10.8 19.4 L5.2 19.4 C4.5 19.4 4.0 18.9 4.0 18.2 L4.0 9.4 C4.0 8.7 4.5 8.2 5.2 8.2 Z";
            c.fill_grad(left_pane, [1.0, 1.0, 1.0, 0.28], [1.0, 1.0, 1.0, 0.14]);
            let right_pane = "M14.4 8.2 L18.8 8.2 C19.5 8.2 20.0 8.7 20.0 9.4 L20.0 18.2 C20.0 18.9 19.5 19.4 18.8 19.4 L14.4 19.4 C13.7 19.4 13.2 18.9 13.2 18.2 L13.2 9.4 C13.2 8.7 13.7 8.2 14.4 8.2 Z";
            c.glass_layer(right_pane, hex3(0x93C5FD));
        }
        SettingsIconKind::Backup => {
            // Rich teal/emerald lower archive vault + overlapping frosted-glass upper layer plate
            let lower = "M5.5 11.2 L18.5 11.2 C20.1 11.2 21.3 12.4 21.3 14.0 L21.3 18.4 C21.3 20.0 20.1 21.2 18.5 21.2 L5.5 21.2 C3.9 21.2 2.7 20.0 2.7 18.4 L2.7 14.0 C2.7 12.4 3.9 11.2 5.5 11.2 Z";
            c.fill_grad(lower, hex(0x2DD4BF, 1.0), hex(0x0F766E, 1.0));
            let upper = "M5.5 3.2 L18.5 3.2 C20.1 3.2 21.3 4.4 21.3 6.0 L21.3 12.2 C21.3 13.8 20.1 15.0 18.5 15.0 L5.5 15.0 C3.9 15.0 2.7 13.8 2.7 12.2 L2.7 6.0 C2.7 4.4 3.9 3.2 5.5 3.2 Z";
            c.glass_layer(upper, hex3(0x2DD4BF));
            c.stroke_grad("M12.0 6.2 L12.0 11.8 M9.2 9.4 L12.0 12.2 L14.8 9.4", 1.6, [1.0, 1.0, 1.0, 0.96], [1.0, 1.0, 1.0, 0.80]);
        }
        SettingsIconKind::About => {
            // Deep indigo-violet metallic squircle + frosted glass disc with crisp info glyph
            let base = "M5.8 2.2 C3.8 2.2 2.2 3.8 2.2 5.8 L2.2 18.2 C2.2 20.2 3.8 21.8 5.8 21.8 L18.2 21.8 C20.2 21.8 21.8 20.2 21.8 18.2 L21.8 5.8 C21.8 3.8 20.2 2.2 18.2 2.2 Z";
            c.fill_grad(base, hex(0x818CF8, 1.0), hex(0x3730A3, 1.0));
            let disc = "M18.8 12.0 A6.8 6.8 0 1 1 5.2 12.0 A6.8 6.8 0 1 1 18.8 12.0 Z";
            c.glass_layer(disc, hex3(0xA5B4FC));
            let dot = "M13.1 8.5 A1.1 1.1 0 1 1 10.9 8.5 A1.1 1.1 0 1 1 13.1 8.5 Z";
            c.fill_grad(dot, [1.0, 1.0, 1.0, 0.98], [1.0, 1.0, 1.0, 0.90]);
            c.stroke_grad("M12.0 11.5 L12.0 16.0", 1.9, [1.0, 1.0, 1.0, 0.98], [1.0, 1.0, 1.0, 0.84]);
        }
    }
    c.into_rgba()
}

/// Renders a high-DPI 64x64 Raycast-style blue schematic icon for any Window Management command.
pub fn render_wm_command_icon(glyph: WmIconGlyph) -> (u32, u32, Vec<u8>) {
    let mut c = Canvas::new();
    let bg = "M5.8 2.0 C3.7 2.0 2.0 3.7 2.0 5.8 L2.0 18.2 C2.0 20.3 3.7 22.0 5.8 22.0 L18.2 22.0 C20.3 22.0 22.0 20.3 22.0 18.2 L22.0 5.8 C22.0 3.7 20.3 2.0 18.2 2.0 Z";
    c.fill_grad(bg, hex(0x52A9FF, 1.0), hex(0x1D63ED, 1.0));
    c.stroke_grad(bg, 0.75, [1.0, 1.0, 1.0, 0.45], [1.0, 1.0, 1.0, 0.08]);

    let rounded_rect_path = |x: f32, y: f32, w: f32, h: f32, r: f32| -> String {
        let rr = r.min(w * 0.45).min(h * 0.45);
        format!(
            "M{:.2} {:.2} L{:.2} {:.2} C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} L{:.2} {:.2} C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} L{:.2} {:.2} C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} L{:.2} {:.2} C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} Z",
            x + rr, y,
            x + w - rr, y,
            x + w - rr * 0.45, y, x + w, y + rr * 0.45, x + w, y + rr,
            x + w, y + h - rr,
            x + w, y + h - rr * 0.45, x + w - rr * 0.45, y + h, x + w - rr, y + h,
            x + rr, y + h,
            x + rr * 0.45, y + h, x, y + h - rr * 0.45, x, y + h - rr,
            x, y + rr,
            x, y + rr * 0.45, x + rr * 0.45, y, x + rr, y,
        )
    };

    let white_top = [1.0, 1.0, 1.0, 0.98];
    let white_bot = [0.92, 0.96, 1.0, 0.90];

    match glyph {
        WmIconGlyph::Box(fx, fy, fw, fh) => {
            let pad = 4.6;
            let span = 24.0 - pad * 2.0;
            let x = pad + fx * span;
            let y = pad + fy * span;
            let w = (fw * span).max(2.6);
            let h = (fh * span).max(2.6);
            let p = rounded_rect_path(x, y, w, h, 1.8);
            c.fill_grad(&p, white_top, white_bot);
        }
        WmIconGlyph::Maximize => {
            c.stroke_grad("M14.2 6.8 L17.2 6.8 L17.2 9.8 M17.0 7.0 L13.4 10.6", 1.7, white_top, white_bot);
            c.stroke_grad("M9.8 17.2 L6.8 17.2 L6.8 14.2 M7.0 17.0 L10.6 13.4", 1.7, white_top, white_bot);
        }
        WmIconGlyph::AlmostMaximize => {
            let frame = rounded_rect_path(5.6, 5.6, 12.8, 12.8, 2.2);
            c.fill_grad(&frame, [1.0, 1.0, 1.0, 0.28], [1.0, 1.0, 1.0, 0.16]);
            c.stroke_grad(&frame, 1.4, white_top, white_bot);
            c.stroke_grad("M13.2 8.4 L15.6 8.4 L15.6 10.8 M10.8 15.6 L8.4 15.6 L8.4 13.2", 1.45, white_top, white_bot);
        }
        WmIconGlyph::MaximizeHeight => {
            c.stroke_grad("M12.0 6.2 L12.0 17.8 M9.2 8.8 L12.0 6.0 L14.8 8.8 M9.2 15.2 L12.0 18.0 L14.8 15.2", 1.7, white_top, white_bot);
        }
        WmIconGlyph::MaximizeWidth => {
            c.stroke_grad("M6.2 12.0 L17.8 12.0 M8.8 9.2 L6.0 12.0 L8.8 14.8 M15.2 9.2 L18.0 12.0 L15.2 14.8", 1.7, white_top, white_bot);
        }
        WmIconGlyph::MakeLarger => {
            c.stroke_grad("M12.0 7.2 L12.0 16.8 M7.2 12.0 L16.8 12.0", 2.0, white_top, white_bot);
        }
        WmIconGlyph::MakeSmaller => {
            c.stroke_grad("M7.2 12.0 L16.8 12.0", 2.0, white_top, white_bot);
        }
        WmIconGlyph::MoveLeft => {
            c.stroke_grad("M16.8 12.0 L7.4 12.0 M11.0 8.2 L7.2 12.0 L11.0 15.8", 1.85, white_top, white_bot);
        }
        WmIconGlyph::MoveRight => {
            c.stroke_grad("M7.2 12.0 L16.6 12.0 M13.0 8.2 L16.8 12.0 L13.0 15.8", 1.85, white_top, white_bot);
        }
        WmIconGlyph::MoveTop => {
            c.stroke_grad("M12.0 16.8 L12.0 7.4 M8.2 11.0 L12.0 7.2 L15.8 11.0", 1.85, white_top, white_bot);
        }
        WmIconGlyph::MoveBottom => {
            c.stroke_grad("M12.0 7.2 L12.0 16.6 M8.2 13.0 L12.0 16.8 L15.8 13.0", 1.85, white_top, white_bot);
        }
        WmIconGlyph::Minimize => {
            c.stroke_grad("M7.2 16.2 L16.8 16.2 M12.0 7.2 L12.0 13.0 M9.4 10.6 L12.0 13.2 L14.6 10.6", 1.75, white_top, white_bot);
        }
        WmIconGlyph::MinimizeDisplay => {
            let mon = rounded_rect_path(5.6, 6.2, 12.8, 9.2, 1.8);
            c.stroke_grad(&mon, 1.4, white_top, white_bot);
            c.stroke_grad("M9.2 18.0 L14.8 18.0 M9.4 11.2 L14.6 11.2", 1.6, white_top, white_bot);
        }
        WmIconGlyph::Restore => {
            c.stroke_grad("M8.4 9.6 L6.2 9.6 L6.2 7.4 M6.6 9.6 C8.0 7.2 10.8 6.2 13.6 7.0 C16.6 7.8 18.2 10.8 17.4 13.8 C16.6 16.6 13.6 18.2 10.6 17.4 C8.8 16.9 7.5 15.6 6.9 14.0", 1.75, white_top, white_bot);
        }
        WmIconGlyph::ToggleAlwaysOnTop => {
            let back = rounded_rect_path(5.4, 9.0, 9.4, 9.4, 1.8);
            c.fill_grad(&back, [1.0, 1.0, 1.0, 0.34], [1.0, 1.0, 1.0, 0.22]);
            let front = rounded_rect_path(9.2, 5.4, 9.4, 9.4, 1.8);
            c.fill_grad(&front, white_top, white_bot);
        }
        WmIconGlyph::NextDisplay => {
            let mon = rounded_rect_path(5.2, 6.4, 13.6, 9.2, 1.8);
            c.stroke_grad(&mon, 1.4, white_top, white_bot);
            c.stroke_grad("M9.2 18.0 L14.8 18.0 M9.4 11.0 L14.6 11.0 M12.4 8.8 L14.6 11.0 L12.4 13.2", 1.5, white_top, white_bot);
        }
        WmIconGlyph::PrevDisplay => {
            let mon = rounded_rect_path(5.2, 6.4, 13.6, 9.2, 1.8);
            c.stroke_grad(&mon, 1.4, white_top, white_bot);
            c.stroke_grad("M9.2 18.0 L14.8 18.0 M14.6 11.0 L9.4 11.0 M11.6 8.8 L9.4 11.0 L11.6 13.2", 1.5, white_top, white_bot);
        }
        WmIconGlyph::FocusNextApp => {
            c.stroke_grad("M7.0 12.0 L16.2 12.0 M12.4 8.4 L16.2 12.0 L12.4 15.6 M17.4 8.2 L17.4 15.8", 1.7, white_top, white_bot);
        }
        WmIconGlyph::FocusPrevApp => {
            c.stroke_grad("M17.0 12.0 L7.8 12.0 M11.6 8.4 L7.8 12.0 L11.6 15.6 M6.6 8.2 L6.6 15.8", 1.7, white_top, white_bot);
        }
        WmIconGlyph::CreateCommand => {
            let frame = rounded_rect_path(5.4, 5.4, 13.2, 13.2, 2.2);
            c.stroke_grad(&frame, 1.4, white_top, white_bot);
            c.stroke_grad("M12.0 8.6 L12.0 15.4 M8.6 12.0 L15.4 12.0", 1.75, white_top, white_bot);
        }
        WmIconGlyph::CreateLayout => {
            let left = rounded_rect_path(5.2, 5.6, 5.8, 12.8, 1.6);
            let right = rounded_rect_path(13.0, 5.6, 5.8, 12.8, 1.6);
            c.fill_grad(&left, white_top, white_bot);
            c.fill_grad(&right, [1.0, 1.0, 1.0, 0.45], [1.0, 1.0, 1.0, 0.30]);
        }
        WmIconGlyph::SaveLayout => {
            let left = rounded_rect_path(5.2, 5.6, 6.2, 12.8, 1.6);
            let tr = rounded_rect_path(13.0, 5.6, 5.8, 5.6, 1.5);
            let br = rounded_rect_path(13.0, 12.8, 5.8, 5.6, 1.5);
            c.fill_grad(&left, white_top, white_bot);
            c.fill_grad(&tr, white_top, white_bot);
            c.fill_grad(&br, [1.0, 1.0, 1.0, 0.55], [1.0, 1.0, 1.0, 0.40]);
        }
    }
    c.into_rgba()
}

/// Renders a high-DPI 64x64 Nucleo-style Glass / Duotone icon for each built-in Atlas command.
pub fn render_command_icon(id: BuiltinCommandId) -> (u32, u32, Vec<u8>) {
    let mut c = Canvas::new();
    match id {
        BuiltinCommandId::CalculatorHistory => draw_calculator_icon(&mut c),
        BuiltinCommandId::ClipboardHistory => {
            // Back clipboard board (rich violet gradient)
            let board = "M6 4.5 C4.3 4.5 3 5.8 3 7.5 L3 19.5 C3 21.2 4.3 22.5 6 22.5 L15.5 22.5 C17.2 22.5 18.5 21.2 18.5 19.5 L18.5 7.5 C18.5 5.8 17.2 4.5 15.5 4.5 Z";
            c.fill_grad(board, hex(0xC084FC, 1.0), hex(0x7E22CE, 1.0));
            // Top clip pill
            let clip = "M8.2 2.2 C7.3 2.2 6.6 2.9 6.6 3.8 L6.6 5.4 C6.6 6.3 7.3 7.0 8.2 7.0 L13.3 7.0 C14.2 7.0 14.9 6.3 14.9 5.4 L14.9 3.8 C14.9 2.9 14.2 2.2 13.3 2.2 Z";
            c.fill_grad(clip, hex(0xE9D5FF, 1.0), hex(0xA855F7, 1.0));
            // Front frosted glass document card overlapping bottom-right
            let card = "M10 8.5 C8.6 8.5 7.5 9.6 7.5 11.0 L7.5 20.0 C7.5 21.4 8.6 22.5 10 22.5 L18.5 22.5 C19.9 22.5 21 21.4 21 20.0 L21 11.0 C21 9.6 19.9 8.5 18.5 8.5 Z";
            c.glass_layer(card, hex3(0xC084FC));
            c.stroke_grad("M10.5 13.0 L18.0 13.0 M10.5 16.5 L16.2 16.5", 1.5, [1.0, 1.0, 1.0, 0.92], [1.0, 1.0, 1.0, 0.72]);
        }
        BuiltinCommandId::SearchEmoji => {
            // Raycast-inspired frosted glass squircle tile with 2x2 mini-glyphs (Heart, Gold Orb, Star, Eyes)
            let bg = "M6 2.0 C3.8 2.0 2.0 3.8 2.0 6 L2.0 18 C2.0 20.2 3.8 22.0 6 22.0 L18 22.0 C20.2 22.0 22.0 20.2 22.0 18 L22.0 6 C22.0 3.8 20.2 2.0 18 2.0 Z";
            c.fill_grad(bg, [0.95, 0.96, 0.98, 0.96], [0.80, 0.83, 0.88, 0.94]);
            c.stroke_grad(bg, 0.75, [1.0, 1.0, 1.0, 0.65], [1.0, 1.0, 1.0, 0.14]);
            // Top-left: vibrant rose-red rounded badge + crisp heart
            let tl_bg = "M5.8 4.4 L10.2 4.4 C11.0 4.4 11.6 5.0 11.6 5.8 L11.6 10.2 C11.6 11.0 11.0 11.6 10.2 11.6 L5.8 11.6 C5.0 11.6 4.4 11.0 4.4 10.2 L4.4 5.8 C4.4 5.0 5.0 4.4 5.8 4.4 Z";
            c.fill_grad(tl_bg, hex(0xFB7185, 1.0), hex(0xE11D48, 1.0));
            let heart = "M8.0 10.1 C7.8 10.1 5.9 8.8 5.9 7.3 C5.9 6.5 6.5 5.9 7.2 5.9 C7.6 5.9 7.9 6.1 8.0 6.4 C8.1 6.1 8.4 5.9 8.8 5.9 C9.5 5.9 10.1 6.5 10.1 7.3 C10.1 8.8 8.2 10.1 8.0 10.1 Z";
            c.fill_grad(heart, [1.0, 1.0, 1.0, 0.98], [1.0, 0.92, 0.94, 0.94]);
            // Top-right: glossy golden yellow emoji circle
            let orb = "M19.3 8.0 A3.3 3.3 0 1 1 12.7 8.0 A3.3 3.3 0 1 1 19.3 8.0 Z";
            c.fill_grad(orb, hex(0xFDE047, 1.0), hex(0xF59E0B, 1.0));
            // Bottom-left: crisp warm amber 5-point star
            let star = "M8.0 12.8 L9.0 14.9 L11.3 15.2 L9.6 16.8 L10.0 19.1 L8.0 18.0 L6.0 19.1 L6.4 16.8 L4.7 15.2 L7.0 14.9 Z";
            c.fill_grad(star, hex(0xFBBF24, 1.0), hex(0xEA580C, 1.0));
            // Bottom-right: two crisp dark-slate rounded eyes (matching Raycast's iconic eyes glyph)
            let eye_l = "M14.3 13.7 C15.0 13.7 15.5 14.3 15.5 15.0 L15.5 17.4 C15.5 18.1 15.0 18.7 14.3 18.7 C13.6 18.7 13.1 18.1 13.1 17.4 L13.1 15.0 C13.1 14.3 13.6 13.7 14.3 13.7 Z";
            let eye_r = "M17.7 13.7 C18.4 13.7 18.9 14.3 18.9 15.0 L18.9 17.4 C18.9 18.1 18.4 18.7 17.7 18.7 C17.0 18.7 16.5 18.1 16.5 17.4 L16.5 15.0 C16.5 14.3 17.0 13.7 17.7 13.7 Z";
            c.fill_grad(eye_l, hex(0x334155, 1.0), hex(0x0F172A, 1.0));
            c.fill_grad(eye_r, hex(0x334155, 1.0), hex(0x0F172A, 1.0));
        }
        BuiltinCommandId::SearchFiles => {
            // Back sky-blue folder tab + body
            let back = "M4 5.2 C2.8 5.2 2 6.0 2 7.2 L2 18.2 C2 19.8 3.2 21 4.8 21 L18.2 21 C19.8 21 21 19.8 21 18.2 L21 9.6 C21 8.1 19.8 7.0 18.3 7.0 L11.4 7.0 L9.6 5.6 C9.1 5.3 8.5 5.2 7.9 5.2 Z";
            c.fill_grad(back, hex(0x38BDF8, 1.0), hex(0x0369A1, 1.0));
            // Front frosted glass folder flap
            let front = "M4.5 9.5 C3.1 9.5 2 10.6 2 12.0 L2 18.4 C2 19.9 3.2 21 4.7 21 L18.3 21 C19.8 21 21 19.9 21 18.4 L21 12.0 C21 10.6 19.9 9.5 18.5 9.5 Z";
            c.glass_layer(front, hex3(0x38BDF8));
            // Crisp magnifying glass inside
            c.stroke_grad("M14.2 14.8 A2.6 2.6 0 1 1 9.0 14.8 A2.6 2.6 0 1 1 14.2 14.8 Z M13.6 16.8 L15.8 18.8", 1.5, [1.0, 1.0, 1.0, 0.95], [1.0, 1.0, 1.0, 0.78]);
        }
        BuiltinCommandId::AtlasSettings => {
            // Saturated indigo rounded squircle backdrop
            let base = "M6 2.5 C4.1 2.5 2.5 4.1 2.5 6 L2.5 18 C2.5 19.9 4.1 21.5 6 21.5 L18 21.5 C19.9 21.5 21.5 19.9 21.5 18 L21.5 6 C21.5 4.1 19.9 2.5 18 2.5 Z";
            c.fill_grad(base, hex(0x818CF8, 1.0), hex(0x4338CA, 1.0));
            // Slider tracks
            c.stroke_grad("M6.2 8.5 L17.8 8.5 M6.2 15.5 L17.8 15.5", 1.8, [1.0, 1.0, 1.0, 0.45], [1.0, 1.0, 1.0, 0.35]);
            // Frosted glass slider knobs
            let k1 = "M16.8 8.5 A2.8 2.8 0 1 1 11.2 8.5 A2.8 2.8 0 1 1 16.8 8.5 Z";
            let k2 = "M12.8 15.5 A2.8 2.8 0 1 1 7.2 15.5 A2.8 2.8 0 1 1 12.8 15.5 Z";
            c.glass_layer(k1, hex3(0xA5B4FC));
            c.glass_layer(k2, hex3(0xA5B4FC));
        }
        BuiltinCommandId::ToggleCompactMode => {
            // Back emerald expanded card
            let back = "M5.5 10.5 C4.1 10.5 3 11.6 3 13 L3 18.8 C3 20.2 4.1 21.3 5.5 21.3 L18.5 21.3 C19.9 21.3 21 20.2 21 18.8 L21 13 C21 11.6 19.9 10.5 18.5 10.5 Z";
            c.fill_grad(back, hex(0x34D399, 1.0), hex(0x047857, 1.0));
            // Floating frosted glass compact pill above
            let pill = "M6 3.5 C3.8 3.5 2 5.3 2 7.5 C2 9.7 3.8 11.5 6 11.5 L18 11.5 C20.2 11.5 22 9.7 22 7.5 C22 5.3 20.2 3.5 18 3.5 Z";
            c.glass_layer(pill, hex3(0x34D399));
            c.stroke_grad("M6.5 7.5 L14.0 7.5", 1.7, [1.0, 1.0, 1.0, 0.92], [1.0, 1.0, 1.0, 0.78]);
        }
        BuiltinCommandId::ToggleAppearance => {
            // Warm amber sun orb
            let sun = "M17.5 10.5 A6.5 6.5 0 1 1 4.5 10.5 A6.5 6.5 0 1 1 17.5 10.5 Z";
            c.fill_grad(sun, hex(0xFDE047, 1.0), hex(0xEA580C, 1.0));
            // Overlapping frosted glass moon orb
            let moon = "M21.2 14.5 A6.2 6.2 0 1 1 8.8 14.5 A6.2 6.2 0 1 1 21.2 14.5 Z";
            c.glass_layer(moon, hex3(0xFBBF24));
        }
        BuiltinCommandId::LockScreen => {
            // Shackle arch (warm orange/amber)
            c.stroke_grad("M8 10.5 L8 7.2 C8 4.9 9.8 3.2 12 3.2 C14.2 3.2 16 4.9 16 7.2 L16 10.5", 2.6, hex(0xFDBA74, 1.0), hex(0xEA580C, 1.0));
            // Lock body base
            let body = "M6.2 9.8 C4.7 9.8 3.5 11.0 3.5 12.5 L3.5 18.8 C3.5 20.3 4.7 21.5 6.2 21.5 L17.8 21.5 C19.3 21.5 20.5 20.3 20.5 18.8 L20.5 12.5 C20.5 11.0 19.3 9.8 17.8 9.8 Z";
            c.fill_grad(body, hex(0xFB923C, 1.0), hex(0xC2410C, 1.0));
            // Frosted glass front plate
            let plate = "M6.8 11.2 C5.6 11.2 4.7 12.1 4.7 13.3 L4.7 18.4 C4.7 19.6 5.6 20.5 6.8 20.5 L17.2 20.5 C18.4 20.5 19.3 19.6 19.3 18.4 L19.3 13.3 C19.3 12.1 18.4 11.2 17.2 11.2 Z";
            c.glass_layer(plate, hex3(0xFB923C));
            // Keyhole dot
            let dot = "M13.6 15.6 A1.6 1.6 0 1 1 10.4 15.6 A1.6 1.6 0 1 1 13.6 15.6 Z";
            c.fill_grad(dot, [1.0, 1.0, 1.0, 0.95], [1.0, 1.0, 1.0, 0.80]);
        }
        BuiltinCommandId::EmptyRecycleBin => {
            // Vivid coral lid
            let lid = "M4.5 5.0 C3.7 5.0 3.0 5.7 3.0 6.5 C3.0 7.3 3.7 8.0 4.5 8.0 L19.5 8.0 C20.3 8.0 21.0 7.3 21.0 6.5 C21.0 5.7 20.3 5.0 19.5 5.0 Z";
            let handle = "M9.5 2.8 C8.7 2.8 8.0 3.5 8.0 4.3 L8.0 5.5 L16.0 5.5 L16.0 4.3 C16.0 3.5 15.3 2.8 14.5 2.8 Z";
            c.fill_grad(handle, hex(0xFCA5A5, 1.0), hex(0xEF4444, 1.0));
            c.fill_grad(lid, hex(0xF87171, 1.0), hex(0xDC2626, 1.0));
            // Bin back body
            let bin = "M5.2 8.2 L6.3 19.3 C6.5 20.7 7.6 21.7 9.0 21.7 L15.0 21.7 C16.4 21.7 17.5 20.7 17.7 19.3 L18.8 8.2 Z";
            c.fill_grad(bin, hex(0xEF4444, 1.0), hex(0x991B1B, 1.0));
            // Frosted glass front sheen
            let glass = "M6.5 9.2 L7.3 18.6 C7.4 19.7 8.3 20.5 9.4 20.5 L14.6 20.5 C15.7 20.5 16.6 19.7 16.7 18.6 L17.5 9.2 Z";
            c.glass_layer(glass, hex3(0xF87171));
            c.stroke_grad("M10.2 11.8 L10.5 18.0 M13.8 11.8 L13.5 18.0", 1.4, [1.0, 1.0, 1.0, 0.9], [1.0, 1.0, 1.0, 0.65]);
        }
        BuiltinCommandId::WindowsSettings => {
            // Authentic Windows 11 Settings icon: 6-tooth sculpted slate gear + white ring + royal-blue core
            let mut gear = String::new();
            let cx = 12.0_f32;
            let cy = 12.0_f32;
            let teeth = 6usize;
            let pts_per_tooth = 12usize;
            let total = teeth * pts_per_tooth;
            for i in 0..total {
                let ang = (i as f32 / total as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let wave = (ang * teeth as f32).cos();
                // Smooth sculpted rounded teeth matching Windows 11 Fluent gear silhouette
                let tooth_profile = (wave * 2.2).clamp(-1.0, 1.0);
                let r = 8.45 + 1.85 * tooth_profile;
                let x = cx + ang.cos() * r;
                let y = cy + ang.sin() * r;
                if i == 0 {
                    gear.push_str(&format!("M{x:.2} {y:.2}"));
                } else {
                    gear.push_str(&format!(" L{x:.2} {y:.2}"));
                }
            }
            gear.push_str(" Z");
            c.fill_grad(&gear, hex(0x9CA3AF, 1.0), hex(0x64748B, 1.0));
            c.stroke_grad(&gear, 0.55, [1.0, 1.0, 1.0, 0.36], [1.0, 1.0, 1.0, 0.08]);
            // Crisp white inner collar
            let collar = "M17.3 12 A5.3 5.3 0 1 1 6.7 12 A5.3 5.3 0 1 1 17.3 12 Z";
            c.fill_grad(collar, [0.98, 0.99, 1.0, 0.96], [0.86, 0.89, 0.94, 0.94]);
            // Deep Windows Fluent royal-blue center hub
            let core = "M15.6 12 A3.6 3.6 0 1 1 8.4 12 A3.6 3.6 0 1 1 15.6 12 Z";
            c.fill_grad(core, hex(0x2563EB, 1.0), hex(0x1D4ED8, 1.0));
        }
        BuiltinCommandId::QuitAtlas => {
            // Crimson squircle base
            let base = "M6 2.5 C4.1 2.5 2.5 4.1 2.5 6 L2.5 18 C2.5 19.9 4.1 21.5 6 21.5 L18 21.5 C19.9 21.5 21.5 19.9 21.5 18 L21.5 6 C2.5 4.1 19.9 2.5 18 2.5 Z";
            c.fill_grad(base, hex(0xF87171, 1.0), hex(0xB91C1C, 1.0));
            // Frosted glass circle badge
            let disc = "M18.2 12 A6.2 6.2 0 1 1 5.8 12 A6.2 6.2 0 1 1 18.2 12 Z";
            c.glass_layer(disc, hex3(0xFCA5A5));
            // Power/close mark
            c.stroke_grad("M9.3 9.3 L14.7 14.7 M14.7 9.3 L9.3 14.7", 1.8, [1.0, 1.0, 1.0, 0.96], [1.0, 1.0, 1.0, 0.82]);
        }
        BuiltinCommandId::SendFeedback => {
            return render_feedback_badge_icon();
        }
        BuiltinCommandId::PasteSequentially | BuiltinCommandId::ResetPasteSequence => {
            // Back stacked card (rich violet/amber gradient)
            let back = "M5.5 4.2 C4.1 4.2 3 5.3 3 6.7 L3 17.5 C3 18.9 4.1 20 5.5 20 L15.5 20 C16.9 20 18 18.9 18 17.5 L18 6.7 C18 5.3 16.9 4.2 15.5 4.2 Z";
            let (t, b) = if id == BuiltinCommandId::PasteSequentially {
                (hex(0xFB923C, 1.0), hex(0xEA580C, 1.0))
            } else {
                (hex(0xA78BFA, 1.0), hex(0x6D28D9, 1.0))
            };
            c.fill_grad(back, t, b);
            // Front frosted glass card
            let front = "M8.5 7.5 C7.1 7.5 6 8.6 6 10 L6 19.5 C6 20.9 7.1 22 8.5 22 L18.5 22 C19.9 22 21 20.9 21 19.5 L21 10 C21 8.6 19.9 7.5 18.5 7.5 Z";
            c.glass_layer(front, hex3(0xFDBA74));
            c.stroke_grad("M10 13.0 L17 13.0 M14.2 10.4 L17 13.0 L14.2 15.6", 1.5, [1.0, 1.0, 1.0, 0.95], [1.0, 1.0, 1.0, 0.78]);
        }
    }
    c.into_rgba()
}

/// Raycast-lookalike Send Feedback header badge: glossy metallic slate squircle with
/// centered white speech bubble containing an exclamation mark (`!`), rasterized at 128x128.
pub fn render_feedback_badge_icon() -> (u32, u32, Vec<u8>) {
    let mut c = Canvas::new();
    // Rounded glossy slate squircle backdrop
    let bg = "M6 1.5 C3.5 1.5 1.5 3.5 1.5 6 L1.5 18 C1.5 20.5 3.5 22.5 6 22.5 L18 22.5 C20.5 22.5 22.5 20.5 22.5 18 L22.5 6 C22.5 3.5 20.5 1.5 18 1.5 Z";
    c.fill_grad(bg, hex(0x7B8390, 1.0), hex(0x3D434D, 1.0));
    c.stroke_grad(bg, 0.7, [1.0, 1.0, 1.0, 0.34], [1.0, 1.0, 1.0, 0.06]);
    // White speech bubble body + bottom-left tail
    let bubble = "M7.5 5.4 L16.5 5.4 C17.9 5.4 19.0 6.5 19.0 7.9 L19.0 14.3 C19.0 15.7 17.9 16.8 16.5 16.8 L11.4 16.8 L8.4 19.4 L8.4 16.8 L7.5 16.8 C6.1 16.8 5.0 15.7 5.0 14.3 L5.0 7.9 C5.0 6.5 6.1 5.4 7.5 5.4 Z";
    c.fill_grad(bubble, [0.98, 0.99, 1.0, 0.97], [0.85, 0.87, 0.91, 0.94]);
    // Dark exclamation mark inside bubble
    c.stroke_grad("M12.0 8.2 L12.0 11.7", 1.85, hex(0x2B3038, 1.0), hex(0x1E2228, 1.0));
    let dot = "M13.05 14.1 A1.05 1.05 0 1 1 10.95 14.1 A1.05 1.05 0 1 1 13.05 14.1 Z";
    c.fill_grad(dot, hex(0x2B3038, 1.0), hex(0x1E2228, 1.0));
    c.into_rgba()
}

/// Crisp SF-Symbol-grade outlined folder preview glyph (tinted at draw time via `p.image`).
pub fn render_outlined_folder_preview() -> (u32, u32, Vec<u8>) {
    let mut c = Canvas::new();
    let outline = "M3.2 7.2 C3.2 5.6 4.4 4.5 6.0 4.5 L9.3 4.5 C10.0 4.5 10.7 4.8 11.2 5.4 L12.3 6.7 C12.7 7.1 13.2 7.3 13.8 7.3 L18.2 7.3 C19.7 7.3 20.8 8.4 20.8 9.9 L20.8 17.2 C20.8 18.7 19.7 19.8 18.2 19.8 L5.8 19.8 C4.3 19.8 3.2 18.7 3.2 17.2 Z";
    c.stroke_grad(outline, 1.35, [1.0, 1.0, 1.0, 0.92], [1.0, 1.0, 1.0, 0.78]);
    // Subtle inner folder crease line
    c.stroke_grad("M3.4 9.5 L20.6 9.5", 1.0, [1.0, 1.0, 1.0, 0.35], [1.0, 1.0, 1.0, 0.28]);
    c.into_rgba()
}

/// Crisp SF-Symbol-grade outlined document preview glyph for non-text binary files.
pub fn render_outlined_file_preview() -> (u32, u32, Vec<u8>) {
    let mut c = Canvas::new();
    let doc = "M6.2 3.2 L14.2 3.2 L18.5 7.5 L18.5 18.4 C18.5 19.7 17.5 20.8 16.2 20.8 L6.2 20.8 C4.9 20.8 3.9 19.7 3.9 18.4 L3.9 5.5 C3.9 4.2 4.9 3.2 6.2 3.2 Z";
    c.stroke_grad(doc, 1.35, [1.0, 1.0, 1.0, 0.90], [1.0, 1.0, 1.0, 0.75]);
    c.stroke_grad("M14.0 3.4 L14.0 7.7 L18.3 7.7", 1.25, [1.0, 1.0, 1.0, 0.75], [1.0, 1.0, 1.0, 0.65]);
    c.into_rgba()
}

/// 6 crisp white silhouettes (orb, heart, star, cloud, sparkle diamond, soft hexagon) used by
/// Raycast's cycling Emoji Smart Search skeleton loader (tinted & crossfaded at draw time).
pub fn render_emoji_skeleton_shapes() -> Vec<(u32, u32, Vec<u8>)> {
    let paths = [
        // 0. Circle / Emoji orb
        "M19.2 12 A7.2 7.2 0 1 1 4.8 12 A7.2 7.2 0 1 1 19.2 12 Z",
        // 1. Heart
        "M12 19.3 C11.6 19.3 4.8 14.9 4.8 9.6 C4.8 6.9 6.9 5.0 9.2 5.0 C10.6 5.0 11.5 5.7 12.0 6.6 C12.5 5.7 13.4 5.0 14.8 5.0 C17.1 5.0 19.2 6.9 19.2 9.6 C19.2 14.9 12.4 19.3 12 19.3 Z",
        // 2. Soft 5-point star
        "M12.0 4.5 L14.3 9.2 L19.5 9.9 L15.7 13.5 L16.6 18.7 L12.0 16.2 L7.4 18.7 L8.3 13.5 L4.5 9.9 L9.7 9.2 Z",
        // 3. Thought cloud
        "M8.0 17.5 L16.4 17.5 C18.5 17.5 20.0 16.0 20.0 14.1 C20.0 12.4 18.8 11.0 17.1 10.7 C16.7 8.1 14.5 6.3 11.9 6.3 C9.5 6.3 7.5 7.9 6.9 10.1 C5.2 10.5 4.0 12.0 4.0 13.8 C4.0 15.9 5.8 17.5 8.0 17.5 Z",
        // 4. 4-point AI sparkle diamond
        "M12.0 4.2 C12.6 8.9 15.1 11.4 19.8 12.0 C15.1 12.6 12.6 15.1 12.0 19.8 C11.4 15.1 8.9 12.6 4.2 12.0 C8.9 11.4 11.4 8.9 12.0 4.2 Z",
        // 5. Soft squircle / gem
        "M7.8 4.8 L16.2 4.8 C17.8 4.8 19.2 6.2 19.2 7.8 L19.2 16.2 C19.2 17.8 17.8 19.2 16.2 19.2 L7.8 19.2 C6.2 19.2 4.8 17.8 4.8 16.2 L4.8 7.8 C4.8 6.2 6.2 4.8 7.8 4.8 Z",
    ];
    paths
        .iter()
        .map(|d| {
            let mut c = Canvas::new();
            c.fill_grad(d, [1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 0.92]);
            c.into_rgba()
        })
        .collect()
}

/// Raycast-style empty-state illustration (rounded window with top bar & 3 dots + overlapping
/// magnifying glass on top-left). Rasterized at 2x DPI (250x196) on a 125x98 logical grid.
pub fn render_empty_results_illustration(dark: bool) -> (u32, u32, Vec<u8>) {
    const W: u32 = 250;
    const H: u32 = 196;
    let scale = Transform::scale(2.0, 2.0);
    let mut buf = vec![[0.0f32; 4]; (W * H) as usize];

    let blend = |buf: &mut [[f32; 4]], mask: &[u8], col: [f32; 4]| {
        for (dst, &m) in buf.iter_mut().zip(mask.iter()) {
            let cov = m as f32 / 255.0;
            if cov <= 0.001 {
                continue;
            }
            let sa = col[3] * cov;
            let inv = 1.0 - sa;
            dst[0] = col[0] * sa + dst[0] * inv;
            dst[1] = col[1] * sa + dst[1] * inv;
            dst[2] = col[2] * sa + dst[2] * inv;
            dst[3] = sa + dst[3] * inv;
        }
    };

    let fill_path = |path: &str| -> Vec<u8> {
        let mut mask = vec![0u8; (W * H) as usize];
        Mask::new(path)
            .size(W, H)
            .transform(Some(scale))
            .style(Fill::NonZero)
            .render_into(&mut mask, None);
        mask
    };
    let stroke_path = |path: &str, width: f32| -> Vec<u8> {
        let mut mask = vec![0u8; (W * H) as usize];
        Mask::new(path)
            .size(W, H)
            .transform(Some(scale))
            .style(Stroke::new(width).cap(Cap::Round).join(Join::Round))
            .render_into(&mut mask, None);
        mask
    };

    let (body_col, bar_col, dot_col, lens_tint, glass_col) = if dark {
        (
            [0.62, 0.66, 0.72, 0.16],
            [0.72, 0.76, 0.82, 0.14],
            [0.78, 0.82, 0.88, 0.24],
            [0.75, 0.79, 0.85, 0.08],
            [0.82, 0.85, 0.90, 0.62],
        )
    } else {
        (
            [0.18, 0.22, 0.28, 0.11],
            [0.18, 0.22, 0.28, 0.10],
            [0.18, 0.22, 0.28, 0.22],
            [0.18, 0.22, 0.28, 0.05],
            [0.20, 0.24, 0.30, 0.52],
        )
    };

    // 1. Rounded window body (x: 20..118, y: 20..92, r: 7)
    let win_body = "M27 20 L111 20 C114.9 20 118 23.1 118 27 L118 85 C118 88.9 114.9 92 111 92 L27 92 C23.1 92 20 88.9 20 85 L20 27 C20 23.1 23.1 20 27 20 Z";
    blend(&mut buf, &fill_path(win_body), body_col);

    // 2. Top titlebar strip (x: 20..118, y: 20..35)
    let title_bar = "M27 20 L111 20 C114.9 20 118 23.1 118 27 L118 35 L20 35 L20 27 C20 23.1 23.1 20 27 20 Z";
    blend(&mut buf, &fill_path(title_bar), bar_col);

    // 3. Three window dots inside titlebar
    for cx in [30.0f32, 38.5, 47.0] {
        let dot = format!(
            "M{} 27.5 A2.4 2.4 0 1 1 {} 27.5 A2.4 2.4 0 1 1 {} 27.5 Z",
            cx + 2.4,
            cx - 2.4,
            cx + 2.4
        );
        blend(&mut buf, &fill_path(&dot), dot_col);
    }

    // 4. Magnifying glass overlapping top-left corner (center 36, 31, radius 20)
    let lens = "M56 31 A20 20 0 1 1 16 31 A20 20 0 1 1 56 31 Z";
    blend(&mut buf, &fill_path(lens), lens_tint);
    blend(&mut buf, &stroke_path(lens, 5.2), glass_col);

    // 5. Magnifying glass handle
    let handle = "M51.5 46.5 L67.5 62.5";
    blend(&mut buf, &stroke_path(handle, 5.8), glass_col);

    // Convert premultiplied RGBA -> straight RGBA8
    let mut out = Vec::with_capacity((W * H * 4) as usize);
    for px in buf {
        let a = px[3].clamp(0.0, 1.0);
        let (r, g, b) = if a > 0.001 {
            (
                (px[0] / a).clamp(0.0, 1.0),
                (px[1] / a).clamp(0.0, 1.0),
                (px[2] / a).clamp(0.0, 1.0),
            )
        } else {
            (0.0, 0.0, 0.0)
        };
        out.push((r * 255.0).round() as u8);
        out.push((g * 255.0).round() as u8);
        out.push((b * 255.0).round() as u8);
        out.push((a * 255.0).round() as u8);
    }
    (W, H, out)
}

const ATLAS_ICON_DARK_SVG: &[u8] = include_bytes!("../../assets/brand/atlas-icon-dark.svg");
const ATLAS_ICON_LIGHT_SVG: &[u8] = include_bytes!("../../assets/brand/atlas-icon-light.svg");
const ATLAS_MARK_DARK_SVG: &[u8] = include_bytes!("../../assets/brand/atlas-mark-dark.svg");
const ATLAS_MARK_LIGHT_SVG: &[u8] = include_bytes!("../../assets/brand/atlas-mark-light.svg");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrandAsset {
    IconDark,
    IconLight,
    MarkDark,
    MarkLight,
}

/// Rasterizes an official Figma Atlas brand SVG into straight RGBA8 pixels at `size x size`.
pub fn render_brand_asset(asset: BrandAsset, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let data = match asset {
        BrandAsset::IconDark => ATLAS_ICON_DARK_SVG,
        BrandAsset::IconLight => ATLAS_ICON_LIGHT_SVG,
        BrandAsset::MarkDark => ATLAS_MARK_DARK_SVG,
        BrandAsset::MarkLight => ATLAS_MARK_LIGHT_SVG,
    };
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &opt).ok()?;
    let sz = tree.size();
    let sx = size as f32 / sz.width().max(1.0);
    let sy = size as f32 / sz.height().max(1.0);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let tf = resvg::tiny_skia::Transform::from_scale(sx, sy);
    resvg::render(&tree, tf, &mut pixmap.as_mut());
    let mut rgba = pixmap.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            px[0] = ((px[0] as u32 * 255) / a).min(255) as u8;
            px[1] = ((px[1] as u32 * 255) / a).min(255) as u8;
            px[2] = ((px[2] as u32 * 255) / a).min(255) as u8;
        }
    }
    Some((size, size, rgba))
}
