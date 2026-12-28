//! Which containers scroll, along the physical (popup-bounded) ancestors.
use super::*;
use crate::view::{base_component::DirtyPassMask, node_arena::NodeArena};

type Delta = (f32, f32);

fn remainder(delta: Delta, before: Delta, after: Delta) -> Delta {
    fn axis(d: f32, from: f32, to: f32) -> f32 {
        // Rounding at a large offset must never reverse the parent.
        (d - (to - from)).clamp(d.min(0.), d.max(0.))
    }
    (
        axis(delta.0, before.0, after.0),
        axis(delta.1, before.1, after.1),
    )
}

fn apply_one(arena: &NodeArena, key: NodeId, delta: &mut Delta) -> bool {
    if !arena.get(key).is_some_and(|n| {
        n.element.can_scroll_by(delta.0, delta.1)
            || n.element
                .scroll_destination(n.element.get_scroll_offset(), *delta)
                .is_none()
    }) {
        return false;
    }
    arena
        .mutate_element_ref_with_invalidation(key, |el, cx| {
            let before = el.get_scroll_offset();
            if !el.scroll_by(delta.0, delta.1) {
                return false;
            }
            let after = el.get_scroll_offset();
            if before != after {
                cx.invalidate(DirtyPassMask::RUNTIME);
                *delta = remainder(*delta, before, after);
            } else {
                // An opaque custom host may own its offset externally.
                *delta = (0., 0.);
            }
            true
        })
        .unwrap_or(false)
}

pub(super) fn apply_direct(arena: &NodeArena, target: NodeId, mut delta: Delta) -> bool {
    let mut changed = false;
    let mut current = Some(target);
    while let Some(key) = current {
        changed |= apply_one(arena, key, &mut delta);
        if delta == (0., 0.) {
            break;
        }
        current = arena.scroll_parent(key);
    }
    changed
}

impl Viewport {
    /// Scrolls with a run of wheel events. On each axis the first container
    /// that the run can move keeps it, and it ends at the edge of that one.
    pub(super) fn scroll_run(
        &mut self,
        target: Option<NodeId>,
        delta: Delta,
        animate: bool,
    ) -> bool {
        let mut changed = false;
        for (axis, delta) in [(delta.0, 0.), (0., delta.1)].into_iter().enumerate() {
            if delta == (0., 0.) {
                continue;
            }
            if let Some(container) = self.input_state.wheel.containers[axis] {
                changed |= self.scroll_alone(container, delta, animate);
                continue;
            }
            let mut current = target;
            while let Some(key) = current {
                if self.scroll_alone(key, delta, animate) {
                    self.input_state.wheel.containers[axis] = Some(key);
                    changed = true;
                    break;
                }
                current = self.scene.node_arena.scroll_parent(key);
            }
        }
        changed
    }

    fn scroll_alone(&mut self, key: NodeId, delta: Delta, animate: bool) -> bool {
        if animate {
            self.scroll_smoothly(key, delta)
        } else {
            self.scroll_motion(key, delta, false)
        }
    }

    pub(super) fn scroll_owner(&self, target: NodeId, delta: Delta) -> Option<NodeId> {
        let arena = &self.scene.node_arena;
        std::iter::successors(Some(target), |key| arena.scroll_parent(*key)).find(|key| {
            arena.get(*key).is_some_and(|n| {
                n.element.can_scroll_by(delta.0, delta.1)
                    || n.element.can_scroll_by(-delta.0, -delta.1)
            })
        })
    }

    pub(super) fn cancel_active_scroll_track(&mut self, id: TrackTarget, axis: ScrollAxis) -> bool {
        if self
            .transitions
            .scroll_transition_plugin
            .destination(id, axis)
            .is_none()
        {
            return false;
        }
        self.cancel_scroll_track(id, axis);
        true
    }

    pub(super) fn stop_smooth_scroll(&mut self, id: TrackTarget) {
        for axis in [ScrollAxis::X, ScrollAxis::Y] {
            self.cancel_active_scroll_track(id, axis);
        }
    }

    // Touching the surface stops both axes of the hit chain, even when
    // no movement has been sampled yet. Leave sibling animations alone.
    pub(super) fn brake_smooth_scroll(&mut self, target: NodeId) -> bool {
        let mut current = Some(target);
        let mut stopped = false;
        while let Some(key) = current {
            let arena = &self.scene.node_arena;
            current = arena.scroll_parent(key);
            let Some(id) = arena.get(key).map(|node| node.element.stable_id()) else {
                break;
            };
            for axis in [ScrollAxis::X, ScrollAxis::Y] {
                stopped |= self.cancel_active_scroll_track(id, axis);
            }
        }
        stopped
    }

    // Direct motion supersedes a smooth track only on axes that actually
    // moved. An inertial sample cannot acquire a different scroll owner.
    pub(super) fn scroll_motion(&mut self, target: NodeId, mut delta: Delta, chain: bool) -> bool {
        if !self.scene.node_arena.interactive(target) {
            return false;
        }
        let mut current = Some(target);
        let mut changed = false;
        while let Some(key) = current {
            let arena = &self.scene.node_arena;
            current = arena.scroll_parent(key);
            let before = delta;
            if apply_one(arena, key, &mut delta) {
                changed = true;
                let id = arena.get(key).unwrap().element.stable_id();
                for (axis, used) in [
                    (ScrollAxis::X, before.0 != delta.0),
                    (ScrollAxis::Y, before.1 != delta.1),
                ] {
                    if used {
                        self.cancel_active_scroll_track(id, axis);
                    }
                }
            }
            if !chain || delta == (0., 0.) {
                break;
            }
        }
        if changed {
            self.frame.pointer_hover_resync_pending = true;
            self.request_redraw();
        }
        changed
    }

    /// Animates `key` alone. Whatever goes past its edge is left out.
    pub(super) fn scroll_smoothly(&mut self, key: NodeId, mut delta: Delta) -> bool {
        let arena = &self.scene.node_arena;
        if !arena.interactive(key) || delta == (0., 0.) {
            return false;
        }
        let Some(node) = arena.get(key) else {
            return false;
        };
        let id = node.element.stable_id();
        let actual = node.element.get_scroll_offset();
        let plugin = &self.transitions.scroll_transition_plugin;
        // Account for samples queued between frames without speculative writes.
        let from = (
            plugin.destination(id, ScrollAxis::X).unwrap_or(actual.0),
            plugin.destination(id, ScrollAxis::Y).unwrap_or(actual.1),
        );
        let destination = node.element.scroll_destination(from, delta);
        drop(node);
        let mut changed = false;
        if let Some(to) = destination {
            for (axis, now, start, end) in [
                (ScrollAxis::X, actual.0, from.0, to.0),
                (ScrollAxis::Y, actual.1, from.1, to.1),
            ] {
                if start == end {
                    continue;
                }
                if (now - end).abs() <= 0.001 {
                    self.cancel_scroll_track(id, axis);
                    changed = true;
                } else {
                    changed |= self.start_scroll_track(id, axis, now, end);
                }
            }
        } else {
            changed = apply_one(arena, key, &mut delta);
        }
        if changed {
            self.frame.pointer_hover_resync_pending = true;
            self.request_redraw();
        }
        changed
    }
}

#[cfg(test)]
mod tests;
