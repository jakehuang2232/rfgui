//! Focus outlines are ordinary owner-local border commands. Use the
//! owner's self paint state so ancestor clips, transforms and effects apply,
//! while the owner's own scroll offset only moves its contents.
use super::*;
use crate::style::ColorLike;
use crate::view::base_component::Rect;
use crate::view::compositor::property_tree::PropertyTreeState;
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::render_pass::draw_rect_pass::{RectPassParams, RectRenderMode};

fn decoration(
    arena: &NodeArena,
    owner: NodeKey,
    properties: PropertyTreeState,
    content_revision: PaintContentRevision,
) -> Option<(PaintChunkMetadata, DrawRectOp)> {
    let ring = arena.focus_ring(owner)?;
    let frame = arena.get(owner)?.element.box_model_snapshot();
    let width = frame.width;
    let height = frame.height;
    if !frame.should_render
        || width <= 0.
        || height <= 0.
        || ![frame.x, frame.y, width, height, frame.border_radius]
            .into_iter()
            .all(f32::is_finite)
    {
        return None;
    }
    let outset = arena.focus_ring_outset(owner);
    let (x, y) = (frame.x - outset, frame.y - outset);
    let (width, height) = (width + 2. * outset, height + 2. * outset);
    let limit = width.min(height) * 0.5;
    let thickness = f32::from(ring.width).min(limit);
    let op = DrawRectOp {
        params: RectPassParams {
            position: [x, y],
            size: [width, height],
            border_widths: [thickness; 4],
            border_radii: [[frame.border_radius.clamp(0., limit); 2]; 4],
            border_color: ring.color.to_rgba_f32(),
            opacity: 1.,
            ..Default::default()
        },
        mode: RectRenderMode::BorderOnly,
    };
    let metadata = PaintChunkMetadata {
        id: PaintChunkId {
            owner,
            scope: PaintPropertyScope::SelfPaint,
            phase: PaintNodePhase::AfterChildren,
            slot: 0,
            role: PaintChunkRole::FocusRing,
        },
        frame: PaintChunkFrame::Viewport,
        owner,
        properties,
        content_revision,
        bounds: Rect {
            x,
            y,
            width,
            height,
        },
        payload_identity: PaintPayloadIdentity::prepared_rects([&op])?,
    };
    Some((metadata, op))
}

pub(super) fn append_metadata(
    plan: &mut PaintNodePlan<PaintChunkMetadata>,
    arena: &NodeArena,
    owner: NodeKey,
    properties: PropertyTreeState,
    revision: PaintContentRevision,
) {
    if let Some((metadata, _)) = decoration(arena, owner, properties, revision) {
        plan.after_children.push(metadata);
    }
}

/// Both cold recording and materialization on a cache miss use this path.
pub(super) fn owner_artifacts(
    plan: Option<PaintNodePlan<PaintArtifact>>,
    arena: &NodeArena,
    owner: NodeKey,
    properties: PropertyTreeState,
    revision: PaintContentRevision,
) -> Option<PaintNodePlan<PaintArtifact>> {
    let mut plan = plan.unwrap_or_default();
    if let Some((meta, op)) = decoration(arena, owner, properties, revision) {
        plan.after_children.push(PaintArtifact {
            chunks: vec![PaintChunk {
                id: meta.id,
                owner,
                op_range: 0..1,
                frame: meta.frame,
                bounds: meta.bounds,
                properties,
                content_revision: revision,
                payload_identity: meta.payload_identity,
            }]
            .into(),
            ops: vec![PaintOp::DrawRect(op)].into(),
            owner_nodes: vec![PaintOwnerSnapshot {
                owner,
                parent: None,
                snap: PaintOwnerSnap::INHERIT,
                child_clip: None,
            }],
            ..Default::default()
        });
    }
    super::artifact_plan_in_layout_frame(plan, arena)
}
