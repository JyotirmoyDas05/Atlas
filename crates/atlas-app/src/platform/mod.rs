#[cfg(windows)]
pub mod emoji_render;
pub mod media_player;
pub mod preview_media;
#[cfg(windows)]
pub mod shell_icons;
#[cfg(windows)]
pub mod win32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemActionKind {
    LockScreen,
    EmptyRecycleBin,
    WindowsSettings,
}
