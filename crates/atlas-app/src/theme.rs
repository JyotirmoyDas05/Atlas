//! Tinycast-inspired design tokens: deep scrim over behind-window Acrylic/Wayland blur
//! + Liquid Glass controls, with a crisp zero-blur Opaque matte theme variant.

use rust_glass::{Color, Corner, Glass, Material, Painter, Rect};

use crate::services::settings::{CornerStyle, ThemeStyle};

pub const PANEL_WIDTH: f32 = 750.0;
pub const PANEL_HEIGHT: f32 = 475.0;

pub const SF_PRO_REGULAR: &[u8] = include_bytes!("../assets/fonts/SF-Pro-Display-Regular.otf");
pub const SF_PRO_MEDIUM: &[u8] = include_bytes!("../assets/fonts/SF-Pro-Display-Medium.otf");
pub const SF_PRO_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/SF-Pro-Display-Semibold.otf");
pub const SF_PRO_BOLD: &[u8] = include_bytes!("../assets/fonts/SF-Pro-Display-Bold.otf");
/// Squircle window corner radius (pt).
pub const WINDOW_RADIUS: f32 = 24.0;
/// Circular window corner radius (pt) used in `CornerStyle::Rounded` on Linux/Wayland.
pub const LINUX_ROUNDED_RADIUS: f32 = 12.0;
pub const COMPACT_HEIGHT: f32 = 60.0;

pub const HEADER_HEIGHT: f32 = 52.0;
pub const BOTTOM_BAR_HEIGHT: f32 = 50.0;
pub const LIST_INSET_X: f32 = 8.0;
pub const ROW_HEIGHT: f32 = 38.0;
pub const SECTION_HEADER_HEIGHT: f32 = 22.0;

pub const ROW_RADIUS: f32 = 10.0;
pub const KEYCAP_RADIUS: f32 = 5.0;
pub const CARD_RADIUS: f32 = 12.0;

pub const MENU_BUTTON_SIZE: f32 = 36.0;
pub const MENU_WIDTH: f32 = 278.0;
pub const CLIPBOARD_LIST_WIDTH: f32 = 290.0;

#[derive(Clone, Copy, Debug)]
pub struct PaletteTokens {
    pub dark: bool,
    pub corner_style: CornerStyle,
    pub theme_style: ThemeStyle,
    pub glass_tint: f32,
}

impl PaletteTokens {
    pub const fn new(dark: bool, corner_style: CornerStyle, theme_style: ThemeStyle) -> Self {
        Self {
            dark,
            corner_style,
            theme_style,
            glass_tint: 0.35,
        }
    }

    pub const fn with_glass_tint(mut self, glass_tint: f32) -> Self {
        self.glass_tint = glass_tint;
        self
    }

    pub const fn is_rounded(self) -> bool {
        matches!(self.corner_style, CornerStyle::Rounded)
    }

    pub const fn is_opaque(self) -> bool {
        matches!(self.theme_style, ThemeStyle::Opaque)
    }

    pub const fn row_corner(self) -> Corner {
        if self.is_rounded() {
            Corner::Circular(6.0)
        } else {
            Corner::Radius(ROW_RADIUS)
        }
    }

    pub const fn popup_row_corner(self) -> Corner {
        if self.is_rounded() {
            Corner::Circular(6.0)
        } else {
            Corner::Radius(11.0)
        }
    }

    pub const fn card_corner(self) -> Corner {
        if self.is_rounded() {
            Corner::Circular(8.0)
        } else {
            Corner::Radius(CARD_RADIUS)
        }
    }

    pub const fn keycap_corner(self) -> Corner {
        if self.is_rounded() {
            Corner::Circular(4.0)
        } else {
            Corner::Radius(KEYCAP_RADIUS)
        }
    }

    pub const fn capsule_corner(self) -> Corner {
        if self.is_rounded() {
            Corner::Circular(8.0)
        } else {
            Corner::Capsule
        }
    }

    pub const fn filter_btn_corner(self) -> Corner {
        if self.is_rounded() {
            Corner::Circular(6.0)
        } else {
            Corner::Radius(9.0)
        }
    }

    /// Window background fill (translucent scrim over OS blur in Glass mode; solid matte in Opaque mode).
    pub fn panel_scrim(self) -> Color {
        if self.is_opaque() {
            return if self.dark {
                Color::hex(0x141416)
            } else {
                Color::hex(0xF4F4F6)
            };
        }
        let t = self.glass_tint.clamp(0.0, 1.0);
        if self.dark {
            Color::rgba(0.0, 0.0, 0.0, 0.24 + t * 0.68)
        } else {
            Color::rgba(1.0, 1.0, 1.0, 0.26 + t * 0.68)
        }
    }

    /// Matching scrim for Squircle mode (translucent over compositor blur in Glass mode; solid matte in Opaque mode).
    pub fn squircle_scrim(self) -> Color {
        if self.is_opaque() {
            return self.panel_scrim();
        }
        let t = self.glass_tint.clamp(0.0, 1.0);
        if self.dark {
            Color::rgba(0.075, 0.075, 0.08, 0.44 + t * 0.52)
        } else {
            Color::rgba(0.95, 0.95, 0.96, 0.48 + t * 0.48)
        }
    }

