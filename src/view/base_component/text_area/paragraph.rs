//! One paragraph of a [`TextArea`](super::TextArea), laid out on its own.
//!
//! A paragraph is what is between two line breaks. Everything here is relative
//! to where it starts: the bytes, the chars and the coordinates. So a layout
//! is still right when text before it changes, and
//! [`TextAreaUnifiedIfcRootPackage`](super::inline_ifc) only says where each
//! one is.
//!
//! What is laid out names its sources by their order in the paragraph. The
//! nodes that show them may be others the next time.

use std::cell::OnceCell;
use std::ops::Range;
use std::rc::Rc;

use smallvec::SmallVec;

use crate::style::VerticalAlign;
use crate::ui::Rect;
use crate::view::base_component::{
    InlineIfcNodeInstallOp, baseline_cross_offset, inline_ifc_install_plan,
};
use crate::view::inline_formatting_context::{
    InlineFormattingContext, InlineIfcAtomicBoxPlacementPackage, InlineIfcCaretAffinity,
    InlineIfcElementDecorationDrawRect, InlineIfcElementPackageDistributionInput, InlineIfcInput,
    InlineIfcItem, InlineIfcLayoutOptions, InlineIfcPaintRect, InlineIfcSourceId, InlineIfcStyle,
    InlineIfcTextPassLineInput, InlineIfcTextPassPaintInput,
};
use crate::view::inline_text_pass_adapter::inline_ifc_paint_input_to_text_pass_staging_input;
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::render_pass::text_pass::TextPassPreparedStagingInput;

use super::caret_map::CaretAffinity;
use super::inline_ifc::{
    TextAreaUnifiedIfcCaretGeometry, TextAreaUnifiedIfcCaretLine, TextAreaUnifiedIfcCaretStop,
    TextAreaUnifiedIfcSourceKind,
};

/// What every paragraph of a text area is laid out with.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ParagraphContext {
    pub(crate) style: InlineIfcStyle,
    pub(crate) options: InlineIfcLayoutOptions,
}

impl ParagraphContext {
    pub(crate) fn line_height(&self) -> f32 {
        let style = &self.style;
        (style.font_size.max(1.0) * style.line_height.max(0.8)).max(1.0)
    }

    fn baseline(&self) -> f32 {
        let font_size = self.style.font_size.max(1.0);
        let leading = (self.line_height().max(font_size) - font_size).max(0.0);
        (font_size * 0.8779297 + leading / 2.0).max(0.0)
    }
}

/// The nodes a projection is made of when its text breaks with the text around
/// it, and what they are in the paragraph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextAreaProjectionSpan {
    pub(super) frame: (NodeKey, InlineIfcSourceId),
    pub(super) text: (NodeKey, InlineIfcSourceId),
    /// Whether the start and the end of its box are here. One that goes on
    /// over a line break has them in other paragraphs.
    pub(super) starts: bool,
    pub(super) ends: bool,
}

/// A piece of what the text area shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ParagraphSegment {
    pub(crate) source: InlineIfcSourceId,
    pub(crate) kind: TextAreaUnifiedIfcSourceKind,
    pub(crate) chars: Range<usize>,
    pub(crate) bytes: Range<usize>,
    pub(crate) preedit_bytes: Option<Range<usize>>,
    pub(crate) preedit_caret_byte: Option<usize>,
    /// Of a [`TextAreaUnifiedIfcSourceKind::Projection`] only.
    pub(crate) span: Option<TextAreaProjectionSpan>,
}

/// A paragraph that is not laid out yet.
pub(super) struct ParagraphSource {
    pub(super) input: InlineIfcInput,
    pub(super) segments: Vec<ParagraphSegment>,
    pub(super) boxes: InlineIfcElementPackageDistributionInput,
}

type LineRects = SmallVec<[Rect; 1]>;

pub(crate) struct ParagraphLayout {
    context: Rc<ParagraphContext>,
    pub(crate) ifc: InlineFormattingContext,
    pub(crate) segments: Vec<ParagraphSegment>,
    boxes: InlineIfcElementPackageDistributionInput,
    /// What the nodes of each projection that is no box get, by its segment.
    projection_plans: Vec<(usize, Vec<InlineIfcNodeInstallOp>)>,
    pub(crate) lines: Vec<InlineIfcTextPassLineInput>,
    /// Where each segment is, one rect for each line it is on.
    segment_rects: Vec<LineRects>,
    /// How far the next paragraph is from this one.
    pub(crate) advance: f64,
    /// Of the content, without the spaces that reach out of a line.
    pub(crate) width: f32,
    pub(crate) bottom: f32,
    /// How far glyphs reach above, below and beside the lines.
    pub(crate) overhang: [f32; 3],
    /// The top and the bottom of the boxes around projections, which the lines
    /// do not make room for.
    pub(crate) projection_band: Option<(f32, f32)>,
    caret_lines: OnceCell<Vec<TextAreaUnifiedIfcCaretLine>>,
}

