use super::TextureDesc;
use crate::view::render_pass::render_target::transient_extent;
use rustc_hash::FxHashMap;
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

/// Which textures may take turns in one allocation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TextureSharing {
    /// Any that fit. Attachments of one pass can end up with different sizes.
    Fitting,
    /// Those that would be allocated with the same size.
    SameExtent,
}

#[derive(PartialEq, Eq, Hash)]
struct Compatibility<'a> {
    format: wgpu::TextureFormat,
    dimension: wgpu::TextureDimension,
    usage: wgpu::TextureUsages,
    sample_count: u32,
    label: Option<&'a str>,
    exact_extent: Option<(u32, u32)>,
}

// Match the original best-fit order, including earliest allocation on ties.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Slot {
    area: u64,
    width: u32,
    height: u32,
    index: usize,
}

#[derive(Default)]
struct Bucket {
    busy: BinaryHeap<Reverse<(usize, Slot)>>,
    available: BTreeSet<Slot>,
}

#[derive(Default)]
pub(super) struct TextureSlots<'a> {
    buckets: FxHashMap<Compatibility<'a>, Bucket>,
}

impl<'a> TextureSlots<'a> {
    /// Visit candidates in nondecreasing first-use order. A slot keeps its
    /// original extent even when a smaller texture temporarily occupies it.
    pub(super) fn assign(
        &mut self,
        desc: &'a TextureDesc,
        sharing: TextureSharing,
        first_use: usize,
        last_use: usize,
        next_index: usize,
    ) -> usize {
        let (width, height) = match sharing {
            TextureSharing::Fitting => (desc.width(), desc.height()),
            TextureSharing::SameExtent => transient_extent(desc),
        };
        let exact = desc.requires_exact_extent() || sharing == TextureSharing::SameExtent;
        let key = Compatibility {
            format: desc.format(),
            dimension: desc.dimension(),
            usage: desc.usage(),
            sample_count: desc.sample_count(),
            label: desc.label(),
            exact_extent: exact.then_some((width, height)),
        };
        let bucket = self.buckets.entry(key).or_default();
        // Two uses in the same pass overlap, even if one is the final use.
        while let Some(&Reverse((end, slot))) = bucket.busy.peek() {
            if end >= first_use {
                break;
            }
            bucket.busy.pop();
            bucket.available.insert(slot);
        }

        let minimum = Slot {
            area: u64::from(width) * u64::from(height),
            width,
            height,
            index: 0,
        };
        // Area alone cannot establish a fit for different aspect ratios.
        let reusable = bucket
            .available
            .range(minimum..)
            .find(|slot| slot.width >= width && slot.height >= height)
            .copied();
        let slot = match reusable {
            Some(slot) => {
                bucket.available.remove(&slot);
                slot
            }
            None => Slot {
                index: next_index,
                ..minimum
            },
        };
        bucket.busy.push(Reverse((last_use, slot)));
        slot.index
    }
}
