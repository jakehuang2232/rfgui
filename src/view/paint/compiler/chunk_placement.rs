//! Compiler intake placement. Recorded chunks and their commands stay exactly
//! as the recorder made them; intake only derives, per chunk, the
//! translations that carry its recorded coordinates into viewport space and
//! the bounds they produce. Span preparation is the one place commands are
//! translated: it applies the same steps, then the span's own delta.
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
    fn steps(self) -> impl Iterator<Item = [f32; 2]> {
        self.origin_bits
            .into_iter()
            .chain(self.snap_bits)
            .chain(std::iter::once(self.span_delta_bits))
            .map(|bits| bits.map(f32::from_bits))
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
}

/// One [`ChunkPlacement`] per artifact chunk, by chunk index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ArtifactChunkPlacements(Vec<ChunkPlacement>);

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
                .zip(&other.0)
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
    Ok(ArtifactChunkPlacements(placements))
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
