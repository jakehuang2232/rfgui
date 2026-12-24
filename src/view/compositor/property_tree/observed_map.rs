//! Exact mutation history for stored property values, including direct edits.
//! This certifies absence of writes, not validity of a value or GPU residency.
use super::*;
use crate::view::node_map::NodeMapKey;
use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

const HISTORY_LIMIT: usize = 4096;

#[derive(Debug)]
pub(crate) struct ObservedMap<K, V> {
    values: NodeMap<K, V>,
    identity: Arc<()>,
    clock: u64,
    floor: u64,
    writes: VecDeque<(u64, K)>,
}
impl<K, V> Default for ObservedMap<K, V> {
    fn default() -> Self {
        Self {
            values: NodeMap::default(),
            identity: Arc::new(()),
            clock: 0,
            floor: 0,
            writes: VecDeque::new(),
        }
    }
}
#[derive(Clone)]
pub(crate) struct Stamp {
    identity: Arc<()>,
    clock: u64,
}
impl PartialEq for Stamp {
    fn eq(&self, other: &Self) -> bool {
        self.clock == other.clock && Arc::ptr_eq(&self.identity, &other.identity)
    }
}
pub(super) struct WriteQuery {
    before: PropertyStoreStamp,
    after: PropertyStoreStamp,
    owners: Arc<FxHashSet<NodeKey>>,
}
impl<K: NodeMapKey, V> ObservedMap<K, V> {
    pub(crate) fn stamp(&self) -> Stamp {
        Stamp {
            identity: self.identity.clone(),
            clock: self.clock,
        }
    }
    /// Whether `stamp` is this map's current one, without taking a new one.
    fn is_at(&self, stamp: &Stamp) -> bool {
        self.clock == stamp.clock && Arc::ptr_eq(&self.identity, &stamp.identity)
    }
    /// At most how many keys were written since `old`.
    pub(crate) fn writes_since(&self, old: &Stamp) -> usize {
        let writes = self.clock.saturating_sub(old.clock);
        self.writes.len().min(writes as usize)
    }
    pub(crate) fn write(&mut self, key: K) {
        self.clock = self.clock.saturating_add(1);
        self.writes.push_back((self.clock, key));
        if self.writes.len() > HISTORY_LIMIT {
            self.floor = self.writes.pop_front().unwrap().0;
        }
    }
    pub(crate) fn changed_since(&self, old: &Stamp, mut visit: impl FnMut(K)) -> Option<()> {
        if !Arc::ptr_eq(&self.identity, &old.identity)
            || self.clock == u64::MAX
            || old.clock > self.clock
            || old.clock < self.floor
        {
            return None;
        }
        for &(clock, key) in self.writes.iter().rev() {
            if clock <= old.clock {
                break;
            }
            visit(key);
        }
        Some(())
    }
    pub(crate) fn get_or_insert_with(&mut self, key: K, value: impl FnOnce() -> V) -> &mut V {
        self.write(key);
        self.values.get_or_insert_with(key, value)
    }
    pub(crate) fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.write(key);
        self.values.insert(key, value)
    }
    pub(crate) fn remove(&mut self, key: &K) -> Option<V> {
        let value = self.values.remove(key)?;
        self.write(*key);
        Some(value)
    }
    #[cfg(test)]
    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        if !self.values.contains_key(key) {
            return None;
        }
        self.write(*key);
        self.values.get_mut(key)
    }
    // Read-only predicates cannot conceal a write to a retained value.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) {
        let removed = self
            .values
            .iter()
            .filter_map(|(k, v)| (!keep(k, v)).then_some(*k))
            .collect::<Vec<_>>();
        for key in removed {
            self.remove(&key);
        }
    }
}
impl<K, V> Deref for ObservedMap<K, V> {
    type Target = NodeMap<K, V>;
    fn deref(&self) -> &Self::Target {
        &self.values
    }
}
impl<K: NodeMapKey, V: PartialEq> PartialEq for ObservedMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}
impl<K, V> DerefMut for ObservedMap<K, V> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // Unclassified mutable access (entry, iter_mut, replacement, etc.)
        // invalidates every older proof before the mutable reference escapes.
        self.clock = self.clock.saturating_add(1);
        self.floor = self.clock;
        self.writes.clear();
        &mut self.values
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct PropertyStoreStamp([Stamp; 8]);
/// The generations a paint observation reads. It has no use for those of
/// effects: only drawing reads an opacity.
#[derive(Clone)]
pub(crate) struct GenerationStoreStamp([Stamp; 2]);
impl PropertyTrees {
    pub(crate) fn generation_store_stamp(&self) -> GenerationStoreStamp {
        GenerationStoreStamp([
            self.transform_generations.stamp(),
            self.scroll_generations.stamp(),
        ])
    }
    pub(crate) fn generation_writes_since(
        &self,
        old: &GenerationStoreStamp,
    ) -> Option<FxHashSet<NodeKey>> {
        let mut owners = FxHashSet::default();
        self.transform_generations.changed_since(&old.0[0], |id| {
            owners.insert(id.0);
        })?;
        self.scroll_generations.changed_since(&old.0[1], |id| {
            owners.insert(id.0);
        })?;
        Some(owners)
    }

