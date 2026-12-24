//! What a whole subtree is like, asked again only when something in it
//! changed.

use super::long_list::{LONG_LIST, few_of};
use super::paints_late;
use crate::view::base_component::{Element, SpatialPositionReferenceSnapshot, Text};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::node_map::NodeMap;
use rustc_hash::FxHashMap;

#[derive(Default)]
pub(super) struct Subtrees {
    subtrees: NodeMap<NodeKey, Subtree>,
    stable_ids: Option<u64>,
    /// The arena's clock of changes to who is whose child.
    topology: u64,
    /// The frame in which that last went on.
    topology_changed: u64,
    frame: u64,
    /// The arena's clock of mutations as the last frame saw it.
    last_mutation: Option<u64>,
    changes: Option<Changes>,
}

/// What changed since the last frame.
struct Changes {
    /// The arena's clock of mutations when this was asked.
    asked: u64,
    /// `None` when that is not known.
    nodes: Option<Vec<NodeKey>>,
    /// For each parent of such a node or of a node above it, those of its
    /// children.
    by_parent: Option<FxHashMap<NodeKey, Vec<NodeKey>>>,
}

#[derive(Default)]
pub(super) struct Subtree {
    /// The frame it was looked at in.
    checked: u64,
    /// The last frame that asked for it.
    asked: u64,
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
    pub(super) fn begin(&mut self, arena: &NodeArena, frame: u64, last_mutation: Option<u64>) {
        self.frame = frame;
        self.last_mutation = last_mutation;
        self.changes = None;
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

    /// The `children` of `key` with anything in their subtrees that changed
    /// since the last frame, in any order. `None` if they may be many.
    pub(super) fn changed_children(
        &mut self,
        arena: &NodeArena,
        key: NodeKey,
        children: usize,
    ) -> Option<Vec<NodeKey>> {
        // They are found from the parents that the nodes have now.
        if children <= LONG_LIST || self.topology_changed == self.frame {
            return None;
        }
        let since = self.last_mutation?;
        let now = arena.mutation_clock();
        // Too many to go through all of them.
        if now.saturating_sub(since) > children as u64 {
            return None;
        }
        let changes = self.changes.take_if(|changes| changes.asked == now);
        let changes = self.changes.insert(changes.unwrap_or_else(|| Changes {
            asked: now,
            nodes: arena.mutated_nodes_since(since),
            by_parent: None,
        }));
        let nodes = changes.nodes.as_ref()?;
        if changes.by_parent.is_none() && nodes.len() > few_of(children) {
            return None;
        }
        let by_parent = changes
            .by_parent
            .get_or_insert_with(|| arena.by_parent(nodes));
        let changed = by_parent.get(&key).map_or(&[][..], Vec::as_slice);
        (changed.len() <= few_of(children)).then(|| changed.to_vec())
    }

    pub(super) fn observe(&mut self, arena: &NodeArena, key: NodeKey) -> &Subtree {
        let mutation = arena.subtree_mutation_revision(key);
        let is_known = self.subtrees.get_mut(&key).is_some_and(|known| {
            let is_known = known.checked == self.frame
                || known.is_native && mutation.is_some() && known.mutation == mutation;
            if is_known {
                known.asked = self.frame;
            }
            is_known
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
            let known = self.subtrees.get_or_insert_with(key, Subtree::default);
            *known = subtree;
            return known;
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
            .filter(|old| old.is_native && old.is_closed && !old.has_late_below(key));
        let was_asked = |old: &Subtree| old.asked + 1 == self.frame;
        let was_asked = settled.as_ref().is_some_and(was_asked);
        let settled = settled.and_then(|old| old.mutation);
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
        let changed = (settled.is_some() && was_asked)
            .then(|| self.changed_children(arena, key, children.len()))
            .flatten()
            // Those that paint late have to be found in the order of the list.
            .filter(|changed| {
                let mut changed = changed.iter();
                changed.all(|child| self.observe(arena, *child).late.is_empty())
            });
        for &child in changed.as_deref().unwrap_or(children) {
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
            asked: self.frame,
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
