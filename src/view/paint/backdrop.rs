//! What an element does to the picture behind it is a chunk of its own, before
//! everything else the element draws.
use super::*;
use crate::style::BackdropLook;
use crate::view::base_component::Rect;
use crate::view::compositor::property_tree::PropertyTreeState;
use crate::view::node_arena::{NodeArena, NodeKey};
use std::sync::Arc;

/// Draws what the target holds so far once more, changed, into a rounded
/// rectangle.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreparedBackdropOp {
    pub(crate) bounds: Rect,
    /// Top left, top right, bottom right, bottom left. They fit into `bounds`.
    pub(crate) radii: [f32; 4],
    pub(crate) look: Arc<BackdropLook>,
}

impl PreparedBackdropOp {
    /// `None` if there is nothing to draw into.
    pub(crate) fn new(bounds: Rect, radii: [f32; 4], look: Arc<BackdropLook>) -> Option<Self> {
        let Rect {
            x,
            y,
            width,
            height,
        } = bounds;
        let mut numbers = [x, y, width, height].into_iter().chain(radii);
        let is_drawable = numbers.all(f32::is_finite) && width > 0.0 && height > 0.0;
        is_drawable.then_some(Self {
            bounds,
            radii,
            look,
        })
    }

    pub(super) fn identity(&self) -> PreparedBackdropIdentity {
        let Rect {
            x,
            y,
            width,
            height,
        } = self.bounds;
        PreparedBackdropIdentity {
            position_bits: [x, y].map(f32::to_bits),
            size_bits: [width, height].map(f32::to_bits),
            radii_bits: self.radii.map(f32::to_bits),
            look: self.look.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreparedBackdropIdentity {
    pub(super) position_bits: [u32; 2],
    pub(super) size_bits: [u32; 2],
    pub(super) radii_bits: [u32; 4],
    pub(super) look: Arc<BackdropLook>,
}

fn chunk(
    arena: &NodeArena,
    owner: NodeKey,
    properties: PropertyTreeState,
    content_revision: PaintContentRevision,
) -> Option<RecordedChunk> {
    let ops = arena.get(owner)?.element.prepared_backdrops();
    let bounds = ops.iter().map(|op| op.bounds).reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Rect {
            x,
            y,
            width: (a.x + a.width).max(b.x + b.width) - x,
            height: (a.y + a.height).max(b.y + b.height) - y,
        }
    })?;
    let metadata = PaintChunkMetadata {
        id: PaintChunkId {
            owner,
            scope: PaintPropertyScope::SelfPaint,
            phase: PaintNodePhase::BeforeChildren,
            slot: 0,
            role: PaintChunkRole::Backdrop,
        },
        frame: PaintChunkFrame::Viewport,
        owner,
        properties,
        content_revision,
        bounds,
        payload_identity: PaintPayloadIdentity::Backdrops(
            ops.iter().map(PreparedBackdropOp::identity).collect(),
        ),
    };
    let ops = ops.into_iter().map(PaintOp::Backdrop).collect();
    Some(RecordedChunk { metadata, ops })
}

pub(super) fn insert_metadata(
    plan: &mut PaintNodePlan<PaintChunkMetadata>,
    arena: &NodeArena,
    owner: NodeKey,
    properties: PropertyTreeState,
    revision: PaintContentRevision,
) {
    if let Some(chunk) = chunk(arena, owner, properties, revision) {
        plan.before_children.insert(0, chunk.metadata);
    }
}

pub(super) fn insert_artifact(
    plan: Option<PaintNodePlan<RecordedChunk>>,
    arena: &NodeArena,
    owner: NodeKey,
    properties: PropertyTreeState,
    revision: PaintContentRevision,
) -> Option<PaintNodePlan<RecordedChunk>> {
    let Some(chunk) = chunk(arena, owner, properties, revision) else {
        return plan;
    };
    let mut plan = plan.unwrap_or_default();
    plan.before_children.insert(0, chunk);
    Some(plan)
}
