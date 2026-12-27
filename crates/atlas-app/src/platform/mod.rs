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
