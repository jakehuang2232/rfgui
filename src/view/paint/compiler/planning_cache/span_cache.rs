use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type PaintChunk = super::super::super::PaintChunk;
type PaintChunkId = super::super::super::PaintChunkId;

#[derive(Default)]
pub(super) struct SpanCache {
    environment: Option<Arc<Environment>>,
    /// By target and the span's place among that target's steps, so a span
    /// whose chunks changed still finds what it was.
    entries: FxHashMap<(ArtifactSurfaceRasterTargetId, usize), Entry>,
    pub(super) hits: usize,
    shadow_prefix: Option<(PaintChunkId, usize)>,
}
struct Environment {
    owners: Vec<PaintOwnerSnapshot>,
    clips: Vec<ClipNodeSnapshot>,
    owner_index: FxHashMap<NodeKey, PaintOwnerSnapshot>,
    clip_index: FxHashMap<ClipNodeId, ClipNodeSnapshot>,
}
/// A span as an earlier frame prepared it, and what it was prepared from.
pub(in super::super) struct Entry {
    environment: Arc<Environment>,
    global_clips: Vec<ClipNodeSnapshot>,
    shadow_prefix: Option<(PaintChunkId, usize)>,
    boundary: Option<NodeKey>,
    origin: Option<ArtifactSurfaceRasterOriginProjection>,
    effect: Option<EffectNodeSnapshot>,
    incoming_scissor: Option<[u32; 4]>,
    /// The recorded chunks, one run per recorder block.
    pub(in super::super) runs: super::super::super::shared_sequence::SequenceSnapshot<PaintChunk>,
    /// Where each run starts in the span.
    run_starts: Vec<usize>,
    /// Each run's opaque order count.
    pub(in super::super) run_opaque: Vec<u32>,
    pub(in super::super) states: Vec<PropertyTreeState>,
    /// Where intake placed every chunk of the artifact; the span's chunks
    /// start at `placement_start`.
    pub(in super::super) placements: ArtifactChunkPlacements,
    pub(in super::super) placement_start: usize,
    placement: PlacementProof,
    /// The span as prepared; every run's chunks lie in one storage.
    pub(in super::super) prepared: PreparedArtifactSurfaceRasterSpan,
    seen: bool,
    // Liveness only: this cannot certify input equality or GPU residency.
    content_liveness: Arc<AtomicBool>,
}
/// The previous frame's span at the same place, when its span-wide inputs
/// allow keeping any of it.
pub(in super::super) struct PreviousRasterSpan {
    pub(in super::super) entry: Entry,
    /// Every clip a chunk of the span resolved through is unchanged.
    pub(in super::super) clips_match: bool,
    /// Every chunk's span delta is unchanged.
    pub(in super::super) deltas_match: bool,
    /// Every chunk's property state is unchanged, place by place.
    pub(in super::super) states_match: bool,
}
impl PreviousRasterSpan {
    pub(in super::super) fn run_start(&self, run: usize) -> usize {
        self.entry.run_starts[run]
    }
    /// The run holding the previous span's chunk at `index`, and its place
    /// in that run.
    pub(in super::super) fn chunk_at(&self, index: usize) -> Option<(usize, usize)> {
        if index >= self.entry.states.len() {
            return None;
        }
        let run = self
            .entry
            .run_starts
            .partition_point(|start| *start <= index)
            - 1;
        Some((run, index - self.entry.run_starts[run]))
    }
    /// The previous span's chunks, in order.
    pub(in super::super) fn old_chunks(&self) -> impl Iterator<Item = &PaintChunk> {
        self.entry.chunks()
    }
    /// Each previous chunk's index in the previous span, by id.
    pub(in super::super) fn chunk_ids(&self) -> FxHashMap<PaintChunkId, usize> {
        self.entry
            .runs
            .blocks()
            .iter()
            .flat_map(|(block, range)| &block[range.clone()])
            .enumerate()
            .map(|(index, chunk)| (chunk.id, index))
            .collect()
    }
}
/// What the span cache holds for a span about to be prepared.
pub(in super::super) enum RasterSpanLookup {
    /// The previous span, unchanged.
    Kept(PreparedArtifactSurfaceRasterSpan),
    /// The previous span, to patch.
    Previous(PreviousRasterSpan),
    Missing,
}
/// What a newly prepared span keeps for the next frame.
pub(in super::super) struct RasterSpanRecord {
    pub(in super::super) previous: Option<PreviousRasterSpan>,
    pub(in super::super) runs: super::super::super::shared_sequence::SequenceSnapshot<PaintChunk>,
    pub(in super::super) run_opaque: Vec<u32>,
    pub(in super::super) placements: ArtifactChunkPlacements,
    pub(in super::super) placement_start: usize,
    pub(in super::super) prepared: PreparedArtifactSurfaceRasterSpan,
    /// Chunks prepared from scratch, whose content entries this span now
    /// keeps alive.
    pub(in super::super) fresh_ids: Vec<PaintChunkId>,
    /// Chunks of the previous span that this one no longer holds.
    pub(in super::super) dropped_ids: Vec<PaintChunkId>,
}
// Surface translation has only two owner roles (boundary and descendant),
// each a function of the span-wide inputs compared before this proof. Equal
// complete placement inputs prove every delta without recomputing it per
// chunk. Scene-root placement can share its exact resolved immutable owner
// map, and a zero host offset moves no owner.
#[derive(Clone)]
enum PlacementProof {
    Surface([u32; 2], [u32; 2]),
    SceneRoot(ResolvedArtifactSurfaceHostPlacement),
}
impl PlacementProof {
    fn observe(placement: ArtifactSurfaceSpanPlacement<'_>) -> Self {
        match placement {
            ArtifactSurfaceSpanPlacement::Surface {
                base_delta,
                root_delta,
                ..
            } => Self::Surface(base_delta.map(f32::to_bits), root_delta.map(f32::to_bits)),
            ArtifactSurfaceSpanPlacement::SceneRoot(host) => Self::SceneRoot(host.clone()),
        }
    }
    fn matches(&self, placement: ArtifactSurfaceSpanPlacement<'_>) -> bool {
        match (self, placement) {
            (
                Self::Surface(base, root),
                ArtifactSurfaceSpanPlacement::Surface {
                    base_delta,
                    root_delta,
                    ..
                },
            ) => *base == base_delta.map(f32::to_bits) && *root == root_delta.map(f32::to_bits),
            // Intake placed every chunk through its owner's snap, so each
            // chunk owner has a host delta, which a zero host makes zero.
            (Self::SceneRoot(old), ArtifactSurfaceSpanPlacement::SceneRoot(now)) => {
                Arc::ptr_eq(&old.host_delta_bits, &now.host_delta_bits)
                    || (old.zero_host && now.zero_host)
            }
            _ => false,
        }
    }
}
impl Entry {
    /// The span's chunks, in order.
    pub(in super::super) fn chunks(&self) -> impl Iterator<Item = &PaintChunk> {
        self.runs
            .blocks()
            .iter()
            .flat_map(|(block, range)| &block[range.clone()])
    }

