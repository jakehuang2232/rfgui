//! What a native window reports.
use crate::app::{AppEvent, Launch};
use crate::platform::{
    Modifiers, PlatformContact, PlatformDrag, PlatformGestureEvent, PlatformImePreedit,
    PlatformIncomingDrag, PlatformKeyEvent, PlatformPointerEvent, PlatformWheelEvent,
};
use crate::ui::StandardItem;
use smol_str::SmolStr;

/// Anything that happens to a window. The method of
/// [`Viewport`](crate::view::Viewport) for the same kind of input says more
/// about each.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum WindowInput {
    /// An event of the window itself: its size, scale, place, mode, focus, or
    /// whether anything of it can be seen. The other kinds of [`AppEvent`] are
    /// input, which has variants of its own here.
    Window(AppEvent),
    /// A mouse or pen.
    Pointer(PlatformPointerEvent),
    PointerLeft,
    /// A finger on a touch screen.
    Contact(PlatformContact),
    Wheel(PlatformWheelEvent),
    Gesture(PlatformGestureEvent),
    Modifiers(Modifiers),
    Key {
        event: PlatformKeyEvent,
        /// Text to insert when nothing else handles the key.
        text: Option<SmolStr>,
    },
    /// An input method starts to compose text.
    ImeEnabled,
    ImeDisabled,
    ImePreedit(PlatformImePreedit),
    ImeCommit(String),
    /// A drag that started in this window and that the system carries.
    OwnDrag(PlatformDrag),
    /// Something from another app or another window.
    IncomingDrag(PlatformIncomingDrag),
    /// An item of the app's menu bar, by its place in the menu.
    MenuItem(usize),
    /// An item of the last context menu, by its place in the menu.
    ContextMenuItem(usize),
    /// An item that every app has.
    StandardItem(StandardItem),
    /// What the user started the app with. Only for the window that stands for
    /// the app, see [`WindowHost::root`](super::WindowHost::root).
    Launch(Launch),
}

impl WindowInput {
    /// Whether it is meant for something in the window, which has to be there
    /// first.
    pub(super) fn needs_content(&self) -> bool {
        !matches!(self, Self::Window(_) | Self::Modifiers(_) | Self::Launch(_))
    }
}

impl From<AppEvent> for WindowInput {
    fn from(event: AppEvent) -> Self {
        Self::Window(event)
    }
}

impl From<PlatformPointerEvent> for WindowInput {
    fn from(event: PlatformPointerEvent) -> Self {
        Self::Pointer(event)
    }
}
