//! Which children of a long list a walk of the tree has to look at.
//!
//! Most of a long list is clean from one frame to the next. Its owner keeps
//! the children that were not when it was last walked, and those that changed
//! since. All others are settled: they answer a walk the same way as if they
//! were not there.

use super::*;

/// Children of a shorter list are looked at one by one.
pub(crate) const LONG_LIST: usize = 32;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum WatchState {
    /// Any child may be unsettled.
    #[default]
    Unknown,
    /// The list is being walked. Children noted now changed after they were
    /// looked at, or are about to be.
    Walking,
    /// All children but those noted are settled.
    Complete,
}

/// The unsettled children for one kind of observation.
#[derive(Default)]
pub(crate) struct Watch {
    state: Cell<WatchState>,
    /// May name a child twice, and settled ones.
    noted: RefCell<Vec<NodeKey>>,
    /// With more of them, looking at every child costs about the same.
    limit: usize,
    /// How often in a row it was given up before it was of any use.
    failures: Cell<u8>,
    /// Walks to let pass before the next attempt, more after each failure:
    /// where all children change in every frame, it only costs.
    rest: Cell<u8>,
}

impl Watch {
    fn new(children: usize) -> Self {
        Self {
            limit: children / 8,
            ..Self::default()
        }
    }

    /// Whether noting a child still makes a difference.
    pub(super) fn is_kept(&self) -> bool {
        self.state.get() != WatchState::Unknown
    }

    pub(crate) fn note(&self, child: NodeKey) {
        if !self.is_kept() {
            return;
        }
        let mut noted = self.noted.borrow_mut();
        if noted.last() == Some(&child) {
            return;
        }
        if noted.len() < self.limit {
            noted.push(child);
        } else {
            noted.clear();
            self.state.set(WatchState::Unknown);
            let failures = self.failures.get();
            self.rest.set((1 << failures) - 1);
            self.failures.set((failures + 1).min(6));
        }
    }

    /// The children that may be unsettled, or `None` for all.
    pub(super) fn unsettled(&self) -> Option<Vec<NodeKey>> {
        (self.state.get() == WatchState::Complete).then(|| {
            let mut keys = self.noted.borrow().clone();
            keys.sort_unstable();
            keys.dedup();
            keys
        })
    }

    /// [`Self::unsettled`] for a walk that observes them again. It has to
    /// note those it finds unsettled and end with [`Self::finish`].
    pub(crate) fn begin(&self) -> Option<Vec<NodeKey>> {
        let keys = self.unsettled();
        if keys.is_some() {
            self.failures.set(0);
        } else if let Some(rest) = self.rest.get().checked_sub(1) {
            self.rest.set(rest);
            return None;
        }
        self.noted.borrow_mut().clear();
        self.state.set(WatchState::Walking);
        keys
    }

    pub(crate) fn finish(&self) {
        if self.state.get() == WatchState::Walking {
            self.state.set(WatchState::Complete);
        }
    }
}

/// Kept by a node with more than [`LONG_LIST`] children, until they are
/// others.
pub(crate) struct ChildWatch {
    pub(super) dirt: Watch,
    pub(crate) hover: Watch,
}

impl ChildWatch {
    pub(super) fn of(children: &[NodeKey]) -> Option<Box<Self>> {
        (children.len() > LONG_LIST).then(|| {
            Box::new(Self {
                dirt: Watch::new(children.len()),
                hover: Watch::new(children.len()),
            })
        })
    }
}

impl Node {
    /// `child` or something below it mutated. For the node itself, `key`, a
    /// walk up the tree names it as its own child.
    #[inline]
    pub(super) fn note_child_mutation(&self, key: NodeKey, child: NodeKey) {
        if let Some(watch) = &self.child_watch
            && child != key
        {
            watch.dirt.note(child);
            watch.hover.note(child);
        }
    }

    /// The dirty observation of `child` changed. As for a mutation.
    #[inline]
    pub(super) fn note_child_dirt(&self, key: NodeKey, child: NodeKey) {
        if let Some(watch) = &self.child_watch
            && child != key
        {
            watch.dirt.note(child);
        }
    }

