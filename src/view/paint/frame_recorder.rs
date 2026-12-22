use rustc_hash::FxHashSet;

use crate::view::compositor::{PaintGenerationTracker, PropertyTrees};
use crate::view::node_arena::{NodeArena, NodeKey};

#[cfg(test)]
use super::scene_adapter::recorded_frame::RecordedFrame;
use super::{CoverageRecordingMode, PaintArtifact, PaintRecordingContext};

/// Records the frame: what every node draws. Each node in `left_out` is
/// skipped with its subtree, and so is each node found unable to paint, which
/// is added to `left_out`; the rest of the frame always records. `cache`
/// reuses what earlier frames recorded.
pub(crate) fn record_frame_artifact(
    arena: &NodeArena,
    roots: &[NodeKey],
    property_trees: &PropertyTrees,
    paint_generations: &PaintGenerationTracker,
    cache: Option<&mut super::RecordingCache>,
    left_out: &mut FxHashSet<NodeKey>,
) -> PaintArtifact {
    match cache {
        Some(cache) => record_with_cache(
            arena,
            roots,
            property_trees,
            paint_generations,
            cache,
            left_out,
        ),
        None => record_without_cache(arena, roots, property_trees, paint_generations, left_out),
    }
}

/// [`record_frame_artifact`] with nothing left out beforehand.
#[cfg(test)]
pub(crate) fn record_surface_dag_frame_artifact(
    arena: &NodeArena,
    roots: &[NodeKey],
    property_trees: &PropertyTrees,
    paint_generations: &PaintGenerationTracker,
) -> RecordedFrame {
    let artifact = record_frame_artifact(
        arena,
        roots,
        property_trees,
        paint_generations,
        None,
        &mut FxHashSet::default(),
    );
    RecordedFrame::new(artifact, property_trees)
}

/// [`record_surface_dag_frame_artifact`] reusing what `cache` recorded in
/// earlier frames.
#[cfg(test)]
pub(crate) fn record_surface_dag_frame_artifact_cached(
    arena: &NodeArena,
    roots: &[NodeKey],
    property_trees: &PropertyTrees,
    paint_generations: &PaintGenerationTracker,
    cache: &mut super::RecordingCache,
) -> RecordedFrame {
    let artifact = record_frame_artifact(
        arena,
        roots,
        property_trees,
        paint_generations,
        Some(cache),
        &mut FxHashSet::default(),
    );
    RecordedFrame::new(artifact, property_trees)
}

fn record_without_cache(
    arena: &NodeArena,
    roots: &[NodeKey],
    property_trees: &PropertyTrees,
    paint_generations: &PaintGenerationTracker,
    left_out: &mut FxHashSet<NodeKey>,
) -> PaintArtifact {
    let _profile = crate::view::paint::work_profile::scope("record_surface_dag_frame_artifact");
    let manifest = record_full_manifest(
        arena,
        roots,
        property_trees,
        paint_generations,
        None,
        left_out,
    );
    materialize_frame_artifact_with_cache(manifest, &mut super::RecordingCache::default())
}

fn record_with_cache(
    arena: &NodeArena,
    roots: &[NodeKey],
    property_trees: &PropertyTrees,
    paint_generations: &PaintGenerationTracker,
    cache: &mut super::RecordingCache,
    left_out: &mut FxHashSet<NodeKey>,
) -> PaintArtifact {
    cache.begin();
    // A metadata pass finds the owners whose commands the cache still holds;
    // when it holds them all, their recorded commands complete the frame.
    let mut preflight = super::coverage_manifest::record_cached_coverage_manifest(
        arena,
        roots,
        true,
        CoverageRecordingMode::MetadataOnly,
        property_trees,
        paint_generations,
        recording_context(),
        Some(&mut *cache),
        left_out,
    );
    let manifest = if cache.materialize(arena, &mut preflight).is_some() {
        preflight
    } else {
        record_full_manifest(
            arena,
            roots,
            property_trees,
            paint_generations,
            Some(&mut *cache),
            left_out,
        )
    };
    let artifact = materialize_frame_artifact_with_cache(manifest, cache);
    cache.finish(true);
    artifact
}

fn recording_context() -> PaintRecordingContext {
    PaintRecordingContext::default()
}

fn record_full_manifest(
    arena: &NodeArena,
    roots: &[NodeKey],
    property_trees: &PropertyTrees,
    paint_generations: &PaintGenerationTracker,
    cache: Option<&mut super::RecordingCache>,
    left_out: &mut FxHashSet<NodeKey>,
) -> super::PaintCoverageManifest {
    super::coverage_manifest::record_cached_coverage_manifest(
        arena,
        roots,
        true,
        CoverageRecordingMode::FullArtifact,
        property_trees,
        paint_generations,
        recording_context(),
        cache,
        left_out,
    )
}

fn materialize_frame_artifact_with_cache(
    mut manifest: super::PaintCoverageManifest,
    cache: &mut super::RecordingCache,
) -> PaintArtifact {
    let _profile = crate::view::paint::work_profile::scope("materialize_frame_artifact");
    // The manifest length is a safe capacity hint. Commands stay in their
    // existing immutable blocks, so no flat payload allocation/count pass is needed.
    let chunk_count = manifest.items.len();
    let mut artifact = PaintArtifact {
        chunks: super::shared_sequence::SharedSequence::with_shared_capacity(chunk_count),
        ops: super::shared_sequence::SharedSequence::with_shared_capacity(chunk_count),
        owner_nodes: std::mem::take(&mut manifest.owners),
    };
    cache.assemble_artifact_blocks(&mut manifest, &mut artifact);
    artifact
}

#[cfg(test)]
mod recording_test_support;
#[cfg(test)]
pub(crate) use recording_test_support::canonical_manifest_matches;
