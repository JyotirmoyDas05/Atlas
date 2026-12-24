//! Tinycast-inspired design tokens: deep scrim over behind-window Acrylic blur + Liquid Glass controls.

use rust_glass::{Color, Corner, Material};

use crate::services::settings::CornerStyle;

pub const PANEL_WIDTH: f32 = 750.0;
pub const PANEL_HEIGHT: f32 = 475.0;
/// Squircle window corner radius (pt).
pub const WINDOW_RADIUS: f32 = 24.0;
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
}

impl PaletteTokens {
    pub const fn new(dark: bool, corner_style: CornerStyle) -> Self {
        Self { dark, corner_style }
    }

    pub const fn is_rounded(self) -> bool {
        matches!(self.corner_style, CornerStyle::Rounded)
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

    /// Deep Tinycast obsidian scrim over Windows 11 Acrylic blur (removes greyish cast while keeping live blur).
    pub fn panel_scrim(self) -> Color {
        if self.dark {
            Color::rgba(0.0, 0.0, 0.0, 0.48)
        } else {
            Color::rgba(1.0, 1.0, 1.0, 0.50)
        }
    }

    /// Matching scrim for Squircle mode (matches Rounded mode's DWMSBT_TRANSIENTWINDOW + panel_scrim tone).
    pub fn squircle_scrim(self) -> Color {
        if self.dark {
            Color::rgba(0.075, 0.075, 0.08, 0.68)
        } else {
            Color::rgba(0.95, 0.95, 0.96, 0.72)
        }
    }

    pub fn selection(self) -> Color {
        if self.dark { Color::white(0.105) } else { Color::black(0.085) }
    }

    pub fn row_hover(self) -> Color {
        if self.dark { Color::white(0.05) } else { Color::black(0.04) }
    }

    pub fn separator(self) -> Color {
        if self.dark { Color::white(0.09) } else { Color::black(0.11) }
    }

    pub fn control_surface(self) -> Color {
        if self.dark { Color::white(0.10) } else { Color::black(0.075) }
    }

    pub fn border(self) -> Color {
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
        if self.dark { Color::white(0.055) } else { Color::black(0.04) }
    }

    pub fn card_stroke(self) -> Color {
        if self.dark { Color::white(0.10) } else { Color::black(0.10) }
    }

    /// Liquid Glass material for floating bottom-bar controls (strong specular rim + refraction).
    pub fn floating_glass(self) -> Material {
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
