#[cfg(windows)]
pub mod emoji_render;
#[cfg(unix)]
pub mod linux;
#[cfg(unix)]
pub mod linux_blur;
#[cfg(unix)]
pub mod linux_emoji;
#[cfg(unix)]
pub mod linux_icons;
pub mod media_player;
pub mod preview_media;
#[cfg(windows)]
pub mod shell_icons;
#[cfg(windows)]
pub mod win32;

#[cfg(windows)]
pub use win32 as os;
#[cfg(unix)]
pub use linux as os;

#[cfg(windows)]
pub use shell_icons as icons;
#[cfg(unix)]
pub use linux_icons as icons;

#[cfg(windows)]
pub use emoji_render as emoji;
#[cfg(unix)]
pub use linux_emoji as emoji;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemActionKind {
    LockScreen,
    EmptyRecycleBin,
    WindowsSettings,
}

const ATLAS_TASKBAR_ICON_SVG: &[u8] = include_bytes!("../../assets/brand/atlas-icon-dark.svg");

/// Rasterizes Atlas's official vector brand icon at 256×256 RGBA8 for crisp taskbar & Alt+Tab display
/// on both dark and light system themes (Windows & Linux).
pub fn build_app_window_icon() -> Option<rust_glass::WindowIcon> {
    let size = 256u32;
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(ATLAS_TASKBAR_ICON_SVG, &opt).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let ts = tree.size();
    let sx = size as f32 / ts.width().max(1.0);
    let sy = size as f32 / ts.height().max(1.0);
    let scale = sx.min(sy);
    let dx = (size as f32 - ts.width() * scale) * 0.5;
    let dy = (size as f32 - ts.height() * scale) * 0.5;
    let xform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(dx, dy);
    resvg::render(&tree, xform, &mut pixmap.as_mut());

    // Un-premultiply RGBA for winit::window::Icon / PNG encoding
    let mut rgba = pixmap.take();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a > 0 && a < 255 {
            let af = a as f32 / 255.0;
            px[0] = ((px[0] as f32 / af).round() as u32).min(255) as u8;
            px[1] = ((px[1] as f32 / af).round() as u32).min(255) as u8;
            px[2] = ((px[2] as f32 / af).round() as u32).min(255) as u8;
        }
    }

    #[cfg(unix)]
    os::ensure_linux_desktop_icon(&rgba, size, size);

    Some(rust_glass::WindowIcon {
        width: size,
        height: size,
        rgba,
    })
}
