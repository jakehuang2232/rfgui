//! Records what every node draws, and feeds it to the frame graph's scene.

mod artifact;
mod coverage_manifest;
pub(crate) mod coverage_walk;

mod focus_ring;
mod frame_recorder;

mod localization;
mod recorder;
mod recording_context;
pub(crate) mod scene_adapter;
mod shared_sequence;

pub(crate) use artifact::{
    DrawRectOp, PaintArtifact, PaintArtifactSpaceTransition, PaintAtomicProjectionArtifactSource,
    PaintChunk, PaintChunkFrame, PaintChunkId, PaintChunkMetadata, PaintChunkRole,
    PaintContentRevision, PaintDeferredViewportSelfClipWitness, PaintNodePhase, PaintNodePlan,
    PaintOp, PaintOwnerPropertyStateSnapshot, PaintOwnerSnap, PaintOwnerSnapshot,
    PaintPayloadIdentity, PaintPropertyScope, PaintTextContentSource, PaintTextPreeditWitness,
    PaintTextSelectionSource, PaintTextSelectionWitness, PreparedImageIdentity, PreparedImageOp,
    PreparedInlineIfcDecorationDescriptor, PreparedInlineIfcDecorationOp,
    PreparedScrollbarOverlayOp, PreparedShadowOp, PreparedSvgIdentity, PreparedSvgOp,
    PreparedTextOp, RETAINED_CHILD_MASK_SLOT, RetainedChildMaskPlan, bounds_with_shadow_ink,
    preedit_glyph_identity_is_exact, preedit_underline_identity_is_exact,
};
#[cfg(test)]
pub(crate) use coverage_manifest::record_coverage_manifest;
pub(crate) use coverage_manifest::{
    CoverageRecordingMode, PaintCoverageItem, PaintCoverageManifest,
};

pub(crate) use frame_recorder::record_frame_artifact;
#[cfg(test)]
pub(crate) use frame_recorder::{
    record_surface_dag_frame_artifact, record_surface_dag_frame_artifact_cached,
};

pub(crate) use localization::{ArtifactSurfaceLocalizationError, localize_artifact_surface_op};
pub(crate) use recording_context::PaintRecordingContext;
#[cfg(test)]
pub(crate) fn canonical_manifest_matches_for_test(
    metadata: &PaintCoverageManifest,
    full: &PaintCoverageManifest,
) -> bool {
    frame_recorder::canonical_manifest_matches(metadata, full)
}
#[cfg(test)]
pub(crate) use recorder::{note_full_artifact_record, take_full_artifact_record_count};

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
pub(crate) use tests::scroll_fixtures::{
    native_scroll_forest_plan_fixture, nested_scroll_plan_fixture,
};

pub(crate) use artifact::PreparedGpuOp;
pub(crate) use artifact::{artifact_plan_in_layout_frame, metadata_plan_in_layout_frame};

pub(crate) mod work_profile;

mod recording_cache;
pub(crate) use recording_cache::RecordingCache;
