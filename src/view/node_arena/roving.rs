//! Structural membership is cached, while disabled, modal and visible states
//! are checked against the live arena. Only marked subtrees need a walk.
use super::{NodeArena, NodeKey};
use crate::ui::RovingFocus;
use rustc_hash::FxHashMap;

#[derive(Default)]
struct Group {
    items: Vec<NodeKey>,
    current: Option<NodeKey>,
    preferred: Option<NodeKey>,
}

#[derive(Default)]
pub(super) struct Groups {
    groups: FxHashMap<NodeKey, Group>,
    owners: FxHashMap<NodeKey, NodeKey>,
    version: Option<(u64, u64)>,
}

impl Groups {
    pub(super) fn register(&mut self, key: NodeKey, role: Option<RovingFocus>) {
        if role == Some(RovingFocus::Group) {
            self.groups.entry(key).or_default();
            self.version = None;
        } else if role.is_some() {
            self.version = None;
        }
    }
}

impl NodeArena {
    pub(crate) fn refresh_roving(&mut self) {
        let version = (self.topology_clock(), self.navigation_revision());
        if self.roving.version == Some(version) {
            return;
        }
        let groups = &mut self.roving;
        groups.version = Some(version);
        groups.owners.clear();
        groups.groups.retain(|key, _| {
            self.slots
                .get(*key)
                .is_some_and(|n| n.interaction.roving == Some(RovingFocus::Group))
        });
        for (&owner, group) in &mut groups.groups {
            group.items.clear();
            group.preferred = None;
            let mut stack: Vec<_> = self.slots[owner].children().iter().copied().rev().collect();
            while let Some(key) = stack.pop() {
                let Some(node) = self.slots.get(key) else {
                    continue;
                };
                if node.interaction.modal || node.interaction.scope_owner.is_some() {
                    continue;
                }
                match node.interaction.roving {
                    Some(RovingFocus::Group | RovingFocus::Boundary) => continue,
                    Some(role) => {
                        groups.owners.insert(key, owner);
                        group.items.push(key);
                        if role == RovingFocus::Preferred && group.preferred.is_none() {
                            group.preferred = Some(key);
                        }
                    }
                    None => stack.extend(node.children().iter().copied().rev()),
                }
            }
            group.current = group.current.filter(|key| group.items.contains(key));
        }
    }

    pub(crate) fn remember_roving(&mut self, key: NodeKey) {
        if let Some(owner) = self.roving.owners.get(&key) {
            self.roving.groups.get_mut(owner).unwrap().current = Some(key);
        }
    }

    pub(crate) fn roving_items(&self, owner: NodeKey) -> &[NodeKey] {
        self.roving
            .groups
            .get(&owner)
            .map_or(&[], |group| &group.items)
    }

    pub(super) fn roving_stop(&self, key: NodeKey) -> Option<NodeKey> {
        let owner = self.roving.owners.get(&key)?;
        let group = self.roving.groups.get(owner)?;
        group
            .current
            .into_iter()
            .chain(group.preferred)
            .chain(group.items.iter().copied())
            .find(|&id| self.compute_interaction(id, true).focusable)
    }
}