    /// Solid elevated surface color for floating bars, modals, dropdowns, and toasts in Opaque mode.
    pub fn elevated_surface(self) -> Color {
        if self.dark {
            Color::hex(0x202025)
        } else {
            Color::hex(0xFFFFFF)
        }
    }

    pub fn selection(self) -> Color {
        if self.is_opaque() {
            return if self.dark { Color::white(0.115) } else { Color::black(0.085) };
        }
        if self.dark { Color::white(0.105) } else { Color::black(0.085) }
    }

    pub fn row_hover(self) -> Color {
        if self.dark { Color::white(0.055) } else { Color::black(0.045) }
    }

    pub fn separator(self) -> Color {
        if self.dark { Color::white(0.09) } else { Color::black(0.11) }
    }

    pub fn control_surface(self) -> Color {
        if self.is_opaque() {
            return if self.dark { Color::hex(0x26262C) } else { Color::hex(0xE8E8ED) };
        }
        if self.dark { Color::white(0.10) } else { Color::black(0.075) }
    }

    pub fn border(self) -> Color {
        if self.is_opaque() {
            return if self.dark { Color::white(0.14) } else { Color::black(0.14) };
        }
        if self.dark { Color::white(0.16) } else { Color::black(0.15) }
    }

    pub fn text_primary(self) -> Color {
        if self.dark { Color::white(0.95) } else { Color::black(0.94) }
    }

    pub fn text_secondary(self) -> Color {
        if self.dark { Color::white(0.60) } else { Color::black(0.60) }
    }

    pub fn text_tertiary(self) -> Color {
        if self.dark { Color::white(0.38) } else { Color::black(0.42) }
    }

    pub fn card_fill(self) -> Color {
        if self.is_opaque() {
            return if self.dark { Color::hex(0x1B1B1F) } else { Color::hex(0xFFFFFF) };
        }
        if self.dark { Color::white(0.055) } else { Color::black(0.04) }
    }

    pub fn card_stroke(self) -> Color {
        if self.is_opaque() {
            return if self.dark { Color::white(0.095) } else { Color::black(0.095) };
        }
        if self.dark { Color::white(0.10) } else { Color::black(0.10) }
    }

    /// Draws a Liquid Glass element in Glass mode, or a crisp zero-blur solid matte surface
    /// (with soft shadow + hairline border) in Opaque mode.
    pub fn draw_glass_surface(self, p: &mut Painter, g: &Glass, rect: Rect, corner: Corner) {
        if self.is_opaque() {
            let alpha = g.presence.clamp(0.0, 1.0);
            if alpha <= 0.001 {
                return;
            }
            p.fill(rect, corner, self.elevated_surface().fade(alpha));
            p.stroke(rect, corner, 1.0, self.border().fade(alpha));
        } else {
            p.glass(g);
        }
    }

    /// Liquid Glass material for floating bottom-bar controls (strong specular rim + refraction).
    pub fn floating_glass(self) -> Material {
        if self.is_opaque() {
            return Material {
                blur: 0.0,
                refraction: 0.0,
                depth: 0.0,
                outer_refraction: 0.0,
                outer_depth: 0.0,
                dispersion: 0.0,
                rim: 0.0,
                rim_width: 0.0,
                rim_base: 0.0,
                dark_edge: 0.0,
                light_spill: 0.0,
                inner_glow: 0.0,
                inner_shadow: 0.0,
                shadow: 0.22,
                shadow_radius: 14.0,
                shadow_y: 4.0,
                tint: Some(self.elevated_surface()),
                glass_tint_response: 0.0,
                ..Material::REGULAR
            };
        }
        Material {
            blur: 4.5,
            refraction: 20.0,
            depth: 13.0,
            outer_refraction: 3.5,
            outer_depth: 3.5,
            dispersion: 0.16,
            rim: 0.88,
            rim_width: 0.9,
            rim_base: 0.34,
            dark_range: (0.09, 0.58),
            light_range: (0.66, 1.0),
            shadow: 0.24,
            shadow_radius: 18.0,
            shadow_y: 6.0,
            ..Material::REGULAR
        }
    }

    /// Tinycast `Theme.IconTile.darkGround` (`#2E2E31 -> #0F0F10`).
    pub fn dark_icon_tile_ground() -> (Color, Color) {
        (Color::hex(0x2E2E31), Color::hex(0x0F0F10))
    }

    /// Tinycast `Theme.IconTile.fill(_:)` exact tint palette (used as glyph ink on dark tiles, or ground on light).
    pub fn tinycast_icon_tint(index: usize) -> (Color, Color) {
        const PALETTE: &[(u32, u32)] = &[
            (0x4AA3FF, 0x0B6BF5), // 0: blue
            (0x8583FF, 0x5451E0), // 1: indigo
            (0xC96BF7, 0xA235DB), // 2: purple
            (0x56D6C4, 0x12B2A0), // 3: mint
            (0x5CC8F7, 0x1B9BE0), // 4: cyan
            (0xFFAD42, 0xFF8600), // 5: orange
            (0xFFD43B, 0xF5AB00), // 6: yellow
            (0xA9A9AF, 0x77777D), // 7: gray
            (0xFF6B87, 0xF52E57), // 8: pink
            (0xFF6A60, 0xEE3B31), // 9: red
        ];
        let (top, bot) = PALETTE[index % PALETTE.len()];
        (Color::hex(top), Color::hex(bot))
    }
}
