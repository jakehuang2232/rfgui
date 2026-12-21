//! A prepared span's chunks, in order, as pieces of shared storage. A span
//! patched from an earlier frame keeps that frame's prepared chunks for every
//! run of recorded chunks it did not change.
use super::PreparedArtifactSurfaceRasterChunk;
#[cfg(test)]
use std::ops::Index;
use std::ops::Range;
use std::sync::Arc;

type Storage = Arc<[PreparedArtifactSurfaceRasterChunk]>;

#[derive(Clone, Default)]
pub(crate) struct PreparedChunks(Arc<Pieces>);

/// The chunks, not how they are stored.
impl std::fmt::Debug for PreparedChunks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

#[derive(Default)]
struct Pieces {
    pieces: Vec<PreparedPiece>,
    /// Where each piece starts among the chunks.
    starts: Vec<usize>,
    len: usize,
}

/// Consecutive prepared chunks inside one storage.
#[derive(Clone)]
pub(crate) struct PreparedPiece {
    storage: Storage,
    range: Range<usize>,
}

impl PreparedPiece {
    fn chunks(&self) -> &[PreparedArtifactSurfaceRasterChunk] {
        &self.storage[self.range.clone()]
    }
}

/// Builds prepared chunks from consecutive ranges of storages, joining
/// ranges that continue each other.
#[derive(Default)]
pub(super) struct PreparedChunksBuilder {
    pieces: Vec<PreparedPiece>,
}

impl PreparedChunksBuilder {
    pub(super) fn push(&mut self, storage: &Storage, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        if let Some(last) = self.pieces.last_mut()
            && Arc::ptr_eq(&last.storage, storage)
            && last.range.end == range.start
        {
            last.range.end = range.end;
            return;
        }
        self.pieces.push(PreparedPiece {
            storage: storage.clone(),
            range,
        });
    }

    /// Once the kept storages hold far more than the span, or are spread
    /// over many allocations, the span is copied into one.
    pub(super) fn finish(mut self) -> PreparedChunks {
        const MAX_STORAGES: usize = 8;
        let len = self
            .pieces
            .iter()
            .map(|piece| piece.range.len())
            .sum::<usize>();
        let mut storages: Vec<&Storage> = Vec::new();
        for piece in &self.pieces {
            if !storages
                .iter()
                .any(|storage| Arc::ptr_eq(storage, &piece.storage))
            {
                storages.push(&piece.storage);
                if storages.len() > MAX_STORAGES {
                    break;
                }
            }
        }
        let retained = storages.iter().map(|storage| storage.len()).sum::<usize>();
        if storages.len() > MAX_STORAGES || (storages.len() > 1 && retained > 2 * len + 64) {
            let storage: Storage = self
                .pieces
                .iter()
                .flat_map(|piece| piece.chunks().iter().cloned())
                .collect();
            self.pieces = vec![PreparedPiece {
                storage,
                range: 0..len,
            }];
        }
        let mut starts = Vec::with_capacity(self.pieces.len());
        let mut start = 0;
        for piece in &self.pieces {
            starts.push(start);
            start += piece.range.len();
        }
        PreparedChunks(Arc::new(Pieces {
            pieces: self.pieces,
            starts,
            len,
        }))
    }
}

impl PreparedChunks {
    #[cfg(test)]
    pub(super) fn from_storage(storage: Storage) -> Self {
        let mut builder = PreparedChunksBuilder::default();
        builder.push(&storage, 0..storage.len());
        builder.finish()
    }

    /// The storage and its range holding the chunks at `range`, if one
    /// storage holds them all.
    pub(super) fn storage_of(&self, range: Range<usize>) -> Option<(&Storage, Range<usize>)> {
        let piece = self.0.starts.partition_point(|start| *start <= range.start);
        let piece = piece.checked_sub(1)?;
        let offset = range.start - self.0.starts[piece];
        let piece = &self.0.pieces[piece];
        let start = piece.range.start + offset;
        let end = start.checked_add(range.len())?;
        (end <= piece.range.end).then_some((&piece.storage, start..end))
    }

    pub(super) fn get(&self, index: usize) -> Option<&PreparedArtifactSurfaceRasterChunk> {
        let (storage, range) = self.storage_of(index..index + 1)?;
        storage.get(range.start)
    }

    /// Whether both are the same prepared chunks, not merely equal ones.
    pub(super) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len
    }

    pub(crate) fn iter(
        &self,
    ) -> impl Iterator<Item = &PreparedArtifactSurfaceRasterChunk> + Clone + '_ {
        self.0.pieces.iter().flat_map(PreparedPiece::chunks)
    }

    #[cfg(test)]
    pub(crate) fn first(&self) -> Option<&PreparedArtifactSurfaceRasterChunk> {
        self.iter().next()
    }
}

#[cfg(test)]
impl Index<usize> for PreparedChunks {
    type Output = PreparedArtifactSurfaceRasterChunk;

    fn index(&self, index: usize) -> &Self::Output {
        self.get(index).expect("prepared chunk index out of range")
    }
}

impl<'a> IntoIterator for &'a PreparedChunks {
    type Item = &'a PreparedArtifactSurfaceRasterChunk;
    type IntoIter = std::iter::FlatMap<
        std::slice::Iter<'a, PreparedPiece>,
        &'a [PreparedArtifactSurfaceRasterChunk],
        fn(&'a PreparedPiece) -> &'a [PreparedArtifactSurfaceRasterChunk],
    >;

    fn into_iter(self) -> Self::IntoIter {
        self.0
            .pieces
            .iter()
            .flat_map(PreparedPiece::chunks as fn(&'a PreparedPiece) -> &'a [_])
    }
}
