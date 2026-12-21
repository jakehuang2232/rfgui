//! Direct command fixtures for low-level paint tests. This code has no
//! production selector, retained planner, residency, or reuse transaction.
//! Retirement acceptance must use the production Viewport and independent
//! expected pixels, never this direct compiler as its geometry/pixel oracle.
use super::*;
use crate::view::base_component::BuildState;

pub(crate) struct ArtifactCompileError {
    state: BuildState,
}

impl ArtifactCompileError {
    fn into_state(self) -> BuildState {
        self.state
    }
}

/// The compiler intake for an artifact compiled outside the production entry:
/// owner-local clips and layout-frame chunks are placed at their frames, and
/// every chunk takes its owner's snap to the physical pixel grid of
/// `scale_factor`.
pub(crate) fn with_placed_geometry(
    artifact: &PaintArtifact,
    scale_factor: f32,
) -> Option<std::borrow::Cow<'_, PaintArtifact>> {
    let spatial = super::super::ArtifactSpatialProjection::try_new(artifact).ok()?;
    if !artifact
        .clip_nodes
        .iter()
        .any(|clip| clip.geometry.is_owner_local())
        && !chunks_move(artifact, &spatial, scale_factor)
    {
        return Some(std::borrow::Cow::Borrowed(artifact));
    }
    let mut placed = placed_chunks(artifact, &spatial, scale_factor)?;
    spatial.place_clips(&mut placed.clip_nodes).ok()?;
    Some(std::borrow::Cow::Owned(placed))
}

/// `artifact` with every chunk and its commands moved by its intake
/// placement into viewport space, as span preparation translates them before
/// any span delta. Payload identities are rebuilt from the moved commands.
fn placed_chunks(
    artifact: &PaintArtifact,
    spatial: &super::super::ArtifactSpatialProjection,
    scale_factor: f32,
) -> Option<PaintArtifact> {
    let placements = super::place_artifact_chunks(artifact, spatial, scale_factor).ok()?;
    let mut ops = artifact.ops.iter().cloned().collect::<Vec<_>>();
    let mut chunks = super::super::shared_sequence::SharedSequence::new();
    for (index, chunk) in artifact.chunks.iter().enumerate() {
        let placement = placements.get(index)?;
        let chunk_ops = ops.get_mut(chunk.op_range.clone())?;
        for op in chunk_ops.iter_mut() {
            for delta in placement.steps() {
                super::localize_artifact_surface_op_in_place(op, delta).ok()?;
            }
        }
        let [x, y, width, height] = placement.bounds_bits().map(f32::from_bits);
        chunks.push(crate::view::paint::PaintChunk {
            frame: crate::view::paint::PaintChunkFrame::Viewport,
            bounds: crate::view::base_component::Rect {
                x,
                y,
                width,
                height,
            },
            payload_identity: match &chunk.payload_identity {
                PaintPayloadIdentity::None => PaintPayloadIdentity::None,
                identity => identity.rebuild_from_localized_ops(chunk_ops)?,
            },
            ..chunk.clone()
        });
    }
    let mut placed_ops = super::super::shared_sequence::SharedSequence::new();
    for op in ops {
        placed_ops.push(op);
    }
    Some(PaintArtifact {
        chunks,
        ops: placed_ops,
        ..artifact.clone()
    })
}

/// `artifact` as the compiler reads it at `scale_factor`: every chunk placed
/// in viewport space at its owner's pixel snap. Owner snaps are then cleared,
/// so compiling the result places nothing a second time.
pub(crate) fn with_placed_chunks(mut artifact: PaintArtifact, scale_factor: f32) -> PaintArtifact {
    let spatial = super::super::ArtifactSpatialProjection::try_new(&artifact)
        .expect("recorded artifacts have derivable frames and owner snaps");
    if chunks_move(&artifact, &spatial, scale_factor) {
        artifact = placed_chunks(&artifact, &spatial, scale_factor)
            .expect("chunks place at their frames and owner snaps");
    }
    for owner in &mut artifact.owner_nodes {
        owner.snap = crate::view::paint::PaintOwnerSnap::INHERIT;
    }
    artifact
}

