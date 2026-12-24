//! Delivers `on_scroll`.
use super::*;
use crate::ui::{EventMeta, EventPhase, EventTarget, Rect, ScrollEvent};

impl Viewport {
    /// Tells the nodes that scrolled since the last frame. This comes before
    /// the app is built, so what a handler sets is drawn together with the
    /// scrolled content. A scroll that happens later in the frame, such as a
    /// step of an animation, is told in the next one.
    pub(super) fn dispatch_scroll_events(&mut self) {
        for (key, extent) in self.scene.node_arena.take_scrolled() {
            let arena = &self.scene.node_arena;
            let Some(node) = arena.get(key) else {
                continue;
            };
            let Some(handler) = node.interaction.on_scroll.clone() else {
                continue;
            };
            let snapshot = node.element.box_model_snapshot();
            let target = EventTarget::snapshot(
                key,
                dispatch::event_bounds(arena, key, &snapshot),
                Rect::new(0., 0., snapshot.width, snapshot.height),
            );
            drop(node);
            let _batch = self.runtime.begin_batch();
            let mut meta = EventMeta::with_target(target);
            self.dispatch_scope(|scene, _| {
                let mut event = ScrollEvent {
                    meta: meta.in_scene(scene),
                    offset: extent.offset,
                    max_offset: extent.max,
                    view_size: extent.view,
                };
                event.meta.set_path(vec![key]);
                event.meta.set_phase(EventPhase::AtTarget);
                handler.call(&mut event);
            });
            self.apply_viewport_listener_actions(meta.take_viewport_listener_actions());
        }
    }
}

#[cfg(test)]
mod tests;
