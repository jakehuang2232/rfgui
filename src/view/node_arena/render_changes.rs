use super::*;
use crate::view::base_component::{DirtyPassMask, Element, Text};

/// Owned by one arena and one render attempt. Layout flag consumption cannot
/// acknowledge this capture. A later mutation preserves pending work even when
/// it repeats the same dirty bit. This journal does not establish GPU validity.
pub(crate) struct RenderChangeCapture {
    identity: Arc<()>,
    /// Which capture of the arena this is. Only the latest can acknowledge:
    /// nodes keep what changed since that one.
    serial: u64,
    owners: Vec<(NodeKey, DirtyFlags)>,
}

/// Reuses the arena's bounded mutation history. Candidates retain failed or
/// unconsumed work and hosts whose dirty getters can change without mutation.
pub(super) struct RenderChangeObservation {
    revision: u64,
    // A dense list keeps sparse captures proportional to owners, not the
    // capacity of a hash table left over from an earlier full observation.
    candidates: Vec<NodeKey>,
}

impl Node {
    pub(super) fn record_render_causes(&self, flags: DirtyFlags) {
        self.pending_render_changes
            .set(self.pending_render_changes.get().union(flags));
        self.render_changes_since_capture
            .set(self.render_changes_since_capture.get().union(flags));
    }
}

impl NodeArena {
    pub(super) fn note_mutation(&self, key: NodeKey) {
        self.note_mutation_reaching(key, true);
    }

    /// A mutation that no reader of properties has to look at
    /// ([`NodeChange::Repaint`]).
    ///
    /// [`NodeChange::Repaint`]: super::NodeChange::Repaint
    pub(super) fn note_repaint(&self, key: NodeKey) {
        self.note_mutation_reaching(key, false);
    }

    fn note_mutation_reaching(&self, key: NodeKey, reaches_properties: bool) {
        if let Some(node) = self.slots.get(key) {
            let revision = self.mutation_clock.get().saturating_add(1);
            self.mutation_clock.set(revision);
            self.mutation_history
                .borrow_mut()
                .record(revision, key, reaches_properties);
            node.mutation_revision.set(revision);
            self.propagate_subtree_mutation(key, revision, reaches_properties);
            // Unclassified mutable access requests input observation, not a
            // raster invalidation. Exact metadata can still establish equality.
            node.record_render_causes(DirtyFlags::PAINT);
        }
    }

    /// A rigid move of `key`'s placed geometry with an ancestor. Relative
    /// observations stay valid, so mutation revisions and render causes are
    /// left alone; consumers of absolute geometry compare translation
    /// revisions as well.
    pub(super) fn note_translation(&self, key: NodeKey) {
        if let Some(node) = self.slots.get(key) {
            let revision = self.translation_clock.get().saturating_add(1);
            self.translation_clock.set(revision);
            node.translation_revision.set(revision);
            let mut cursor = Some(key);
            for _ in 0..self.slots.len() {
                let Some(node) = cursor.and_then(|key| self.slots.get(key)) else {
                    break;
                };
                if node.subtree_translation_revision.get() == revision {
                    break;
                }
                node.subtree_translation_revision.set(revision);
                cursor = node.parent;
            }
        }
    }

    /// An own move of `key` ([`NodeChange::Move`]). The mutation clock,
    /// history, revisions and render causes stay: what the node is did not
    /// change, so no observer of it has anything to redo. The move history
    /// and the subtree move revision tell property sync which spatial edges
    /// to update. It is also a translation for observers of viewport-space
    /// geometry.
    ///
    /// [`NodeChange::Move`]: super::NodeChange::Move
    pub(super) fn note_move(&self, key: NodeKey) {
        let Some(node) = self.slots.get(key) else {
            return;
        };
        let revision = self.move_clock.get().saturating_add(1);
        self.move_clock.set(revision);
        self.move_history.borrow_mut().record(revision, key, true);
        // The translation takes the same way up.
        let translation = self.translation_clock.get().saturating_add(1);
        self.translation_clock.set(translation);
        node.translation_revision.set(translation);
        let mut cursor = Some(node);
        for _ in 0..self.slots.len() {
            let Some(node) = cursor else {
                break;
            };
            if node.subtree_move_revision.get() == revision
                && node.subtree_translation_revision.get() == translation
            {
                break;
            }
            node.subtree_move_revision.set(revision);
            node.subtree_translation_revision.set(translation);
            cursor = node.parent.and_then(|parent| self.slots.get(parent));
        }
    }

