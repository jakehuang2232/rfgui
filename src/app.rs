//! `App` trait and supporting types — the contract between user code and
//! any backend runner.
//!
//! The engine owns the app lifecycle. A host gives the viewport a
//! [`Platform`](crate::platform::Platform) and passes its events on.
//!
//! Flow per frame / event batch:
//!   1. The host calls one `Viewport::dispatch_app_*` method for an event. The
//!      viewport tells the app, then carries out its own behavior.
//!   2. `Viewport::render_frame` runs `App::build` inside a root render when
//!      the tree is out of date, then commits and paints it.
//!   3. Before either returns, the viewport passes the cursor, clipboard,
//!      redraw and window requests on to the platform.

use crate::platform::{
    PlatformImePreedit, PlatformInfo, PlatformKeyEvent, PlatformPointerEvent, PlatformTextInput,
    PlatformWheelEvent, Screen,
};
use crate::ui::{Menu, RsxNode};
use crate::view::viewport::ViewportControl;

mod colors;
mod window;
mod window_ref;
pub use colors::{ColorConfig, ColorOutput};
pub use window::{AppConfig, Launch, WindowIcon, WindowRelation};
pub use window_ref::WindowRef;

/// Light or dark, as the user set it for the system. Read it with
/// [`use_platform`](crate::ui::use_platform). Apps typically use this to
/// re-pick a colour palette.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WindowTheme {
    /// Also where the system does not tell.
    #[default]
    Light,
    Dark,
}

/// How a window takes up the screen. Read it with
/// [`ViewportHandle::window_mode`](crate::ui::ViewportHandle::window_mode).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowMode {
    #[default]
    Normal,
    Minimized,
    Maximized,
    Fullscreen,
}

/// Platform-neutral application event. Wraps the `Platform*Event` types
/// from `crate::platform::input`. A host passes window events to
/// `Viewport::dispatch_app_event`; pointer, wheel, key and text events reach
/// the app through the `Viewport` method for that kind of input.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum AppEvent {
    Pointer(PlatformPointerEvent),
    Wheel(PlatformWheelEvent),
    Key(PlatformKeyEvent),
    TextInput(PlatformTextInput),
    ImePreedit(PlatformImePreedit),
    /// Surface size changed, in physical pixels. The viewport takes on the
    /// size and scale before the app sees this.
    Resized {
        width: u32,
        height: u32,
        /// Scale factor in effect at the time of this event. Sent
        /// alongside the size so the `App` can compute logical px
        /// without racing a separate `ScaleFactorChanged`.
        scale: f32,
    },
    /// DPI / scale factor changed. The viewport takes it on, and
    /// `suggested_size` with it, before the app sees this. That is the new
    /// physical size, or `None` when a `Resized` tells it.
    ScaleFactorChanged {
        scale: f32,
        suggested_size: Option<(u32, u32)>,
    },
    /// Host window moved. The top-left corner, as in [`AppConfig::position`].
    Moved {
        x: i32,
        y: i32,
    },
    /// Host window was minimized, maximized, put into fullscreen or back.
    /// A host may report the mode at any time: the viewport takes it on and
    /// only passes on a new one.
    WindowModeChanged(WindowMode),
    /// Host window is on another screen, or something about its screen changed.
    /// It is one of [`PlatformInfo::screens`]. As with the mode, a host may
    /// repeat it.
    ScreenChanged(Screen),
    /// Host surface occluded / unoccluded. When `true`, the app should
    /// skip rendering to save work; unchanged state still gets a single
    /// event.
    Occluded(bool),
    /// A setting of the system changed, such as light to dark. The viewport
    /// sends this by itself after asking [`Platform::info`]; a host does not.
    ///
    /// [`Platform::info`]: crate::platform::Platform::info
    PlatformChanged(PlatformInfo),
    /// Host window or canvas gained or lost focus. The viewport suspends
    /// or restores element focus before delivering this to the app.
    HostFocus(bool),
}

