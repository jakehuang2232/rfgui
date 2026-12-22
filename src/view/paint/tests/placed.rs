//! Recordings as they land in the viewport.

use super::*;
use crate::view::frame_graph::scene::groups::{GroupRefs, SegmentFrame, SnapNodeId};
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::paint::scene_adapter::SceneAdapter;
use crate::view::paint::scene_adapter::recorded_frame::{ArtifactProperties, RecordedFrame};

/// `artifact` with every chunk and its commands moved into the viewport, onto
/// the pixels of `scale_factor`. Nothing is left to move after that.
pub(crate) fn with_placed_chunks(mut artifact: RecordedFrame, scale_factor: f32) -> RecordedFrame {
    let mut adapter = SceneAdapter::default();
    let properties = ArtifactProperties::new(&artifact);
    adapter.update(&artifact, &properties);
    let mut resolver = Resolver::new(&properties, adapter.scene().snap_chain(), scale_factor);
    let mut ops: Vec<_> = artifact.ops.iter().cloned().collect();
    for chunk in artifact.chunks.iter_mut() {
        let frame = match chunk.frame {
            PaintChunkFrame::Layout => SegmentFrame::Layout,
            PaintChunkFrame::Viewport => SegmentFrame::Viewport,
        };
        let groups = GroupRefs::new(chunk.properties, frame, Some(SnapNodeId(chunk.owner)));
        let placement = resolver.placement(&groups).expect("chunks have a place");
        let ops = &mut ops[chunk.op_range.clone()];
        for delta in [placement.origin, placement.snap].into_iter().flatten() {
            for op in ops.iter_mut() {
                *op = localize_artifact_surface_op(op, delta).expect("commands move");
            }
        }
        if chunk.payload_identity != PaintPayloadIdentity::None {
            let identity = chunk.payload_identity.rebuild_from_localized_ops(ops);
            chunk.payload_identity = identity.expect("moved commands have an identity");
        }
        let Rect {
            x,
            y,
            width,
            height,
        } = chunk.bounds;
        let bounds = placement.apply([x, y, width, height]);
        let [x, y, width, height] = bounds.expect("bounds move");
        chunk.frame = PaintChunkFrame::Viewport;
        chunk.bounds = Rect {
            x,
            y,
            width,
            height,
        };
    }
    artifact.ops = ops.into();
    for owner in &mut artifact.owner_nodes {
        owner.snap = PaintOwnerSnap::INHERIT;
    }
    artifact
}
