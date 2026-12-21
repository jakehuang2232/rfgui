//! Compiler intake placement. Recorded chunks and their commands stay exactly
//! as the recorder made them; intake only derives, per chunk, the
//! translations that carry its recorded coordinates into viewport space and
//! the bounds they produce. Span preparation proves where the commands land
//! under the same steps and the span's own delta; emission applies them.
use super::*;

/// Why one artifact's chunks could not be placed.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ChunkPlacementError {
    /// A layout-frame chunk names no derivable layout frame, or a chunk's
    /// owner has no snap.
    MissingFrame(NodeKey),
    /// The owner snap chain is invalid.
    Spatial(SpatialProjectionError),
    /// A chunk's command range or translated bounds are malformed.
    InvalidChunk,
}

/// Where one recorded chunk lands in viewport space: the translations applied
/// to its recorded coordinates, in order, and the bounds they produce. The
/// steps stay separate because f32 addition does not associate: each
/// coordinate is the recorded value plus the origin, then plus the snap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChunkPlacement {
    /// A layout-frame chunk's frame origin; for a viewport-frame chunk, the
    /// scroll displacement it takes off its scroll-zero position, or `None`
    /// when that is zero.
    origin_bits: Option<[u32; 2]>,
    /// The owner's pixel snap, or `None` when it is zero.
    snap_bits: Option<[u32; 2]>,
    /// The recorded bounds after both steps.
    bounds_bits: [u32; 4],
}

impl ChunkPlacement {
    /// The placement's translations, in order.
    pub(super) fn steps(self) -> impl Iterator<Item = [f32; 2]> + Clone {
        self.origin_bits
            .into_iter()
            .chain(self.snap_bits)
            .map(|bits| bits.map(f32::from_bits))
    }

    /// The chunk's bounds in viewport space.
    pub(crate) fn bounds_bits(self) -> [u32; 4] {
        self.bounds_bits
    }

    /// A recorded rectangle position in viewport space, translated exactly as
    /// its command is; `None` when it is not finite.
    pub(crate) fn placed_position(self, position: [f32; 2]) -> Option<[f32; 2]> {
        self.steps().try_fold(position, |mut position, delta| {
            translate_nested_scroll_position(&mut position, delta).map(|()| position)
        })
    }

    /// The complete translation of this chunk into a raster target
    /// `span_delta` away from viewport space.
    pub(crate) fn in_span(self, span_delta: [f32; 2]) -> ChunkTranslation {
        ChunkTranslation {
            origin_bits: self.origin_bits,
            snap_bits: self.snap_bits,
            span_delta_bits: span_delta.map(f32::to_bits),
        }
    }
}

/// The translations from a chunk's recorded coordinates to its raster
/// target, applied in order: placement origin, owner snap, span delta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChunkTranslation {
    origin_bits: Option<[u32; 2]>,
    snap_bits: Option<[u32; 2]>,
    span_delta_bits: [u32; 2],
}

impl ChunkTranslation {
    #[cfg(test)]
    pub(crate) fn for_test(
        origin: Option<[f32; 2]>,
        snap: Option<[f32; 2]>,
        span_delta: [f32; 2],
    ) -> Self {
        Self {
            origin_bits: origin.map(|point| point.map(f32::to_bits)),
            snap_bits: snap.map(|point| point.map(f32::to_bits)),
            span_delta_bits: span_delta.map(f32::to_bits),
        }
    }

    /// The span delta, the last step.
    pub(crate) fn span_delta(self) -> [f32; 2] {
        self.span_delta_bits.map(f32::from_bits)
    }

    /// The steps in order: the placement origin and the owner snap when
    /// present, then the span delta, which is always applied.
    fn step_slots(self) -> [Option<[f32; 2]>; 3] {
        [self.origin_bits, self.snap_bits, Some(self.span_delta_bits)]
            .map(|bits| bits.map(|bits| bits.map(f32::from_bits)))
    }

    fn steps(self) -> impl Iterator<Item = [f32; 2]> {
        self.step_slots().into_iter().flatten()
    }

    /// `point` moved through every step with the arithmetic of
    /// [`localize_artifact_surface_op_in_place`]: one f32 addition per step
    /// and axis. Span preparation proved every position a chunk draws finite
    /// after it.
    pub(crate) fn apply(self, point: [f32; 2]) -> [f32; 2] {
        self.steps().fold(point, |point, delta| {
            [point[0] + delta[0], point[1] + delta[1]]
        })
    }

    /// The same steps, applied by a text pass to its fragment origins.
    pub(crate) fn text_origins(self) -> crate::view::render_pass::text_pass::TextOriginTranslation {
        crate::view::render_pass::text_pass::TextOriginTranslation::new(self.step_slots())
    }

    /// Moves one recorded command through every step in turn. On an error
    /// the command may already have moved.
    pub(crate) fn translate_op_in_place(
        self,
        op: &mut PaintOp,
    ) -> Result<(), ArtifactSurfaceLocalizationError> {
        self.steps()
            .try_for_each(|delta| localize_artifact_surface_op_in_place(op, delta))
    }

