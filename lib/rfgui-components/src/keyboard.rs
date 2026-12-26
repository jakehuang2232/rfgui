use rfgui::platform::Key;
use rfgui::ui::{EventTarget, KeyDownEvent, NodeId};
use std::cell::Cell;
use std::rc::Rc;

/// Only a focused control owns unmodified navigation keys.
pub(crate) fn control_key(event: &KeyDownEvent) -> Option<Key> {
    if event.meta.target_id() != event.meta.current_target_id() {
        return None;
    }
    focused_key(event)
}

pub(crate) fn focused_key(event: &KeyDownEvent) -> Option<Key> {
    (!event.key.is_composing
        && event.key.modifiers.keys_only().is_empty()
        && !event.meta.default_prevented()
        && !event.meta.handled()
        && event.meta.target().state().focused)
        .then_some(event.key.key)
}

/// Tells an item that the arrow keys of its group moved the focus to it, so
/// that it becomes the chosen one. Focus that arrives another way, such as
/// with Tab, chooses nothing.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct ArrowChoice(Rc<Cell<bool>>);

impl ArrowChoice {
    /// Move the focus between the items of a group that chooses with it.
    pub(crate) fn move_group(&self, event: &mut KeyDownEvent, vertical: bool) {
        self.0.set(move_group(event, vertical, true));
    }

    /// Call when an item gets the focus.
    pub(crate) fn take(&self) -> bool {
        self.0.take()
    }
}

/// Shared linear navigation. Content controls and nested groups are not members.
/// Returns whether another item gets the focus.
pub(crate) fn move_group(event: &mut KeyDownEvent, vertical: bool, wrap: bool) -> bool {
    let Some(key) = focused_key(event) else {
        return false;
    };
    let forward = match key {
        Key::ArrowDown if vertical => true,
        Key::ArrowUp if vertical => false,
        Key::ArrowRight if !vertical => true,
        Key::ArrowLeft if !vertical => false,
        Key::Home => true,
        Key::End => false,
        _ => return false,
    };
    let group = event.meta.current_target();
    let target = event.meta.target_id();
    let items = group.roving_items().flatten();
    let edge = matches!(key, Key::Home | Key::End);
    let dest = if forward {
        destination(items, target, edge, wrap)
    } else {
        destination(items.rev(), target, edge, wrap)
    };
    let Some(dest) = dest else { return false };
    if target != dest {
        event.meta.node(dest).inspect(EventTarget::focus);
    }
    event.meta.mark_handled();
    event.meta.stop_propagation();
    target != dest
}

fn destination(
    mut items: impl Iterator<Item = NodeId>,
    target: NodeId,
    edge: bool,
    wrap: bool,
) -> Option<NodeId> {
    let first = items.next()?;
    if first != target && !items.any(|item| item == target) {
        return None;
    }
    if edge {
        return Some(first);
    }
    Some(items.next().unwrap_or(if wrap { first } else { target }))
}
