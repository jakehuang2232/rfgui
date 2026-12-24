//! Bounded, multi-reader mutation history. Missing history rejects replay;
//! entries never authorize paint validity, topology or resource residency.
use super::*;
use std::collections::VecDeque;
const CAPACITY: usize = 4096;
#[derive(Default)]
pub(super) struct MutationHistory {
    /// Revision, owner, and whether the change reaches properties.
    entries: VecDeque<(u64, NodeKey, bool)>,
}
impl MutationHistory {
    pub(super) fn record(&mut self, revision: u64, owner: NodeKey, reaches_properties: bool) {
        if self.entries.len() == CAPACITY {
            self.entries.pop_front();
        }
        self.entries
            .push_back((revision, owner, reaches_properties));
    }
    fn since(&self, revision: u64, current: u64, properties_only: bool) -> Option<Vec<NodeKey>> {
        if current == u64::MAX || revision > current {
            return None;
        }
        if revision == current {
            return Some(Vec::new());
        }
        if self.entries.front()?.0 > revision.checked_add(1)? {
            return None;
        }
        // Clocks only grow, so the entries after `revision` are a suffix.
        let first = self
            .entries
            .partition_point(|(clock, ..)| *clock <= revision);
        let recorded = self.entries.len() - first;
        let mut seen = FxHashSet::with_capacity_and_hasher(recorded, Default::default());
        let mut owners = Vec::with_capacity(recorded);
        owners.extend(
            self.entries
                .range(first..)
                .rev()
                .filter(|(_, _, reaches_properties)| !properties_only || *reaches_properties)
                .filter_map(|(_, key, _)| seen.insert(*key).then_some(*key)),
        );
        Some(owners)
    }
}
impl NodeArena {
    /// Complete distinct owners since a reader's last observation, or None
    /// when the bounded history can no longer cover that interval.
    pub(crate) fn mutated_nodes_since(&self, revision: u64) -> Option<Vec<NodeKey>> {
        self.mutation_history
            .borrow()
            .since(revision, self.mutation_clock.get(), false)
    }
    /// [`Self::mutated_nodes_since`] leaving out nodes that are only drawn
    /// differently.
    pub(crate) fn property_nodes_since(&self, revision: u64) -> Option<Vec<NodeKey>> {
        self.mutation_history
            .borrow()
            .since(revision, self.mutation_clock.get(), true)
    }
    /// For each parent of one of `nodes` or of its ancestors, those of its
    /// children.
    pub(crate) fn by_parent(&self, nodes: &[NodeKey]) -> FxHashMap<NodeKey, Vec<NodeKey>> {
        let mut children = FxHashMap::<NodeKey, Vec<NodeKey>>::default();
        let mut reached = FxHashSet::with_capacity_and_hasher(nodes.len(), Default::default());
        for &node in nodes {
            let mut child = node;
            while reached.insert(child) {
                let Some(parent) = self.parent_of(child) else {
                    break;
                };
                children.entry(parent).or_default().push(child);
                child = parent;
            }
        }
        children
    }
    pub(crate) fn move_clock(&self) -> u64 {
        self.move_clock.get()
    }
    /// [`Self::mutated_nodes_since`] for own moves, on the move clock.
    pub(crate) fn moved_nodes_since(&self, revision: u64) -> Option<Vec<NodeKey>> {
        self.move_history
            .borrow()
            .since(revision, self.move_clock.get(), false)
    }
}
#[cfg(test)]
mod tests;
