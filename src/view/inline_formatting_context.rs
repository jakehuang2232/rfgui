// P1-P7 staged IFC scaffold. Most primitives are intentionally crate-visible
// before every formal call site is switched, so example builds should not be
// dominated by dead-code warnings while the rollout remains gated.
#![allow(dead_code)]

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use parley::{
    Affinity, Alignment as ParleyAlignment, AlignmentOptions, Cursor as ParleyCursor, FontData,
    FontFamily, FontFamilyName, FontStyle, FontWeight, InlineBox, Layout as ParleyLayout,
    LineHeight, OverflowWrap, PositionedLayoutItem, StyleProperty, TextWrapMode,
};

use crate::style::{FontVariant, srgb_to_linear};
use crate::view::base_component::LAYOUT_FIT_TOLERANCE;
use crate::view::font_system::with_shared_parley_context;

mod caret_index;
mod ellipsis;
mod source_carets;
mod source_texts;
mod text_lines;

pub(crate) use source_carets::InlineIfcSourceCarets;
use source_carets::{InlineIfcCaretCandidate, InlineIfcCaretExtent, InlineIfcPlacedCaret};
pub(crate) use source_texts::InlineIfcSourceTexts;
use source_texts::{BySource, InlineIfcGlyphBox};
pub(crate) use text_lines::InlineIfcTextRule;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcSourceId(pub(crate) u64);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcInput {
    pub(crate) items: Vec<InlineIfcItem>,
    pub(crate) default_style: InlineIfcStyle,
    pub(crate) max_width: Option<f32>,
}

impl InlineIfcInput {
    pub(crate) fn new(items: Vec<InlineIfcItem>) -> Self {
        Self {
            items,
            default_style: InlineIfcStyle::default(),
            max_width: None,
        }
    }

    pub(crate) fn with_max_width(mut self, max_width: f32) -> Self {
        self.max_width = Some(max_width.max(1.0));
        self
    }

    pub(crate) fn cache_key(&self) -> InlineIfcCacheKey {
        self.cache_key_with_layout_options(InlineIfcLayoutOptions::from_input(self))
    }

