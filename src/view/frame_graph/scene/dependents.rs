//! Which segments a changed property reaches.
//!
//! A segment names owners, and an owner's nodes name other owners: its
//! parents, its anchor, the clip it paints under. Whatever is derived for a
//! segment comes from the nodes found by following these names, so while none
//! of them changes it stays right.

use rustc_hash::{FxHashMap, FxHashSet};

use super::child_clips::ChildClips;
use super::delta::SceneDelta;
use super::groups::{GroupRefs, SnapNodeId};
use super::resolve::properties::PropertySource;
use super::snap_chain::{SnapChain, SnapNode};
use super::{OrderItem, Scene, SegmentId};
use crate::view::compositor::property_tree::{
    ClipNodeId, ClipNodeRole, ClipNodeSnapshot, EffectNodeId, EffectNodeSnapshot,
    LayoutPositionNodeId, LayoutPositionNodeSnapshot, ScrollNodeId, ScrollNodeSnapshot,
    SpatialPositionReference, TransformNodeId, TransformNodeSnapshot, VisualOffsetNodeId,
    VisualOffsetNodeSnapshot,
};
use crate::view::node_arena::NodeKey;

#[cfg(test)]
mod tests;

/// Up to this many changes are always followed. With more, following them
/// costs about as much as deriving everything again once they are a good part
/// of the scene.
const FEW: usize = 64;
const GOOD_PART: usize = 4;

/// What has to be derived again.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reach {
    Everything,
    /// Also names segments that are gone by now.
    Segments(FxHashSet<SegmentId>),
}

impl Reach {
    pub(super) fn is_nothing(&self) -> bool {
        matches!(self, Self::Segments(segments) if segments.is_empty())
    }
}

#[derive(Default)]
pub(super) struct Dependents {
    owners: FxHashMap<NodeKey, Owner>,
    /// The owners each segment names.
    segments: FxHashMap<SegmentId, Vec<NodeKey>>,
    /// Not after a frame in which everything counted as changed. Then the
    /// rest here says nothing.
    is_current: bool,
}

struct Owner {
    nodes: OwnerNodes,
    /// The owners the nodes name.
    needs: Vec<NodeKey>,
    /// The owners whose nodes name this one.
    owners: Vec<NodeKey>,
    segments: Vec<SegmentId>,
}

/// Every node of one owner, as last seen. The write log of the property trees
/// also names nodes that were written without a change.
#[derive(PartialEq)]
struct OwnerNodes {
    layout_position: Option<LayoutPositionNodeSnapshot>,
    visual_offset: Option<VisualOffsetNodeSnapshot>,
    paint_clip: Option<Option<ClipNodeId>>,
    snap: Option<SnapNode>,
    /// What it clips them to decides nothing but how that is drawn.
    clips_children: bool,
    /// Most owners have none of these.
    groups: Option<Box<OwnerGroups>>,
}

#[derive(PartialEq)]
struct OwnerGroups {
    transform: Option<TransformNodeSnapshot>,
    effect: Option<EffectNodeSnapshot>,
    scroll: Option<ScrollNodeSnapshot>,
    self_clip: Option<ClipNodeSnapshot>,
    contents_clip: Option<ClipNodeSnapshot>,
}

impl Dependents {
    /// `deltas` are the scene's changes since the last call, and `written` the
    /// owners whose property nodes may have changed since then, if known.
    pub(super) fn update<C, P: PropertySource>(
        &mut self,
        scene: &Scene<C>,
        deltas: &[SceneDelta],
        properties: &P,
        written: Option<&FxHashSet<NodeKey>>,
    ) -> Reach {
        let of_groups = deltas.iter().filter(|delta| {
            use SceneDelta::*;
            matches!(
                delta,
                InsertSegment { .. }
                    | RemoveSegment { .. }
                    | Regroup { .. }
                    | Snap { .. }
                    | ChildClip { .. }
            )
        });
        let changes = of_groups.count() + written.map_or(0, FxHashSet::len);
        let is_much = changes > FEW && changes.saturating_mul(GOOD_PART) > scene.segment_count();
        let (Some(written), false) = (written, is_much) else {
            self.forget();
            return Reach::Everything;
        };
        if changes == 0 {
            return Reach::Segments(FxHashSet::default());
        }

        let nodes = Nodes {
            properties,
            snap_chain: scene.snap_chain(),
            child_clips: scene.child_clips(),
        };
        let mut reached = FxHashSet::default();
        let was_current = std::mem::replace(&mut self.is_current, true);
        for delta in deltas {
            match *delta {
                SceneDelta::InsertSegment { segment, .. } | SceneDelta::Regroup { segment, .. } => {
                    reached.insert(segment);
                    if was_current {
                        // Added first, it keeps what it still needs.
                        let old = self.segments.remove(&segment);
                        self.add_segment(&nodes, scene, segment);
                        self.release_segment(segment, old.unwrap_or_default());
                    }
                }
                SceneDelta::RemoveSegment { segment } => self.remove_segment(segment),
                _ => {}
            }
        }
        if !was_current {
            for item in scene.paint_order() {
                if let OrderItem::Segment(segment) = item {
                    self.add_segment(&nodes, scene, segment);
                }
            }
        } else if self.segments.len() >= scene.segment_count() {
            // Some went with the segment they were in.
            let gone = self.segments.keys().copied();
            let gone: Vec<_> = gone.filter(|&id| scene.groups(id).is_none()).collect();
            for segment in gone {
                self.remove_segment(segment);
            }
        }

        let snapped = deltas.iter().filter_map(|delta| match *delta {
            SceneDelta::Snap {
                node: SnapNodeId(owner),
            }
            | SceneDelta::ChildClip { owner } => Some(owner),
            _ => None,
        });
        let mut pending = Vec::new();
        for owner in snapped.chain(written.iter().copied()) {
            // Read for the first time now, there is nothing to compare with.
            if !was_current || self.refresh(&nodes, owner) {
                pending.push(owner);
            }
        }
        self.follow(pending, &mut reached);
        Reach::Segments(reached)
    }

