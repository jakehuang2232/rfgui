use super::*;
mod span_cache;
pub(super) use span_cache::{
    Entry as RasterSpanEntry, PreviousRasterSpan, RasterSpanLookup, RasterSpanRecord,
};

/// Viewport-owned CPU products. Entries are exact-input proofs, not residency
/// witnesses: live GPU validity is checked separately every frame.
#[derive(Default)]
pub(crate) struct PlanningCache {
    pending_geometry_change: bool,
    geometry_owners: FxHashSet<NodeKey>,
    recording_observation: Option<(std::sync::Arc<()>, u64)>,
    frame_geometry_change: bool,
    spans: span_cache::SpanCache,
    geometry: Option<ArtifactSurfaceDagProgram>,
    graphs: Option<super::super::surface_dag::ArtifactSurfaceInputGraphs>,
    content: FxHashMap<super::super::PaintChunkId, ContentEntry>,
    /// Storage for the commands a content miss lands to rebuild their
    /// payload identity, kept between misses.
    landed_scratch: Vec<PaintOp>,
    pub(crate) geometry_hits: usize,
    pub(crate) graph_hits: usize,
    pub(crate) surface_structure_hits: usize,
    pub(crate) coverage_hits: usize,
    pub(crate) placement_hits: usize,
    pub(crate) content_hits: usize,
    pub(crate) content_misses: usize,
}
/// Proof that one chunk's commands, as a raster draws them before
/// translation, passed localization: as recorded, or with the owner's opacity
/// neutralized. Keyed by the recorded payload identity and that opacity;
/// where the commands land is not part of the key, so a moving chunk keeps
/// its entry.
struct ContentEntry {
    source: PaintPayloadIdentity,
    opacity: Option<u32>,
    /// The chunk as last prepared, with the translation it landed by.
    commands: super::ChunkCommands,
    seen: bool,
    span_liveness: Option<std::sync::Weak<std::sync::atomic::AtomicBool>>,
}
impl PlanningCache {
    /// Use final property observations, after layout and animation, to avoid
    /// attempting an old whole-geometry plan when a covered owner changed.
    /// This only rejects a cache candidate early: empty/omitted/stale hints
    /// still require the complete exact dependency checks below. PAINT dirty
    /// alone cannot force rasterization; equal rebuilt payloads remain reusable.
    pub(crate) fn observe_property_changes(
        &mut self,
        trees: &crate::view::compositor::PropertyTrees,
    ) {
        self.pending_geometry_change = trees
            .changes
            .iter()
            .any(|(owner, changes)| !changes.is_empty() && self.geometry_owners.contains(owner));
    }

    #[cfg(test)]
    pub(crate) fn geometry_changed_this_frame(&self) -> bool {
        self.frame_geometry_change
    }

    /// Topology causes survive layout's flag consumption. RESOURCE/PAINT
    /// alone cannot reject geometry: equal rebuilt CPU payloads remain reusable.
    pub(crate) fn observe_recording_changes(&mut self, arena: &crate::view::node_arena::NodeArena) {
        let identity = arena.mutation_identity();
        let changed = self
            .recording_observation
            .as_ref()
            .and_then(|(old, clock)| {
                std::sync::Arc::ptr_eq(old, &identity)
                    .then(|| arena.mutated_nodes_since(*clock))
                    .flatten()
            });
        self.pending_geometry_change |= self.geometry.is_some()
            && changed.is_none_or(|owners| {
                owners.iter().any(|owner| {
                    self.geometry_owners.contains(owner)
                        && arena
                            .pending_render_changes(*owner)
                            .intersects(crate::view::base_component::DirtyFlags::RECORDING_TOPOLOGY)
                })
            });
        self.recording_observation = Some((identity, arena.mutation_clock()));
    }

    pub(crate) fn begin(&mut self) {
        self.frame_geometry_change = std::mem::take(&mut self.pending_geometry_change);
        self.spans.begin();
        self.geometry_hits = 0;
        self.graph_hits = 0;
        self.surface_structure_hits = 0;
        self.coverage_hits = 0;
        self.placement_hits = 0;
        self.content_hits = 0;
        self.content_misses = 0;
        for entry in self.content.values_mut() {
            entry.seen = false;
        }
    }
    pub(crate) fn finish(&mut self, accepted: bool) {
        self.spans.finish(accepted);
        self.content.retain(|_, entry| {
            accepted
                && (entry.seen
                    || entry
                        .span_liveness
                        .as_ref()
                        .and_then(std::sync::Weak::upgrade)
                        .is_some_and(|live| live.load(std::sync::atomic::Ordering::Relaxed)))
        });
        if !accepted {
            self.geometry = None;
            self.geometry_owners.clear();
            self.recording_observation = None;
            self.graphs = None;
        }
    }
    pub(super) fn set_raster_environment(&mut self, artifact: &PaintArtifact) {
        self.spans.set_environment(artifact);
    }

