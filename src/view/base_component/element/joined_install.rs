//! One install of a span or a text whose lines were laid out in several
//! contexts, such as the paragraphs of a text area.

use super::*;
use crate::view::inline_formatting_context::InlineIfcTextPassBatchInput;

/// What one of the contexts installs, and what comes before it.
pub(crate) struct InstallPart<'a> {
    pub(crate) op: &'a InlineIfcNodeInstallOp,
    /// Where its content starts, from that of the first part.
    pub(crate) y: f32,
    /// The chars and the bytes of the text ahead of it.
    pub(crate) chars: usize,
    pub(crate) bytes: usize,
}

impl InlineIfcNodeInstallOp {
    /// Joins what each context has for one node. The parts come from top to
    /// bottom and are all of the same kind.
    pub(crate) fn joined(parts: &[InstallPart<'_>]) -> Option<Self> {
        match parts.first()?.op {
            Self::Span { .. } => joined_span(parts),
            Self::Text { .. } => joined_text(parts),
            Self::Atomic { .. } => None,
        }
    }
}

fn joined_span(parts: &[InstallPart<'_>]) -> Option<InlineIfcNodeInstallOp> {
    let mut joined: Option<InlineIfcDistributedElementPackages> = None;
    let mut paint = Vec::new();
    for part in parts {
        let InlineIfcNodeInstallOp::Span {
            package,
            paint_fragments,
            ..
        } = part.op
        else {
            return None;
        };
        paint.extend(paint_fragments.iter().map(|&rect| InlineIfcPaintRect {
            y: part.y + rect.y,
            ..rect
        }));
        let Some(package) = package else {
            continue;
        };
        let joined = joined.get_or_insert_with(|| {
            let mut first = package.clone();
            if let Some(boxes) = &mut first.decoration_draw_rect {
                boxes.fragments.clear();
            }
            first
        });
        let source = joined.source;
        let (Some(into), Some(boxes)) = (
            &mut joined.decoration_draw_rect,
            &package.decoration_draw_rect,
        ) else {
            continue;
        };
        for fragment in &boxes.fragments {
            let mut fragment = fragment.clone();
            fragment.source = source;
            fragment.line_index = into.fragments.len();
            fragment.range = part.bytes + fragment.range.start..part.bytes + fragment.range.end;
            fragment.rect.y += part.y;
            fragment.metadata.position[1] += part.y;
            into.fragments.push(fragment);
        }
    }
    Some(InlineIfcNodeInstallOp::Span {
        node_key: parts[0].op.node_key(),
        package: joined,
        paint_fragments: paint,
    })
}

fn joined_text(parts: &[InstallPart<'_>]) -> Option<InlineIfcNodeInstallOp> {
    let mut all_lines = Vec::new();
    let mut all_carets = Vec::with_capacity(parts.len());
    let mut bounds = Vec::with_capacity(parts.len());
    for part in parts {
        let InlineIfcNodeInstallOp::Text {
            lines,
            carets,
            paint_bounds,
            ..
        } = part.op
        else {
            return None;
        };
        all_lines.extend(lines.iter().map(|line| {
            let mut line = line.clone().shifted(0.0, part.y);
            line.char_range = part.chars + line.char_range.start..part.chars + line.char_range.end;
            line
        }));
        all_carets.push(&**carets);
        if paint_bounds.width > 0.0 && paint_bounds.height > 0.0 {
            bounds.push(crate::ui::Rect {
                x: paint_bounds.x,
                y: part.y + paint_bounds.y,
                width: paint_bounds.width,
                height: paint_bounds.height,
            });
        }
    }
    let bounds = bounding_rect(&bounds);

    let mut joined = InlineIfcTextPassPaintInput::default();
    let mut source = None;
    for part in parts {
        let InlineIfcNodeInstallOp::Text {
            paint_input,
            paint_bounds,
            ..
        } = part.op
        else {
            return None;
        };
        // Each payload is relative to its own bounds.
        let dx = paint_bounds.x - bounds.x;
        let dy = part.y + paint_bounds.y - bounds.y;
        let batches: Vec<u32> = paint_input
            .batches
            .iter()
            .map(|batch| {
                let batch = InlineIfcTextPassBatchInput {
                    source: *source.get_or_insert(batch.source),
                    ..batch.clone()
                };
                let same = joined.batches.iter().position(|other| *other == batch);
                same.unwrap_or_else(|| {
                    joined.batches.push(batch);
                    joined.batches.len() - 1
                }) as u32
            })
            .collect();
        let first_line = joined.lines.len();
        let next_index = joined.lines.last().map_or(0, |line| line.line_index + 1);
        joined.lines.extend(paint_input.lines.iter().map(|line| {
            let mut line = line.clone();
            line.line_index += next_index;
            line.x += dx;
            line.y += dy;
            line.range = part.bytes + line.range.start..part.bytes + line.range.end;
            line
        }));
        joined.glyphs.extend(paint_input.glyphs.iter().map(|glyph| {
            let mut glyph = glyph.clone();
            glyph.x += dx;
            glyph.y += dy;
            glyph.cluster_start += part.bytes as u32;
            glyph.cluster_end += part.bytes as u32;
            glyph.line += first_line as u32;
            glyph.batch = batches[glyph.batch as usize];
            glyph
        }));
        joined.rules.extend(paint_input.rules.iter().map(|rule| {
            let mut rule = rule.clone();
            rule.source = source.unwrap_or(rule.source);
            rule.rect.x += dx;
            rule.rect.y += dy;
            rule
        }));
    }
    Some(InlineIfcNodeInstallOp::Text {
        node_key: parts[0].op.node_key(),
        lines: all_lines.into(),
        carets: Rc::new(InlineIfcSourceCarets::joined(&all_carets)),
        paint_input: Arc::new(joined),
        paint_bounds: InlineIfcPaintRect {
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
        },
    })
}
