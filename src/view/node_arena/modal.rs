//! Input boundaries never change the physical layout, paint or ownership tree.
use super::{NodeArena, NodeKey};

impl NodeArena {
    pub(crate) fn active_modal(&self) -> Option<NodeKey> {
        self.active_modal
    }

    pub(crate) fn set_active_modal(&mut self, key: Option<NodeKey>) {
        if self.active_modal != key {
            self.active_modal = key;
            self.focus_paint.observed = None;
        }
    }

    pub(crate) fn set_context_menu(&mut self, key: Option<NodeKey>) {
        self.context_menu = key;
    }

    pub(crate) fn set_untouchable(&mut self, key: Option<NodeKey>) {
        self.untouchable = key;
    }

    pub(crate) fn is_untouchable(&self, root: NodeKey) -> bool {
        self.untouchable == Some(root)
    }

    /// Only mounted modal hosts participate. Don't consult the old modal's
    /// input restriction here: a new sibling must be able to cover it.
    /// Disabling all controls (including the dialog itself) during an
    /// async operation must not unlock the page behind them.
    pub(crate) fn live_modals(&mut self) -> impl Iterator<Item = NodeKey> + '_ {
        self.modal_candidates
            .retain(|key| self.slots.contains_key(*key));
        self.modal_candidates
            .iter()
            .copied()
            .filter(|&key| self.compute_interaction(key, false).visible)
    }

    pub(crate) fn in_active_scope(&self, key: NodeKey) -> bool {
        let Some(modal) = self.active_modal else {
            return true;
        };
        let mut current = Some(key);
        while let Some(id) = current {
            if id == modal || Some(id) == self.context_menu {
                return true;
            }
            current = self.input_parent(id);
        }
        false
    }

    /// An owned popup bubbles to its modal. A dialog never bubbles into
    /// the background, including when focus moves out during teardown.
    pub(crate) fn input_parent(&self, key: NodeKey) -> Option<NodeKey> {
        let node = self.slots.get(key)?;
        if node.interaction.modal {
            return None;
        }
        if let Some(owner) = &node.interaction.scope_owner {
            let modal = self.active_modal?;
            return (self.resolve_node_ref(owner) == Some(modal)).then_some(modal);
        }
        node.parent
    }

    /// Scrolling remains physical. Never scroll the page behind a dialog,
    /// or jump from a detached popup into its logical owner's scroll tree.
    pub(crate) fn scroll_parent(&self, key: NodeKey) -> Option<NodeKey> {
        let node = self.slots.get(key)?;
        (!node.interaction.modal && node.interaction.scope_owner.is_none())
            .then_some(node.parent)
            .flatten()
    }
}
