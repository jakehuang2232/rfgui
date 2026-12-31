//! Records what every node draws into the frame graph's scene.

mod artifact;
mod backdrop;
pub(crate) mod coverage_walk;

mod focus_ring;
mod late_viewport_clip;

mod localization;
mod recorder;
mod recording_context;
pub(crate) mod scene_recorder;
mod scrollbar;

pub(crate) use artifact::{
    DrawRectOp, PaintArtifactSpaceTransition, PaintAtomicProjectionArtifactSource, PaintChunkFrame,
    PaintChunkId, PaintChunkMetadata, PaintChunkRole, PaintContentRevision,
    PaintDeferredViewportSelfClipWitness, PaintNodePhase, PaintNodePlan, PaintOp,
    PaintPayloadIdentity, PaintPropertyScope, PaintTextContentSource, PaintTextPreeditWitness,
    PaintTextSelectionSource, PaintTextSelectionWitness, PreparedImageIdentity, PreparedImageOp,
    PreparedInlineIfcDecorationDescriptor, PreparedInlineIfcDecorationOp, PreparedShadowOp,
    PreparedSvgIdentity, PreparedSvgOp, PreparedTextOp, RecordedChunk, RetainedChildMaskPlan,
    bounds_with_shadow_ink, box_paint_ops, preedit_glyph_identity_is_exact,
    preedit_underline_identity_is_exact,
};

pub(crate) use localization::localize_artifact_surface_op;
#[cfg(test)]
pub(crate) use recorder::{note_full_artifact_record, take_full_artifact_record_count};
pub(crate) use recording_context::PaintRecordingContext;
#[cfg(test)]
pub(crate) use scene_recorder::recorded_frame::{
    PaintChunk, PaintOwnerSnapshot, RecordedFrame, record_surface_dag_frame_artifact,
    record_surface_dag_frame_artifact_cached, record_with_checked_metadata,
};
pub(crate) use scrollbar::scrollbar_rects;

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
pub(crate) use tests::scroll_fixtures::{
    native_scroll_forest_plan_fixture, nested_scroll_plan_fixture,
};

pub(crate) use artifact::PreparedGpuOp;
pub(crate) use artifact::{artifact_plan_in_layout_frame, metadata_plan_in_layout_frame};
pub(crate) use backdrop::{PreparedBackdropIdentity, PreparedBackdropOp};

pub(crate) mod work_profile;