    /// A copy of `op` landed for rebuilding a payload identity: moved as
    /// [`Self::translate_op_in_place`] moves it, except that a glyph run
    /// stays shared and unmoved while its frozen identity moves, which is all
    /// a payload rebuild reads of it. Never drawn. Any other command runs
    /// through the localizer and fails as it does; a glyph run must have
    /// passed [`Self::check_op`] first.
    pub(crate) fn land_for_identity(
        self,
        op: &PaintOp,
    ) -> Result<PaintOp, ArtifactSurfaceLocalizationError> {
        if let PaintOp::PreparedText(text) = op {
            return self
                .steps()
                .try_fold(text.clone(), |text, delta| {
                    text.with_translated_identity(delta)
                })
                .map(PaintOp::PreparedText)
                .ok_or(ArtifactSurfaceLocalizationError::InvalidLocalizedOp(
                    ArtifactSurfacePaintOpKind::Text,
                ));
        }
        let mut op = op.clone();
        self.translate_op_in_place(&mut op)?;
        Ok(op)
    }

    /// The error [`Self::translate_op_in_place`] raises for `op`, found
    /// without moving or copying anything. Only positional conditions are
    /// checked: every other field of `op` must already have passed the same
    /// localization, under any translation, so it cannot fail here.
    ///
    /// Per step the localizer rejects a non-finite delta, then a command
    /// carrying its own clip, then a moved command its validator rejects.
    /// Apart from fields translation leaves alone, a validator rejects
    /// exactly a moved position that is not finite, or a moved rectangle
    /// whose far corner is not; this replays those conditions per step.
    pub(crate) fn check_op(self, op: &PaintOp) -> Result<(), ArtifactSurfaceLocalizationError> {
        let mut steps = [[0.0_f32; 2]; 3];
        let mut count = 0;
        for step in self.steps() {
            steps[count] = step;
            count += 1;
        }
        let steps = &steps[..count];
        let kind = artifact_surface_paint_op_kind(op);
        let non_finite_step = steps
            .iter()
            .position(|delta| !delta.iter().all(|value| value.is_finite()));
        let embedded_clip = match op {
            PaintOp::PreparedText(text) => {
                text.params.scissor_rect.is_some() || text.params.stencil_clip_id.is_some()
            }
            PaintOp::PreparedImage(image) => image.params.scissor_rect.is_some(),
            PaintOp::PreparedSvg(svg) => svg.params.scissor_rect.is_some(),
            PaintOp::PreparedGpu(gpu) => gpu.params.scissor_rect.is_some(),
            PaintOp::DrawRect(_)
            | PaintOp::PreparedInlineIfcDecoration(_)
            | PaintOp::PreparedShadow(_)
            | PaintOp::PreparedScrollbarOverlay(_) => false,
        };
        if embedded_clip {
            return Err(if non_finite_step == Some(0) {
                ArtifactSurfaceLocalizationError::NonFiniteTranslation
            } else {
                ArtifactSurfaceLocalizationError::EmbeddedClip(kind)
            });
        }
        // A non-finite delta makes every moved position non-finite at its
        // own step, so the command never fails later than that step.
        let failing_step = first_failing_step(op, steps);
        if let Some(step) = non_finite_step
            && failing_step.is_none_or(|failing| step <= failing)
        {
            return Err(ArtifactSurfaceLocalizationError::NonFiniteTranslation);
        }
        match failing_step {
            Some(_) => Err(ArtifactSurfaceLocalizationError::InvalidLocalizedOp(kind)),
            None => Ok(()),
        }
    }

    /// Whether every rectangle in `ops`, once moved, has a finite far corner.
    /// Rebuilding a payload identity from moved commands requires it, and it
    /// is the one condition of that rebuild the moved positions decide.
    pub(crate) fn rect_extents_finite(self, ops: &[PaintOp]) -> bool {
        ops.iter().all(|op| match op {
            PaintOp::DrawRect(rect) => {
                let position = self.apply(rect.params.position);
                (position[0] + rect.params.size[0]).is_finite()
                    && (position[1] + rect.params.size[1]).is_finite()
            }
            _ => true,
        })
    }
}

