//! Shortcut lookup follows the same logical ancestry as keyboard bubbling.
//! Maps live on committed nodes or on the app. Nothing survives an unmount.
use super::*;
use crate::platform::Key;
use crate::ui::{EventPhase, FocusReason, KeyDownHandlerProp, UndoDirection, UndoHistory};

struct Binding {
    owner: Option<NodeId>,
    repeat: bool,
    command: Command,
}

enum Command {
    Handler(KeyDownHandlerProp),
    Undo(UndoHistory, UndoDirection),
}

/// What a chord does to an undo history. Undo is found by its letter, which
/// moves between keyboard layouts: a German Z is where an American Y is.
/// `characters` is empty when only the physical key is known.
fn undo_direction(
    key: Key,
    modifiers: Modifiers,
    characters: Option<&str>,
) -> Option<UndoDirection> {
    let letter = characters
        .filter(|text| text.len() == 1 && text.is_ascii())
        .and_then(|text| text.chars().next())
        .filter(char::is_ascii_alphabetic)
        .map(|letter| letter.to_ascii_lowercase());
    let is = |physical, wanted| letter.map_or(key == physical, |letter| letter == wanted);
    if is(Key::KeyZ, 'z') {
        if modifiers.primary_only() {
            return Some(UndoDirection::Undo);
        }
        let shifted = modifiers.shift() && (modifiers & !Modifiers::SHIFT).primary_only();
        return shifted.then_some(UndoDirection::Redo);
    }
    let apple = cfg!(any(target_os = "macos", target_os = "ios"));
    (is(Key::KeyY, 'y') && !apple && modifiers.exactly(Modifiers::CTRL))
        .then_some(UndoDirection::Redo)
}

fn reserved_for_editor(key: Key, mods: Modifiers, read_only: bool) -> bool {
    use Key::*;
    if mods.primary_only() && matches!(key, KeyC | KeyX | KeyV) {
        return true;
    }
    if read_only || mods.meta() || (mods.ctrl() && !mods.alt()) {
        return false;
    }
    matches!(
        key,
        KeyA | KeyB
            | KeyC
            | KeyD
            | KeyE
            | KeyF
            | KeyG
            | KeyH
            | KeyI
            | KeyJ
            | KeyK
            | KeyL
            | KeyM
            | KeyN
            | KeyO
            | KeyP
            | KeyQ
            | KeyR
            | KeyS
            | KeyT
            | KeyU
            | KeyV
            | KeyW
            | KeyX
            | KeyY
            | KeyZ
            | Digit0
            | Digit1
            | Digit2
            | Digit3
            | Digit4
            | Digit5
            | Digit6
            | Digit7
            | Digit8
            | Digit9
            | NumberPad0
            | NumberPad1
            | NumberPad2
            | NumberPad3
            | NumberPad4
            | NumberPad5
            | NumberPad6
            | NumberPad7
            | NumberPad8
            | NumberPad9
            | NumberPadAdd
            | NumberPadSubtract
            | NumberPadMultiply
            | NumberPadDivide
            | NumberPadDecimal
            | NumberPadEqual
            | Space
            | Backquote
            | Minus
            | Equal
            | BracketLeft
            | BracketRight
            | Backslash
            | Semicolon
            | Quote
            | Comma
            | Period
            | Slash
            | IntlYen
            | IntlRo
            | IntlBackslash
    )
}

impl Viewport {
    fn resolve_shortcut(
        &self,
        target: Option<NodeId>,
        key: Key,
        modifiers: Modifiers,
        characters: Option<&str>,
    ) -> Option<Binding> {
        let arena = &self.scene.node_arena;
        if !self.has_host_focus()
            || self.is_ime_composing()
            || matches!(key, Key::Unidentified(_))
            || (key == Key::Tab
                && !modifiers.intersects(Modifiers::CTRL | Modifiers::META | Modifiers::ALT))
        {
            return None;
        }
        if let Some(id) = target.filter(|&id| arena.text_input_host(id)) {
            let node = arena.get(id)?;
            let read_only = matches!(
                node.element.semantic_text(),
                Some(crate::ui::SemanticText::Editor {
                    read_only: true,
                    ..
                })
            );
            if reserved_for_editor(key, modifiers, read_only) {
                return None;
            }
        }
        let capture = self
            .keyboard_capture_node_id()
            .filter(|&id| arena.interactive(id));
        // A manager with nothing to do leaves the chord to what is around it.
        let undo = undo_direction(key, modifiers, characters)
            .and_then(|direction| Some((direction, self.undo_history_for(target?)?)))
            .filter(|(direction, (_, history))| history.can(*direction));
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
                    command: Command::Handler(handler),
                });
            }
            if let Some((direction, (_, history))) = undo.as_ref().filter(|(_, (o, _))| *o == id) {
                return Some(Binding {
                    owner: Some(id),
                    repeat: true,
                    command: Command::Undo(history.clone(), *direction),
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
            command: Command::Handler(handler),
        })
    }

    /// Host preflight for synchronous browser key delivery. A listener or a
    /// native control may still claim the key before the binding is applied.
    pub fn has_shortcut(&self, key: Key, modifiers: Modifiers) -> bool {
        self.resolve_shortcut(self.keyboard_dispatch_target(), key, modifiers, None)
            .is_some()
    }

    pub(super) fn accepts_command_repeat(&self, data: &KeyEventData) -> bool {
        let Some((target, mods)) = self.input_state.shortcut_keys.get(&data.key) else {
            return true;
        };
        self.keyboard_dispatch_target() == *target
            && data.modifiers.exactly(*mods)
            && self
                .resolve_shortcut(
                    *target,
                    data.key,
                    data.modifiers,
                    data.characters.as_deref(),
                )
                .is_some_and(|binding| binding.repeat)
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
        let characters = data.characters.as_deref();
        let Some(binding) = self.resolve_shortcut(target, data.key, data.modifiers, characters)
        else {
            return;
        };
        outcome.handled = true;
        if !data.repeat {
            self.input_state
                .shortcut_keys
                .insert(data.key, (target, data.modifiers));
        }
        if data.repeat && !binding.repeat {
            return;
        }
        let handler = match binding.command {
            Command::Handler(handler) => handler,
            Command::Undo(history, direction) => {
                self.run_undo(&history, direction);
                self.run_node_commands(FocusReason::Shortcut);
                self.sync_focus_dispatch();
                return;
            }
        };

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
            handler.call(&mut event);
        });
        outcome.default_prevented |= meta.default_prevented();
        outcome.propagation_stopped |= meta.propagation_stopped();
        self.queue_listener_actions(meta.take_viewport_listener_actions(), FocusReason::Shortcut);
        self.sync_focus_dispatch();
        self.request_redraw();
    }
}