    fn forget(&mut self) {
        self.owners.clear();
        self.segments.clear();
        self.is_current = false;
    }

    /// Adds every segment that needs one of the `pending` owners, directly or
    /// through others.
    fn follow(&self, mut pending: Vec<NodeKey>, reached: &mut FxHashSet<SegmentId>) {
        let mut seen: FxHashSet<_> = pending.iter().copied().collect();
        while let Some(owner) = pending.pop() {
            let Some(owner) = self.owners.get(&owner) else {
                continue;
            };
            reached.extend(&owner.segments);
            pending.extend(owner.owners.iter().filter(|&&other| seen.insert(other)));
        }
    }

    /// Whether the owner's nodes changed.
    fn refresh<P: PropertySource>(&mut self, nodes: &Nodes<'_, P>, key: NodeKey) -> bool {
        let Some(owner) = self.owners.get_mut(&key) else {
            // Nothing names it.
            return false;
        };
        let read = nodes.of(key);
        if owner.nodes == read {
            return false;
        }
        let needs = read.needs(key);
        owner.nodes = read;
        if owner.needs != needs {
            let old = std::mem::replace(&mut owner.needs, needs.clone());
            for need in needs {
                self.add_owner(nodes, need, Some(key));
            }
            self.release(key, old);
        }
        true
    }

    fn add_segment<C, P: PropertySource>(
        &mut self,
        nodes: &Nodes<'_, P>,
        scene: &Scene<C>,
        segment: SegmentId,
    ) {
        // Removed again already.
        let Some(groups) = scene.groups(segment) else {
            return;
        };
        let owners = owners_of(&groups);
        for &owner in &owners {
            self.add_owner(nodes, owner, None);
            if let Some(owner) = self.owners.get_mut(&owner) {
                owner.segments.push(segment);
            }
        }
        self.segments.insert(segment, owners);
    }

    fn remove_segment(&mut self, segment: SegmentId) {
        let owners = self.segments.remove(&segment);
        self.release_segment(segment, owners.unwrap_or_default());
    }

    fn release_segment(&mut self, segment: SegmentId, owners: Vec<NodeKey>) {
        for key in owners {
            if let Some(owner) = self.owners.get_mut(&key) {
                take_out(&mut owner.segments, segment);
                self.drop_unused(key);
            }
        }
    }

    /// Makes sure that the owner is here, with everything it needs, and that
    /// it knows of `needed_by`.
    fn add_owner<P: PropertySource>(
        &mut self,
        nodes: &Nodes<'_, P>,
        key: NodeKey,
        needed_by: Option<NodeKey>,
    ) {
        let mut pending = vec![(key, needed_by)];
        while let Some((key, needed_by)) = pending.pop() {
            let owner = self.owners.entry(key).or_insert_with(|| {
                let read = nodes.of(key);
                let needs = read.needs(key);
                pending.extend(needs.iter().map(|&need| (need, Some(key))));
                Owner {
                    nodes: read,
                    needs,
                    owners: Vec::new(),
                    segments: Vec::new(),
                }
            });
            owner.owners.extend(needed_by);
        }
    }

    /// `key` does not need these any more.
    fn release(&mut self, key: NodeKey, needs: Vec<NodeKey>) {
        let mut pending = vec![(key, needs)];
        while let Some((key, needs)) = pending.pop() {
            for need in needs {
                let Some(needed) = self.owners.get_mut(&need) else {
                    continue;
                };
                take_out(&mut needed.owners, key);
                pending.extend(self.take_unused(need));
            }
        }
    }