    pub(crate) fn property_store_stamp(&self) -> PropertyStoreStamp {
        PropertyStoreStamp([
            self.transforms.stamp(),
            self.layout_positions.stamp(),
            self.visual_offsets.stamp(),
            self.clips.stamp(),
            self.effects.stamp(),
            self.scrolls.stamp(),
            self.states.stamp(),
            self.snaps.stamp(),
        ])
    }
    /// Whether no property has been written since `stamp` was taken.
    pub(crate) fn property_store_is(&self, stamp: &PropertyStoreStamp) -> bool {
        self.transforms.is_at(&stamp.0[0])
            && self.layout_positions.is_at(&stamp.0[1])
            && self.visual_offsets.is_at(&stamp.0[2])
            && self.clips.is_at(&stamp.0[3])
            && self.effects.is_at(&stamp.0[4])
            && self.scrolls.is_at(&stamp.0[5])
            && self.states.is_at(&stamp.0[6])
            && self.snaps.is_at(&stamp.0[7])
    }
    /// All writes since the supplied stamp, including removals and changes to
    /// raw snapshots without generation bumps. None requires a complete read.
    pub(crate) fn property_writes_since(
        &self,
        old: &PropertyStoreStamp,
    ) -> Option<Arc<FxHashSet<NodeKey>>> {
        if let Some(query) = self.recent_write_query.borrow().as_ref()
            && query.before == *old
            && self.property_store_is(&query.after)
        {
            return Some(query.owners.clone());
        }
        let after = self.property_store_stamp();
        // A node that comes or goes writes all of these.
        let expected = [
            self.layout_positions.writes_since(&old.0[1]),
            self.states.writes_since(&old.0[6]),
            self.snaps.writes_since(&old.0[7]),
        ];
        let expected = expected.into_iter().max().unwrap_or(0);
        let mut owners = FxHashSet::with_capacity_and_hasher(expected, Default::default());
        self.transforms.changed_since(&old.0[0], |id| {
            owners.insert(id.0);
        })?;
        self.layout_positions.changed_since(&old.0[1], |id| {
            owners.insert(id.0);
        })?;
        self.visual_offsets.changed_since(&old.0[2], |id| {
            owners.insert(id.0);
        })?;
        self.clips.changed_since(&old.0[3], |id| {
            owners.insert(id.owner);
        })?;
        self.effects.changed_since(&old.0[4], |id| {
            owners.insert(id.0);
        })?;
        self.scrolls.changed_since(&old.0[5], |id| {
            owners.insert(id.0);
        })?;
        self.states.changed_since(&old.0[6], |owner| {
            owners.insert(owner);
        })?;
        self.snaps.changed_since(&old.0[7], |id| {
            owners.insert(id.0);
        })?;
        let owners = Arc::new(owners);
        *self.recent_write_query.borrow_mut() = Some(WriteQuery {
            before: old.clone(),
            after,
            owners: owners.clone(),
        });
        Some(owners)
    }
}

#[cfg(test)]
mod tests;
