//! A prepared chunk's commands as its raster draws them. The commands stay
//! as recorded, or as their opacity-neutralized copy, and move by the
//! chunk's translation only as they are emitted. The same value is the
//! payload part of every resident stamp sealed from the chunk.
use super::*;
use std::sync::{Arc, OnceLock};

/// A run of commands inside one immutable block. Cloning shares the block.
#[derive(Clone)]
pub(crate) struct ChunkOps {
    block: Arc<[PaintOp]>,
    range: Range<usize>,
}

impl std::fmt::Debug for ChunkOps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The commands, not whatever else shares their block.
        self.as_slice().fmt(f)
    }
}

impl ChunkOps {
    /// The recorded commands in `range`. They share the recorder's block when
    /// one block holds them all, and are copied otherwise; `None` when the
    /// range is not inside `ops`.
    pub(crate) fn recorded(
        ops: &super::super::shared_sequence::SharedSequence<PaintOp>,
        range: Range<usize>,
    ) -> Option<Self> {
        if let Some((start, block)) = ops.shared_block_at(range.start)
            && range.start <= range.end
            && range.end - start <= block.len()
        {
            return Some(Self {
                block: block.clone(),
                range: range.start - start..range.end - start,
            });
        }
        ops.get(range).map(|ops| Self::owned(ops.into()))
    }

    pub(crate) fn owned(block: Arc<[PaintOp]>) -> Self {
        Self {
            range: 0..block.len(),
            block,
        }
    }

    pub(crate) fn as_slice(&self) -> &[PaintOp] {
        &self.block[self.range.clone()]
    }
}

/// One chunk's commands and the translation that lands them in its raster.
/// Equal values draw the same pixels: either the same recorded payload under
/// the same translation and neutralization, or, failing that, equal payload
/// identities of the commands as they land (a surface that moves with its
/// content can land the same commands through different steps).
#[derive(Clone, Debug)]
pub(crate) struct ChunkCommands(Arc<Commands>);

struct Commands {
    /// Identity of the recorded commands; the recorder derives it from them,
    /// so equal identities stand for equal commands.
    recorded: PaintPayloadIdentity,
    /// The owner effect opacity removed from every opacity carrier, if any.
    neutralized_opacity_bits: Option<u32>,
    translation: ChunkTranslation,
    /// The recorded commands, or their neutralized copy.
    ops: ChunkOps,
    /// Identity of the commands as they land, built on first need.
    landed: OnceLock<Option<PaintPayloadIdentity>>,
}

impl std::fmt::Debug for Commands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Whether the landed identity was built yet is not part of the value.
        f.debug_struct("ChunkCommands")
            .field("recorded", &self.recorded)
            .field("neutralized_opacity_bits", &self.neutralized_opacity_bits)
            .field("translation", &self.translation)
            .field("ops", &self.ops)
            .finish()
    }
}

impl ChunkCommands {
    /// `landed` is the identity of the commands as they land when the caller
    /// already built it.
    pub(crate) fn new(
        recorded: PaintPayloadIdentity,
        neutralized_opacity_bits: Option<u32>,
        translation: ChunkTranslation,
        ops: ChunkOps,
        landed: Option<PaintPayloadIdentity>,
    ) -> Self {
        Self(Arc::new(Commands {
            recorded,
            neutralized_opacity_bits,
            translation,
            ops,
            landed: landed.map_or_else(OnceLock::new, |landed| OnceLock::from(Some(landed))),
        }))
    }

    /// The commands before translation.
    pub(crate) fn ops(&self) -> &[PaintOp] {
        self.0.ops.as_slice()
    }

    pub(crate) fn translation(&self) -> ChunkTranslation {
        self.0.translation
    }

    /// The commands before translation, sharing their block.
    pub(crate) fn content(&self) -> &ChunkOps {
        &self.0.ops
    }

    /// The identity span preparation rebuilds from the commands moved into
    /// place, rebuilt as preparation rebuilds it. Preparation proved both
    /// steps succeed; `None` only compares unequal.
    fn landed(&self) -> Option<&PaintPayloadIdentity> {
        self.0
            .landed
            .get_or_init(|| {
                crate::view::paint::work_profile::count("landed_payload_rebuilds", 1);
                let ops = self
                    .ops()
                    .iter()
                    .map(|op| self.0.translation.land_for_identity(op))
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                self.0.recorded.rebuild_from_localized_ops(&ops)
            })
            .as_ref()
    }
}

impl PartialEq for ChunkCommands {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (&*self.0, &*other.0);
        Arc::ptr_eq(&self.0, &other.0)
            || (a.translation == b.translation
                && a.neutralized_opacity_bits == b.neutralized_opacity_bits
                && a.recorded == b.recorded)
            || self
                .landed()
                .zip(other.landed())
                .is_some_and(|(a, b)| a == b)
    }
}

impl Eq for ChunkCommands {}
