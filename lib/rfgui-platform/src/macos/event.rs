//! What one native window reports to its host, in engine types.
use crate::instance::Start;
use rfgui::app::WindowMode;
use rfgui::platform::{
    Modifiers, PlatformDrag, PlatformGestureEvent, PlatformImePreedit, PlatformIncomingDrag,
    PlatformKeyEvent, PlatformPointerButton, PlatformWheelEvent,
};
use rfgui::ui::StandardItem;
use smol_str::SmolStr;

/// Two of these are never the same.
#[derive(Debug, Clone)]
pub(crate) struct Incoming(pub(crate) PlatformIncomingDrag);

impl PartialEq for Incoming {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum HostEvent {
    /// Content size in physical pixels.
    Resized {
        width: u32,
        height: u32,
    },
    ScaleFactorChanged(f32),
    /// Top-left corner, measured from that of the main screen.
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
    /// An item of the last context menu, by its place in the menu.
    ContextMenuPicked(usize),
    /// An item that every app has.
    StandardItem(StandardItem),
    ImeEnabled,
    ImeDisabled,
    ImePreedit(PlatformImePreedit),
    ImeCommit(String),
    /// Something from another app.
    IncomingDrag(Incoming),
    /// The user handed something to the app, which this window represents.
    Launched(Start),
}
