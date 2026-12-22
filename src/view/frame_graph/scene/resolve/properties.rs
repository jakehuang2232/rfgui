//! Reading property nodes. Every read checks the node, because nothing
//! validates the trees as a whole first.

use super::error::{ResolveError, Resolved};
use crate::view::compositor::PropertyTrees;
use crate::view::compositor::property_tree::{
    ClipNodeId, ClipNodeSnapshot, EffectNodeId, EffectNodeSnapshot, LayoutPositionNodeId,
    LayoutPositionNodeSnapshot, ScrollNodeId, ScrollNodeSnapshot, SnapNode, SnapNodeId,
    TransformNodeId, TransformNodeSnapshot, VisualOffsetNodeId, VisualOffsetNodeSnapshot,
};
use crate::view::node_arena::NodeKey;

/// Where a [`super::Resolver`] finds the property nodes of its frame.
pub(crate) trait PropertySource {
    fn transform(&self, id: TransformNodeId) -> Option<TransformNodeSnapshot>;
    fn clip(&self, id: ClipNodeId) -> Option<ClipNodeSnapshot>;
    fn effect(&self, id: EffectNodeId) -> Option<EffectNodeSnapshot>;
    fn scroll(&self, id: ScrollNodeId) -> Option<ScrollNodeSnapshot>;
    fn layout_position(&self, id: LayoutPositionNodeId) -> Option<LayoutPositionNodeSnapshot>;
    fn visual_offset(&self, id: VisualOffsetNodeId) -> Option<VisualOffsetNodeSnapshot>;
    fn snap(&self, id: SnapNodeId) -> Option<SnapNode>;
    /// The clip the owner itself paints under, which is `None` for an unknown
    /// owner. What an owner contains can escape that clip, so it cannot be
    /// read off the clips of its contents.
    fn paint_clip(&self, owner: NodeKey) -> Option<Option<ClipNodeId>>;
}

impl PropertySource for PropertyTrees {
    fn transform(&self, id: TransformNodeId) -> Option<TransformNodeSnapshot> {
        self.transform_snapshot_for(id)
    }

    fn clip(&self, id: ClipNodeId) -> Option<ClipNodeSnapshot> {
        self.clip_node_snapshot_for(id)
    }

    fn effect(&self, id: EffectNodeId) -> Option<EffectNodeSnapshot> {
        self.effect_node_snapshot_for(id)
    }

    fn scroll(&self, id: ScrollNodeId) -> Option<ScrollNodeSnapshot> {
        self.scroll_snapshot_for(id)
    }

    fn layout_position(&self, id: LayoutPositionNodeId) -> Option<LayoutPositionNodeSnapshot> {
        self.layout_position_snapshot_for(id)
    }

    fn visual_offset(&self, id: VisualOffsetNodeId) -> Option<VisualOffsetNodeSnapshot> {
        self.visual_offset_snapshot_for(id)
    }

    fn snap(&self, id: SnapNodeId) -> Option<SnapNode> {
        self.snaps.get(&id).copied()
    }

    fn paint_clip(&self, owner: NodeKey) -> Option<Option<ClipNodeId>> {
        self.paint_state_for(owner).map(|state| state.clip)
    }
}

macro_rules! checked_reads {
    ($($name:ident($id:ty) -> $node:ty;)*) => {
        $(pub(super) fn $name(properties: &impl PropertySource, id: $id) -> Resolved<$node> {
            let node = properties.$name(id).ok_or(ResolveError::Missing(id.into()))?;
            if node.has_valid_values() {
                Ok(node)
            } else {
                Err(ResolveError::Invalid(id.into()))
            }
        })*
    };
}

checked_reads! {
    transform(TransformNodeId) -> TransformNodeSnapshot;
    scroll(ScrollNodeId) -> ScrollNodeSnapshot;
    layout_position(LayoutPositionNodeId) -> LayoutPositionNodeSnapshot;
    visual_offset(VisualOffsetNodeId) -> VisualOffsetNodeSnapshot;
}

/// A clip's rectangle is checked when it is placed.
pub(super) fn clip(properties: &impl PropertySource, id: ClipNodeId) -> Resolved<ClipNodeSnapshot> {
    properties.clip(id).ok_or(ResolveError::Missing(id.into()))
}

pub(in crate::view::frame_graph::scene) fn snap(
    properties: &impl PropertySource,
    id: SnapNodeId,
) -> Resolved<SnapNode> {
    properties.snap(id).ok_or(ResolveError::Missing(id.into()))
}

pub(super) fn effect(
    properties: &impl PropertySource,
    id: EffectNodeId,
) -> Resolved<EffectNodeSnapshot> {
    let node = properties.effect(id);
    let node = node.ok_or(ResolveError::Missing(id.into()))?;
    if (0.0..=1.0).contains(&node.opacity) {
        Ok(node)
    } else {
        Err(ResolveError::Invalid(id.into()))
    }
}
