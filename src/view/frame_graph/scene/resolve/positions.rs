//! Layout positions, visual offsets and the frames they add up to.

use glam::Vec2;

use super::chain::ChainMemo;
use super::error::{ResolveError, Resolved};
use super::properties::{self, PropertySource};
use crate::view::compositor::property_tree::{
    LayoutPositionNodeId, SpatialPositionReference, VisualOffsetNodeId,
};
use crate::view::frame_graph::scene::groups::GroupId;
use crate::view::node_arena::NodeKey;

pub(super) struct Positions<'a, P> {
    pub(super) properties: &'a P,
    layout: ChainMemo<LayoutPositionNodeId, LayoutPosition>,
    visual: ChainMemo<VisualOffsetNodeId, Vec2>,
    /// A segment and its snap mostly ask for the same one.
    last_origin: Option<(NodeKey, Resolved<Vec2>)>,
}

#[derive(Clone, Copy)]
struct LayoutPosition {
    position: Vec2,
    /// What the node adds to the positions that refer to it as their parent.
    child_reference_offset: Vec2,
}

impl<'a, P: PropertySource> Positions<'a, P> {
    pub(super) fn new(properties: &'a P) -> Self {
        Self {
            properties,
            layout: ChainMemo::default(),
            visual: ChainMemo::default(),
            last_origin: None,
        }
    }

    pub(super) fn reserve(&mut self, count: usize) {
        self.layout.reserve(count);
        self.visual.reserve(count);
    }

    pub(super) fn layout_position(&mut self, id: LayoutPositionNodeId) -> Resolved<Vec2> {
        let (properties, visual) = (self.properties, &mut self.visual);
        let resolved = self.layout.resolve(
            id,
            LayoutPosition {
                position: Vec2::ZERO,
                child_reference_offset: Vec2::ZERO,
            },
            |id| {
                let node = properties::layout_position(properties, id)?;
                let parent = match node.reference {
                    SpatialPositionReference::Viewport => None,
                    SpatialPositionReference::LayoutParent(parent) => parent,
                    SpatialPositionReference::Anchor(anchor) => Some(anchor),
                };
                Ok((node, parent.map(LayoutPositionNodeId)))
            },
            |above, id, node| {
                let mut position = above.position;
                match (node.reference, node.reference_scroll) {
                    (SpatialPositionReference::LayoutParent(Some(parent)), scroll) => {
                        position += above.child_reference_offset;
                        if let Some(scroll) = scroll {
                            if scroll.0 != parent {
                                return Err(ResolveError::InvalidLayoutReference(id));
                            }
                            position -= properties::scroll(properties, scroll)?.offset;
                        }
                        position += node.translation_at_scroll_zero;
                    }
                    (_, Some(_)) => return Err(ResolveError::InvalidLayoutReference(id)),
                    (SpatialPositionReference::Anchor(anchor), None) => {
                        // The anchor counts with its visual offset, but not
                        // its transform. An ancestor both share counts twice:
                        // here and in this owner's own offset.
                        position += visual_offset(visual, properties, VisualOffsetNodeId(anchor))?;
                        position += node.translation_at_scroll_zero;
                    }
                    (
                        SpatialPositionReference::Viewport
                        | SpatialPositionReference::LayoutParent(None),
                        None,
                    ) => position = node.translation_at_scroll_zero,
                }
                Ok(LayoutPosition {
                    position: finite(position, id)?,
                    child_reference_offset: node.child_reference_offset_at_scroll_zero,
                })
            },
        );
        resolved.map(|resolved| resolved.position)
    }

    pub(super) fn visual_offset(&mut self, id: VisualOffsetNodeId) -> Resolved<Vec2> {
        visual_offset(&mut self.visual, self.properties, id)
    }

    pub(super) fn frame_origin(&mut self, owner: NodeKey) -> Resolved<Vec2> {
        if let Some((last, origin)) = self.last_origin
            && last == owner
        {
            return origin;
        }
        let origin = self.add_up_origin(owner);
        self.last_origin = Some((owner, origin));
        origin
    }

    fn add_up_origin(&mut self, owner: NodeKey) -> Resolved<Vec2> {
        let id = LayoutPositionNodeId(owner);
        let origin = self.layout_position(id)? + self.visual_offset(VisualOffsetNodeId(owner))?;
        finite(origin, id)
    }
}

fn visual_offset(
    memo: &mut ChainMemo<VisualOffsetNodeId, Vec2>,
    properties: &impl PropertySource,
    id: VisualOffsetNodeId,
) -> Resolved<Vec2> {
    memo.resolve(
        id,
        Vec2::ZERO,
        |id| {
            let node = properties::visual_offset(properties, id)?;
            Ok((node.offset, node.parent))
        },
        |above, id, offset| finite(above + offset, id),
    )
}

fn finite(value: Vec2, id: impl Into<GroupId>) -> Resolved<Vec2> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(ResolveError::Invalid(id.into()))
    }
}
