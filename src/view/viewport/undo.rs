//! Finds the undo history of a node, and carries out what is asked of one.
//! `crate::ui::undo` keeps the steps.
use super::*;
use crate::ui::{
    DefaultShortcut, UndoCommand, UndoDirection, UndoHistory, UndoKeys, UndoNode, UndoSource,
    WeakUndoHistory,
};
use crate::view::node_arena::NodeArena;
use std::cell::RefCell;
use std::rc::Rc;

#[cfg(test)]
mod tests;

/// The histories of nodes that recorded a change outside of any manager. An
/// event handler gets to see them too.
pub(super) type OwnHistories = Rc<RefCell<FxHashMap<NodeId, UndoHistory>>>;

/// The history that `key` uses, and the node that has it.
pub(super) fn history_for(
    arena: &NodeArena,
    own: &OwnHistories,
    key: NodeId,
) -> Option<(NodeId, UndoHistory)> {
    let given = arena.scope::<UndoHistory>(key);
    given
        .map(|(owner, history)| (owner, history.clone()))
        .or_else(|| Some((key, own.borrow().get(&key)?.clone())))
}

#[derive(Default)]
pub(super) struct UndoState {
    pub(super) keys: UndoKeys,
    pub(super) own: OwnHistories,
    /// The histories that hold commands of nodes.
    recorded: Vec<WeakUndoHistory>,
}

impl UndoState {
    pub(super) fn with_keys(keys: UndoKeys) -> Self {
        Self {
            keys,
            ..Self::default()
        }
    }
}

impl Viewport {
    pub fn undo_keys(&self) -> &UndoKeys {
        &self.undo.keys
    }

    /// Sets the keys that undo and redo here, for every
    /// [`UndoManager`](crate::ui::UndoManager) and every node without one.
    pub fn set_undo_keys(&mut self, keys: UndoKeys) {
        self.undo.keys = keys.clone();
        let shown = self.default_shortcut.clone();
        let shown = DefaultShortcut {
            undo: keys,
            ..shown
        };
        self.runtime.host_state().keys.set(shown);
        self.show_menu_bar();
    }
}

impl ViewportControl<'_> {
    /// See [`Viewport::set_undo_keys`].
    pub fn set_undo_keys(&mut self, keys: UndoKeys) {
        self.viewport.set_undo_keys(keys);
    }

    /// Records a change `node` has made to itself, right after making it and
    /// before telling any change handler. It goes to the nearest
    /// [`UndoManager`](crate::ui::UndoManager) around the node, or to one of the node's own.
    pub fn push_undo(&mut self, node: NodeId, command: impl UndoCommand) {
        let arena = self.arena();
        if !arena.contains_key(node) {
            return;
        }
        let recorded = UndoNode::new(arena, node);
        let given = arena
            .scope::<UndoHistory>(node)
            .map(|(_, history)| history.clone());
        let state = &mut self.viewport.undo;
        let history = given.unwrap_or_else(|| {
            let mut own = state.own.borrow_mut();
            let own = own.entry(node).or_default();
            own.bind();
            own.clone()
        });
        if !state.recorded.iter().any(|known| known.is(&history)) {
            state.recorded.push(history.downgrade());
        }
        history.record(Some(recorded), Box::new(command));
    }
}

impl Viewport {
    /// The history Cmd+Z uses while the keyboard target is `key`, and the
    /// node that has it.
    pub(super) fn undo_history_for(&self, key: NodeId) -> Option<(NodeId, UndoHistory)> {
        history_for(&self.scene.node_arena, &self.undo.own, key)
    }

    pub(super) fn run_undo(&mut self, history: &UndoHistory, direction: UndoDirection) {
        let _batch = self.runtime.begin_batch();
        self.dispatch_scope(|scene, control| history.run(direction, scene.arena(), control));
        self.request_redraw();
    }

    /// Runs what handlers, timers and menus asked for.
    pub(super) fn run_undo_requests(&mut self) {
        for (source, direction) in crate::ui::take_undo_requests() {
            let history = match source {
                UndoSource::History(history) => Some(history),
                UndoSource::Node(target) => (self.scene.node_arena.find_node(&target))
                    .and_then(|key| self.undo_history_for(key))
                    .map(|(_, history)| history),
            };
            if let Some(history) = history {
                self.run_undo(&history, direction);
            }
        }
    }

    /// Lets go of the commands of removed nodes. The cost depends on the
    /// length of the histories, however many nodes a commit removed.
    pub(super) fn sweep_undo(&mut self) {
        if !self.scene.node_arena.take_nodes_removed() {
            return;
        }
        let arena = &self.scene.node_arena;
        (self.undo.own.borrow_mut()).retain(|&node, _| arena.contains_key(node));
        self.undo.recorded.retain(|history| {
            let history = history.upgrade();
            if let Some(history) = &history {
                history.sweep(arena);
            }
            history.is_some()
        });
    }
}
