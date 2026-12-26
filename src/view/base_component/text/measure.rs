//! Text measure pipeline: shape / relayout / cache helpers and the
//! `measure_text_size` convenience used by tests.

use std::sync::Arc;

use super::Text;
use super::cache::{
    MEASURE_TEXT_CACHE, MeasuredTextIfc, NATURAL_WIDTH_CACHE, TextLayoutCacheKey,
    make_measure_cache_lookup, quantize_milli,
};
use super::profile::{record_text_measure_profile, text_measure_profile_enabled};
use crate::style::FontVariant;
use crate::time::Instant;
use crate::view::base_component::DirtyFlags;
use crate::view::inline_formatting_context::{
    InlineFormattingContext, InlineIfcAlignment, InlineIfcInput, InlineIfcItem,
    InlineIfcLayoutOptions, InlineIfcSourceId, InlineIfcStyle,
};

/// Source id for the single text span a standalone Text node shapes into
/// its own inline formatting context.
pub(super) const TEXT_SELF_SOURCE: InlineIfcSourceId = InlineIfcSourceId(1);

fn text_layout_options(
    max_width: Option<f32>,
    allow_wrap: bool,
    align: InlineIfcAlignment,
    font_variant: FontVariant,
) -> InlineIfcLayoutOptions {
    InlineIfcLayoutOptions::new(max_width, allow_wrap)
        .with_align(align)
        .with_ellipsis_at(max_width.filter(|_| font_variant.has_ellipsis()))
}

/// Shape one text run into a standalone inline formatting context.
///
/// The brush is constant: glyph color is overridden at bridge time so
/// color changes never reshape (and never miss the measure caches).
fn shape_text_context(
    content: &str,
    max_width: Option<f32>,
    allow_wrap: bool,
    font_size: f32,
    line_height: f32,
    font_weight: u16,
    font_variant: FontVariant,
    align: InlineIfcAlignment,
    font_families: &[String],
) -> InlineFormattingContext {
    // Preserve the legacy empty-content behavior: shape a single space so
    // an empty Text still measures one line high.
    let shaped_content = if content.is_empty() { " " } else { content };
    let input = InlineIfcInput::new(vec![InlineIfcItem::TextSpan {
        source: TEXT_SELF_SOURCE,
        text: shaped_content.to_string(),
        style: Some(InlineIfcStyle {
            font_size,
            line_height,
            font_weight,
            font_variant,
            brush: super::TextInlineIfcStyleMetadata::BRUSH,
            font_families: Arc::from(font_families),
            vertical_align: crate::style::VerticalAlign::Baseline,
        }),
    }]);
    let options = text_layout_options(max_width, allow_wrap, align, font_variant);
    InlineFormattingContext::build_with_options(input, options)
}

/// A text shaped without a width to wrap at.
pub(super) struct NaturalText {
    context: InlineFormattingContext,
    width: f32,
    height: f32,
}

impl NaturalText {
    /// The same text laid out for `options`, without shaping it again.
    fn laid_out_for(self, options: InlineIfcLayoutOptions) -> MeasuredTextIfc {
        let fits = options.max_width.is_none_or(|width| self.width <= width);
        if fits && options.align == InlineIfcAlignment::Left && self.context.has_one_line() {
            return MeasuredTextIfc {
                context: Arc::new(self.context.into_fitting_line_for(options)),
                width: self.width,
                height: self.height,
            };
        }
        MeasuredTextIfc::of(self.context.with_lines_for(options))
    }
}

impl MeasuredTextIfc {
    fn of(context: InlineFormattingContext) -> Self {
        let (width, height) = context.measure_content_size();
        Self {
            context: Arc::new(context),
            width,
            height,
        }
    }
}

impl Text {
    pub(super) fn relayout_from_base(
        &mut self,
        width: Option<f32>,
        allow_wrap: bool,
    ) -> MeasuredTextIfc {
        self.relayout_from_natural(width, allow_wrap, None)
    }

