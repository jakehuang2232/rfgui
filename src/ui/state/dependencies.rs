use super::*;

/// Allocation identity, never a pointer or component identity. Remounting a
/// slot allocates a new id even if its component key is reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct StateTargetId(u64);

thread_local! {
    static NEXT_TARGET: Cell<u64> = const { Cell::new(0) };
}

impl StateTargetId {
    pub(super) fn new() -> Self {
        NEXT_TARGET.with(|next| {
            let id = next
                .get()
                .checked_add(1)
                .expect("state target id exhausted");
            next.set(id);
            Self(id)
        })
    }
}

pub(super) struct ChangedState {
    pub target: StateTargetId,
    pub dirty: UiDirtyState,
    pub owner: Option<ComponentKey>,
    pub readers: Vec<Weak<RuntimeData>>,
}

impl StateStore {
    // Return retired user-owned props/nodes to drop outside the store borrow.
    pub(super) fn remove_memo(&mut self, key: &ComponentKey) -> Option<MemoEntry> {
        self.dirty_memo_components.remove(key);
        let entry = self.memo_cache.remove(key)?;
        for target in &entry.state_dependencies {
            remove_consumer(&mut self.target_consumers, target, key);
        }
        for component in entry.live_keys.iter().chain(std::iter::once(key)) {
            self.remove_component_memo(component, key);
        }
        Some(entry)
    }

    /// `components` and `targets` are the entry's `live_keys` and
    /// `state_dependencies`.
    pub(super) fn replace_memo(
        &mut self,
        key: ComponentKey,
        entry: MemoEntry,
        mut components: FxHashSet<ComponentKey>,
        mut targets: FxHashSet<StateTargetId>,
    ) -> Option<MemoEntry> {
        self.dirty_memo_components.remove(&key);
        let retired = self.memo_cache.remove(&key);
        // A re-render usually reads the same state and owns the same
        // descendants, so only the difference from the retired entry touches
        // the indexes.
        if let Some(retired) = &retired {
            for target in &retired.state_dependencies {
                if !targets.remove(target) {
                    remove_consumer(&mut self.target_consumers, target, &key);
                }
            }
            for component in &retired.live_keys {
                if !components.remove(component) {
                    self.remove_component_memo(component, &key);
                }
            }
        } else {
            // Resolved cached output includes the owners it rendered, even
            // when they didn't read their own state; it must be re-entered
            // for them.
            components.insert(key.clone());
        }
        for target in targets {
            let consumers = self.target_consumers.entry(target).or_default();
            consumers.insert(key.clone());
        }
        for component in components {
            let memos = self.component_memos.entry(component).or_default();
            if !memos.contains(&key) {
                memos.reserve_exact(1);
                memos.push(key.clone());
            }
        }
        self.memo_cache.insert(key, entry);
        retired
    }

    fn remove_component_memo(&mut self, component: &ComponentKey, memo: &ComponentKey) {
        if let Some(memos) = self.component_memos.get_mut(component) {
            memos.retain(|other| other != memo);
            if memos.is_empty() {
                self.component_memos.remove(component);
            }
        }
    }

    pub(super) fn collect_owner_memos(
        &self,
        owner: &ComponentKey,
        affected: &mut FxHashSet<ComponentKey>,
    ) {
        if let Some(memos) = self.component_memos.get(owner) {
            affected.extend(memos.iter().cloned());
        }
    }

    /// Marks `affected` and every memo whose cached output holds one of them.
    pub(super) fn invalidate_memos(&mut self, mut affected: FxHashSet<ComponentKey>) {
        // A memo indexes only what it rendered directly, itself included, so
        // the memos above one are reached through each one's renderer.
        let mut pending: Vec<ComponentKey> = affected.iter().cloned().collect();
        while let Some(key) = pending.pop() {
            for memo in self.component_memos.get(&key).into_iter().flatten() {
                if affected.insert(memo.clone()) {
                    pending.push(memo.clone());
                }
            }
        }
        let visits = affected.len();
        let mut invalidations = 0;
        for key in affected {
            invalidations += usize::from(self.dirty_memo_components.insert(key));
        }
        crate::ui::work_profile::count(|p| {
            p.memo_invalidation_visits += visits;
            p.memo_invalidations += invalidations;
        });
    }
}

fn remove_consumer(
    index: &mut FxHashMap<StateTargetId, FxHashSet<ComponentKey>>,
    source: &StateTargetId,
    consumer: &ComponentKey,
) {
    if let Some(consumers) = index.get_mut(source) {
        consumers.remove(consumer);
        if consumers.is_empty() {
            index.remove(source);
        }
    }
}

pub(super) fn publish_changes(changes: &[ChangedState]) {
    if changes.is_empty() {
        return;
    }
    let dirty = changes
        .iter()
        .fold(UiDirtyState::NONE, |all, c| all.union(c.dirty));
    STATE_DIRTY.with(|state| state.set(state.get().union(dirty)));
    if dirty.needs_rebuild() {
        STORE.with(|store| {
            let mut store = store.borrow_mut();
            let mut affected = FxHashSet::default();
            let mut owners = FxHashSet::default();
            for change in changes.iter().filter(|c| c.dirty.needs_rebuild()) {
                if let Some(consumers) = store.target_consumers.get(&change.target) {
                    affected.extend(consumers.iter().cloned());
                }
                if let Some(owner) = &change.owner {
                    owners.insert(owner);
                }
            }
            for owner in owners {
                store.collect_owner_memos(owner, &mut affected);
            }
            store.invalidate_memos(affected);
        });
    }
}

#[cfg(test)]
mod tests;
