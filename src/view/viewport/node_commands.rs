//! Carries out what handlers ask of a node through a `NodeRef` or an
//! `EventTarget`.
//!
//! Focus and selection change when the event ends. Scrolling waits for the
//! layout of the next frame, so it works with the content the same handler
//! changed. A ref to a node that is not committed yet waits for that frame
//! too, and is given up when the node is still missing then.
use super::*;
use crate::ui::{
    CommandTarget, FocusReason, NodeAction, NodeCommand, Rect, ScrollAlignment,
    ScrollIntoViewOptions,
};
use crate::view::base_component::{DirtyPassMask, TextArea};

type Delta = (f32, f32);

fn aligned_delta(target: Rect, container: Rect, options: ScrollIntoViewOptions) -> Delta {
    let nearest = dispatch::nearest_scroll_delta(target, container);
    let axis = |alignment, nearest, start: f32, length: f32, origin: f32, extent: f32| {
        let leading = start - origin;
        let room = extent - length;
        match alignment {
            ScrollAlignment::Nearest => nearest,
            ScrollAlignment::Start => leading,
            ScrollAlignment::Center => leading - room / 2.,
            ScrollAlignment::End => leading - room,
        }
    };
    (
        axis(
            options.inline,
            nearest.0,
            target.x,
            target.width,
            container.x,
            container.width,
        ),
        axis(
            options.block,
            nearest.1,
            target.y,
            target.height,
            container.y,
            container.height,
        ),
    )
}

impl Viewport {
    /// Runs what an event asked for, once it has been delivered.
    pub(super) fn run_node_commands(&mut self, reason: FocusReason) {
        if !crate::ui::has_queued_commands() {
            return;
        }
        // An undone change may ask for focus, so it comes first.
        self.run_undo_requests();
        let mut waiting = Vec::new();
        for command in crate::ui::take_node_commands() {
            if command.action.needs_layout() {
                waiting.push(command);
            } else if let Some(key) = self.scene.node_arena.find_node(&command.target) {
                if command.action.moves_focus() {
                    waiting.retain(|earlier: &NodeCommand| !earlier.action.moves_focus());
                }
                self.run_input_command(key, command.action, reason);
            } else if matches!(command.target, CommandTarget::Ref(_)) {
                waiting.push(command);
            }
        }
        if !waiting.is_empty() {
            crate::ui::defer_node_commands(waiting);
            self.request_redraw();
        }
    }

    /// Runs what waited for this frame's layout.
    pub(super) fn run_node_commands_after_layout(&mut self) {
        if !crate::ui::has_queued_commands() {
            return;
        }
        let (scrolls, inputs): (Vec<_>, Vec<_>) = crate::ui::take_node_commands()
            .into_iter()
            .partition(|command| command.action.needs_layout());
        for command in inputs {
            if let Some(key) = self.scene.node_arena.find_node(&command.target) {
                self.run_input_command(key, command.action, FocusReason::Programmatic);
            }
        }
        // Focus reveals its node, so an explicit scroll comes after it.
        self.sync_focus_dispatch();
        for command in scrolls {
            if let Some(key) = self.scene.node_arena.find_node(&command.target) {
                self.run_scroll_command(key, command.action);
            }
        }
    }

    fn run_input_command(&mut self, key: NodeId, action: NodeAction, reason: FocusReason) {
        match action {
            NodeAction::Focus => self.queue_focus(Some(key), reason),
            NodeAction::Blur => {
                if self.focused_node_id() == Some(key) {
                    self.queue_focus(None, reason);
                }
            }
            NodeAction::CaptureKeyboard => self.set_keyboard_capture(Some(key)),
            NodeAction::ReleaseKeyboard => {
                if self.keyboard_capture_node_id() == Some(key) {
                    self.set_keyboard_capture(None);
                }
            }
            NodeAction::SelectAll => {
                self.select_text(key, TextArea::select_all);
            }
            NodeAction::SelectRange { start, end } => {
                self.select_text(key, |area| area.select_range(start, end));
            }
            NodeAction::ScrollTo { .. }
            | NodeAction::ScrollBy { .. }
            | NodeAction::ScrollIntoView(_)
            | NodeAction::Undo(_) => {}
        }
    }