    pub(super) fn geometry(
        &mut self,
        artifact: &PaintArtifact,
        placements: &ArtifactChunkPlacements,
        context: ArtifactSurfaceRasterContext,
    ) -> Option<ArtifactSurfaceDagProgram> {
        if self.frame_geometry_change {
            crate::view::paint::work_profile::count("geometry_change_work", 1);
            return None;
        }
        let previous = self.geometry.as_ref()?;
        if !geometry_matches(&previous.artifact, artifact)
            || !previous.placements.bounds_match(placements)
        {
            return None;
        }
        // Command type and fill parameters can change without moving the
        // bounds. Validate the physical projection against live commands.
        if !DirectOpacity::resolve(
            &previous.surface_dag,
            &previous.coverage,
            artifact,
            placements,
            |op, position| context.can_draw_opacity_fill(op, position),
        )
        .matches(&previous.execution_order)
        {
            return None;
        }
        self.geometry_hits += 1;
        // The caller immediately installs the current artifact. Copying the
        // previous owner/property/chunk stores only to overwrite them performs
        // another whole-scene allocation on every unchanged warm frame.
        Some(ArtifactSurfaceDagProgram {
            artifact: PaintArtifact::default(),
            placements: Default::default(),
            resolved_clips: previous.resolved_clips.clone(),
            owner_local_clips: Default::default(),
            surface_dag: previous.surface_dag.clone(),
            execution_order: previous.execution_order.clone(),
            coverage: previous.coverage.clone(),
            spatial: previous.spatial.clone(),
            host_placement: previous.host_placement.clone(),
        })
    }
    pub(super) fn coverage(
        &mut self,
        artifact: &PaintArtifact,
        dag: &SurfaceDag,
    ) -> Option<std::sync::Arc<ArtifactSurfaceCoverageForest>> {
        let previous = self.geometry.as_ref()?;
        if !coverage_inputs_match(&previous.artifact, artifact)
            || !previous.surface_dag.coverage_topology_matches(dag)
        {
            return None;
        }
        let coverage = current_clip_coverage(previous, artifact)?;
        self.coverage_hits += 1;
        Some(coverage)
    }

    /// Spatial projection inputs are the four spatial snapshot families plus
    /// the owner store whose positions it derives. The previous projection
    /// must also hold the frame of every owner of owner-local geometry.
    pub(super) fn spatial(
        &self,
        artifact: &PaintArtifact,
    ) -> Option<std::sync::Arc<super::super::ArtifactSpatialProjection>> {
        let previous = self.geometry.as_ref()?;
        let old = &previous.artifact;
        (old.owner_nodes == artifact.owner_nodes
            && old.transform_nodes == artifact.transform_nodes
            && old.layout_position_nodes == artifact.layout_position_nodes
            && old.visual_offset_nodes == artifact.visual_offset_nodes
            && old.scroll_nodes == artifact.scroll_nodes
            && previous.spatial.frames_owner_geometry(artifact))
        .then(|| previous.spatial.clone())
    }

    pub(super) fn host_placement(
        &mut self,
        artifact: &PaintArtifact,
    ) -> Option<std::sync::Arc<ArtifactSurfaceHostPlacementProjection>> {
        let previous = self.geometry.as_ref()?;
        let old = &previous.artifact;
        // Host placement consumes owner edges, their snaps and the spatial
        // graph only. Paint content, clip geometry, opacity and authored
        // transform matrices cannot invalidate an owner's snap points: they are
        // derived from layout/visual/scroll edges. Current spatial graph
        // validation still checks transforms before this lookup.
        if old.owner_nodes != artifact.owner_nodes
            || old.layout_position_nodes != artifact.layout_position_nodes
            || old.visual_offset_nodes != artifact.visual_offset_nodes
            || old.scroll_nodes != artifact.scroll_nodes
        {
            return None;
        }
        self.placement_hits += 1;
        Some(previous.host_placement.clone())
    }

