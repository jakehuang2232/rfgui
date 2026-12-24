//! Binding of host `node_ref` props to arena nodes.
//!
//! The engine owns this prop for every host tag: it is taken out of the prop
//! list before a host builds or updates, so hosts never see it.

use super::{NodeArena, NodeKey};
use crate::ui::{FromPropValue, NodeRef, PropValue};

/// The prop name every host tag uses for its [`NodeRef`].
pub(crate) const NODE_REF_PROP: &str = "node_ref";

/// Decode a `node_ref` prop value.
pub(crate) fn node_ref_from_prop(value: &PropValue) -> Result<NodeRef, String> {
    NodeRef::from_prop_value(value.clone()).map_err(|err| format!("prop `{NODE_REF_PROP}`: {err}"))
}

impl NodeArena {
    /// The node `node_ref` names, if that node is still in this arena.
    pub(crate) fn resolve_node_ref(&self, node_ref: &NodeRef) -> Option<NodeKey> {
        let key = node_ref.key_in(&self.mutation_identity)?;
        (self.node_ref(key) == Some(node_ref)).then_some(key)
    }

    pub(crate) fn find_node(&self, target: &crate::ui::CommandTarget) -> Option<NodeKey> {
        match target {
            crate::ui::CommandTarget::Ref(node_ref) => self.resolve_node_ref(node_ref),
            crate::ui::CommandTarget::Id(id) => self.contains_key(*id).then_some(*id),
        }
    }

    pub(crate) fn node_ref(&self, key: NodeKey) -> Option<&NodeRef> {
        self.slots.get(key)?.node_ref.as_ref()
    }

    /// Make `node_ref` the ref carried by `key`, replacing any earlier one.
    ///
    /// A replaced ref is cleared only while it still names `key`; it may
    /// already name the element it moved to.
    pub(crate) fn bind_node_ref(&mut self, key: NodeKey, node_ref: Option<NodeRef>) {
        let Some(node) = self.slots.get_mut(key) else {
            return;
        };
        let previous = std::mem::replace(&mut node.node_ref, node_ref.clone());
        if let Some(previous) = previous
            && Some(&previous) != node_ref.as_ref()
            && previous.key_in(&self.mutation_identity) == Some(key)
        {
            previous.set_key_in(&self.mutation_identity, None);
        }
        if let Some(node_ref) = node_ref {
            if let Some(bound) = node_ref.key_in(&self.mutation_identity)
                && bound != key
            {
                self.pending_node_ref_moves.push((node_ref.clone(), bound));
            }
            node_ref.set_key_in(&self.mutation_identity, Some(key));
        }
    }

    /// Consume arena-owned props before forwarding a diff to the host.
    pub(crate) fn apply_engine_props(
        &mut self,
        key: NodeKey,
        changed: &mut Vec<(&'static str, PropValue)>,
        removed: &mut Vec<&'static str>,
    ) -> Result<(), String> {
        self.apply_interaction_update(key, changed, removed)?;
        if let Some(index) = changed.iter().position(|(name, _)| *name == NODE_REF_PROP) {
            let (_, value) = changed.remove(index);
            let node_ref = node_ref_from_prop(&value)?;
            self.bind_node_ref(key, Some(node_ref));
        }
        if let Some(index) = removed.iter().position(|name| *name == NODE_REF_PROP) {
            removed.remove(index);
            self.bind_node_ref(key, None);
        }
        Ok(())
    }

    /// Warn about refs carried by more than one live node.
    ///
    /// Runs after a whole commit batch: while a ref moves between elements the
    /// new binding may be applied before the old one is dropped. A move is a
    /// conflict only if the node it left is still live, is not the node the
    /// ref names now, and still carries the ref. Each ref warns once.
    pub(crate) fn report_node_ref_conflicts(&mut self) {
        if self.pending_node_ref_moves.is_empty() {
            return;
        }
        for (node_ref, left) in std::mem::take(&mut self.pending_node_ref_moves) {
            let still_carried = self
                .slots
                .get(left)
                .is_some_and(|node| node.node_ref.as_ref() == Some(&node_ref));
            if !still_carried
                || node_ref.key_in(&self.mutation_identity) == Some(left)
                || !node_ref.take_conflict_report()
            {
                continue;
            }
            #[cfg(test)]
            {
                self.node_ref_conflict_reports += 1;
            }
            #[cfg(debug_assertions)]
            eprintln!(
                "[node_ref] one NodeRef is bound to several elements; the last committed one wins"
            );
        }
    }

    #[cfg(test)]
    pub(crate) fn node_ref_conflict_reports(&self) -> usize {
        self.node_ref_conflict_reports
    }
}
