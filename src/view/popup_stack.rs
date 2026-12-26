//! Interaction-ordered stack for viewport-clip absolute nodes.
//!
//! Acts as the cross-frame source of truth for interaction priority:
//!
//! - **Pointer hit-test priority** — `hit_test_stacked` walks the stack
//!   top-to-bottom so the same popup absorbs clicks first.
//!
//! Deferred render targets are collected from the current frame's arena
//! `NodeKey`s. The stack keeps `stable_id`s only so interaction order
//! survives slotmap reallocation across remount cycles.

use crate::view::node_arena::NodeArena;

/// Bottom-to-top ordering of viewport-clip absolute nodes.
///
/// Last entry = top of stack = hit-tested first.
#[derive(Debug, Default, Clone)]
pub(crate) struct PopupStack {
    ids: Vec<u64>,
}

impl PopupStack {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Append at the top. No-op if already present.
    pub fn register(&mut self, id: u64) {
        if id == 0 {
            return;
        }
        if !self.ids.contains(&id) {
            self.ids.push(id);
        }
    }

    /// Move id to the top. Inserts at the top if missing.
    pub fn promote(&mut self, id: u64) {
        if id == 0 {
            return;
        }
        if let Some(pos) = self.ids.iter().position(|x| *x == id) {
            if pos + 1 == self.ids.len() {
                return;
            }
            self.ids.remove(pos);
        }
        self.ids.push(id);
    }

    /// Drop ids whose stable_id no longer resolves in arena.
    pub fn compact(&mut self, arena: &NodeArena) {
        self.ids.retain(|id| arena.find_by_stable_id(*id).is_some());
    }

    /// Top -> bottom (hit-test priority).
    pub fn iter_top_down(&self) -> impl Iterator<Item = u64> + '_ {
        self.ids.iter().rev().copied()
    }

    #[cfg(test)]
    pub fn as_slice(&self) -> &[u64] {
        &self.ids
    }
}

#[cfg(test)]
mod tests;