    pub(super) fn dirt_watch(&self) -> Option<&Watch> {
        self.child_watch.as_ref().map(|watch| &watch.dirt)
    }

    /// The children whose dirty observation says more than that they are
    /// clean native hosts with nothing special. `None` for all.
    #[inline]
    pub(super) fn unsettled_children(&self) -> Option<Vec<NodeKey>> {
        self.dirt_watch()?.unsettled()
    }

    /// Sorts `keys` the way they are in the list.
    fn in_list_order(&self, mut keys: Vec<NodeKey>) -> Vec<NodeKey> {
        if keys.len() < 2 {
            return keys;
        }
        keys.sort_unstable();
        self.children
            .iter()
            .copied()
            .filter(|child| keys.binary_search(child).is_ok())
            .collect()
    }
}

impl NodeArena {
    /// Whether the dirty observation of `child`, a child of `parent`, holds
    /// and adds nothing to that of its parent.
    pub(super) fn is_settled(&self, parent: NodeKey, child: &Node) -> bool {
        let revision = self.subtree_mutation_revision_of(child);
        child.parent == Some(parent)
            && revision.is_some()
            && child.dirty_observation_revision.get() == revision
            && child.cached_subtree_dirty.get().is_empty()
            && child.native_dirty_clear_subtree.get()
            && !child.cached_subtree_animates.get()
            && !child.cached_subtree_defers.get()
            && child.cached_placement_eligibility.get() == PlacementEligibilityMetadata::empty()
    }

    /// The children of `key` that are not known to have only no-op animation
    /// hooks below them, in the order of the list.
    pub(crate) fn children_to_animate(&self, key: NodeKey) -> Vec<NodeKey> {
        let Some(node) = self.slots.get(key) else {
            return Vec::new();
        };
        let animates = |child: &NodeKey| !self.subtree_animation_idle(*child);
        match node.unsettled_children() {
            Some(mut children) => {
                children.retain(animates);
                node.in_list_order(children)
            }
            None => node.children.iter().copied().filter(animates).collect(),
        }
    }

    /// The children of `key` that may render at the root viewport, or have
    /// such a node below them, in the order of the list.
    pub(super) fn children_that_may_defer(&self, key: NodeKey) -> Vec<NodeKey> {
        self.slots.get(key).map_or_else(Vec::new, |node| {
            node.unsettled_children().map_or_else(
                || node.children.clone(),
                |children| node.in_list_order(children),
            )
        })
    }

    /// How many subtrees of `children`, all those of one node, have any of
    /// `flags` in the current cache.
    pub(crate) fn count_dirty(&self, children: &[NodeKey], flags: DirtyFlags) -> usize {
        let unsettled = self.unsettled_of_list(children);
        let children = unsettled.as_deref().unwrap_or(children).iter();
        children
            .filter(|&&child| self.subtree_dirty_intersects(child, flags))
            .count()
    }

    #[inline]
    pub(crate) fn any_dirty(&self, children: &[NodeKey], flags: DirtyFlags) -> bool {
        let is_dirty = |&child: &NodeKey| self.subtree_dirty_intersects(child, flags);
        match self.unsettled_of_list(children) {
            Some(unsettled) => unsettled.iter().any(is_dirty),
            None => children.iter().any(is_dirty),
        }
    }

    /// Whether each child of `node`, which is `key`, names it as its parent.
    pub(crate) fn children_are_linked(&self, key: NodeKey, node: &Node) -> bool {
        let unsettled = node.unsettled_children();
        let children = unsettled.as_ref().unwrap_or(&node.children);
        children
            .iter()
            .all(|&child| self.parent_of(child) == Some(key))
    }

    /// [`Node::unsettled_children`] of the node whose children these are,
    /// for its host, which asks with its own copy of the list.
    #[inline]
    pub(crate) fn unsettled_of_list(&self, children: &[NodeKey]) -> Option<Vec<NodeKey>> {
        if children.len() <= LONG_LIST {
            return None;
        }
        let owner = self.slots.get(self.parent_of(children[0])?)?;
        let is_same = owner.children.len() == children.len()
            && owner.children.first() == children.first()
            && owner.children.last() == children.last();
        is_same.then(|| owner.unsettled_children()).flatten()
    }
}