impl ParagraphLayout {
    /// `previous` is the paragraph that was in its place: if only the width or
    /// colors are new, its shaping is taken over.
    pub(super) fn new(
        source: ParagraphSource,
        context: &Rc<ParagraphContext>,
        previous: Option<&Self>,
        arena: &NodeArena,
    ) -> Self {
        let ParagraphSource {
            input,
            segments,
            boxes,
        } = source;
        let ifc = InlineFormattingContext::build_from(
            previous.map(|previous| &previous.ifc),
            &input,
            context.options,
        );
        let lines = if ifc.backing_text().is_empty() {
            empty_line(context)
        } else {
            ifc.line_inputs()
        };
        let projection_plans = projection_plans(&ifc, arena, &segments, boxes.clone());
        let mut layout = Self {
            context: context.clone(),
            advance: lines.iter().map(|line| f64::from(line.height)).sum(),
            overhang: [0.0; 3],
            projection_band: projection_plans
                .iter()
                .flat_map(|(_, plan)| plan)
                .flat_map(InlineIfcNodeInstallOp::span_boxes)
                .map(|fragment| (fragment.rect.y, fragment.rect.y + fragment.rect.height))
                .reduce(|(top, bottom), next| (top.min(next.0), bottom.max(next.1))),
            ifc,
            segments,
            boxes,
            projection_plans,
            lines,
            segment_rects: Vec::new(),
            width: 0.0,
            bottom: 0.0,
            caret_lines: OnceCell::new(),
        };
        layout.segment_rects = (0..layout.segments.len())
            .map(|index| layout.rects_of_segment(index))
            .collect();
        layout.measure();
        // Most paragraphs are only drawn after this.
        layout.ifc.clear_derived_caches();
        layout
    }

    /// Whether laying `source` out would give this again.
    pub(super) fn is_of(&self, source: &ParagraphSource, context: &Rc<ParagraphContext>) -> bool {
        (Rc::ptr_eq(&self.context, context) || self.context == *context)
            && self.segments == source.segments
            && self.boxes == source.boxes
            && self.ifc.is_of(&source.input, context.options)
    }

    fn measure(&mut self) {
        // Text that wraps ends inside the box. Only spaces reach out of it,
        // and there is nothing in them to scroll to.
        let wraps_at = self.context.options.max_width.unwrap_or(f32::INFINITY);
        self.width = std::iter::zip(&self.segments, &self.segment_rects)
            .flat_map(|(segment, rects)| {
                let right_edge = if segment.kind.is_box() {
                    f32::INFINITY
                } else {
                    wraps_at
                };
                rects
                    .iter()
                    .map(move |rect| (rect.x + rect.width).min(right_edge))
            })
            .fold(0.0, f32::max);
        let boxes = std::iter::zip(&self.segments, &self.segment_rects)
            .filter(|(segment, _)| segment.kind.is_box())
            .flat_map(|(_, rects)| rects)
            .map(|rect| rect.y + rect.height);
        self.bottom = (self.lines.iter())
            .map(|line| line.y + line.height.max(1.0))
            .chain(boxes)
            .fold(0.0, f32::max);
        self.overhang = self.ifc.overhang(self.bottom);
    }

    /// Where the segment at `index` is, one rect for each line it is on.
    pub(crate) fn segment_rects(&self, index: usize) -> &[Rect] {
        &self.segment_rects[index]
    }