/// View into the world that `App` methods are allowed to mutate.
///
/// The clipboard, the cursor and redraws are on `viewport`, as is
/// [`platform_mut`](ViewportControl::platform_mut) for what only the host's
/// own platform type offers.
pub struct AppContext<'a> {
    pub viewport: ViewportControl<'a>,
}

/// Wheel / trackpad input normalization parameters.
///
/// Host wheel events come in two shapes: discrete mouse "line" ticks and
/// continuous trackpad "pixel" deltas. Without normalization the former
/// feels too slow and the latter too fast and jittery around zero. These
/// knobs are plain data so the engine can own them without depending on
/// any host event type.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelConfig {
    /// Logical-pixel distance one mouse-wheel line tick scrolls.
    pub mouse_line_step: f32,
    /// Multiplier applied to trackpad pixel deltas after they've been
    /// converted to logical pixels via the viewport scale factor.
    pub touchpad_pixel_scale: f32,
    /// Absolute trackpad delta (in logical pixels, per axis) below which
    /// the event is dropped. Kills sub-pixel jitter at rest.
    pub touchpad_deadzone: f32,
}

impl Default for WheelConfig {
    fn default() -> Self {
        Self {
            mouse_line_step: 28.0,
            touchpad_pixel_scale: 1.0,
            touchpad_deadzone: 0.5,
        }
    }
}

/// Contract an application implements to run under a backend runner.
///
/// Implementors own their UI state and return a fresh `RsxNode` from
/// `build` on every render. `on_event` is called before `build`; event
/// handlers may mutate self and request a redraw through
/// `ctx.viewport.request_redraw()`.
///
/// Default method impls let simple apps only override `build`.
pub trait App {
    fn build(&mut self, ctx: &mut AppContext<'_>) -> RsxNode;

    fn on_event(&mut self, _event: &AppEvent, _ctx: &mut AppContext<'_>) {}

    /// Fallback commands for this window when no local binding matched.
    /// Never queried through a modal or exclusive keyboard capture.
    fn shortcuts(&self) -> Option<&crate::ui::ShortcutMap> {
        None
    }

    /// The menu bar of this window. The system shows it where it has a place
    /// for one, and a component of the window does elsewhere, see
    /// [`PlatformInfo::shows_menu_bar`]. The engine calls this right before
    /// each `build` and in the same way, so state read here brings a new menu
    /// once it changes.
    ///
    /// macOS always has a menu for the app itself, and adds "Edit" and
    /// "Window" when there is nothing to copy and to minimize with.
    fn menu_bar(&mut self, _ctx: &mut AppContext<'_>) -> Option<Menu> {
        None
    }

    /// Called once, before the first event or frame. The host has attached
    /// the surface by then, so hooks that need the GPU (texture upload, font
    /// preloading, …) go here.
    fn on_ready(&mut self, _ctx: &mut AppContext<'_>) {}

    /// The user started the app with files or arguments, opened a file with it
    /// while it runs, or started it again where only one may run. One window
    /// gets this, the one in front.
    fn on_launch(&mut self, _launch: &Launch, _ctx: &mut AppContext<'_>) {}

    /// The user wants to close the window or quit. Return `false` to stay,
    /// for example after setting state that shows a question about unsaved
    /// changes, and send
    /// [`WindowCommand::Close`](crate::platform::WindowCommand::Close) once
    /// that is settled, which does not ask again.
    ///
    /// Quitting asks the app of every window, and one that stays keeps them
    /// all. Closing a window also asks those that belong to it. A browser only shows a question of its own.
    fn should_close(&mut self, _ctx: &mut AppContext<'_>) -> bool {
        true
    }

    /// The window is about to close. This is the last chance to save, and
    /// cannot be refused.
    fn on_shutdown(&mut self, _ctx: &mut AppContext<'_>) {}
}

#[cfg(test)]
mod tests;
