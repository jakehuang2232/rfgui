//! What one native window reports to its host, in engine types.
use crate::instance::Start;
use rfgui::app::WindowMode;
use rfgui::platform::{
    Modifiers, PlatformDrag, PlatformGestureEvent, PlatformImePreedit, PlatformKeyEvent,
    PlatformPointerButton, PlatformWheelEvent,
};
use rfgui::ui::StandardItem;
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
    ModeChanged(WindowMode),
    /// Logical position. AppKit keeps reporting it outside the window while a
    /// button is held.
    PointerMoved {
        x: f32,
        y: f32,
    },
    PointerLeft,
    /// Another window takes the input from here on.
    PointerCancelled,
    PointerButton {
        button: PlatformPointerButton,
        pressed: bool,
    },
    Wheel(PlatformWheelEvent),
    Gesture(PlatformGestureEvent),
    /// A drag that started in this window.
    OwnDrag(PlatformDrag),
    Modifiers(Modifiers),
    Key {
        event: PlatformKeyEvent,
        /// Text to insert when nothing else handles the key.
        text: Option<SmolStr>,
    },
    /// An item of the app's menu bar, by its place in the menu.
    MenuPicked(usize),
    /// An item that every app has.
    StandardItem(StandardItem),
    ImeEnabled,
    ImeDisabled,
    ImePreedit(PlatformImePreedit),
    ImeCommit(String),
    /// Files from another app, at a logical position.
    FilesOver {
        position: (f32, f32),
        files: Vec<PathBuf>,
    },
    FilesLeft,
    /// The user handed something to the app, which this window represents.
    Launched(Start),
    FilesDropped {
        position: (f32, f32),
        files: Vec<PathBuf>,
    },
}