/// Whether intake moves any chunk: a layout-frame chunk, or one whose owner
/// snaps by a nonzero offset. Fixtures may omit owners of unmoved chunks.
fn chunks_move(
    artifact: &PaintArtifact,
    spatial: &super::super::ArtifactSpatialProjection,
    scale_factor: f32,
) -> bool {
    let Ok(snaps) = spatial.owner_paint_offsets(scale_factor) else {
        return true;
    };
    artifact.chunks.iter().any(|chunk| {
        chunk.frame == crate::view::paint::PaintChunkFrame::Layout
            || snaps
                .get(&chunk.owner)
                .is_some_and(|snap| snap.map(f32::to_bits) != [0.0_f32.to_bits(); 2])
    })
}

/// Test-only direct command compilation for payload and clip unit tests.
pub(crate) fn try_compile_artifact(
    artifact: &PaintArtifact,
    graph: &mut FrameGraph,
    mut ctx: UiBuildContext,
) -> Result<BuildState, ArtifactCompileError> {
    let Some(artifact) = with_placed_geometry(artifact, ctx.viewport().scale_factor()) else {
        return Err(ArtifactCompileError {
            state: ctx.into_state(),
        });
    };
    let artifact = artifact.as_ref();
    let Ok(resolved_clips) = try_resolve_clip_values(artifact) else {
        return Err(ArtifactCompileError {
            state: ctx.into_state(),
        });
    };
    #[cfg(test)]
    ARTIFACT_COMPILE_COUNT.with(|count| count.set(count.get().saturating_add(1)));
    compile_validated_artifact(artifact, resolved_clips, graph, &mut ctx);
    Ok(ctx.into_state())
}

#[cfg(test)]
pub(crate) fn compile_artifact(
    artifact: &PaintArtifact,
    graph: &mut FrameGraph,
    ctx: UiBuildContext,
) -> BuildState {
    match try_compile_artifact(artifact, graph, ctx) {
        Ok(state) => state,
        Err(error) => error.into_state(),
    }
}

fn compile_validated_artifact(
    artifact: &PaintArtifact,
    resolved_clips: Vec<ResolvedClip>,
    graph: &mut FrameGraph,
    ctx: &mut UiBuildContext,
) {
    let mut child_mask_scopes = Vec::new();
    compile_validated_artifact_segment(
        artifact,
        resolved_clips,
        graph,
        ctx,
        &mut child_mask_scopes,
    );
    debug_assert!(child_mask_scopes.is_empty());
}

