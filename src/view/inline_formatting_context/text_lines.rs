//! The lines drawn under and through text.

use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RuleKind {
    Underline,
    Strikethrough,
}

/// A line under or through the glyphs of one source on one line of text, in
/// the coordinates of the glyphs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineIfcTextRule {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) rect: InlineIfcPaintRect,
    brush: [u8; 4],
    kind: RuleKind,
    line_index: usize,
    font_size: f32,
    /// From the baseline up to the top of the rule.
    offset: f32,
}

impl InlineIfcTextRule {
    pub(crate) fn color(&self) -> [f32; 4] {
        brush_to_text_color(self.brush)
    }

    fn new(kind: RuleKind, glyph: &VisitedGlyph<'_>, [offset, height]: [f32; 2]) -> Self {
        Self {
            source: glyph.source,
            rect: InlineIfcPaintRect {
                x: glyph.x,
                y: glyph.baseline - offset,
                width: glyph.advance.max(0.0),
                height,
            },
            brush: glyph.style.brush,
            kind,
            line_index: glyph.line_index,
            font_size: glyph.style.font_size,
            offset,
        }
    }

    fn is_of(&self, kind: RuleKind, glyph: &VisitedGlyph<'_>) -> bool {
        self.kind == kind
            && self.source == glyph.source
            && self.font_size == glyph.style.font_size
            && self.brush == glyph.style.brush
    }

    /// Whether `glyph` goes on where this ends. Kerning leaves small gaps
    /// between the letters it moves together and the next one.
    fn reaches(&self, glyph: &VisitedGlyph<'_>) -> bool {
        let gap = glyph.x - self.rect.right();
        self.line_index == glyph.line_index && gap <= self.font_size * 0.5
    }
}

impl InlineIfcTextPassPaintInput {
    /// Draws the lines the style of `glyph` asks for along it.
    pub(super) fn push_rules(&mut self, glyph: &VisitedGlyph<'_>) {
        let variant = glyph.style.font_variant;
        let metrics = glyph.metrics;
        if variant.has_underline() {
            let rule = [metrics.underline_offset, metrics.underline_size];
            self.push_rule(RuleKind::Underline, glyph, rule);
        }
        if variant.has_strikethrough() {
            let rule = [metrics.strikethrough_offset, metrics.strikethrough_size];
            self.push_rule(RuleKind::Strikethrough, glyph, rule);
        }
    }

    fn push_rule(&mut self, kind: RuleKind, glyph: &VisitedGlyph<'_>, metrics: [f32; 2]) {
        // Of the two kinds, the last rules are those of the glyph before.
        let mut last = self.rules.iter_mut().rev().take(2);
        if let Some(rule) = last.find(|rule| rule.is_of(kind, glyph) && rule.reaches(glyph)) {
            let right = rule.rect.right().max(glyph.x + glyph.advance);
            rule.rect.width = right - rule.rect.x;
            return;
        }
        // Letters that come from other fonts keep to the line of the first.
        let first = self.rules.iter().find(|rule| rule.is_of(kind, glyph));
        let metrics = first.map_or(metrics, |rule| [rule.offset, rule.rect.height]);
        self.rules
            .push(InlineIfcTextRule::new(kind, glyph, metrics));
    }
}