    /// Changes on an own move of any node in `key`'s subtree.
    pub(crate) fn subtree_move_revision(&self, key: NodeKey) -> Option<u64> {
        self.slots
            .get(key)
            .map(|node| node.subtree_move_revision.get())
    }

    /// Marks the end of a layout pass, for [`Self::mutated_since_layout`].
    pub(crate) fn finish_layout(&self) {
        self.layout_clock.set(self.mutation_clock.get());
    }

    /// Whether `key` mutated since the last finished layout pass. A node
    /// that is not in the arena counts as mutated.
    pub(crate) fn mutated_since_layout(&self, key: NodeKey) -> bool {
        self.slots
            .get(key)
            .is_none_or(|node| node.mutation_revision.get() > self.layout_clock.get())
    }

    #[cfg(test)]
    pub(crate) fn translation_revision(&self, key: NodeKey) -> Option<u64> {
        self.slots
            .get(key)
            .map(|node| node.translation_revision.get())
    }

    pub(crate) fn subtree_translation_revision(&self, key: NodeKey) -> Option<u64> {
        self.slots
            .get(key)
            .map(|node| node.subtree_translation_revision.get())
    }

    pub(super) fn note_topology_change(&self, key: NodeKey) {
        self.topology_clock
            .set(self.topology_clock.get().wrapping_add(1));
        self.note_mutation(key);
        if let Some(node) = self.slots.get(key) {
            // Wiring APIs historically leave layout/redraw scheduling to the
            // reconciler. Record the cause without changing that public contract.
            node.record_render_causes(DirtyFlags::RECORDING_TOPOLOGY);
        }
    }

    /// Mutable access invalidates a native observation even if a caller edits
    /// a field directly and then clears dirty flags. External resources and
    /// custom getters still require their own live observations.
    pub(crate) fn mutation_revision(&self, key: NodeKey) -> Option<u64> {
        let revision = self.slots.get(key)?.mutation_revision.get();
        (revision != u64::MAX).then_some(revision)
    }

    pub(crate) fn mutation_clock(&self) -> u64 {
        self.mutation_clock.get()
    }

    /// Unchanged while every parent/child edge stays as it was and no node
    /// is removed, so the same roots reach the same nodes.
    pub(crate) fn topology_clock(&self) -> u64 {
        self.topology_clock.get()
    }

    /// Only a change detector. Consumers must additionally certify tracked
    /// native inputs, coherent edges, inherited inputs and arena identity.
    pub(crate) fn subtree_mutation_revision(&self, key: NodeKey) -> Option<u64> {
        if self.mutation_clock.get() == u64::MAX {
            return None;
        }
        self.slots
            .get(key)
            .map(|node| node.subtree_mutation_revision.get())
    }

    pub(super) fn subtree_mutation_revision_of(&self, node: &Node) -> Option<u64> {
        (self.mutation_clock.get() != u64::MAX).then(|| node.subtree_mutation_revision.get())
    }

    /// [`Self::subtree_mutation_revision`] for a reader of properties alone,
    /// which a node drawn differently does not concern.
    pub(crate) fn subtree_property_revision(&self, key: NodeKey) -> Option<u64> {
        if self.mutation_clock.get() == u64::MAX {
            return None;
        }
        self.slots
            .get(key)
            .map(|node| node.subtree_property_revision.get())
    }

    fn propagate_subtree_mutation(&self, key: NodeKey, revision: u64, reaches_properties: bool) {
        let mut cursor = Some(key);
        let mut child = key;
        // Corrupt parent graphs still terminate. They cannot acquire a valid
        // subtree proof; normal trees require only the ancestor depth here.
        for _ in 0..self.slots.len() {
            let Some(node_key) = cursor else {
                break;
            };
            let Some(node) = self.slots.get(node_key) else {
                break;
            };
            node.note_child_mutation(node_key, child);
            if node.subtree_mutation_revision.get() == revision {
                break;
            }
            node.subtree_mutation_revision.set(revision);
            if reaches_properties {
                node.subtree_property_revision.set(revision);
            }
            child = node_key;
            cursor = node.parent;
        }
    }

    pub(crate) fn mutation_identity(&self) -> Arc<()> {
        self.mutation_identity.clone()
    }

    pub(crate) fn pending_render_changes(&self, key: NodeKey) -> DirtyFlags {
        self.slots.get(key).map_or(DirtyFlags::NONE, |node| {
            node.pending_render_changes
                .get()
                .union(node.arena_local_dirty.get())
                .union(node.element.borrow().local_dirty_flags())
        })
    }

