//! Project a validated opacity leaf into the scene root at its original
//! painter position. Logical coverage stays intact for structural replay.
use super::*;
use crate::view::paint::compiler::ArtifactChunkPlacements;
use crate::view::paint::{DrawRectOp, PaintOp};
use crate::view::render_pass::draw_rect_pass::RectRenderMode;

pub(in crate::view::paint) struct DirectOpacity {
    sources: Vec<bool>,
}

impl DirectOpacity {
    pub(in crate::view::paint) fn resolve(
        dag: &SurfaceDag,
        coverage: &ArtifactSurfaceCoverageForest,
        artifact: &PaintArtifact,
        placements: &ArtifactChunkPlacements,
        can_draw: impl Fn(&DrawRectOp, [f32; 2]) -> bool,
    ) -> Self {
        let mut sources = Vec::new();
        if !artifact.effect_nodes.is_empty() {
            let effects: FxHashMap<_, _> =
                artifact.effect_nodes.iter().map(|e| (e.id, e)).collect();
            for root in &coverage.roots {
                for step in &root.steps {
                    let ArtifactSurfaceCoverageStep::NestedSurface(id) = *step else {
                        continue;
                    };
                    let Some(node) = dag.nodes.get(id.index()) else {
                        continue;
                    };
                    let SurfaceDagNodeKind::Effect(effect) = node.kind else {
                        continue;
                    };
                    if node.receiver != SurfaceDagTargetId::SceneRoot(root.scene_root)
                        || node.owner_properties.clip.is_some()
                        || node.escape_clip.is_some()
                        || node.clip_rebase.is_some()
                        || node.transition.clip.from.is_some()
                        || node.transition.clip.to.is_some()
                    {
                        continue;
                    }
                    let (Some(effect), Some(content)) =
                        (effects.get(&effect), coverage.nodes.get(id.index()))
                    else {
                        continue;
                    };
                    if effect.owner == node.target
                        && effect.parent.is_none()
                        && effect.generation != 0
                        && single_fill(artifact, placements, content, effect, &can_draw)
                    {
                        if sources.is_empty() {
                            sources.resize(dag.nodes.len(), false);
                        }
                        sources[id.index()] = true;
                    }
                }
            }
        }
        // A logical child can have no painted chunks and therefore no step
        // in coverage. It still needs its receiver for execution placement.
        if !sources.is_empty() {
            for node in &dag.nodes {
                if let SurfaceDagTargetId::Surface(parent) = node.receiver {
                    sources[parent.index()] = false;
                }
            }
            if !sources.iter().any(|&direct| direct) {
                sources.clear();
            }
        }
        Self { sources }
    }

    pub(super) fn contains(&self, id: SurfaceDagNodeId) -> bool {
        self.sources.get(id.index()).copied().unwrap_or(false)
    }

    // Geometry equality alone does not imply the same draw operation.
    pub(in crate::view::paint) fn matches(&self, order: &SurfaceDagExecutionOrder) -> bool {
        if self.sources.is_empty() {
            return order.projected_roots.is_none();
        }
        order.decisions.iter().all(|decision| {
            self.contains(decision.source)
                == (decision.outcome == SurfaceMaterializationOutcome::DirectOpacity)
        })
    }

    pub(super) fn project_roots(
        &self,
        coverage: &ArtifactSurfaceCoverageForest,
    ) -> Option<Vec<ArtifactSurfaceCoverageRoot>> {
        if self.sources.is_empty() {
            return None;
        }
        let mut roots = Vec::with_capacity(coverage.roots.len());
        for root in &coverage.roots {
            let mut steps = Vec::new();
            for step in &root.steps {
                if let ArtifactSurfaceCoverageStep::NestedSurface(id) = *step
                    && self.contains(id)
                {
                    let [ArtifactSurfaceCoverageStep::ArtifactSpan(span)] =
                        coverage.nodes[id.index()].steps.as_slice()
                    else {
                        unreachable!("direct opacity requires one span");
                    };
                    // The logical walk already consumed the effect. The op
                    // retains its baked alpha and root preparation leaves it intact.
                    append_coverage_span(
                        &mut steps,
                        span.chunk_range.start,
                        span.op_range.clone(),
                        span.localized_states[0],
                        &[],
                    );
                } else {
                    steps.push(step.clone());
                }
            }
            roots.push(ArtifactSurfaceCoverageRoot {
                scene_root: root.scene_root,
                steps,
            });
        }
        Some(roots)
    }
}

/// `can_draw` receives the fill's placed viewport position.
fn single_fill(
    artifact: &PaintArtifact,
    placements: &ArtifactChunkPlacements,
    content: &ArtifactSurfaceCoverageNode,
    effect: &EffectNodeSnapshot,
    can_draw: &impl Fn(&DrawRectOp, [f32; 2]) -> bool,
) -> bool {
    let [ArtifactSurfaceCoverageStep::ArtifactSpan(span)] = content.steps.as_slice() else {
        return false;
    };
    if !content.receiver_mask_envelope_ranges.is_empty()
        || content.clip_closure.is_some()
        || !span.local_clips.is_empty()
        || span.chunk_range.len() != 1
        || span.op_range.len() != 1
        || span.localized_states.len() != 1
    {
        return false;
    }
    let (Some(chunk), Some(placement)) = (
        artifact.chunks.get(span.chunk_range.start),
        placements.get(span.chunk_range.start),
    ) else {
        return false;
    };
    let local = PropertyTreeState {
        effect: None,
        ..chunk.properties
    };
    if chunk.owner != effect.owner
        || chunk.id.slot == RETAINED_CHILD_MASK_SLOT
        || chunk.op_range != span.op_range
        || chunk.properties.effect != Some(effect.id)
        || local.clip.is_some()
        || local.transform.is_some()
        || local.scroll.is_some()
        || span.localized_states[0] != local
    {
        return false;
    }
    let Some(PaintOp::DrawRect(op)) = artifact.ops.get(span.op_range.start) else {
        return false;
    };
    // A single solid source-over fill scales its premultiplied color and
    // coverage once. Keep opaque depth ordering, gradients, rounded edges and
    // multi-draw groups on their existing paths.
    let p = &op.params;
    let [x, y, width, height] = placement.bounds_bits().map(f32::from_bits);
    let Some(position) = placement.placed_position(p.position) else {
        return false;
    };
    op.mode == RectRenderMode::FillOnly
        && effect.opacity > 0.0
        && effect.opacity < 1.0
        && p.opacity.to_bits() == effect.opacity.to_bits()
        && p.fill_color[3] == 1.0
        && p.gradient.is_none()
        && p.border_gradient.is_none()
        && p.border_widths == [0.0; 4]
        && p.border_radii == [[0.0; 2]; 4]
        && position == [x, y]
        && p.size == [width, height]
        && can_draw(op, position)
}