    /// `natural` is this text shaped with the same wrapping policy, if the
    /// caller has it.
    pub(super) fn relayout_from_natural(
        &mut self,
        width: Option<f32>,
        allow_wrap: bool,
        natural: Option<NaturalText>,
    ) -> MeasuredTextIfc {
        let started_at = text_measure_profile_enabled().then(Instant::now);
        let cache_key = TextLayoutCacheKey {
            width_milli: width.map(quantize_milli).unwrap_or(-1),
            allow_wrap,
        };
        if let Some(cached) = self.layout_cache.get_cloned(&cache_key) {
            if let Some(started_at) = started_at {
                let elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0;
                record_text_measure_profile(|profile| {
                    profile.relayout_from_base_calls += 1;
                    profile.relayout_from_base_cache_hits += 1;
                    profile.relayout_from_base_ms += elapsed_ms;
                });
            }
            return cached;
        }

        let measured = measure_text_layout(
            self.content.as_str(),
            width,
            allow_wrap,
            self.font_size,
            self.line_height,
            self.font_weight,
            self.font_variant,
            self.align,
            self.font_families.as_slice(),
            |options| match natural {
                Some(natural) => Some(natural.laid_out_for(options)),
                // Another width breaks the lines of the same shaping.
                None => {
                    let measured = self.layout_cache.peek_shaped(allow_wrap)?;
                    Some(MeasuredTextIfc::of(
                        measured.context.with_lines_for(options),
                    ))
                }
            },
        );
        self.layout_cache.insert(cache_key, measured.clone());
        if let Some(started_at) = started_at {
            let elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0;
            record_text_measure_profile(|profile| {
                profile.relayout_from_base_calls += 1;
                profile.relayout_from_base_ms += elapsed_ms;
            });
        }
        measured
    }

    /// The width of this text without soft wraps, though it allows them, and
    /// its shaping unless the width was remembered.
    pub(super) fn measure_natural_width(&mut self) -> (f32, Option<NaturalText>) {
        if let Some(width) = self.natural_width {
            return (width, None);
        }
        let lookup = make_measure_cache_lookup(
            self.content.as_str(),
            None,
            true,
            self.font_size,
            self.line_height,
            self.font_weight,
            self.font_variant,
            InlineIfcAlignment::Left,
            self.font_families.as_slice(),
        );
        let cached = NATURAL_WIDTH_CACHE.with(|cache| cache.borrow_mut().get_cloned(&lookup));
        let (width, natural) = match cached {
            Some(width) => (width, None),
            None => {
                let context = shape_text_context(
                    self.content.as_str(),
                    None,
                    true,
                    self.font_size,
                    self.line_height,
                    self.font_weight,
                    self.font_variant,
                    InlineIfcAlignment::Left,
                    self.font_families.as_slice(),
                );
                let (width, height) = context.measure_content_size();
                let bytes = std::mem::size_of::<f32>() + self.content.len();
                NATURAL_WIDTH_CACHE.with(|cache| {
                    let mut cache = cache.borrow_mut();
                    cache.insert(lookup.to_owned_key(), width, bytes);
                });
                let natural = NaturalText {
                    context,
                    width,
                    height,
                };
                (width, Some(natural))
            }
        };
        self.natural_width = Some(width);
        (width, natural)
    }

    /// Border-box content widths from the latest measurement. Reads only:
    /// a shaping this node does not hold comes from the shared measure
    /// cache, never from this node's own caches.
    pub(super) fn intrinsic_content_widths(&self) -> crate::view::layout::ContentWidths {
        use crate::view::layout::ContentWidths;
        if !self.auto_width {
            return ContentWidths::fixed(self.size.width.max(0.0));
        }
        let natural = self
            .natural_width
            .unwrap_or_else(|| self.shape_unconstrained(false).width);
        if self.text_wrap != crate::style::TextWrap::Wrap {
            return ContentWidths::fixed(natural);
        }
        // Content widths do not depend on the width lines were broken at,
        // so any shaping that allows wrapping answers.
        let min = match self
            .shaped_context
            .as_ref()
            .filter(|context| context.allows_wrap())
        {
            Some(context) => context.content_widths().min,
            None => match self.layout_cache.peek_shaped(true) {
                Some(measured) => measured.context.content_widths().min,
                None => self.shape_unconstrained(true).context.content_widths().min,
            },
        };
        ContentWidths {
            min: min.clamp(0.0, natural),
            max: natural,
        }
    }

