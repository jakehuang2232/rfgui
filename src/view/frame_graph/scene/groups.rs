//! What a segment refers to: nodes of the property trees and of the snap
//! chain, by id. The scene never copies those nodes' values.

use crate::view::compositor::property_tree::{
    ClipNodeId, EffectNodeId, LayoutPositionNodeId, PropertyTreeState, ScrollNodeId,
    TransformNodeId, VisualOffsetNodeId,
};
use crate::view::node_arena::NodeKey;

/// Everything that decides where a segment lands and what applies to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GroupRefs {
    pub transform: Option<TransformNodeId>,
    pub clip: Option<ClipNodeId>,
    pub effect: Option<EffectNodeId>,
    pub scroll: Option<ScrollNodeId>,
    pub layout_position: Option<LayoutPositionNodeId>,
    pub visual_offset: Option<VisualOffsetNodeId>,
    pub frame: SegmentFrame,
    pub snap: Option<SnapNodeId>,
}

impl GroupRefs {
    pub(crate) fn new(
        properties: PropertyTreeState,
        frame: SegmentFrame,
        snap: Option<SnapNodeId>,
    ) -> Self {
        // Destructured so that a new dimension cannot be forgotten here.
        let PropertyTreeState {
            transform,
            clip,
            effect,
            scroll,
            layout_position,
            visual_offset,
        } = properties;
        Self {
            transform,
            clip,
            effect,
            scroll,
            layout_position,
            visual_offset,
            frame,
            snap,
        }
    }
}

/// What a segment's coordinates are relative to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SegmentFrame {
    /// The origin of the layout frame `layout_position` names.
    Layout,
    /// The viewport, with everything scrolled to zero.
    #[default]
    Viewport,
}

/// A node of the snap chain, by its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SnapNodeId(pub NodeKey);

/// Any node a segment can depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GroupId {
    Transform(TransformNodeId),
    Clip(ClipNodeId),
    Effect(EffectNodeId),
    Scroll(ScrollNodeId),
    LayoutPosition(LayoutPositionNodeId),
    VisualOffset(VisualOffsetNodeId),
    Snap(SnapNodeId),
}

impl GroupId {
    pub(crate) fn owner(self) -> NodeKey {
        match self {
            Self::Transform(id) => id.0,
            Self::Clip(id) => id.owner,
            Self::Effect(id) => id.0,
            Self::Scroll(id) => id.0,
            Self::LayoutPosition(id) => id.0,
            Self::VisualOffset(id) => id.0,
            Self::Snap(id) => id.0,
        }
    }
}

macro_rules! group_id_from {
    ($($variant:ident($id:ty)),* $(,)?) => {
        $(impl From<$id> for GroupId {
            fn from(id: $id) -> Self {
                Self::$variant(id)
            }
        })*
    };
}

group_id_from!(
    Transform(TransformNodeId),
    Clip(ClipNodeId),
    Effect(EffectNodeId),
    Scroll(ScrollNodeId),
    LayoutPosition(LayoutPositionNodeId),
    VisualOffset(VisualOffsetNodeId),
    Snap(SnapNodeId),
);