/// The first of `steps` after which `op`, moved once per step, has a
/// position that is not finite or a rectangle whose far corner is not.
fn first_failing_step(op: &PaintOp, steps: &[[f32; 2]]) -> Option<usize> {
    let track = |mut point: [f32; 2], size: Option<[f32; 2]>| {
        steps.iter().position(|delta| {
            point = [point[0] + delta[0], point[1] + delta[1]];
            !point.iter().all(|value| value.is_finite())
                || size.is_some_and(|size| {
                    !((point[0] + size[0]).is_finite() && (point[1] + size[1]).is_finite())
                })
        })
    };
    let rect = |params: &crate::view::render_pass::draw_rect_pass::RectPassParams| {
        track(params.position, Some(params.size))
    };
    let shadow = |shape: &crate::view::render_pass::ShadowShape| track([shape.x, shape.y], None);
    let texture =
        |params: &crate::view::render_pass::texture_composite_pass::TextureCompositeParams| {
            let size_finite = params.bounds[2].is_finite() && params.bounds[3].is_finite();
            let bounds = if size_finite {
                track([params.bounds[0], params.bounds[1]], None)
            } else {
                Some(0)
            };
            bounds
                .into_iter()
                .chain(
                    params
                        .quad_positions
                        .iter()
                        .flatten()
                        .filter_map(|point| track(*point, None)),
                )
                .min()
        };
    match op {
        PaintOp::DrawRect(op) => track(op.params.position, None),
        PaintOp::PreparedInlineIfcDecoration(op) => rect(&op.fill)
            .into_iter()
            .chain(op.border.as_ref().and_then(rect))
            .min(),
        PaintOp::PreparedShadow(op) => shadow(&op.shape),
        PaintOp::PreparedScrollbarOverlay(op) => [
            shadow(&op.track_shadow.shape),
            rect(&op.track.params),
            shadow(&op.thumb_shadow.shape),
            rect(&op.thumb.params),
        ]
        .into_iter()
        .chain(op.secondary_axis().into_iter().flat_map(
            |(track_shadow, track, thumb_shadow, thumb)| {
                [
                    shadow(&track_shadow.shape),
                    rect(&track.params),
                    shadow(&thumb_shadow.shape),
                    rect(&thumb.params),
                ]
            },
        ))
        .flatten()
        .min(),
        PaintOp::PreparedText(op) => op.first_failing_translation(steps),
        PaintOp::PreparedImage(op) => texture(&op.params),
        PaintOp::PreparedSvg(op) => texture(&op.params),
        PaintOp::PreparedGpu(op) => texture(&op.params),
    }
}

/// One [`ChunkPlacement`] per artifact chunk, by chunk index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ArtifactChunkPlacements(std::sync::Arc<[ChunkPlacement]>);

impl ArtifactChunkPlacements {
    pub(crate) fn get(&self, index: usize) -> Option<ChunkPlacement> {
        self.0.get(index).copied()
    }

    pub(crate) fn range(&self, range: Range<usize>) -> Option<&[ChunkPlacement]> {
        self.0.get(range)
    }

    /// Whether every chunk lands with the same viewport bounds.
    pub(crate) fn bounds_match(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .iter()
                .zip(other.0.iter())
                .all(|(a, b)| a.bounds_bits == b.bounds_bits)
    }
}

/// Places every layout-frame chunk at its frame's origin and every
/// viewport-frame chunk at its scroll displacement, then every chunk at its
/// owner's paint offset snapped to the physical pixel grid of
/// `scale_factor`. Neither the chunks nor their commands change.
pub(crate) fn place_artifact_chunks(
    artifact: &PaintArtifact,
    spatial: &super::super::ArtifactSpatialProjection,
    scale_factor: f32,
) -> Result<ArtifactChunkPlacements, ChunkPlacementError> {
    let _profile = crate::view::paint::work_profile::scope("place_artifact_chunks");
    let snaps = spatial
        .owner_paint_offsets(scale_factor)
        .map_err(ChunkPlacementError::Spatial)?;
    let mut placements = Vec::with_capacity(artifact.chunks.len());
    for chunk in artifact.chunks.iter() {
        // Commands are translated only where a span reads them, and a warm
        // span reads none, so every range is proved against the commands here.
        if chunk.op_range.start > chunk.op_range.end || chunk.op_range.end > artifact.ops.len() {
            return Err(ChunkPlacementError::InvalidChunk);
        }
        placements.push(chunk_placement(chunk, spatial, &snaps)?);
    }
    Ok(ArtifactChunkPlacements(placements.into()))
}

fn chunk_placement(
    chunk: &super::super::PaintChunk,
    spatial: &super::super::ArtifactSpatialProjection,
    snaps: &FxHashMap<NodeKey, [f32; 2]>,
) -> Result<ChunkPlacement, ChunkPlacementError> {
    let missing = ChunkPlacementError::MissingFrame(chunk.owner);
    let origin = match chunk.frame {
        // Recorded at the scroll-zero position of whatever scrolls it.
        super::super::PaintChunkFrame::Viewport => {
            let displacement = spatial
                .scroll_displacement(chunk.properties.scroll)
                .ok_or(missing)?;
            (displacement != glam::Vec2::ZERO).then(|| (-displacement).to_array())
        }
        super::super::PaintChunkFrame::Layout => Some(
            chunk
                .properties
                .layout_position
                .and_then(|frame| spatial.frame_origin(frame.0))
                .ok_or(missing)?,
        ),
    };
    let snap = *snaps.get(&chunk.owner).ok_or(missing)?;
    let mut placement = ChunkPlacement {
        origin_bits: origin.map(|origin| origin.map(f32::to_bits)),
        snap_bits: (snap.map(f32::to_bits) != [0.0_f32.to_bits(); 2])
            .then(|| snap.map(f32::to_bits)),
        bounds_bits: [0; 4],
    };
    let bounds = chunk
        .translated_bounds(placement.steps())
        .ok_or(ChunkPlacementError::InvalidChunk)?;
    placement.bounds_bits = [bounds.x, bounds.y, bounds.width, bounds.height].map(f32::to_bits);
    Ok(placement)
}
