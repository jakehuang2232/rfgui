//! What one native window reports to its host, in engine types.
use rfgui::app::WindowTheme;
use rfgui::platform::{
    Modifiers, PlatformImePreedit, PlatformKeyEvent, PlatformPointerButton, PlatformWheelEvent,
};
use smol_str::SmolStr;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum HostEvent {
    /// Content size in physical pixels.
    Resized {
        width: u32,
        height: u32,
    },
    ScaleFactorChanged(f32),
    /// Top-left corner in physical pixels, measured from the primary screen.
    Moved {
        x: i32,
        y: i32,
    },
    Focused(bool),
    Occluded(bool),
    ThemeChanged(WindowTheme),
    /// Logical position. AppKit keeps reporting it outside the window while a
    /// button is held.
    PointerMoved {
        x: f32,
        y: f32,
    },
    PointerLeft,
    PointerButton {
        button: PlatformPointerButton,
        pressed: bool,
    },
    Wheel(PlatformWheelEvent),
    Modifiers(Modifiers),
    Key {
        event: PlatformKeyEvent,
        /// Text to insert when nothing else handles the key.
        text: Option<SmolStr>,
    },
    ImeEnabled,
    ImeDisabled,
    ImePreedit(PlatformImePreedit),
    ImeCommit(String),
    FilesHovered(Vec<PathBuf>),
    FilesHoverCancelled,
    FilesDropped(Vec<PathBuf>),
}
