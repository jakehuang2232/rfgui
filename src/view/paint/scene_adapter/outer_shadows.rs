//! The outer shadows of a clipped element, which its own clip leaves alone.

use crate::view::compositor::property_tree::{
    ClipBehavior, ClipNodeId, ClipNodeRole, ClipNodeSnapshot, PropertyTreeState,
};
use crate::view::paint::{
    PaintArtifact, PaintChunk, PaintChunkRole, PaintNodePhase, PaintOp, PaintOwnerSnapshot,
    PaintPayloadIdentity, PaintPropertyScope,
};

/// How many outer shadows start `chunk` when its owner replaces the clip above
/// it with one of its own. The shadows draw with the clip above, and the rest
/// with the new one. Only a lone element with exactly that one clip counts.
pub(super) fn exact_self_clip_shadow_prefix_len(
    artifact: &PaintArtifact,
    chunk: &PaintChunk,
) -> Option<usize> {
    if artifact.chunks.len() != 1
        || artifact.chunks.first()?.id != chunk.id
        || !matches!(
            artifact.owner_nodes.as_slice(),
            [PaintOwnerSnapshot {
                owner,
                parent: None,
                ..
            }] if *owner == chunk.owner
        )
        || !artifact.effect_nodes.is_empty()
        || chunk.id.scope != PaintPropertyScope::SelfPaint
        || chunk.id.phase != PaintNodePhase::BeforeChildren
        || chunk.id.slot != 0
    {
        return None;
    }

    let self_clip = ClipNodeId {
        owner: chunk.owner,
        role: ClipNodeRole::SelfClip,
    };
    let [clip] = artifact.clip_nodes.as_slice() else {
        return None;
    };
    if *clip
        != (ClipNodeSnapshot {
            id: self_clip,
            owner: chunk.owner,
            parent: None,
            geometry: clip.geometry,
            behavior: ClipBehavior::Replace,
            mask_scope: clip.mask_scope,
            generation: clip.generation,
        })
        || clip.generation == 0
        || !chunk.properties.legacy_boundary_eq(PropertyTreeState {
            clip: Some(self_clip),
            ..Default::default()
        })
    {
        return None;
    }

    let shadow_count = match (&chunk.id.role, &chunk.payload_identity) {
        (PaintChunkRole::SelfDecoration, PaintPayloadIdentity::PreparedShadows(shadows, _))
        | (PaintChunkRole::ImageContent, PaintPayloadIdentity::ImageWithShadows(_, shadows, _))
        | (PaintChunkRole::SvgContent, PaintPayloadIdentity::SvgWithShadows(_, shadows, _)) => {
            shadows.len()
        }
        _ => return None,
    };
    if shadow_count == 0 {
        return None;
    }
    let ops = artifact.ops.get(chunk.op_range.clone())?;
    if ops.len() < shadow_count
        || !ops[..shadow_count]
            .iter()
            .all(|op| matches!(op, PaintOp::PreparedShadow(_)))
        || ops[shadow_count..]
            .iter()
            .any(|op| matches!(op, PaintOp::PreparedShadow(_)))
    {
        return None;
    }
    Some(shadow_count)
}