    fn shape_unconstrained(&self, allow_wrap: bool) -> MeasuredTextIfc {
        measure_text_layout(
            self.content.as_str(),
            None,
            allow_wrap,
            self.font_size,
            self.line_height,
            self.font_weight,
            self.font_variant,
            self.align,
            self.font_families.as_slice(),
            |_| None,
        )
    }

    pub(super) fn clear_layout_caches(&mut self) {
        self.layout_cache.clear();
        self.natural_width = None;
        self.shaped_context = None;
    }

    pub(super) fn mark_measure_dirty(&mut self) {
        self.clear_layout_caches();
        self.dirty_flags = self.dirty_flags.union(DirtyFlags::ALL);
    }
}

/// `laid_out` may give the same text laid out for these options from a shaping
/// with the same wrapping policy, which saves shaping it again. It is asked
/// only if the text is not remembered.
#[allow(clippy::too_many_arguments)]
pub(in crate::view::base_component) fn measure_text_layout(
    content: &str,
    max_width: Option<f32>,
    allow_wrap: bool,
    font_size: f32,
    line_height: f32,
    font_weight: u16,
    font_variant: FontVariant,
    align: InlineIfcAlignment,
    font_families: &[String],
    laid_out: impl FnOnce(InlineIfcLayoutOptions) -> Option<MeasuredTextIfc>,
) -> MeasuredTextIfc {
    let started_at = text_measure_profile_enabled().then(Instant::now);
    // Alignment needs a width constraint to have any effect (parley aligns
    // within the break width). Normalize so align changes never invalidate
    // unconstrained (intrinsic) shapings.
    let align = if max_width.is_none() || !allow_wrap {
        InlineIfcAlignment::Left
    } else {
        align
    };
    let cache_lookup = make_measure_cache_lookup(
        content,
        max_width,
        allow_wrap,
        font_size,
        line_height,
        font_weight,
        font_variant,
        align,
        font_families,
    );
    if let Some(cached) =
        MEASURE_TEXT_CACHE.with(|cache| cache.borrow_mut().get_cloned(&cache_lookup))
    {
        if let Some(started_at) = started_at {
            let elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0;
            record_text_measure_profile(|profile| {
                profile.measure_text_layout_calls += 1;
                profile.measure_text_layout_cache_hits += 1;
                profile.measure_text_layout_ms += elapsed_ms;
            });
        }
        return cached;
    }

    let options = text_layout_options(max_width, allow_wrap, align, font_variant);
    let measured = laid_out(options).unwrap_or_else(|| {
        MeasuredTextIfc::of(shape_text_context(
            content,
            max_width,
            allow_wrap,
            font_size,
            line_height,
            font_weight,
            font_variant,
            align,
            font_families,
        ))
    });
    let cache_key = cache_lookup.to_owned_key();
    let estimated_bytes = cache_lookup.estimated_entry_bytes();
    MEASURE_TEXT_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .insert(cache_key, measured.clone(), estimated_bytes);
    });
    if let Some(started_at) = started_at {
        let elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0;
        record_text_measure_profile(|profile| {
            profile.measure_text_layout_calls += 1;
            profile.measure_text_layout_ms += elapsed_ms;
        });
    }
    measured
}

#[cfg(test)]
pub(crate) fn measure_text_size(
    content: &str,
    max_width: Option<f32>,
    allow_wrap: bool,
    font_size: f32,
    line_height: f32,
    font_weight: u16,
    font_variant: FontVariant,
    align: InlineIfcAlignment,
    font_families: &[String],
) -> (f32, f32) {
    let measured = measure_text_layout(
        content,
        max_width,
        allow_wrap,
        font_size,
        line_height,
        font_weight,
        font_variant,
        align,
        font_families,
        |_| None,
    );
    (measured.width, measured.height)
}