    fn rects_of_segment(&self, index: usize) -> LineRects {
        let segment = &self.segments[index];
        match segment.kind {
            TextAreaUnifiedIfcSourceKind::Projection => self
                .projection_boxes(index)
                .map(|fragment| Rect {
                    x: fragment.rect.x,
                    y: fragment.rect.y,
                    width: fragment.rect.width.max(0.0),
                    height: fragment.rect.height.max(1.0),
                })
                .collect(),
            TextAreaUnifiedIfcSourceKind::ProjectionBox | TextAreaUnifiedIfcSourceKind::Atom => {
                self.box_placement(segment.source)
                    .placements
                    .iter()
                    .map(|placement| Rect {
                        x: placement.rect.x,
                        y: placement.rect.y,
                        width: placement.rect.width.max(0.0),
                        height: placement.rect.height.max(1.0),
                    })
                    .collect()
            }
            TextAreaUnifiedIfcSourceKind::TextRun => {
                let mut rects: LineRects = self
                    .ifc
                    .source_text_line_rects(segment.source)
                    .iter()
                    .map(|&(line_index, rect)| {
                        let (y, height) = self.text_band(line_index, rect);
                        Rect {
                            x: rect.x,
                            y,
                            width: rect.width.max(0.0),
                            height: height.max(1.0),
                        }
                    })
                    .collect();
                if rects.is_empty() {
                    rects = self.caret_rects_of_segment(segment);
                }
                if segment.preedit_bytes.is_some() {
                    self.split_tall_text_rects(rects)
                } else {
                    rects
                }
            }
        }
    }

    /// The top and height of what text on a line fills: all of the line, or
    /// `rect` where text is aligned inside it.
    fn text_band(&self, line_index: usize, rect: InlineIfcPaintRect) -> (f32, f32) {
        let line = &self.lines[line_index];
        if self.context.style.vertical_align == VerticalAlign::Baseline {
            (line.y, line.height)
        } else {
            (rect.y, rect.height)
        }
    }

    /// The caret before the first line.
    pub(crate) fn start_rect(&self) -> Rect {
        let line = self.lines.first();
        let [x, y, height] = line.map_or([0.0, 0.0, self.context.line_height()], |line| {
            [line.x, line.y, line.height]
        });
        Rect {
            x,
            y,
            width: 0.0,
            height: height.max(1.0),
        }
    }

    pub(super) fn projection_plan(&self, segment: usize) -> &[InlineIfcNodeInstallOp] {
        self.projection_plans
            .binary_search_by_key(&segment, |(index, _)| *index)
            .map_or(&[], |index| &self.projection_plans[index].1)
    }

    /// The boxes around the text of a projection, one for each line it is on.
    fn projection_boxes(
        &self,
        segment: usize,
    ) -> impl Iterator<Item = &InlineIfcElementDecorationDrawRect> {
        let plan = self.projection_plan(segment).iter();
        plan.flat_map(InlineIfcNodeInstallOp::span_boxes)
    }

    /// Where the lines put the box `source`.
    pub(crate) fn box_placement(
        &self,
        source: InlineIfcSourceId,
    ) -> InlineIfcAtomicBoxPlacementPackage {
        let mut package = self.ifc.atomic_box_placement_package(source);
        for placement in &mut package.placements {
            let Some(line) = self.lines.get(placement.line_index) else {
                continue;
            };
            let align_offset = baseline_cross_offset(
                line.baseline,
                line.height,
                placement.measurement.baseline(),
                placement.rect.height.max(0.0),
                self.context.style.vertical_align,
            );
            placement.rect.y = line.y + align_offset;
        }
        package
    }

    /// The middle of the text on the line that the box `source` is on.
    pub(crate) fn text_middle(&self, source: InlineIfcSourceId) -> f32 {
        let package = self.ifc.atomic_box_placement_package(source);
        let placed = package.placements.first();
        let Some(line) = placed.and_then(|placed| self.lines.get(placed.line_index)) else {
            return 0.0;
        };
        line.y + line.baseline - self.context.baseline() + self.context.line_height() / 2.0
    }

    /// The left, top, right and bottom of its lines and boxes.
    pub(crate) fn bounds(&self) -> Option<[f32; 4]> {
        let boxes = std::iter::zip(&self.segments, &self.segment_rects)
            .filter(|(segment, _)| segment.kind.is_box())
            .flat_map(|(_, rects)| rects)
            .map(|rect| [rect.x, rect.y, rect.x + rect.width, rect.y + rect.height]);
        (self.lines.iter())
            .map(|line| {
                let (right, bottom) = (line.x + line.width, line.y + line.height);
                [line.x, line.y, right, bottom]
            })
            .chain(boxes)
            .reduce(merge_bounds)
    }

