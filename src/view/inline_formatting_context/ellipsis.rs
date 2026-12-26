//! Ending lines that are too wide for their box in an ellipsis.
//!
//! A line that does not wrap is laid out in full, whatever room it has. Only
//! the glyphs that are visited differ: from the first one that does not leave
//! room for the ellipsis on, the ellipsis takes their place.

use super::*;

/// Where a line is cut off.
pub(super) struct LineCut {
    /// How many glyphs of the line come before the ellipsis.
    shown: usize,
    mark: Rc<Ellipsis>,
}

/// An ellipsis shaped in the style of the text it cuts off.
struct Ellipsis {
    glyphs: Vec<EllipsisGlyph>,
    width: f32,
}

struct EllipsisGlyph {
    glyph_id: u32,
    /// From the start of the ellipsis and from its baseline.
    x: f32,
    y: f32,
    advance: f32,
    font_size: f32,
    font: FontData,
    normalized_coords: Vec<i16>,
    normalized_coords_hash: u64,
    skew: i8,
    metrics: parley::FontMetrics,
}

/// A glyph of a line that is too wide.
struct WideLineGlyph {
    left: f32,
    right: f32,
    cluster_start: usize,
}

impl Ellipsis {
    /// Texts in a list are mostly cut off in the same style.
    fn in_style(style: &InlineIfcStyle) -> Rc<Self> {
        thread_local! {
            static LAST: std::cell::RefCell<Option<(InlineIfcStyleKey, Rc<Ellipsis>)>> =
                const { std::cell::RefCell::new(None) };
        }
        let key = InlineIfcStyleKey::from_style(style);
        let last = LAST.with_borrow(|last| {
            let (last_key, mark) = last.as_ref()?;
            (*last_key == key).then(|| mark.clone())
        });
        last.unwrap_or_else(|| {
            let mark = Rc::new(Self::shape(style));
            LAST.set(Some((key, mark.clone())));
            mark
        })
    }

    fn shape(style: &InlineIfcStyle) -> Self {
        let text = InlineIfcItem::TextSpan {
            source: InlineIfcSourceId(0),
            text: "\u{2026}".to_string(),
            style: Some(style.clone()),
        };
        let context = InlineFormattingContext::build_with_options(
            InlineIfcInput::new(vec![text]),
            InlineIfcLayoutOptions::new(None, false),
        );
        let mut mark = Self {
            glyphs: Vec::new(),
            width: 0.0,
        };
        context.visit_laid_out_glyphs(|glyph| {
            mark.width = mark.width.max(glyph.x + glyph.advance);
            mark.glyphs.push(EllipsisGlyph {
                glyph_id: glyph.glyph_id,
                x: glyph.x,
                y: glyph.y - glyph.baseline,
                advance: glyph.advance,
                font_size: glyph.font_size,
                font: glyph.font.clone(),
                normalized_coords: glyph.normalized_coords.to_vec(),
                normalized_coords_hash: glyph.normalized_coords_hash,
                skew: glyph.skew,
                metrics: *glyph.metrics,
            });
        });
        mark
    }

    /// Visits the ellipsis in the place of `cut`, the first glyph that is not
    /// shown.
    fn visit(&self, cut: &VisitedGlyph<'_>, visit: &mut impl FnMut(VisitedGlyph<'_>)) {
        for glyph in &self.glyphs {
            visit(VisitedGlyph {
                line_index: cut.line_index,
                source: cut.source,
                same_source_bytes: cut.same_source_bytes,
                cluster_range: cut.cluster_range.clone(),
                glyph_id: glyph.glyph_id,
                x: cut.x + glyph.x,
                y: cut.baseline + glyph.y,
                advance: glyph.advance,
                top: cut.baseline - glyph.metrics.ascent,
                bottom: cut.baseline + glyph.metrics.descent,
                font_size: glyph.font_size,
                font: &glyph.font,
                normalized_coords: &glyph.normalized_coords,
                normalized_coords_hash: glyph.normalized_coords_hash,
                skew: glyph.skew,
                metrics: &glyph.metrics,
                baseline: cut.baseline,
                style: cut.style,
            });
        }
    }
}

impl InlineFormattingContext {
    /// The width at which lines end in an ellipsis, if they do.
    pub(crate) fn ellipsis_at(&self) -> Option<f32> {
        self.cache_key.layout.ellipsis_at_bits.map(f32::from_bits)
    }

    /// Visits every glyph that is shown, in line order, without keeping any
    /// of them.
    pub(super) fn visit_glyphs(&self, mut visit: impl FnMut(VisitedGlyph<'_>)) {
        let cuts = self.line_cuts();
        if cuts.is_empty() {
            return self.visit_laid_out_glyphs(visit);
        }
        let mut next = (usize::MAX, 0);
        self.visit_laid_out_glyphs(|glyph| {
            if next.0 != glyph.line_index {
                next = (glyph.line_index, 0);
            }
            let index = next.1;
            next.1 += 1;
            match &cuts[glyph.line_index] {
                Some(cut) if index == cut.shown => cut.mark.visit(&glyph, &mut visit),
                Some(cut) if index > cut.shown => {}
                _ => visit(glyph),
            }
        });
    }

    /// Whether a line ends in an ellipsis.
    pub(super) fn is_cut_off(&self) -> bool {
        !self.line_cuts().is_empty()
    }

    fn line_cuts(&self) -> &[Option<LineCut>] {
        let Some(width) = self.ellipsis_at() else {
            return &[];
        };
        self.line_cuts_cache.get_or_init(|| self.cut_lines(width))
    }

    fn cut_lines(&self, width: f32) -> Vec<Option<LineCut>> {
        let room = width + LAYOUT_FIT_TOLERANCE;
        // Spaces at the end of a line show nothing that could be cut off.
        let is_too_wide = |line: parley::Line<'_, ()>| {
            let shown = self
                .trailing_whitespace_start(line.text_range())
                .unwrap_or(line.text_range().end);
            (line.metrics().advance > room).then_some(shown)
        };
        let wide_lines = self.layout.lines().map(is_too_wide).collect::<Vec<_>>();
        if wide_lines.iter().all(Option::is_none) {
            return Vec::new();
        }

        let mut glyphs = Vec::new();
        glyphs.resize_with(wide_lines.len(), Vec::new);
        self.visit_laid_out_glyphs(|glyph| {
            let is_shown = |shown_end| glyph.cluster_range.start < shown_end;
            if wide_lines[glyph.line_index].is_some_and(is_shown) {
                glyphs[glyph.line_index].push(WideLineGlyph {
                    left: glyph.x,
                    right: glyph.x + glyph.advance,
                    cluster_start: glyph.cluster_range.start,
                });
            }
        });
        glyphs
            .iter()
            .map(|line| self.cut_line(line, room))
            .collect()
    }

    /// `None` when only a box at the end of the line does not fit.
    fn cut_line(&self, glyphs: &[WideLineGlyph], room: f32) -> Option<LineCut> {
        let too_far = glyphs.iter().position(|glyph| glyph.right > room)?;
        let mark = Ellipsis::in_style(self.style_at_byte(glyphs[too_far].cluster_start)?);
        // Glyphs of one letter stay together.
        let starts_letter = |index: usize| {
            index == 0 || glyphs[index - 1].cluster_start != glyphs[index].cluster_start
        };
        let shown = (0..=too_far)
            .rev()
            .find(|&index| starts_letter(index) && glyphs[index].left + mark.width <= room)
            .unwrap_or(0);
        Some(LineCut { shown, mark })
    }
}