    pub(super) fn observe_render_causes(&self, key: NodeKey, node: &Node, flags: DirtyFlags) {
        let added = flags.without(node.pending_render_changes.get());
        if !added.is_empty() {
            let revision = self.mutation_clock.get().saturating_add(1);
            self.mutation_clock.set(revision);
            self.mutation_history
                .borrow_mut()
                .record(revision, key, true);
            node.record_render_causes(added);
        }
    }

    /// After final layout/resource/property observation, before paint hooks.
    /// The existing layout prepass preserves consumed local causes; this also
    /// observes post-layout resource preparation without consuming it.
    pub(crate) fn capture_render_changes(&self) -> RenderChangeCapture {
        let _profile = crate::view::base_component::layout_profile_scope(
            crate::view::base_component::LayoutPlaceTiming::ChangeCapture,
        );
        let previous = self.render_change_observation.borrow_mut().take();
        // Each source of candidates names a node once, but both may name it.
        let mut seen = previous
            .as_ref()
            .is_some_and(|previous| !previous.candidates.is_empty())
            .then(FxHashSet::default);
        let mut candidates = match previous {
            Some(mut previous) => match self.mutated_nodes_since(previous.revision) {
                Some(changed) => {
                    previous.candidates.extend(changed);
                    previous.candidates
                }
                None => self.slots.keys().collect(),
            },
            None => self.slots.keys().collect(),
        };
        // Start before invoking getters: mutations during observation must
        // remain visible to the next capture, including other owners.
        let revision = self.mutation_clock();
        let serial = self.render_capture_serial.get().wrapping_add(1);
        self.render_capture_serial.set(serial);
        let mut owners = Vec::new();
        candidates.retain(|&key| {
            if seen.as_mut().is_some_and(|seen| !seen.insert(key)) {
                return false;
            }
            let Some(node) = self.slots.get(key) else {
                return false;
            };
            crate::ui::work_profile::count(|p| p.render_change_observations += 1);
            self.observe_render_causes(key, node, self.pending_render_changes(key));
            let flags = node.pending_render_changes.get();
            if !flags.is_empty() {
                owners.push((key, flags));
                node.render_changes_since_capture.set(DirtyFlags::NONE);
            }
            !flags.is_empty() || !node.element.borrow().dirty_observation_is_tracked()
        });
        *self.render_change_observation.borrow_mut() = Some(RenderChangeObservation {
            revision,
            candidates,
        });
        RenderChangeCapture {
            identity: self.mutation_identity(),
            serial,
            owners,
        }
    }

    pub(crate) fn commit_render_changes(&self, capture: RenderChangeCapture) {
        if !Arc::ptr_eq(&capture.identity, &self.mutation_identity)
            || capture.serial != self.render_capture_serial.get()
            // Revisions no longer tell changes apart, so none is settled.
            || self.mutation_clock.get() == u64::MAX
        {
            return;
        }
        for (key, captured) in capture.owners {
            let Some(node) = self.slots.get(key) else {
                continue;
            };
            let settled = captured.without(node.render_changes_since_capture.get());
            node.pending_render_changes
                .set(node.pending_render_changes.get().without(settled));
        }
    }

    /// These exact native implementations only subtract dirty bits. Unknown
    /// implementations still receive their hook with tracked mutable access:
    /// a custom clear hook may change content or another node.
    pub(crate) fn clear_element_dirty_flags(&self, key: NodeKey, flags: DirtyFlags) -> bool {
        let Some(node) = self.slots.get(key) else {
            return false;
        };
        crate::ui::work_profile::count(|p| p.dirty_clear_visits += 1);
        let native_bookkeeping = {
            let element = node.element.borrow();
            element.as_any().is::<Element>() || element.as_any().is::<Text>()
        };
        if native_bookkeeping {
            let mut element = node.element.borrow_mut();
            let before = element.local_dirty_flags();
            element.clear_local_dirty_flags(flags);
            if element.local_dirty_flags() != before {
                self.invalidate_dirty_observation(key);
            }
        } else if let Some(mut node) = self.get_mut(key) {
            node.element.clear_local_dirty_flags(flags);
        }
        true
    }

    pub(crate) fn render_consumption_mask() -> DirtyFlags {
        DirtyPassMask::RECORDING.union(DirtyFlags::COMPOSITE)
    }
}

#[cfg(test)]
mod tests;
