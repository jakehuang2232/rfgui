//! `use_viewport` hook: the state of the window, and a deferred viewport
//! action queue.
//!
//! Lets component event handlers mutate viewport state (primarily debug
//! toggles) without either (a) threading `event.viewport` through every
//! callback closure or (b) routing values through global atomics that the
//! main render loop then re-applies.
//!
//! Usage:
//!
//! ```ignore
//! let viewport = use_viewport();
//! on_click(move |_| viewport.set_debug_trace_render_time(true))
//! ```
//!
//! A handle targets the runtime that issued it, even when called from another
//! window. It does not keep the viewport alive.

use super::state::RuntimeId;
use super::{DefaultShortcut, Menu};
use crate::app::{ColorConfig, WindowMode};
use crate::platform::{Screen, WindowCommand};
use crate::style::{Color, Cursor};

/// Queued mutation to be applied to the live `Viewport` on the next
/// render pass. Variants map 1:1 to `ViewportControl` setters so the
/// dispatch site stays mechanical.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ViewportAction {
    SetDebugTraceFps(bool),
    SetDebugTraceRenderTime(bool),
    SetDebugTraceLayoutDetail(bool),
    SetDebugTraceCompileDetail(bool),
    SetDebugTraceExecuteDetail(bool),
    SetDebugGeometryOverlay(bool),
    SetDebugRetainedAutoOverlay(bool),
    SetDebugRetainedAutoShowReuse(bool),
    SetDebugRetainedAutoShowReraster(bool),
    SetDebugRetainedAutoShowTransient(bool),
    SetClearColor(Color),
    SetColorConfig(ColorConfig),
    SetCursor(Option<Cursor>),
    RequestRedraw,
}

/// Handle returned by [`use_viewport`].
///
/// The readers tell what the window is like now. A component that calls one
/// renders again when that value changes.
///
/// The setters do not touch the live viewport directly — they push an action
/// onto the owning runtime queue which the engine drains before the next
/// render.
#[derive(Debug, Clone, Copy)]
pub struct ViewportHandle {
    owner: RuntimeId,
}

impl Default for ViewportHandle {
    fn default() -> Self {
        use_viewport()
    }
}

impl ViewportHandle {
    /// Width and height in logical pixels, at least one each.
    pub fn size(&self) -> (f32, f32) {
        self.owner.host_state(|host| host.size.get())
    }

    /// Physical pixels per logical pixel.
    pub fn scale_factor(&self) -> f32 {
        self.owner.host_state(|host| host.scale_factor.get())
    }

    /// Whether the window has the focus of the system.
    pub fn is_focused(&self) -> bool {
        self.owner.host_state(|host| host.focused.get())
    }

    pub fn window_mode(&self) -> WindowMode {
        self.owner.host_state(|host| host.window_mode.get())
    }

    /// The screen that has most of the window. `None` where the system does not
    /// tell, as in a browser.
    pub fn screen(&self) -> Option<Screen> {
        self.owner.host_state(|host| host.screen.get())
    }

    /// The keys that built-in behavior uses here, to show them with
    /// [`Shortcut::label`](super::Shortcut::label).
    pub fn default_shortcut(&self) -> DefaultShortcut {
        self.owner.host_state(|host| host.keys.get())
    }

    /// What [`App::menu_bar`](crate::app::App::menu_bar) returned last, for a
    /// component that draws it. Handlers may be older than the app's latest, so
    /// pick an item with [`EventViewport::select_menu_bar_item`].
    ///
    /// [`EventViewport::select_menu_bar_item`]: super::EventViewport::select_menu_bar_item
    pub fn menu_bar(&self) -> Menu {
        self.owner.host_state(|host| host.menu_bar.get()).0
    }

    pub(crate) fn context_menu(&self) -> Option<super::OpenContextMenu> {
        self.owner.host_state(|host| host.context_menu.get())
    }

    pub(crate) fn autoscroll(&self) -> Option<super::AutoscrollMark> {
        self.owner.host_state(|host| host.autoscroll.get())
    }

    pub(crate) fn close_context_menu(&self) {
        self.owner.host_state(|host| host.context_menu.set(None));
    }

    pub fn set_debug_trace_fps(&self, enabled: bool) {
        self.owner.push(ViewportAction::SetDebugTraceFps(enabled));
    }

    pub fn set_debug_trace_render_time(&self, enabled: bool) {
        self.owner
            .push(ViewportAction::SetDebugTraceRenderTime(enabled));
    }

    pub fn set_debug_trace_layout_detail(&self, enabled: bool) {
        self.owner
            .push(ViewportAction::SetDebugTraceLayoutDetail(enabled));
    }

    pub fn set_debug_trace_compile_detail(&self, enabled: bool) {
        self.owner
            .push(ViewportAction::SetDebugTraceCompileDetail(enabled));
    }

    pub fn set_debug_trace_execute_detail(&self, enabled: bool) {
        self.owner
            .push(ViewportAction::SetDebugTraceExecuteDetail(enabled));
    }

    pub fn set_debug_geometry_overlay(&self, enabled: bool) {
        self.owner
            .push(ViewportAction::SetDebugGeometryOverlay(enabled));
    }

    pub fn set_debug_retained_auto_overlay(&self, enabled: bool) {
        self.owner
            .push(ViewportAction::SetDebugRetainedAutoOverlay(enabled));
    }

    pub fn set_debug_retained_auto_show_reuse(&self, enabled: bool) {
        self.owner
            .push(ViewportAction::SetDebugRetainedAutoShowReuse(enabled));
    }

    pub fn set_debug_retained_auto_show_reraster(&self, enabled: bool) {
        self.owner
            .push(ViewportAction::SetDebugRetainedAutoShowReraster(enabled));
    }

    pub fn set_debug_retained_auto_show_transient(&self, enabled: bool) {
        self.owner
            .push(ViewportAction::SetDebugRetainedAutoShowTransient(enabled));
    }

    pub fn set_clear_color(&self, color: Color) {
        self.owner.push(ViewportAction::SetClearColor(color));
    }

    /// Change how the window puts out colors, from the next frame on.
    pub fn set_color_config(&self, config: ColorConfig) {
        self.owner.push(ViewportAction::SetColorConfig(config));
    }

    pub fn set_cursor(&self, cursor: Option<Cursor>) {
        self.owner.push(ViewportAction::SetCursor(cursor));
    }

    /// Ask something of the window, from a timer, a finished dialog or another
    /// window. The host carries it out after the current event.
    pub fn window_command(&self, command: WindowCommand) {
        self.owner.push_window_command(command);
    }

    /// Wake the owning viewport and request a redraw. With an attached
    /// App, a pending request at the start of `Viewport::render_frame`
    /// also runs `App::build`, even when no reactive state changed.
    /// Multiple requests before the same frame cause a single build.
    /// Hosts that only need to repaint can call `Viewport::request_redraw`.
    pub fn request_redraw(&self) {
        self.owner.push(ViewportAction::RequestRedraw);
    }
}

/// Component-side hook returning a [`ViewportHandle`]. Call inside a
/// `#[component]` render function or any callback that needs to read or
/// mutate the viewport without owning a reference to it.
pub fn use_viewport() -> ViewportHandle {
    ViewportHandle {
        owner: RuntimeId::current(),
    }
}

/// Drain every pending `ViewportAction` from the owning runtime queue.
/// Intended solely for the viewport render path — normal user code
/// should go through [`use_viewport`].
#[doc(hidden)]
pub fn drain_viewport_actions() -> Vec<ViewportAction> {
    super::state::drain_actions()
}

#[cfg(test)]
mod tests;