    pub(crate) fn cache_key_with_layout_options(
        &self,
        layout_options: InlineIfcLayoutOptions,
    ) -> InlineIfcCacheKey {
        let content = InlineIfcContentKey {
            items: content_key_items_for(&self.items, &self.default_style),
        };
        let paint = InlineIfcPaintKey {
            items: paint_key_items_for(&self.items, &self.default_style),
        };
        InlineIfcCacheKey {
            content,
            layout: InlineIfcLayoutKey::from_options(layout_options),
            paint,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) enum InlineIfcAlignment {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcLayoutOptions {
    pub(crate) max_width: Option<f32>,
    pub(crate) allow_wrap: bool,
    pub(crate) align: InlineIfcAlignment,
    /// The width at which lines that do not wrap end in an ellipsis. The
    /// lines are laid out as without it: only the glyphs differ.
    pub(crate) ellipsis_at: Option<f32>,
}

impl InlineIfcLayoutOptions {
    pub(crate) fn new(max_width: Option<f32>, allow_wrap: bool) -> Self {
        Self {
            max_width: if allow_wrap {
                max_width.map(|value| value.max(1.0))
            } else {
                None
            },
            allow_wrap,
            align: InlineIfcAlignment::Left,
            ellipsis_at: None,
        }
    }

    pub(crate) fn with_ellipsis_at(mut self, width: Option<f32>) -> Self {
        self.ellipsis_at = width.filter(|_| !self.allow_wrap);
        self
    }

    pub(crate) fn with_align(mut self, align: InlineIfcAlignment) -> Self {
        self.align = align;
        self
    }

    fn from_input(input: &InlineIfcInput) -> Self {
        Self::new(input.max_width, true)
    }
}

impl Default for InlineIfcLayoutOptions {
    fn default() -> Self {
        Self {
            max_width: None,
            allow_wrap: true,
            align: InlineIfcAlignment::Left,
            ellipsis_at: None,
        }
    }
}

/// Stands for an inline box in the backing text. Parley lays each box out
/// where a character of its own is.
const INLINE_BOX_CHAR: char = '\u{FFFC}';

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InlineIfcItem {
    TextSpan {
        source: InlineIfcSourceId,
        text: String,
        style: Option<InlineIfcStyle>,
    },
    Span {
        source: InlineIfcSourceId,
        style: Option<InlineIfcStyle>,
        children: Vec<InlineIfcItem>,
        /// Horizontal border+padding of the span's box (left, right).
        /// Reserved in the line as zero-height spacer inline boxes so
        /// following content does not overlap the decoration box.
        edge_insets: [f32; 2],
    },
    AtomicInlineBox {
        source: InlineIfcSourceId,
        measurement: InlineIfcMeasuredAtomicBox,
    },
    /// Horizontal spacing between adjacent children of a `Layout::Inline`
    /// container. It participates in line advance/wrapping without
    /// contributing to the line box height or producing paint geometry.
    GapSpacer {
        source: InlineIfcSourceId,
        width: f32,
    },
}

impl InlineIfcItem {
    /// How many bytes of the backing text the item takes.
    pub(crate) fn backing_len(&self) -> usize {
        match self {
            Self::TextSpan { text, .. } => text.len(),
            Self::Span {
                children,
                edge_insets,
                ..
            } => {
                let edges = edge_insets.map(span_edge_backing_len);
                let children = children.iter().map(Self::backing_len);
                edges[0] + children.sum::<usize>() + edges[1]
            }
            Self::AtomicInlineBox { .. } | Self::GapSpacer { .. } => INLINE_BOX_CHAR.len_utf8(),
        }
    }
}

/// How many bytes of the backing text the edge of a span with this inset
/// takes: those of its spacer, if it has one.
pub(crate) fn span_edge_backing_len(inset: f32) -> usize {
    if inset > 0.0 {
        INLINE_BOX_CHAR.len_utf8()
    } else {
        0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcSize {
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl InlineIfcSize {
    pub(crate) fn new(width: f32, height: f32) -> Self {
        Self {
            width: width.max(0.0),
            height: height.max(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcPercentBase {
    pub(crate) width: Option<f32>,
    pub(crate) height: Option<f32>,
}

impl InlineIfcPercentBase {
    pub(crate) fn new(width: Option<f32>, height: Option<f32>) -> Self {
        Self {
            width: width.map(|value| value.max(0.0)),
            height: height.map(|value| value.max(0.0)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcIntrinsicSize {
    pub(crate) min_content_width: f32,
    pub(crate) max_content_width: f32,
    pub(crate) preferred_width: Option<f32>,
    pub(crate) preferred_height: Option<f32>,
}

impl InlineIfcIntrinsicSize {
    pub(crate) fn new(
        min_content_width: f32,
        max_content_width: f32,
        preferred_width: Option<f32>,
        preferred_height: Option<f32>,
    ) -> Self {
        Self {
            min_content_width: min_content_width.max(0.0),
            max_content_width: max_content_width.max(0.0),
            preferred_width: preferred_width.map(|value| value.max(0.0)),
            preferred_height: preferred_height.map(|value| value.max(0.0)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcAtomicSizingRules {
    pub(crate) min_width: Option<f32>,
    pub(crate) max_width: Option<f32>,
    pub(crate) min_height: Option<f32>,
    pub(crate) max_height: Option<f32>,
    pub(crate) intrinsic_size: Option<InlineIfcIntrinsicSize>,
}

impl InlineIfcAtomicSizingRules {
    pub(crate) fn none() -> Self {
        Self {
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            intrinsic_size: None,
        }
    }
}

impl Default for InlineIfcAtomicSizingRules {
    fn default() -> Self {
        Self::none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcAtomicMeasureConstraints {
    pub(crate) max_width: Option<f32>,
    pub(crate) available_height: Option<f32>,
    pub(crate) viewport: Option<InlineIfcSize>,
    pub(crate) percent_base: InlineIfcPercentBase,
    pub(crate) sizing: InlineIfcAtomicSizingRules,
}

impl InlineIfcAtomicMeasureConstraints {
    pub(crate) fn new(max_width: Option<f32>) -> Self {
        Self {
            max_width: max_width.map(|value| value.max(0.0)),
            available_height: None,
            viewport: None,
            percent_base: InlineIfcPercentBase::new(None, None),
            sizing: InlineIfcAtomicSizingRules::none(),
        }
    }
}

/// What a line leaves room for around an atomic box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InlineIfcAtomicAlign {
    /// The box has its baseline, this far below its top, on that of the line.
    /// Without one, its bottom edge is there.
    Baseline(Option<f32>),
    /// The box lies anywhere in the line, which is only as high as it.
    Line,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum InlineIfcAtomicAlignShapeKey {
    Baseline(Option<u32>),
    Line,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcMeasuredAtomicBox {
    pub(crate) constraints: InlineIfcAtomicMeasureConstraints,
    pub(crate) measured_size: InlineIfcSize,
    pub(crate) align: InlineIfcAtomicAlign,
}

impl InlineIfcMeasuredAtomicBox {
    pub(crate) fn new(
        measured_size: InlineIfcSize,
        constraints: InlineIfcAtomicMeasureConstraints,
    ) -> Self {
        Self {
            constraints,
            measured_size,
            align: InlineIfcAtomicAlign::Baseline(None),
        }
    }

    pub(crate) fn with_align(self, align: InlineIfcAtomicAlign) -> Self {
        Self { align, ..self }
    }

    /// How far the baseline is below the top of the box.
    pub(crate) fn baseline(&self) -> f32 {
        match self.align {
            InlineIfcAtomicAlign::Baseline(Some(baseline)) => baseline,
            _ => self.measured_size.height,
        }
    }

    fn measurement_width_bits(&self) -> u32 {
        f32_cache_bits(self.measured_size.width)
    }

    fn measurement_height_bits(&self) -> u32 {
        f32_cache_bits(self.measured_size.height)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcStyle {
    pub(crate) font_size: f32,
    pub(crate) line_height: f32,
    pub(crate) font_weight: u16,
    pub(crate) font_variant: FontVariant,
    pub(crate) brush: [u8; 4],
    pub(crate) font_families: Arc<[String]>,
    pub(crate) vertical_align: crate::style::VerticalAlign,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcStyleKey {
    pub(crate) font_size_bits: u32,
    pub(crate) line_height_bits: u32,
    pub(crate) font_weight: u16,
    pub(crate) font_variant: FontVariant,
    pub(crate) font_families: Arc<[String]>,
    pub(crate) vertical_align: crate::style::VerticalAlign,
}

impl InlineIfcStyleKey {
    fn from_style(style: &InlineIfcStyle) -> Self {
        Self {
            font_size_bits: style.font_size.max(1.0).to_bits(),
            line_height_bits: style.line_height.max(0.1).to_bits(),
            font_weight: style.font_weight,
            font_variant: style.font_variant,
            font_families: style.font_families.clone(),
            vertical_align: style.vertical_align,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcPaintStyleKey {
    pub(crate) brush: [u8; 4],
}

impl InlineIfcPaintStyleKey {
    fn from_style(style: &InlineIfcStyle) -> Self {
        Self { brush: style.brush }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcContentKey {
    pub(crate) items: Vec<InlineIfcContentKeyItem>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum InlineIfcContentKeyItem {
    Text {
        source: InlineIfcSourceId,
        text: String,
        shape_style: InlineIfcStyleKey,
    },
    Span {
        source: InlineIfcSourceId,
        shape_style: InlineIfcStyleKey,
        children: Vec<InlineIfcContentKeyItem>,
        edge_insets_bits: [u32; 2],
    },
    AtomicInlineBox {
        source: InlineIfcSourceId,
        shape_key: InlineIfcAtomicBoxShapeKey,
    },
    GapSpacer {
        source: InlineIfcSourceId,
        width_bits: u32,
    },
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcLayoutKey {
    pub(crate) max_width_bits: Option<u32>,
    pub(crate) allow_wrap: bool,
    pub(crate) align: InlineIfcAlignment,
    pub(crate) ellipsis_at_bits: Option<u32>,
}

impl InlineIfcLayoutKey {
    fn from_options(options: InlineIfcLayoutOptions) -> Self {
        Self {
            max_width_bits: options.max_width.map(f32::to_bits),
            allow_wrap: options.allow_wrap,
            align: options.align,
            ellipsis_at_bits: options.ellipsis_at.map(f32::to_bits),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcPaintKey {
    pub(crate) items: Vec<InlineIfcPaintKeyItem>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum InlineIfcPaintKeyItem {
    Text {
        source: InlineIfcSourceId,
        paint_style: InlineIfcPaintStyleKey,
    },
    Span {
        source: InlineIfcSourceId,
        paint_style: InlineIfcPaintStyleKey,
        children: Vec<InlineIfcPaintKeyItem>,
    },
    AtomicInlineBox {
        source: InlineIfcSourceId,
    },
    GapSpacer {
        source: InlineIfcSourceId,
    },
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcAtomicBoxShapeKey {
    pub(crate) measured_width_bits: u32,
    pub(crate) measured_height_bits: u32,
    pub(crate) align: InlineIfcAtomicAlignShapeKey,
    pub(crate) constraints: InlineIfcAtomicConstraintsShapeKey,
}

impl InlineIfcAtomicBoxShapeKey {
    fn from_measurement(measurement: &InlineIfcMeasuredAtomicBox) -> Self {
        Self {
            measured_width_bits: measurement.measurement_width_bits(),
            measured_height_bits: measurement.measurement_height_bits(),
            align: match measurement.align {
                InlineIfcAtomicAlign::Baseline(baseline) => {
                    InlineIfcAtomicAlignShapeKey::Baseline(baseline.map(f32_cache_bits))
                }
                InlineIfcAtomicAlign::Line => InlineIfcAtomicAlignShapeKey::Line,
            },
            constraints: InlineIfcAtomicConstraintsShapeKey::from_constraints(
                &measurement.constraints,
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcAtomicConstraintsShapeKey {
    pub(crate) max_width_bits: Option<u32>,
    pub(crate) available_height_bits: Option<u32>,
    pub(crate) viewport_width_bits: Option<u32>,
    pub(crate) viewport_height_bits: Option<u32>,
    pub(crate) percent_base_width_bits: Option<u32>,
    pub(crate) percent_base_height_bits: Option<u32>,
    pub(crate) sizing: InlineIfcAtomicSizingShapeKey,
}

impl InlineIfcAtomicConstraintsShapeKey {
    fn from_constraints(constraints: &InlineIfcAtomicMeasureConstraints) -> Self {
        Self {
            max_width_bits: constraints.max_width.map(f32_cache_bits),
            available_height_bits: constraints.available_height.map(f32_cache_bits),
            viewport_width_bits: constraints.viewport.map(|size| f32_cache_bits(size.width)),
            viewport_height_bits: constraints.viewport.map(|size| f32_cache_bits(size.height)),
            percent_base_width_bits: constraints.percent_base.width.map(f32_cache_bits),
            percent_base_height_bits: constraints.percent_base.height.map(f32_cache_bits),
            sizing: InlineIfcAtomicSizingShapeKey::from_sizing(&constraints.sizing),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcAtomicSizingShapeKey {
    pub(crate) min_width_bits: Option<u32>,
    pub(crate) max_width_bits: Option<u32>,
    pub(crate) min_height_bits: Option<u32>,
    pub(crate) max_height_bits: Option<u32>,
    pub(crate) intrinsic_size: Option<InlineIfcIntrinsicSizeShapeKey>,
}

impl InlineIfcAtomicSizingShapeKey {
    fn from_sizing(sizing: &InlineIfcAtomicSizingRules) -> Self {
        Self {
            min_width_bits: sizing.min_width.map(f32_cache_bits),
            max_width_bits: sizing.max_width.map(f32_cache_bits),
            min_height_bits: sizing.min_height.map(f32_cache_bits),
            max_height_bits: sizing.max_height.map(f32_cache_bits),
            intrinsic_size: sizing
                .intrinsic_size
                .map(InlineIfcIntrinsicSizeShapeKey::from_intrinsic_size),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcIntrinsicSizeShapeKey {
    pub(crate) min_content_width_bits: u32,
    pub(crate) max_content_width_bits: u32,
    pub(crate) preferred_width_bits: Option<u32>,
    pub(crate) preferred_height_bits: Option<u32>,
}

impl InlineIfcIntrinsicSizeShapeKey {
    fn from_intrinsic_size(size: InlineIfcIntrinsicSize) -> Self {
        Self {
            min_content_width_bits: f32_cache_bits(size.min_content_width),
            max_content_width_bits: f32_cache_bits(size.max_content_width),
            preferred_width_bits: size.preferred_width.map(f32_cache_bits),
            preferred_height_bits: size.preferred_height.map(f32_cache_bits),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcCacheKey {
    pub(crate) content: InlineIfcContentKey,
    pub(crate) layout: InlineIfcLayoutKey,
    pub(crate) paint: InlineIfcPaintKey,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InlineIfcInvalidation {
    Reuse,
    RepaintOnly,
    Reshape,
}

impl InlineIfcCacheKey {
    pub(crate) fn invalidation_from(&self, previous: &Self) -> InlineIfcInvalidation {
        if self.content != previous.content || self.layout != previous.layout {
            return InlineIfcInvalidation::Reshape;
        }
        if self.paint != previous.paint {
            return InlineIfcInvalidation::RepaintOnly;
        }
        InlineIfcInvalidation::Reuse
    }
}

pub(crate) enum InlineIfcCacheLookup<'a> {
    Reuse(&'a InlineIfcCachedEntry),
    RepaintOnly(&'a InlineIfcCachedEntry),
    Miss { invalidation: InlineIfcInvalidation },
}

impl<'a> InlineIfcCacheLookup<'a> {
    pub(crate) fn cached_entry(&self) -> Option<&'a InlineIfcCachedEntry> {
        match self {
            Self::Reuse(entry) | Self::RepaintOnly(entry) => Some(entry),
            Self::Miss { .. } => None,
        }
    }
}

pub(crate) struct InlineIfcCachedEntry {
    /// Boxed: a context is close to a kilobyte, and the list of them may
    /// have room to spare.
    context: Box<InlineFormattingContext>,
}

impl InlineIfcCachedEntry {
    pub(crate) fn context(&self) -> &InlineFormattingContext {
        &self.context
    }

    pub(crate) fn cache_key(&self) -> &InlineIfcCacheKey {
        self.context.cache_key()
    }
}

pub(crate) struct InlineIfcCacheUpdate<'a> {
    pub(crate) invalidation: InlineIfcInvalidation,
    pub(crate) entry: &'a InlineIfcCachedEntry,
    pub(crate) rebuilt: bool,
}

#[derive(Default)]
pub(crate) struct InlineIfcCache {
    /// The one used last is at the end. One per content and layout.
    entries: Vec<InlineIfcCachedEntry>,
}

/// Retained shaped contexts per cache. They are heavy (parley layout and
/// memoized glyph and snapshot vectors), and a resize drag shapes for a new
/// width each frame. Two would cover current+pending; a little headroom keeps width jitter (resize back-and-forth) warm.
const INLINE_IFC_CACHE_MAX_ENTRIES: usize = 4;

impl InlineIfcCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Few entries: comparing them borrows the key, which hashing it as the
    /// key of a map would copy with all of its text.
    fn position(&self, cache_key: &InlineIfcCacheKey) -> Option<usize> {
        (self.entries.iter()).position(|entry| {
            let shaped = entry.cache_key();
            shaped.layout == cache_key.layout && shaped.content == cache_key.content
        })
    }

    /// Makes the entry at `index` the one used last, and the only one with
    /// derived data.
    fn use_entry(&mut self, index: usize) {
        self.entries[index..].rotate_left(1);
        if let Some((_, cold)) = self.entries.split_last_mut() {
            for entry in cold {
                entry.context.clear_derived_caches();
            }
        }
    }

    /// Adds `context` as the entry used last. Replaces the one of the same
    /// content and layout.
    fn insert(&mut self, context: InlineFormattingContext) -> &InlineIfcCachedEntry {
        let context = Box::new(context);
        match self.position(context.cache_key()) {
            Some(index) => {
                self.entries[index].context = context;
                self.use_entry(index);
            }
            None => {
                if self.entries.len() == INLINE_IFC_CACHE_MAX_ENTRIES {
                    self.entries.remove(0);
                }
                // Most roots only ever have one.
                if self.entries.is_empty() {
                    self.entries.reserve_exact(1);
                }
                self.entries.push(InlineIfcCachedEntry { context });
                self.use_entry(self.entries.len() - 1);
            }
        }
        &self.entries[self.entries.len() - 1]
    }

    /// Drops the memoized derivations of the context `cache_key` names.
    /// The context rebuilds them if it is asked again.
    pub(crate) fn release_derived_caches(&mut self, cache_key: &InlineIfcCacheKey) {
        if let Some(index) = self.position(cache_key) {
            self.entries[index].context.clear_derived_caches();
        }
    }

    pub(crate) fn lookup_input(&self, input: &InlineIfcInput) -> InlineIfcCacheLookup<'_> {
        let cache_key = input.cache_key();
        self.lookup_key(&cache_key)
    }

    pub(crate) fn lookup_key(&self, cache_key: &InlineIfcCacheKey) -> InlineIfcCacheLookup<'_> {
        let Some(index) = self.position(cache_key) else {
            return InlineIfcCacheLookup::Miss {
                invalidation: InlineIfcInvalidation::Reshape,
            };
        };
        let entry = &self.entries[index];
        match cache_key.invalidation_from(entry.cache_key()) {
            InlineIfcInvalidation::Reuse => InlineIfcCacheLookup::Reuse(entry),
            InlineIfcInvalidation::RepaintOnly => InlineIfcCacheLookup::RepaintOnly(entry),
            InlineIfcInvalidation::Reshape => InlineIfcCacheLookup::Miss {
                invalidation: InlineIfcInvalidation::Reshape,
            },
        }
    }

    pub(crate) fn put(&mut self, input: InlineIfcInput) -> &InlineIfcCachedEntry {
        self.insert(InlineFormattingContext::build(input))
    }

    pub(crate) fn update(&mut self, input: InlineIfcInput) -> InlineIfcCacheUpdate<'_> {
        let layout_options = InlineIfcLayoutOptions::from_input(&input);
        self.update_with_options(&input, layout_options)
    }

    pub(crate) fn update_with_options(
        &mut self,
        input: &InlineIfcInput,
        layout_options: InlineIfcLayoutOptions,
    ) -> InlineIfcCacheUpdate<'_> {
        let cache_key = input.cache_key_with_layout_options(layout_options);
        let same_shape = self.position(&cache_key);
        let invalidation = same_shape.map_or(InlineIfcInvalidation::Reshape, |index| {
            cache_key.invalidation_from(self.entries[index].cache_key())
        });

        if let Some(index) = same_shape
            && invalidation == InlineIfcInvalidation::Reuse
        {
            self.use_entry(index);
            return InlineIfcCacheUpdate {
                invalidation,
                entry: &self.entries[self.entries.len() - 1],
                rebuilt: false,
            };
        }

        // Width, alignment and paint changes need no new font matching and
        // shaping. A paint-only change reuses its own entry's line breaks.
        let shaped = same_shape
            .map(|index| &self.entries[index])
            .or_else(|| (self.entries.iter()).find(|entry| entry.context.can_reflow(&cache_key)));
        let context = match shaped {
            Some(entry) => entry.context.reflow(input, cache_key, layout_options),
            None => InlineFormattingContext::build_for_key(input, cache_key, layout_options),
        };

        // RepaintOnly keeps the shaping but still yields a new context: its
        // derived glyph and paint data carry colors.
        InlineIfcCacheUpdate {
            invalidation,
            entry: self.insert(context),
            rebuilt: true,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

impl Default for InlineIfcStyle {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            line_height: 1.2,
            font_weight: 400,
            font_variant: FontVariant::NORMAL,
            brush: [0, 0, 0, 255],
            font_families: Arc::default(),
            vertical_align: crate::style::VerticalAlign::Baseline,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InlineIfcSourceKind {
    Text,
    Span,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcSourceRange {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) kind: InlineIfcSourceKind,
    pub(crate) range: Range<usize>,
    pub(crate) depth: usize,
    pub(crate) style: Option<InlineIfcStyle>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcStyleRange {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) range: Range<usize>,
    pub(crate) style: InlineIfcStyle,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcBoxMapping {
    pub(crate) id: u64,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) insertion_byte: usize,
    pub(crate) measurement: InlineIfcMeasuredAtomicBox,
    pub(crate) role: InlineIfcInlineBoxRole,
}

/// What an inline box in the parley layout stands for: a real atomic
/// child, or a zero-height spacer reserving horizontal advance in the line.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum InlineIfcInlineBoxRole {
    Atomic,
    /// A span's start border + padding, before its content.
    SpanStartEdge,
    /// A span's end border + padding, after its content.
    SpanEndEdge,
    GapSpacer,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcLineFragment {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) range: Range<usize>,
    pub(crate) x0: f32,
    pub(crate) x1: f32,
    pub(crate) y0: f32,
    pub(crate) y1: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcDecorationFragment {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) range: Range<usize>,
    pub(crate) style: Option<InlineIfcStyle>,
    pub(crate) x0: f32,
    pub(crate) x1: f32,
    pub(crate) y0: f32,
    pub(crate) y1: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcGlyphItem {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) cluster_range: Range<usize>,
    pub(crate) glyph_id: u32,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) advance: f32,
    pub(crate) font_size: f32,
    pub(crate) font_data: Option<FontData>,
    pub(crate) font_data_id: u64,
    pub(crate) font_index: u32,
    pub(crate) normalized_coords_hash: u64,
    pub(crate) skew: i8,
    pub(crate) style: InlineIfcStyle,
}

/// A glyph of the shaped layout while it is visited.
struct VisitedGlyph<'a> {
    line_index: usize,
    source: InlineIfcSourceId,
    /// Bytes from the glyph to where another source or style takes over.
    same_source_bytes: usize,
    cluster_range: Range<usize>,
    glyph_id: u32,
    x: f32,
    y: f32,
    advance: f32,
    /// The ascent and descent of the font around the aligned baseline.
    top: f32,
    bottom: f32,
    font_size: f32,
    font: &'a FontData,
    normalized_coords: &'a [i16],
    normalized_coords_hash: u64,
    /// Degrees a font without an italic face is slanted by.
    skew: i8,
    metrics: &'a parley::FontMetrics,
    baseline: f32,
    style: &'a InlineIfcStyle,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcGlyphGroup {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) range: Range<usize>,
    pub(crate) style: InlineIfcStyle,
    pub(crate) glyphs: Vec<InlineIfcGlyphItem>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct InlineIfcTextPaintBatchKey {
    pub(crate) brush: [u8; 4],
    pub(crate) font_data_id: u64,
    pub(crate) font_index: u32,
    pub(crate) normalized_coords_hash: u64,
    pub(crate) font_size_bits: u32,
    pub(crate) font_weight: u16,
    pub(crate) skew: i8,
}

impl InlineIfcTextPaintBatchKey {
    fn from_glyph(glyph: &InlineIfcGlyphItem) -> Self {
        Self {
            brush: glyph.style.brush,
            font_data_id: glyph.font_data_id,
            font_index: glyph.font_index,
            normalized_coords_hash: glyph.normalized_coords_hash,
            font_size_bits: glyph.font_size.to_bits(),
            font_weight: glyph.style.font_weight,
            skew: glyph.skew,
        }
    }

    fn of_visited(glyph: &VisitedGlyph<'_>) -> Self {
        Self {
            brush: glyph.style.brush,
            font_data_id: glyph.font.data.id(),
            font_index: glyph.font.index,
            normalized_coords_hash: glyph.normalized_coords_hash,
            font_size_bits: glyph.font_size.to_bits(),
            font_weight: glyph.style.font_weight,
            skew: glyph.skew,
        }
    }

    #[cfg(test)]
    fn font_size(self) -> f32 {
        f32::from_bits(self.font_size_bits)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcPaintGlyph {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) cluster_range: Range<usize>,
    pub(crate) glyph_id: u32,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) advance: f32,
    pub(crate) font_size: f32,
    pub(crate) font_data: Option<FontData>,
    pub(crate) font_data_id: u64,
    pub(crate) font_index: u32,
    pub(crate) normalized_coords_hash: u64,
    pub(crate) style: InlineIfcStyle,
    pub(crate) batch_key: InlineIfcTextPaintBatchKey,
}

impl From<InlineIfcGlyphItem> for InlineIfcPaintGlyph {
    fn from(glyph: InlineIfcGlyphItem) -> Self {
        let batch_key = InlineIfcTextPaintBatchKey::from_glyph(&glyph);
        Self {
            line_index: glyph.line_index,
            source: glyph.source,
            cluster_range: glyph.cluster_range,
            glyph_id: glyph.glyph_id,
            x: glyph.x,
            y: glyph.y,
            advance: glyph.advance,
            font_size: glyph.font_size,
            font_data: glyph.font_data,
            font_data_id: glyph.font_data_id,
            font_index: glyph.font_index,
            normalized_coords_hash: glyph.normalized_coords_hash,
            style: glyph.style,
            batch_key,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcTextPaintRun {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) range: Range<usize>,
    pub(crate) style: InlineIfcStyle,
    pub(crate) batch_key: InlineIfcTextPaintBatchKey,
    pub(crate) glyphs: Vec<InlineIfcPaintGlyph>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcPaintRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl InlineIfcPaintRect {
    pub(crate) fn right(&self) -> f32 {
        self.x + self.width
    }

    pub(crate) fn bottom(&self) -> f32 {
        self.y + self.height
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcDecorationPaintFragment {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) range: Range<usize>,
    pub(crate) rect: InlineIfcPaintRect,
    pub(crate) style: Option<InlineIfcStyle>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct InlineIfcDecorationBoxInsets {
    pub(crate) left: f32,
    pub(crate) right: f32,
    pub(crate) top: f32,
    pub(crate) bottom: f32,
}

impl InlineIfcDecorationBoxInsets {
    pub(crate) fn new(left: f32, right: f32, top: f32, bottom: f32) -> Self {
        Self {
            left: left.max(0.0),
            right: right.max(0.0),
            top: top.max(0.0),
            bottom: bottom.max(0.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcElementDecorationPaintFragment {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) range: Range<usize>,
    pub(crate) rect: InlineIfcPaintRect,
    pub(crate) is_first_for_source: bool,
    pub(crate) is_last_for_source: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcDrawRectMetadata {
    pub(crate) position: [f32; 2],
    pub(crate) size: [f32; 2],
    pub(crate) fill_color: [f32; 4],
    pub(crate) border_widths: [f32; 4],
    pub(crate) border_colors: [[f32; 4]; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcElementDecorationDrawRectStyle {
    pub(crate) style_key: InlineIfcPaintStyleKey,
    pub(crate) fill_color: [f32; 4],
    pub(crate) border_widths: [f32; 4],
    pub(crate) border_colors: [[f32; 4]; 4],
}

impl InlineIfcElementDecorationDrawRectStyle {
    pub(crate) fn new(
        style_key: InlineIfcPaintStyleKey,
        fill_color: [f32; 4],
        border_widths: [f32; 4],
        border_color: [f32; 4],
    ) -> Self {
        Self::new_with_side_colors(
            style_key,
            fill_color,
            border_widths,
            [border_color; 4],
        )
    }

    pub(crate) fn new_with_side_colors(
        style_key: InlineIfcPaintStyleKey,
        fill_color: [f32; 4],
        border_widths: [f32; 4],
        border_colors: [[f32; 4]; 4],
    ) -> Self {
        Self {
            style_key,
            fill_color,
            border_widths: border_widths.map(|width| width.max(0.0)),
            border_colors,
        }
    }

    pub(crate) fn from_fill_style(style: &InlineIfcStyle) -> Self {
        Self::new(
            InlineIfcPaintStyleKey::from_style(style),
            brush_to_text_color(style.brush),
            [0.0; 4],
            [0.0; 4],
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcElementDecorationDrawRect {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) range: Range<usize>,
    pub(crate) rect: InlineIfcPaintRect,
    pub(crate) style_key: InlineIfcPaintStyleKey,
    pub(crate) slice_insets: InlineIfcDecorationBoxInsets,
    pub(crate) is_first_for_source: bool,
    pub(crate) is_last_for_source: bool,
    pub(crate) metadata: InlineIfcDrawRectMetadata,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcElementDecorationDrawRectPackage {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) style_key: InlineIfcPaintStyleKey,
    pub(crate) slice_insets: InlineIfcDecorationBoxInsets,
    pub(crate) fragments: Vec<InlineIfcElementDecorationDrawRect>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcAtomicBoxPlacement {
    pub(crate) id: u64,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) insertion_byte: usize,
    pub(crate) line_index: usize,
    pub(crate) rect: InlineIfcPaintRect,
    pub(crate) measurement: InlineIfcMeasuredAtomicBox,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcAtomicBoxPlacementPackage {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) placements: Vec<InlineIfcAtomicBoxPlacement>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcElementDecorationPackageSource {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) slice_insets: InlineIfcDecorationBoxInsets,
    pub(crate) draw_rect_style: InlineIfcElementDecorationDrawRectStyle,
}

impl InlineIfcElementDecorationPackageSource {
    pub(crate) fn new(
        source: InlineIfcSourceId,
        slice_insets: InlineIfcDecorationBoxInsets,
        draw_rect_style: InlineIfcElementDecorationDrawRectStyle,
    ) -> Self {
        Self {
            source,
            slice_insets,
            draw_rect_style,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InlineIfcElementPackageDistributionInput {
    pub(crate) decoration_sources: Vec<InlineIfcElementDecorationPackageSource>,
    pub(crate) atomic_sources: Vec<InlineIfcSourceId>,
}

impl InlineIfcElementPackageDistributionInput {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn with_decoration_source(
        mut self,
        source: InlineIfcElementDecorationPackageSource,
    ) -> Self {
        self.decoration_sources.push(source);
        self
    }

    pub(crate) fn with_atomic_source(mut self, source: InlineIfcSourceId) -> Self {
        self.atomic_sources.push(source);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcElementRootSource {
    pub(crate) input: InlineIfcInput,
    pub(crate) layout_options: InlineIfcLayoutOptions,
    pub(crate) package_distribution: InlineIfcElementPackageDistributionInput,
}

impl InlineIfcElementRootSource {
    pub(crate) fn new(input: InlineIfcInput) -> Self {
        let layout_options = InlineIfcLayoutOptions::from_input(&input);
        Self {
            input,
            layout_options,
            package_distribution: InlineIfcElementPackageDistributionInput::new(),
        }
    }

    pub(crate) fn cache_key(&self) -> InlineIfcCacheKey {
        self.input
            .cache_key_with_layout_options(self.layout_options)
    }

    /// Whether `key` is that of this source but for its width. Compares the
    /// live collector input without constructing a second owned content/paint
    /// tree. Scalar normalization is shared with key creation; sources, item
    /// order, inherited styles and every child remain observable.
    pub(crate) fn matches_but_for_width(&self, key: &InlineIfcCacheKey) -> bool {
        let layout = InlineIfcLayoutKey {
            max_width_bits: key.layout.max_width_bits,
            ellipsis_at_bits: key.layout.ellipsis_at_bits,
            ..InlineIfcLayoutKey::from_options(self.layout_options)
        };
        layout == key.layout
            && cache_key_matches::items_match(
                &self.input.items,
                &self.input.default_style,
                &key.content.items,
                &key.paint.items,
            )
    }

    pub(crate) fn with_package_distribution(
        mut self,
        package_distribution: InlineIfcElementPackageDistributionInput,
    ) -> Self {
        self.package_distribution = package_distribution;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InlineIfcElementRootSourceBuilder {
    items: Vec<InlineIfcItem>,
    max_width: Option<f32>,
    allow_wrap: bool,
    has_ellipsis: bool,
    package_distribution: InlineIfcElementPackageDistributionInput,
}

impl InlineIfcElementRootSourceBuilder {
    pub(crate) fn new() -> Self {
        Self {
            items: Vec::new(),
            max_width: None,
            allow_wrap: true,
            has_ellipsis: false,
            package_distribution: InlineIfcElementPackageDistributionInput::new(),
        }
    }

    pub(crate) fn with_max_width(mut self, max_width: f32) -> Self {
        self.max_width = Some(max_width.max(1.0));
        self
    }

    pub(crate) fn with_allow_wrap(mut self, allow_wrap: bool) -> Self {
        self.allow_wrap = allow_wrap;
        self
    }

    pub(crate) fn with_ellipsis(mut self, has_ellipsis: bool) -> Self {
        self.has_ellipsis = has_ellipsis;
        self
    }

    pub(crate) fn push_item(&mut self, item: InlineIfcItem) -> &mut Self {
        self.items.push(item);
        self
    }

    pub(crate) fn add_decoration_source(
        &mut self,
        source: InlineIfcElementDecorationPackageSource,
    ) -> &mut Self {
        self.package_distribution.decoration_sources.push(source);
        self
    }

    pub(crate) fn add_atomic_source(&mut self, source: InlineIfcSourceId) -> &mut Self {
        self.package_distribution.atomic_sources.push(source);
        self
    }

    pub(crate) fn build(self) -> InlineIfcElementRootSource {
        let mut input = InlineIfcInput::new(self.items);
        if let Some(max_width) = self.max_width {
            input = input.with_max_width(max_width);
        }
        let layout_options = InlineIfcLayoutOptions::new(input.max_width, self.allow_wrap)
            .with_ellipsis_at(input.max_width.filter(|_| self.has_ellipsis));
        InlineIfcElementRootSource {
            input,
            layout_options,
            package_distribution: self.package_distribution,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcElementRootCandidate {
    pub(crate) cache_key: InlineIfcCacheKey,
    pub(crate) invalidation: InlineIfcInvalidation,
    pub(crate) rebuilt: bool,
    pub(crate) package_distributor: InlineIfcElementPackageDistributor,
}

impl InlineIfcElementRootCandidate {
    pub(crate) fn package(
        &self,
        source: InlineIfcSourceId,
    ) -> Option<&InlineIfcDistributedElementPackages> {
        self.package_distributor.package(source)
    }

    pub(crate) fn decoration_package(
        &self,
        source: InlineIfcSourceId,
    ) -> Option<&InlineIfcElementDecorationDrawRectPackage> {
        self.package_distributor.decoration_package(source)
    }

    pub(crate) fn atomic_package(
        &self,
        source: InlineIfcSourceId,
    ) -> Option<&InlineIfcAtomicBoxPlacementPackage> {
        self.package_distributor.atomic_package(source)
    }
}

#[derive(Default)]
pub(crate) struct InlineIfcElementRootCandidateCache {
    cache: InlineIfcCache,
}

impl InlineIfcElementRootCandidateCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn update(
        &mut self,
        source: &InlineIfcElementRootSource,
    ) -> InlineIfcElementRootCandidate {
        let update = self
            .cache
            .update_with_options(&source.input, source.layout_options);
        let cache_key = update.entry.cache_key().clone();
        let package_distributor = update
            .entry
            .context()
            .element_package_distributor(source.package_distribution.clone());
        InlineIfcElementRootCandidate {
            cache_key,
            invalidation: update.invalidation,
            rebuilt: update.rebuilt,
            package_distributor,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.cache.len()
    }

    /// Called once an install plan holds what paint and hit testing read
    /// from the context: its glyph, snapshot and caret derivations would
    /// otherwise stay resident for every inline root.
    pub(crate) fn release_derived_caches(&mut self, cache_key: &InlineIfcCacheKey) {
        self.cache.release_derived_caches(cache_key);
    }

    /// Borrow the shaped context for a candidate produced by [`Self::update`].
    /// Returns `None` if the entry was evicted or never built.
    pub(crate) fn context_for(
        &self,
        cache_key: &InlineIfcCacheKey,
    ) -> Option<&InlineFormattingContext> {
        match self.cache.lookup_key(cache_key) {
            InlineIfcCacheLookup::Reuse(entry) | InlineIfcCacheLookup::RepaintOnly(entry) => {
                Some(entry.context())
            }
            InlineIfcCacheLookup::Miss { .. } => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn damage_atomic_package_cardinality_for_test(
        &mut self,
        cache_key: &InlineIfcCacheKey,
        source: InlineIfcSourceId,
        duplicate: bool,
    ) {
        let index = (self.cache.position(cache_key))
            .expect("test fixture must retain the current IFC context");
        let context = &mut self.cache.entries[index].context;
        if duplicate {
            let replacement = context
                .shaped_mut_for_test()
                .inline_boxes
                .iter_mut()
                .find(|mapping| {
                    mapping.role == InlineIfcInlineBoxRole::Atomic && mapping.source != source
                })
                .expect("duplicate-package fixture requires a second atomic mapping");
            replacement.source = source;
        } else {
            context
                .shaped_mut_for_test()
                .inline_boxes
                .retain(|mapping| mapping.source != source);
        }
        context.clear_derived_caches();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcDistributedElementPackages {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) decoration_draw_rect: Option<InlineIfcElementDecorationDrawRectPackage>,
    pub(crate) atomic_placement: Option<InlineIfcAtomicBoxPlacementPackage>,
}

impl InlineIfcDistributedElementPackages {
    fn new(source: InlineIfcSourceId) -> Self {
        Self {
            source,
            decoration_draw_rect: None,
            atomic_placement: None,
        }
    }

    fn is_empty(&self) -> bool {
        self.decoration_draw_rect
            .as_ref()
            .is_none_or(|package| package.fragments.is_empty())
            && self
                .atomic_placement
                .as_ref()
                .is_none_or(|package| package.placements.is_empty())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InlineIfcElementPackageDistributor {
    packages_by_source: HashMap<InlineIfcSourceId, InlineIfcDistributedElementPackages>,
}

impl InlineIfcElementPackageDistributor {
    pub(crate) fn package(
        &self,
        source: InlineIfcSourceId,
    ) -> Option<&InlineIfcDistributedElementPackages> {
        self.packages_by_source.get(&source)
    }

    pub(crate) fn decoration_package(
        &self,
        source: InlineIfcSourceId,
    ) -> Option<&InlineIfcElementDecorationDrawRectPackage> {
        self.package(source)
            .and_then(|package| package.decoration_draw_rect.as_ref())
    }

    pub(crate) fn atomic_package(
        &self,
        source: InlineIfcSourceId,
    ) -> Option<&InlineIfcAtomicBoxPlacementPackage> {
        self.package(source)
            .and_then(|package| package.atomic_placement.as_ref())
    }

    pub(crate) fn packages(&self) -> impl Iterator<Item = &InlineIfcDistributedElementPackages> {
        self.packages_by_source.values()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcTextPaintOutput {
    pub(crate) glyphs: Vec<InlineIfcPaintGlyph>,
    pub(crate) runs: Vec<InlineIfcTextPaintRun>,
    pub(crate) decorations: Vec<InlineIfcDecorationPaintFragment>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcTextGlyph {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) cluster_range: Range<usize>,
    pub(crate) glyph_id: u32,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) advance: f32,
    pub(crate) font_size: f32,
    pub(crate) font_data: Option<FontData>,
    pub(crate) font_data_id: u64,
    pub(crate) font_index: u32,
    pub(crate) normalized_coords_hash: u64,
    pub(crate) batch_key: InlineIfcTextPaintBatchKey,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcTextLine {
    pub(crate) line_index: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) baseline: f32,
    pub(crate) range: Range<usize>,
    pub(crate) glyphs: Vec<InlineIfcTextGlyph>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcTextLayoutSnapshot {
    pub(crate) lines: Vec<InlineIfcTextLine>,
    pub(crate) inline_boxes: Vec<InlineIfcInlineBoxPlacement>,
    pub(crate) decorations: Vec<InlineIfcDecorationPaintFragment>,
}

fn line_input(line_index: usize, line: &parley::Line<'_, ()>) -> InlineIfcTextPassLineInput {
    let metrics = line.metrics();
    InlineIfcTextPassLineInput {
        line_index,
        x: metrics.offset + metrics.inline_min_coord,
        y: metrics.block_min_coord,
        width: (metrics.inline_max_coord - metrics.inline_min_coord).max(0.0),
        height: metrics.line_height,
        baseline: (metrics.baseline - metrics.block_min_coord).max(0.0),
        range: line.text_range(),
    }
}

/// The index of the batch a glyph belongs to, which is added if it is the
/// first of it.
fn batch_of_glyph(
    batches: &mut Vec<InlineIfcTextPassBatchInput>,
    source: InlineIfcSourceId,
    batch_key: InlineIfcTextPaintBatchKey,
    font_data: &FontData,
    normalized_coords: &[i16],
) -> u32 {
    let shares = |batch: &InlineIfcTextPassBatchInput| {
        batch.source == source && batch.batch_key == batch_key
    };
    // A run of glyphs shares its batch; look back before scanning the few
    // batches a payload holds.
    let batch = match batches.last() {
        Some(last) if shares(last) => batches.len() - 1,
        _ => batches.iter().position(shares).unwrap_or_else(|| {
            batches.push(InlineIfcTextPassBatchInput {
                source,
                batch_key,
                font_data: Some(font_data.clone()),
                normalized_coords: (!normalized_coords.is_empty())
                    .then(|| Arc::new(normalized_coords.to_vec())),
            });
            batches.len() - 1
        }),
    };
    batch as u32
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InlineIfcTextPassPaintInput {
    pub(crate) lines: Vec<InlineIfcTextPassLineInput>,
    pub(crate) glyphs: Vec<InlineIfcTextPassGlyphInput>,
    /// Source, font, size and brush shared by runs of glyphs.
    pub(crate) batches: Vec<InlineIfcTextPassBatchInput>,
    /// Lines under and through the glyphs.
    pub(crate) rules: Vec<InlineIfcTextRule>,
    pub(crate) decorations: Vec<InlineIfcDecorationPaintFragment>,
}

impl InlineIfcTextPassPaintInput {
    /// Adds `glyph`, which is on the payload's line at index `line`.
    fn push_glyph(&mut self, glyph: &VisitedGlyph<'_>, line: u32) {
        let batch_key = InlineIfcTextPaintBatchKey::of_visited(glyph);
        self.glyphs.push(InlineIfcTextPassGlyphInput {
            glyph_id: glyph.glyph_id,
            // Parley positioned glyphs are absolute in layout space
            // (alignment shift included); line.x must not be added
            // again or aligned lines paint double-shifted.
            x: glyph.x,
            y: glyph.y,
            advance: glyph.advance,
            cluster_start: glyph.cluster_range.start as u32,
            cluster_end: glyph.cluster_range.end as u32,
            line,
            batch: batch_of_glyph(
                &mut self.batches,
                glyph.source,
                batch_key,
                glyph.font,
                glyph.normalized_coords,
            ),
        });
        self.push_rules(glyph);
    }

    pub(crate) fn batch_of(
        &self,
        glyph: &InlineIfcTextPassGlyphInput,
    ) -> &InlineIfcTextPassBatchInput {
        &self.batches[glyph.batch as usize]
    }

    pub(crate) fn line_of(
        &self,
        glyph: &InlineIfcTextPassGlyphInput,
    ) -> &InlineIfcTextPassLineInput {
        &self.lines[glyph.line as usize]
    }

    pub(crate) fn source_of(&self, glyph: &InlineIfcTextPassGlyphInput) -> InlineIfcSourceId {
        self.batch_of(glyph).source
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcTextPassLineInput {
    pub(crate) line_index: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) baseline: f32,
    pub(crate) range: Range<usize>,
}

/// One glyph of a payload. Text nodes keep their payload for their
/// lifetime, so what lines and batches share is stored there once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcTextPassGlyphInput {
    pub(crate) glyph_id: u32,
    /// Glyph origin in layout space; parley's x already includes alignment.
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) advance: f32,
    /// Byte range of the glyph's cluster in the backing text.
    pub(crate) cluster_start: u32,
    pub(crate) cluster_end: u32,
    /// Index of the glyph's line in its payload.
    pub(crate) line: u32,
    /// Index of the glyph's batch in its payload.
    pub(crate) batch: u32,
}

impl InlineIfcTextPassGlyphInput {
    pub(crate) fn cluster_range(&self) -> Range<usize> {
        self.cluster_start as usize..self.cluster_end as usize
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcTextPassBatchInput {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) batch_key: InlineIfcTextPaintBatchKey,
    pub(crate) font_data: Option<FontData>,
    /// Where a variable font is on its axes; `None` at its defaults.
    pub(crate) normalized_coords: Option<Arc<Vec<i16>>>,
}

impl InlineIfcTextPassBatchInput {
    pub(crate) fn color(&self) -> [f32; 4] {
        brush_to_text_color(self.batch_key.brush)
    }

    pub(crate) fn font_size(&self) -> f32 {
        f32::from_bits(self.batch_key.font_size_bits)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcInlineBoxPlacement {
    pub(crate) id: u64,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) line_index: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) role: InlineIfcInlineBoxRole,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcHitTestResult {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) target: InlineIfcHitTarget,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InlineIfcHitTarget {
    Text {
        source: InlineIfcSourceId,
        byte_index: usize,
        line_index: usize,
        style: Option<InlineIfcStyle>,
    },
    InlineBox {
        source: InlineIfcSourceId,
        id: u64,
        line_index: usize,
    },
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum InlineIfcCaretAffinity {
    Downstream,
    Upstream,
}

impl InlineIfcCaretAffinity {
    /// The side a caret at the start or the end of a line belongs to.
    fn of_line_edge(is_line_head: bool) -> Self {
        if is_line_head {
            Self::Downstream
        } else {
            Self::Upstream
        }
    }

    fn to_parley(self) -> Affinity {
        match self {
            Self::Downstream => Affinity::Downstream,
            Self::Upstream => Affinity::Upstream,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcCaretGeometry {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) byte_index: usize,
    pub(crate) affinity: InlineIfcCaretAffinity,
    pub(crate) line_index: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) height: f32,
    pub(crate) style: Option<InlineIfcStyle>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcCaretStop {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) byte_index: usize,
    pub(crate) affinity: InlineIfcCaretAffinity,
    pub(crate) line_index: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) height: f32,
    pub(crate) style: Option<InlineIfcStyle>,
    pub(crate) is_line_head: bool,
    pub(crate) is_line_tail: bool,
    pub(crate) is_soft_wrap_boundary: bool,
}

// Keep visual order while deduplicating stops in constant expected time.
// Line/box edges historically ignore the soft-wrap marker in their identity.
#[derive(Default)]
struct InlineIfcCaretStopBuffer {
    values: Vec<InlineIfcCaretStop>,
    seen: rustc_hash::FxHashMap<(usize, usize, InlineIfcCaretAffinity, bool, bool), u8>,
}

impl InlineIfcCaretStopBuffer {
    fn push(&mut self, stop: InlineIfcCaretStop, distinguish_soft_wrap: bool) {
        let key = (
            stop.line_index,
            stop.byte_index,
            stop.affinity,
            stop.is_line_head,
            stop.is_line_tail,
        );
        let bit = 1 << u8::from(stop.is_soft_wrap_boundary);
        let seen = self.seen.entry(key).or_default();
        let duplicate = if distinguish_soft_wrap {
            *seen & bit != 0
        } else {
            *seen != 0
        };
        if duplicate {
            return;
        }
        *seen |= bit;
        self.values.push(stop);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcSelectionRect {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) range: Range<usize>,
    pub(crate) rect: InlineIfcPaintRect,
    pub(crate) style: Option<InlineIfcStyle>,
}

/// Moves a list the context memoizes for its lifetime into an allocation of
/// its exact length. `shrink_to_fit` may shrink a block in place and keep
/// its whole size, which leaves growth slack resident for every text node.
pub(super) fn into_exact_vec<T>(items: Vec<T>) -> Vec<T> {
    if items.len() == items.capacity() {
        return items;
    }
    let mut exact = Vec::with_capacity(items.len());
    exact.extend(items);
    exact
}

/// The shaped and line-broken text itself. It never changes, so whoever needs
/// to derive something from it later may share it.
#[derive(Clone)]
pub(crate) struct InlineIfcShaped {
    backing_text: String,
    /// Shaped, line-broken text. It holds no paint: colors live in the
    /// style ranges, so a paint-only change keeps this shaping.
    layout: ParleyLayout<()>,
    source_ranges: Vec<InlineIfcSourceRange>,
    /// One for each text, in the order of the backing text. They do not
    /// overlap, and no other source starts or ends inside one.
    style_ranges: Vec<InlineIfcStyleRange>,
    /// The id of each is its index.
    inline_boxes: Vec<InlineIfcBoxMapping>,
    /// Inline boxes nested inside each fragmentable span. This preserves
    /// decoration geometry for spans whose content is atomic-only and has
    /// no backing-text byte range.
    span_inline_box_ids: HashMap<InlineIfcSourceId, Vec<u64>>,
    cache_key: InlineIfcCacheKey,
}

pub(crate) struct InlineFormattingContext {
    shaped: Rc<InlineIfcShaped>,
    // Memoized derivations: walking the parley layout (cluster/source
    // resolution, font lookups) is the dominant per-frame cost for inline
    // roots. The context is immutable once built and cached, so the glyph
    // list and the snapshot are computed lazily once and reused.
    glyph_items_cache: std::cell::OnceCell<Vec<InlineIfcGlyphItem>>,
    snapshot_cache: std::cell::OnceCell<InlineIfcTextLayoutSnapshot>,
    /// Where each glyph is, without its font and style. Layout reads the
    /// rects, carets and decorations of every text from it.
    glyph_boxes_cache: std::cell::OnceCell<Vec<InlineIfcGlyphBox>>,
    /// Payloads read along with the glyph boxes that nobody took yet.
    source_texts: std::cell::Cell<Option<InlineIfcSourceTexts>>,
    /// How far the carets reach per line and source, for layout.
    caret_extents_cache: std::cell::OnceCell<Vec<InlineIfcCaretExtent>>,
    // Build the indexed cluster geometry and whole-layout stop set once;
    // they are only asked for by clicks, carets and selections.
    caret_stops_cache: std::cell::OnceCell<Vec<InlineIfcCaretStop>>,
    caret_index_cache: std::cell::OnceCell<caret_index::CaretIndex>,
    // The full text-pass paint payload is memoized once. Inline-root install
    // plans retain their source-filtered payloads, so the context does not
    // also keep a duplicate per-source copy.
    paint_input_cache: std::cell::OnceCell<InlineIfcTextPassPaintInput>,
    /// Where the lines that are too wide are cut off, one entry per line.
    /// Empty when all lines are shown in full.
    line_cuts_cache: std::cell::OnceCell<Vec<Option<ellipsis::LineCut>>>,
    /// Per-source per-line rect maps, built in one glyph pass. Queries
    /// like `source_line_rects` used to rescan every glyph per source,
    /// which made per-segment callers (TextArea child placement) O(n²).
    source_line_rects_cache:
        std::cell::OnceCell<HashMap<InlineIfcSourceId, Vec<InlineIfcPaintRect>>>,
    source_text_line_rects_cache: std::cell::OnceCell<BySource<Vec<(usize, InlineIfcPaintRect)>>>,
    /// Atomic box placements grouped by source, built in one pass over the
    /// laid-out items. Per-source queries used to rescan every line item,
    /// and paint validation asks once per atomic child.
    atomic_placements_cache:
        std::cell::OnceCell<HashMap<InlineIfcSourceId, Vec<InlineIfcAtomicBoxPlacement>>>,
    /// Min/max content widths. They depend on the shaping only, not on the
    /// width lines were broken at.
    content_widths_cache: std::cell::OnceCell<crate::view::layout::ContentWidths>,
}

impl std::ops::Deref for InlineFormattingContext {
    type Target = InlineIfcShaped;

    fn deref(&self) -> &InlineIfcShaped {
        &self.shaped
    }
}

impl InlineFormattingContext {
    /// Whether this context's shaping serves `key`: only line breaking or
    /// paint may differ.
    fn can_reflow(&self, key: &InlineIfcCacheKey) -> bool {
        self.cache_key.content == key.content
            // Parley encodes wrapping policy in the shaped styles.
            && self.cache_key.layout.allow_wrap == key.layout.allow_wrap
    }

    /// Lays `input` out with this context's shaping, which `can_reflow`
    /// accepted for `cache_key`. Lines are broken again only for a new
    /// width or alignment; paint comes from `input`.
    fn reflow(
        &self,
        input: &InlineIfcInput,
        cache_key: InlineIfcCacheKey,
        options: InlineIfcLayoutOptions,
    ) -> Self {
        let mut builder = InlineIfcBuilder::new();
        builder.push_items(&input.items, &input.default_style, 0);
        let mut layout = self.layout.clone();
        if cache_key.layout != self.cache_key.layout {
            lay_out_lines(&mut layout, options, &builder.inline_boxes);
        }
        Self::from_parts(builder, layout, cache_key)
    }

    /// A copy of this context with its lines laid out for `options`, which
    /// must allow wrapping if and only if this one does. Shapes nothing.
    pub(crate) fn with_lines_for(&self, options: InlineIfcLayoutOptions) -> Self {
        debug_assert_eq!(options.allow_wrap, self.allows_wrap());
        let mut layout = self.layout.clone();
        lay_out_lines(&mut layout, options, &self.inline_boxes);
        let builder = InlineIfcBuilder {
            backing_text: self.backing_text.clone(),
            source_ranges: self.source_ranges.clone(),
            style_ranges: self.style_ranges.clone(),
            inline_boxes: self.inline_boxes.clone(),
            span_inline_box_ids: self.span_inline_box_ids.clone(),
            ..InlineIfcBuilder::new()
        };
        let mut cache_key = self.cache_key.clone();
        cache_key.layout = InlineIfcLayoutKey::from_options(options);
        Self::from_parts(builder, layout, cache_key)
    }

    pub(crate) fn has_one_line(&self) -> bool {
        self.layout.len() == 1
    }

    /// The width from which on laying this out again changes nothing that an
    /// inline root reads: it holds one left-aligned line, which that much
    /// room fits. `None` if another width may change more.
    pub(crate) fn line_stays_from_width(&self) -> Option<f32> {
        if !self.has_one_line()
            || self.cache_key.layout.align != InlineIfcAlignment::Left
            || self.is_cut_off()
        {
            return None;
        }
        // A text without an extent is as wide as the room of its line.
        let has_extent = |extent: &InlineIfcCaretExtent| extent.first_x != extent.last_x;
        self.caret_extents().iter().all(has_extent).then_some(())?;
        Some(self.layout.get(0)?.metrics().advance)
    }

    /// This context, one left-aligned line laid out without a width, as the
    /// one laid out for `options`, whose width it fits: the line stays. Only
    /// its reported width is that of its content instead of the room it has,
    /// which nothing but another alignment or an empty line's end reads.
    pub(crate) fn into_fitting_line_for(mut self, options: InlineIfcLayoutOptions) -> Self {
        debug_assert!(self.has_one_line());
        debug_assert_eq!(options.allow_wrap, self.allows_wrap());
        debug_assert_eq!(options.align, InlineIfcAlignment::Left);
        debug_assert_eq!(self.cache_key.layout.max_width_bits, None);
        match Rc::get_mut(&mut self.shaped) {
            Some(shaped) => {
                shaped.cache_key.layout = InlineIfcLayoutKey::from_options(options);
                self
            }
            None => self.with_lines_for(options),
        }
    }

    fn from_parts(
        builder: InlineIfcBuilder,
        layout: ParleyLayout<()>,
        cache_key: InlineIfcCacheKey,
    ) -> Self {
        Self::from_shaped(Rc::new(InlineIfcShaped {
            backing_text: builder.backing_text,
            layout,
            source_ranges: builder.source_ranges,
            style_ranges: builder.style_ranges,
            inline_boxes: builder.inline_boxes,
            span_inline_box_ids: builder.span_inline_box_ids,
            cache_key,
        }))
    }

    fn from_shaped(shaped: Rc<InlineIfcShaped>) -> Self {
        Self {
            shaped,
            glyph_items_cache: std::cell::OnceCell::new(),
            snapshot_cache: std::cell::OnceCell::new(),
            glyph_boxes_cache: std::cell::OnceCell::new(),
            source_texts: std::cell::Cell::new(None),
            caret_extents_cache: std::cell::OnceCell::new(),
            caret_stops_cache: std::cell::OnceCell::new(),
            caret_index_cache: std::cell::OnceCell::new(),
            paint_input_cache: std::cell::OnceCell::new(),
            line_cuts_cache: std::cell::OnceCell::new(),
            source_line_rects_cache: std::cell::OnceCell::new(),
            source_text_line_rects_cache: std::cell::OnceCell::new(),
            atomic_placements_cache: std::cell::OnceCell::new(),
            content_widths_cache: std::cell::OnceCell::new(),
        }
    }

    /// Whether this context was shaped with wrapping allowed. Without it
    /// the minimum content width equals the maximum.
    pub(crate) fn allows_wrap(&self) -> bool {
        self.cache_key.layout.allow_wrap
    }

    /// Content box widths of this formatting context: the longest piece
    /// that cannot break and the width of the unbroken lines. Independent
    /// of the width lines were broken at; computed once per context.
    pub(crate) fn content_widths(&self) -> crate::view::layout::ContentWidths {
        *self.content_widths_cache.get_or_init(|| {
            let widths = self.layout.calculate_content_widths();
            let max = if widths.max.is_finite() {
                widths.max.max(0.0)
            } else {
                0.0
            };
            let min = if widths.min.is_finite() {
                widths.min.clamp(0.0, max)
            } else {
                0.0
            };
            crate::view::layout::ContentWidths { min, max }
        })
    }

    /// The baseline of the first line, in layout coordinates (the same
    /// coordinates as the lines' `y`). Reads the line metrics only; `None`
    /// without lines.
    pub(crate) fn first_baseline(&self) -> Option<f32> {
        let baseline = self.layout.lines().next()?.metrics().baseline;
        baseline.is_finite().then_some(baseline)
    }

    /// How far glyphs reach above, below and beside a box of `height` around
    /// the lines. The font reaches above and below where a line is less high
    /// than it, and glyphs show there too: the line height only says how far
    /// lines are apart. A box that cuts the last line off has nothing below
    /// it. Beside the box are the ends of slanted glyphs.
    pub(crate) fn overhang(&self, height: f32) -> [f32; 3] {
        /// A box takes its height from the lines, give or take rounding.
        const TOLERANCE: f32 = 0.01;
        let last = self.layout.len().saturating_sub(1);
        let (Some(first), Some(last)) = (self.layout.get(0), self.layout.get(last)) else {
            return [0.0; 3];
        };
        // The line's own metrics are rounded, and may cut a row of pixels off.
        let reach = |line: &parley::Line<'_, ()>, side: fn(&parley::FontMetrics) -> f32| {
            line.runs()
                .map(|run| side(run.font_metrics()))
                .fold(0.0, f32::max)
        };
        let above = reach(&first, |font| font.ascent) - first.metrics().baseline;
        let metrics = last.metrics();
        let holds_last = metrics.block_min_coord + metrics.line_height <= height + TOLERANCE;
        let below = if holds_last {
            metrics.baseline + reach(&last, |font| font.descent) - height
        } else {
            0.0
        };
        let styles = self.style_ranges.iter().map(|range| &range.style);
        let beside = styles
            .map(|style| style.font_variant.side_overhang(style.font_size))
            .fold(0.0, f32::max);
        [above, below, beside].map(|side| if side.is_finite() { side.max(0.0) } else { 0.0 })
    }

    /// The bottom edge of the first line when it holds no glyphs, only
    /// atomic boxes; `None` when it has text or there is no line.
    pub(crate) fn first_line_bottom_without_text(&self) -> Option<f32> {
        let line = self.layout.lines().next()?;
        if line
            .items()
            .any(|item| matches!(item, PositionedLayoutItem::GlyphRun(_)))
        {
            return None;
        }
        let metrics = line.metrics();
        Some(metrics.block_min_coord + metrics.line_height)
    }

    #[cfg(test)]
    pub(crate) fn holds_derived_caches_for_test(&self) -> bool {
        self.glyph_items_cache.get().is_some()
            || self.snapshot_cache.get().is_some()
            || self.glyph_boxes_cache.get().is_some()
            || self.caret_extents_cache.get().is_some()
            || self.caret_stops_cache.get().is_some()
            || self.caret_index_cache.get().is_some()
            || self.paint_input_cache.get().is_some()
            || self.line_cuts_cache.get().is_some()
    }

    /// Drops what can be derived from the layout again.
    pub(crate) fn clear_derived_caches(&mut self) {
        self.glyph_items_cache.take();
        self.snapshot_cache.take();
        self.glyph_boxes_cache.take();
        self.source_texts.take();
        self.caret_extents_cache.take();
        self.caret_stops_cache.take();
        self.caret_index_cache.take();
        self.paint_input_cache.take();
        self.line_cuts_cache.take();
        self.source_line_rects_cache.take();
        self.source_text_line_rects_cache.take();
        self.atomic_placements_cache.take();
        self.content_widths_cache.take();
    }

    pub(crate) fn build(input: InlineIfcInput) -> Self {
        let layout_options = InlineIfcLayoutOptions::from_input(&input);
        Self::build_with_options(input, layout_options)
    }

    pub(crate) fn build_with_options(
        input: InlineIfcInput,
        layout_options: InlineIfcLayoutOptions,
    ) -> Self {
        let cache_key = input.cache_key_with_layout_options(layout_options);
        Self::build_for_key(&input, cache_key, layout_options)
    }

    /// `cache_key` is that of `input` with these options.
    fn build_for_key(
        input: &InlineIfcInput,
        cache_key: InlineIfcCacheKey,
        layout_options: InlineIfcLayoutOptions,
    ) -> Self {
        let mut builder = InlineIfcBuilder::new();
        builder.push_items(&input.items, &input.default_style, 0);
        debug_assert_eq!(
            (input.items.iter().map(InlineIfcItem::backing_len)).sum::<usize>(),
            builder.backing_text.len(),
        );

        let layout = build_parley_layout(
            &builder.backing_text,
            &input.default_style,
            &builder.style_ranges,
            &builder.inline_boxes,
            layout_options,
        );
        Self::from_parts(builder, layout, cache_key)
    }

    /// Whether laying `input` out with these options would give this again.
    pub(crate) fn is_of(&self, input: &InlineIfcInput, options: InlineIfcLayoutOptions) -> bool {
        self.cache_key.layout == InlineIfcLayoutKey::from_options(options)
            && cache_key_matches::items_match(
                &input.items,
                &input.default_style,
                &self.cache_key.content.items,
                &self.cache_key.paint.items,
            )
    }

    /// As `build_with_options`, with the shaping of `previous` if only the
    /// width or colors are new.
    pub(crate) fn build_from(
        previous: Option<&Self>,
        input: &InlineIfcInput,
        options: InlineIfcLayoutOptions,
    ) -> Self {
        let cache_key = input.cache_key_with_layout_options(options);
        match previous.filter(|previous| previous.can_reflow(&cache_key)) {
            Some(previous) => previous.reflow(input, cache_key, options),
            None => Self::build_for_key(input, cache_key, options),
        }
    }

    pub(crate) fn backing_text(&self) -> &str {
        &self.backing_text
    }

    pub(crate) fn source_ranges(&self) -> &[InlineIfcSourceRange] {
        &self.source_ranges
    }

    pub(crate) fn style_ranges(&self) -> &[InlineIfcStyleRange] {
        &self.style_ranges
    }

    pub(crate) fn inline_boxes(&self) -> &[InlineIfcBoxMapping] {
        &self.inline_boxes
    }

    pub(crate) fn cache_key(&self) -> &InlineIfcCacheKey {
        &self.cache_key
    }

    #[cfg(test)]
    pub(crate) fn source_for_byte(&self, byte_index: usize) -> Option<InlineIfcSourceId> {
        self.source_ranges
            .iter()
            .filter(|range| range.range.start <= byte_index && byte_index < range.range.end)
            .max_by_key(|range| range.depth)
            .map(|range| range.source)
    }

    pub(crate) fn style_at_byte(&self, byte_index: usize) -> Option<&InlineIfcStyle> {
        let index = (self.style_ranges).partition_point(|range| range.range.end <= byte_index);
        (self.style_ranges.get(index))
            .filter(|range| range.range.start <= byte_index)
            .map(|range| &range.style)
    }

    pub(crate) fn source_for_inline_box(&self, id: u64) -> Option<InlineIfcSourceId> {
        self.inline_boxes
            .iter()
            .find(|inline_box| inline_box.id == id)
            .map(|inline_box| inline_box.source)
    }

    pub(crate) fn line_fragments(&self) -> Vec<InlineIfcLineFragment> {
        self.decoration_fragments()
            .into_iter()
            .map(|fragment| InlineIfcLineFragment {
                line_index: fragment.line_index,
                source: fragment.source,
                range: fragment.range,
                x0: fragment.x0,
                x1: fragment.x1,
                y0: fragment.y0,
                y1: fragment.y1,
            })
            .collect()
    }

    pub(crate) fn decoration_fragments(&self) -> Vec<InlineIfcDecorationFragment> {
        let mut fragments = Vec::new();
        let mut spans = (self.source_ranges.iter())
            .filter(|source| source.kind == InlineIfcSourceKind::Span)
            .peekable();
        // Only spans have fragments. Plain text skips the glyph walks below.
        if spans.peek().is_none() {
            return fragments;
        }
        let inline_boxes = self.inline_box_placements();
        let line_ranges = (self.layout.lines())
            .map(|line| line.text_range())
            .collect::<Vec<_>>();
        let mut spans_on_lines = Vec::new();
        for source in spans {
            let first = line_ranges.partition_point(|line| line.end <= source.range.start);
            let lines = (first..line_ranges.len())
                .take_while(|&line| line_ranges[line].start < source.range.end);
            spans_on_lines.extend(lines.map(|line| (line, source)));
        }
        // Stable: the spans of a line stay in their order.
        spans_on_lines.sort_by_key(|(line, _)| *line);

        for spans in spans_on_lines.chunk_by(|(a, _), (b, _)| a == b) {
            let line_index = spans[0].0;
            let line_range = &line_ranges[line_index];
            let line_glyphs = self.glyph_boxes_of_line(line_index);
            let first_box = inline_boxes.partition_point(|placed| placed.line_index < line_index);
            let line_boxes = (inline_boxes[first_box..].iter())
                .take_while(|placed| placed.line_index == line_index);
            for (_, source) in spans {
                let start = source.range.start.max(line_range.start);
                let end = source.range.end.min(line_range.end);
                if start >= end {
                    continue;
                }
                let mut horizontal_extent: Option<(f32, f32)> = None;
                let mut vertical_extent: Option<(f32, f32)> = None;
                let mut include = |left: f32, right: f32| {
                    horizontal_extent = Some(match horizontal_extent {
                        Some((current_left, current_right)) => {
                            (current_left.min(left), current_right.max(right))
                        }
                        None => (left, right),
                    });
                };
                let mut include_vertical = |top: f32, bottom: f32| {
                    vertical_extent = Some(match vertical_extent {
                        Some((current_top, current_bottom)) => {
                            (current_top.min(top), current_bottom.max(bottom))
                        }
                        None => (top, bottom),
                    });
                };

                for glyph in line_glyphs.iter().filter(|glyph| {
                    (glyph.cluster_start as usize) < source.range.end
                        && glyph.cluster_end as usize > source.range.start
                }) {
                    include(glyph.left, glyph.right.max(glyph.left));
                    include_vertical(glyph.top, glyph.bottom);
                }

                if let Some(ids) = self.span_inline_box_ids.get(&source.source) {
                    for inline_box in
                        (line_boxes.clone()).filter(|inline_box| ids.contains(&inline_box.id))
                    {
                        include(inline_box.x, inline_box.x + inline_box.width.max(0.0));
                        include_vertical(inline_box.y, inline_box.y + inline_box.height.max(0.0));
                    }
                }

                let Some((x0, x1)) = horizontal_extent else {
                    continue;
                };
                let Some((y0, y1)) = vertical_extent else {
                    continue;
                };
                fragments.push(InlineIfcDecorationFragment {
                    line_index,
                    source: source.source,
                    range: start..end,
                    style: (source.style.clone()).or_else(|| self.style_at_byte(start).cloned()),
                    x0,
                    x1,
                    y0,
                    y1,
                });
            }
        }
        fragments
    }

    pub(crate) fn glyph_items(&self) -> Vec<InlineIfcGlyphItem> {
        self.glyph_items_ref().to_vec()
    }

    /// Memoized glyph list. Built once per shaped context; every caller
    /// after the first borrows instead of re-walking the parley layout.
    pub(crate) fn glyph_items_ref(&self) -> &[InlineIfcGlyphItem] {
        self.glyph_items_cache
            .get_or_init(|| self.compute_glyph_items())
    }

    fn compute_glyph_items(&self) -> Vec<InlineIfcGlyphItem> {
        let mut output = Vec::new();
        self.visit_glyphs(|glyph| {
            output.push(InlineIfcGlyphItem {
                line_index: glyph.line_index,
                source: glyph.source,
                cluster_range: glyph.cluster_range,
                glyph_id: glyph.glyph_id,
                x: glyph.x,
                y: glyph.y,
                advance: glyph.advance,
                font_size: glyph.font_size,
                font_data: Some(glyph.font.clone()),
                font_data_id: glyph.font.data.id(),
                font_index: glyph.font.index,
                normalized_coords_hash: glyph.normalized_coords_hash,
                skew: glyph.skew,
                style: glyph.style.clone(),
            });
        });
        into_exact_vec(output)
    }

    /// Visits every glyph of the lines as they are laid out, shown or not,
    /// in line order without keeping any of them.
    fn visit_laid_out_glyphs(&self, mut visit: impl FnMut(VisitedGlyph<'_>)) {
        let line_ranges = self
            .layout
            .lines()
            .map(|line| line.text_range())
            .collect::<Vec<_>>();
        // The first text that ends after the last glyph. Glyphs come from left
        // to right, so right-to-left text goes back through the texts of a line.
        let texts = &self.style_ranges;
        let mut text = 0;
        for (line_index, line) in self.layout.lines().enumerate() {
            let trailing_wrap_whitespace_start = line_ranges
                .get(line_index)
                .cloned()
                .filter(|_| self.is_soft_wrap_after(&line_ranges, line_index))
                .and_then(|range| self.trailing_whitespace_start(range));
            let line_metrics = line.metrics();
            // The glyph runs of one run follow each other.
            let mut consumed_run = (usize::MAX, 0);
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };

                let run = glyph_run.run();
                let run_metrics = run.font_metrics();
                let item_top = line_metrics.baseline - run_metrics.ascent;
                let item_height = (run_metrics.ascent + run_metrics.descent).max(0.0);
                let font = run.font();
                let font_size = run.font_size();
                let normalized_coords = run
                    .normalized_coords()
                    .iter()
                    .map(|coord| coord.to_bits())
                    .collect::<smallvec::SmallVec<[i16; 4]>>();
                let normalized_coords_hash = if normalized_coords.is_empty() {
                    0
                } else {
                    hash_inline_ifc_value(&normalized_coords)
                };
                let skew = run.synthesis().skew().map_or(0, |degrees| degrees as i8);
                if consumed_run.0 != run.index() {
                    consumed_run = (run.index(), 0);
                }
                // A glyph run ends where the style of the run changes. No run
                // holds text and boxes, which differ in their font size. Its
                // glyphs are read with their clusters, and placed the way
                // `GlyphRun::positioned_glyphs` does it.
                let glyphs = run
                    .visual_clusters()
                    .flat_map(|cluster| {
                        let range = cluster.text_range();
                        let style = cluster.style_index();
                        (cluster.glyphs()).map(move |glyph| (glyph, range.clone(), style))
                    })
                    .skip(consumed_run.1);
                let mut offset = glyph_run.offset();

                for (glyph, cluster_range, _) in
                    glyphs.take_while(|(_, _, style)| *style == glyph_run.style_index())
                {
                    consumed_run.1 += 1;
                    let x = glyph.x + offset;
                    offset += glyph.advance;
                    if trailing_wrap_whitespace_start
                        .is_some_and(|start| cluster_range.start >= start)
                    {
                        continue;
                    }
                    let byte = cluster_range.start;
                    while text < texts.len() && texts[text].range.end <= byte {
                        text += 1;
                    }
                    while text > 0 && texts[text - 1].range.end > byte {
                        text -= 1;
                    }
                    let Some(InlineIfcStyleRange {
                        source,
                        range: source_bytes,
                        style,
                    }) = (texts.get(text)).filter(|text| text.range.start <= byte)
                    else {
                        continue;
                    };
                    let vertical_offset = inline_vertical_align_offset(
                        style.vertical_align,
                        line_metrics.block_min_coord,
                        line_metrics.line_height,
                        item_top,
                        item_height,
                    );
                    let top = item_top + vertical_offset;
                    visit(VisitedGlyph {
                        line_index,
                        source: *source,
                        same_source_bytes: source_bytes.end - byte,
                        cluster_range,
                        glyph_id: glyph.id,
                        x,
                        y: glyph.y + glyph_run.baseline() + vertical_offset,
                        advance: glyph.advance,
                        top,
                        bottom: top + item_height,
                        font_size,
                        font,
                        normalized_coords: &normalized_coords,
                        normalized_coords_hash,
                        skew,
                        metrics: run_metrics,
                        baseline: glyph_run.baseline() + vertical_offset,
                        style,
                    });
                }
            }
        }
    }

    pub(crate) fn glyph_groups(&self) -> Vec<InlineIfcGlyphGroup> {
        let mut groups = Vec::<InlineIfcGlyphGroup>::new();
        for glyph in self.glyph_items_ref().iter().cloned() {
            if let Some(group) = groups.last_mut() {
                if group.line_index == glyph.line_index
                    && group.source == glyph.source
                    && group.style == glyph.style
                    && group.range.end == glyph.cluster_range.start
                {
                    group.range.end = glyph.cluster_range.end;
                    group.glyphs.push(glyph);
                    continue;
                }
            }

            groups.push(InlineIfcGlyphGroup {
                line_index: glyph.line_index,
                source: glyph.source,
                range: glyph.cluster_range.clone(),
                style: glyph.style.clone(),
                glyphs: vec![glyph],
            });
        }
        groups
    }

    pub(crate) fn text_paint_output(&self) -> InlineIfcTextPaintOutput {
        let glyphs = self.text_paint_glyphs();
        let runs = text_paint_runs_from_glyphs(glyphs.clone());
        let decorations = self.decoration_paint_fragments();
        InlineIfcTextPaintOutput {
            glyphs,
            runs,
            decorations,
        }
    }

    pub(crate) fn text_layout_snapshot(&self) -> InlineIfcTextLayoutSnapshot {
        self.text_layout_snapshot_ref().clone()
    }

    /// Memoized layout snapshot. Built once per shaped context.
    pub(crate) fn text_layout_snapshot_ref(&self) -> &InlineIfcTextLayoutSnapshot {
        self.snapshot_cache
            .get_or_init(|| self.compute_text_layout_snapshot())
    }

    fn compute_text_layout_snapshot(&self) -> InlineIfcTextLayoutSnapshot {
        let inline_boxes = self
            .inline_box_placements()
            .into_iter()
            .filter(|placement| placement.role == InlineIfcInlineBoxRole::Atomic)
            .collect::<Vec<_>>();
        let decorations = self.decoration_paint_fragments();
        let mut lines = (self.line_inputs().into_iter())
            .map(|line| InlineIfcTextLine {
                line_index: line.line_index,
                x: line.x,
                y: line.y,
                width: line.width,
                height: line.height,
                baseline: line.baseline,
                range: line.range,
                glyphs: Vec::new(),
            })
            .collect::<Vec<_>>();
        self.visit_glyphs(|glyph| {
            let batch_key = InlineIfcTextPaintBatchKey::of_visited(&glyph);
            lines[glyph.line_index].glyphs.push(InlineIfcTextGlyph {
                source: glyph.source,
                cluster_range: glyph.cluster_range,
                glyph_id: glyph.glyph_id,
                x: glyph.x,
                y: glyph.y,
                advance: glyph.advance,
                font_size: glyph.font_size,
                font_data: Some(glyph.font.clone()),
                font_data_id: batch_key.font_data_id,
                font_index: batch_key.font_index,
                normalized_coords_hash: glyph.normalized_coords_hash,
                batch_key,
            });
        });
        for line in &mut lines {
            line.glyphs = into_exact_vec(std::mem::take(&mut line.glyphs));
        }

        InlineIfcTextLayoutSnapshot {
            lines,
            inline_boxes,
            decorations,
        }
    }

    pub(crate) fn text_pass_paint_input(&self) -> InlineIfcTextPassPaintInput {
        self.text_pass_paint_input_ref().clone()
    }

    /// Memoized paint payload. Built when a text of this shaped context is
    /// first recorded; every paint frame after that borrows it.
    pub(crate) fn text_pass_paint_input_ref(&self) -> &InlineIfcTextPassPaintInput {
        self.paint_input_cache
            .get_or_init(|| self.compute_text_pass_paint_input())
    }

    /// Reads the shaped layout: the snapshot, which only hit tests and carets
    /// need, would stay for as long as this context does.
    fn compute_text_pass_paint_input(&self) -> InlineIfcTextPassPaintInput {
        let mut input = InlineIfcTextPassPaintInput {
            lines: self.line_inputs(),
            decorations: self.decoration_paint_fragments(),
            ..Default::default()
        };
        self.visit_glyphs(|glyph| input.push_glyph(&glyph, glyph.line_index as u32));
        input.glyphs = into_exact_vec(input.glyphs);
        input.batches = into_exact_vec(input.batches);
        input.rules = into_exact_vec(input.rules);
        input
    }

    /// Measured content size matching the legacy text engine's formula:
    /// max glyph right edge across lines by max line bottom, floored at
    /// 1.0 per axis; (1.0, 1.0) when nothing shaped.
    pub(crate) fn measure_content_size(&self) -> (f32, f32) {
        let mut max_bottom = 0.0f32;
        let mut line_count = 0usize;
        // Lines start where Parley puts them, on whole pixels. Their
        // `block_min_coord` is above that where a line is less high than the
        // font.
        let mut line_top = 0.0f64;
        for line in self.layout.lines() {
            let line_height = line.metrics().line_height;
            line_count += 1;
            max_bottom = max_bottom.max(line_top.round() as f32 + line_height);
            line_top += f64::from(line_height);
        }
        let mut max_width = 0.0f32;
        self.visit_glyphs(|glyph| {
            max_width = max_width.max(glyph.x + glyph.advance.max(0.0));
        });
        if line_count == 0 {
            return (1.0, 1.0);
        }
        (max_width.max(1.0), max_bottom.max(1.0))
    }

    pub(crate) fn text_paint_glyphs(&self) -> Vec<InlineIfcPaintGlyph> {
        self.glyph_items_ref()
            .iter()
            .cloned()
            .map(InlineIfcPaintGlyph::from)
            .collect()
    }

    pub(crate) fn text_paint_runs(&self) -> Vec<InlineIfcTextPaintRun> {
        text_paint_runs_from_glyphs(self.text_paint_glyphs())
    }

    pub(crate) fn decoration_paint_fragments(&self) -> Vec<InlineIfcDecorationPaintFragment> {
        self.decoration_fragments()
            .into_iter()
            .map(|fragment| InlineIfcDecorationPaintFragment {
                line_index: fragment.line_index,
                source: fragment.source,
                range: fragment.range,
                rect: InlineIfcPaintRect {
                    x: fragment.x0,
                    y: fragment.y0,
                    width: (fragment.x1 - fragment.x0).max(0.0),
                    height: (fragment.y1 - fragment.y0).max(0.0),
                },
                style: fragment.style,
            })
            .collect()
    }

    pub(crate) fn element_decoration_paint_fragments(
        &self,
        source: InlineIfcSourceId,
        insets: InlineIfcDecorationBoxInsets,
    ) -> Vec<InlineIfcElementDecorationPaintFragment> {
        element_decoration_paint_fragments_for_source(
            self.decoration_paint_fragments()
                .into_iter()
                .filter(|fragment| fragment.source == source),
            source,
            insets,
        )
    }

    pub(crate) fn element_decoration_draw_rect_package(
        &self,
        source: InlineIfcSourceId,
        insets: InlineIfcDecorationBoxInsets,
        style: InlineIfcElementDecorationDrawRectStyle,
    ) -> InlineIfcElementDecorationDrawRectPackage {
        element_decoration_draw_rect_package_for_source(
            self.decoration_paint_fragments()
                .into_iter()
                .filter(|fragment| fragment.source == source),
            source,
            insets,
            style,
        )
    }

    pub(crate) fn inline_box_placements(&self) -> Vec<InlineIfcInlineBoxPlacement> {
        let mut placements = Vec::new();
        if self.inline_boxes.is_empty() {
            return placements;
        }
        for (line_index, line) in self.layout.lines().enumerate() {
            for item in line.items() {
                if let PositionedLayoutItem::InlineBox(inline_box) = item {
                    if let Some(mapping) = self.inline_boxes.get(inline_box.id as usize) {
                        placements.push(InlineIfcInlineBoxPlacement {
                            id: inline_box.id,
                            source: mapping.source,
                            line_index,
                            x: inline_box.x,
                            y: inline_box.y,
                            width: inline_box.width,
                            height: inline_box.height,
                            role: mapping.role,
                        });
                    }
                }
            }
        }
        placements
    }

    pub(crate) fn atomic_box_placement_package(
        &self,
        source: InlineIfcSourceId,
    ) -> InlineIfcAtomicBoxPlacementPackage {
        InlineIfcAtomicBoxPlacementPackage {
            source,
            placements: self
                .atomic_placements_by_source()
                .get(&source)
                .cloned()
                .unwrap_or_default(),
        }
    }

    /// Each atomic inline box in line order, under every source with an
    /// atomic mapping for its id (the first such mapping per source).
    fn atomic_placements_by_source(
        &self,
    ) -> &HashMap<InlineIfcSourceId, Vec<InlineIfcAtomicBoxPlacement>> {
        self.atomic_placements_cache.get_or_init(|| {
            let mut placements = HashMap::<_, Vec<_>>::new();
            if !self
                .inline_boxes
                .iter()
                .any(|mapping| mapping.role == InlineIfcInlineBoxRole::Atomic)
            {
                return placements;
            }
            let mut mapped_sources = Vec::new();
            for (line_index, line) in self.layout.lines().enumerate() {
                for item in line.items() {
                    let PositionedLayoutItem::InlineBox(inline_box) = item else {
                        continue;
                    };
                    mapped_sources.clear();
                    for mapping in self.inline_boxes.iter().filter(|mapping| {
                        mapping.id == inline_box.id
                            && mapping.role == InlineIfcInlineBoxRole::Atomic
                    }) {
                        if mapped_sources.contains(&mapping.source) {
                            continue;
                        }
                        mapped_sources.push(mapping.source);
                        placements.entry(mapping.source).or_default().push(
                            InlineIfcAtomicBoxPlacement {
                                id: inline_box.id,
                                source: mapping.source,
                                insertion_byte: mapping.insertion_byte,
                                line_index,
                                rect: InlineIfcPaintRect {
                                    x: inline_box.x,
                                    y: inline_box.y,
                                    width: inline_box.width,
                                    height: inline_box.height,
                                },
                                measurement: mapping.measurement.clone(),
                            },
                        );
                    }
                }
            }
            placements
        })
    }

    #[cfg(test)]
    fn shaped_mut_for_test(&mut self) -> &mut InlineIfcShaped {
        Rc::make_mut(&mut self.shaped)
    }

    #[cfg(test)]
    pub(crate) fn tamper_atomic_measurement_for_test(
        &mut self,
        source: InlineIfcSourceId,
        constraint: bool,
    ) {
        let mapping = self
            .shaped_mut_for_test()
            .inline_boxes
            .iter_mut()
            .find(|mapping| {
                mapping.role == InlineIfcInlineBoxRole::Atomic && mapping.source == source
            })
            .expect("test fixture must retain the atomic source mapping");
        if constraint {
            mapping.measurement.constraints.max_width = Some(999.0);
        } else {
            mapping.measurement.measured_size.width += 1.0;
        }
        self.clear_derived_caches();
    }

    #[cfg(test)]
    pub(crate) fn tamper_atomic_insertion_byte_for_test(&mut self, source: InlineIfcSourceId) {
        let mapping = self
            .shaped_mut_for_test()
            .inline_boxes
            .iter_mut()
            .find(|mapping| {
                mapping.role == InlineIfcInlineBoxRole::Atomic && mapping.source == source
            })
            .expect("test fixture must retain the atomic source mapping");
        mapping.insertion_byte = mapping.insertion_byte.saturating_add(1);
        self.clear_derived_caches();
    }

    /// Per-line bounding rects of the glyph runs contributed by `source`,
    /// in IFC content coordinates. Used as the hit-test/selection geometry
    /// for text owned by a unified inline IFC root.
    pub(crate) fn source_line_rects(&self, source: InlineIfcSourceId) -> Vec<InlineIfcPaintRect> {
        self.source_line_rects_map()
            .get(&source)
            .cloned()
            .unwrap_or_default()
    }

    /// One glyph pass building every source's per-line rects at once.
    /// Shaped state is immutable, so per-segment callers (one per
    /// TextArea run) amortize to O(1) lookups instead of rescanning
    /// every glyph per source.
    fn source_line_rects_map(&self) -> &HashMap<InlineIfcSourceId, Vec<InlineIfcPaintRect>> {
        self.source_line_rects_cache.get_or_init(|| {
            let snapshot = self.text_layout_snapshot_ref();
            let mut map: HashMap<InlineIfcSourceId, Vec<InlineIfcPaintRect>> = HashMap::new();
            let mut extents: HashMap<InlineIfcSourceId, (f32, f32)> = HashMap::new();
            for line in &snapshot.lines {
                extents.clear();
                for glyph in line.glyphs.iter() {
                    let start = glyph.x;
                    let end = start + glyph.advance;
                    let entry = extents.entry(glyph.source).or_insert((start, end));
                    entry.0 = entry.0.min(start);
                    entry.1 = entry.1.max(end);
                }
                for (source, (left, right)) in extents.drain() {
                    if right <= left {
                        continue;
                    }
                    map.entry(source).or_default().push(InlineIfcPaintRect {
                        x: left,
                        y: line.y,
                        width: right - left,
                        height: line.height,
                    });
                }
            }
            map
        })
    }

    pub(crate) fn element_package_distributor(
        &self,
        input: InlineIfcElementPackageDistributionInput,
    ) -> InlineIfcElementPackageDistributor {
        self.prepare_source_texts();
        let mut fragments_by_source = HashMap::<_, Vec<_>>::new();
        for fragment in self.decoration_paint_fragments() {
            (fragments_by_source.entry(fragment.source).or_default()).push(fragment);
        }
        let mut packages_by_source =
            HashMap::<InlineIfcSourceId, InlineIfcDistributedElementPackages>::new();

        for source in input.decoration_sources {
            let fragments = fragments_by_source.get(&source.source);
            let package = element_decoration_draw_rect_package_for_source(
                fragments.into_iter().flatten().cloned(),
                source.source,
                source.slice_insets,
                source.draw_rect_style,
            );
            if package.fragments.is_empty() {
                continue;
            }
            packages_by_source
                .entry(source.source)
                .or_insert_with(|| InlineIfcDistributedElementPackages::new(source.source))
                .decoration_draw_rect = Some(package);
        }

        for source in input.atomic_sources {
            let package = self.atomic_box_placement_package(source);
            if package.placements.is_empty() {
                continue;
            }
            packages_by_source
                .entry(source)
                .or_insert_with(|| InlineIfcDistributedElementPackages::new(source))
                .atomic_placement = Some(package);
        }

        packages_by_source.retain(|_, package| !package.is_empty());
        InlineIfcElementPackageDistributor { packages_by_source }
    }

    pub(crate) fn hit_test_point(&self, x: f32, y: f32) -> Option<InlineIfcHitTestResult> {
        for placement in self
            .inline_box_placements()
            .into_iter()
            .filter(|placement| placement.role == InlineIfcInlineBoxRole::Atomic)
        {
            if point_in_rect(
                x,
                y,
                placement.x,
                placement.y,
                placement.width,
                placement.height,
            ) {
                return Some(InlineIfcHitTestResult {
                    x,
                    y,
                    target: InlineIfcHitTarget::InlineBox {
                        source: placement.source,
                        id: placement.id,
                        line_index: placement.line_index,
                    },
                });
            }
        }

        let byte_index = clamp_utf8_boundary(
            &self.backing_text,
            ParleyCursor::from_point(&self.layout, x, y).index(),
        );
        let caret = self.caret_geometry_for_byte(byte_index, InlineIfcCaretAffinity::Downstream)?;
        Some(InlineIfcHitTestResult {
            x,
            y,
            target: InlineIfcHitTarget::Text {
                source: caret.source,
                byte_index,
                line_index: caret.line_index,
                style: caret.style,
            },
        })
    }

    fn caret_index(&self) -> &caret_index::CaretIndex {
        self.caret_index_cache.get_or_init(|| {
            let len = self.backing_text.len();
            caret_index::CaretIndex::new(&self.layout, len, &self.source_ranges)
        })
    }

    fn caret_rect(
        &self,
        byte_index: usize,
        affinity: InlineIfcCaretAffinity,
    ) -> InlineIfcPaintRect {
        let index = self.caret_index();
        // A text may start after a box or an inset, and its caret with it.
        let starts_text = affinity == InlineIfcCaretAffinity::Downstream
            && index
                .texts_at(byte_index)
                .any(|text| self.source_ranges[text].range.start == byte_index);
        starts_text
            .then(|| index.left_edge(byte_index))
            .flatten()
            .unwrap_or_else(|| index.rect(byte_index, affinity))
    }

    /// Where the caret at a byte is on its line, and the index of the line.
    pub(crate) fn caret_x_for_byte(
        &self,
        byte_index: usize,
        affinity: InlineIfcCaretAffinity,
    ) -> Option<(f32, usize)> {
        let byte_index = clamp_utf8_boundary(&self.backing_text, byte_index);
        let rect = self.caret_rect(byte_index, affinity);
        let line_index = self.line_index_for_cursor_y(rect.y)?;
        self.source_for_caret_byte(byte_index, affinity)?;
        Some((rect.x, line_index))
    }

    pub(crate) fn caret_geometry_for_byte(
        &self,
        byte_index: usize,
        affinity: InlineIfcCaretAffinity,
    ) -> Option<InlineIfcCaretGeometry> {
        let byte_index = clamp_utf8_boundary(&self.backing_text, byte_index);
        let rect = self.caret_rect(byte_index, affinity);
        let line_index = self.line_index_for_cursor_y(rect.y)?;
        let source = self.source_for_caret_byte(byte_index, affinity)?;
        let style = self.style_for_caret_byte(byte_index).cloned();
        let rects = self.source_text_line_rects(source);
        let (y, height) = rects
            .binary_search_by_key(&line_index, |(index, _)| *index)
            .ok()
            .map(|index| &rects[index])
            .map(|(_, rect)| (rect.y, rect.height))
            .unwrap_or((rect.y, rect.height.max(1.0)));
        Some(InlineIfcCaretGeometry {
            source,
            byte_index,
            affinity,
            line_index,
            x: rect.x,
            y,
            height,
            style,
        })
    }

    pub(crate) fn visual_caret_stops(&self) -> Vec<InlineIfcCaretStop> {
        self.visual_caret_stops_ref().to_vec()
    }

    /// Memoized whole-layout caret stops (built once per shaped context).
    pub(crate) fn visual_caret_stops_ref(&self) -> &[InlineIfcCaretStop] {
        self.caret_stops_cache
            .get_or_init(|| self.compute_visual_caret_stops())
    }

    /// Lists every place a caret stop may be at, line by line in visual order.
    fn visit_caret_candidates(&self, mut visit: impl FnMut(InlineIfcCaretCandidate)) {
        let inline_box_placements = self
            .inline_box_placements()
            .into_iter()
            .filter(|placement| placement.role == InlineIfcInlineBoxRole::Atomic)
            .collect::<Vec<_>>();
        let line_text_ranges = self
            .layout
            .lines()
            .map(|line| line.text_range())
            .collect::<Vec<_>>();
        for (line_index, line) in self.layout.lines().enumerate() {
            let line_range = line.text_range();
            let text_range = self.without_outer_boxes(line_range.clone());
            if text_range.is_empty() {
                if line_range.is_empty() {
                    self.visit_empty_line_caret_candidates(
                        &mut visit,
                        line_index,
                        line_range.start,
                    );
                }
                for placement in inline_box_placements
                    .iter()
                    .filter(|placement| placement.line_index == line_index)
                {
                    self.visit_inline_box_caret_candidates(&mut visit, placement);
                }
                continue;
            }
            let is_soft_wrap = self.is_soft_wrap_after(&line_text_ranges, line_index);
            // Parley consumes whitespace at a word-wrap boundary: it has
            // no glyph and must not create a second, invisible caret stop.
            // Keep the upper-line tail before that whitespace; the lower
            // line starts after it.
            let trailing_wrap_whitespace_start = is_soft_wrap
                .then(|| self.trailing_whitespace_start(line_range.clone()))
                .flatten();
            let mandatory_line_break_start = self.mandatory_line_break_start(&line_range);
            visit(InlineIfcCaretCandidate {
                line_index,
                byte_index: text_range.start,
                affinity: InlineIfcCaretAffinity::Downstream,
                is_line_head: true,
                is_line_tail: false,
                is_soft_wrap_boundary: false,
                placed: None,
            });

            for glyph in self.glyph_boxes_of_line(line_index) {
                let cluster_range = glyph.cluster_start as usize..glyph.cluster_end as usize;
                visit(InlineIfcCaretCandidate {
                    line_index,
                    byte_index: cluster_range.start,
                    affinity: InlineIfcCaretAffinity::Downstream,
                    is_line_head: cluster_range.start == text_range.start,
                    is_line_tail: false,
                    is_soft_wrap_boundary: false,
                    placed: None,
                });
                visit(InlineIfcCaretCandidate {
                    line_index,
                    byte_index: cluster_range.end,
                    affinity: InlineIfcCaretAffinity::Upstream,
                    is_line_head: false,
                    is_line_tail: cluster_range.end == text_range.end,
                    is_soft_wrap_boundary: false,
                    placed: None,
                });
            }

            visit(InlineIfcCaretCandidate {
                line_index,
                byte_index: trailing_wrap_whitespace_start
                    .or(mandatory_line_break_start)
                    .unwrap_or(text_range.end),
                affinity: InlineIfcCaretAffinity::Upstream,
                is_line_head: false,
                is_line_tail: true,
                is_soft_wrap_boundary: trailing_wrap_whitespace_start.is_none() && is_soft_wrap,
                placed: None,
            });
            let next_text = is_soft_wrap
                .then(|| line_text_ranges.get(line_index + 1).cloned())
                .flatten()
                .map(|next_range| self.without_outer_boxes(next_range))
                .filter(|next_text| !next_text.is_empty());
            if let Some(next_text) = next_text {
                visit(InlineIfcCaretCandidate {
                    line_index: line_index + 1,
                    byte_index: next_text.start,
                    affinity: InlineIfcCaretAffinity::Downstream,
                    is_line_head: true,
                    is_line_tail: false,
                    is_soft_wrap_boundary: true,
                    placed: None,
                });
            }
        }
    }

    /// The inline box whose character in the backing text is at `byte_index`.
    fn inline_box_at(&self, byte_index: usize) -> Option<&InlineIfcBoxMapping> {
        self.inline_boxes
            .binary_search_by_key(&byte_index, |inline_box| inline_box.insertion_byte)
            .ok()
            .map(|index| &self.inline_boxes[index])
    }

    /// `range` without the inline boxes it starts and ends with: empty if it
    /// holds nothing else.
    fn without_outer_boxes(&self, mut range: Range<usize>) -> Range<usize> {
        const BOX_LEN: usize = INLINE_BOX_CHAR.len_utf8();
        while range.start < range.end && self.inline_box_at(range.start).is_some() {
            range.start += BOX_LEN;
        }
        while range.end >= range.start + BOX_LEN
            && self.inline_box_at(range.end - BOX_LEN).is_some()
        {
            range.end -= BOX_LEN;
        }
        range
    }

    fn compute_visual_caret_stops(&self) -> Vec<InlineIfcCaretStop> {
        let mut stops = InlineIfcCaretStopBuffer::default();
        self.visit_caret_candidates(|candidate| self.push_caret_stop(&mut stops, candidate));
        let line_count = self.layout.len();
        let mut heads = vec![None; line_count];
        let mut has_tail = vec![false; line_count];
        for (index, stop) in stops.values.iter().enumerate() {
            if stop.is_line_head && heads[stop.line_index].is_none() {
                heads[stop.line_index] = Some(index);
            }
            has_tail[stop.line_index] |= stop.is_line_tail;
        }
        for line_index in 0..line_count {
            if has_tail[line_index] {
                continue;
            }
            if let Some(head) = heads[line_index].map(|index| stops.values[index].clone()) {
                stops.push(
                    InlineIfcCaretStop {
                        affinity: InlineIfcCaretAffinity::Upstream,
                        is_line_head: false,
                        is_line_tail: true,
                        is_soft_wrap_boundary: false,
                        ..head
                    },
                    false,
                );
            }
        }
        into_exact_vec(stops.values)
    }

    /// Returns the byte position before whitespace that Parley consumed at
    /// the end of a soft-wrapped visual line. The source text retains those
    /// characters for editing; they simply have no visual/caret position.
    /// The edges of spans show nothing either, and are looked past.
    fn trailing_whitespace_start(&self, range: Range<usize>) -> Option<usize> {
        let text = self.backing_text.get(range.clone())?;
        let mut whitespace_start = None;
        for (offset, ch) in text.char_indices().rev() {
            let byte_index = range.start + offset;
            if ch.is_whitespace() {
                whitespace_start = Some(byte_index);
            } else if ch != INLINE_BOX_CHAR
                || (self.inline_box_at(byte_index))
                    .is_none_or(|inline_box| inline_box.role == InlineIfcInlineBoxRole::Atomic)
            {
                break;
            }
        }
        whitespace_start
    }

    fn is_soft_wrap_after(&self, line_ranges: &[Range<usize>], line_index: usize) -> bool {
        let Some(range) = line_ranges.get(line_index) else {
            return false;
        };
        let Some(next) = line_ranges.get(line_index + 1) else {
            return false;
        };
        next.start == range.end && self.mandatory_line_break_start(range).is_none()
    }

    fn mandatory_line_break_start(&self, range: &Range<usize>) -> Option<usize> {
        let text = self.backing_text.get(range.clone())?;
        let (mut offset, ch) = text.char_indices().next_back()?;
        if !is_mandatory_line_break(ch) {
            return None;
        }
        if ch == '\n' && text[..offset].ends_with('\r') {
            offset -= '\r'.len_utf8();
        }
        Some(range.start + offset)
    }

    /// Byte ranges of whitespace consumed at automatic word-wrap points.
    /// The text remains in the backing string, but has neither paint glyphs
    /// nor an intermediate caret position.
    pub(crate) fn soft_wrap_trailing_whitespace_ranges(&self) -> Vec<Range<usize>> {
        let line_ranges = self
            .layout
            .lines()
            .map(|line| line.text_range())
            .collect::<Vec<_>>();
        line_ranges
            .iter()
            .enumerate()
            .filter_map(|(line_index, range)| {
                self.is_soft_wrap_after(&line_ranges, line_index)
                    .then(|| self.trailing_whitespace_start(range.clone()))
                    .flatten()
                    .map(|start| start..range.end)
            })
            .collect()
    }

    pub(crate) fn selection_rects_for_global_range(
        &self,
        range: Range<usize>,
    ) -> Vec<InlineIfcSelectionRect> {
        let start = clamp_utf8_boundary(&self.backing_text, range.start.min(range.end));
        let end = clamp_utf8_boundary(&self.backing_text, range.start.max(range.end));
        if start == end {
            return Vec::new();
        }
        self.selection_rects_for_range_and_source(start..end, None)
    }

    pub(crate) fn selection_rects_for_source_range(
        &self,
        source: InlineIfcSourceId,
        range: Range<usize>,
    ) -> Vec<InlineIfcSelectionRect> {
        let start = clamp_utf8_boundary(&self.backing_text, range.start.min(range.end));
        let end = clamp_utf8_boundary(&self.backing_text, range.start.max(range.end));
        if start == end {
            return Vec::new();
        }
        self.selection_rects_for_range_and_source(start..end, Some(source))
    }

    fn selection_rects_for_range_and_source(
        &self,
        range: Range<usize>,
        source_filter: Option<InlineIfcSourceId>,
    ) -> Vec<InlineIfcSelectionRect> {
        let mut rects = Vec::new();
        for (line_index, line) in self.layout.lines().enumerate() {
            let line_range = line.text_range();
            let metrics = line.metrics();
            let line_start = range.start.max(line_range.start);
            let line_end = range.end.min(line_range.end);
            if line_start >= line_end {
                continue;
            }

            for source_range in self.source_ranges.iter().filter(|source_range| {
                source_range.kind == InlineIfcSourceKind::Text
                    && source_filter.is_none_or(|source| source == source_range.source)
            }) {
                let start = line_start.max(source_range.range.start);
                let end = line_end.min(source_range.range.end);
                if start >= end {
                    continue;
                }

                let start_cursor =
                    ParleyCursor::from_byte_index(&self.layout, start, Affinity::Downstream)
                        .geometry(&self.layout, 0.0);
                let end_cursor =
                    ParleyCursor::from_byte_index(&self.layout, end, Affinity::Upstream)
                        .geometry(&self.layout, 0.0);
                let left = (start_cursor.x0 as f32).min(end_cursor.x0 as f32);
                let right = (start_cursor.x0 as f32).max(end_cursor.x0 as f32);
                let text_rect = self
                    .source_text_line_rects(source_range.source)
                    .iter()
                    .find(|(index, _)| *index == line_index)
                    .map(|(_, rect)| *rect);
                rects.push(InlineIfcSelectionRect {
                    line_index,
                    source: source_range.source,
                    range: start..end,
                    rect: InlineIfcPaintRect {
                        x: left,
                        y: text_rect
                            .map(|rect| rect.y)
                            .unwrap_or(metrics.block_min_coord),
                        width: (right - left).max(1.0),
                        height: text_rect
                            .map(|rect| rect.height)
                            .unwrap_or(metrics.line_height)
                            .max(1.0),
                    },
                    style: self.style_at_byte(start).cloned(),
                });
            }
        }
        rects
    }

    /// Adds the stop `candidate` stands for, unless the text puts it on
    /// another line.
    fn push_caret_stop(
        &self,
        stops: &mut InlineIfcCaretStopBuffer,
        candidate: InlineIfcCaretCandidate,
    ) {
        let InlineIfcCaretCandidate {
            line_index,
            byte_index,
            affinity,
            is_line_head,
            is_line_tail,
            is_soft_wrap_boundary,
            placed,
        } = candidate;
        let distinguish_soft_wrap = placed.is_none();
        let (byte_index, placed, style) = match placed {
            Some(placed) => (
                byte_index,
                placed,
                self.style_for_caret_byte(byte_index).cloned(),
            ),
            None => {
                let Some(caret) = self.caret_geometry_for_byte(byte_index, affinity) else {
                    return;
                };
                if !is_soft_wrap_boundary && caret.line_index != line_index {
                    return;
                }
                let placed = InlineIfcPlacedCaret {
                    source: caret.source,
                    x: caret.x,
                    y: caret.y,
                    height: caret.height,
                };
                (caret.byte_index, placed, caret.style)
            }
        };
        stops.push(
            InlineIfcCaretStop {
                source: placed.source,
                byte_index,
                affinity,
                line_index,
                x: placed.x,
                y: placed.y,
                height: placed.height,
                style,
                is_line_head,
                is_line_tail,
                is_soft_wrap_boundary,
            },
            distinguish_soft_wrap,
        );
    }

    fn visit_empty_line_caret_candidates(
        &self,
        visit: &mut impl FnMut(InlineIfcCaretCandidate),
        line_index: usize,
        byte_index: usize,
    ) {
        // Both edges of the line are the same place in the text.
        let Some(source) =
            self.source_for_caret_byte(byte_index, InlineIfcCaretAffinity::Downstream)
        else {
            return;
        };
        let Some(line) = self.layout.get(line_index) else {
            return;
        };
        let metrics = line.metrics();
        for (is_line_head, x) in [
            (true, metrics.inline_min_coord),
            (false, metrics.inline_max_coord),
        ] {
            visit(InlineIfcCaretCandidate {
                line_index,
                byte_index,
                affinity: InlineIfcCaretAffinity::of_line_edge(is_line_head),
                is_line_head,
                is_line_tail: !is_line_head,
                is_soft_wrap_boundary: false,
                placed: Some(InlineIfcPlacedCaret {
                    source,
                    x,
                    y: metrics.block_min_coord,
                    height: metrics.line_height.max(1.0),
                }),
            });
        }
    }

    fn visit_inline_box_caret_candidates(
        &self,
        visit: &mut impl FnMut(InlineIfcCaretCandidate),
        placement: &InlineIfcInlineBoxPlacement,
    ) {
        let Some(mapping) = self
            .inline_boxes
            .iter()
            .find(|mapping| mapping.id == placement.id)
        else {
            return;
        };
        for is_line_head in [true, false] {
            visit(InlineIfcCaretCandidate {
                line_index: placement.line_index,
                byte_index: mapping.insertion_byte,
                affinity: InlineIfcCaretAffinity::of_line_edge(is_line_head),
                is_line_head,
                is_line_tail: !is_line_head,
                is_soft_wrap_boundary: false,
                placed: Some(InlineIfcPlacedCaret {
                    source: mapping.source,
                    x: if is_line_head {
                        placement.x
                    } else {
                        placement.x + placement.width
                    },
                    y: placement.y,
                    height: placement.height.max(1.0),
                }),
            });
        }
    }

    /// The text a caret at `byte_index` belongs to. Where one text ends and
    /// the next one starts, `affinity` tells which of the two it is.
    fn source_for_caret_byte(
        &self,
        byte_index: usize,
        affinity: InlineIfcCaretAffinity,
    ) -> Option<InlineIfcSourceId> {
        self.caret_index()
            .texts_at(byte_index)
            .map(|text| &self.source_ranges[text])
            .max_by_key(|source| {
                let holds_neighbor = match affinity {
                    InlineIfcCaretAffinity::Upstream => source.range.start < byte_index,
                    InlineIfcCaretAffinity::Downstream => byte_index < source.range.end,
                };
                (holds_neighbor, source.depth)
            })
            .map(|source| source.source)
    }

    fn style_for_caret_byte(&self, byte_index: usize) -> Option<&InlineIfcStyle> {
        self.style_at_byte(byte_index).or_else(|| {
            byte_index
                .checked_sub(1)
                .and_then(|previous| self.style_at_byte(previous))
        })
    }

    /// The line a cursor that starts at `y` is on. A cursor starts where its
    /// line does, which is also where the line above ends.
    fn line_index_for_cursor_y(&self, y: f32) -> Option<usize> {
        let mut low = 0;
        let mut high = self.layout.len();
        while low < high {
            let mid = low + (high - low) / 2;
            if self.layout.get(mid)?.metrics().block_min_coord <= y {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let index = low.checked_sub(1)?;
        let line = self.layout.get(index)?;
        let metrics = line.metrics();
        (y <= metrics.block_min_coord + metrics.line_height).then_some(index)
    }
}

fn is_mandatory_line_break(ch: char) -> bool {
    matches!(
        ch,
        '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

fn point_in_rect(x: f32, y: f32, rect_x: f32, rect_y: f32, width: f32, height: f32) -> bool {
    rect_x <= x && x <= rect_x + width && rect_y <= y && y <= rect_y + height
}

fn clamp_utf8_boundary(value: &str, mut byte_index: usize) -> usize {
    byte_index = byte_index.min(value.len());
    while byte_index > 0 && !value.is_char_boundary(byte_index) {
        byte_index -= 1;
    }
    byte_index
}

fn f32_cache_bits(value: f32) -> u32 {
    if value == 0.0 {
        0.0f32.to_bits()
    } else {
        value.to_bits()
    }
}

fn hash_inline_ifc_value<T: std::hash::Hash + ?Sized>(value: &T) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(value, &mut hasher);
    hasher.finish()
}

pub(crate) fn element_decoration_paint_fragments_for_source<I>(
    fragments: I,
    source: InlineIfcSourceId,
    insets: InlineIfcDecorationBoxInsets,
) -> Vec<InlineIfcElementDecorationPaintFragment>
where
    I: IntoIterator<Item = InlineIfcDecorationPaintFragment>,
{
    let mut fragments = fragments
        .into_iter()
        .filter(|fragment| fragment.source == source)
        .collect::<Vec<_>>();
    fragments.sort_by(|a, b| {
        a.line_index
            .cmp(&b.line_index)
            .then(a.range.start.cmp(&b.range.start))
            .then(a.range.end.cmp(&b.range.end))
    });

    let last_index = fragments.len().saturating_sub(1);
    fragments
        .into_iter()
        .enumerate()
        .map(|(index, fragment)| {
            let is_first_for_source = index == 0;
            let is_last_for_source = index == last_index;
            let left = if is_first_for_source {
                insets.left
            } else {
                0.0
            };
            let right = if is_last_for_source {
                insets.right
            } else {
                0.0
            };
            InlineIfcElementDecorationPaintFragment {
                line_index: fragment.line_index,
                source: fragment.source,
                range: fragment.range,
                rect: InlineIfcPaintRect {
                    x: fragment.rect.x - left,
                    y: fragment.rect.y - insets.top,
                    width: fragment.rect.width + left + right,
                    height: fragment.rect.height + insets.top + insets.bottom,
                },
                is_first_for_source,
                is_last_for_source,
            }
        })
        .collect()
}

pub(crate) fn element_decoration_draw_rect_package_for_source<I>(
    fragments: I,
    source: InlineIfcSourceId,
    insets: InlineIfcDecorationBoxInsets,
    style: InlineIfcElementDecorationDrawRectStyle,
) -> InlineIfcElementDecorationDrawRectPackage
where
    I: IntoIterator<Item = InlineIfcDecorationPaintFragment>,
{
    let fragments = element_decoration_paint_fragments_for_source(fragments, source, insets)
        .into_iter()
        .map(|fragment| {
            let rect = fragment.rect;
            InlineIfcElementDecorationDrawRect {
                line_index: fragment.line_index,
                source: fragment.source,
                range: fragment.range,
                rect,
                style_key: style.style_key,
                slice_insets: insets,
                is_first_for_source: fragment.is_first_for_source,
                is_last_for_source: fragment.is_last_for_source,
                metadata: InlineIfcDrawRectMetadata {
                    position: [rect.x, rect.y],
                    size: [rect.width, rect.height],
                    fill_color: style.fill_color,
                    border_widths: style.border_widths,
                    border_colors: style.border_colors,
                },
            }
        })
        .collect();

    InlineIfcElementDecorationDrawRectPackage {
        source,
        style_key: style.style_key,
        slice_insets: insets,
        fragments,
    }
}

fn content_key_items_for(
    items: &[InlineIfcItem],
    inherited_style: &InlineIfcStyle,
) -> Vec<InlineIfcContentKeyItem> {
    items
        .iter()
        .map(|item| content_key_item_for(item, inherited_style))
        .collect()
}

fn content_key_item_for(
    item: &InlineIfcItem,
    inherited_style: &InlineIfcStyle,
) -> InlineIfcContentKeyItem {
    match item {
        InlineIfcItem::TextSpan {
            source,
            text,
            style,
        } => {
            let resolved_style = style.as_ref().unwrap_or(inherited_style);
            InlineIfcContentKeyItem::Text {
                source: *source,
                text: text.clone(),
                shape_style: InlineIfcStyleKey::from_style(resolved_style),
            }
        }
        InlineIfcItem::Span {
            source,
            style,
            children,
            edge_insets,
        } => {
            let resolved_style = style.as_ref().unwrap_or(inherited_style);
            InlineIfcContentKeyItem::Span {
                source: *source,
                shape_style: InlineIfcStyleKey::from_style(resolved_style),
                children: content_key_items_for(children, resolved_style),
                edge_insets_bits: [edge_insets[0].to_bits(), edge_insets[1].to_bits()],
            }
        }
        InlineIfcItem::AtomicInlineBox {
            source,
            measurement,
        } => InlineIfcContentKeyItem::AtomicInlineBox {
            source: *source,
            shape_key: InlineIfcAtomicBoxShapeKey::from_measurement(measurement),
        },
        InlineIfcItem::GapSpacer { source, width } => InlineIfcContentKeyItem::GapSpacer {
            source: *source,
            width_bits: width.max(0.0).to_bits(),
        },
    }
}

fn paint_key_items_for(
    items: &[InlineIfcItem],
    inherited_style: &InlineIfcStyle,
) -> Vec<InlineIfcPaintKeyItem> {
    items
        .iter()
        .map(|item| paint_key_item_for(item, inherited_style))
        .collect()
}

fn paint_key_item_for(
    item: &InlineIfcItem,
    inherited_style: &InlineIfcStyle,
) -> InlineIfcPaintKeyItem {
    match item {
        InlineIfcItem::TextSpan { source, style, .. } => {
            let resolved_style = style.as_ref().unwrap_or(inherited_style);
            InlineIfcPaintKeyItem::Text {
                source: *source,
                paint_style: InlineIfcPaintStyleKey::from_style(resolved_style),
            }
        }
        InlineIfcItem::Span {
            source,
            style,
            children,
            ..
        } => {
            let resolved_style = style.as_ref().unwrap_or(inherited_style);
            InlineIfcPaintKeyItem::Span {
                source: *source,
                paint_style: InlineIfcPaintStyleKey::from_style(resolved_style),
                children: paint_key_items_for(children, resolved_style),
            }
        }
        InlineIfcItem::AtomicInlineBox { source, .. } => {
            InlineIfcPaintKeyItem::AtomicInlineBox { source: *source }
        }
        InlineIfcItem::GapSpacer { source, .. } => {
            InlineIfcPaintKeyItem::GapSpacer { source: *source }
        }
    }
}

fn text_paint_runs_from_glyphs(glyphs: Vec<InlineIfcPaintGlyph>) -> Vec<InlineIfcTextPaintRun> {
    let mut runs = Vec::<InlineIfcTextPaintRun>::new();
    for glyph in glyphs {
        if let Some(run) = runs.last_mut() {
            if run.line_index == glyph.line_index
                && run.source == glyph.source
                && run.batch_key == glyph.batch_key
                && run.style == glyph.style
                && run.range.end == glyph.cluster_range.start
            {
                run.range.end = glyph.cluster_range.end;
                run.glyphs.push(glyph);
                continue;
            }
        }

        runs.push(InlineIfcTextPaintRun {
            line_index: glyph.line_index,
            source: glyph.source,
            range: glyph.cluster_range.clone(),
            style: glyph.style.clone(),
            batch_key: glyph.batch_key,
            glyphs: vec![glyph],
        });
    }
    runs
}

fn brush_to_text_color(brush: [u8; 4]) -> [f32; 4] {
    // IFC brushes are packed sRGBA, while every render pipeline consumes
    // linear RGB. Platform-specific surface handling belongs to Viewport's
    // `surface_target_format`: an sRGB view performs linear→sRGB on store
    // (including WebGPU's sRGB view over non-sRGB canvas storage). Feeding
    // packed sRGB values directly here double-encodes text only, so its color
    // no longer matches rect/background passes.
    [
        srgb_to_linear(brush[0]),
        srgb_to_linear(brush[1]),
        srgb_to_linear(brush[2]),
        brush[3] as f32 / 255.0,
    ]
}

fn inline_vertical_align_offset(
    vertical_align: crate::style::VerticalAlign,
    line_top: f32,
    line_height: f32,
    item_top: f32,
    item_height: f32,
) -> f32 {
    match vertical_align {
        crate::style::VerticalAlign::Baseline => 0.0,
        crate::style::VerticalAlign::Top => line_top - item_top,
        crate::style::VerticalAlign::Bottom => line_top + line_height - (item_top + item_height),
        crate::style::VerticalAlign::Middle => {
            line_top + line_height * 0.5 - (item_top + item_height * 0.5)
        }
    }
}

struct InlineIfcBuilder {
    backing_text: String,
    source_ranges: Vec<InlineIfcSourceRange>,
    style_ranges: Vec<InlineIfcStyleRange>,
    inline_boxes: Vec<InlineIfcBoxMapping>,
    span_inline_box_ids: HashMap<InlineIfcSourceId, Vec<u64>>,
    next_inline_box_id: u64,
}

impl InlineIfcBuilder {
    fn new() -> Self {
        Self {
            backing_text: String::new(),
            source_ranges: Vec::new(),
            style_ranges: Vec::new(),
            inline_boxes: Vec::new(),
            span_inline_box_ids: HashMap::new(),
            next_inline_box_id: 0,
        }
    }

    fn push_items(
        &mut self,
        items: &[InlineIfcItem],
        inherited_style: &InlineIfcStyle,
        depth: usize,
    ) {
        for item in items {
            self.push_item(item, inherited_style, depth);
        }
    }

    fn push_item(&mut self, item: &InlineIfcItem, inherited_style: &InlineIfcStyle, depth: usize) {
        match item {
            InlineIfcItem::TextSpan {
                source,
                text,
                style,
            } => {
                let start = self.backing_text.len();
                self.backing_text.push_str(text);
                let end = self.backing_text.len();
                if start == end {
                    return;
                }
                let resolved_style = style.clone().unwrap_or_else(|| inherited_style.clone());
                self.source_ranges.push(InlineIfcSourceRange {
                    source: *source,
                    kind: InlineIfcSourceKind::Text,
                    range: start..end,
                    depth,
                    style: Some(resolved_style.clone()),
                });
                self.style_ranges.push(InlineIfcStyleRange {
                    source: *source,
                    range: start..end,
                    style: resolved_style,
                });
            }
            InlineIfcItem::Span {
                source,
                style,
                children,
                edge_insets,
            } => {
                let resolved_style = style.clone().unwrap_or_else(|| inherited_style.clone());
                if edge_insets[0] > 0.0 {
                    self.push_spacer(
                        *source,
                        edge_insets[0],
                        InlineIfcInlineBoxRole::SpanStartEdge,
                    );
                }
                let start = self.backing_text.len();
                let first_descendant_box = self.inline_boxes.len();
                self.push_items(children, &resolved_style, depth + 1);
                let end = self.backing_text.len();
                let descendant_box_ids = self.inline_boxes[first_descendant_box..]
                    .iter()
                    .map(|inline_box| inline_box.id)
                    .collect::<Vec<_>>();
                if start < end || !descendant_box_ids.is_empty() {
                    self.source_ranges.push(InlineIfcSourceRange {
                        source: *source,
                        kind: InlineIfcSourceKind::Span,
                        range: start..end,
                        depth,
                        style: Some(resolved_style),
                    });
                }
                if !descendant_box_ids.is_empty() {
                    self.span_inline_box_ids.insert(*source, descendant_box_ids);
                }
                if edge_insets[1] > 0.0 {
                    self.push_spacer(*source, edge_insets[1], InlineIfcInlineBoxRole::SpanEndEdge);
                }
            }
            InlineIfcItem::AtomicInlineBox {
                source,
                measurement,
            } => {
                self.push_inline_box(*source, measurement.clone(), InlineIfcInlineBoxRole::Atomic);
            }
            InlineIfcItem::GapSpacer { source, width } => {
                self.push_spacer(*source, *width, InlineIfcInlineBoxRole::GapSpacer);
            }
        }
    }

    /// Reserve a span's horizontal border+padding, or a gap, as a zero-height
    /// inline box: it participates in line advance and wrapping but leaves the
    /// line height untouched (matching CSS inline-box semantics).
    fn push_spacer(&mut self, source: InlineIfcSourceId, width: f32, role: InlineIfcInlineBoxRole) {
        let measurement = InlineIfcMeasuredAtomicBox::new(
            InlineIfcSize::new(width.max(0.0), 0.0),
            InlineIfcAtomicMeasureConstraints::new(None),
        );
        self.push_inline_box(source, measurement, role);
    }

    fn push_inline_box(
        &mut self,
        source: InlineIfcSourceId,
        measurement: InlineIfcMeasuredAtomicBox,
        role: InlineIfcInlineBoxRole,
    ) {
        let id = self.next_inline_box_id;
        self.next_inline_box_id += 1;
        self.inline_boxes.push(InlineIfcBoxMapping {
            id,
            source,
            insertion_byte: self.backing_text.len(),
            measurement,
            role,
        });
        self.backing_text.push(INLINE_BOX_CHAR);
    }
}

fn build_parley_layout(
    backing_text: &str,
    default_style: &InlineIfcStyle,
    style_ranges: &[InlineIfcStyleRange],
    inline_boxes: &[InlineIfcBoxMapping],
    layout_options: InlineIfcLayoutOptions,
) -> ParleyLayout<()> {
    with_shared_parley_context(|ctx| {
        let mut builder = ctx
            .layout
            .ranged_builder(&mut ctx.font, backing_text, 1.0, true);
        // Parley makes every line at least as high as one of the default style,
        // as CSS does. Here a line is as high as what is on it: a row of boxes
        // has no text to leave room for. Each text has a style of its own.
        builder.push_default(StyleProperty::FontSize(0.0));
        builder.push_default(StyleProperty::LineHeight(LineHeight::Absolute(0.0)));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(
            default_style.font_weight as f32,
        )));
        builder.push_default(StyleProperty::TextWrapMode(if layout_options.allow_wrap {
            TextWrapMode::Wrap
        } else {
            TextWrapMode::NoWrap
        }));
        if layout_options.allow_wrap {
            builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
        }
        builder.push_default(StyleProperty::FontFamily(parley_font_family(
            &default_style.font_families,
        )));

        for style_range in style_ranges {
            let range = style_range.range.clone();
            if range.is_empty() {
                continue;
            }
            builder.push(
                StyleProperty::FontSize(style_range.style.font_size.max(1.0)),
                range.clone(),
            );
            builder.push(
                StyleProperty::LineHeight(LineHeight::FontSizeRelative(
                    style_range.style.line_height.max(0.1),
                )),
                range.clone(),
            );
            if style_range.style.font_weight != default_style.font_weight {
                builder.push(
                    StyleProperty::FontWeight(FontWeight::new(
                        style_range.style.font_weight as f32,
                    )),
                    range.clone(),
                );
            }
            let variant = style_range.style.font_variant;
            if variant.is_italic() {
                builder.push(StyleProperty::FontStyle(FontStyle::Italic), range.clone());
            }
            if variant.letter_spacing_value() != 0.0 {
                builder.push(
                    StyleProperty::LetterSpacing(variant.letter_spacing_value()),
                    range.clone(),
                );
            }
            // Parsing the names and looking them up is most of the work.
            if style_range.style.font_families != default_style.font_families {
                builder.push(
                    StyleProperty::FontFamily(parley_font_family(&style_range.style.font_families)),
                    range,
                );
            }
        }

        for inline_box in inline_boxes {
            builder.push_inline_box(InlineBox {
                id: inline_box.id,
                index: inline_box.insertion_byte,
                width: inline_box.measurement.measured_size.width,
                height: inline_box.measurement.measured_size.height,
                baseline: match inline_box.measurement.align {
                    InlineIfcAtomicAlign::Baseline(baseline) => baseline,
                    InlineIfcAtomicAlign::Line => None,
                },
                vertical_align: match inline_box.measurement.align {
                    InlineIfcAtomicAlign::Baseline(_) => parley::VerticalAlign::BASELINE,
                    InlineIfcAtomicAlign::Line => parley::VerticalAlign::TOP,
                },
            });
        }

        let mut layout = builder.build(backing_text);
        lay_out_lines(&mut layout, layout_options, inline_boxes);
        layout
    })
}

/// Breaks the lines of a shaped layout and aligns them.
fn lay_out_lines(
    layout: &mut ParleyLayout<()>,
    options: InlineIfcLayoutOptions,
    inline_boxes: &[InlineIfcBoxMapping],
) {
    // A box as wide as its text was measured must not wrap it.
    let max_width = options.max_width.map(|width| width + LAYOUT_FIT_TOLERANCE);
    // Parley aligns each line as it breaks it.
    layout.set_alignment(
        to_parley_alignment(options.align),
        AlignmentOptions::default(),
    );
    break_lines_keeping_span_edges(layout, max_width, inline_boxes);
}

/// Breaks lines like `break_all_lines`, but never between a span's edge
/// spacer and the content it borders. CSS has no soft wrap opportunity
/// there, while parley may break after any inline box and before one that
/// does not fit. A line that split an edge from its content is broken
/// again with its own width limit: one that moves the edge and its content
/// to the next line, or, when they already start the line, one that keeps
/// them on it and lets them overflow, or as much of a word that no line is
/// wide enough for as fits. Alignment still uses the full width.
fn break_lines_keeping_span_edges(
    layout: &mut ParleyLayout<()>,
    max_width: Option<f32>,
    inline_boxes: &[InlineIfcBoxMapping],
) {
    let edges = inline_boxes
        .iter()
        .filter_map(|inline_box| match inline_box.role {
            InlineIfcInlineBoxRole::SpanStartEdge => Some((inline_box.id, true)),
            InlineIfcInlineBoxRole::SpanEndEdge => Some((inline_box.id, false)),
            _ => None,
        })
        .collect::<HashMap<_, _>>();
    let Some(max_width) = max_width.filter(|_| !edges.is_empty()) else {
        layout.break_all_lines(max_width);
        return;
    };

    let mut line_limits: Vec<(usize, LineLimit)> = Vec::new();
    let mut attempts_per_line: HashMap<usize, usize> = HashMap::new();
    let mut from_line = 0;
    break_lines_with_limits(layout, max_width, &line_limits);
    while let Some((line, limit)) = first_split_span_edge(layout, &edges, max_width, from_line) {
        let attempts = attempts_per_line.entry(line).or_default();
        *attempts += 1;
        let tried = line_limits
            .iter()
            .any(|&(index, value)| index == line && value.is_same(limit));
        if tried || *attempts > 4 {
            from_line = line + 1;
            continue;
        }
        line_limits.retain(|&(index, _)| index < line);
        line_limits.push((line, limit));
        break_lines_with_limits(layout, max_width, &line_limits);
    }
}

#[derive(Clone, Copy)]
enum LineLimit {
    Width(f32),
    /// Characters, with each inline box as one.
    Length(u32),
}

impl LineLimit {
    fn is_same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Width(a), Self::Width(b)) => (a - b).abs() < 0.01,
            (Self::Length(a), Self::Length(b)) => a == b,
            _ => false,
        }
    }
}

fn break_lines_with_limits(
    layout: &mut ParleyLayout<()>,
    max_width: f32,
    line_limits: &[(usize, LineLimit)],
) {
    let mut breaker = layout.break_lines();
    let mut line = 0;
    loop {
        let limit = line_limits.iter().find(|&&(index, _)| index == line);
        let limit = match limit {
            Some(&(_, LineLimit::Length(length))) => {
                if breaker.break_next_with_length(length).is_none() {
                    break;
                }
                breaker.set_prior_line_width(max_width);
                line += 1;
                continue;
            }
            Some(&(_, LineLimit::Width(width))) => width,
            None => max_width,
        };
        let state = breaker.state_mut();
        // Parley requires each line's limit to stay within the layout's.
        state.set_layout_max_advance(limit.max(max_width));
        state.set_line_max_advance(limit);
        if breaker.break_next().is_none() {
            break;
        }
        if limit != max_width {
            breaker.set_prior_line_width(max_width);
        }
        line += 1;
    }
    breaker.state_mut().set_layout_max_advance(max_width);
    breaker.finish();
}

#[derive(Clone, Copy)]
enum LineUnit {
    Edge {
        start: bool,
        x: f32,
        width: f32,
    },
    InlineBox {
        x: f32,
        width: f32,
    },
    /// `first_word_end` ends the run's first word when a space follows it;
    /// `last_word_x` starts its last word when a space precedes it.
    Text {
        x: f32,
        width: f32,
        first_word_end: Option<f32>,
        last_word_x: Option<f32>,
        ends_with_space: bool,
    },
}

impl LineUnit {
    fn x(self) -> f32 {
        match self {
            Self::Edge { x, .. } | Self::InlineBox { x, .. } | Self::Text { x, .. } => x,
        }
    }

    fn end(self) -> f32 {
        match self {
            Self::Edge { x, width, .. }
            | Self::InlineBox { x, width }
            | Self::Text { x, width, .. } => x + width,
        }
    }
}

/// What is on `line`, from where it starts on, wherever it is aligned to.
fn line_units(line: &parley::Line<'_, ()>, edges: &HashMap<u64, bool>) -> Vec<LineUnit> {
    let mut units = Vec::new();
    let mut last_run = None;
    let line_x = line.metrics().offset;
    for item in line.items() {
        match item {
            PositionedLayoutItem::InlineBox(inline_box) => {
                last_run = None;
                units.push(match edges.get(&inline_box.id) {
                    Some(&start) => LineUnit::Edge {
                        start,
                        x: inline_box.x - line_x,
                        width: inline_box.width,
                    },
                    None => LineUnit::InlineBox {
                        x: inline_box.x - line_x,
                        width: inline_box.width,
                    },
                });
            }
            PositionedLayoutItem::GlyphRun(glyph_run) => {
                let run = glyph_run.run();
                // A run split by style yields several glyph runs.
                if last_run == Some(run.index())
                    && let Some(LineUnit::Text { width, .. }) = units.last_mut()
                {
                    *width += glyph_run.advance();
                    continue;
                }
                last_run = Some(run.index());
                let x = glyph_run.offset() - line_x;
                let mut cursor = x;
                let mut first_word_end = None;
                let mut last_word_x = None;
                let mut after_space = false;
                if !run.is_rtl() {
                    for cluster in run.clusters() {
                        let space = cluster.is_space_or_nbsp();
                        if space && first_word_end.is_none() && cursor > x {
                            first_word_end = Some(cursor);
                        }
                        if after_space && !space {
                            last_word_x = Some(cursor);
                        }
                        after_space = space;
                        cursor += cluster.advance();
                    }
                }
                units.push(LineUnit::Text {
                    x,
                    width: glyph_run.advance(),
                    first_word_end,
                    last_word_x,
                    ends_with_space: after_space,
                });
            }
        }
    }
    units
}

/// The first wrapped line, from `from_line` on, that ends with a span's
/// start edge or is followed by a line starting with an end edge, with the
/// limit that keeps the edge with its content.
fn first_split_span_edge(
    layout: &ParleyLayout<()>,
    edges: &HashMap<u64, bool>,
    max_width: f32,
    from_line: usize,
) -> Option<(usize, LineLimit)> {
    // Whether a line's first and last items are start (true) or end edges.
    let boundary_edges = |line: &parley::Line<'_, ()>| {
        let mut items = line.items().map(|item| match item {
            PositionedLayoutItem::InlineBox(inline_box) => edges.get(&inline_box.id).copied(),
            PositionedLayoutItem::GlyphRun(_) => None,
        });
        let first = items.next().flatten();
        (first, items.last().unwrap_or(first))
    };
    let line_count = layout.len();
    for index in from_line..line_count.saturating_sub(1) {
        let line = layout.get(index)?;
        let next_line = layout.get(index + 1)?;
        if !matches!(
            line.break_reason(),
            parley::BreakReason::Regular | parley::BreakReason::Emergency
        ) || (boundary_edges(&line).1 != Some(true)
            && boundary_edges(&next_line).0 != Some(false))
        {
            continue;
        }
        let units = line_units(&line, edges);
        let Some(&last) = units.last() else {
            continue;
        };
        let next_units = line_units(&next_line, edges);

        // A start edge left at the end of the line moves to the next line
        // with whatever it cannot be separated from, or, starting the line,
        // keeps the first piece of its content on it.
        if matches!(last, LineUnit::Edge { start: true, .. }) {
            let chain_start = units
                .iter()
                .rposition(|unit| !matches!(unit, LineUnit::Edge { start: true, .. }))
                .map_or(0, |index| index + 1);
            let limit = match last_wrap_opportunity(&units[..=chain_start]) {
                Some(x) => LineLimit::Width(x),
                None if next_line.break_reason() == parley::BreakReason::Emergency
                    && matches!(
                        next_units[..],
                        [LineUnit::Text {
                            last_word_x: None,
                            ..
                        }]
                    ) =>
                {
                    let room = max_width - last.end();
                    LineLimit::Length(units.len() as u32 + characters_that_fit(&next_line, room))
                }
                None => {
                    let content = match next_units.first() {
                        Some(&LineUnit::Text {
                            x,
                            width,
                            first_word_end,
                            ..
                        }) => first_word_end.map_or(width, |end| end - x),
                        Some(&LineUnit::InlineBox { width, .. }) => width,
                        _ => 0.0,
                    };
                    LineLimit::Width((last.end() + content).max(max_width) + 0.01)
                }
            };
            return Some((index, limit));
        }

        // An end edge pushed to the start of the next line takes the content
        // it borders along, or that content keeps the edge on its line.
        let end_edges = next_units
            .iter()
            .take_while(|unit| matches!(unit, LineUnit::Edge { start: false, .. }))
            .map(|unit| unit.end() - unit.x())
            .sum::<f32>();
        if end_edges <= 0.0 {
            continue;
        }
        let limit = match last_wrap_opportunity(&units) {
            Some(x) => LineLimit::Width(x),
            None => LineLimit::Width(last.end() + end_edges + 0.01),
        };
        return Some((index, limit));
    }
    None
}

/// How many characters at the start of `line` are no wider than `room`, at
/// least one.
fn characters_that_fit(line: &parley::Line<'_, ()>, room: f32) -> u32 {
    let mut end = 0.0;
    let characters = line.runs().flat_map(|run| run.clusters());
    let fitting = characters.take_while(|character| {
        end += character.advance();
        end <= room
    });
    (fitting.count() as u32).max(1)
}

/// The x of the last soft wrap opportunity inside `units`, excluding the
/// line start. Spans' edges join the content they border; an atomic box
/// can wrap on either side.
fn last_wrap_opportunity(units: &[LineUnit]) -> Option<f32> {
    const EPSILON: f32 = 0.5;
    for index in (0..units.len()).rev() {
        let unit = units[index];
        if let LineUnit::Text {
            last_word_x: Some(x),
            ..
        } = unit
        {
            return (x > EPSILON).then_some(x);
        }
        let Some(&previous) = index.checked_sub(1).and_then(|i| units.get(i)) else {
            return None;
        };
        let opportunity = match (previous, unit) {
            (LineUnit::Edge { start: true, .. }, _) | (_, LineUnit::Edge { start: false, .. }) => {
                false
            }
            (LineUnit::InlineBox { .. }, _) | (_, LineUnit::InlineBox { .. }) => true,
            (
                LineUnit::Text {
                    ends_with_space, ..
                },
                _,
            ) => ends_with_space,
            _ => false,
        };
        if opportunity && unit.x() > EPSILON {
            return Some(unit.x());
        }
    }
    None
}

fn to_parley_alignment(align: InlineIfcAlignment) -> ParleyAlignment {
    match align {
        InlineIfcAlignment::Left => ParleyAlignment::Left,
        InlineIfcAlignment::Center => ParleyAlignment::Center,
        InlineIfcAlignment::Right => ParleyAlignment::Right,
    }
}

pub(crate) fn parley_font_family(font_families: &[String]) -> FontFamily<'_> {
    let mut names = font_families
        .iter()
        .map(|family| {
            FontFamilyName::parse(family.as_str())
                .unwrap_or_else(|| FontFamilyName::named(family.as_str()))
        })
        .collect::<Vec<_>>();
    let sans_serif = FontFamilyName::Generic(parley::fontique::GenericFamily::SansSerif);
    if names.is_empty() {
        names.push(sans_serif.clone());
    }
    // The fonts of the script are all that parley falls back to, and Helvetica
    // has none of the symbols macOS writes shortcuts with, such as ⌘.
    #[cfg(all(feature = "system-fonts", target_vendor = "apple"))]
    names.push(FontFamilyName::Generic(
        parley::fontique::GenericFamily::SystemUi,
    ));
    // With no system collection, an unavailable named font otherwise yields
    // an empty run even when the host registered a default sans-serif face.
    #[cfg(not(feature = "system-fonts"))]
    if !names.contains(&sans_serif) {
        names.push(sans_serif);
    }
    FontFamily::List(Cow::Owned(names))
}

mod cache_key_matches;

#[cfg(test)]
mod tests;
