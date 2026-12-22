use std::hash::{Hash, Hasher};
use std::ops::Range;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::view::{
    compositor::property_tree::{
        ClipBehavior, ClipNodeId, ClipNodeRole, ClipNodeSnapshot, EffectNodeId, EffectNodeSnapshot,
        PropertyStateTransition, PropertyTreeState, ScrollNodeId, ScrollNodeSnapshot,
        TransformNodeId, TransformNodeSnapshot,
    },
    node_arena::NodeKey,
};

use super::{
    ArtifactCursor, ArtifactOwnerGraph, ArtifactSceneTarget, ArtifactTransitionRequest,
    ClassifiedTransitionEvent, PaintArtifact, PaintChunk, PaintNodePhase, PropertySnapshotGraph,
    RETAINED_CHILD_MASK_SLOT, TransitionError, artifact_cursors, classify_property_transition,
};

mod direct_opacity;
pub(super) use direct_opacity::DirectOpacity;

#[cfg(test)]
mod materialization_tests;

/// Explicit materialization input for the retained target projection.
///
/// Logical property boundaries remain present in [`SurfaceDag`]. This policy
/// controls only whether a boundary needs its own physical raster target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayerizationPolicy {
    ResolveMaterializedTargets,
}

/// Durable surface-producing property families.
///
/// Clip, layout-position, and visual-offset identities remain coordinate-space
/// obligations and never become independent surface kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SurfaceDagNodeKind {
    Transform(TransformNodeId),
    Effect(EffectNodeId),
    ScrollContent {
        scroll: ScrollNodeId,
        contents_clip: ClipNodeId,
    },
}

/// Dense artifact-local surface identity assigned in artifact-store order.
///
/// This identity is not a topological ordinal: a node's receiver may have a
/// higher id. Consumers must traverse the receiver graph instead of inferring
/// receiver order from [`SurfaceDagNodeId::index`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SurfaceDagNodeId(u32);

impl SurfaceDagNodeId {
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// Scene-root identity derived from one validated artifact owner graph.
/// The ordinal cannot be constructed by a consumer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SurfaceDagSceneRootId(u32);

impl SurfaceDagSceneRootId {
    fn from_scene_target(target: ArtifactSceneTarget) -> Self {
        Self(target.scene_root_ordinal())
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// One complete scene identity admitted by the artifact owner graph.
///
/// Roots are retained even when they produce no surface. `stable_id` is
/// persistent identity payload, not an execution ordinal; it derives from the
/// same keyed owner snapshot as surface-node identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceDagSceneRoot {
    id: SurfaceDagSceneRootId,
    target: NodeKey,
    stable_id: u64,
}

impl SurfaceDagSceneRoot {
    #[cfg(test)]
    pub(crate) fn id(self) -> SurfaceDagSceneRootId {
        self.id
    }

    #[cfg(test)]
    pub(crate) fn target(self) -> NodeKey {
        self.target
    }

    #[cfg(test)]
    pub(crate) fn stable_id(self) -> u64 {
        self.stable_id
    }
}

/// Generic receiver identity for every surface kind.
///
/// There is deliberately no scroll-content receiver grammar variant. A
/// detached scroll-content surface receives another generic surface id just
/// like transform and effect surfaces do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SurfaceDagTargetId {
    SceneRoot(SurfaceDagSceneRootId),
    Surface(SurfaceDagNodeId),
}

impl SurfaceDagTargetId {
    #[cfg(test)]
    pub(crate) fn scene_root_ordinal(self) -> Option<u32> {
        match self {
            Self::SceneRoot(root) => Some(root.0),
            Self::Surface(_) => None,
        }
    }
}

/// Dense parent-before-child identity used only while executing a Surface DAG.
///
/// This is deliberately distinct from [`SurfaceDagNodeId`]. The latter stays
/// attached to artifact-store identity even when the execution projection
/// moves that source node to a different ordinal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SurfaceDagExecutionNodeId(u32);

impl SurfaceDagExecutionNodeId {
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// Receiver identity after the source graph has been projected into execution
/// order. A surface receiver always names an earlier execution node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SurfaceDagExecutionTargetId {
    SceneRoot(SurfaceDagSceneRootId),
    Surface(SurfaceDagExecutionNodeId),
}

/// One scene root and its contiguous execution-node range.
///
/// Roots do not receive a second execution identity: their existing ordinal is
/// already the required order. Only surface nodes are remapped; empty spans
/// preserve admitted plain roots that produce no surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceDagExecutionRoot {
    identity: SurfaceDagSceneRoot,
    node_span: Range<u32>,
}

impl SurfaceDagExecutionRoot {
    #[cfg(test)]
    pub(crate) fn identity(&self) -> SurfaceDagSceneRoot {
        self.identity
    }

    #[cfg(test)]
    pub(crate) fn node_span(&self) -> Range<u32> {
        self.node_span.clone()
    }
}

/// One materialized surface in parent-before-child execution order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceDagExecutionNode {
    id: SurfaceDagExecutionNodeId,
    source: SurfaceDagNodeId,
    scene_root: SurfaceDagSceneRootId,
    receiver: SurfaceDagExecutionTargetId,
}

impl SurfaceDagExecutionNode {
    pub(crate) fn id(&self) -> SurfaceDagExecutionNodeId {
        self.id
    }

    pub(crate) fn source(&self) -> SurfaceDagNodeId {
        self.source
    }

    #[cfg(test)]
    pub(crate) fn scene_root(&self) -> SurfaceDagSceneRootId {
        self.scene_root
    }

    pub(crate) fn receiver(&self) -> SurfaceDagExecutionTargetId {
        self.receiver
    }
}

/// Why one logical boundary did or did not receive a physical target.
///
/// The vocabulary intentionally describes materialization obligations rather
/// than property-family grammar. A future property kind must satisfy the same
/// target contract instead of adding another authority path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceMaterializationOutcome {
    RetainedOwnRasterContent,
    RetainedNestedTargetCount,
    RetainedIsolation,
    RetainedNonTranslation,
    RetainedClipTransfer,
    RetainedUncomposedBoundary,
    EliminatedPassThrough,
    DirectOpacity,
}

/// Frozen obligations consumed by the raster planner after target elimination.
/// Raster compensation and receiver placement are intentionally separate: a
/// scroll offset normalizes resident content but a transform moves composition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceBoundaryTransfer {
    pub(crate) raster_translation_bits: [u32; 2],
    pub(crate) composite_translation_bits: [u32; 2],
    pub(crate) clip: Option<SurfaceDagClipRebase>,
}

// Exact numeric equality is intentional (signed zeros compare equal). Even
// tiny scale/shear/perspective residuals retain the target. An epsilon would
// broaden admission and requires a separate raster-identity and pixel proof.
fn finite_translation(matrix: glam::Mat4) -> Option<[f32; 2]> {
    let v = matrix.to_cols_array();
    let expected = glam::Mat4::from_translation(glam::Vec3::new(v[12], v[13], 0.0));
    (matrix.is_finite() && matrix == expected).then_some([v[12], v[13]])
}

fn boundary_transfer(
    kind: SurfaceDagNodeKind,
    transition: PropertyStateTransition,
    clip: Option<SurfaceDagClipRebase>,
    transforms: &FxHashMap<TransformNodeId, TransformNodeSnapshot>,
    effects: &FxHashMap<EffectNodeId, EffectNodeSnapshot>,
    scrolls: &FxHashMap<ScrollNodeId, ScrollNodeSnapshot>,
    spatial: &super::ArtifactSpatialProjection,
) -> Result<Result<SurfaceBoundaryTransfer, SurfaceMaterializationOutcome>, SurfaceDagError> {
    // Structural failure aborts DAG construction; the inner result describes
    // only a valid boundary's materialization obligations. Resolve required
    // snapshots before testing properties so malformed input cannot be hidden
    // behind an ordinary retained outcome.
    let missing = SurfaceDagError::MissingMaterializationSnapshot;
    match kind {
        SurfaceDagNodeKind::Transform(id) => {
            let snapshot = transforms.get(&id).ok_or(missing(kind))?;
            if let Some(parent) = snapshot.parent {
                transforms
                    .get(&parent)
                    .ok_or(missing(SurfaceDagNodeKind::Transform(parent)))?;
            }
            for id in std::iter::once(id).chain(snapshot.parent) {
                spatial
                    .owner_viewport_transform(id)
                    .ok_or(missing(SurfaceDagNodeKind::Transform(id)))?;
            }
        }
        SurfaceDagNodeKind::Effect(id) => {
            effects.get(&id).ok_or(missing(kind))?;
        }
        SurfaceDagNodeKind::ScrollContent { scroll, .. } => {
            scrolls.get(&scroll).ok_or(missing(kind))?;
        }
    }
    Ok((|| {
        use SurfaceMaterializationOutcome::*;
        let mut transfer = SurfaceBoundaryTransfer {
            raster_translation_bits: [0; 2],
            composite_translation_bits: [0; 2],
            clip: None,
        };
        match kind {
            SurfaceDagNodeKind::Transform(id) => {
                let snapshot = transforms.get(&id).expect("snapshot checked above");
                finite_translation(snapshot.local_matrix).ok_or(RetainedNonTranslation)?;
                let derived = |id| {
                    spatial
                        .owner_viewport_transform(id)
                        .expect("derived transform checked above")
                };
                let current = finite_translation(derived(id)).ok_or(RetainedNonTranslation)?;
                if let Some(parent) = snapshot.parent {
                    finite_translation(derived(parent)).ok_or(RetainedNonTranslation)?;
                }
                // The parent's own surface applies the parent's translation.
                transfer.composite_translation_bits = current.map(f32::to_bits);
            }
            SurfaceDagNodeKind::Effect(id) => {
                let snapshot = effects.get(&id).expect("snapshot checked above");
                // Effect snapshots currently encode group opacity. Only the exact
                // identity has no remaining isolation/compositing obligation.
                if snapshot.opacity != 1.0 {
                    return Err(RetainedIsolation);
                }
            }
            SurfaceDagNodeKind::ScrollContent { scroll, .. } => {
                let offset = scrolls.get(&scroll).expect("snapshot checked above").offset;
                if !offset.is_finite() {
                    return Err(RetainedNonTranslation);
                }
                transfer.raster_translation_bits = offset.to_array().map(f32::to_bits);
                // The raster keeps content in scrolled-content space, so the
                // receiver places it back by the offset. `+ 0.0` keeps an
                // unscrolled transfer at positive zero.
                transfer.composite_translation_bits =
                    offset.to_array().map(|value| (-value + 0.0).to_bits());
                transfer.clip = Some(clip.ok_or(RetainedClipTransfer)?);
            }
        }
        // Unclipped boundaries need no clip transfer. A consumed scrollport has
        // its own validated transfer. Other clip composition needs a separate
        // proof; absence of that proof is not an isolation obligation.
        if transfer.clip.is_none()
            && (transition.clip.from.is_some() || transition.clip.to.is_some())
        {
            return Err(RetainedClipTransfer);
        }
        Ok(transfer)
    })())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceMaterializationDecision {
    source: SurfaceDagNodeId,
    target: NodeKey,
    nested_target_count: usize,
    has_own_raster_content: bool,
    outcome: SurfaceMaterializationOutcome,
}

impl SurfaceMaterializationDecision {
    #[cfg(test)]
    pub(crate) fn source(self) -> SurfaceDagNodeId {
        self.source
    }

    #[cfg(test)]
    pub(crate) fn target(self) -> NodeKey {
        self.target
    }

    #[cfg(test)]
    pub(crate) fn nested_target_count(self) -> usize {
        self.nested_target_count
    }

    #[cfg(test)]
    pub(crate) fn has_own_raster_content(self) -> bool {
        self.has_own_raster_content
    }

    #[cfg(test)]
    pub(crate) fn outcome(self) -> SurfaceMaterializationOutcome {
        self.outcome
    }

    fn is_eliminated(self) -> bool {
        matches!(
            self.outcome,
            SurfaceMaterializationOutcome::EliminatedPassThrough
                | SurfaceMaterializationOutcome::DirectOpacity
        )
    }
}

fn retain_uncomposed_adjacent_pass_through_boundaries(
    sole_nested_child: &mut [Option<SurfaceDagNodeId>],
    decisions: &mut [SurfaceMaterializationDecision],
) {
    // Snapshot before mutation is essential: consulting updated outcomes
    // makes elimination depend on artifact-store order and can erase adjacent
    // boundaries without a composed transfer proof.
    let elimination_candidates = decisions
        .iter()
        .map(|decision| decision.is_eliminated())
        .collect::<Vec<_>>();
    for decision in decisions.iter_mut() {
        if !elimination_candidates[decision.source.index()] {
            continue;
        }
        let Some(child) = sole_nested_child[decision.source.index()] else {
            continue;
        };
        if elimination_candidates[child.index()] {
            sole_nested_child[decision.source.index()] = None;
            decision.outcome = SurfaceMaterializationOutcome::RetainedUncomposedBoundary;
        }
    }
}

/// O(N) execution projection over one validated Surface DAG.
///
/// This supplies the parent-first and same-root-span preconditions required by
/// the retained executors. A C3 consumer must still iterate this order when it
/// wires compiler depth, prepare, emit, and execute; constructing the remap
/// alone does not discharge that wiring contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceDagExecutionOrder {
    roots: Vec<SurfaceDagExecutionRoot>,
    nodes: Vec<SurfaceDagExecutionNode>,
    // A direct draw has no execution node. Pass-through boundaries still
    // resolve to their retained descendant.
    source_to_execution: Vec<Option<SurfaceDagExecutionNodeId>>,
    projected_roots: Option<Vec<ArtifactSurfaceCoverageRoot>>,
    folded_boundaries: Vec<Vec<SurfaceDagNodeId>>,
    decisions: Vec<SurfaceMaterializationDecision>,
}