    pub(super) fn graphs(
        &mut self,
        artifact: &PaintArtifact,
    ) -> Result<Option<super::super::surface_dag::ArtifactSurfaceInputGraphs>, TransitionError>
    {
        let Some(previous) = self.geometry.as_ref() else {
            return Ok(None);
        };
        let Some(graphs) = self.graphs.as_ref() else {
            return Ok(None);
        };
        let old = &previous.artifact;
        // Parent graphs retain identities and edges, not numeric geometry.
        // Current values still pass the same validators as graph construction.
        // Reference-scroll edges and chunk order also remain part of the key:
        // the owner graph stores first-chunk and scene-root indices.
        if old.owner_nodes != artifact.owner_nodes
            || old.owner_property_states != artifact.owner_property_states
            || old.clip_nodes.len() != artifact.clip_nodes.len()
            || !old
                .clip_nodes
                .iter()
                .zip(&artifact.clip_nodes)
                .all(|(a, b)| a.id == b.id && a.owner == b.owner && a.parent == b.parent)
            || old.layout_position_nodes.len() != artifact.layout_position_nodes.len()
            || !old
                .layout_position_nodes
                .iter()
                .zip(&artifact.layout_position_nodes)
                .all(|(a, b)| {
                    a.id == b.id
                        && a.owner == b.owner
                        && a.reference == b.reference
                        && a.reference_scroll == b.reference_scroll
                })
            || old.visual_offset_nodes.len() != artifact.visual_offset_nodes.len()
            || !old
                .visual_offset_nodes
                .iter()
                .zip(&artifact.visual_offset_nodes)
                .all(|(a, b)| a.id == b.id && a.owner == b.owner && a.parent == b.parent)
            || old.scroll_nodes.len() != artifact.scroll_nodes.len()
            || !old
                .scroll_nodes
                .iter()
                .zip(&artifact.scroll_nodes)
                .all(|(a, b)| a.id == b.id && a.owner == b.owner && a.parent == b.parent)
            || old.transform_nodes.len() != artifact.transform_nodes.len()
            || !old
                .transform_nodes
                .iter()
                .zip(&artifact.transform_nodes)
                .all(|(a, b)| a.id == b.id && a.owner == b.owner && a.parent == b.parent)
            || old.effect_nodes.len() != artifact.effect_nodes.len()
            || !old
                .effect_nodes
                .iter()
                .zip(&artifact.effect_nodes)
                .all(|(a, b)| a.id == b.id && a.owner == b.owner && a.parent == b.parent)
            || old.chunks.len() != artifact.chunks.len()
            || !old.chunks.equivalent_with(&artifact.chunks, |a, b| {
                a.id == b.id && a.owner == b.owner && a.properties == b.properties
            })
        {
            return Ok(None);
        }
        super::super::PropertySnapshotGraph::validate_changed_snapshot_values(artifact)?;
        self.graph_hits += 1;
        Ok(Some(graphs.clone()))
    }

    pub(super) fn remember_graphs(
        &mut self,
        graphs: super::super::surface_dag::ArtifactSurfaceInputGraphs,
    ) {
        self.graphs = Some(graphs);
    }

    /// Call only after `graphs` accepted this artifact's complete current
    /// graph edges and validated every current numeric snapshot. That proof
    /// plus the coverage inputs covers all candidate/request/classifier inputs,
    /// including scroll mask scheduling and all six property dimensions.
    pub(super) fn surface_structure(
        &mut self,
        artifact: &PaintArtifact,
        spatial: &super::super::ArtifactSpatialProjection,
    ) -> Result<Option<(SurfaceDag, std::sync::Arc<ArtifactSurfaceCoverageForest>)>, SurfaceDagError>
    {
        let Some(previous) = &self.geometry else {
            return Ok(None);
        };
        // `graphs` already compared owner order/stable IDs, all property
        // endpoints/parent edges, and chunk IDs/owners/property states. Clip
        // relations (rebasing) and operation offsets (command cursor/mask
        // schedule) remain additional structural inputs. Clip scissors only
        // flow into coverage as copied values and are refreshed below.
        if !clip_topology_matches(&previous.artifact.clip_nodes, &artifact.clip_nodes)
            || !previous
                .artifact
                .chunks
                .equivalent_with(&artifact.chunks, |old, now| old.op_range == now.op_range)
        {
            return Ok(None);
        }
        let Some(coverage) = current_clip_coverage(previous, artifact) else {
            return Ok(None);
        };
        let dag = previous
            .surface_dag
            .refresh_boundary_transfers(artifact, spatial)?;
        self.surface_structure_hits += 1;
        self.coverage_hits += 1;
        crate::view::paint::work_profile::count("surface_structure_replays", 1);
        Ok(Some((dag, coverage)))
    }