    /// Adds its glyphs, `y` below the origin, to `staged`. Projections draw
    /// their text themselves.
    pub(super) fn stage_text(&self, y: f32, staged: &mut TextPassPreparedStagingInput) {
        if self.ifc.backing_text().is_empty() {
            return;
        }
        let paint_input = self.ifc.text_pass_paint_input_ref();
        let without_projections;
        let paint_input = if self.projection_plans.is_empty() {
            paint_input
        } else {
            let spans = self.segments.iter().filter_map(|segment| segment.span);
            let projected: SmallVec<[_; 4]> = spans.map(|span| span.text.1).collect();
            without_projections = InlineIfcTextPassPaintInput {
                glyphs: paint_input
                    .glyphs
                    .iter()
                    .filter(|glyph| !projected.contains(&paint_input.source_of(glyph)))
                    .cloned()
                    .collect(),
                rules: paint_input
                    .rules
                    .iter()
                    .filter(|rule| !projected.contains(&rule.source))
                    .cloned()
                    .collect(),
                ..paint_input.clone()
            };
            &without_projections
        };
        let mut text = inline_ifc_paint_input_to_text_pass_staging_input(
            paint_input,
            1.0,
            0,
            staged.scale_factor,
        );
        for glyph in &mut text.glyphs {
            glyph.paint.local_pos[1] += y;
        }
        for rule in &mut text.rules {
            rule.paint.local_pos[1] += y;
        }
        staged.glyphs.append(&mut text.glyphs);
        staged.rules.append(&mut text.rules);
    }

    /// What of the text is in `chars`. Projections and atoms show their own.
    pub(super) fn selection_rects(&self, chars: Range<usize>) -> Vec<Rect> {
        // Segments are in the order of the text, and so are their bytes.
        let selected: Vec<(&ParagraphSegment, Range<usize>)> = self
            .segments
            .iter()
            .filter(|segment| segment.kind == TextAreaUnifiedIfcSourceKind::TextRun)
            .filter_map(|segment| {
                let start = chars.start.max(segment.chars.start);
                let end = chars.end.min(segment.chars.end);
                let text = &self.ifc.backing_text()[segment.bytes.clone()];
                let byte_at = |char_index: usize| {
                    segment.bytes.start
                        + super::edit::byte_index_at_char(text, char_index - segment.chars.start)
                };
                (start < end).then(|| (segment, byte_at(start)..byte_at(end)))
            })
            .collect();
        if selected.is_empty() {
            return Vec::new();
        }

        struct Extent {
            selected: usize,
            line: usize,
            left: f32,
            right: f32,
        }
        let paint_input = self.ifc.text_pass_paint_input_ref();
        let mut extents: Vec<Extent> = Vec::new();
        for glyph in &paint_input.glyphs {
            let (start, end) = (glyph.cluster_start as usize, glyph.cluster_end as usize);
            let index = selected.partition_point(|(_, bytes)| bytes.end <= start);
            let Some((segment, bytes)) = selected.get(index) else {
                continue;
            };
            if end <= bytes.start || paint_input.source_of(glyph) != segment.source {
                continue;
            }
            let line = glyph.line as usize;
            let (left, right) = (glyph.x, glyph.x + glyph.advance);
            // Glyphs come line by line, in the order they are seen in.
            match extents
                .iter_mut()
                .rev()
                .take_while(|extent| extent.line == line)
                .find(|extent| extent.selected == index)
            {
                Some(extent) => {
                    extent.left = extent.left.min(left);
                    extent.right = extent.right.max(right);
                }
                None => extents.push(Extent {
                    selected: index,
                    line,
                    left,
                    right,
                }),
            }
        }
        extents.sort_by_key(|extent| (extent.selected, extent.line));

        extents
            .into_iter()
            .filter(|extent| extent.right > extent.left)
            .filter_map(|extent| {
                // As high as what the text is said to fill, not as the glyphs:
                // those are placed by their baseline.
                let line_index = paint_input.lines[extent.line].line_index;
                let (segment, _) = selected[extent.selected];
                let rects = self.ifc.source_text_line_rects(segment.source);
                let rect = rects
                    .binary_search_by_key(&line_index, |(index, _)| *index)
                    .ok()?;
                let (y, height) = self.text_band(line_index, rects[rect].1);
                Some(Rect {
                    x: extent.left,
                    y,
                    width: extent.right - extent.left,
                    height: height.max(1.0),
                })
            })
            .collect()
    }