    /// Returns false when the node is not a `TextArea` that takes input.
    pub(super) fn select_text(&mut self, key: NodeId, select: impl FnOnce(&mut TextArea)) -> bool {
        let arena = &self.scene.node_arena;
        if !arena.interactive(key) {
            return false;
        }
        let selected = arena.mutate_element_ref_with_invalidation(key, |element, cx| {
            let Some(area) = element.as_any_mut().downcast_mut::<TextArea>() else {
                return false;
            };
            select(area);
            cx.invalidate(element.local_dirty_flags());
            true
        });
        if selected != Some(true) {
            return false;
        }
        // The caret may have scrolled the text.
        self.focus.reveal_scrolled = true;
        self.request_redraw();
        true
    }

    fn run_scroll_command(&mut self, key: NodeId, action: NodeAction) {
        match action {
            NodeAction::ScrollTo { x, y } => {
                let arena = &self.scene.node_arena;
                let (from_x, from_y) = arena.scroll_extent(key).offset;
                // An animation passing this very offset must stop here too.
                if let Some(id) = arena.get(key).map(|node| node.element.stable_id()) {
                    self.stop_smooth_scroll(id);
                }
                self.scroll_node(key, (x - from_x, y - from_y), false);
            }
            NodeAction::ScrollBy { dx, dy } => {
                self.scroll_node(key, (dx, dy), false);
            }
            NodeAction::ScrollIntoView(options) => self.scroll_node_into_view(key, options),
            _ => {}
        }
    }

    /// Scrolls the containers around `key`, innermost first, until it is in
    /// view in the outermost one.
    fn scroll_node_into_view(&mut self, key: NodeId, options: ScrollIntoViewOptions) {
        let arena = &self.scene.node_arena;
        let bounds = |arena: &crate::view::NodeArena, key| {
            let node = arena.get(key)?;
            Some(dispatch::event_bounds(
                arena,
                key,
                &node.element.box_model_snapshot(),
            ))
        };
        if !arena.interaction_state(key).visible {
            return;
        }
        let Some(mut target) = bounds(arena, key) else {
            return;
        };
        let mut current = arena.scroll_parent(key);
        while let Some(container) = current {
            let arena = &self.scene.node_arena;
            current = arena.scroll_parent(container);
            let Some(view) = bounds(arena, container) else {
                break;
            };
            let delta = aligned_delta(target, view, options);
            let (dx, dy) = self.scroll_node(container, delta, options.smooth);
            target.x -= dx;
            target.y -= dy;
        }
    }

    /// Scrolls one container and returns how far it went, or goes when it is
    /// animated.
    fn scroll_node(&mut self, key: NodeId, delta: Delta, smooth: bool) -> Delta {
        if delta.0.is_nan() || delta.1.is_nan() {
            return (0., 0.);
        }
        let Some(node) = self.scene.node_arena.get(key) else {
            return (0., 0.);
        };
        let id = node.element.stable_id();
        let from = node.element.get_scroll_offset();
        let to = node.element.scroll_destination(from, delta);
        drop(node);
        // An animation still running would take the content away again.
        for (axis, delta) in [(ScrollAxis::X, delta.0), (ScrollAxis::Y, delta.1)] {
            if delta != 0. {
                self.cancel_active_scroll_track(id, axis);
            }
        }
        if smooth && let Some(to) = to {
            self.start_scroll_track(id, ScrollAxis::X, from.0, to.0);
            self.start_scroll_track(id, ScrollAxis::Y, from.1, to.1);
            self.request_redraw();
            return (to.0 - from.0, to.1 - from.1);
        }
        let moved = self
            .scene
            .node_arena
            .mutate_element_ref_with_invalidation(key, |element, cx| {
                match to {
                    Some(to) if to != from => element.set_scroll_offset(to),
                    Some(_) => {}
                    // A custom host that keeps its offset to itself.
                    None => {
                        element.scroll_by(delta.0, delta.1);
                    }
                }
                let after = element.get_scroll_offset();
                if after != from {
                    cx.invalidate(DirtyPassMask::RUNTIME);
                }
                (after.0 - from.0, after.1 - from.1)
            })
            .unwrap_or_default();
        if moved != (0., 0.) {
            self.focus.reveal_scrolled = true;
            self.frame.pointer_hover_resync_pending = true;
            self.request_redraw();
        }
        moved
    }
}

#[cfg(test)]
mod tests;
