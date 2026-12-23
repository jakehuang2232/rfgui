//! Lets textures that are never in use together take turns in one allocation.

use super::TextureDesc;
use crate::view::render_pass::render_target::transient_extent;
use rustc_hash::FxHashMap;
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

/// What a texture is allocated as. Only equal ones share an allocation, so
/// every texture keeps the size it would have alone.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct SlotDesc<'a> {
    pub(super) width: u32,
    pub(super) height: u32,
    format: wgpu::TextureFormat,
    dimension: wgpu::TextureDimension,
    usage: wgpu::TextureUsages,
    sample_count: u32,
    label: Option<Cow<'a, str>>,
    /// See `ResourceSpan::is_scratch`.
    pub(super) is_scratch: bool,
}

impl<'a> SlotDesc<'a> {
    pub(super) fn new(desc: &'a TextureDesc, is_scratch: bool) -> Self {
        let (width, height) = transient_extent(desc);
        Self {
            width,
            height,
            format: desc.format(),
            dimension: desc.dimension(),
            usage: desc.usage(),
            sample_count: desc.sample_count(),
            label: desc.label().map(Cow::Borrowed),
            is_scratch,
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

/// The allocations made for one kind of texture.
#[derive(Default)]
struct Slots {
    /// By the end of their current use.
    busy: BinaryHeap<Reverse<(usize, usize)>>,
    available: BTreeSet<usize>,
}

#[derive(Default)]
pub(super) struct TextureSlots<'a>(FxHashMap<&'a SlotDesc<'a>, Slots>);

impl<'a> TextureSlots<'a> {
    /// The allocation for a texture: the first one that is free, or else
    /// `next_index`. Textures have to come in the order of their first use.
    pub(super) fn assign(
        &mut self,
        desc: &'a SlotDesc<'a>,
        first_use: usize,
        last_use: usize,
        next_index: usize,
    ) -> usize {
        let slots = self.0.entry(desc).or_default();
        // Two uses in the same step overlap, even if one is the last.
        while let Some(&Reverse((end, index))) = slots.busy.peek() {
            if end >= first_use {
                break;
            }
            slots.busy.pop();
            slots.available.insert(index);
        }
        let index = slots.available.pop_first().unwrap_or(next_index);
        slots.busy.push(Reverse((last_use, index)));
        index
    }
}