    fn owners_match(&self, current: &Environment) -> bool {
        // A span stops owner closure at its own boundary. Its parent's edge
        // and unrelated owners do not participate in this raster program.
        // Current complete graph validation precedes this dependency check.
        self.prepared.owner_topology.iter().all(|expected| {
            current
                .owner_index
                .get(&expected.owner)
                .is_some_and(|actual| {
                    self.boundary == Some(expected.owner) || actual.parent == expected.parent
                })
        })
    }

    fn clips_match(&self, current: &Environment) -> bool {
        self.global_clips
            .iter()
            .all(|expected| current.clip_index.get(&expected.id) == Some(expected))
    }
}

fn global_clip_dependencies(
    environment: &Environment,
    span: &ArtifactSurfaceCoverageSpan,
) -> Option<Vec<ClipNodeSnapshot>> {
    let local = span
        .local_clips()
        .iter()
        .map(|clip| (clip.id, clip))
        .collect::<FxHashMap<_, _>>();
    let mut result = Vec::new();
    let mut visited = FxHashSet::default();
    for state in span.localized_states() {
        let mut cursor = state.clip;
        while let Some(id) = cursor {
            if !visited.insert(id) {
                break;
            }
            let snapshot = if let Some(snapshot) = local.get(&id) {
                **snapshot
            } else {
                let snapshot = *environment.clip_index.get(&id)?;
                result.push(snapshot);
                snapshot
            };
            cursor = snapshot.parent;
        }
    }
    // The complete resolver already checked termination while preparing this
    // span. Here repeated nodes only avoid storing duplicate dependencies.
    Some(result)
}