fn compile_validated_artifact_segment(
    artifact: &PaintArtifact,
    resolved_clips: Vec<ResolvedClip>,
    graph: &mut FrameGraph,
    ctx: &mut UiBuildContext,
    child_mask_scopes: &mut Vec<(
        crate::view::node_arena::NodeKey,
        u8,
        Option<crate::view::render_pass::render_target::GraphicsPassScissor>,
    )>,
) {
    let max_mask_depth = artifact_child_mask_max_depth(
        artifact.chunks.iter().map(|chunk| chunk.id),
        child_mask_scopes.len(),
    );
    if ctx.current_clip_id() as usize + max_mask_depth > u8::MAX as usize {
        return;
    }
    for (chunk, resolved_clip) in artifact.chunks.iter().zip(resolved_clips) {
        let _observed_identity = (&chunk.bounds, chunk.properties, chunk.content_revision);
        if chunk.id.slot == super::super::RETAINED_CHILD_MASK_SLOT {
            let [PaintOp::DrawRect(mask)] = &artifact.ops[chunk.op_range.clone()] else {
                unreachable!("validated retained child-mask chunk owns one rect")
            };
            match chunk.id.phase {
                super::super::PaintNodePhase::BeforeChildren => {
                    let parent_clip_id = ctx.current_clip_id();
                    let child_clip_id = ctx
                        .push_clip_id()
                        .expect("validated retained child-mask depth");
                    // An empty scissor would read as unclipped; a mask outside
                    // the target keeps the incoming one and clips by stencil.
                    let logical_scissor =
                        crate::view::base_component::exact_logical_scissor_for_rect(chunk.bounds);
                    let previous_scissor = ctx.push_graphics_pass_scissor((logical_scissor).map(
                        crate::view::render_pass::render_target::GraphicsPassScissor::Logical,
                    ));
                    let mut pass = DrawRectPass::new(
                        mask.params.clone(),
                        DrawRectInput::default(),
                        DrawRectOutput::default(),
                    );
                    pass.set_render_mode(mask.mode);
                    pass.set_stencil_increment(parent_clip_id);
                    pass.set_color_write_enabled(false);
                    ctx.emit_draw_rect_pass(graph, pass);
                    child_mask_scopes.push((chunk.owner, child_clip_id, previous_scissor));
                }
                super::super::PaintNodePhase::AfterChildren => {
                    let (owner, child_clip_id, previous_scissor) = child_mask_scopes
                        .pop()
                        .expect("validated retained child-mask pairing");
                    debug_assert_eq!(owner, chunk.owner);
                    let mut pass = DrawRectPass::new(
                        mask.params.clone(),
                        DrawRectInput::default(),
                        DrawRectOutput::default(),
                    );
                    pass.set_render_mode(mask.mode);
                    pass.set_stencil_decrement(child_clip_id);
                    pass.set_color_write_enabled(false);
                    ctx.emit_draw_rect_pass(graph, pass);
                    ctx.pop_clip_id();
                    ctx.restore_graphics_pass_scissor(previous_scissor);
                }
            }
            continue;
        }
        let shadow_prefix_len = exact_self_clip_shadow_prefix_len(artifact, chunk).unwrap_or(0);
        let previous_scissor = match (shadow_prefix_len, resolved_clip) {
            (0, ResolvedClip::Unclipped) => None,
            (0, ResolvedClip::Scissor(scissor)) => Some(ctx.replace_graphics_pass_scissor(Some(
                crate::view::render_pass::render_target::GraphicsPassScissor::Logical(scissor),
            ))),
            // Do not enter a graphics scope for an empty clip: in particular,
            // opaque rectangles must not consume DFS depth order.
            (0, ResolvedClip::Empty) => continue,
            // Exact self-clip shadow grammar emits the outer-shadow prefix
            // against the incoming parent scissor. The owner's Replace clip
            // begins only at decoration/media.
            (_, _) => None,
        };
        let mut split_previous_scissor = None;
        for (op_index, op) in artifact.ops[chunk.op_range.clone()].iter().enumerate() {
            if shadow_prefix_len != 0 && op_index == shadow_prefix_len {
                match resolved_clip {
                    ResolvedClip::Unclipped => {}
                    ResolvedClip::Scissor(scissor) => {
                        split_previous_scissor = Some(ctx.replace_graphics_pass_scissor(Some(
                            crate::view::render_pass::render_target::GraphicsPassScissor::Logical(
                                scissor,
                            ),
                        )));
                    }
                    ResolvedClip::Empty => break,
                }
            }
            emit_artifact_surface_paint_op(op, None, graph, ctx);
        }
        if let Some(previous) = split_previous_scissor.or(previous_scissor) {
            ctx.restore_graphics_pass_scissor(previous);
        }
    }
}

/// The deepest child-mask nesting one ordered chunk-id stream reaches.
/// `carried_in_depth` carries the scopes a segment opened in earlier calls.
fn artifact_child_mask_max_depth(
    ids: impl IntoIterator<Item = super::super::PaintChunkId>,
    carried_in_depth: usize,
) -> usize {
    let mut depth = carried_in_depth;
    let mut maximum = 0;
    for id in ids {
        if id.slot != super::super::RETAINED_CHILD_MASK_SLOT {
            continue;
        }
        match id.phase {
            super::super::PaintNodePhase::BeforeChildren => {
                depth = depth.saturating_add(1);
                maximum = maximum.max(depth);
            }
            super::super::PaintNodePhase::AfterChildren => depth = depth.saturating_sub(1),
        }
    }
    maximum
}