impl SurfaceDagExecutionOrder {
    #[cfg(test)]
    pub(crate) fn roots(&self) -> &[SurfaceDagExecutionRoot] {
        &self.roots
    }

    pub(crate) fn nodes(&self) -> &[SurfaceDagExecutionNode] {
        &self.nodes
    }

    pub(crate) fn execution_id(
        &self,
        source: SurfaceDagNodeId,
    ) -> Option<SurfaceDagExecutionNodeId> {
        self.source_to_execution
            .get(source.index())
            .copied()
            .flatten()
    }

    pub(super) fn raster_roots<'a>(
        &'a self,
        coverage: &'a ArtifactSurfaceCoverageForest,
    ) -> &'a [ArtifactSurfaceCoverageRoot] {
        self.projected_roots
            .as_deref()
            .unwrap_or_else(|| coverage.roots())
    }

    #[cfg(test)]
    pub(crate) fn source_node_id(
        &self,
        execution: SurfaceDagExecutionNodeId,
    ) -> Option<SurfaceDagNodeId> {
        self.nodes
            .get(execution.index())
            .filter(|node| node.id == execution)
            .map(|node| node.source)
    }

    pub(crate) fn folded_boundaries(
        &self,
        execution: SurfaceDagExecutionNodeId,
    ) -> Option<&[SurfaceDagNodeId]> {
        self.folded_boundaries
            .get(execution.index())
            .map(Vec::as_slice)
    }
}

/// The clip-space obligation carried by a detached scroll-content surface.
/// `receiver_clip` is the contents clip's immediate clip-forest parent and is
/// proven below to remain in receiver space. `local_clip` is the scroll
/// contents boundary where descendant raster-local clips are detached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceDagClipRebase {
    receiver_clip: Option<ClipNodeId>,
    local_clip: ClipNodeId,
}

impl SurfaceDagClipRebase {
    fn from_validated(
        local_clip: ClipNodeId,
        snapshots: &PropertySnapshotGraph,
    ) -> Result<Self, SurfaceDagError> {
        Ok(Self {
            receiver_clip: snapshots.clip_parent(local_clip)?,
            local_clip,
        })
    }

    #[cfg(test)]
    pub(crate) fn receiver_clip(self) -> Option<ClipNodeId> {
        self.receiver_clip
    }

    #[cfg(test)]
    pub(crate) fn local_clip(self) -> ClipNodeId {
        self.local_clip
    }
}

/// Surface-wide clip closure derived from every logically covered artifact
/// chunk in painter order. This is not a mergeable single-chain value: only
/// the shared artifact surface walk can construct the complete deterministic
/// union. An empty `local_clips` union
/// retains `receiver_clip`, but carries no local generation authority: the
/// eventual raster-generation semantics is not applicable (`None`), rather
/// than `ArtifactLive`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceDagClipClosureProjection {
    receiver_clip: Option<ClipNodeId>,
    local_clips: Vec<ClipNodeSnapshot>,
}

impl SurfaceDagClipClosureProjection {
    pub(crate) fn receiver_clip(&self) -> Option<ClipNodeId> {
        self.receiver_clip
    }

    pub(crate) fn local_clips(&self) -> &[ClipNodeSnapshot] {
        &self.local_clips
    }

    /// This closure with every local clip placed again by `place`.
    pub(crate) fn placed_local_clips(
        &self,
        place: impl FnMut(&ClipNodeSnapshot) -> Option<ClipNodeSnapshot>,
    ) -> Option<Self> {
        Some(Self {
            receiver_clip: self.receiver_clip,
            local_clips: self.local_clips.iter().map(place).collect::<Option<_>>()?,
        })
    }
}

/// One direct painter-order run. Every chunk occurs in exactly one span at
/// its innermost active surface, or at the scene root when no surface is
/// active. Ancestors cover the span only through [`ArtifactSurfaceCoverageStep::NestedSurface`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArtifactSurfaceCoverageSpan {
    chunk_range: Range<usize>,
    op_range: Range<usize>,
    localized_states: Vec<PropertyTreeState>,
    local_clips: Vec<ClipNodeSnapshot>,
}

impl ArtifactSurfaceCoverageSpan {
    pub(crate) fn chunk_range(&self) -> Range<usize> {
        self.chunk_range.clone()
    }

    pub(crate) fn op_range(&self) -> Range<usize> {
        self.op_range.clone()
    }

    pub(crate) fn localized_states(&self) -> &[PropertyTreeState] {
        &self.localized_states
    }

    pub(crate) fn local_clips(&self) -> &[ClipNodeSnapshot] {
        &self.local_clips
    }
}