    fn drop_unused(&mut self, key: NodeKey) {
        if let Some((key, needs)) = self.take_unused(key) {
            self.release(key, needs);
        }
    }

    /// Owners that name each other in a circle stay until the next frame in
    /// which everything changes.
    fn take_unused(&mut self, key: NodeKey) -> Option<(NodeKey, Vec<NodeKey>)> {
        let owner = self.owners.get(&key)?;
        if !owner.owners.is_empty() || !owner.segments.is_empty() {
            return None;
        }
        Some((key, self.owners.remove(&key)?.needs))
    }
}

struct Nodes<'a, P> {
    properties: &'a P,
    snap_chain: &'a SnapChain,
    child_clips: &'a ChildClips,
}

impl<P: PropertySource> Nodes<'_, P> {
    fn of(&self, owner: NodeKey) -> OwnerNodes {
        let properties = self.properties;
        let clip = |role| properties.clip(ClipNodeId { owner, role });
        let groups = OwnerGroups {
            transform: properties.transform(TransformNodeId(owner)),
            effect: properties.effect(EffectNodeId(owner)),
            scroll: properties.scroll(ScrollNodeId(owner)),
            self_clip: clip(ClipNodeRole::SelfClip),
            contents_clip: clip(ClipNodeRole::ContentsClip),
        };
        OwnerNodes {
            layout_position: properties.layout_position(LayoutPositionNodeId(owner)),
            visual_offset: properties.visual_offset(VisualOffsetNodeId(owner)),
            paint_clip: properties.paint_clip(owner),
            snap: self.snap_chain.get(SnapNodeId(owner)).copied(),
            clips_children: self.child_clips.get(owner).is_some(),
            groups: (groups != OwnerGroups::NONE).then(|| Box::new(groups)),
        }
    }
}

impl OwnerGroups {
    const NONE: Self = Self {
        transform: None,
        effect: None,
        scroll: None,
        self_clip: None,
        contents_clip: None,
    };
}

impl OwnerNodes {
    /// Every other owner these nodes name.
    fn needs(&self, owner: NodeKey) -> Vec<NodeKey> {
        let mut needs = Vec::new();
        let mut add = |need: Option<NodeKey>| {
            if let Some(need) = need.filter(|&need| need != owner && !needs.contains(&need)) {
                needs.push(need);
            }
        };
        if let Some(node) = &self.layout_position {
            add(Some(node.owner));
            add(match node.reference {
                SpatialPositionReference::Viewport => None,
                SpatialPositionReference::LayoutParent(parent) => parent,
                SpatialPositionReference::Anchor(anchor) => Some(anchor),
            });
            add(node.reference_scroll.map(|id| id.0));
        }
        if let Some(node) = &self.visual_offset {
            add(node.parent.map(|id| id.0));
        }
        add(self.paint_clip.flatten().map(|id| id.owner));
        if let Some(node) = &self.snap {
            add(node.parent.map(|id| id.0));
            add(node.frame.map(|id| id.0));
        }
        let Some(groups) = &self.groups else {
            return needs;
        };
        if let Some(node) = &groups.transform {
            add(Some(node.owner));
            add(node.parent.map(|id| id.0));
        }
        if let Some(node) = &groups.effect {
            add(node.parent.map(|id| id.0));
        }
        if let Some(node) = &groups.scroll {
            add(node.parent.map(|id| id.0));
        }
        for node in [&groups.self_clip, &groups.contents_clip]
            .into_iter()
            .flatten()
        {
            add(Some(node.owner));
            add(node.parent.map(|id| id.owner));
        }
        needs
    }
}

fn owners_of(groups: &GroupRefs) -> Vec<NodeKey> {
    // Destructured so that a new dimension cannot be forgotten here.
    let &GroupRefs {
        transform,
        clip,
        effect,
        scroll,
        layout_position,
        visual_offset,
        frame: _,
        snap,
    } = groups;
    let named = [
        transform.map(|id| id.0),
        clip.map(|id| id.owner),
        effect.map(|id| id.0),
        scroll.map(|id| id.0),
        layout_position.map(|id| id.0),
        visual_offset.map(|id| id.0),
        snap.map(|id| id.0),
    ];
    let mut owners = Vec::new();
    for owner in named.into_iter().flatten() {
        if !owners.contains(&owner) {
            owners.push(owner);
        }
    }
    owners
}

/// Removes `item` once, if it is there. What is left can change its order.
fn take_out<T: PartialEq>(items: &mut Vec<T>, item: T) {
    if let Some(index) = items.iter().position(|other| *other == item) {
        items.swap_remove(index);
    }
}
