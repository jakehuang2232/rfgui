//! What a whole subtree is like, asked again only when something in it
//! changed.

use super::paints_late;
use crate::view::base_component::{Element, SpatialPositionReferenceSnapshot, Text};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::node_map::NodeMap;

#[derive(Default)]
pub(super) struct Subtrees {
    subtrees: NodeMap<NodeKey, Subtree>,
    stable_ids: Option<u64>,
    /// The arena's clock of changes to who is whose child.
    topology: u64,
    /// The frame in which that last went on.
    topology_changed: u64,
    frame: u64,
}

#[derive(Default)]
pub(super) struct Subtree {
    /// The frame it was looked at in.
    checked: u64,
    mutation: Option<u64>,
    /// Elements and texts only, whose changes the arena sees.
    is_native: bool,
    /// Whether everything the node itself records from is tracked: when none
    /// of its revisions change, neither does its recording.
    pub(super) is_tracked: bool,
    /// Whether that holds for every node.
    pub(super) is_closed: bool,
    /// The nodes that paint in the late phase, parents first.
    pub(super) late: Box<[NodeKey]>,
}

impl Subtrees {
    pub(super) fn begin(&mut self, arena: &NodeArena, frame: u64) {
        self.frame = frame;
        let stable_ids = arena.stable_id_index_revision();
        // A lookup can find something else now without any node changing.
        if self.stable_ids != stable_ids {
            self.stable_ids = stable_ids;
            self.subtrees.clear();
        }
        let topology = arena.topology_clock();
        if self.topology != topology {
            self.topology = topology;
            self.topology_changed = frame;
        }
    }

    pub(super) fn observe(&mut self, arena: &NodeArena, key: NodeKey) -> &Subtree {
        let mutation = arena.subtree_mutation_revision(key);
        let is_known = self.subtrees.get(&key).is_some_and(|known| {
            known.checked == self.frame
                || known.is_native && mutation.is_some() && known.mutation == mutation
        });
        if !is_known {
            // Ends the walk should the tree have a circle.
            let checked = self.frame;
            let unknown = Subtree {
                checked,
                ..Subtree::default()
            };
            let old = self.subtrees.insert(key, unknown);
            let subtree = self.look_at(arena, key, mutation, old);
            self.subtrees.insert(key, subtree);
        }
        &self.subtrees[&key]
    }

    fn look_at(
        &mut self,
        arena: &NodeArena,
        key: NodeKey,
        mutation: Option<u64>,
        old: Option<Subtree>,
    ) -> Subtree {
        let Some(node) = arena.get(key) else {
            return Subtree {
                checked: self.frame,
                ..Subtree::default()
            };
        };
        let host = node.element.as_any();
        let children = node.element.children();
        let knows_its_children = node.children() == children;
        // Of the same children, only those that changed since then can make a
        // difference to such a node.
        let settled = old
            .filter(|_| knows_its_children)
            .filter(|old| old.checked >= self.topology_changed)
            .filter(|old| old.is_native && old.is_closed && !old.has_late_below(key))
            .and_then(|old| old.mutation);
        let is_unchanged = |child: NodeKey| {
            let revision = arena.subtree_mutation_revision(child);
            settled
                .zip(revision)
                .is_some_and(|(settled, revision)| revision <= settled)
        };
        let is_its_child = |child: &NodeKey| arena.parent_of(*child) == Some(key);
        let is_tracked = self.stable_ids.is_some()
            && knows_its_children
            && is_tracked(arena, key)
            && (settled.is_some() || children.iter().all(is_its_child));
        let mut is_native = host.is::<Element>() || host.is::<Text>();
        let mut is_closed = is_tracked;
        let mut late: Vec<_> = paints_late(arena, key).then_some(key).into_iter().collect();
        for &child in children {
            if is_unchanged(child) {
                continue;
            }
            let below = self.observe(arena, child);
            is_native &= below.is_native;
            is_closed &= below.is_closed;
            late.extend_from_slice(&below.late);
        }
        Subtree {
            checked: self.frame,
            mutation,
            is_native,
            is_tracked,
            is_closed,
            late: late.into(),
        }
    }
}

impl Subtree {
    /// Whether a node below `key`, which this is about, paints late.
    pub(super) fn has_late_below(&self, key: NodeKey) -> bool {
        self.late.iter().any(|late| *late != key)
    }
}

fn is_tracked(arena: &NodeArena, key: NodeKey) -> bool {
    let Some(node) = arena.get(key) else {
        return false;
    };
    let host = node.element.as_any();
    let element = host.downcast_ref::<Element>();
    let text = host.downcast_ref::<Text>();
    let inputs_are_tracked = element.is_some_and(Element::paint_signature_inputs_are_tracked)
        || text.is_some_and(Text::paint_signature_inputs_are_tracked);
    // Its hooks look themselves up by their stable id.
    let stable_id = node.element.stable_id();
    let finds_itself = stable_id == 0 || arena.find_by_stable_id(stable_id) == Some(key);
    // Such a node is placed by something that is not around it.
    let placement = node.element.compositor_spatial_placement_snapshot();
    let is_placed_by_another = placement.is_some_and(|placement| {
        matches!(
            placement.reference(),
            SpatialPositionReferenceSnapshot::Anchor(_)
                | SpatialPositionReferenceSnapshot::LayoutParent(Some(_))
        )
    });
    inputs_are_tracked && finds_itself && !is_placed_by_another
}