    pub(super) fn remember_geometry(&mut self, program: &ArtifactSurfaceDagProgram) {
        if self
            .geometry
            .as_ref()
            .is_none_or(|old| old.artifact.owner_nodes != program.artifact.owner_nodes)
        {
            self.geometry_owners = program
                .artifact
                .owner_nodes
                .iter()
                .map(|owner| owner.owner)
                .collect();
        }
        // Geometry depends on chunk ids/order/ranges/placed bounds/property
        // endpoints and all property stores. Direct drawing is checked against current
        // payloads separately before the execution order can be reused.
        // Retain immutable chunk metadata blocks without copying unchanged
        // chunks. Commands are not retained here.
        // Exhaustive destructuring makes adding an artifact field a review
        // obligation here: it must either join this key or be explicitly
        // justified as payload-only after current-input validation.
        let PaintArtifact {
            chunks: _,
            ops: _,
            clip_nodes: _,
            effect_nodes: _,
            transform_nodes: _,
            layout_position_nodes: _,
            visual_offset_nodes: _,
            scroll_nodes: _,
            owner_nodes: _,
            owner_property_states: _,
        } = &program.artifact;
        let mut shape = PaintArtifact {
            chunks: program.artifact.chunks.clone(),
            clip_nodes: program.artifact.clip_nodes.clone(),
            effect_nodes: program.artifact.effect_nodes.clone(),
            transform_nodes: program.artifact.transform_nodes.clone(),
            layout_position_nodes: program.artifact.layout_position_nodes.clone(),
            visual_offset_nodes: program.artifact.visual_offset_nodes.clone(),
            scroll_nodes: program.artifact.scroll_nodes.clone(),
            owner_nodes: program.artifact.owner_nodes.clone(),
            owner_property_states: program.artifact.owner_property_states.clone(),
            ..Default::default()
        };
        // Operation count is represented by contiguous chunk ranges; the
        // current artifact's range validity is checked before lookup.
        shape.ops.clear();
        self.geometry = Some(ArtifactSurfaceDagProgram {
            artifact: shape,
            placements: program.placements.clone(),
            resolved_clips: program.resolved_clips.clone(),
            owner_local_clips: Default::default(),
            surface_dag: program.surface_dag.clone(),
            execution_order: program.execution_order.clone(),
            coverage: program.coverage.clone(),
            spatial: program.spatial.clone(),
            host_placement: program.host_placement.clone(),
        });
    }
    /// What an earlier frame proved about the commands of `chunk` with
    /// `opacity` neutralized: they passed localization and the payload
    /// rebuild then. Landing by the same `translation` again, the chunk is
    /// what that frame prepared; otherwise only where the commands land now
    /// remains to check.
    pub(super) fn chunk_content(
        &mut self,
        chunk: &super::super::PaintChunk,
        opacity: Option<u32>,
        translation: super::ChunkTranslation,
    ) -> Option<ChunkContent> {
        let hit = self
            .content
            .get_mut(&chunk.id)
            .filter(|entry| entry.opacity == opacity && entry.source == chunk.payload_identity);
        if let Some(entry) = hit {
            entry.seen = true;
            self.content_hits += 1;
            Some(if entry.commands.translation() == translation {
                ChunkContent::Prepared(entry.commands.clone())
            } else {
                ChunkContent::Proven(opacity.map(|_| entry.commands.content().clone()))
            })
        } else {
            self.content_misses += 1;
            None
        }
    }
    /// After a [`ChunkContent::Proven`] hit for `chunk`: the chunk as
    /// prepared now.
    pub(super) fn update_chunk_content(
        &mut self,
        chunk: &super::super::PaintChunk,
        commands: &super::ChunkCommands,
    ) {
        if let Some(entry) = self.content.get_mut(&chunk.id) {
            entry.commands = commands.clone();
        }
    }
    /// Empty storage for landed commands; hand it back with
    /// [`Self::return_landed_scratch`].
    pub(super) fn take_landed_scratch(&mut self) -> Vec<PaintOp> {
        std::mem::take(&mut self.landed_scratch)
    }

    pub(super) fn return_landed_scratch(&mut self, mut ops: Vec<PaintOp>) {
        ops.clear();
        self.landed_scratch = ops;
    }