    pub(super) fn preedit_underline_rects(&self) -> impl Iterator<Item = Rect> + '_ {
        self.segments
            .iter()
            .filter_map(|segment| segment.preedit_bytes.clone())
            .flat_map(|bytes| self.underline_rects(bytes))
    }

    fn underline_rects(&self, bytes: Range<usize>) -> Vec<Rect> {
        if bytes.is_empty() {
            return Vec::new();
        }
        let paint_input = self.ifc.text_pass_paint_input_ref();
        // Left, right and baseline of what is underlined on each line. Glyphs
        // come line by line.
        let mut extents: Vec<(u32, f32, f32, f32)> = Vec::new();
        for glyph in paint_input.glyphs.iter().filter(|glyph| {
            (glyph.cluster_start as usize) < bytes.end && glyph.cluster_end as usize > bytes.start
        }) {
            let (left, right) = (glyph.x, glyph.x + glyph.advance);
            match extents.last_mut() {
                Some(extent) if extent.0 == glyph.line => {
                    extent.1 = extent.1.min(left);
                    extent.2 = extent.2.max(right);
                }
                _ => extents.push((glyph.line, left, right, glyph.y)),
            }
        }
        let below_baseline = self.context.line_height() - self.context.baseline() - 1.0;
        extents
            .into_iter()
            .filter(|(_, left, right, _)| right > left)
            .map(|(_, left, right, baseline)| Rect {
                x: left,
                // Follow the already-aligned glyph baseline, including tall
                // projection lines, rather than applying alignment again.
                y: baseline + below_baseline,
                width: (right - left).max(1.0),
                height: 1.0,
            })
            .collect()
    }

    /// Where the caret is while text is composed at `char_index`.
    pub(super) fn preedit_caret(
        &self,
        char_index: usize,
    ) -> Option<TextAreaUnifiedIfcCaretGeometry> {
        let segment = self.segments.iter().find(|segment| {
            segment.preedit_bytes.as_ref().is_some_and(|preedit| {
                let before = &self.ifc.backing_text()[segment.bytes.start..preedit.start];
                segment.chars.start + before.chars().count() == char_index
            })
        })?;
        let byte_index = segment.preedit_caret_byte?;
        let affinity = InlineIfcCaretAffinity::Downstream;
        let (x, line_index) = self.ifc.caret_x_for_byte(byte_index, affinity)?;
        // Parley's line attribution keys off the cursor y, which misfires
        // when adjacent line bands overlap (line gap < line height), e.g. a
        // preedit at the tail of a wrapped paragraph. Repair from the bytes
        // like the committed caret stops do.
        let line_index = self
            .line_of_byte(byte_index, affinity)
            .unwrap_or(line_index);
        let line = self.lines.get(line_index)?;
        Some(TextAreaUnifiedIfcCaretGeometry {
            char_index,
            x,
            y_top: line.y,
            height: line.height.max(1.0),
        })
    }

    pub(super) fn caret(
        &self,
        char_index: usize,
        affinity: CaretAffinity,
    ) -> Option<TextAreaUnifiedIfcCaretGeometry> {
        if let Some(geometry) = self.preedit_caret(char_index) {
            return Some(geometry);
        }
        let mut stops = (self.caret_lines().iter())
            .filter_map(|line| line.stops.iter().find(|stop| stop.char_index == char_index));
        let stop = match affinity {
            CaretAffinity::Upstream => stops.next(),
            CaretAffinity::Downstream => stops.last(),
        }?;
        Some(TextAreaUnifiedIfcCaretGeometry {
            char_index,
            x: stop.x,
            y_top: stop.y_top,
            height: stop.height,
        })
    }

    /// The caret stops of each line.
    pub(crate) fn caret_lines(&self) -> &[TextAreaUnifiedIfcCaretLine] {
        self.caret_lines.get_or_init(|| {
            let mut lines = CaretLines::default();
            // What is composed over a selection takes its place, and a
            // paragraph still has a stop at its start.
            let is_empty = self.ifc.backing_text().is_empty();
            if is_empty
                || self
                    .segments
                    .first()
                    .is_some_and(|first| first.chars.start > 0)
            {
                let start = self.start_rect();
                lines.push(
                    0,
                    TextAreaUnifiedIfcCaretStop {
                        char_index: 0,
                        affinity: CaretAffinity::Downstream,
                        x: start.x,
                        y_top: start.y,
                        height: start.height,
                        is_line_head: true,
                        is_line_tail: is_empty,
                    },
                );
            }
            if is_empty {
                return lines.normalized();
            }
            let consumed_wrap_whitespace = self.ifc.soft_wrap_trailing_whitespace_ranges();
            // Where projections and atoms start and end, in the order of the
            // text.
            let projections: Vec<Range<usize>> = self
                .segments
                .iter()
                .filter(|segment| segment.kind.is_in_segment())
                .map(|segment| segment.chars.clone())
                .collect();
            for (index, segment) in self.segments.iter().enumerate() {
                if !segment.kind.is_box() {
                    self.push_text_caret_stops(
                        index,
                        &consumed_wrap_whitespace,
                        &projections,
                        &mut lines,
                    );
                }
            }
            for segment in self.segments.iter().filter(|segment| segment.kind.is_box()) {
                self.push_box_caret_stops(segment, &mut lines);
            }
            // Nothing follows on the line of the last one.
            if let Some(last) = self.segments.last()
                && last.kind.is_in_segment()
            {
                lines.end_at(last.chars.end);
            }
            lines.normalized()
        })
    }

    fn push_text_caret_stops(
        &self,
        index: usize,
        consumed_wrap_whitespace: &[Range<usize>],
        projections: &[Range<usize>],
        lines: &mut CaretLines,
    ) {
        let segment = &self.segments[index];
        let span = segment.chars.len();
        // Text and an atomic next to it share a char index. The atomic pushes
        // its own head and tail stops from its placement rect, which those of
        // the text at the same place must not override (e.g. at the end of the
        // line above). A projection has its own too, at the edges of its box.
        let is_projection = segment.kind == TextAreaUnifiedIfcSourceKind::Projection;
        let atomic_starts_at_end = projections
            .binary_search_by_key(&segment.chars.end, |range| range.start)
            .is_ok();
        let atomic_ends_at_start = projections
            .binary_search_by_key(&segment.chars.start, |range| range.end)
            .is_ok();
        let mut bytes = self.committed_char_bytes(segment);
        for local_char in 0..=span {
            let byte_index = bytes.next().unwrap_or(segment.bytes.end);
            for affinity in [
                InlineIfcCaretAffinity::Downstream,
                InlineIfcCaretAffinity::Upstream,
            ] {
                // A soft-wrap's trailing whitespace is intentionally
                // invisible: the only valid positions are immediately
                // before it (upper-line tail) and after it (lower-line
                // head). Do not expose any intermediate caret slots.
                let consumed =
                    consumed_wrap_whitespace.partition_point(|range| range.end < byte_index);
                if consumed_wrap_whitespace[consumed..]
                    .iter()
                    .take(2)
                    .any(|range| {
                        (byte_index > range.start && byte_index < range.end)
                            || (byte_index == range.start
                                && affinity == InlineIfcCaretAffinity::Downstream)
                            || (byte_index == range.end
                                && affinity == InlineIfcCaretAffinity::Upstream)
                    })
                {
                    continue;
                }
                if local_char == span
                    && (atomic_starts_at_end || is_projection)
                    && affinity == InlineIfcCaretAffinity::Downstream
                {
                    continue;
                }
                if local_char == 0
                    && (atomic_ends_at_start || is_projection)
                    && affinity == InlineIfcCaretAffinity::Upstream
                {
                    continue;
                }
                let Some((x, line_index)) = self.ifc.caret_x_for_byte(byte_index, affinity) else {
                    continue;
                };
                let line_index = self
                    .line_of_byte(byte_index, affinity)
                    .unwrap_or(line_index);
                let Some(line) = self.lines.get(line_index) else {
                    continue;
                };
                let x = if is_projection && (local_char == 0 || local_char == span) {
                    self.projection_edge(index, line_index, x)
                } else {
                    x
                };
                lines.push(
                    line_index,
                    TextAreaUnifiedIfcCaretStop {
                        char_index: segment.chars.start + local_char,
                        affinity: match affinity {
                            InlineIfcCaretAffinity::Downstream => CaretAffinity::Downstream,
                            InlineIfcCaretAffinity::Upstream => CaretAffinity::Upstream,
                        },
                        x,
                        y_top: line.y,
                        height: line.height.max(1.0),
                        is_line_head: false,
                        is_line_tail: false,
                    },
                );
            }
        }
    }

    /// The edge of a projection's box on a line that is next to `x`, where its
    /// text starts or ends.
    fn projection_edge(&self, segment: usize, line_index: usize, x: f32) -> f32 {
        self.projection_boxes(segment)
            .find(|fragment| fragment.line_index == line_index)
            .map_or(x, |fragment| {
                let (left, right) = (fragment.rect.x, fragment.rect.x + fragment.rect.width);
                if (x - left).abs() <= (right - x).abs() {
                    left
                } else {
                    right
                }
            })
    }

    fn push_box_caret_stops(&self, segment: &ParagraphSegment, lines: &mut CaretLines) {
        let package = self.box_placement(segment.source);
        let Some(placed) = package.placements.first() else {
            return;
        };
        let span = segment.chars.len();
        for local in 0..=span {
            // The caret never goes inside an atom.
            if segment.kind == TextAreaUnifiedIfcSourceKind::Atom && local % span.max(1) != 0 {
                continue;
            }
            let fraction = local as f32 / span.max(1) as f32;
            lines.push(
                placed.line_index,
                TextAreaUnifiedIfcCaretStop {
                    char_index: segment.chars.start + local,
                    affinity: if local == 0 {
                        CaretAffinity::Downstream
                    } else {
                        CaretAffinity::Upstream
                    },
                    x: placed.rect.x + placed.rect.width * fraction,
                    y_top: placed.rect.y,
                    height: placed.rect.height.max(1.0),
                    is_line_head: local == 0,
                    is_line_tail: local == span,
                },
            );
        }
    }

    /// How far the caret goes in a segment without glyphs.
    fn caret_rects_of_segment(&self, segment: &ParagraphSegment) -> LineRects {
        self.caret_lines()
            .iter()
            .filter_map(|line| {
                let (left, right) = line
                    .stops
                    .iter()
                    .filter(|stop| {
                        segment.chars.start <= stop.char_index
                            && stop.char_index <= segment.chars.end
                    })
                    .map(|stop| (stop.x, stop.x))
                    .reduce(|(left, right), (x, _)| (left.min(x), right.max(x)))?;
                Some(Rect {
                    x: left,
                    y: line.y_top,
                    width: right - left,
                    height: (line.y_bottom - line.y_top).max(1.0),
                })
            })
            .collect()
    }

    fn line_of_byte(&self, byte_index: usize, affinity: InlineIfcCaretAffinity) -> Option<usize> {
        // Lines may share a boundary.
        let lines = &self.lines;
        let starts_at = || {
            let index = lines.partition_point(|line| line.range.start < byte_index);
            lines
                .get(index)
                .filter(|line| line.range.start == byte_index)
        };
        let ends_at = || {
            let index = lines.partition_point(|line| line.range.end <= byte_index);
            lines[..index]
                .last()
                .filter(|line| line.range.end == byte_index)
        };
        let holds = || {
            let index = lines.partition_point(|line| line.range.start < byte_index);
            lines[..index]
                .last()
                .filter(|line| byte_index < line.range.end)
        };
        match affinity {
            InlineIfcCaretAffinity::Downstream => starts_at().or_else(holds).or_else(ends_at),
            InlineIfcCaretAffinity::Upstream => ends_at().or_else(holds).or_else(starts_at),
        }
        .map(|line| line.line_index)
    }

    /// The byte of each char of a segment and of its end, leaving out what is
    /// being composed in it.
    fn committed_char_bytes(&self, segment: &ParagraphSegment) -> impl Iterator<Item = usize> + '_ {
        let bytes = segment.bytes.clone();
        let preedit = segment
            .preedit_bytes
            .clone()
            .unwrap_or(bytes.end..bytes.end);
        let text = self.ifc.backing_text();
        let chars_of = move |range: Range<usize>| {
            text[range.clone()]
                .char_indices()
                .map(move |(offset, _)| range.start + offset)
        };
        // The caret is ahead of what is composed where that starts.
        let after = (preedit.end < bytes.end)
            .then(|| chars_of(preedit.end..bytes.end).skip(1).chain([bytes.end]));
        chars_of(bytes.start..preedit.start)
            .chain([preedit.start])
            .chain(after.into_iter().flatten())
    }

    fn split_tall_text_rects(&self, rects: LineRects) -> LineRects {
        let line_height = self.context.line_height();
        let mut out = LineRects::new();
        for rect in rects {
            if rect.height <= line_height * 1.5 {
                out.push(rect);
                continue;
            }
            let count = (rect.height / line_height).ceil().max(1.0) as usize;
            for idx in 0..count {
                let y = rect.y + line_height * idx as f32;
                let remaining = (rect.y + rect.height) - y;
                out.push(Rect {
                    x: rect.x,
                    y,
                    width: rect.width,
                    height: remaining.min(line_height).max(1.0),
                });
            }
        }
        out
    }
}

