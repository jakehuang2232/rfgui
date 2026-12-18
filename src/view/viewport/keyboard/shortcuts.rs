//! Shortcut lookup follows the same logical ancestry as keyboard bubbling.
//! Maps live on committed nodes or on the app. Nothing survives an unmount.
use super::*;
use crate::platform::Key;
use crate::ui::{EventPhase, FocusReason, KeyDownHandlerProp};

struct Binding {
    owner: Option<NodeId>,
    repeat: bool,
    handler: KeyDownHandlerProp,
}

fn reserved_for_editor(key: Key, modifiers: Modifiers) -> bool {
    use Key::*;
    if modifiers.meta() || (modifiers.ctrl() && !modifiers.alt()) {
        return false;
    }
    // Letters can generate text with Shift, Option, AltGr or dead keys,
    // even when the current sample has no characters yet.
    !matches!(
        key,
        Escape
            | F1
            | F2
            | F3
            | F4
            | F5
            | F6
            | F7
            | F8
            | F9
            | F10
            | F11
            | F12
            | F13
            | F14
            | F15
            | F16
            | F17
            | F18
            | F19
            | F20
            | F21
            | F22
            | F23
            | F24
    )
}

impl Viewport {
    fn resolve_shortcut(
        &self,
        target: Option<NodeId>,
        key: Key,
        modifiers: Modifiers,
    ) -> Option<Binding> {
        let arena = &self.scene.node_arena;
        if !self.has_host_focus()
            || self.is_ime_composing()
            || matches!(key, Key::Unidentified(_))
            || (key == Key::Tab
                && !modifiers.intersects(Modifiers::CTRL | Modifiers::META | Modifiers::ALT))
            || (self
                .focused_node_id()
                .is_some_and(|id| arena.text_input_host(id))
                && reserved_for_editor(key, modifiers))
        {
            return None;
        }
        let capture = self.keyboard_capture_node_id();
        let mut current = target;
        while let Some(id) = current {
            let node = arena.get(id)?;
            if let Some((repeat, handler)) = node
                .interaction
                .shortcuts
                .as_ref()
                .and_then(|m| m.resolve(key, modifiers))
            {
                return Some(Binding {
                    owner: Some(id),
                    repeat,
                    handler,
                });
            }
            if capture.is_some() {
                return None;
            }
            current = arena.input_parent(id);
        }
        if capture.is_some() || self.active_modal_node_id().is_some() {
            return None;
        }
        let (repeat, handler) = self.app.as_ref()?.shortcuts()?.resolve(key, modifiers)?;
        Some(Binding {
            owner: None,
            repeat,
            handler,
        })
    }

    /// Host preflight for synchronous browser key delivery. A listener or a
    /// native control may still claim the key before the binding is applied.
    pub fn has_shortcut(&self, key: Key, modifiers: Modifiers) -> bool {
        self.resolve_shortcut(self.keyboard_dispatch_target(), key, modifiers)
            .is_some()
    }

    pub(super) fn dispatch_shortcut(
        &mut self,
        target: Option<NodeId>,
        data: KeyEventData,
        outcome: &mut DispatchOutcome,
    ) {
        if data.is_composing
            || !outcome.allows_default()
            || outcome.propagation_stopped
            || self.keyboard_dispatch_target() != target
        {
            return;
        }
        let Some(binding) = self.resolve_shortcut(target, data.key, data.modifiers) else {
            return;
        };
        outcome.handled = true;
        if data.repeat && !binding.repeat {
            return;
        }

        let arena = &self.scene.node_arena;
        let snapshot = |id| {
            let node = arena.get(id)?;
            let bounds = node.element.box_model_snapshot();
            Some(crate::ui::EventTarget::snapshot(
                id,
                dispatch::event_bounds(arena, id, &bounds),
                crate::ui::Rect::new(0., 0., bounds.width, bounds.height),
            ))
        };
        let mut meta = target
            .and_then(snapshot)
            .map(EventMeta::with_target)
            .unwrap_or_else(|| EventMeta::new(NodeId::default()));
        if let Some(id) = binding.owner.and_then(snapshot) {
            meta.set_current_target(id);
        }
        let path = std::iter::successors(target, |key| arena.input_parent(*key)).collect();
        meta.set_path(path);
        meta.mark_handled();
        self.dispatch_scope(|scene, _| {
            let mut event = KeyDownEvent {
                meta: meta.in_scene(scene),
                key: data,
            };
            if let Some(id) = binding.owner {
                event.meta.set_phase(if Some(id) == target {
                    EventPhase::AtTarget
                } else {
                    EventPhase::Bubbling
                });
            }
            binding.handler.call(&mut event);
        });
        outcome.default_prevented |= meta.default_prevented();
        outcome.propagation_stopped |= meta.propagation_stopped();
        self.queue_listener_actions(meta.take_viewport_listener_actions(), FocusReason::Shortcut);
        self.sync_focus_dispatch();
        self.request_redraw();
    }
}
