use super::*;
use crate::ui::DispatchOutcome;

mod shortcuts;
#[cfg(test)]
mod tests;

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
        let free = self.keyboard_capture_node_id().is_none();
        let mut outcome = self.send_key(data.clone(), pressed);
        if free && self.menu_bar_key(data, pressed, outcome) {
            outcome.handled = true;
        }
        outcome
    }

    fn send_key(&mut self, mut data: KeyEventData, pressed: bool) -> DispatchOutcome {
        if !self.has_host_focus() {
            return DispatchOutcome::default();
        }
        if pressed
            && !data.repeat
            && self.end_autoscroll()
            && data.key == crate::platform::Key::Escape
        {
            return DispatchOutcome {
                handled: true,
                ..Default::default()
            };
        }
        // After a command redirects focus, repeats still belong to that
        // press. Only an explicit repeatable binding may run again.
        if !pressed || !data.repeat {
            self.input_state.shortcut_keys.remove(&data.key);
        } else if !self.accepts_command_repeat(&data) {
            return DispatchOutcome {
                handled: true,
                ..Default::default()
            };
        }
        data.is_composing |= self.is_ime_composing();
        let _batch = self.runtime.begin_batch();
        if pressed {
            self.close_initial_focus();
            use crate::platform::Key;
            if !data.is_composing
                && !matches!(
                    data.key,
                    Key::ShiftLeft
                        | Key::ShiftRight
                        | Key::ControlLeft
                        | Key::ControlRight
                        | Key::AltLeft
                        | Key::AltRight
                        | Key::MetaLeft
                        | Key::MetaRight
                )
            {
                self.set_input_modality(crate::ui::InputModality::Keyboard);
            }
        }
        let tab = pressed
            && data.key == crate::platform::input::Key::Tab
            && !data.is_composing
            && !data
                .modifiers
                .intersects(Modifiers::CTRL | Modifiers::META | Modifiers::ALT);
        let Some(target) = self.keyboard_dispatch_target() else {
            let mut outcome = DispatchOutcome {
                handled: tab && self.active_modal_node_id().is_some(),
                ..Default::default()
            };
            if pressed && !tab {
                self.dispatch_shortcut(None, data, &mut outcome);
            }
            return outcome;
        };
        let activation = self.prepare_activation(target, &data, pressed);
        let backwards = data.modifiers.shift();
        let mut meta = EventMeta::new(target);
        let dispatched = self.dispatch_scope(|scene, control| {
            let meta = meta.in_scene(scene);
            if pressed {
                let mut event = KeyDownEvent {
                    meta,
                    key: data.clone(),
                };
                dispatch::dispatch_key_down_bubble(scene.arena(), target, &mut event, control)
            } else {
                let mut event = KeyUpEvent {
                    meta,
                    key: data.clone(),
                };
                dispatch::dispatch_key_up_bubble(scene.arena(), target, &mut event, control)
            }
        });
        let mut outcome = DispatchOutcome {
            dispatched,
            handled: meta.handled(),
            default_prevented: meta.default_prevented(),
            propagation_stopped: meta.propagation_stopped(),
        };
        self.queue_listener_actions(
            meta.take_viewport_listener_actions(),
            crate::ui::FocusReason::Keyboard,
        );
        let requested = self.has_focus_request();
        self.sync_focus_dispatch();
        if let Some(activation) = activation {
            self.finish_activation(activation, &mut outcome, requested);
        }
        if tab && outcome.allows_default() {
            // A listener can direct focus or own the keyboard exclusively.
            // Never advance a second time after its explicit decision.
            outcome.handled = requested
                || self.keyboard_capture_node_id().is_some()
                || if backwards {
                    self.focus_previous()
                } else {
                    self.focus_next()
                }
                || self.active_modal_node_id().is_some();
        }
        if pressed && !tab && !requested {
            self.dispatch_shortcut(Some(target), data.clone(), &mut outcome);
            if outcome.allows_default() && self.context_menu_key(&data) {
                outcome.handled = true;
            }
        }
        if dispatched {
            self.request_redraw();
        }
        outcome
    }
}
