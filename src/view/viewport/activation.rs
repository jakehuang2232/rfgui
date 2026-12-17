//! Keyboard clicks are default actions of the focused node, after key bubbling.
use super::*;
use crate::platform::Key;
use crate::ui::{DispatchOutcome, FocusReason, KeyboardActivation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct KeyboardPress {
    pub target: NodeId,
    pub policy: KeyboardActivation,
    key: Key,
}

pub(super) struct Activation {
    press: KeyboardPress,
    down: bool,
    repeat: bool,
    modifiers: Modifiers,
    timestamp: Instant,
}

impl Viewport {
    pub(super) fn activation_policy(&self, target: NodeId) -> Option<KeyboardActivation> {
        let arena = &self.scene.node_arena;
        let policy = arena.get(target)?.interaction.keyboard_activation?;
        (self.has_host_focus()
            && self.focused_node_id() == Some(target)
            && self.keyboard_capture_node_id().is_none()
            && self.input_state.pressed_pointer_buttons.is_empty()
            && !self.is_ime_composing()
            && arena.interaction_state(target).focusable)
            .then_some(policy)
    }

    pub(super) fn prepare_activation(
        &mut self,
        target: NodeId,
        data: &KeyEventData,
        down: bool,
    ) -> Option<Activation> {
        if data.is_composing
            || data
                .modifiers
                .intersects(Modifiers::CTRL | Modifiers::META | Modifiers::ALT)
            || (down && data.key == Key::Escape)
        {
            self.input_state.keyboard_press = None;
            return None;
        }
        if !matches!(data.key, Key::Enter | Key::NumberPadEnter | Key::Space) {
            return None;
        }
        let policy = self.activation_policy(target)?;
        if policy == KeyboardActivation::Space && data.key != Key::Space {
            return None;
        }
        Some(Activation {
            press: KeyboardPress {
                target,
                policy,
                key: data.key,
            },
            down,
            repeat: data.repeat,
            modifiers: data.modifiers,
            timestamp: data.timestamp,
        })
    }

    pub(super) fn finish_activation(
        &mut self,
        activation: Activation,
        outcome: &mut DispatchOutcome,
        requested_focus: bool,
    ) {
        let Activation {
            press,
            down,
            repeat,
            modifiers,
            timestamp,
        } = activation;
        let KeyboardPress {
            target,
            policy,
            key,
        } = press;
        let held = self.input_state.keyboard_press == Some(press);
        if held && !down {
            self.input_state.keyboard_press = None;
        }
        if !outcome.allows_default() || !outcome.dispatched {
            return;
        }
        // Suppress host-derived text even when a listener moved focus to an
        // editor, or a repeat arrived after the original press was canceled.
        outcome.handled = true;
        if requested_focus || self.activation_policy(target) != Some(policy) {
            return;
        }
        let repeating = policy == KeyboardActivation::RepeatButton;
        let on_release = key == Key::Space && !repeating;
        let fire = match (down, repeat) {
            (false, _) => held && on_release,
            (true, true) => held && repeating,
            (true, false) if self.input_state.keyboard_press.is_none() => {
                self.input_state.keyboard_press = Some(press);
                !on_release
            }
            _ => false,
        };
        if fire {
            self.dispatch_activation_click(
                target,
                EventMeta::keyboard_click(target, key),
                FocusReason::Keyboard,
                modifiers,
                timestamp,
            );
        }
    }

    pub(super) fn dispatch_activation_click(
        &mut self,
        target: NodeId,
        meta: EventMeta<'static>,
        reason: FocusReason,
        modifiers: Modifiers,
        timestamp: Instant,
    ) -> bool {
        let arena = &self.scene.node_arena;
        let Some(snapshot) = arena
            .get(target)
            .map(|node| node.element.box_model_snapshot())
        else {
            return false;
        };
        let bounds = dispatch::event_bounds(arena, target, &snapshot);
        let center = (
            bounds.x + bounds.width * 0.5,
            bounds.y + bounds.height * 0.5,
        );
        let mut pointer = dispatch::pointer_data_for_sample(
            Default::default(),
            center,
            modifiers,
            UiPointerButtons::default(),
        );
        pointer.timestamp = timestamp;
        let event = ClickEvent {
            meta,
            pointer,
            click_count: 0,
        };
        self.dispatch_target_click(target, event, reason)
    }
}

#[cfg(test)]
mod tests;