/// The line of a paragraph without text, which is as high as one with it.
fn empty_line(context: &ParagraphContext) -> Vec<InlineIfcTextPassLineInput> {
    let mut input = InlineIfcInput::new(vec![InlineIfcItem::TextSpan {
        source: InlineIfcSourceId(0),
        text: " ".to_string(),
        style: Some(context.style.clone()),
    }]);
    input.default_style = context.style.clone();
    let mut lines =
        InlineFormattingContext::build_from(None, &input, context.options).line_inputs();
    for line in &mut lines {
        line.width = 0.0;
        line.range = 0..0;
    }
    lines
}

/// What to install at the nodes of each projection whose text `ifc` holds.
fn projection_plans(
    ifc: &InlineFormattingContext,
    arena: &NodeArena,
    segments: &[ParagraphSegment],
    boxes: InlineIfcElementPackageDistributionInput,
) -> Vec<(usize, Vec<InlineIfcNodeInstallOp>)> {
    let projections = || {
        (segments.iter().enumerate()).filter_map(|(index, segment)| Some((index, segment.span?)))
    };
    let nodes: Vec<_> = projections()
        .flat_map(|(_, span)| [span.frame, span.text])
        .collect();
    if nodes.is_empty() {
        return Vec::new();
    }
    // The text area is none of the nodes.
    let plan = inline_ifc_install_plan(ifc, arena, &nodes, NodeKey::default(), boxes);
    projections()
        .zip(plan.unwrap_or_default().chunks_exact(2))
        .map(|((index, span), plan)| {
            let mut plan = plan.to_vec();
            let boxes = plan
                .iter_mut()
                .find_map(InlineIfcNodeInstallOp::span_boxes_mut);
            if let Some([first, ..]) = boxes {
                first.is_first_for_source = span.starts;
            }
            let boxes = plan
                .iter_mut()
                .find_map(InlineIfcNodeInstallOp::span_boxes_mut);
            if let Some([.., last]) = boxes {
                last.is_last_for_source = span.ends;
            }
            (index, plan)
        })
        .collect()
}

