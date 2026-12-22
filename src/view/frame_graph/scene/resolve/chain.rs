//! Values that nodes derive from their parents'.

use std::hash::Hash;

use rustc_hash::FxHashMap;

use super::error::{ResolveError, Resolved};
use crate::view::frame_graph::scene::groups::GroupId;

/// What each node of one chain came to, or the error above it.
pub(super) struct ChainMemo<K, V>(FxHashMap<K, Resolved<V>>);

impl<K, V> Default for ChainMemo<K, V> {
    fn default() -> Self {
        Self(FxHashMap::default())
    }
}

impl<K: Copy + Eq + Hash + Into<GroupId>, V: Copy> ChainMemo<K, V> {
    /// The value of `leaf`. `load` reads a node and names its parent. `step`
    /// turns the parent's value, or `start` at a root, into the node's own.
    pub(super) fn resolve<N>(
        &mut self,
        leaf: K,
        start: V,
        load: impl Fn(K) -> Resolved<(N, Option<K>)>,
        mut step: impl FnMut(V, K, N) -> Resolved<V>,
    ) -> Resolved<V> {
        let mut path = Vec::new();
        let mut cursor = leaf;
        let mut value = loop {
            if let Some(resolved) = self.0.get(&cursor) {
                break *resolved;
            }
            match load(cursor) {
                Ok((node, parent)) => {
                    // Replaced on the way back down. Met again before that,
                    // it means the chain has no root.
                    let cyclic = ResolveError::Cyclic(cursor.into());
                    self.0.insert(cursor, Err(cyclic));
                    path.push((cursor, node));
                    match parent {
                        Some(parent) => cursor = parent,
                        None => break Ok(start),
                    }
                }
                Err(error) => {
                    self.0.insert(cursor, Err(error));
                    break Err(error);
                }
            }
        };
        for (id, node) in path.into_iter().rev() {
            value = value.and_then(|value| step(value, id, node));
            self.0.insert(id, value);
        }
        value
    }
}
