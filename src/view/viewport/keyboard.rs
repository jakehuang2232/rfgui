use super::*;
use crate::ui::DispatchOutcome;

impl Viewport {
    /// Compatibility entry point. Returns whether the event reached the tree.
    pub fn dispatch_platform_key_event(&mut self, event: &PlatformKeyEvent) -> bool {
        self.dispatch_platform_key_event_outcome(event).dispatched
    }

    /// Send a key to the current routing target and report the listener decisions
    /// before the host derives text or clipboard operations from the same key.
    pub fn dispatch_platform_key_event_outcome(
        &mut self,
        event: &PlatformKeyEvent,
    ) -> DispatchOutcome {
        self.dispatch_key(
            KeyEventData {
                key: event.key,
                characters: event.characters.clone(),
                modifiers: event.modifiers,
                repeat: event.repeat,
                is_composing: event.is_composing,
                location: crate::ui::KeyLocation::from_key(event.key),
                timestamp: event.timestamp,
            },
            event.pressed,
        )
    }

    #[doc(hidden)]
    pub fn dispatch_key_down_event(&mut self, data: KeyEventData) -> bool {
        self.dispatch_key(data, true).dispatched
    }

    #[doc(hidden)]
    pub fn dispatch_key_up_event(&mut self, data: KeyEventData) -> bool {
        self.dispatch_key(data, false).dispatched
    }

    fn dispatch_key(&mut self, data: KeyEventData, pressed: bool) -> DispatchOutcome {
        let _batch = self.runtime.begin_batch();
        let Some(target) = self.keyboard_dispatch_target() else {
            return DispatchOutcome::default();
        };
        let mut meta = EventMeta::new(target);
        let dispatched = self.dispatch_scope(|scene, control| {
            let meta = meta.in_scene(scene);
            if pressed {
                let mut event = KeyDownEvent { meta, key: data };
                dispatch::dispatch_key_down_bubble(scene.arena(), target, &mut event, control)
            } else {
                let mut event = KeyUpEvent { meta, key: data };
                dispatch::dispatch_key_up_bubble(scene.arena(), target, &mut event, control)
            }
        });
        let outcome = DispatchOutcome {
            dispatched,
            handled: meta.handled(),
            default_prevented: meta.default_prevented(),
            propagation_stopped: meta.propagation_stopped(),
        };
        self.apply_viewport_listener_actions(meta.take_viewport_listener_actions());
        if dispatched {
            self.request_redraw();
        }
        outcome
    }
}