impl SpanCache {
    pub(super) fn begin(&mut self) {
        self.hits = 0;
        for entry in self.entries.values_mut() {
            entry.seen = false;
            entry.content_liveness.store(false, Ordering::Relaxed);
        }
    }
    pub(super) fn finish(&mut self, accepted: bool) {
        self.entries.retain(|_, entry| accepted && entry.seen);
        if !accepted {
            self.environment = None;
        }
    }
    pub(super) fn set_environment(&mut self, artifact: &PaintArtifact) {
        // This exceptional grammar also depends on whole-artifact cardinality,
        // effect presence and op kinds. It is observed even when owner/clip
        // stores are unchanged, rather than hidden behind the environment key.
        self.shadow_prefix = artifact.chunks.first().and_then(|chunk| {
            exact_self_clip_shadow_prefix_len(artifact, chunk).map(|count| (chunk.id, count))
        });
        if self.environment.as_ref().is_some_and(|old| {
            old.owners == artifact.owner_nodes && old.clips == artifact.clip_nodes
        }) {
            return;
        }
        self.environment = Some(Arc::new(Environment {
            owners: artifact.owner_nodes.clone(),
            clips: artifact.clip_nodes.clone(),
            owner_index: artifact.owner_nodes.iter().map(|n| (n.owner, *n)).collect(),
            clip_index: artifact.clip_nodes.iter().map(|n| (n.id, *n)).collect(),
        }));
    }
}
impl PlanningCache {
    /// The span prepared last at this place: kept as it is when `whole`
    /// says its chunks are unchanged too, otherwise taken for patching when
    /// its span-wide inputs allow keeping any of it.
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn previous_raster_span(
        &mut self,
        target: ArtifactSurfaceRasterTargetId,
        ordinal: usize,
        span: &ArtifactSurfaceCoverageSpan,
        placement: ArtifactSurfaceSpanPlacement<'_>,
        effect: Option<EffectNodeSnapshot>,
        incoming_scissor: Option<[u32; 4]>,
        whole: impl FnOnce(&Entry) -> bool,
    ) -> RasterSpanLookup {
        let Some(environment) = self.spans.environment.clone() else {
            return RasterSpanLookup::Missing;
        };
        let Some(entry) = self.spans.entries.get_mut(&(target, ordinal)) else {
            return RasterSpanLookup::Missing;
        };
        let same_environment = Arc::ptr_eq(&entry.environment, &environment);
        if entry.shadow_prefix != self.spans.shadow_prefix
            || (!same_environment && !entry.owners_match(&environment))
            || entry.prepared.local_clips != placement.local_clips()
            || entry.boundary != placement.boundary_root()
            || entry.origin != placement.raster_origin()
            || entry.effect != effect
            || entry.incoming_scissor != incoming_scissor
        {
            self.spans.entries.remove(&(target, ordinal));
            return RasterSpanLookup::Missing;
        }
        let clips_match = same_environment || entry.clips_match(&environment);
        let deltas_match = entry.placement.matches(placement);
        let states_match = entry.states == span.localized_states();
        if clips_match && deltas_match && states_match && whole(entry) {
            entry.placement = PlacementProof::observe(placement);
            entry.environment = environment;
            entry.seen = true;
            self.spans.hits += 1;
            // One frame-liveness update preserves this span's per-chunk
            // fallback entries. A warm span need not look each one up just
            // to mark it live.
            entry.content_liveness.store(true, Ordering::Relaxed);
            return RasterSpanLookup::Kept(entry.prepared.clone());
        }
        let Some(entry) = self.spans.entries.remove(&(target, ordinal)) else {
            return RasterSpanLookup::Missing;
        };
        RasterSpanLookup::Previous(PreviousRasterSpan {
            entry,
            clips_match,
            deltas_match,
            states_match,
        })
    }

