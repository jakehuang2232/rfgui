//! Single-entry memos for immutable text inputs, never for live tree authority.
//! Holding strong Arcs prevents address reuse and forces copy-on-write mutations
//! to acquire a different identity. Dirty flags are not an invalidation key.
//! This keeps one CPU payload per Text; it trades bounded per-owner storage
//! for warm-frame work.
//! A successful payload miss replaces the paint entry; hidden/empty paint or
//! preparation failure leaves it intact. The install entry is replaced only
//! when a new input pair reaches structural comparison. Both release their
//! strong references when Text is dropped, not merely when it leaves the
//! viewport or is removed from an arena and retained by the caller. Other Arc
//! owners may keep the allocations alive. Entry counts are bounded per Text;
//! total bytes are not bounded globally or by the visible working set.
//! Staging uses logical scale 1.0 and no scissor/stencil; DPR and live property
//! scopes are resolved outside this payload and are not memoized here.

use super::{InlineFormattingContext, InlineIfcTextPassPaintInput, Text};
use std::sync::Arc;

pub(super) struct TextPaintMemo {
    pub(super) key: TextPaintKey,
    pub(super) payload: Arc<super::render::PreparedShadowTextPayload>,
}

enum TextPaintSource {
    Standalone(Arc<InlineFormattingContext>),
    Owned(Arc<InlineIfcTextPassPaintInput>),
}

pub(super) struct TextPaintKey {
    source: TextPaintSource,
    bounds: [u32; 4],
    offset: [u32; 2],
    color: [u32; 4],
}

impl TextPaintKey {
    // Called only after the current source has passed visibility, preparation
    // and empty-content checks. Those checks must still run on every lookup.
    pub(super) fn new(
        text: &Text,
        source: &super::render::ShadowTextPaintSource<'_>,
        offset: [f32; 2],
    ) -> Self {
        let bounds = source.bounds;
        Self {
            source: match &text.inline_ifc_owned {
                Some(owned) => TextPaintSource::Owned(owned.paint_input.clone()),
                None => TextPaintSource::Standalone(text.shaped_context.as_ref().unwrap().clone()),
            },
            bounds: [bounds.x, bounds.y, bounds.width, bounds.height].map(f32::to_bits),
            offset: offset.map(f32::to_bits),
            color: source.color.map(f32::to_bits),
        }
    }

    /// Whether `other` differs at most in where and in what color the glyphs
    /// are drawn.
    pub(super) fn has_glyphs_of(&self, other: &Self) -> bool {
        match (&self.source, &other.source) {
            (TextPaintSource::Standalone(a), TextPaintSource::Standalone(b)) => Arc::ptr_eq(a, b),
            (TextPaintSource::Owned(a), TextPaintSource::Owned(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub(super) fn matches(&self, other: &Self) -> bool {
        self.has_glyphs_of(other)
            && self.bounds == other.bounds
            && self.offset == other.offset
            && self.color == other.color
    }
}