/// The complete generic coverage vocabulary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ArtifactSurfaceCoverageStep {
    ArtifactSpan(ArtifactSurfaceCoverageSpan),
    NestedSurface(SurfaceDagNodeId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArtifactSurfaceCoverageRoot {
    scene_root: SurfaceDagSceneRootId,
    steps: Vec<ArtifactSurfaceCoverageStep>,
}

impl ArtifactSurfaceCoverageRoot {
    pub(crate) fn scene_root(&self) -> SurfaceDagSceneRootId {
        self.scene_root
    }

    pub(crate) fn steps(&self) -> &[ArtifactSurfaceCoverageStep] {
        &self.steps
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArtifactSurfaceCoverageNode {
    surface: SurfaceDagNodeId,
    steps: Vec<ArtifactSurfaceCoverageStep>,
    receiver_mask_envelope_ranges: Vec<Range<usize>>,
    clip_closure: Option<SurfaceDagClipClosureProjection>,
}

impl ArtifactSurfaceCoverageNode {
    pub(crate) fn surface(&self) -> SurfaceDagNodeId {
        self.surface
    }

    pub(crate) fn steps(&self) -> &[ArtifactSurfaceCoverageStep] {
        &self.steps
    }

    /// Boundary-mask chunks execute in the receiver but retain their spatial
    /// envelope in this surface's raster-origin derivation. This preserves
    /// padding around direct content without admitting the mask op into the
    /// resident raster program.
    pub(crate) fn receiver_mask_envelope_ranges(&self) -> &[Range<usize>] {
        &self.receiver_mask_envelope_ranges
    }

    pub(crate) fn clip_closure(&self) -> Option<&SurfaceDagClipClosureProjection> {
        self.clip_closure.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArtifactSurfaceCoverageForest {
    roots: Vec<ArtifactSurfaceCoverageRoot>,
    nodes: Vec<ArtifactSurfaceCoverageNode>,
}

impl ArtifactSurfaceCoverageForest {
    pub(crate) fn roots(&self) -> &[ArtifactSurfaceCoverageRoot] {
        &self.roots
    }

    /// This forest with every copied clip snapshot taking its current scissor
    /// and generation. Rebased parents are kept: they record where a chain was
    /// cut at a surface boundary, which depends on clip relations only.
    pub(super) fn with_clip_values(&self, clips: &[ClipNodeSnapshot]) -> Option<Self> {
        let current = clips
            .iter()
            .map(|snapshot| (snapshot.id, *snapshot))
            .collect::<FxHashMap<_, _>>();
        let refresh = |local: &mut Vec<ClipNodeSnapshot>| -> Option<()> {
            for clip in local {
                let now = current.get(&clip.id)?;
                clip.geometry = now.geometry;
                clip.generation = now.generation;
            }
            Some(())
        };
        let refresh_steps = |steps: &mut Vec<ArtifactSurfaceCoverageStep>| -> Option<()> {
            for step in steps {
                if let ArtifactSurfaceCoverageStep::ArtifactSpan(span) = step {
                    refresh(&mut span.local_clips)?;
                }
            }
            Some(())
        };
        let mut forest = self.clone();
        for root in &mut forest.roots {
            refresh_steps(&mut root.steps)?;
        }
        for node in &mut forest.nodes {
            refresh_steps(&mut node.steps)?;
            if let Some(closure) = node.clip_closure.as_mut() {
                refresh(&mut closure.local_clips)?;
            }
        }
        Some(forest)
    }

    pub(crate) fn nodes(&self) -> &[ArtifactSurfaceCoverageNode] {
        &self.nodes
    }
}

/// Durable C2 node shape with its independently classified consumption edge
/// and artifact-derived compositing receiver.
///
/// Nodes remain in artifact-store order, not topological order. `receiver` may
/// reference a higher [`SurfaceDagNodeId`]; graph traversal must follow that
/// receiver edge until it reaches a scene root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceDagNode {
    id: SurfaceDagNodeId,
    target: NodeKey,
    stable_id: u64,
    cursor: ArtifactCursor,
    owner_properties: PropertyTreeState,
    kind: SurfaceDagNodeKind,
    receiver: SurfaceDagTargetId,
    transition: PropertyStateTransition,
    clip_rebase: Option<SurfaceDagClipRebase>,
    transfer: Result<SurfaceBoundaryTransfer, SurfaceMaterializationOutcome>,
    /// The root Replace clip of the content this copy of a transform or
    /// effect surface holds: content that escapes what the original
    /// composites under, so cannot composite with it. `None` for an
    /// original surface.
    escape_clip: Option<ClipNodeId>,
}

impl SurfaceDagNode {
    pub(super) fn owner_properties(&self) -> PropertyTreeState {
        self.owner_properties
    }

    pub(crate) fn transfer(&self) -> Option<SurfaceBoundaryTransfer> {
        self.transfer.ok()
    }

    pub(crate) fn id(&self) -> SurfaceDagNodeId {
        self.id
    }

    pub(crate) fn target(&self) -> NodeKey {
        self.target
    }

    /// Persistent owner identity only. A retained surface key must combine it
    /// with this node's [`SurfaceDagNodeKind`]; it is never an execution id.
    pub(crate) fn stable_id(&self) -> u64 {
        self.stable_id
    }

    #[cfg(test)]
    pub(crate) fn cursor(&self) -> ArtifactCursor {
        self.cursor
    }

    pub(crate) fn kind(&self) -> SurfaceDagNodeKind {
        self.kind
    }

    #[cfg(test)]
    pub(crate) fn receiver(&self) -> SurfaceDagTargetId {
        self.receiver
    }

    pub(crate) fn transition(&self) -> PropertyStateTransition {
        self.transition
    }

    #[cfg(test)]
    pub(crate) fn clip_rebase(&self) -> Option<SurfaceDagClipRebase> {
        self.clip_rebase
    }
}

/// Arena-independent ordered surface graph reconstructed from an artifact and
/// its separately classified consumption stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceDag {
    roots: Vec<SurfaceDagSceneRoot>,
    nodes: Vec<SurfaceDagNode>,
}

impl SurfaceDag {
    /// Refresh numeric transfer obligations after the caller proved the exact
    /// same owner/property graph, cursor schedule, clip snapshots and endpoints.
    /// Candidate membership, transition states and receiver edges depend only
    /// on that structure. Target elimination must be derived again afterwards.
    pub(super) fn refresh_boundary_transfers(
        &self,
        artifact: &PaintArtifact,
        spatial: &super::ArtifactSpatialProjection,
    ) -> Result<Self, SurfaceDagError> {
        let transforms = artifact
            .transform_nodes
            .iter()
            .map(|s| (s.id, *s))
            .collect();
        let effects = artifact.effect_nodes.iter().map(|s| (s.id, *s)).collect();
        let scrolls = artifact.scroll_nodes.iter().map(|s| (s.id, *s)).collect();
        let mut nodes = self.nodes.clone();
        for node in &mut nodes {
            node.transfer = boundary_transfer(
                node.kind,
                node.transition,
                node.clip_rebase,
                &transforms,
                &effects,
                &scrolls,
                spatial,
            )?;
        }
        Ok(Self {
            roots: self.roots.clone(),
            nodes,
        })
    }

    /// Exact projection of the fields read by coverage reconstruction. Numeric
    /// boundary transfer is deliberately absent: materialization is rebuilt
    /// from the current transfer even when chunk membership can be reused.
    pub(super) fn coverage_topology_matches(&self, other: &Self) -> bool {
        let key = |node: &SurfaceDagNode| {
            let SurfaceDagNode {
                id,
                target,
                stable_id,
                cursor,
                owner_properties,
                kind,
                receiver,
                transition: _,
                clip_rebase,
                transfer: _,
                escape_clip,
            } = *node;
            (
                id,
                target,
                stable_id,
                cursor,
                owner_properties,
                kind,
                receiver,
                clip_rebase,
                escape_clip,
            )
        };
        self.roots == other.roots
            && self.nodes.len() == other.nodes.len()
            && self
                .nodes
                .iter()
                .zip(&other.nodes)
                .all(|(a, b)| key(a) == key(b))
    }

    /// Complete admitted scene-root registry, including roots with no surface.
    /// This is complete only for the artifact owner set, not for the arena.
    #[cfg(test)]
    pub(crate) fn roots(&self) -> &[SurfaceDagSceneRoot] {
        &self.roots
    }

    pub(crate) fn nodes(&self) -> &[SurfaceDagNode] {
        &self.nodes
    }

    /// Projects artifact-store nodes into receiver-tree preorder.
    ///
    /// The source scan is already ordered by [`SurfaceDagNodeId`], so appending
    /// each child to its receiver's adjacency list fixes the sibling tie-break
    /// without any per-parent sort. Iterative preorder then visits every edge
    /// once, preserving O(N) time and O(N) storage.
    #[cfg(test)]
    pub(crate) fn derive_execution_order(
        &self,
    ) -> Result<SurfaceDagExecutionOrder, SurfaceDagError> {
        let mut root_children = vec![Vec::new(); self.roots.len()];
        let mut surface_children = vec![Vec::new(); self.nodes.len()];
        for node in &self.nodes {
            match node.receiver {
                SurfaceDagTargetId::SceneRoot(root) => {
                    self.scene_root(root)?;
                    root_children[root.index()].push(node.id);
                }
                SurfaceDagTargetId::Surface(parent) => {
                    self.surface_node(parent)?;
                    surface_children[parent.index()].push(node.id);
                }
            }
        }

        let execution_ordinal = |ordinal: usize| {
            u32::try_from(ordinal)
                .map(SurfaceDagExecutionNodeId)
                .map_err(|_| SurfaceDagError::ExecutionNodeOrdinalOverflow(ordinal))
        };
        let span_ordinal = |ordinal: usize| {
            u32::try_from(ordinal)
                .map_err(|_| SurfaceDagError::ExecutionNodeOrdinalOverflow(ordinal))
        };
        let mut roots = Vec::with_capacity(self.roots.len());
        let mut nodes = Vec::with_capacity(self.nodes.len());
        let mut source_to_execution = vec![None; self.nodes.len()];

        for root in &self.roots {
            self.scene_root(root.id)?;
            let start = span_ordinal(nodes.len())?;
            let mut stack = root_children[root.id.index()]
                .iter()
                .rev()
                .copied()
                .map(|source| (source, SurfaceDagExecutionTargetId::SceneRoot(root.id)))
                .collect::<Vec<_>>();
            while let Some((source, receiver)) = stack.pop() {
                self.surface_node(source)?;
                if source_to_execution[source.index()].is_some() {
                    return Err(SurfaceDagError::CyclicSurfaceReceiver(source));
                }
                let id = execution_ordinal(nodes.len())?;
                source_to_execution[source.index()] = Some(id);
                nodes.push(SurfaceDagExecutionNode {
                    id,
                    source,
                    scene_root: root.id,
                    receiver,
                });
                stack.extend(
                    surface_children[source.index()]
                        .iter()
                        .rev()
                        .copied()
                        .map(|child| (child, SurfaceDagExecutionTargetId::Surface(id))),
                );
            }
            let end = span_ordinal(nodes.len())?;
            roots.push(SurfaceDagExecutionRoot {
                identity: *root,
                node_span: start..end,
            });
        }

        let mut dense_source_to_execution = Vec::with_capacity(self.nodes.len());
        for (index, execution) in source_to_execution.into_iter().enumerate() {
            let Some(execution) = execution else {
                return Err(SurfaceDagError::CyclicSurfaceReceiver(self.nodes[index].id));
            };
            dense_source_to_execution.push(Some(execution));
        }
        Ok(SurfaceDagExecutionOrder {
            roots,
            nodes,
            source_to_execution: dense_source_to_execution,
            projected_roots: None,
            folded_boundaries: vec![Vec::new(); self.nodes.len()],
            decisions: self
                .nodes
                .iter()
                .map(|node| SurfaceMaterializationDecision {
                    source: node.id,
                    target: node.target,
                    nested_target_count: 0,
                    has_own_raster_content: false,
                    outcome: SurfaceMaterializationOutcome::RetainedUncomposedBoundary,
                })
                .collect(),
        })
    }

    /// Projects the complete logical DAG into the physical retained-target
    /// graph. A pass-through boundary remains fully validated in `SurfaceDag`,
    /// but aliases its sole nested child in the execution projection.
    pub(super) fn derive_materialized_execution_order(
        &self,
        coverage: &ArtifactSurfaceCoverageForest,
        policy: LayerizationPolicy,
        direct: &DirectOpacity,
    ) -> Result<SurfaceDagExecutionOrder, SurfaceDagError> {
        match policy {
            LayerizationPolicy::ResolveMaterializedTargets => {}
        }
        if coverage.nodes.len() != self.nodes.len() {
            return Err(SurfaceDagError::MaterializationCoverageCount {
                surfaces: self.nodes.len(),
                coverage: coverage.nodes.len(),
            });
        }

        let mut sole_nested_child = vec![None; self.nodes.len()];
        let mut decisions = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let coverage = coverage
                .nodes
                .get(node.id.index())
                .filter(|candidate| candidate.surface == node.id)
                .ok_or(SurfaceDagError::UnknownSurfaceReceiver(node.id))?;
            let nested = coverage
                .steps
                .iter()
                .filter_map(|step| match step {
                    ArtifactSurfaceCoverageStep::NestedSurface(child) => Some(*child),
                    ArtifactSurfaceCoverageStep::ArtifactSpan(_) => None,
                })
                .collect::<Vec<_>>();
            let has_own_raster_content = coverage
                .steps
                .iter()
                .any(|step| matches!(step, ArtifactSurfaceCoverageStep::ArtifactSpan(_)));
            let outcome = if direct.contains(node.id) {
                SurfaceMaterializationOutcome::DirectOpacity
            } else if has_own_raster_content {
                SurfaceMaterializationOutcome::RetainedOwnRasterContent
            } else if nested.len() != 1 {
                SurfaceMaterializationOutcome::RetainedNestedTargetCount
            } else if let Err(reason) = node.transfer {
                reason
            } else {
                let child = self.surface_node(nested[0])?;
                let transfer = node.transfer.expect("checked transfer");
                // A scroll's composite move only undoes its raster translation,
                // and its scrollport has a validated transfer of its own.
                let moves_composite =
                    !matches!(node.kind, SurfaceDagNodeKind::ScrollContent { .. })
                        && transfer
                            .composite_translation_bits
                            .map(f32::from_bits)
                            .into_iter()
                            .any(|delta| delta != 0.0);
                // Moving a clipped child requires proving clip-space transport,
                // including its consumed scrollport. Keep it until then.
                if moves_composite
                    && (child.transition.clip.from.is_some()
                        || child.transition.clip.to.is_some()
                        || child.clip_rebase.is_some())
                {
                    SurfaceMaterializationOutcome::RetainedClipTransfer
                } else {
                    sole_nested_child[node.id.index()] = nested.first().copied();
                    SurfaceMaterializationOutcome::EliminatedPassThrough
                }
            };
            decisions.push(SurfaceMaterializationDecision {
                source: node.id,
                target: node.target,
                nested_target_count: nested.len(),
                has_own_raster_content,
                outcome,
            });
        }

        // Do not simultaneously erase adjacent pass-through boundaries. One
        // erased boundary has a single typed clip/placement transfer. A chain
        // would require a separate composition proof for those obligations;
        // retaining its outer boundary is the fail-closed generic result, not
        // a property-family special case.
        retain_uncomposed_adjacent_pass_through_boundaries(&mut sole_nested_child, &mut decisions);

        let retained = decisions
            .iter()
            .map(|decision| !decision.is_eliminated())
            .collect::<Vec<_>>();
        let final_receiver = |source: SurfaceDagNodeId| {
            let mut receiver = self.surface_node(source)?.receiver;
            let mut folded = Vec::new();
            let mut seen = FxHashSet::default();
            while let SurfaceDagTargetId::Surface(parent) = receiver {
                if !seen.insert(parent) {
                    return Err(SurfaceDagError::CyclicSurfaceReceiver(parent));
                }
                if retained[parent.index()] {
                    break;
                }
                folded.push(parent);
                receiver = self.surface_node(parent)?.receiver;
            }
            Ok((receiver, folded))
        };

        let mut root_children = vec![Vec::new(); self.roots.len()];
        let mut surface_children = vec![Vec::new(); self.nodes.len()];
        let mut folded_by_source = vec![Vec::new(); self.nodes.len()];
        for node in self.nodes.iter().filter(|node| retained[node.id.index()]) {
            let (receiver, folded) = final_receiver(node.id)?;
            folded_by_source[node.id.index()] = folded;
            match receiver {
                SurfaceDagTargetId::SceneRoot(root) => {
                    self.scene_root(root)?;
                    root_children[root.index()].push(node.id);
                }
                SurfaceDagTargetId::Surface(parent) => {
                    self.surface_node(parent)?;
                    surface_children[parent.index()].push(node.id);
                }
            }
        }

        let execution_ordinal = |ordinal: usize| {
            u32::try_from(ordinal)
                .map(SurfaceDagExecutionNodeId)
                .map_err(|_| SurfaceDagError::ExecutionNodeOrdinalOverflow(ordinal))
        };
        let span_ordinal = |ordinal: usize| {
            u32::try_from(ordinal)
                .map_err(|_| SurfaceDagError::ExecutionNodeOrdinalOverflow(ordinal))
        };
        let mut roots = Vec::with_capacity(self.roots.len());
        let mut nodes = Vec::with_capacity(retained.iter().filter(|retained| **retained).count());
        let mut source_to_execution = vec![None; self.nodes.len()];

        for root in &self.roots {
            let start = span_ordinal(nodes.len())?;
            let mut stack = root_children[root.id.index()]
                .iter()
                .rev()
                .copied()
                .map(|source| (source, SurfaceDagExecutionTargetId::SceneRoot(root.id)))
                .collect::<Vec<_>>();
            while let Some((source, receiver)) = stack.pop() {
                if source_to_execution[source.index()].is_some() {
                    return Err(SurfaceDagError::CyclicSurfaceReceiver(source));
                }
                let id = execution_ordinal(nodes.len())?;
                source_to_execution[source.index()] = Some(id);
                nodes.push(SurfaceDagExecutionNode {
                    id,
                    source,
                    scene_root: root.id,
                    receiver,
                });
                stack.extend(
                    surface_children[source.index()]
                        .iter()
                        .rev()
                        .copied()
                        .map(|child| (child, SurfaceDagExecutionTargetId::Surface(id))),
                );
            }
            roots.push(SurfaceDagExecutionRoot {
                identity: *root,
                node_span: start..span_ordinal(nodes.len())?,
            });
        }

        for node in self
            .nodes
            .iter()
            .filter(|node| sole_nested_child[node.id.index()].is_some())
        {
            let mut cursor = node.id;
            let mut seen = FxHashSet::default();
            let execution = loop {
                if !seen.insert(cursor) {
                    return Err(SurfaceDagError::CyclicSurfaceReceiver(cursor));
                }
                if let Some(execution) = source_to_execution[cursor.index()] {
                    break execution;
                }
                cursor = sole_nested_child[cursor.index()]
                    .ok_or(SurfaceDagError::MissingMaterializedDescendant(cursor))?;
            };
            source_to_execution[node.id.index()] = Some(execution);
        }
        for (node, execution) in self.nodes.iter().zip(&source_to_execution) {
            if execution.is_none() && !direct.contains(node.id) {
                return Err(SurfaceDagError::MissingMaterializedDescendant(node.id));
            }
        }

        let folded_boundaries = nodes
            .iter()
            .map(|node| std::mem::take(&mut folded_by_source[node.source.index()]))
            .collect();
        Ok(SurfaceDagExecutionOrder {
            roots,
            nodes,
            source_to_execution,
            projected_roots: direct.project_roots(coverage),
            folded_boundaries,
            decisions,
        })
    }

    #[cfg(test)]
    pub(crate) fn roots_from_artifact_for_test(
        artifact: &PaintArtifact,
    ) -> Result<Vec<SurfaceDagSceneRoot>, SurfaceDagError> {
        let owners = ArtifactOwnerGraph::try_from_artifact(artifact)?;
        derive_surface_dag_scene_roots(&owners)
    }

    fn scene_root(
        &self,
        id: SurfaceDagSceneRootId,
    ) -> Result<&SurfaceDagSceneRoot, SurfaceDagError> {
        self.roots
            .get(id.index())
            .filter(|root| root.id == id)
            .ok_or(SurfaceDagError::UnknownSceneRootReceiver(id))
    }

    fn surface_node(&self, id: SurfaceDagNodeId) -> Result<&SurfaceDagNode, SurfaceDagError> {
        self.nodes
            .get(id.index())
            .filter(|node| node.id == id)
            .ok_or(SurfaceDagError::UnknownSurfaceReceiver(id))
    }

    /// Resolves a generic receiver to its surface node. This is why collapsing
    /// the former `Surface(id)` and `ScrollContent(id)` receiver variants loses no
    /// information: the referenced node's own `kind` retains that distinction.
    #[cfg(test)]
    pub(crate) fn receiver_node(
        &self,
        receiver: SurfaceDagTargetId,
    ) -> Result<Option<&SurfaceDagNode>, SurfaceDagError> {
        match receiver {
            SurfaceDagTargetId::SceneRoot(id) => {
                self.scene_root(id)?;
                Ok(None)
            }
            SurfaceDagTargetId::Surface(id) => self.surface_node(id).map(Some),
        }
    }

    #[cfg(test)]
    pub(crate) fn omit_scene_root_for_test(&mut self, id: SurfaceDagSceneRootId) {
        self.roots.retain(|root| root.id != id);
    }

    #[cfg(test)]
    pub(crate) fn set_receiver_for_test(
        &mut self,
        id: SurfaceDagNodeId,
        receiver: SurfaceDagTargetId,
    ) {
        self.nodes[id.index()].receiver = receiver;
    }

    fn validate_receiver_acyclicity(&self) -> Result<(), SurfaceDagError> {
        for origin in &self.nodes {
            let mut receiver = origin.receiver;
            let mut reached_scene_root = false;
            for _ in 0..self.nodes.len() {
                match receiver {
                    SurfaceDagTargetId::SceneRoot(id) => {
                        self.scene_root(id)?;
                        reached_scene_root = true;
                        break;
                    }
                    SurfaceDagTargetId::Surface(id) => {
                        receiver = self.surface_node(id)?.receiver;
                    }
                }
            }
            if !reached_scene_root {
                return Err(SurfaceDagError::CyclicSurfaceReceiver(origin.id));
            }
        }
        Ok(())
    }
}

fn derive_surface_dag_scene_roots(
    owners: &ArtifactOwnerGraph,
) -> Result<Vec<SurfaceDagSceneRoot>, SurfaceDagError> {
    owners
        .scene_roots()
        .iter()
        .copied()
        .map(|scene_target| {
            Ok(SurfaceDagSceneRoot {
                id: SurfaceDagSceneRootId::from_scene_target(scene_target),
                target: scene_target.target(),
                stable_id: owners.stable_id(scene_target.target())?,
            })
        })
        .collect()
}

/// One artifact-derived surface boundary before receiver reconstruction.
///
/// `target` is always the generic artifact owner identity. Candidate order is
/// paint-cursor order; ties preserve owner-store order and the local Transform
/// -> Effect -> ScrollContent boundary order. A cursor is not a topological
/// ordinal. No arena lookup or planner grammar is available.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArtifactSurfaceCandidate {
    scene_target: ArtifactSceneTarget,
    cursor: ArtifactCursor,
    kind: SurfaceDagNodeKind,
    clip_rebase: Option<SurfaceDagClipRebase>,
}

impl ArtifactSurfaceCandidate {
    pub(crate) fn target(self) -> NodeKey {
        self.scene_target.target()
    }

    pub(crate) fn cursor(self) -> ArtifactCursor {
        self.cursor
    }

    pub(crate) fn kind(self) -> SurfaceDagNodeKind {
        self.kind
    }

    pub(crate) fn clip_rebase(self) -> Option<SurfaceDagClipRebase> {
        self.clip_rebase
    }

    pub(crate) fn scene_root_receiver(self) -> SurfaceDagTargetId {
        SurfaceDagTargetId::SceneRoot(SurfaceDagSceneRootId::from_scene_target(self.scene_target))
    }

    pub(crate) fn scene_root_ordinal(self) -> u32 {
        self.scene_target.scene_root_ordinal()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceDagError {
    InvalidScrollMaskScope {
        owner: NodeKey,
    },
    MissingMaterializationSnapshot(SurfaceDagNodeKind),
    Transition(TransitionError),
    MissingScrollContentsClip {
        scroll: ScrollNodeId,
        expected: ClipNodeId,
    },
    TransitionCount {
        candidates: usize,
        events: usize,
    },
    TransitionSceneRoot {
        index: usize,
        expected: u32,
        actual: u32,
    },
    TransitionTarget {
        index: usize,
        expected: NodeKey,
        actual: NodeKey,
    },
    TransitionCursor {
        index: usize,
        expected: ArtifactCursor,
        actual: ArtifactCursor,
    },
    TransitionKind {
        index: usize,
        expected: SurfaceDagNodeKind,
    },
    ArtifactTransitionDerivationStalled {
        witness: NodeKey,
        state: PropertyTreeState,
    },
    ConflictingArtifactTransition {
        kind: SurfaceDagNodeKind,
        first_witness: NodeKey,
        conflicting_witness: NodeKey,
    },
    ArtifactTransitionTerminalMismatch {
        witness: NodeKey,
        expected: PropertyTreeState,
        actual: PropertyTreeState,
    },
    MissingArtifactTransition {
        kind: SurfaceDagNodeKind,
    },
    NonReceiverClosedChunkSurfaceChain {
        chunk_index: usize,
        surface: SurfaceDagNodeId,
        expected_receiver: SurfaceDagTargetId,
    },
    ClipRebaseOutsideBoundary {
        live: Option<ClipNodeId>,
        boundary: ClipNodeId,
    },
    SurfaceNodeOrdinalOverflow(usize),
    ExecutionNodeOrdinalOverflow(usize),
    UnknownSceneRootReceiver(SurfaceDagSceneRootId),
    UnknownSurfaceReceiver(SurfaceDagNodeId),
    CyclicSurfaceReceiver(SurfaceDagNodeId),
    MaterializationCoverageCount {
        surfaces: usize,
        coverage: usize,
    },
    MissingMaterializedDescendant(SurfaceDagNodeId),
}

impl SurfaceDagError {
    /// The node whose paint data the error is about, when it names one.
    pub(crate) fn owner(self) -> Option<NodeKey> {
        match self {
            Self::InvalidScrollMaskScope { owner } => Some(owner),
            Self::Transition(error) => error.owner(),
            Self::MissingScrollContentsClip { scroll, .. } => Some(scroll.0),
            Self::ArtifactTransitionDerivationStalled { witness, .. }
            | Self::ConflictingArtifactTransition {
                conflicting_witness: witness,
                ..
            }
            | Self::ArtifactTransitionTerminalMismatch { witness, .. } => Some(witness),
            Self::ClipRebaseOutsideBoundary { boundary, .. } => Some(boundary.owner),
            Self::MissingMaterializationSnapshot(_)
            | Self::TransitionCount { .. }
            | Self::TransitionSceneRoot { .. }
            | Self::TransitionTarget { .. }
            | Self::TransitionCursor { .. }
            | Self::TransitionKind { .. }
            | Self::MissingArtifactTransition { .. }
            | Self::NonReceiverClosedChunkSurfaceChain { .. }
            | Self::SurfaceNodeOrdinalOverflow(_)
            | Self::ExecutionNodeOrdinalOverflow(_)
            | Self::UnknownSceneRootReceiver(_)
            | Self::UnknownSurfaceReceiver(_)
            | Self::CyclicSurfaceReceiver(_)
            | Self::MaterializationCoverageCount { .. }
            | Self::MissingMaterializedDescendant(_) => None,
        }
    }
}

impl From<TransitionError> for SurfaceDagError {
    fn from(error: TransitionError) -> Self {
        Self::Transition(error)
    }
}

/// Derives surface-producing candidates exclusively from a closed artifact.
///
/// This is not receiver reconstruction. It freezes the surface-kind mapping
/// and clip-rebase obligation while leaving consumption classification and
/// compositing receivers as separate inputs.
#[cfg(test)]
pub(crate) fn derive_artifact_surface_candidates(
    artifact: &PaintArtifact,
    policy: LayerizationPolicy,
) -> Result<Vec<ArtifactSurfaceCandidate>, SurfaceDagError> {
    let snapshots = PropertySnapshotGraph::try_from_artifact(artifact)?;
    let owners = ArtifactOwnerGraph::try_from_artifact(artifact)?;
    let cursors = artifact_cursors(artifact)?;
    derive_artifact_surface_candidates_from_validated(
        artifact, policy, &snapshots, &owners, &cursors,
    )
}

fn derive_artifact_surface_candidates_from_validated(
    artifact: &PaintArtifact,
    policy: LayerizationPolicy,
    snapshots: &PropertySnapshotGraph,
    owners: &ArtifactOwnerGraph,
    cursors: &[ArtifactCursor],
) -> Result<Vec<ArtifactSurfaceCandidate>, SurfaceDagError> {
    match policy {
        LayerizationPolicy::ResolveMaterializedTargets => {}
    }

    let transforms = artifact
        .transform_nodes
        .iter()
        .map(|snapshot| (snapshot.owner, snapshot.id))
        .collect::<FxHashMap<_, _>>();
    let effects = artifact
        .effect_nodes
        .iter()
        .map(|snapshot| (snapshot.owner, snapshot.id))
        .collect::<FxHashMap<_, _>>();
    let scrolls = artifact
        .scroll_nodes
        .iter()
        .map(|snapshot| (snapshot.owner, snapshot.id))
        .collect::<FxHashMap<_, _>>();

    let mut candidates = Vec::new();
    for owner in artifact.owner_nodes.iter().map(|snapshot| snapshot.owner) {
        let scene_target = owners.scene_target(owner)?;
        let cursor = owners.cursor_for_target(owner, cursors)?;
        if let Some(transform) = transforms.get(&owner).copied() {
            candidates.push(ArtifactSurfaceCandidate {
                scene_target,
                cursor,
                kind: SurfaceDagNodeKind::Transform(transform),
                clip_rebase: None,
            });
        }
        if let Some(effect) = effects.get(&owner).copied() {
            candidates.push(ArtifactSurfaceCandidate {
                scene_target,
                cursor,
                kind: SurfaceDagNodeKind::Effect(effect),
                clip_rebase: None,
            });
        }
        if let Some(scroll) = scrolls.get(&owner).copied() {
            // Scroll snapshots do not carry their contents-clip id. The
            // artifact contract derives it from the canonical owner/role
            // convention, then fails closed if that exact clip is absent.
            let contents_clip = ClipNodeId {
                owner,
                role: ClipNodeRole::ContentsClip,
            };
            snapshots.clip_parent(contents_clip).map_err(|_| {
                SurfaceDagError::MissingScrollContentsClip {
                    scroll,
                    expected: contents_clip,
                }
            })?;
            candidates.push(ArtifactSurfaceCandidate {
                scene_target,
                cursor,
                kind: SurfaceDagNodeKind::ScrollContent {
                    scroll,
                    contents_clip,
                },
                clip_rebase: Some(SurfaceDagClipRebase::from_validated(
                    contents_clip,
                    snapshots,
                )?),
            });
        }
    }
    // A registry's discovery order need not follow paint (e.g. transparent
    // ancestor snapshots may arrive after descendants). Both the classifier
    // and reconstruction consume this same command-cursor sequence.
    candidates.sort_by_key(|candidate| candidate.cursor.chunk_index());
    Ok(candidates)
}

#[derive(Clone, Copy)]
struct DerivedArtifactTransition {
    witness: NodeKey,
    from: PropertyTreeState,
    to: PropertyTreeState,
}

#[derive(Clone, Copy)]
enum ArtifactSurfaceWalkMode {
    BoundaryTransition,
    ChunkCoverage,
}

/// A surface a chunk walk met: its kind, and in chunk coverage the root
/// Replace clip through which the chunk escapes what the surface composites
/// under, if it does. Such a chunk belongs to the copy of the surface for
/// that clip.
type ArtifactSurfaceWalkKey = (SurfaceDagNodeKind, Option<ClipNodeId>);

struct ArtifactSurfaceWalk {
    edges: Vec<(SurfaceDagNodeKind, PropertyTreeState, PropertyTreeState)>,
    matched: Vec<ArtifactSurfaceWalkKey>,
    localized_state: PropertyTreeState,
    local_clips: Vec<(ArtifactSurfaceWalkKey, Vec<ClipNodeSnapshot>)>,
}

/// Command scopes, not ancestry alone, determine membership in a detached
/// scroll raster. Overflow-late paint after a closed mask stays in the
/// receiver (including an owner's other effect/transform boundaries).
struct ArtifactScrollMaskScopes {
    ranges: FxHashMap<NodeKey, Range<usize>>,
}

impl ArtifactScrollMaskScopes {
    fn from_artifact(artifact: &PaintArtifact) -> Result<Self, SurfaceDagError> {
        let owners = artifact
            .scroll_nodes
            .iter()
            .map(|s| s.owner)
            .collect::<FxHashSet<_>>();
        let mut starts = FxHashMap::default();
        let mut ranges = FxHashMap::default();
        let mut stack = Vec::new();
        for (index, chunk) in artifact.chunks.iter().enumerate() {
            let owner = chunk.owner;
            if chunk.id.slot != RETAINED_CHILD_MASK_SLOT || !owners.contains(&owner) {
                continue;
            }
            match chunk.id.phase {
                PaintNodePhase::BeforeChildren => {
                    if starts.insert(owner, index).is_some() || ranges.contains_key(&owner) {
                        return Err(SurfaceDagError::InvalidScrollMaskScope { owner });
                    }
                    stack.push(owner);
                }
                PaintNodePhase::AfterChildren => {
                    if stack.pop() != Some(owner) {
                        return Err(SurfaceDagError::InvalidScrollMaskScope { owner });
                    }
                    let start = starts
                        .remove(&owner)
                        .ok_or(SurfaceDagError::InvalidScrollMaskScope { owner })?;
                    ranges.insert(owner, start..index + 1);
                }
            }
        }
        if let Some(owner) = stack.pop() {
            return Err(SurfaceDagError::InvalidScrollMaskScope { owner });
        }
        Ok(Self { ranges })
    }

    fn excluded_at(
        &self,
        index: usize,
        boundary_owner: Option<NodeKey>,
    ) -> FxHashSet<ScrollNodeId> {
        self.ranges
            .iter()
            .filter(|(owner, range)| Some(**owner) != boundary_owner && !range.contains(&index))
            .map(|(owner, _)| ScrollNodeId(*owner))
            .collect()
    }
}

fn artifact_owner_path(
    owners: &ArtifactOwnerGraph,
    owner: NodeKey,
) -> Result<Vec<NodeKey>, SurfaceDagError> {
    let mut path = Vec::new();
    let mut cursor = Some(owner);
    while let Some(current) = cursor {
        path.push(current);
        cursor = owners.parent(current)?;
    }
    path.reverse();
    Ok(path)
}

fn local_clip_chain(
    artifact_clips: &FxHashMap<ClipNodeId, ClipNodeSnapshot>,
    live_clip: Option<ClipNodeId>,
    boundary: ClipNodeId,
) -> Result<Vec<ClipNodeSnapshot>, SurfaceDagError> {
    let mut local = Vec::new();
    let mut cursor = live_clip;
    while cursor != Some(boundary) {
        let Some(id) = cursor else {
            return Err(SurfaceDagError::ClipRebaseOutsideBoundary {
                live: live_clip,
                boundary,
            });
        };
        let snapshot = artifact_clips
            .get(&id)
            .copied()
            .ok_or(TransitionError::UnknownClipReference(id))?;
        local.push(snapshot);
        cursor = snapshot.parent;
    }
    if let Some(root) = local.last_mut() {
        root.parent = None;
    }
    Ok(local)
}

/// The part of the chain from `leaf` strictly below `boundary`, its last
/// clip made the root. `None` when the chain never reaches `boundary`.
/// `local` overrides the artifact's snapshots with an earlier cut.
fn clip_chain_below(
    leaf: Option<ClipNodeId>,
    boundary: Option<ClipNodeId>,
    local: &[ClipNodeSnapshot],
    artifact_clips: &FxHashMap<ClipNodeId, ClipNodeSnapshot>,
) -> Option<Vec<ClipNodeSnapshot>> {
    let boundary = boundary?;
    let mut chain = Vec::<ClipNodeSnapshot>::new();
    let mut cursor = leaf;
    while let Some(id) = cursor {
        if id == boundary {
            if let Some(root) = chain.last_mut() {
                root.parent = None;
            }
            return Some(chain);
        }
        // A chain longer than the clips it draws from has a cycle.
        if chain.len() > artifact_clips.len() + local.len() {
            return None;
        }
        let snapshot = local
            .iter()
            .find(|clip| clip.id == id)
            .or_else(|| artifact_clips.get(&id))
            .copied()?;
        chain.push(snapshot);
        cursor = snapshot.parent;
    }
    None
}

/// The root clip that the chain from `leaf` ends in when that clip
/// replaces, rather than intersects, everything above it: the viewport clip
/// of an element painted in the root viewport's late phase. Content under
/// it escapes every ancestor clip and mask, and since that clip is fixed on
/// screen, it applies where its surface composites, never inside a raster.
/// An `AnchorParent` clip also replaces, but keeps its parent and lies in
/// its owner's frame.
fn root_replace_clip(
    leaf: Option<ClipNodeId>,
    artifact_clips: &FxHashMap<ClipNodeId, ClipNodeSnapshot>,
) -> Option<ClipNodeId> {
    let mut cursor = leaf;
    // A chain longer than the clips it draws from has a cycle.
    for _ in 0..=artifact_clips.len() {
        let snapshot = artifact_clips.get(&cursor?)?;
        if snapshot.parent.is_none() {
            return (snapshot.behavior == ClipBehavior::Replace).then_some(snapshot.id);
        }
        cursor = snapshot.parent;
    }
    None
}

/// The clip a transform or effect surface's owner paints under, per owner,
/// from the original surfaces; a copy for escaping content shares its
/// original's owner.
fn original_owner_clips(surface_dag: &SurfaceDag) -> FxHashMap<NodeKey, Option<ClipNodeId>> {
    surface_dag
        .nodes
        .iter()
        .filter(|node| node.escape_clip.is_none())
        .map(|node| (node.target, node.owner_properties.clip))
        .collect()
}

/// What a transform or effect surface's composite applies beyond its own
/// raster: the clip its owner paints under with every clip above it, and
/// the child masks of the owner's ancestors open where it composites, at
/// its first chunk. Content of the owner's subtree under a root Replace
/// clip, painted late, escapes the surface when it has either.
struct EscapeScopes<'a> {
    artifact_clips: &'a FxHashMap<ClipNodeId, ClipNodeSnapshot>,
    owner_clips: &'a FxHashMap<NodeKey, Option<ClipNodeId>>,
    owners: &'a ArtifactOwnerGraph,
    /// Per surface owner, the chunk ranges of those open child masks.
    masks: FxHashMap<NodeKey, Vec<Range<usize>>>,
}

impl<'a> EscapeScopes<'a> {
    /// `None` when nothing can escape: no element below a scene root owns
    /// a root Replace clip.
    fn new(
        inputs: &'a ArtifactSurfaceInputs<'_>,
        artifact_clips: &'a FxHashMap<ClipNodeId, ClipNodeSnapshot>,
        owner_clips: &'a FxHashMap<NodeKey, Option<ClipNodeId>>,
    ) -> Result<Option<Self>, SurfaceDagError> {
        let escaping = artifact_clips.values().any(|clip| {
            clip.parent.is_none()
                && clip.behavior == ClipBehavior::Replace
                && matches!(inputs.owners.parent(clip.id.owner), Ok(Some(_)))
        });
        if !escaping {
            return Ok(None);
        }
        let mut open = Vec::<(NodeKey, usize)>::new();
        let mut ranges = Vec::<(NodeKey, Range<usize>)>::new();
        for (index, chunk) in inputs.artifact.chunks.iter().enumerate() {
            if chunk.id.slot != RETAINED_CHILD_MASK_SLOT {
                continue;
            }
            match chunk.id.phase {
                PaintNodePhase::BeforeChildren => open.push((chunk.owner, index)),
                PaintNodePhase::AfterChildren => {
                    if let Some(at) = open.iter().rposition(|(owner, _)| *owner == chunk.owner) {
                        let (owner, start) = open.remove(at);
                        ranges.push((owner, start..index + 1));
                    }
                }
            }
        }
        let mut masks = FxHashMap::<NodeKey, Vec<Range<usize>>>::default();
        for candidate in &inputs.candidates {
            let target = candidate.target();
            if matches!(candidate.kind(), SurfaceDagNodeKind::ScrollContent { .. })
                || masks.contains_key(&target)
            {
                continue;
            }
            let first = candidate.cursor().chunk_index();
            let mut open_at_first = Vec::new();
            for (owner, range) in &ranges {
                if range.contains(&first)
                    && *owner != target
                    && owner_is_ancestor_of(&inputs.owners, *owner, target)?
                {
                    open_at_first.push(range.clone());
                }
            }
            masks.insert(target, open_at_first);
        }
        Ok(Some(Self {
            artifact_clips,
            owner_clips,
            owners: &inputs.owners,
            masks,
        }))
    }

    /// The root Replace clip through which content at `chunk_index` under
    /// the clip `leaf` escapes the transform or effect surface `target`
    /// owns.
    fn escape(
        &self,
        chunk_index: usize,
        leaf: Option<ClipNodeId>,
        target: NodeKey,
    ) -> Option<ClipNodeId> {
        let replace = root_replace_clip(leaf, self.artifact_clips)?;
        if replace.owner == target
            || !owner_is_ancestor_of(self.owners, target, replace.owner).unwrap_or(false)
        {
            return None;
        }
        let clipped = self.owner_clips.get(&target).copied().flatten().is_some();
        let masked = self
            .masks
            .get(&target)
            .is_some_and(|ranges| ranges.iter().any(|range| !range.contains(&chunk_index)));
        (clipped || masked).then_some(replace)
    }
}

/// Copies each transform and effect surface for the content that escapes
/// what it composites under through a root Replace clip, such as a
/// viewport-clipped element in a transformed box. A surface composites once,
/// under one clip and mask, so that content gets a surface of its own with
/// the same transform or effect, compositing under its Replace clip where
/// it is painted. Surfaces inside the escaping content composite into the
/// copy.
fn add_escape_surfaces(
    inputs: &ArtifactSurfaceInputs<'_>,
    nodes: &mut Vec<SurfaceDagNode>,
) -> Result<(), SurfaceDagError> {
    let artifact = inputs.artifact;
    let artifact_clips = artifact
        .clip_nodes
        .iter()
        .map(|snapshot| (snapshot.id, *snapshot))
        .collect::<FxHashMap<_, _>>();
    let owner_clips = nodes
        .iter()
        .map(|node| (node.target, node.owner_properties.clip))
        .collect::<FxHashMap<_, _>>();
    let originals = nodes
        .iter()
        .map(|node| (node.kind, node.id))
        .collect::<FxHashMap<_, _>>();
    let Some(scopes) = EscapeScopes::new(inputs, &artifact_clips, &owner_clips)? else {
        return Ok(());
    };
    let mut copies = FxHashMap::<(SurfaceDagNodeKind, ClipNodeId), SurfaceDagNodeId>::default();
    for (chunk_index, chunk) in artifact.chunks.iter().enumerate() {
        if root_replace_clip(chunk.properties.clip, &artifact_clips).is_none() {
            continue;
        }
        let owner_path = artifact_owner_path(&inputs.owners, chunk.owner)?;
        let excluded_scrolls = inputs.scroll_scopes.excluded_at(chunk_index, None);
        let walk = walk_artifact_surface_path(
            chunk.properties,
            &owner_path,
            &inputs.candidates_by_owner,
            &inputs.snapshots,
            &artifact_clips,
            ArtifactSurfaceWalkMode::ChunkCoverage,
            &excluded_scrolls,
            &owner_clips,
            Some((&scopes, chunk_index)),
        )?;
        // Outer surfaces come first, so a receiver's copy already exists.
        for (kind, escape) in walk.matched {
            let Some(escape) = escape else {
                continue;
            };
            if copies.contains_key(&(kind, escape)) {
                continue;
            }
            let original = originals
                .get(&kind)
                .map(|id| nodes[id.index()])
                .ok_or(SurfaceDagError::MissingArtifactTransition { kind })?;
            let mut receiver = original.receiver;
            while let SurfaceDagTargetId::Surface(parent) = receiver {
                let parent = nodes[parent.index()];
                if let Some(copy) = copies.get(&(parent.kind, escape)) {
                    receiver = SurfaceDagTargetId::Surface(*copy);
                    break;
                }
                // The original may composite into a scroll's raster. Content
                // painted after that scroll's children are done is not in it.
                match parent.kind {
                    SurfaceDagNodeKind::ScrollContent { scroll, .. }
                        if excluded_scrolls.contains(&scroll) =>
                    {
                        receiver = parent.receiver;
                    }
                    _ => break,
                }
            }
            let index = nodes.len();
            let id = SurfaceDagNodeId(
                u32::try_from(index)
                    .map_err(|_| SurfaceDagError::SurfaceNodeOrdinalOverflow(index))?,
            );
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (original.stable_id, inputs.owners.stable_id(escape.owner)?).hash(&mut hasher);
            nodes.push(SurfaceDagNode {
                id,
                stable_id: hasher.finish(),
                owner_properties: PropertyTreeState {
                    clip: Some(escape),
                    ..original.owner_properties
                },
                receiver,
                escape_clip: Some(escape),
                ..original
            });
            copies.insert((kind, escape), id);
        }
    }
    for index in 0..nodes.len() {
        let node = nodes[index];
        let SurfaceDagTargetId::Surface(parent) = node.receiver else {
            continue;
        };
        let parent = nodes[parent.index()];
        if node.escape_clip.is_some() || parent.escape_clip.is_some() {
            continue;
        }
        let Some(escape) = scopes.escape(
            node.cursor.chunk_index(),
            node.owner_properties.clip,
            parent.target,
        ) else {
            continue;
        };
        if let Some(copy) = copies.get(&(parent.kind, escape)) {
            nodes[index].receiver = SurfaceDagTargetId::Surface(*copy);
        }
    }
    Ok(())
}

fn walk_artifact_surface_path(
    state: PropertyTreeState,
    owner_path: &[NodeKey],
    candidates: &FxHashMap<NodeKey, Vec<ArtifactSurfaceCandidate>>,
    snapshots: &PropertySnapshotGraph,
    artifact_clips: &FxHashMap<ClipNodeId, ClipNodeSnapshot>,
    mode: ArtifactSurfaceWalkMode,
    excluded_scrolls: &FxHashSet<ScrollNodeId>,
    owner_clips: &FxHashMap<NodeKey, Option<ClipNodeId>>,
    escapes: Option<(&EscapeScopes<'_>, usize)>,
) -> Result<ArtifactSurfaceWalk, SurfaceDagError> {
    // Boundary transitions describe only dimensions actually consumed by a
    // surface edge. Chunk coverage additionally includes ancestor membership:
    // a leaf property state belongs to every same-family surface on its
    // snapshot parent chain even though only the leaf emits an edge. The
    // existing root-to-owner candidate traversal remains the sole ordering
    // authority, so `matched` stays outer-to-inner and its last item remains
    // the direct raster owner. Ancestor membership changes neither `edges`,
    // `localized_state`, nor `local_clips`.
    let membership = match mode {
        ArtifactSurfaceWalkMode::BoundaryTransition => None,
        ArtifactSurfaceWalkMode::ChunkCoverage => Some(snapshots.surface_membership(state)?),
    };
    let mut receiver_state = state;
    let mut localized_state = state;
    let mut edges = Vec::new();
    let mut matched = Vec::new();
    let mut local_clips = Vec::new();
    // The localized clip chain once a boundary has cut it.
    let mut localized_chain: Option<Vec<ClipNodeSnapshot>> = None;

    for path_owner in owner_path {
        // Indexing retains the original order within each owner. The outer
        // path still supplies root-to-leaf order, without rescanning every
        // unrelated candidate for every ancestor of every chunk.
        for candidate in candidates.get(path_owner).into_iter().flatten().copied() {
            let kind = candidate.kind();
            if matches!(kind,SurfaceDagNodeKind::ScrollContent {scroll,..} if excluded_scrolls.contains(&scroll))
            {
                continue;
            }
            let is_member = membership.as_ref().is_some_and(|membership| match kind {
                SurfaceDagNodeKind::Transform(transform) => {
                    membership.contains_transform(transform)
                }
                SurfaceDagNodeKind::Effect(effect) => membership.contains_effect(effect),
                SurfaceDagNodeKind::ScrollContent { scroll, .. } => {
                    membership.contains_scroll(scroll)
                }
            });
            let from = receiver_state;
            let consumed = match kind {
                SurfaceDagNodeKind::Transform(transform)
                    if receiver_state.transform == Some(transform) =>
                {
                    receiver_state.transform = None;
                    localized_state.transform = None;
                    true
                }
                SurfaceDagNodeKind::Effect(effect) if receiver_state.effect == Some(effect) => {
                    receiver_state.effect = None;
                    localized_state.effect = None;
                    true
                }
                SurfaceDagNodeKind::ScrollContent {
                    scroll,
                    contents_clip,
                } if receiver_state.scroll == Some(scroll) => {
                    // The raster composites into its parent scroll's raster,
                    // where that scroll is local. Paint that escapes the
                    // parent's raster, as a viewport-clipped popup does,
                    // composites outside it and still scrolls with it.
                    let receiver_scroll = snapshots
                        .scroll_parent(scroll)?
                        .filter(|parent| excluded_scrolls.contains(parent));
                    let clips = match mode {
                        ArtifactSurfaceWalkMode::BoundaryTransition => {
                            if receiver_state.clip != Some(contents_clip) {
                                // A witness under a clip of its own inside the
                                // scrollport, such as an AnchorParent clip, still
                                // crosses this boundary: its later edges sit in
                                // the receiver. The scroll's own edge comes from
                                // witnesses on the boundary.
                                if clip_chain_below(
                                    receiver_state.clip,
                                    Some(contents_clip),
                                    &[],
                                    artifact_clips,
                                )
                                .is_some()
                                {
                                    receiver_state.scroll = receiver_scroll;
                                    receiver_state.clip = snapshots.clip_parent(contents_clip)?;
                                    localized_state.scroll = None;
                                }
                                continue;
                            }
                            Vec::new()
                        }
                        ArtifactSurfaceWalkMode::ChunkCoverage => {
                            local_clip_chain(artifact_clips, receiver_state.clip, contents_clip)?
                        }
                    };
                    receiver_state.scroll = receiver_scroll;
                    receiver_state.clip = snapshots.clip_parent(contents_clip)?;
                    localized_state.scroll = None;
                    localized_state.clip = clips.first().map(|clip| clip.id);
                    if matches!(mode, ArtifactSurfaceWalkMode::ChunkCoverage) {
                        localized_chain = Some(clips.clone());
                    }
                    local_clips.push(((candidate.kind(), None), clips));
                    true
                }
                SurfaceDagNodeKind::Transform(_)
                | SurfaceDagNodeKind::Effect(_)
                | SurfaceDagNodeKind::ScrollContent { .. } => false,
            };
            let owner_clip = owner_clips.get(&candidate.target()).copied().flatten();
            // Content that escapes what this surface composites under cannot
            // composite with the rest of it; it goes to a copy.
            let escape = match (escapes, kind) {
                (
                    Some((scopes, chunk_index)),
                    SurfaceDagNodeKind::Transform(_) | SurfaceDagNodeKind::Effect(_),
                ) if consumed || is_member => {
                    scopes.escape(chunk_index, state.clip, candidate.target())
                }
                _ => None,
            };
            if consumed
                && matches!(mode, ArtifactSurfaceWalkMode::ChunkCoverage)
                && let SurfaceDagNodeKind::Transform(_) | SurfaceDagNodeKind::Effect(_) = kind
            {
                // This raster holds the owner's subtree. The clip the owner
                // paints under, and every clip above it, is applied when the
                // surface composites, in the receiver's space; applied again
                // here, before a transform, it would turn with it. A copy for
                // escaping content composites under its root Replace clip.
                if let Some(chain) = clip_chain_below(
                    localized_state.clip,
                    escape.or(owner_clip),
                    localized_chain.as_deref().unwrap_or(&[]),
                    artifact_clips,
                ) {
                    localized_state.clip = chain.first().map(|clip| clip.id);
                    localized_chain = Some(chain);
                }
                if let Some(chain) = &localized_chain {
                    local_clips.push(((kind, escape), chain.clone()));
                }
            }
            if consumed {
                edges.push((kind, from, receiver_state));
            }
            if (consumed || is_member) && !matched.iter().any(|(matched, _)| *matched == kind) {
                matched.push((kind, escape));
            }
        }
    }

    Ok(ArtifactSurfaceWalk {
        edges,
        matched,
        localized_state,
        local_clips,
    })
}

fn owner_is_ancestor_of(
    owners: &ArtifactOwnerGraph,
    ancestor: NodeKey,
    mut owner: NodeKey,
) -> Result<bool, SurfaceDagError> {
    loop {
        if owner == ancestor {
            return Ok(true);
        }
        let Some(parent) = owners.parent(owner)? else {
            return Ok(false);
        };
        owner = parent;
    }
}

fn consumed_dimensions_match(
    kind: SurfaceDagNodeKind,
    first: DerivedArtifactTransition,
    second: DerivedArtifactTransition,
) -> bool {
    match kind {
        SurfaceDagNodeKind::Transform(_) => {
            first.from.transform == second.from.transform
                && first.to.transform == second.to.transform
        }
        SurfaceDagNodeKind::Effect(_) => {
            first.from.effect == second.from.effect && first.to.effect == second.to.effect
        }
        SurfaceDagNodeKind::ScrollContent { .. } => {
            first.from.scroll == second.from.scroll
                && first.to.scroll == second.to.scroll
                && first.from.clip == second.from.clip
                && first.to.clip == second.to.clip
        }
    }
}

/// Derives the production consumption stream from artifact-owned endpoints.
///
/// Every surface-bearing owner is a witness. A witness starts in its
/// descendants space and scans the root-to-owner candidate path. Deeper
/// witnesses replace shallower same-branch context only after both edges agree
/// on the property dimensions actually consumed. When incomparable descendant
/// branches witness one surface, their non-consumed context may legitimately
/// differ; reconciliation uses the surface owner's own anchor edge after every
/// branch agrees on the consumed dimensions. The anchor is derived before
/// reconciliation and therefore does not depend on sibling enumeration order.
///
/// Transform, effect, and scroll have a receiver carrier, so consuming their
/// local surface identity clears that dimension and the receiver re-establishes
/// ancestor context. Clip has no receiver carrier, so a consumed scroll
/// boundary explicitly advances its contents clip to the clip parent.
///
/// Owners without a surface candidate emit no edge and carry no terminal
/// closure obligation. Their inline property handling remains a dependency on
/// the existing artifact compiler; this function does not establish it.
/// One immutable artifact binds the graph proofs used by every planning phase.
/// Rebuilding the same owner/spatial graphs at each phase adds no validation.
#[derive(Clone)]
pub(super) struct ArtifactSurfaceInputGraphs {
    snapshots: std::sync::Arc<PropertySnapshotGraph>,
    owners: std::sync::Arc<ArtifactOwnerGraph>,
}

pub(super) struct ArtifactSurfaceInputs<'a> {
    artifact: &'a PaintArtifact,
    snapshots: std::sync::Arc<PropertySnapshotGraph>,
    owners: std::sync::Arc<ArtifactOwnerGraph>,
    cursors: Vec<ArtifactCursor>,
    scroll_scopes: ArtifactScrollMaskScopes,
    candidates: Vec<ArtifactSurfaceCandidate>,
    candidates_by_owner: FxHashMap<NodeKey, Vec<ArtifactSurfaceCandidate>>,
}
impl<'a> ArtifactSurfaceInputs<'a> {
    pub(super) fn with_graphs(
        artifact: &'a PaintArtifact,
        policy: LayerizationPolicy,
        graphs: Option<ArtifactSurfaceInputGraphs>,
    ) -> Result<Self, SurfaceDagError> {
        let ArtifactSurfaceInputGraphs { snapshots, owners } = match graphs {
            Some(graphs) => graphs,
            None => ArtifactSurfaceInputGraphs {
                snapshots: std::sync::Arc::new(PropertySnapshotGraph::try_from_artifact(artifact)?),
                owners: std::sync::Arc::new(ArtifactOwnerGraph::try_from_artifact(artifact)?),
            },
        };
        let scroll_scopes = ArtifactScrollMaskScopes::from_artifact(artifact)?;
        let cursors = artifact_cursors(artifact)?;
        let candidates = derive_artifact_surface_candidates_from_validated(
            artifact, policy, &snapshots, &owners, &cursors,
        )?;
        let mut candidates_by_owner = FxHashMap::<_, Vec<_>>::default();
        for candidate in &candidates {
            candidates_by_owner
                .entry(candidate.target())
                .or_default()
                .push(*candidate);
        }
        Ok(Self {
            artifact,
            snapshots,
            owners,
            cursors,
            scroll_scopes,
            candidates,
            candidates_by_owner,
        })
    }
    pub(super) fn graphs(&self) -> ArtifactSurfaceInputGraphs {
        ArtifactSurfaceInputGraphs {
            snapshots: self.snapshots.clone(),
            owners: self.owners.clone(),
        }
    }
    pub(super) fn requests(&self) -> Result<Vec<ArtifactTransitionRequest>, SurfaceDagError> {
        derive_surface_requests_from_inputs(self)
    }
    pub(super) fn classify(
        &self,
        requests: &[ArtifactTransitionRequest],
    ) -> Result<Vec<ClassifiedTransitionEvent>, TransitionError> {
        super::property_transition::classify_prevalidated_artifact_transitions(
            requests,
            &self.snapshots,
            &self.owners,
            &self.cursors,
        )
    }
    pub(super) fn reconstruct(
        &self,
        events: &[ClassifiedTransitionEvent],
        spatial: &super::ArtifactSpatialProjection,
    ) -> Result<SurfaceDag, SurfaceDagError> {
        reconstruct_surface_from_inputs(self, events, spatial)
    }
    pub(super) fn coverage(
        &self,
        dag: &SurfaceDag,
    ) -> Result<ArtifactSurfaceCoverageForest, SurfaceDagError> {
        derive_surface_coverage_from_inputs(self, dag)
    }
}

fn derive_surface_requests_from_inputs(
    inputs: &ArtifactSurfaceInputs<'_>,
) -> Result<Vec<ArtifactTransitionRequest>, SurfaceDagError> {
    let artifact = inputs.artifact;
    let snapshots = &inputs.snapshots;
    let owners = &inputs.owners;
    let cursors = &inputs.cursors;
    let scroll_scopes = &inputs.scroll_scopes;
    let candidates = &inputs.candidates;
    let artifact_clips = artifact
        .clip_nodes
        .iter()
        .map(|snapshot| (snapshot.id, *snapshot))
        .collect::<FxHashMap<_, _>>();
    let endpoints = artifact
        .owner_property_states
        .iter()
        .map(|snapshot| (snapshot.owner, *snapshot))
        .collect::<FxHashMap<_, _>>();
    let candidate_targets = candidates
        .iter()
        .map(|candidate| (candidate.kind(), candidate.target()))
        .collect::<FxHashMap<_, _>>();
    let mut observed = FxHashMap::<SurfaceDagNodeKind, Vec<DerivedArtifactTransition>>::default();

    let mut witness_owners = Vec::new();
    for candidate in candidates.iter() {
        if witness_owners.last().copied() != Some(candidate.target()) {
            witness_owners.push(candidate.target());
        }
    }

    for witness in witness_owners {
        let endpoint = endpoints
            .get(&witness)
            .copied()
            .ok_or(TransitionError::MissingOwnerPropertyState(witness))?;
        let owner_path = artifact_owner_path(&owners, witness)?;
        let cursor = owners.cursor_for_target(witness, &cursors)?;
        let excluded_scrolls = scroll_scopes.excluded_at(cursor.chunk_index(), Some(witness));
        let walk = walk_artifact_surface_path(
            endpoint.descendants,
            &owner_path,
            &inputs.candidates_by_owner,
            &snapshots,
            &artifact_clips,
            ArtifactSurfaceWalkMode::BoundaryTransition,
            &excluded_scrolls,
            &FxHashMap::default(),
            None,
        )?;
        let cursor = walk
            .edges
            .last()
            .map(|(_, _, to)| *to)
            .unwrap_or(endpoint.descendants);
        let mut local_edges = walk.edges;
        if local_edges.is_empty() {
            return Err(SurfaceDagError::ArtifactTransitionDerivationStalled {
                witness,
                state: cursor,
            });
        }

        let mut projected_paint = endpoint.paint;
        for path_owner in &owner_path {
            // The index keeps each owner's candidates in candidate order.
            for candidate in inputs
                .candidates_by_owner
                .get(path_owner)
                .into_iter()
                .flatten()
                .copied()
            {
                if matches!(candidate.kind(), SurfaceDagNodeKind::ScrollContent {scroll,..} if excluded_scrolls.contains(&scroll))
                {
                    continue;
                }
                match candidate.kind() {
                    SurfaceDagNodeKind::Transform(transform)
                        if projected_paint.transform == Some(transform) =>
                    {
                        projected_paint.transform = None;
                    }
                    SurfaceDagNodeKind::Effect(effect)
                        if projected_paint.effect == Some(effect) =>
                    {
                        projected_paint.effect = None;
                    }
                    SurfaceDagNodeKind::ScrollContent { scroll, .. }
                        if projected_paint.scroll == Some(scroll) =>
                    {
                        projected_paint.scroll = None;
                    }
                    SurfaceDagNodeKind::Transform(_)
                    | SurfaceDagNodeKind::Effect(_)
                    | SurfaceDagNodeKind::ScrollContent { .. } => {}
                }
            }
        }

        if cursor.transform != projected_paint.transform
            || cursor.effect != projected_paint.effect
            || cursor.scroll != projected_paint.scroll
        {
            return Err(SurfaceDagError::ArtifactTransitionTerminalMismatch {
                witness,
                expected: projected_paint,
                actual: cursor,
            });
        }
        if cursor != projected_paint {
            let (_, _, terminal) = local_edges
                .last_mut()
                .expect("a surface-bearing witness matched at least one candidate");
            terminal.clip = projected_paint.clip;
            terminal.layout_position = projected_paint.layout_position;
            terminal.visual_offset = projected_paint.visual_offset;
        }

        for (kind, from, to) in local_edges {
            observed
                .entry(kind)
                .or_default()
                .push(DerivedArtifactTransition { witness, from, to });
        }
    }

    let mut derived = FxHashMap::<SurfaceDagNodeKind, DerivedArtifactTransition>::default();
    for candidate in candidates.iter() {
        let kind = candidate.kind();
        let observations = observed
            .get(&kind)
            .ok_or(SurfaceDagError::MissingArtifactTransition { kind })?;
        let mut deepest = observations[0];
        let mut incomparable = None;
        for next in observations.iter().copied().skip(1) {
            if deepest.witness == next.witness {
                if deepest.from != next.from || deepest.to != next.to {
                    return Err(SurfaceDagError::ConflictingArtifactTransition {
                        kind,
                        first_witness: deepest.witness,
                        conflicting_witness: next.witness,
                    });
                }
                continue;
            }
            if !consumed_dimensions_match(kind, deepest, next) {
                return Err(SurfaceDagError::ConflictingArtifactTransition {
                    kind,
                    first_witness: deepest.witness,
                    conflicting_witness: next.witness,
                });
            }
            if owner_is_ancestor_of(&owners, deepest.witness, next.witness)? {
                deepest = next;
            } else if !owner_is_ancestor_of(&owners, next.witness, deepest.witness)? {
                incomparable.get_or_insert((deepest.witness, next.witness));
            }
        }
        let edge = if let Some((first_witness, conflicting_witness)) = incomparable {
            observations
                .iter()
                .copied()
                .find(|edge| {
                    edge.witness
                        == candidate_targets
                            .get(&kind)
                            .copied()
                            .expect("every candidate kind has one target")
                })
                .ok_or(SurfaceDagError::ConflictingArtifactTransition {
                    kind,
                    first_witness,
                    conflicting_witness,
                })?
        } else {
            deepest
        };
        derived.insert(kind, edge);
    }

    candidates
        .into_iter()
        .map(|candidate| {
            let edge = derived.get(&candidate.kind()).copied().ok_or(
                SurfaceDagError::MissingArtifactTransition {
                    kind: candidate.kind(),
                },
            )?;
            Ok(ArtifactTransitionRequest::new(
                candidate.target(),
                edge.from,
                edge.to,
            ))
        })
        .collect()
}

fn surface_kind_family(kind: SurfaceDagNodeKind) -> u8 {
    match kind {
        SurfaceDagNodeKind::Transform(_) => 0,
        SurfaceDagNodeKind::Effect(_) => 1,
        SurfaceDagNodeKind::ScrollContent { .. } => 2,
    }
}

fn append_coverage_span(
    steps: &mut Vec<ArtifactSurfaceCoverageStep>,
    chunk_index: usize,
    op_range: Range<usize>,
    localized_state: PropertyTreeState,
    local_clips: &[ClipNodeSnapshot],
) {
    if let Some(ArtifactSurfaceCoverageStep::ArtifactSpan(span)) = steps.last_mut()
        && span.chunk_range.end == chunk_index
        && span.op_range.end == op_range.start
    {
        span.chunk_range.end = chunk_index + 1;
        span.op_range.end = op_range.end;
        span.localized_states.push(localized_state);
        for clip in local_clips {
            if !span
                .local_clips
                .iter()
                .any(|existing| existing.id == clip.id)
            {
                span.local_clips.push(*clip);
            }
        }
        return;
    }
    steps.push(ArtifactSurfaceCoverageStep::ArtifactSpan(
        ArtifactSurfaceCoverageSpan {
            chunk_range: chunk_index..chunk_index + 1,
            op_range,
            localized_states: vec![localized_state],
            local_clips: local_clips.to_vec(),
        },
    ));
}

fn append_coverage_span_to_target(
    roots: &mut [ArtifactSurfaceCoverageRoot],
    nodes: &mut [ArtifactSurfaceCoverageNode],
    target: SurfaceDagTargetId,
    chunk_index: usize,
    op_range: Range<usize>,
    localized_state: PropertyTreeState,
    local_clips: &[ClipNodeSnapshot],
) {
    let steps = match target {
        SurfaceDagTargetId::SceneRoot(root) => &mut roots[root.index()].steps,
        SurfaceDagTargetId::Surface(surface) => &mut nodes[surface.index()].steps,
    };
    append_coverage_span(steps, chunk_index, op_range, localized_state, local_clips);
}

/// Returns the ScrollContent surface whose own boundary-mask sentinel this
/// chunk represents. That mask clips the composite in the receiver; it is not
/// part of the detached surface's offset-zero resident raster program.
fn scroll_boundary_mask_surface(
    chunk: &PaintChunk,
    logical_chain: &[SurfaceDagNodeId],
    surface_dag: &SurfaceDag,
) -> Result<Option<SurfaceDagNodeId>, SurfaceDagError> {
    if chunk.id.slot != RETAINED_CHILD_MASK_SLOT {
        return Ok(None);
    }
    for surface in logical_chain.iter().rev().copied() {
        let node = surface_dag.surface_node(surface)?;
        if matches!(
            node.kind,
            SurfaceDagNodeKind::ScrollContent { scroll, .. } if scroll.0 == chunk.id.owner
        ) {
            return Ok(Some(surface));
        }
    }
    Ok(None)
}

fn derive_surface_coverage_from_inputs(
    inputs: &ArtifactSurfaceInputs<'_>,
    surface_dag: &SurfaceDag,
) -> Result<ArtifactSurfaceCoverageForest, SurfaceDagError> {
    let artifact = inputs.artifact;
    let snapshots = &inputs.snapshots;
    let owners = &inputs.owners;
    let scroll_scopes = &inputs.scroll_scopes;
    let candidates = &inputs.candidates;
    // Copies for escaping content follow the original surfaces.
    let originals = surface_dag
        .nodes
        .iter()
        .take_while(|node| node.escape_clip.is_none())
        .count();
    if candidates.len() != originals
        || surface_dag.nodes[originals..]
            .iter()
            .any(|node| node.escape_clip.is_none())
    {
        return Err(SurfaceDagError::TransitionCount {
            candidates: candidates.len(),
            events: originals,
        });
    }
    for (index, (candidate, node)) in candidates.iter().zip(&surface_dag.nodes).enumerate() {
        if candidate.target() != node.target {
            return Err(SurfaceDagError::TransitionTarget {
                index,
                expected: candidate.target(),
                actual: node.target,
            });
        }
        if candidate.cursor() != node.cursor {
            return Err(SurfaceDagError::TransitionCursor {
                index,
                expected: candidate.cursor(),
                actual: node.cursor,
            });
        }
        if candidate.kind() != node.kind {
            return Err(SurfaceDagError::TransitionKind {
                index,
                expected: candidate.kind(),
            });
        }
    }

    let artifact_clips = artifact
        .clip_nodes
        .iter()
        .map(|snapshot| (snapshot.id, *snapshot))
        .collect::<FxHashMap<_, _>>();
    let node_by_kind = surface_dag
        .nodes
        .iter()
        .map(|node| ((node.kind, node.escape_clip), node.id))
        .collect::<FxHashMap<_, _>>();
    let owner_clips = original_owner_clips(surface_dag);
    let escape_scopes = EscapeScopes::new(inputs, &artifact_clips, &owner_clips)?;
    let mut roots = surface_dag
        .roots
        .iter()
        .map(|root| ArtifactSurfaceCoverageRoot {
            scene_root: root.id,
            steps: Vec::new(),
        })
        .collect::<Vec<_>>();
    let mut nodes = surface_dag
        .nodes
        .iter()
        .map(|node| ArtifactSurfaceCoverageNode {
            surface: node.id,
            steps: Vec::new(),
            receiver_mask_envelope_ranges: Vec::new(),
            clip_closure: node
                .clip_rebase
                .map(|rebase| SurfaceDagClipClosureProjection {
                    receiver_clip: rebase.receiver_clip,
                    local_clips: Vec::new(),
                }),
        })
        .collect::<Vec<_>>();
    let mut closure_clip_ids = vec![FxHashSet::default(); nodes.len()];
    let mut nested_inserted = vec![false; nodes.len()];

    for (chunk_index, chunk) in artifact.chunks.iter().enumerate() {
        let owner_path = artifact_owner_path(&owners, chunk.owner)?;
        let excluded_scrolls = scroll_scopes.excluded_at(chunk_index, None);
        let walk = walk_artifact_surface_path(
            chunk.properties,
            &owner_path,
            &inputs.candidates_by_owner,
            &snapshots,
            &artifact_clips,
            ArtifactSurfaceWalkMode::ChunkCoverage,
            &excluded_scrolls,
            &owner_clips,
            escape_scopes.as_ref().map(|scopes| (scopes, chunk_index)),
        )?;
        let matched_ids = walk
            .matched
            .iter()
            .filter_map(|kind| node_by_kind.get(kind).copied())
            .collect::<Vec<_>>();
        let matched_set = matched_ids.iter().copied().collect::<FxHashSet<_>>();

        let scene_root =
            SurfaceDagSceneRootId::from_scene_target(owners.scene_target(chunk.owner)?);
        let logical_chain = if let Some(innermost) = matched_ids.last().copied() {
            let mut reversed = Vec::new();
            let mut cursor = SurfaceDagTargetId::Surface(innermost);
            let mut descendant_kind = surface_dag.surface_node(innermost)?.kind;
            loop {
                match cursor {
                    SurfaceDagTargetId::SceneRoot(root) => {
                        if root != scene_root {
                            return Err(SurfaceDagError::NonReceiverClosedChunkSurfaceChain {
                                chunk_index,
                                surface: innermost,
                                expected_receiver: SurfaceDagTargetId::SceneRoot(scene_root),
                            });
                        }
                        break;
                    }
                    SurfaceDagTargetId::Surface(id) => {
                        let node = surface_dag.surface_node(id)?;
                        if !matched_set.contains(&id)
                            && surface_kind_family(node.kind)
                                != surface_kind_family(descendant_kind)
                        {
                            return Err(SurfaceDagError::NonReceiverClosedChunkSurfaceChain {
                                chunk_index,
                                surface: innermost,
                                expected_receiver: SurfaceDagTargetId::Surface(id),
                            });
                        }
                        reversed.push(id);
                        descendant_kind = node.kind;
                        cursor = node.receiver;
                    }
                }
            }
            if matched_ids.iter().any(|id| !reversed.contains(id)) {
                return Err(SurfaceDagError::NonReceiverClosedChunkSurfaceChain {
                    chunk_index,
                    surface: innermost,
                    expected_receiver: surface_dag.surface_node(innermost)?.receiver,
                });
            }
            reversed.reverse();
            reversed
        } else {
            Vec::new()
        };

        for ((kind, escape), clips) in &walk.local_clips {
            let Some(surface) = node_by_kind.get(&(*kind, *escape)).copied() else {
                continue;
            };
            let Some(closure) = nodes[surface.index()].clip_closure.as_mut() else {
                continue;
            };
            for clip in clips {
                if closure_clip_ids[surface.index()].insert(clip.id) {
                    closure.local_clips.push(*clip);
                } else if !closure.local_clips.iter().any(|existing| existing == clip) {
                    return Err(SurfaceDagError::ClipRebaseOutsideBoundary {
                        live: Some(clip.id),
                        boundary: match kind {
                            SurfaceDagNodeKind::ScrollContent { contents_clip, .. } => {
                                *contents_clip
                            }
                            _ => clip.id,
                        },
                    });
                }
            }
        }

        let boundary_mask_surface =
            scroll_boundary_mask_surface(chunk, &logical_chain, surface_dag)?;
        if let Some(surface) = boundary_mask_surface
            && chunk.id.phase == PaintNodePhase::BeforeChildren
        {
            nodes[surface.index()]
                .receiver_mask_envelope_ranges
                .push(chunk_index..chunk_index + 1);
        }
        let direct_target = boundary_mask_surface
            .map(|surface| surface_dag.nodes[surface.index()].receiver)
            .unwrap_or_else(|| {
                logical_chain
                    .last()
                    .copied()
                    .map(SurfaceDagTargetId::Surface)
                    .unwrap_or(SurfaceDagTargetId::SceneRoot(scene_root))
            });
        let direct_local_clips = match direct_target {
            SurfaceDagTargetId::SceneRoot(_) => &[][..],
            SurfaceDagTargetId::Surface(surface) => walk
                .local_clips
                .iter()
                .find(|(kind, _)| node_by_kind.get(kind) == Some(&surface))
                .map(|(_, clips)| clips.as_slice())
                .unwrap_or(&[]),
        };

        // The opening boundary mask must execute in the receiver before the
        // nested ScrollContent composite. Its closing sentinel is appended
        // after the nested step below. Ordinary chunks keep their existing
        // direct-after-nesting order.
        if boundary_mask_surface.is_some() && chunk.id.phase == PaintNodePhase::BeforeChildren {
            append_coverage_span_to_target(
                &mut roots,
                &mut nodes,
                direct_target,
                chunk_index,
                chunk.op_range.clone(),
                walk.localized_state,
                direct_local_clips,
            );
        }

        for surface in &logical_chain {
            if nested_inserted[surface.index()] {
                continue;
            }
            let receiver = surface_dag.surface_node(*surface)?.receiver;
            match receiver {
                SurfaceDagTargetId::SceneRoot(root) => roots[root.index()]
                    .steps
                    .push(ArtifactSurfaceCoverageStep::NestedSurface(*surface)),
                SurfaceDagTargetId::Surface(parent) => nodes[parent.index()]
                    .steps
                    .push(ArtifactSurfaceCoverageStep::NestedSurface(*surface)),
            }
            nested_inserted[surface.index()] = true;
        }

        if boundary_mask_surface.is_none() || chunk.id.phase == PaintNodePhase::AfterChildren {
            append_coverage_span_to_target(
                &mut roots,
                &mut nodes,
                direct_target,
                chunk_index,
                chunk.op_range.clone(),
                walk.localized_state,
                direct_local_clips,
            )
        }
    }

    Ok(ArtifactSurfaceCoverageForest { roots, nodes })
}

/// Artifact-local attachment invariant between one classified endpoint pair
/// and one surface candidate. This is not an independent source differential:
/// both inputs originate in the artifact. It still rejects event/candidate
/// pairing mistakes because the transition must consume this candidate's
/// specific property id, not merely any property of the same family.
fn transition_consumes_kind(transition: PropertyStateTransition, kind: SurfaceDagNodeKind) -> bool {
    match kind {
        SurfaceDagNodeKind::Transform(transform) => {
            transition.transform.from == Some(transform) && transition.transform.is_changed()
        }
        SurfaceDagNodeKind::Effect(effect) => {
            transition.effect.from == Some(effect) && transition.effect.is_changed()
        }
        SurfaceDagNodeKind::ScrollContent {
            scroll,
            contents_clip,
        } => {
            transition.scroll.from == Some(scroll)
                && transition.scroll.is_changed()
                && transition.clip.from == Some(contents_clip)
                && transition.clip.is_changed()
        }
    }
}

fn transition_states(
    transition: PropertyStateTransition,
) -> (PropertyTreeState, PropertyTreeState) {
    (
        PropertyTreeState {
            transform: transition.transform.from,
            clip: transition.clip.from,
            effect: transition.effect.from,
            scroll: transition.scroll.from,
            layout_position: transition.layout_position.from,
            visual_offset: transition.visual_offset.from,
        },
        PropertyTreeState {
            transform: transition.transform.to,
            clip: transition.clip.to,
            effect: transition.effect.to,
            scroll: transition.scroll.to,
            layout_position: transition.layout_position.to,
            visual_offset: transition.visual_offset.to,
        },
    )
}

fn reconstruct_surface_from_inputs(
    inputs: &ArtifactSurfaceInputs<'_>,
    events: &[ClassifiedTransitionEvent],
    spatial: &super::ArtifactSpatialProjection,
) -> Result<SurfaceDag, SurfaceDagError> {
    let artifact = inputs.artifact;
    let snapshots = &inputs.snapshots;
    let owners = &inputs.owners;
    let scroll_scopes = &inputs.scroll_scopes;
    let candidates = &inputs.candidates;
    let owner_states = artifact
        .owner_property_states
        .iter()
        .map(|state| (state.owner, state.paint))
        .collect::<FxHashMap<_, _>>();
    let roots = derive_surface_dag_scene_roots(&owners)?;
    if candidates.len() != events.len() {
        return Err(SurfaceDagError::TransitionCount {
            candidates: candidates.len(),
            events: events.len(),
        });
    }
    // Keep every co-located boundary, in canonical outer-to-inner order. A
    // closed scroll mask can exclude the innermost scroll surface while its
    // owner's transform/effect still receives overflow-late paint. Building
    // this complete map first also permits leaf-first owner snapshots.
    let mut ids = Vec::with_capacity(candidates.len());
    let mut surfaces_by_owner =
        FxHashMap::<NodeKey, Vec<(SurfaceDagNodeId, SurfaceDagNodeKind)>>::default();
    for (index, candidate) in candidates.iter().enumerate() {
        let id = SurfaceDagNodeId(
            u32::try_from(index).map_err(|_| SurfaceDagError::SurfaceNodeOrdinalOverflow(index))?,
        );
        ids.push(id);
        surfaces_by_owner
            .entry(candidate.target())
            .or_default()
            .push((id, candidate.kind()));
    }

    let transforms = artifact
        .transform_nodes
        .iter()
        .map(|s| (s.id, *s))
        .collect();
    let effects = artifact.effect_nodes.iter().map(|s| (s.id, *s)).collect();
    let scrolls = artifact.scroll_nodes.iter().map(|s| (s.id, *s)).collect();
    let mut previous_id_by_owner = FxHashMap::default();
    let mut nodes = Vec::with_capacity(candidates.len());

    for (index, ((candidate, event), id)) in candidates.into_iter().zip(events).zip(ids).enumerate()
    {
        let scene_root_receiver = candidate.scene_root_receiver();
        let expected_scene_root = candidate.scene_root_ordinal();
        if event.scene_root_ordinal() != expected_scene_root {
            return Err(SurfaceDagError::TransitionSceneRoot {
                index,
                expected: expected_scene_root,
                actual: event.scene_root_ordinal(),
            });
        }
        if event.target() != candidate.target() {
            return Err(SurfaceDagError::TransitionTarget {
                index,
                expected: candidate.target(),
                actual: event.target(),
            });
        }
        if event.cursor() != candidate.cursor() {
            return Err(SurfaceDagError::TransitionCursor {
                index,
                expected: candidate.cursor(),
                actual: event.cursor(),
            });
        }
        let (from, to) = transition_states(event.transition());
        let transition = classify_property_transition(from, to, &snapshots)?;
        if !transition_consumes_kind(transition, candidate.kind()) {
            return Err(SurfaceDagError::TransitionKind {
                index,
                expected: candidate.kind(),
            });
        }

        let owner = candidate.target();
        let receiver = if let Some(id) = previous_id_by_owner.get(&owner).copied() {
            SurfaceDagTargetId::Surface(id)
        } else {
            let excluded_scrolls =
                scroll_scopes.excluded_at(candidate.cursor().chunk_index(), Some(owner));
            let mut cursor = owners.parent(owner)?;
            let mut found = None;
            while let Some(ancestor) = cursor {
                let eligible = surfaces_by_owner.get(&ancestor).and_then(|surfaces| {
                    surfaces.iter().rev().find(|(_, kind)| {
                        !matches!(kind, SurfaceDagNodeKind::ScrollContent { scroll, .. }
                            if excluded_scrolls.contains(scroll))
                    })
                });
                if let Some((id, _)) = eligible {
                    found = Some(*id);
                    break;
                }
                cursor = owners.parent(ancestor)?;
            }
            found.map_or(scene_root_receiver, SurfaceDagTargetId::Surface)
        };
        nodes.push(SurfaceDagNode {
            id,
            target: owner,
            stable_id: owners.stable_id(owner)?,
            cursor: candidate.cursor(),
            owner_properties: *owner_states
                .get(&owner)
                .ok_or(TransitionError::MissingOwnerPropertyState(owner))?,
            kind: candidate.kind(),
            receiver,
            transition,
            clip_rebase: candidate.clip_rebase(),
            transfer: boundary_transfer(
                candidate.kind(),
                transition,
                candidate.clip_rebase(),
                &transforms,
                &effects,
                &scrolls,
                spatial,
            )?,
            escape_clip: None,
        });
        previous_id_by_owner.insert(owner, id);
    }
    add_escape_surfaces(inputs, &mut nodes)?;

    let surface_dag = SurfaceDag { roots, nodes };
    surface_dag.validate_receiver_acyclicity()?;
    Ok(surface_dag)
}

#[cfg(test)]
mod planning_test_support;
#[cfg(test)]
pub(crate) use planning_test_support::derive_artifact_surface_coverage_forest;
#[cfg(test)]
pub(crate) use planning_test_support::derive_artifact_surface_transition_requests;
#[cfg(test)]
pub(crate) use planning_test_support::reconstruct_surface_dag;
