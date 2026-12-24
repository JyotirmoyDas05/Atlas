//! Nucleo-style multi-layer Glass / Duotone 64x64 vector icons rasterized with `zeno`.
//! Each icon combines a rich gradient origin layer, a translucent frosted-glass front layer,
//! and a top-fading specular rim highlight so built-in commands match native OS app icon weight.

use zeno::{Cap, Fill, Join, Mask, Stroke, Transform};

use crate::services::commands::BuiltinCommandId;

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

/// Renders a high-DPI 64x64 Nucleo-style Glass / Duotone icon for each built-in Atlas command.
pub fn render_command_icon(id: BuiltinCommandId) -> (u32, u32, Vec<u8>) {
    let mut c = Canvas::new();
    match id {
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
            // Sleek silver-slate gear body
            let outer = "M20.8 12 A8.8 8.8 0 1 1 3.2 12 A8.8 8.8 0 1 1 20.8 12 Z";
            c.fill_grad(outer, hex(0x94A3B8, 1.0), hex(0x334155, 1.0));
            // Frosted glass inner gear ring
            let ring = "M17.4 12 A5.4 5.4 0 1 1 6.6 12 A5.4 5.4 0 1 1 17.4 12 Z";
            c.glass_layer(ring, hex3(0xCBD5E1));
            let core = "M14.2 12 A2.2 2.2 0 1 1 9.8 12 A2.2 2.2 0 1 1 14.2 12 Z";
            c.fill_grad(core, hex(0x1E293B, 0.85), hex(0x0F172A, 0.92));
        }
        BuiltinCommandId::QuitAtlas => {
            // Crimson squircle base
            let base = "M6 2.5 C4.1 2.5 2.5 4.1 2.5 6 L2.5 18 C2.5 19.9 4.1 21.5 6 21.5 L18 21.5 C19.9 21.5 21.5 19.9 21.5 18 L21.5 6 C21.5 4.1 19.9 2.5 18 2.5 Z";
            c.fill_grad(base, hex(0xF87171, 1.0), hex(0xB91C1C, 1.0));
            // Frosted glass circle badge
            let disc = "M18.2 12 A6.2 6.2 0 1 1 5.8 12 A6.2 6.2 0 1 1 18.2 12 Z";
            c.glass_layer(disc, hex3(0xFCA5A5));
            // Power/close mark
            c.stroke_grad("M9.3 9.3 L14.7 14.7 M14.7 9.3 L9.3 14.7", 1.8, [1.0, 1.0, 1.0, 0.96], [1.0, 1.0, 1.0, 0.82]);
        }
    }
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
