//! Maps keyed by an arena node, or by something a node owns at most one of.
//!
//! Frame code looks nodes up in tree order, which is close to slot order. A
//! hash scatters those lookups over the whole table; here neighbors stay
//! neighbors.

use std::hash::Hash;

use rustc_hash::FxHashMap;

use crate::view::compositor::property_tree::{
    ClipNodeId, EffectNodeId, LayoutPositionNodeId, ScrollNodeId, SnapNodeId, TransformNodeId,
    VisualOffsetNodeId,
};
use crate::view::node_arena::NodeKey;

/// A key with a small number that no other live key of its kind has. A node
/// that was removed may share its number with one added since.
pub(crate) trait NodeMapKey: Copy + Eq + Hash {
    fn slot(self) -> usize;
}

impl NodeMapKey for NodeKey {
    #[inline]
    fn slot(self) -> usize {
        // The low half is the arena slot, the high half its version.
        slotmap::Key::data(&self).as_ffi() as u32 as usize
    }
}

macro_rules! node_map_key {
    ($($id:ty),*) => {$(
        impl NodeMapKey for $id {
            #[inline]
            fn slot(self) -> usize {
                self.0.slot()
            }
        }
    )*};
}

node_map_key!(
    TransformNodeId,
    EffectNodeId,
    ScrollNodeId,
    LayoutPositionNodeId,
    VisualOffsetNodeId,
    SnapNodeId
);

impl NodeMapKey for ClipNodeId {
    #[inline]
    fn slot(self) -> usize {
        self.owner.slot() * 2 + self.role as usize
    }
}

const VACANT: u32 = u32::MAX;

/// A map from nodes to values.
#[derive(Clone, Debug)]
pub(crate) struct NodeMap<K, V> {
    /// Where the entry of a slot is, up to the highest slot ever used.
    index: Vec<u32>,
    entries: Vec<(K, V)>,
    /// Entries whose slot went to another key. They stay until removed, which
    /// is when the ones who made them learn that their node is gone.
    displaced: FxHashMap<K, V>,
}

impl<K, V> Default for NodeMap<K, V> {
    fn default() -> Self {
        Self {
            index: Vec::new(),
            entries: Vec::new(),
            displaced: FxHashMap::default(),
        }
    }
}

impl<K: NodeMapKey, V> NodeMap<K, V> {
    #[inline]
    fn position(&self, key: &K) -> Option<usize> {
        let position = *self.index.get(key.slot())? as usize;
        // A vacant position is past every entry.
        (self.entries.get(position)?.0 == *key).then_some(position)
    }

    // Out of line, so that finding an entry stays small.
    #[inline(never)]
    fn get_displaced(&self, key: &K) -> Option<&V> {
        self.displaced.get(key)
    }

    #[inline]
    pub(crate) fn get(&self, key: &K) -> Option<&V> {
        match self.position(key) {
            Some(at) => Some(&self.entries[at].1),
            None => self.get_displaced(key),
        }
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        match self.position(key) {
            Some(at) => Some(&mut self.entries[at].1),
            None => self.displaced.get_mut(key),
        }
    }

    #[inline]
    pub(crate) fn contains_key(&self, key: &K) -> bool {
        self.position(key).is_some() || self.get_displaced(key).is_some()
    }

    pub(crate) fn insert(&mut self, key: K, value: V) -> Option<V> {
        match self.get_mut(&key) {
            Some(old) => Some(std::mem::replace(old, value)),
            None => {
                self.insert_new(key, value);
                None
            }
        }
    }

    pub(crate) fn get_or_insert_with(&mut self, key: K, value: impl FnOnce() -> V) -> &mut V {
        if let Some(at) = self.position(&key) {
            return &mut self.entries[at].1;
        }
        if self.get_displaced(&key).is_none() {
            self.insert_new(key, value());
        }
        self.get_mut(&key).expect("the key was just inserted")
    }

    /// There is no entry for `key`.
    fn insert_new(&mut self, key: K, value: V) {
        let slot = key.slot();
        if slot >= self.index.len() {
            self.index.resize(slot + 1, VACANT);
        }
        match self.entries.get_mut(self.index[slot] as usize) {
            Some(entry) => {
                let (old_key, old) = std::mem::replace(entry, (key, value));
                self.displaced.insert(old_key, old);
            }
            None => {
                self.index[slot] = self.entries.len() as u32;
                self.entries.push((key, value));
            }
        }
    }

    pub(crate) fn remove(&mut self, key: &K) -> Option<V> {
        let Some(at) = self.position(key) else {
            return self.displaced.remove(key);
        };
        self.index[key.slot()] = VACANT;
        let (_, value) = self.entries.swap_remove(at);
        if let Some((moved, _)) = self.entries.get(at) {
            self.index[moved.slot()] = at as u32;
        }
        Some(value)
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) {
        let index = &mut self.index;
        let mut kept = 0;
        self.entries.retain_mut(|(key, value)| {
            let keeps = keep(key, value);
            index[key.slot()] = if keeps { kept } else { VACANT };
            kept += u32::from(keeps);
            keeps
        });
        self.displaced.retain(keep);
    }

    pub(crate) fn reserve(&mut self, count: usize) {
        self.entries.reserve(count);
    }
}

impl<K, V> NodeMap<K, V> {
    pub(crate) fn len(&self) -> usize {
        self.entries.len() + self.displaced.len()
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn clear(&mut self) {
        self.index.clear();
        self.entries.clear();
        self.displaced.clear();
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let entries = self.entries.iter().map(|(key, value)| (key, value));
        entries.chain(&self.displaced)
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    #[cfg(test)]
    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    #[cfg(test)]
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        let entries = self.entries.iter_mut().map(|(key, value)| (&*key, value));
        entries.chain(&mut self.displaced)
    }
}

#[cfg(test)]
impl<K, V> IntoIterator for NodeMap<K, V> {
    type Item = (K, V);
    type IntoIter =
        std::iter::Chain<std::vec::IntoIter<(K, V)>, std::collections::hash_map::IntoIter<K, V>>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter().chain(self.displaced)
    }
}

impl<K: NodeMapKey, V: PartialEq> PartialEq for NodeMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|(key, value)| other.get(key) == Some(value))
    }
}

impl<K: NodeMapKey, V> std::ops::Index<&K> for NodeMap<K, V> {
    type Output = V;

    fn index(&self, key: &K) -> &V {
        self.get(key).expect("the node has an entry")
    }
}

#[cfg(test)]
mod tests;
