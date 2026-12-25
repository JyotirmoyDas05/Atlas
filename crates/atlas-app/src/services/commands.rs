//! Built-in Tinycast-style commands and system actions.

use rust_glass::Icon;

use crate::platform::SystemActionKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinCommandId {
    ClipboardHistory,
    PasteSequentially,
    ResetPasteSequence,
    SearchEmoji,
    SearchFiles,
    AtlasSettings,
    SendFeedback,
    ToggleCompactMode,
    ToggleAppearance,
    LockScreen,
    EmptyRecycleBin,
    WindowsSettings,
    QuitAtlas,
}

#[derive(Clone, Debug)]
pub struct BuiltinCommand {
    pub id: BuiltinCommandId,
    pub title: &'static str,
    pub kind_label: &'static str,
    pub keywords: &'static str,
    pub icon: Icon,
    pub tint_index: usize,
    pub system_action: Option<SystemActionKind>,
}

pub fn builtin_commands() -> Vec<BuiltinCommand> {
    vec![
        BuiltinCommand {
            id: BuiltinCommandId::ClipboardHistory,
            title: "Clipboard History",
            kind_label: "Command",
            keywords: "clipboard paste copy history ch",
            icon: Icon::Copy,
            tint_index: 2,
            system_action: None,
        },
        BuiltinCommand {
            id: BuiltinCommandId::PasteSequentially,
            title: "Paste Sequentially",
            kind_label: "Command",
            keywords: "paste sequentially sequence clipboard pseq",
            icon: Icon::Copy,
            tint_index: 5,
            system_action: None,
        },
        BuiltinCommand {
            id: BuiltinCommandId::ResetPasteSequence,
            title: "Reset Paste Sequence",
            kind_label: "Command",
            keywords: "reset paste sequence clipboard pseq",
            icon: Icon::Copy,
            tint_index: 2,
            system_action: None,
        },
        BuiltinCommand {
            id: BuiltinCommandId::SearchEmoji,
            title: "Search Emoji & Symbols",
            kind_label: "Command",
            keywords: "emoji symbols smiley icon face unicode picker reaction kaomoji",
            icon: Icon::Star,
            tint_index: 9,
            system_action: None,
        },
        BuiltinCommand {
            id: BuiltinCommandId::SearchFiles,
            title: "Search Files",
            kind_label: "Command",
            keywords: "files folder find disk ntfs search fs",
            icon: Icon::Folder,
            tint_index: 4,
            system_action: None,
        },
        BuiltinCommand {
            id: BuiltinCommandId::AtlasSettings,
            title: "Atlas Settings",
            kind_label: "Preferences",
            keywords: "settings preferences config glass compact theme",
            icon: Icon::Sliders,
            tint_index: 1,
            system_action: None,
        },
        BuiltinCommand {
            id: BuiltinCommandId::SendFeedback,
            title: "Send Feedback",
            kind_label: "Atlas",
            keywords: "send feedback bug report feature request issue github support",
            icon: Icon::Info,
            tint_index: 7,
            system_action: None,
        },
        BuiltinCommand {
            id: BuiltinCommandId::ToggleCompactMode,
            title: "Toggle Compact Mode",
            kind_label: "Command",
            keywords: "compact bar pill minimal mode",
            icon: Icon::Layers,
            tint_index: 3,
            system_action: None,
        },
        BuiltinCommand {
            id: BuiltinCommandId::ToggleAppearance,
            title: "Toggle Light / Dark Appearance",
            kind_label: "Command",
            keywords: "theme dark light mode appearance glass",
            icon: Icon::Sun,
            tint_index: 6,
            system_action: None,
        },
        BuiltinCommand {
            id: BuiltinCommandId::LockScreen,
            title: "Lock Screen",
            kind_label: "System Action",
            keywords: "lock sleep security windows",
            icon: Icon::Eye,
            tint_index: 5,
            system_action: Some(SystemActionKind::LockScreen),
        },
        BuiltinCommand {
            id: BuiltinCommandId::EmptyRecycleBin,
            title: "Empty Recycle Bin",
            kind_label: "System Action",
            keywords: "trash bin delete clean",
            icon: Icon::Trash,
            tint_index: 9,
            system_action: Some(SystemActionKind::EmptyRecycleBin),
        },
        BuiltinCommand {
            id: BuiltinCommandId::WindowsSettings,
            title: "Windows Settings",
            kind_label: "System Setting",
            keywords: "settings preferences system control",
            icon: Icon::Gear,
            tint_index: 7,
            system_action: Some(SystemActionKind::WindowsSettings),
        },
        BuiltinCommand {
            id: BuiltinCommandId::QuitAtlas,
            title: "Quit Atlas",
            kind_label: "Command",
            keywords: "exit quit close stop",
            icon: Icon::Close,
            tint_index: 9,
            system_action: None,
        },
    ]
}
