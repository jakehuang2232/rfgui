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
    pub(super) fn reserve(&mut self, count: usize) {
        self.0.reserve(count);
    }

    /// The value of `leaf`. `load` reads a node and names its parent. `step`
    /// turns the parent's value, or `start` at a root, into the node's own.
    pub(super) fn resolve<N>(
        &mut self,
        leaf: K,
        start: V,
        load: impl Fn(K) -> Resolved<(N, Option<K>)>,
        mut step: impl FnMut(V, K, N) -> Resolved<V>,
    ) -> Resolved<V> {
        if let Some(resolved) = self.0.get(&leaf) {
            return *resolved;
        }
        let (node, parent) = match load(leaf) {
            Ok(loaded) => loaded,
            Err(error) => {
                self.0.insert(leaf, Err(error));
                return Err(error);
            }
        };
        let above = match parent {
            Some(parent) => self.0.get(&parent).copied(),
            None => Some(Ok(start)),
        };
        // Most nodes have siblings, one of which came before.
        if let Some(above) = above {
            let value = above.and_then(|above| step(above, leaf, node));
            self.0.insert(leaf, value);
            return value;
        }
        self.climb(leaf, node, parent, start, load, step)
    }

    /// [`Self::resolve`] when the parent is not known either.
    fn climb<N>(
        &mut self,
        leaf: K,
        node: N,
        parent: Option<K>,
        start: V,
        load: impl Fn(K) -> Resolved<(N, Option<K>)>,
        mut step: impl FnMut(V, K, N) -> Resolved<V>,
    ) -> Resolved<V> {
        // Replaced on the way back down. Met again before that, it means the
        // chain has no root.
        let cyclic = |id: K| Err(ResolveError::Cyclic(id.into()));
        self.0.insert(leaf, cyclic(leaf));
        let mut path = vec![(leaf, node)];
        let mut next = parent;
        let mut value = loop {
            let Some(cursor) = next else {
                break Ok(start);
            };
            if let Some(resolved) = self.0.get(&cursor) {
                break *resolved;
            }
            match load(cursor) {
                Ok((node, parent)) => {
                    self.0.insert(cursor, cyclic(cursor));
                    path.push((cursor, node));
                    next = parent;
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
