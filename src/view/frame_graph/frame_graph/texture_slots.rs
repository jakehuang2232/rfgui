use super::TextureDesc;
use crate::view::render_pass::render_target::transient_extent;
use rustc_hash::FxHashMap;
use std::borrow::Cow;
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

/// Everything that decides which allocation a texture gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SlotDesc<'a> {
    pub(super) width: u32,
    pub(super) height: u32,
    /// Shares only with textures of the same size.
    exact_extent: bool,
    format: wgpu::TextureFormat,
    dimension: wgpu::TextureDimension,
    usage: wgpu::TextureUsages,
    sample_count: u32,
    label: Option<Cow<'a, str>>,
}

impl<'a> SlotDesc<'a> {
    pub(super) fn new(desc: &'a TextureDesc, sharing: TextureSharing) -> Self {
        let (width, height) = match sharing {
            TextureSharing::Fitting => (desc.width(), desc.height()),
            TextureSharing::SameExtent => transient_extent(desc),
        };
        Self {
            width,
            height,
            exact_extent: desc.requires_exact_extent() || sharing == TextureSharing::SameExtent,
            format: desc.format(),
            dimension: desc.dimension(),
            usage: desc.usage(),
            sample_count: desc.sample_count(),
            label: desc.label().map(Cow::Borrowed),
        }
    }

    pub(super) fn into_owned(self) -> SlotDesc<'static> {
        SlotDesc {
            label: self.label.map(|label| Cow::Owned(label.into_owned())),
            ..self
        }
    }

    pub(super) fn area(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

#[derive(PartialEq, Eq, Hash)]
struct Compatibility<'a> {
    format: wgpu::TextureFormat,
    dimension: wgpu::TextureDimension,
    usage: wgpu::TextureUsages,
    sample_count: u32,
    label: Option<Cow<'a, str>>,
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
        desc: SlotDesc<'a>,
        first_use: usize,
        last_use: usize,
        next_index: usize,
    ) -> usize {
        let area = desc.area();
        let SlotDesc { width, height, .. } = desc;
        let key = Compatibility {
            format: desc.format,
            dimension: desc.dimension,
            usage: desc.usage,
            sample_count: desc.sample_count,
            label: desc.label,
            exact_extent: desc.exact_extent.then_some((width, height)),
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
            area,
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