/// The left, top, right and bottom that hold both.
pub(super) fn merge_bounds(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Caret lines by the index of their line.
#[derive(Default)]
struct CaretLines(Vec<Option<TextAreaUnifiedIfcCaretLine>>);

impl CaretLines {
    fn push(&mut self, line_index: usize, stop: TextAreaUnifiedIfcCaretStop) {
        if self.0.len() <= line_index {
            self.0.resize(line_index + 1, None);
        }
        let line = self.0[line_index].get_or_insert_with(|| TextAreaUnifiedIfcCaretLine {
            y_top: stop.y_top,
            y_bottom: stop.y_top + stop.height,
            stops: Vec::new(),
        });
        line.y_top = line.y_top.min(stop.y_top);
        line.y_bottom = line.y_bottom.max(stop.y_top + stop.height);
        line.stops.push(stop);
    }

    /// The text ends at `char_index`: the caret there belongs to nothing after
    /// it.
    fn end_at(&mut self, char_index: usize) {
        let stops = (self.0.iter_mut().flatten()).flat_map(|line| &mut line.stops);
        for stop in stops.filter(|stop| stop.char_index == char_index) {
            stop.affinity = CaretAffinity::Downstream;
        }
    }

    fn normalized(self) -> Vec<TextAreaUnifiedIfcCaretLine> {
        let mut lines: Vec<_> = self.0.into_iter().flatten().collect();
        lines.sort_by(|a, b| a.y_top.total_cmp(&b.y_top));
        let mut kept_at = rustc_hash::FxHashMap::default();
        for line in &mut lines {
            line.stops.sort_by(|a, b| a.x.total_cmp(&b.x));
            kept_at.clear();
            let mut deduped: Vec<TextAreaUnifiedIfcCaretStop> =
                Vec::with_capacity(line.stops.len());
            for stop in line.stops.drain(..) {
                match kept_at.entry(stop.char_index) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(deduped.len());
                        deduped.push(stop);
                    }
                    std::collections::hash_map::Entry::Occupied(entry) => {
                        let existing = &mut deduped[*entry.get()];
                        if stop.x > existing.x || stop.affinity == CaretAffinity::Downstream {
                            *existing = stop;
                        }
                    }
                }
            }
            deduped.sort_by(|a, b| a.x.total_cmp(&b.x));
            for stop in &mut deduped {
                stop.y_top = line.y_top;
                stop.height = (line.y_bottom - line.y_top).max(1.0);
            }
            line.stops = deduped;
        }
        lines
    }
}
