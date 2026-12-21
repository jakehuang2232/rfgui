//! Bounded, multi-reader mutation history. Missing history rejects replay;
//! entries never authorize paint validity, topology or resource residency.
use super::*;
use std::collections::VecDeque;
const CAPACITY: usize = 4096;
#[derive(Default)]
pub(super) struct MutationHistory {
    entries: VecDeque<(u64, NodeKey)>,
}
impl MutationHistory {
    pub(super) fn record(&mut self, revision: u64, owner: NodeKey) {
        if self.entries.len() == CAPACITY {
            self.entries.pop_front();
        }
        self.entries.push_back((revision, owner));
    }
    fn since(&self, revision: u64, current: u64) -> Option<Vec<NodeKey>> {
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
            .partition_point(|(clock, _)| *clock <= revision);
        let recorded = self.entries.len() - first;
        let mut seen = FxHashSet::with_capacity_and_hasher(recorded, Default::default());
        let mut owners = Vec::with_capacity(recorded);
        owners.extend(
            self.entries
                .range(first..)
                .rev()
                .filter_map(|(_, key)| seen.insert(*key).then_some(*key)),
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
            .since(revision, self.mutation_clock.get())
    }
    pub(crate) fn move_clock(&self) -> u64 {
        self.move_clock.get()
    }
    /// [`Self::mutated_nodes_since`] for own moves, on the move clock.
    pub(crate) fn moved_nodes_since(&self, revision: u64) -> Option<Vec<NodeKey>> {
        self.move_history
            .borrow()
            .since(revision, self.move_clock.get())
    }
}
#[cfg(test)]
mod tests;