    /// Puts back a previous span that this frame prepared unchanged.
    pub(in super::super) fn keep_raster_span(
        &mut self,
        target: ArtifactSurfaceRasterTargetId,
        ordinal: usize,
        placement: ArtifactSurfaceSpanPlacement<'_>,
        previous: PreviousRasterSpan,
    ) {
        let Some(environment) = self.spans.environment.clone() else {
            return;
        };
        let mut entry = previous.entry;
        entry.placement = PlacementProof::observe(placement);
        entry.environment = environment;
        entry.seen = true;
        self.spans.hits += 1;
        entry.content_liveness.store(true, Ordering::Relaxed);
        self.spans.entries.insert((target, ordinal), entry);
    }

    /// Keeps a span prepared this frame, whole or patched. As with the chunk
    /// content cache, an absent command identity is never a certificate: the
    /// caller keeps only spans whose every chunk has one.
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn remember_raster_span(
        &mut self,
        target: ArtifactSurfaceRasterTargetId,
        ordinal: usize,
        span: &ArtifactSurfaceCoverageSpan,
        placement: ArtifactSurfaceSpanPlacement<'_>,
        effect: Option<EffectNodeSnapshot>,
        incoming_scissor: Option<[u32; 4]>,
        record: RasterSpanRecord,
    ) {
        let Some(environment) = self.spans.environment.clone() else {
            return;
        };
        let RasterSpanRecord {
            previous,
            runs,
            run_opaque,
            placements,
            placement_start,
            prepared,
            fresh_ids,
            dropped_ids,
        } = record;
        // Equal states through the same unchanged clips depend on the same
        // clips; otherwise walk the span's clip chains again.
        let (kept, global_clips) = match previous {
            Some(previous) if previous.states_match && previous.clips_match => {
                let mut entry = previous.entry;
                let global_clips = std::mem::take(&mut entry.global_clips);
                (Some(entry), global_clips)
            }
            previous => {
                let Some(global_clips) = global_clip_dependencies(&environment, span) else {
                    return;
                };
                (previous.map(|previous| previous.entry), global_clips)
            }
        };
        let (states, content_liveness) = match kept {
            Some(entry) => {
                let liveness = entry.content_liveness;
                for id in &dropped_ids {
                    if let Some(content) = self.content.get_mut(id)
                        && content.span_liveness.as_ref().is_some_and(|live| {
                            std::sync::Weak::as_ptr(live) == Arc::as_ptr(&liveness)
                        })
                    {
                        content.span_liveness = None;
                    }
                }
                let states = if entry.states.as_slice() == span.localized_states() {
                    entry.states
                } else {
                    span.localized_states().to_vec()
                };
                (states, liveness)
            }
            None => (
                span.localized_states().to_vec(),
                Arc::new(AtomicBool::new(true)),
            ),
        };
        content_liveness.store(true, Ordering::Relaxed);
        for id in &fresh_ids {
            if let Some(entry) = self.content.get_mut(id) {
                entry.span_liveness = Some(Arc::downgrade(&content_liveness));
            }
        }
        let mut run_starts = Vec::with_capacity(runs.blocks().len());
        let mut start = 0;
        for (_, range) in runs.blocks() {
            run_starts.push(start);
            start += range.len();
        }
        self.spans.entries.insert(
            (target, ordinal),
            Entry {
                environment,
                global_clips,
                shadow_prefix: self.spans.shadow_prefix,
                boundary: placement.boundary_root(),
                origin: placement.raster_origin(),
                effect,
                incoming_scissor,
                runs,
                run_starts,
                run_opaque,
                states,
                placements,
                placement_start,
                placement: PlacementProof::observe(placement),
                prepared,
                seen: true,
                content_liveness,
            },
        );
    }

    pub(crate) fn raster_span_hits(&self) -> usize {
        self.spans.hits
    }
}
