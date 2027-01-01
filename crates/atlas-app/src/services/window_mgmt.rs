//! Cross-platform Window Management catalog, geometry math, gap/cycling logic,
//! hotkey presets, custom commands, and saved multi-app layouts.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowGap {
    #[default]
    None,
    Tiny,
    Small,
    Medium,
    Large,
    ExtraLarge,
}

impl WindowGap {
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::Tiny,
        Self::Small,
        Self::Medium,
        Self::Large,
        Self::ExtraLarge,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Tiny => "Tiny",
            Self::Small => "Small",
            Self::Medium => "Medium",
            Self::Large => "Large",
            Self::ExtraLarge => "Extra Large",
        }
    }

    pub fn px_badge(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Tiny => "8px",
            Self::Small => "16px",
            Self::Medium => "32px",
            Self::Large => "64px",
            Self::ExtraLarge => "128px",
        }
    }

    pub fn pixels(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Tiny => 8,
            Self::Small => 16,
            Self::Medium => 32,
            Self::Large => 64,
            Self::ExtraLarge => 128,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowCycling {
    #[default]
    None,
    CycleHalves,
    CycleDisplays,
}

impl WindowCycling {
    pub const ALL: [Self; 3] = [Self::None, Self::CycleHalves, Self::CycleDisplays];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::CycleHalves => "Cycle ½, ⅔, and ⅓",
            Self::CycleDisplays => "Cycle Displays",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowPreset {
    None,
    Magnet,
    Rectangle,
    Spectacle,
}

impl WindowPreset {
    pub const ALL: [Self; 4] = [Self::None, Self::Magnet, Self::Rectangle, Self::Spectacle];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Magnet => "Magnet",
            Self::Rectangle => "Rectangle",
            Self::Spectacle => "Spectacle",
        }
    }

    /// Standard hotkey preset mappings (`wm:<slug>` -> hotkey spec).
    pub fn bindings(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Self::None => Vec::new(),
            Self::Magnet => vec![
                ("wm:left-half", "Ctrl+Alt+Left"),
                ("wm:right-half", "Ctrl+Alt+Right"),
                ("wm:top-half", "Ctrl+Alt+Up"),
                ("wm:bottom-half", "Ctrl+Alt+Down"),
                ("wm:top-left-quarter", "Ctrl+Alt+U"),
                ("wm:top-right-quarter", "Ctrl+Alt+I"),
                ("wm:bottom-left-quarter", "Ctrl+Alt+J"),
                ("wm:bottom-right-quarter", "Ctrl+Alt+K"),
                ("wm:first-third", "Ctrl+Alt+D"),
                ("wm:center-third", "Ctrl+Alt+F"),
                ("wm:last-third", "Ctrl+Alt+G"),
                ("wm:first-two-thirds", "Ctrl+Alt+E"),
                ("wm:last-two-thirds", "Ctrl+Alt+T"),
                ("wm:center", "Ctrl+Alt+C"),
                ("wm:maximize", "Ctrl+Alt+Enter"),
                ("wm:restore", "Ctrl+Alt+Backspace"),
                ("wm:make-larger", "Ctrl+Alt+="),
                ("wm:make-smaller", "Ctrl+Alt+-"),
                ("wm:move-to-next-display", "Ctrl+Alt+Shift+Right"),
                ("wm:move-to-previous-display", "Ctrl+Alt+Shift+Left"),
            ],
            Self::Rectangle => vec![
                ("wm:left-half", "Ctrl+Alt+Left"),
                ("wm:right-half", "Ctrl+Alt+Right"),
                ("wm:top-half", "Ctrl+Alt+Up"),
                ("wm:bottom-half", "Ctrl+Alt+Down"),
                ("wm:top-left-quarter", "Ctrl+Alt+U"),
                ("wm:top-right-quarter", "Ctrl+Alt+I"),
                ("wm:bottom-left-quarter", "Ctrl+Alt+J"),
                ("wm:bottom-right-quarter", "Ctrl+Alt+K"),
                ("wm:first-third", "Ctrl+Alt+D"),
                ("wm:center-third", "Ctrl+Alt+F"),
                ("wm:last-third", "Ctrl+Alt+G"),
                ("wm:first-two-thirds", "Ctrl+Alt+E"),
                ("wm:last-two-thirds", "Ctrl+Alt+T"),
                ("wm:center", "Ctrl+Alt+C"),
                ("wm:maximize", "Ctrl+Alt+Enter"),
                ("wm:almost-maximize", "Ctrl+Alt+A"),
                ("wm:restore", "Ctrl+Alt+Backspace"),
                ("wm:make-larger", "Ctrl+Alt+="),
                ("wm:make-smaller", "Ctrl+Alt+-"),
                ("wm:move-to-next-display", "Ctrl+Alt+Shift+Right"),
                ("wm:move-to-previous-display", "Ctrl+Alt+Shift+Left"),
            ],
            Self::Spectacle => vec![
                ("wm:left-half", "Ctrl+Alt+Left"),
                ("wm:right-half", "Ctrl+Alt+Right"),
                ("wm:top-half", "Ctrl+Alt+Up"),
                ("wm:bottom-half", "Ctrl+Alt+Down"),
                ("wm:maximize", "Ctrl+Alt+F"),
                ("wm:center", "Ctrl+Alt+C"),
                ("wm:make-larger", "Ctrl+Alt+Shift+Right"),
                ("wm:make-smaller", "Ctrl+Alt+Shift+Left"),
                ("wm:restore", "Ctrl+Alt+Z"),
                ("wm:move-to-next-display", "Ctrl+Alt+Shift+Up"),
                ("wm:move-to-previous-display", "Ctrl+Alt+Shift+Down"),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowAnchor {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    #[default]
    Center,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl WindowAnchor {
    pub const GRID: [[Self; 3]; 3] = [
        [Self::TopLeft, Self::TopCenter, Self::TopRight],
        [Self::MiddleLeft, Self::Center, Self::MiddleRight],
        [Self::BottomLeft, Self::BottomCenter, Self::BottomRight],
    ];

    pub fn col_row(self) -> (u8, u8) {
        match self {
            Self::TopLeft => (0, 0),
            Self::TopCenter => (1, 0),
            Self::TopRight => (2, 0),
            Self::MiddleLeft => (0, 1),
            Self::Center => (1, 1),
            Self::MiddleRight => (2, 1),
            Self::BottomLeft => (0, 2),
            Self::BottomCenter => (1, 2),
            Self::BottomRight => (2, 2),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomWindowCommand {
    pub id: String,
    pub name: String,
    /// `None` = keep current width (Auto), `Some(p)` = percentage `5..=100` of screen work width.
    pub width_pct: Option<f32>,
    /// `None` = keep current height (Auto), `Some(p)` = percentage `5..=100` of screen work height.
    pub height_pct: Option<f32>,
    pub offset_x: i32,
    pub offset_y: i32,
    #[serde(default)]
    pub anchor: WindowAnchor,
    #[serde(default = "default_true")]
    pub use_preferred_gaps: bool,
}

fn default_true() -> bool {
    true
}

impl CustomWindowCommand {
    pub fn item_key(&self) -> String {
        format!("wm_custom:{}", self.id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowLayoutEntry {
    pub app_name: String,
    pub launch_target: String,
    #[serde(default)]
    pub exe_hint: String,
    pub width_pct: Option<f32>,
    pub height_pct: Option<f32>,
    pub offset_x: i32,
    pub offset_y: i32,
    #[serde(default)]
    pub anchor: WindowAnchor,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowLayout {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub use_preferred_gaps: bool,
    pub entries: Vec<WindowLayoutEntry>,
}

impl WindowLayout {
    pub fn item_key(&self) -> String {
        format!("wm_layout:{}", self.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowMgmtConfig {
    pub window_gap: WindowGap,
    pub screen_gap: WindowGap,
    pub cycling: WindowCycling,
    pub almost_maximize_pct: u8,
    pub resize_step_pct: u8,
    pub move_step_pct: u8,
}

impl Default for WindowMgmtConfig {
    fn default() -> Self {
        Self {
            window_gap: WindowGap::None,
            screen_gap: WindowGap::None,
            cycling: WindowCycling::None,
            almost_maximize_pct: 90,
            resize_step_pct: 10,
            move_step_pct: 10,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl ScreenRect {
    pub fn right(self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(self) -> i32 {
        self.y + self.h
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowManageError {
    NotResizable,
    NoFocusedWindow,
    NoPreviousState,
    SingleDisplay,
    Unsupported(String),
}

impl WindowManageError {
    pub fn message(&self) -> String {
        match self {
            Self::NotResizable => "Focused window is not resizable".into(),
            Self::NoFocusedWindow => "No focused window found".into(),
            Self::NoPreviousState => "No previous window position to restore".into(),
            Self::SingleDisplay => "Only one display is connected".into(),
            Self::Unsupported(msg) => msg.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WmCommandConfigKind {
    AlmostMaximize,
    ResizeStep,
    MoveStep,
}

/// Schematic glyph drawn inside the blue rounded squircle icon for each command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WmIconGlyph {
    /// White rounded box inside the blue tile in normalized `[0..1]` interior space.
    Box(f32, f32, f32, f32),
    Maximize,
    AlmostMaximize,
    MaximizeHeight,
    MaximizeWidth,
    MakeLarger,
    MakeSmaller,
    MoveLeft,
    MoveRight,
    MoveTop,
    MoveBottom,
    Minimize,
    MinimizeDisplay,
    Restore,
    ToggleAlwaysOnTop,
    NextDisplay,
    PrevDisplay,
    FocusNextApp,
    FocusPrevApp,
    CreateCommand,
    CreateLayout,
    SaveLayout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowCommandId {
    AlmostMaximize,
    BottomCenterSixth,
    BottomCenterTwoThirds,
    BottomHalf,
    BottomLeftQuarter,
    BottomLeftSixth,
    BottomRightQuarter,
    BottomRightSixth,
    BottomThird,
    BottomThreeFourths,
    BottomTwoThirds,
    Center,
    CenterHalf,
    CenterThird,
    CenterThreeFourths,
    CenterTwoThirds,
    CreateCommand,
    CreateLayout,
    FirstFourth,
    FirstThird,
    FirstThreeFourths,
    FirstTwoThirds,
    FocusNextAppWindow,
    FocusPreviousAppWindow,
    LastFourth,
    LastThird,
    LastThreeFourths,
    LastTwoThirds,
    LeftHalf,
    MakeLarger,
    MakeSmaller,
    Maximize,
    MaximizeHeight,
    MaximizeWidth,
    MiddleThird,
    Minimize,
    MinimizeOnThisDisplay,
    MoveBottom,
    MoveLeft,
    MoveRight,
    MoveToNextDisplay,
    MoveToPreviousDisplay,
    MoveTop,
    ReasonableSize,
    Restore,
    RightHalf,
    SaveCurrentLayout,
    SecondFourth,
    ThirdFourth,
    ToggleAlwaysOnTop,
    TopCenterSixth,
    TopCenterTwoThirds,
    TopFirstFourth,
    TopHalf,
    TopLastFourth,
    TopLeftQuarter,
    TopLeftSixth,
    TopRightQuarter,
    TopRightSixth,
    TopSecondFourth,
    TopThird,
    TopThirdFourth,
    TopThreeFourths,
    TopTwoThirds,
}

impl WindowCommandId {
    pub const ALL: &'static [Self] = &[
        Self::AlmostMaximize,
        Self::BottomCenterSixth,
        Self::BottomCenterTwoThirds,
        Self::BottomHalf,
        Self::BottomLeftQuarter,
        Self::BottomLeftSixth,
        Self::BottomRightQuarter,
        Self::BottomRightSixth,
        Self::BottomThird,
        Self::BottomThreeFourths,
        Self::BottomTwoThirds,
        Self::Center,
        Self::CenterHalf,
        Self::CenterThird,
        Self::CenterThreeFourths,
        Self::CenterTwoThirds,
        Self::CreateCommand,
        Self::CreateLayout,
        Self::FirstFourth,
        Self::FirstThird,
        Self::FirstThreeFourths,
        Self::FirstTwoThirds,
        Self::FocusNextAppWindow,
        Self::FocusPreviousAppWindow,
        Self::LastFourth,
        Self::LastThird,
        Self::LastThreeFourths,
        Self::LastTwoThirds,
        Self::LeftHalf,
        Self::MakeLarger,
        Self::MakeSmaller,
        Self::Maximize,
        Self::MaximizeHeight,
        Self::MaximizeWidth,
        Self::MiddleThird,
        Self::Minimize,
        Self::MinimizeOnThisDisplay,
        Self::MoveBottom,
        Self::MoveLeft,
        Self::MoveRight,
        Self::MoveToNextDisplay,
        Self::MoveToPreviousDisplay,
        Self::MoveTop,
        Self::ReasonableSize,
        Self::Restore,
        Self::RightHalf,
        Self::SaveCurrentLayout,
        Self::SecondFourth,
        Self::ThirdFourth,
        Self::ToggleAlwaysOnTop,
        Self::TopCenterSixth,
        Self::TopCenterTwoThirds,
        Self::TopFirstFourth,
        Self::TopHalf,
        Self::TopLastFourth,
        Self::TopLeftQuarter,
        Self::TopLeftSixth,
        Self::TopRightQuarter,
        Self::TopRightSixth,
        Self::TopSecondFourth,
        Self::TopThird,
        Self::TopThirdFourth,
        Self::TopThreeFourths,
        Self::TopTwoThirds,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::AlmostMaximize => "almost-maximize",
            Self::BottomCenterSixth => "bottom-center-sixth",
            Self::BottomCenterTwoThirds => "bottom-center-two-thirds",
            Self::BottomHalf => "bottom-half",
            Self::BottomLeftQuarter => "bottom-left-quarter",
            Self::BottomLeftSixth => "bottom-left-sixth",
            Self::BottomRightQuarter => "bottom-right-quarter",
            Self::BottomRightSixth => "bottom-right-sixth",
            Self::BottomThird => "bottom-third",
            Self::BottomThreeFourths => "bottom-three-fourths",
            Self::BottomTwoThirds => "bottom-two-thirds",
            Self::Center => "center",
            Self::CenterHalf => "center-half",
            Self::CenterThird => "center-third",
            Self::CenterThreeFourths => "center-three-fourths",
            Self::CenterTwoThirds => "center-two-thirds",
            Self::CreateCommand => "create-command",
            Self::CreateLayout => "create-layout",
            Self::FirstFourth => "first-fourth",
            Self::FirstThird => "first-third",
            Self::FirstThreeFourths => "first-three-fourths",
            Self::FirstTwoThirds => "first-two-thirds",
            Self::FocusNextAppWindow => "focus-next-app-window",
            Self::FocusPreviousAppWindow => "focus-previous-app-window",
            Self::LastFourth => "last-fourth",
            Self::LastThird => "last-third",
            Self::LastThreeFourths => "last-three-fourths",
            Self::LastTwoThirds => "last-two-thirds",
            Self::LeftHalf => "left-half",
            Self::MakeLarger => "make-larger",
            Self::MakeSmaller => "make-smaller",
            Self::Maximize => "maximize",
            Self::MaximizeHeight => "maximize-height",
            Self::MaximizeWidth => "maximize-width",
            Self::MiddleThird => "middle-third",
            Self::Minimize => "minimize",
            Self::MinimizeOnThisDisplay => "minimize-on-this-display",
            Self::MoveBottom => "move-bottom",
            Self::MoveLeft => "move-left",
            Self::MoveRight => "move-right",
            Self::MoveToNextDisplay => "move-to-next-display",
            Self::MoveToPreviousDisplay => "move-to-previous-display",
            Self::MoveTop => "move-top",
            Self::ReasonableSize => "reasonable-size",
            Self::Restore => "restore",
            Self::RightHalf => "right-half",
            Self::SaveCurrentLayout => "save-current-layout",
            Self::SecondFourth => "second-fourth",
            Self::ThirdFourth => "third-fourth",
            Self::ToggleAlwaysOnTop => "toggle-always-on-top",
            Self::TopCenterSixth => "top-center-sixth",
            Self::TopCenterTwoThirds => "top-center-two-thirds",
            Self::TopFirstFourth => "top-first-fourth",
            Self::TopHalf => "top-half",
            Self::TopLastFourth => "top-last-fourth",
            Self::TopLeftQuarter => "top-left-quarter",
            Self::TopLeftSixth => "top-left-sixth",
            Self::TopRightQuarter => "top-right-quarter",
            Self::TopRightSixth => "top-right-sixth",
            Self::TopSecondFourth => "top-second-fourth",
            Self::TopThird => "top-third",
            Self::TopThirdFourth => "top-third-fourth",
            Self::TopThreeFourths => "top-three-fourths",
            Self::TopTwoThirds => "top-two-thirds",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.slug() == slug)
    }

    pub fn item_key(self) -> String {
        format!("wm:{}", self.slug())
    }

    pub fn icon_key(self) -> String {
        format!("wm_icon:{}", self.slug())
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::AlmostMaximize => "Almost Maximize",
            Self::BottomCenterSixth => "Bottom Center Sixth",
            Self::BottomCenterTwoThirds => "Bottom Center Two Thirds",
            Self::BottomHalf => "Bottom Half",
            Self::BottomLeftQuarter => "Bottom Left Quarter",
            Self::BottomLeftSixth => "Bottom Left Sixth",
            Self::BottomRightQuarter => "Bottom Right Quarter",
            Self::BottomRightSixth => "Bottom Right Sixth",
            Self::BottomThird => "Bottom Third",
            Self::BottomThreeFourths => "Bottom Three Fourths",
            Self::BottomTwoThirds => "Bottom Two Thirds",
            Self::Center => "Center",
            Self::CenterHalf => "Center Half",
            Self::CenterThird => "Center Third",
            Self::CenterThreeFourths => "Center Three Fourths",
            Self::CenterTwoThirds => "Center Two Thirds",
            Self::CreateCommand => "Create Command",
            Self::CreateLayout => "Create Layout",
            Self::FirstFourth => "First Fourth",
            Self::FirstThird => "First Third",
            Self::FirstThreeFourths => "First Three Fourths",
            Self::FirstTwoThirds => "First Two Thirds",
            Self::FocusNextAppWindow => "Focus Next App Window",
            Self::FocusPreviousAppWindow => "Focus Previous App Window",
            Self::LastFourth => "Last Fourth",
            Self::LastThird => "Last Third",
            Self::LastThreeFourths => "Last Three Fourths",
            Self::LastTwoThirds => "Last Two Thirds",
            Self::LeftHalf => "Left Half",
            Self::MakeLarger => "Make Larger",
            Self::MakeSmaller => "Make Smaller",
            Self::Maximize => "Maximize",
            Self::MaximizeHeight => "Maximize Height",
            Self::MaximizeWidth => "Maximize Width",
            Self::MiddleThird => "Middle Third",
            Self::Minimize => "Minimize",
            Self::MinimizeOnThisDisplay => "Minimize on This Display",
            Self::MoveBottom => "Move Bottom",
            Self::MoveLeft => "Move Left",
            Self::MoveRight => "Move Right",
            Self::MoveToNextDisplay => "Move to Next Display",
            Self::MoveToPreviousDisplay => "Move to Previous Display",
            Self::MoveTop => "Move Top",
            Self::ReasonableSize => "Reasonable Size",
            Self::Restore => "Restore",
            Self::RightHalf => "Right Half",
            Self::SaveCurrentLayout => "Save Current Layout",
            Self::SecondFourth => "Second Fourth",
            Self::ThirdFourth => "Third Fourth",
            Self::ToggleAlwaysOnTop => "Toggle Always on Top",
            Self::TopCenterSixth => "Top Center Sixth",
            Self::TopCenterTwoThirds => "Top Center Two Thirds",
            Self::TopFirstFourth => "Top First Fourth",
            Self::TopHalf => "Top Half",
            Self::TopLastFourth => "Top Last Fourth",
            Self::TopLeftQuarter => "Top Left Quarter",
            Self::TopLeftSixth => "Top Left Sixth",
            Self::TopRightQuarter => "Top Right Quarter",
            Self::TopRightSixth => "Top Right Sixth",
            Self::TopSecondFourth => "Top Second Fourth",
            Self::TopThird => "Top Third",
            Self::TopThirdFourth => "Top Third Fourth",
            Self::TopThreeFourths => "Top Three Fourths",
            Self::TopTwoThirds => "Top Two Thirds",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::AlmostMaximize => "Resize focused window to almost fill the screen.",
            Self::BottomCenterSixth => "Resize focused window to the bottom center sixth of the screen.",
            Self::BottomCenterTwoThirds => "Resize focused window to the bottom center two thirds of the screen.",
            Self::BottomHalf => "Resize focused window to the bottom half of the screen.",
            Self::BottomLeftQuarter => "Resize focused window to the bottom left quarter of the screen.",
            Self::BottomLeftSixth => "Resize focused window to the bottom left sixth of the screen.",
            Self::BottomRightQuarter => "Resize focused window to the bottom right quarter of the screen.",
            Self::BottomRightSixth => "Resize focused window to the bottom right sixth of the screen.",
            Self::BottomThird => "Resize focused window to the bottom third of the screen.",
            Self::BottomThreeFourths => "Resize focused window to the bottom three fourths of the screen.",
            Self::BottomTwoThirds => "Resize focused window to the bottom two thirds of the screen.",
            Self::Center => "Center focused window on screen.",
            Self::CenterHalf => "Resize focused window to the center half of the screen.",
            Self::CenterThird => "Resize focused window to the center third of the screen.",
            Self::CenterThreeFourths => "Resize focused window to the center three fourths of the screen.",
            Self::CenterTwoThirds => "Resize focused window to the center two thirds of the screen.",
            Self::CreateCommand => "Create a custom window management command.",
            Self::CreateLayout => "Create a multi-application window layout.",
            Self::FirstFourth => "Resize focused window to the first fourth of the screen.",
            Self::FirstThird => "Resize focused window to the first third of the screen.",
            Self::FirstThreeFourths => "Resize focused window to the first three fourths of the screen.",
            Self::FirstTwoThirds => "Resize focused window to the first two thirds of the screen.",
            Self::FocusNextAppWindow => "Focus the next window of the active application.",
            Self::FocusPreviousAppWindow => "Focus the previous window of the active application.",
            Self::LastFourth => "Resize focused window to the last fourth of the screen.",
            Self::LastThird => "Resize focused window to the last third of the screen.",
            Self::LastThreeFourths => "Resize focused window to the last three fourths of the screen.",
            Self::LastTwoThirds => "Resize focused window to the last two thirds of the screen.",
            Self::LeftHalf => "Resize focused window to the left half of the screen.",
            Self::MakeLarger => "Grow the focused window around its center.",
            Self::MakeSmaller => "Shrink the focused window around its center.",
            Self::Maximize => "Maximize focused window to fill the screen.",
            Self::MaximizeHeight => "Expand focused window to full screen height.",
            Self::MaximizeWidth => "Expand focused window to full screen width.",
            Self::MiddleThird => "Resize focused window to the horizontal middle third of the screen.",
            Self::Minimize => "Minimize the focused window.",
            Self::MinimizeOnThisDisplay => "Minimize all windows on the active display.",
            Self::MoveBottom => "Move focused window downward.",
            Self::MoveLeft => "Move focused window to the left.",
            Self::MoveRight => "Move focused window to the right.",
            Self::MoveToNextDisplay => "Move focused window to the next display.",
            Self::MoveToPreviousDisplay => "Move focused window to the previous display.",
            Self::MoveTop => "Move focused window upward.",
            Self::ReasonableSize => "Resize focused window to a comfortable centered size.",
            Self::Restore => "Restore focused window to its last position.",
            Self::RightHalf => "Resize focused window to the right half of the screen.",
            Self::SaveCurrentLayout => "Save open windows on this display as a reusable layout.",
            Self::SecondFourth => "Resize focused window to the second fourth of the screen.",
            Self::ThirdFourth => "Resize focused window to the third fourth of the screen.",
            Self::ToggleAlwaysOnTop => "Pin or unpin the focused window above other windows.",
            Self::TopCenterSixth => "Resize focused window to the top center sixth of the screen.",
            Self::TopCenterTwoThirds => "Resize focused window to the top center two thirds of the screen.",
            Self::TopFirstFourth => "Resize focused window to the top first fourth of the screen.",
            Self::TopHalf => "Resize focused window to the top half of the screen.",
            Self::TopLastFourth => "Resize focused window to the top last fourth of the screen.",
            Self::TopLeftQuarter => "Resize focused window to the top left quarter of the screen.",
            Self::TopLeftSixth => "Resize focused window to the top left sixth of the screen.",
            Self::TopRightQuarter => "Resize focused window to the top right quarter of the screen.",
            Self::TopRightSixth => "Resize focused window to the top right sixth of the screen.",
            Self::TopSecondFourth => "Resize focused window to the top second fourth of the screen.",
            Self::TopThird => "Resize focused window to the top third of the screen.",
            Self::TopThirdFourth => "Resize focused window to the top third fourth of the screen.",
            Self::TopThreeFourths => "Resize focused window to the top three fourths of the screen.",
            Self::TopTwoThirds => "Resize focused window to the top two thirds of the screen.",
        }
    }

    pub fn keywords(self) -> &'static str {
        match self {
            Self::LeftHalf => "window management wm snap tile left half lh",
            Self::RightHalf => "window management wm snap tile right half rh",
            Self::TopHalf => "window management wm snap tile top half th",
            Self::BottomHalf => "window management wm snap tile bottom half bh",
            Self::Maximize => "window management wm full screen max zoom",
            Self::AlmostMaximize => "window management wm almost max margin",
            Self::Center => "window management wm center middle",
            Self::Restore => "window management wm undo previous back restore",
            Self::ReasonableSize => "window management wm reasonable default comfortable size",
            Self::ToggleAlwaysOnTop => "window management wm pin float always on top topmost",
            Self::MoveToNextDisplay => "window management wm monitor screen next display",
            Self::MoveToPreviousDisplay => "window management wm monitor screen prev previous display",
            Self::CreateCommand => "window management wm custom command create new",
            Self::CreateLayout => "window management wm layout create workspace",
            Self::SaveCurrentLayout => "window management wm layout save snapshot workspace",
            _ => "window management wm snap tile resize move",
        }
    }

    pub fn configurable(self) -> Option<WmCommandConfigKind> {
        match self {
            Self::AlmostMaximize => Some(WmCommandConfigKind::AlmostMaximize),
            Self::MakeLarger | Self::MakeSmaller => Some(WmCommandConfigKind::ResizeStep),
            Self::MoveLeft | Self::MoveRight | Self::MoveTop | Self::MoveBottom => {
                Some(WmCommandConfigKind::MoveStep)
            }
            _ => None,
        }
    }

    /// True if executing this command requires the target window to be resizable.
    pub fn requires_resizable(self) -> bool {
        !matches!(
            self,
            Self::Center
                | Self::MoveLeft
                | Self::MoveRight
                | Self::MoveTop
                | Self::MoveBottom
                | Self::MoveToNextDisplay
                | Self::MoveToPreviousDisplay
                | Self::Minimize
                | Self::MinimizeOnThisDisplay
                | Self::ToggleAlwaysOnTop
                | Self::FocusNextAppWindow
                | Self::FocusPreviousAppWindow
                | Self::CreateCommand
                | Self::CreateLayout
                | Self::SaveCurrentLayout
        )
    }

    pub fn is_half_command(self) -> bool {
        matches!(
            self,
            Self::LeftHalf | Self::RightHalf | Self::TopHalf | Self::BottomHalf | Self::CenterHalf
        )
    }

    pub fn icon_glyph(self) -> WmIconGlyph {
        if let Some((x0, y0, x1, y1)) = self.fractional_bounds() {
            return WmIconGlyph::Box(x0, y0, x1 - x0, y1 - y0);
        }
        match self {
            Self::Maximize => WmIconGlyph::Maximize,
            Self::AlmostMaximize => WmIconGlyph::AlmostMaximize,
            Self::MaximizeHeight => WmIconGlyph::MaximizeHeight,
            Self::MaximizeWidth => WmIconGlyph::MaximizeWidth,
            Self::Center => WmIconGlyph::Box(0.22, 0.22, 0.56, 0.56),
            Self::ReasonableSize => WmIconGlyph::Box(0.14, 0.12, 0.72, 0.76),
            Self::MakeLarger => WmIconGlyph::MakeLarger,
            Self::MakeSmaller => WmIconGlyph::MakeSmaller,
            Self::MoveLeft => WmIconGlyph::MoveLeft,
            Self::MoveRight => WmIconGlyph::MoveRight,
            Self::MoveTop => WmIconGlyph::MoveTop,
            Self::MoveBottom => WmIconGlyph::MoveBottom,
            Self::Minimize => WmIconGlyph::Minimize,
            Self::MinimizeOnThisDisplay => WmIconGlyph::MinimizeDisplay,
            Self::Restore => WmIconGlyph::Restore,
            Self::ToggleAlwaysOnTop => WmIconGlyph::ToggleAlwaysOnTop,
            Self::MoveToNextDisplay => WmIconGlyph::NextDisplay,
            Self::MoveToPreviousDisplay => WmIconGlyph::PrevDisplay,
            Self::FocusNextAppWindow => WmIconGlyph::FocusNextApp,
            Self::FocusPreviousAppWindow => WmIconGlyph::FocusPrevApp,
            Self::CreateCommand => WmIconGlyph::CreateCommand,
            Self::CreateLayout => WmIconGlyph::CreateLayout,
            Self::SaveCurrentLayout => WmIconGlyph::SaveLayout,
            _ => WmIconGlyph::Box(0.1, 0.1, 0.8, 0.8),
        }
    }

    /// Fractional `(x0, y0, x1, y1)` inside `[0.0..1.0]` for grid-aligned tiling commands.
    pub fn fractional_bounds(self) -> Option<(f32, f32, f32, f32)> {
        let t1 = 1.0 / 3.0;
        let t2 = 2.0 / 3.0;
        let s1 = 1.0 / 6.0;
        let s5 = 5.0 / 6.0;
        Some(match self {
            // Halves
            Self::LeftHalf => (0.0, 0.0, 0.5, 1.0),
            Self::RightHalf => (0.5, 0.0, 1.0, 1.0),
            Self::TopHalf => (0.0, 0.0, 1.0, 0.5),
            Self::BottomHalf => (0.0, 0.5, 1.0, 1.0),
            Self::CenterHalf => (0.25, 0.0, 0.75, 1.0),
            // Quarters
            Self::TopLeftQuarter => (0.0, 0.0, 0.5, 0.5),
            Self::TopRightQuarter => (0.5, 0.0, 1.0, 0.5),
            Self::BottomLeftQuarter => (0.0, 0.5, 0.5, 1.0),
            Self::BottomRightQuarter => (0.5, 0.5, 1.0, 1.0),
            // Thirds & Two Thirds (columns)
            Self::FirstThird => (0.0, 0.0, t1, 1.0),
            Self::CenterThird => (t1, 0.0, t2, 1.0),
            Self::LastThird => (t2, 0.0, 1.0, 1.0),
            Self::FirstTwoThirds => (0.0, 0.0, t2, 1.0),
            Self::CenterTwoThirds => (s1, 0.0, s5, 1.0),
            Self::LastTwoThirds => (t1, 0.0, 1.0, 1.0),
            // Thirds & Two Thirds (rows)
            Self::TopThird => (0.0, 0.0, 1.0, t1),
            Self::MiddleThird => (0.0, t1, 1.0, t2),
            Self::BottomThird => (0.0, t2, 1.0, 1.0),
            Self::TopTwoThirds => (0.0, 0.0, 1.0, t2),
            Self::BottomTwoThirds => (0.0, t1, 1.0, 1.0),
            Self::TopCenterTwoThirds => (s1, 0.0, s5, 0.5),
            Self::BottomCenterTwoThirds => (s1, 0.5, s5, 1.0),
            // Fourths & Three Fourths
            Self::FirstFourth => (0.0, 0.0, 0.25, 1.0),
            Self::SecondFourth => (0.25, 0.0, 0.5, 1.0),
            Self::ThirdFourth => (0.5, 0.0, 0.75, 1.0),
            Self::LastFourth => (0.75, 0.0, 1.0, 1.0),
            Self::FirstThreeFourths => (0.0, 0.0, 0.75, 1.0),
            Self::CenterThreeFourths => (0.125, 0.0, 0.875, 1.0),
            Self::LastThreeFourths => (0.25, 0.0, 1.0, 1.0),
            Self::TopThreeFourths => (0.0, 0.0, 1.0, 0.75),
            Self::BottomThreeFourths => (0.0, 0.25, 1.0, 1.0),
            Self::TopFirstFourth => (0.0, 0.0, 0.25, 0.5),
            Self::TopSecondFourth => (0.25, 0.0, 0.5, 0.5),
            Self::TopThirdFourth => (0.5, 0.0, 0.75, 0.5),
            Self::TopLastFourth => (0.75, 0.0, 1.0, 0.5),
            // Sixths
            Self::TopLeftSixth => (0.0, 0.0, t1, 0.5),
            Self::TopCenterSixth => (t1, 0.0, t2, 0.5),
            Self::TopRightSixth => (t2, 0.0, 1.0, 0.5),
            Self::BottomLeftSixth => (0.0, 0.5, t1, 1.0),
            Self::BottomCenterSixth => (t1, 0.5, t2, 1.0),
            Self::BottomRightSixth => (t2, 0.5, 1.0, 1.0),
            _ => return None,
        })
    }
}

/// Applies `screen_gap` on outer boundaries and `window_gap / 2` on interior seams.
pub fn rect_from_fractions(
    work: ScreenRect,
    (x0, y0, x1, y1): (f32, f32, f32, f32),
    screen_gap: i32,
    window_gap: i32,
) -> ScreenRect {
    let sg = screen_gap.max(0);
    let wg_half_a = window_gap.max(0) / 2;
    let wg_half_b = window_gap.max(0) - wg_half_a;

    let inner_x = work.x + sg;
    let inner_y = work.y + sg;
    let inner_w = (work.w - sg * 2).max(120);
    let inner_h = (work.h - sg * 2).max(120);

    let mut left = inner_x + (inner_w as f32 * x0).round() as i32;
    let mut right = inner_x + (inner_w as f32 * x1).round() as i32;
    let mut top = inner_y + (inner_h as f32 * y0).round() as i32;
    let mut bottom = inner_y + (inner_h as f32 * y1).round() as i32;

    if x0 > 0.001 {
        left += wg_half_a;
    }
    if x1 < 0.999 {
        right -= wg_half_b;
    }
    if y0 > 0.001 {
        top += wg_half_a;
    }
    if y1 < 0.999 {
        bottom -= wg_half_b;
    }

    ScreenRect {
        x: left,
        y: top,
        w: (right - left).max(120),
        h: (bottom - top).max(100),
    }
}

/// Resolves the cycled command when `Cycling::CycleHalves` is active (step 0 -> 1/2, 1 -> 2/3, 2 -> 1/3).
pub fn cycled_half_command(cmd: WindowCommandId, step: u8) -> WindowCommandId {
    match (cmd, step % 3) {
        (WindowCommandId::LeftHalf, 1) => WindowCommandId::FirstTwoThirds,
        (WindowCommandId::LeftHalf, 2) => WindowCommandId::FirstThird,
        (WindowCommandId::RightHalf, 1) => WindowCommandId::LastTwoThirds,
        (WindowCommandId::RightHalf, 2) => WindowCommandId::LastThird,
        (WindowCommandId::TopHalf, 1) => WindowCommandId::TopTwoThirds,
        (WindowCommandId::TopHalf, 2) => WindowCommandId::TopThird,
        (WindowCommandId::BottomHalf, 1) => WindowCommandId::BottomTwoThirds,
        (WindowCommandId::BottomHalf, 2) => WindowCommandId::BottomThird,
        (WindowCommandId::CenterHalf, 1) => WindowCommandId::CenterTwoThirds,
        (WindowCommandId::CenterHalf, 2) => WindowCommandId::CenterThird,
        _ => cmd,
    }
}

/// Computes the target `ScreenRect` on `work` for a built-in positioning/sizing command.
pub fn compute_target_rect(
    work: ScreenRect,
    current: ScreenRect,
    cmd: WindowCommandId,
    cfg: &WindowMgmtConfig,
    cycle_step: u8,
) -> Option<ScreenRect> {
    let eff_cmd = if cfg.cycling == WindowCycling::CycleHalves && cmd.is_half_command() {
        cycled_half_command(cmd, cycle_step)
    } else {
        cmd
    };

    let sg = cfg.screen_gap.pixels();
    let wg = cfg.window_gap.pixels();

    if let Some(fracs) = eff_cmd.fractional_bounds() {
        return Some(rect_from_fractions(work, fracs, sg, wg));
    }

    let inner_x = work.x + sg;
    let inner_y = work.y + sg;
    let inner_w = (work.w - sg * 2).max(160);
    let inner_h = (work.h - sg * 2).max(140);

    match eff_cmd {
        WindowCommandId::Maximize => Some(ScreenRect {
            x: inner_x,
            y: inner_y,
            w: inner_w,
            h: inner_h,
        }),
        WindowCommandId::AlmostMaximize => {
            let pct = (cfg.almost_maximize_pct.clamp(50, 98) as f32) / 100.0;
            let w = ((inner_w as f32) * pct).round() as i32;
            let h = ((inner_h as f32) * pct).round() as i32;
            Some(ScreenRect {
                x: inner_x + (inner_w - w) / 2,
                y: inner_y + (inner_h - h) / 2,
                w: w.max(200),
                h: h.max(160),
            })
        }
        WindowCommandId::MaximizeHeight => Some(ScreenRect {
            x: current.x.clamp(inner_x, (inner_x + inner_w - current.w).max(inner_x)),
            y: inner_y,
            w: current.w.min(inner_w),
            h: inner_h,
        }),
        WindowCommandId::MaximizeWidth => Some(ScreenRect {
            x: inner_x,
            y: current.y.clamp(inner_y, (inner_y + inner_h - current.h).max(inner_y)),
            w: inner_w,
            h: current.h.min(inner_h),
        }),
        WindowCommandId::Center => {
            let w = current.w.min(inner_w);
            let h = current.h.min(inner_h);
            Some(ScreenRect {
                x: inner_x + (inner_w - w) / 2,
                y: inner_y + (inner_h - h) / 2,
                w,
                h,
            })
        }
        WindowCommandId::ReasonableSize => {
            let w = ((inner_w as f32) * 0.72).round().min(1280.0) as i32;
            let h = ((inner_h as f32) * 0.82).round().min(860.0) as i32;
            let w = w.min(inner_w).max(320.min(inner_w));
            let h = h.min(inner_h).max(240.min(inner_h));
            Some(ScreenRect {
                x: inner_x + (inner_w - w) / 2,
                y: inner_y + (inner_h - h) / 2,
                w,
                h,
            })
        }
        WindowCommandId::MakeLarger => {
            let step = (cfg.resize_step_pct.clamp(2, 40) as f32) / 100.0;
            let dw = ((inner_w as f32) * step).round() as i32;
            let dh = ((inner_h as f32) * step).round() as i32;
            let w = (current.w + dw).min(inner_w);
            let h = (current.h + dh).min(inner_h);
            let cx = current.x + current.w / 2;
            let cy = current.y + current.h / 2;
            let x = (cx - w / 2).clamp(inner_x, (inner_x + inner_w - w).max(inner_x));
            let y = (cy - h / 2).clamp(inner_y, (inner_y + inner_h - h).max(inner_y));
            Some(ScreenRect { x, y, w, h })
        }
        WindowCommandId::MakeSmaller => {
            let step = (cfg.resize_step_pct.clamp(2, 40) as f32) / 100.0;
            let dw = ((inner_w as f32) * step).round() as i32;
            let dh = ((inner_h as f32) * step).round() as i32;
            let min_w = 240.min(inner_w);
            let min_h = 180.min(inner_h);
            let w = (current.w - dw).max(min_w);
            let h = (current.h - dh).max(min_h);
            let cx = current.x + current.w / 2;
            let cy = current.y + current.h / 2;
            let x = (cx - w / 2).clamp(inner_x, (inner_x + inner_w - w).max(inner_x));
            let y = (cy - h / 2).clamp(inner_y, (inner_y + inner_h - h).max(inner_y));
            Some(ScreenRect { x, y, w, h })
        }
        WindowCommandId::MoveLeft => {
            let dx = ((inner_w as f32) * (cfg.move_step_pct.clamp(2, 40) as f32 / 100.0)).round() as i32;
            let x = (current.x - dx).max(inner_x);
            Some(ScreenRect { x, ..current })
        }
        WindowCommandId::MoveRight => {
            let dx = ((inner_w as f32) * (cfg.move_step_pct.clamp(2, 40) as f32 / 100.0)).round() as i32;
            let max_x = (inner_x + inner_w - current.w).max(inner_x);
            let x = (current.x + dx).min(max_x);
            Some(ScreenRect { x, ..current })
        }
        WindowCommandId::MoveTop => {
            let dy = ((inner_h as f32) * (cfg.move_step_pct.clamp(2, 40) as f32 / 100.0)).round() as i32;
            let y = (current.y - dy).max(inner_y);
            Some(ScreenRect { y, ..current })
        }
        WindowCommandId::MoveBottom => {
            let dy = ((inner_h as f32) * (cfg.move_step_pct.clamp(2, 40) as f32 / 100.0)).round() as i32;
            let max_y = (inner_y + inner_h - current.h).max(inner_y);
            let y = (current.y + dy).min(max_y);
            Some(ScreenRect { y, ..current })
        }
        _ => None,
    }
}

/// Computes target rect for a Custom Window Command or Layout Entry.
#[allow(clippy::too_many_arguments)]
pub fn compute_custom_rect(
    work: ScreenRect,
    current: ScreenRect,
    width_pct: Option<f32>,
    height_pct: Option<f32>,
    offset_x: i32,
    offset_y: i32,
    anchor: WindowAnchor,
    use_preferred_gaps: bool,
    cfg: &WindowMgmtConfig,
) -> ScreenRect {
    let sg = if use_preferred_gaps { cfg.screen_gap.pixels() } else { 0 };
    let inner_x = work.x + sg;
    let inner_y = work.y + sg;
    let inner_w = (work.w - sg * 2).max(160);
    let inner_h = (work.h - sg * 2).max(140);

    let w = match width_pct {
        Some(p) => ((inner_w as f32) * (p.clamp(5.0, 100.0) / 100.0)).round() as i32,
        None => current.w.min(inner_w),
    }
    .max(120);
    let h = match height_pct {
        Some(p) => ((inner_h as f32) * (p.clamp(5.0, 100.0) / 100.0)).round() as i32,
        None => current.h.min(inner_h),
    }
    .max(100);

    let (col, row) = anchor.col_row();
    let base_x = match col {
        0 => inner_x,
        1 => inner_x + (inner_w - w) / 2,
        _ => inner_x + inner_w - w,
    };
    let base_y = match row {
        0 => inner_y,
        1 => inner_y + (inner_h - h) / 2,
        _ => inner_y + inner_h - h,
    };

    ScreenRect {
        x: (base_x + offset_x).clamp(work.x, (work.right() - w).max(work.x)),
        y: (base_y + offset_y).clamp(work.y, (work.bottom() - h).max(work.y)),
        w,
        h,
    }
}

/// Maps `current` proportionally from `src_work` onto `dst_work` when switching displays.
pub fn compute_proportional_display_rect(
    src_work: ScreenRect,
    dst_work: ScreenRect,
    current: ScreenRect,
) -> ScreenRect {
    let rx = if src_work.w > 0 {
        (current.x - src_work.x) as f32 / src_work.w as f32
    } else {
        0.0
    };
    let ry = if src_work.h > 0 {
        (current.y - src_work.y) as f32 / src_work.h as f32
    } else {
        0.0
    };
    let rw = if src_work.w > 0 {
        current.w as f32 / src_work.w as f32
    } else {
        0.7
    };
    let rh = if src_work.h > 0 {
        current.h as f32 / src_work.h as f32
    } else {
        0.7
    };
    let w = ((dst_work.w as f32) * rw.clamp(0.15, 1.0)).round() as i32;
    let h = ((dst_work.h as f32) * rh.clamp(0.15, 1.0)).round() as i32;
    let x = dst_work.x + ((dst_work.w as f32) * rx).round() as i32;
    let y = dst_work.y + ((dst_work.h as f32) * ry).round() as i32;
    ScreenRect {
        x: x.clamp(dst_work.x, (dst_work.right() - w).max(dst_work.x)),
        y: y.clamp(dst_work.y, (dst_work.bottom() - h).max(dst_work.y)),
        w: w.max(160),
        h: h.max(120),
    }
}

struct CycleEntry {
    cmd: WindowCommandId,
    step: u8,
    at: Instant,
}

/// Tracks consecutive half-command presses per window ID for Raycast-style cycling.
pub fn next_cycle_step(window_id: u64, cmd: WindowCommandId, cycling: WindowCycling) -> u8 {
    static TRACKER: OnceLock<Mutex<HashMap<u64, CycleEntry>>> = OnceLock::new();
    let map = TRACKER.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut guard) = map.lock() else {
        return 0;
    };
    if cycling == WindowCycling::None || !cmd.is_half_command() {
        guard.remove(&window_id);
        return 0;
    }
    let now = Instant::now();
    let step = match guard.get(&window_id) {
        Some(prev)
            if prev.cmd == cmd && now.duration_since(prev.at) <= Duration::from_secs(4) =>
        {
            (prev.step + 1) % 3
        }
        _ => 0,
    };
    guard.insert(
        window_id,
        CycleEntry {
            cmd,
            step,
            at: now,
        },
    );
    step
}

/// Checks if `a` and `b` are visually identical within tolerance (for CycleDisplays detection).
pub fn rects_nearly_equal(a: ScreenRect, b: ScreenRect, tol: i32) -> bool {
    (a.x - b.x).abs() <= tol
        && (a.y - b.y).abs() <= tol
        && (a.w - b.w).abs() <= tol
        && (a.h - b.h).abs() <= tol
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: ScreenRect = ScreenRect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1040,
    };
    const CUR: ScreenRect = ScreenRect {
        x: 200,
        y: 120,
        w: 800,
        h: 600,
    };

    #[test]
    fn halves_respect_screen_and_window_gaps() {
        let cfg = WindowMgmtConfig {
            window_gap: WindowGap::Small, // 16px
            screen_gap: WindowGap::Tiny,  // 8px
            ..Default::default()
        };
        let left = compute_target_rect(WORK, CUR, WindowCommandId::LeftHalf, &cfg, 0).unwrap();
        let right = compute_target_rect(WORK, CUR, WindowCommandId::RightHalf, &cfg, 0).unwrap();
        assert_eq!(left.x, 8);
        assert_eq!(left.y, 8);
        assert_eq!(right.right(), 1920 - 8);
        assert_eq!(right.x - left.right(), 16);
    }

    #[test]
    fn cycling_halves_progresses_half_two_thirds_one_third() {
        let cfg = WindowMgmtConfig {
            cycling: WindowCycling::CycleHalves,
            ..Default::default()
        };
        let r0 = compute_target_rect(WORK, CUR, WindowCommandId::LeftHalf, &cfg, 0).unwrap();
        let r1 = compute_target_rect(WORK, CUR, WindowCommandId::LeftHalf, &cfg, 1).unwrap();
        let r2 = compute_target_rect(WORK, CUR, WindowCommandId::LeftHalf, &cfg, 2).unwrap();
        assert_eq!(r0.w, 960);
        assert_eq!(r1.w, 1280);
        assert_eq!(r2.w, 640);
    }

    #[test]
    fn almost_maximize_and_custom_anchor_math() {
        let cfg = WindowMgmtConfig {
            almost_maximize_pct: 80,
            ..Default::default()
        };
        let am = compute_target_rect(WORK, CUR, WindowCommandId::AlmostMaximize, &cfg, 0).unwrap();
        assert_eq!(am.w, 1536);
        assert_eq!(am.h, 832);
        assert_eq!(am.x, 192);
        assert_eq!(am.y, 104);

        let custom = compute_custom_rect(
            WORK,
            CUR,
            Some(60.0),
            Some(70.0),
            0,
            -30,
            WindowAnchor::Center,
            false,
            &cfg,
        );
        assert_eq!(custom.w, 1152);
        assert_eq!(custom.h, 728);
        assert_eq!(custom.y, (1040 - 728) / 2 - 30);
    }

    #[test]
    fn all_commands_have_unique_slugs() {
        let mut seen = std::collections::HashSet::new();
        for cmd in WindowCommandId::ALL {
            assert!(seen.insert(cmd.slug()), "duplicate slug: {}", cmd.slug());
            assert_eq!(WindowCommandId::from_slug(cmd.slug()), Some(*cmd));
        }
    }
}
