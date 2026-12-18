//! `use_viewport` hook and deferred viewport action queue.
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
use crate::style::{Color, Cursor};

/// Queued mutation to be applied to the live `Viewport` on the next
/// render pass. Variants map 1:1 to `ViewportControl` setters so the
/// dispatch site stays mechanical.
#[derive(Debug, Clone, Copy, PartialEq)]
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
    SetCursor(Option<Cursor>),
    RequestRedraw,
}

/// Handle returned by [`use_viewport`]. Methods do not touch the live
/// viewport directly — they push an action onto the owning runtime queue
/// which the engine drains before the next render.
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

    pub fn set_cursor(&self, cursor: Option<Cursor>) {
        self.owner.push(ViewportAction::SetCursor(cursor));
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
/// `#[component]` render function or any callback that needs to mutate
/// the viewport without owning a reference to it.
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