    pub(super) fn remember_chunk_content(
        &mut self,
        chunk: &super::super::PaintChunk,
        opacity: Option<u32>,
        commands: &super::ChunkCommands,
    ) {
        if chunk.payload_identity == PaintPayloadIdentity::None {
            return;
        }
        self.content.insert(
            chunk.id,
            ContentEntry {
                source: chunk.payload_identity.clone(),
                opacity,
                commands: commands.clone(),
                seen: true,
                span_liveness: None,
            },
        );
    }
}
/// A chunk content cache hit.
pub(super) enum ChunkContent {
    /// The chunk as an earlier frame prepared it, landing where it lands now.
    Prepared(super::ChunkCommands),
    /// Commands proven before, landing elsewhere now: the neutralized copy,
    /// or `None` to take them from the current recording.
    Proven(Option<super::ChunkOps>),
}

/// Clip relations without scissor values. Every relation-derived product
/// (resolved chains, rebasing, coverage membership) reads only these fields;
/// a current generation must still be live, as full validation requires.
fn clip_topology_matches(a: &[ClipNodeSnapshot], b: &[ClipNodeSnapshot]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.id == b.id
                && a.owner == b.owner
                && a.parent == b.parent
                && a.behavior == b.behavior
                && b.generation != 0
        })
}

/// The cached coverage forest with this artifact's clip values. Coverage
/// copies clip snapshots but never branches on their scissors, so refreshing
/// the copies equals a fresh derivation under matching clip topology.
fn current_clip_coverage(
    previous: &ArtifactSurfaceDagProgram,
    artifact: &PaintArtifact,
) -> Option<std::sync::Arc<ArtifactSurfaceCoverageForest>> {
    if previous.artifact.clip_nodes == artifact.clip_nodes {
        return Some(previous.coverage.clone());
    }
    previous
        .coverage
        .with_clip_values(&artifact.clip_nodes)
        .map(std::sync::Arc::new)
}

fn geometry_matches(a: &PaintArtifact, b: &PaintArtifact) -> bool {
    a.clip_nodes == b.clip_nodes
        && a.effect_nodes == b.effect_nodes
        && a.transform_nodes == b.transform_nodes
        && a.layout_position_nodes == b.layout_position_nodes
        && a.visual_offset_nodes == b.visual_offset_nodes
        && a.scroll_nodes == b.scroll_nodes
        && a.owner_nodes == b.owner_nodes
        && a.owner_property_states == b.owner_property_states
        && a.chunks.len() == b.chunks.len()
        && a.chunks.equivalent_with(&b.chunks, |a, b| {
            a.id == b.id
                && a.owner == b.owner
                && a.op_range == b.op_range
                && a.properties == b.properties
        })
}

/// Coverage stores chunk ranges, localized property ids, receiver edges and
/// complete local clip snapshots, whose scissor values are refreshed on reuse
/// (`current_clip_coverage`). Numeric transforms and opacity are consumed
/// by the freshly reconstructed DAG/materialization and raster/composite plan,
/// not by coverage membership. Current artifact validation and transition
/// classification still precede this lookup.
fn coverage_inputs_match(a: &PaintArtifact, b: &PaintArtifact) -> bool {
    // walk_artifact_surface_path reads property membership and clip chains.
    // Layout/visual values are not membership inputs. Scroll numeric geometry
    // affects current transfer/raster preparation, while its parent links and
    // mask chunk schedule determine coverage. The current reconstructed DAG
    // is compared separately before any cached forest is returned.
    clip_topology_matches(&a.clip_nodes, &b.clip_nodes)
        && a.scroll_nodes.len() == b.scroll_nodes.len()
        && a.scroll_nodes
            .iter()
            .zip(&b.scroll_nodes)
            .all(|(a, b)| a.id == b.id && a.owner == b.owner && a.parent == b.parent)
        && a.owner_nodes == b.owner_nodes
        && a.owner_property_states == b.owner_property_states
        && a.transform_nodes.len() == b.transform_nodes.len()
        && a.transform_nodes
            .iter()
            .zip(&b.transform_nodes)
            .all(|(a, b)| a.id == b.id && a.owner == b.owner && a.parent == b.parent)
        && a.effect_nodes.len() == b.effect_nodes.len()
        && a.effect_nodes
            .iter()
            .zip(&b.effect_nodes)
            .all(|(a, b)| a.id == b.id && a.owner == b.owner && a.parent == b.parent)
        && a.chunks.len() == b.chunks.len()
        && a.chunks.equivalent_with(&b.chunks, |a, b| {
            a.id == b.id
                && a.owner == b.owner
                && a.op_range == b.op_range
                && a.properties == b.properties
        })
}
