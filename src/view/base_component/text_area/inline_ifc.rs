use std::cell::Ref;
use std::ops::Range;
use std::sync::Arc;

use crate::style::VerticalAlign;
use crate::ui::Rect;
use crate::view::base_component::{
    DirtyFlags, DirtyPassMask, Element, ElementTrait, InlineIfcNodeInstallOp, LayoutConstraints,
    LayoutPlacement, Position, Size, Text, baseline_cross_offset, clear_inline_ifc_node_install,
    element_inline_ifc_source_id, inline_ifc_install_plan, inline_ifc_style_from_text_metadata,
};
use crate::view::inline_formatting_context::{
    InlineFormattingContext, InlineIfcAtomicAlign, InlineIfcAtomicBoxPlacementPackage,
    InlineIfcAtomicMeasureConstraints, InlineIfcCacheKey, InlineIfcCaretAffinity,
    InlineIfcCaretGeometry, InlineIfcElementDecorationDrawRect,
    InlineIfcElementPackageDistributionInput, InlineIfcInput, InlineIfcItem,
    InlineIfcLayoutOptions, InlineIfcMeasuredAtomicBox, InlineIfcPaintRect, InlineIfcSize,
    InlineIfcSourceId, InlineIfcStyle, InlineIfcTextPassPaintInput,
};
use crate::view::inline_text_pass_adapter::inline_ifc_paint_input_to_text_pass_staging_input;
use crate::view::layout::{FlexLayoutInfo, LayoutState, LineSizes};
use crate::view::node_arena::{NodeArena, NodeChange, NodeKey};
use crate::view::render_pass::text_pass::TextPassPreparedStagingInput;

use super::edit::byte_index_at_char;
use super::projection::{ChildSlot, projection_text};
use super::render::preedit_caret_byte_offset;
use super::run::{TextAreaLineBreak, TextAreaTextRun};
use super::{TextArea, TextAreaProjectionSegment};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TextAreaUnifiedIfcSourceKind {
    TextRun,
    LineBreak,
    /// Its text is text of the package, which breaks with the text around it.
    Projection,
    /// A projection with a size or a layout of its own.
    ProjectionBox,
    Atom,
}

impl TextAreaUnifiedIfcSourceKind {
    /// Whether it is one box in the line, which holds no text of the package.
    pub(crate) fn is_box(self) -> bool {
        matches!(self, Self::ProjectionBox | Self::Atom)
    }

    pub(crate) fn is_projection(self) -> bool {
        matches!(self, Self::Projection | Self::ProjectionBox)
    }

    /// Whether a [`TextAreaProjectionSegment`] holds it.
    fn is_in_segment(self) -> bool {
        self.is_projection() || self == Self::Atom
    }
}

/// The nodes a projection is made of when its text breaks with the text around
/// it, and what they are in the package.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextAreaProjectionSpan {
    frame: (NodeKey, InlineIfcSourceId),
    text: (NodeKey, InlineIfcSourceId),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextAreaUnifiedIfcSourceSegment {
    pub(crate) child_key: NodeKey,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) kind: TextAreaUnifiedIfcSourceKind,
    pub(crate) char_range: Range<usize>,
    pub(crate) backing_byte_range: Range<usize>,
    pub(crate) preedit_backing_byte_range: Option<Range<usize>>,
    pub(crate) preedit_caret_backing_byte: Option<usize>,
    /// Of a [`TextAreaUnifiedIfcSourceKind::Projection`] only.
    pub(crate) span: Option<TextAreaProjectionSpan>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextAreaUnifiedIfcCaretGeometry {
    pub(crate) char_index: usize,
    pub(crate) x: f32,
    pub(crate) y_top: f32,
    pub(crate) height: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextAreaUnifiedIfcCaretStop {
    pub(crate) char_index: usize,
    pub(crate) affinity: super::caret_map::CaretAffinity,
    pub(crate) x: f32,
    pub(crate) y_top: f32,
    pub(crate) height: f32,
    pub(crate) is_line_head: bool,
    pub(crate) is_line_tail: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextAreaUnifiedIfcCaretLine {
    pub(crate) y_top: f32,
    pub(crate) y_bottom: f32,
    /// The least and the greatest char index a stop of the line has.
    pub(crate) first_char: usize,
    pub(crate) last_char: usize,
    pub(crate) stops: Vec<TextAreaUnifiedIfcCaretStop>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextAreaUnifiedIfcProjectionOverlaySource {
    pub(crate) child_key: NodeKey,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) char_range: Range<usize>,
    pub(crate) backing_byte_range: Range<usize>,
    pub(crate) atomic_rect: InlineIfcPaintRect,
}

pub(crate) struct TextAreaUnifiedIfcRootPackage {
    pub(crate) default_style: InlineIfcStyle,
    pub(crate) ifc: InlineFormattingContext,
    pub(crate) source_segments: Vec<TextAreaUnifiedIfcSourceSegment>,
    pub(crate) atomic_sources: Vec<InlineIfcSourceId>,
    pub(crate) width_constraint: Option<f32>,
    pub(crate) allow_wrap: bool,
    pub(crate) vertical_align: VerticalAlign,
    /// child_key → index into `source_segments`; per-child queries run
    /// once per segment (per editor line), so a linear find would make
    /// the placement pass O(n²).
    segment_index_by_child: std::collections::HashMap<NodeKey, usize>,
    /// What the nodes of each projection that is no box get, by its child.
    projection_plans: rustc_hash::FxHashMap<NodeKey, Vec<InlineIfcNodeInstallOp>>,
    /// Memoized caret lines: building them walks every segment's caret
    /// stops (O(lines)), and per-segment callers (child_layout_rects for
    /// every line break) made that O(lines²) per measure/place.
    visual_caret_lines_cache: std::cell::OnceCell<Vec<TextAreaUnifiedIfcCaretLine>>,
    /// The bytes of each line that has text, in their order, and its index.
    text_lines_cache: std::cell::OnceCell<Vec<(Range<usize>, usize)>>,
    pub(super) caret_navigation_map_cache:
        std::cell::RefCell<Option<super::caret_map::CaretNavigationMapCache>>,
}

#[derive(Default)]
pub(crate) struct TextAreaUnifiedIfcRootCache {
    entry: Option<Box<TextAreaUnifiedIfcRootCacheEntry>>,
    #[cfg(test)]
    build_count: usize,
}

struct TextAreaUnifiedIfcRootCacheEntry {
    key: TextAreaUnifiedIfcRootCacheKey,
    package: TextAreaUnifiedIfcRootPackage,
    /// Cheap validity state: revision + the input scalars a fast check
    /// can compare without rebuilding the full source (which clones
    /// every run's text and hashes the whole backing string).
    source_revision: u64,
    children_snapshot: Vec<NodeKey>,
    style_probe: InlineIfcStyle,
}

#[derive(Clone, Debug, PartialEq)]
struct TextAreaUnifiedIfcRootCacheKey {
    ifc: InlineIfcCacheKey,
    ime_preedit_cursor: Option<(usize, usize)>,
    vertical_align: VerticalAlign,
    allow_wrap: bool,
    projection_boxes: InlineIfcElementPackageDistributionInput,
}

struct TextAreaUnifiedIfcRootSource {
    key: TextAreaUnifiedIfcRootCacheKey,
    input: InlineIfcInput,
    layout_options: InlineIfcLayoutOptions,
    source_segments: Vec<TextAreaUnifiedIfcSourceSegment>,
    atomic_sources: Vec<InlineIfcSourceId>,
    width_constraint: Option<f32>,
    allow_wrap: bool,
    vertical_align: VerticalAlign,
}

impl TextAreaUnifiedIfcRootSource {
    fn into_package(self, arena: &NodeArena) -> TextAreaUnifiedIfcRootPackage {
        let TextAreaUnifiedIfcRootSource {
            key,
            input,
            layout_options,
            source_segments,
            atomic_sources,
            width_constraint,
            allow_wrap,
            vertical_align,
        } = self;
        let default_style = input.default_style.clone();
        let ifc = InlineFormattingContext::build_with_options(input, layout_options);
        let segment_index_by_child = source_segments
            .iter()
            .enumerate()
            .map(|(index, segment)| (segment.child_key, index))
            .collect();
        let projection_plans =
            projection_plans(&ifc, arena, &source_segments, key.projection_boxes);
        TextAreaUnifiedIfcRootPackage {
            default_style,
            ifc,
            source_segments,
            atomic_sources,
            width_constraint,
            allow_wrap,
            vertical_align,
            segment_index_by_child,
            projection_plans,
            visual_caret_lines_cache: std::cell::OnceCell::new(),
            text_lines_cache: std::cell::OnceCell::new(),
            caret_navigation_map_cache: std::cell::RefCell::default(),
        }
    }
}

/// What to install at the nodes of each projection whose text `ifc` holds.
fn projection_plans(
    ifc: &InlineFormattingContext,
    arena: &NodeArena,
    segments: &[TextAreaUnifiedIfcSourceSegment],
    boxes: InlineIfcElementPackageDistributionInput,
) -> rustc_hash::FxHashMap<NodeKey, Vec<InlineIfcNodeInstallOp>> {
    let projections = || {
        segments
            .iter()
            .filter_map(|segment| Some((segment.child_key, segment.span?)))
    };
    let nodes: Vec<_> = projections()
        .flat_map(|(_, span)| [span.frame, span.text])
        .collect();
    if nodes.is_empty() {
        return Default::default();
    }
    // The text area is none of the nodes.
    let plan = inline_ifc_install_plan(ifc, arena, &nodes, NodeKey::default(), boxes);
    projections()
        .zip(plan.unwrap_or_default().chunks_exact(2))
        .map(|((child_key, _), plan)| (child_key, plan.to_vec()))
        .collect()
}

impl TextAreaUnifiedIfcRootPackage {
    pub(crate) fn projection_segment_count(&self) -> usize {
        self.source_segments
            .iter()
            .filter(|segment| segment.kind.is_in_segment())
            .count()
    }

    fn projection_plan(&self, child_key: NodeKey) -> &[InlineIfcNodeInstallOp] {
        self.projection_plans
            .get(&child_key)
            .map_or(&[], Vec::as_slice)
    }

    /// The boxes around the text of a projection, one for each line it is on.
    fn projection_boxes(
        &self,
        child_key: NodeKey,
    ) -> impl Iterator<Item = &InlineIfcElementDecorationDrawRect> {
        let plan = self.projection_plan(child_key).iter();
        plan.flat_map(InlineIfcNodeInstallOp::span_boxes)
    }

    pub(crate) fn text_run_count(&self) -> usize {
        self.source_segments
            .iter()
            .filter(|segment| segment.kind == TextAreaUnifiedIfcSourceKind::TextRun)
            .count()
    }

    pub(crate) fn source_for_child(
        &self,
        child_key: NodeKey,
    ) -> Option<&TextAreaUnifiedIfcSourceSegment> {
        self.segment_index_by_child
            .get(&child_key)
            .and_then(|&index| self.source_segments.get(index))
    }

    pub(crate) fn atomic_package_for_child(
        &self,
        child_key: NodeKey,
    ) -> Option<InlineIfcAtomicBoxPlacementPackage> {
        let source = self.source_for_child(child_key)?;
        if !source.kind.is_box() {
            return None;
        }
        Some(self.aligned_atomic_box_placement_package(source.source))
    }

    pub(crate) fn projection_overlay_source_for_child(
        &self,
        child_key: NodeKey,
    ) -> Option<TextAreaUnifiedIfcProjectionOverlaySource> {
        let segment = self.source_for_child(child_key)?;
        if !segment.kind.is_box() {
            return None;
        }
        let atomic_package = self.aligned_atomic_box_placement_package(segment.source);
        let atomic = atomic_package.placements.first()?;
        Some(TextAreaUnifiedIfcProjectionOverlaySource {
            child_key,
            source: segment.source,
            char_range: segment.char_range.clone(),
            backing_byte_range: segment.backing_byte_range.clone(),
            atomic_rect: atomic.rect,
        })
    }

    #[cfg(test)]
    pub(crate) fn projection_overlay_sources(
        &self,
    ) -> Vec<TextAreaUnifiedIfcProjectionOverlaySource> {
        self.source_segments
            .iter()
            .filter_map(|segment| self.projection_overlay_source_for_child(segment.child_key))
            .collect()
    }

    pub(crate) fn content_rect(&self) -> Option<InlineIfcPaintRect> {
        let snapshot = self.ifc.text_layout_snapshot_ref();
        let mut rect: Option<InlineIfcPaintRect> = None;
        for line in &snapshot.lines {
            let line_rect = InlineIfcPaintRect {
                x: line.x,
                y: line.y,
                width: line.width,
                height: line.height,
            };
            rect = Some(merge_rect(rect, line_rect));
        }
        for source in &self.atomic_sources {
            for placement in self
                .aligned_atomic_box_placement_package(*source)
                .placements
            {
                rect = Some(merge_rect(rect, placement.rect));
            }
        }
        rect
    }

    /// How far glyphs reach above, below and beside the first `height` of the
    /// content.
    pub(crate) fn overhang(&self, height: f32) -> [f32; 3] {
        self.ifc.overhang(height)
    }

    /// The same of glyphs and of the boxes of projections, which the lines do
    /// not make room for.
    pub(crate) fn paint_overhang(&self, height: f32) -> [f32; 3] {
        self.projection_plans
            .values()
            .flatten()
            .flat_map(InlineIfcNodeInstallOp::span_boxes)
            .fold(self.overhang(height), |[above, below, beside], fragment| {
                let rect = fragment.rect;
                let below = below.max(rect.y + rect.height - height);
                [above.max(-rect.y), below, beside]
            })
    }

    pub(crate) fn visual_line_rects(&self) -> Vec<Rect> {
        self.ifc
            .text_layout_snapshot_ref()
            .lines
            .iter()
            .map(|line| Rect {
                x: line.x,
                y: line.y,
                width: line.width.max(0.0),
                height: line.height.max(1.0),
            })
            .collect()
    }

    pub(crate) fn child_layout_rects(&self, child_key: NodeKey) -> Vec<Rect> {
        let Some(segment) = self.source_for_child(child_key) else {
            return Vec::new();
        };
        match segment.kind {
            TextAreaUnifiedIfcSourceKind::Projection => self
                .projection_boxes(child_key)
                .map(|fragment| Rect {
                    x: fragment.rect.x,
                    y: fragment.rect.y,
                    width: fragment.rect.width.max(0.0),
                    height: fragment.rect.height.max(1.0),
                })
                .collect(),
            TextAreaUnifiedIfcSourceKind::ProjectionBox | TextAreaUnifiedIfcSourceKind::Atom => {
                self.aligned_atomic_box_placement_package(segment.source)
                    .placements
                    .into_iter()
                    .map(|placement| Rect {
                        x: placement.rect.x,
                        y: placement.rect.y,
                        width: placement.rect.width.max(0.0),
                        height: placement.rect.height.max(1.0),
                    })
                    .collect()
            }
            TextAreaUnifiedIfcSourceKind::TextRun => {
                let mut rects = if self.vertical_align == VerticalAlign::Baseline {
                    self.ifc
                        .source_line_rects(segment.source)
                        .into_iter()
                        .map(|rect| Rect {
                            x: rect.x,
                            y: rect.y,
                            width: rect.width.max(0.0),
                            height: rect.height.max(1.0),
                        })
                        .collect::<Vec<_>>()
                } else {
                    self.ifc
                        .source_text_line_rects(segment.source)
                        .iter()
                        .map(|(_, rect)| Rect {
                            x: rect.x,
                            y: rect.y,
                            width: rect.width.max(0.0),
                            height: rect.height.max(1.0),
                        })
                        .collect::<Vec<_>>()
                };
                if rects.is_empty() {
                    rects = self.caret_line_rects_for_segment(segment);
                }
                if segment.preedit_backing_byte_range.is_some() {
                    self.expand_tall_text_rects(rects)
                } else {
                    rects
                }
            }
            TextAreaUnifiedIfcSourceKind::LineBreak => self.caret_line_rects_for_segment(segment),
        }
    }

    pub(crate) fn content_size(&self) -> Size {
        let mut rect: Option<Rect> = None;
        let mut content_width = 0.0_f32;
        for segment in &self.source_segments {
            // Text that wraps ends inside the box. Only spaces reach out of
            // it, and there is nothing in them to scroll to.
            let right_edge = match self.width_constraint {
                Some(width) if self.allow_wrap && !segment.kind.is_box() => width,
                _ => f32::INFINITY,
            };
            for child_rect in self.child_layout_rects(segment.child_key) {
                let right = child_rect.x + child_rect.width.max(0.0);
                content_width = content_width.max(right.min(right_edge));
            }
        }
        for line in self.visual_line_rects() {
            rect = Some(
                merge_ui_rects(
                    [rect, Some(Rect { width: 0.0, ..line })]
                        .into_iter()
                        .flatten(),
                )
                .unwrap(),
            );
        }
        for line in self.visual_caret_lines_ref() {
            rect = Some(
                merge_ui_rects(
                    [
                        rect,
                        Some(Rect {
                            x: 0.0,
                            y: line.y_top,
                            width: 0.0,
                            height: (line.y_bottom - line.y_top).max(1.0),
                        }),
                    ]
                    .into_iter()
                    .flatten(),
                )
                .unwrap(),
            );
        }
        for source in &self.atomic_sources {
            for placement in self
                .aligned_atomic_box_placement_package(*source)
                .placements
            {
                rect = Some(
                    merge_ui_rects(
                        [
                            rect,
                            Some(Rect {
                                x: placement.rect.x,
                                y: placement.rect.y,
                                width: placement.rect.width.max(0.0),
                                height: placement.rect.height.max(1.0),
                            }),
                        ]
                        .into_iter()
                        .flatten(),
                    )
                    .unwrap(),
                );
            }
        }
        let logical_line_height = self.text_line_height()
            * (self
                .source_segments
                .iter()
                .filter(|segment| segment.kind == TextAreaUnifiedIfcSourceKind::LineBreak)
                .count()
                + 1) as f32;
        rect.map(|rect| Size {
            width: content_width.max(0.0),
            height: (rect.y + rect.height).max(logical_line_height).max(0.0),
        })
        .unwrap_or(Size {
            width: content_width.max(0.0),
            height: logical_line_height.max(self.text_line_height()),
        })
    }

    pub(crate) fn flex_info_for_children(&self, _children: &[NodeKey]) -> FlexLayoutInfo {
        let rects = self.visual_line_rects();
        let mut lines = Vec::new();
        let mut line_main_sum = LineSizes::new();
        let mut line_cross_max = LineSizes::new();
        for rect in rects {
            let height = rect.height.max(1.0);
            lines.push(Vec::new());
            line_main_sum.push(rect.width.max(0.0));
            line_cross_max.push(height);
        }
        FlexLayoutInfo {
            lines,
            total_main: line_main_sum.iter().copied().fold(0.0_f32, f32::max),
            total_cross: line_cross_max.iter().sum(),
            line_main_sum,
            line_cross_max,
        }
    }

    pub(crate) fn child_fragment_rects(&self, child_key: NodeKey) -> Vec<Rect> {
        self.child_layout_rects(child_key)
    }

    pub(crate) fn text_pass_staging_input(
        &self,
        opacity: f32,
        fragment_index: u32,
        scale_factor: f32,
    ) -> TextPassPreparedStagingInput {
        let paint_input = self.ifc.text_pass_paint_input_ref();
        // Projections draw their text themselves.
        let without_projections;
        let paint_input = if self.projection_plans.is_empty() {
            paint_input
        } else {
            let spans = self
                .source_segments
                .iter()
                .filter_map(|segment| segment.span);
            let projected: rustc_hash::FxHashSet<_> = spans.map(|span| span.text.1).collect();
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
        inline_ifc_paint_input_to_text_pass_staging_input(
            paint_input,
            opacity,
            fragment_index,
            scale_factor,
        )
    }

    pub(crate) fn selection_rects_for_char_range(&self, range: Range<usize>) -> Vec<Rect> {
        if range.start >= range.end {
            return Vec::new();
        }

        // Segments are in the order of the text, and so are their byte ranges.
        let selected: Vec<(&TextAreaUnifiedIfcSourceSegment, Range<usize>)> = self
            .source_segments
            .iter()
            .filter(|segment| segment.kind == TextAreaUnifiedIfcSourceKind::TextRun)
            .filter_map(|segment| {
                let start = range.start.max(segment.char_range.start);
                let end = range.end.min(segment.char_range.end);
                let byte_at = |char_index: usize| {
                    segment.backing_byte_range.start
                        + byte_offset_for_char_count(
                            self.ifc.backing_text(),
                            segment.backing_byte_range.clone(),
                            char_index - segment.char_range.start,
                        )
                };
                (start < end).then(|| (segment, byte_at(start)..byte_at(end)))
            })
            .collect();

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
                let line = &paint_input.lines[extent.line];
                // Vertical band per line comes from the same geometry the run
                // fragments paint at (line box for Baseline, aligned text box
                // otherwise) — glyph paint y is the baseline, so deriving the
                // band from it drew selections ~an ascent below the text.
                let (y, height) = if self.vertical_align == VerticalAlign::Baseline {
                    (line.y, line.height)
                } else {
                    let (segment, _) = selected[extent.selected];
                    let rects = self.ifc.source_text_line_rects(segment.source);
                    let rect = rects
                        .binary_search_by_key(&line.line_index, |(index, _)| *index)
                        .ok()?;
                    (rects[rect].1.y, rects[rect].1.height)
                };
                Some(Rect {
                    x: extent.left,
                    y,
                    width: extent.right - extent.left,
                    height: height.max(1.0),
                })
            })
            .collect()
    }

    pub(crate) fn preedit_underline_rects(&self) -> Vec<Rect> {
        self.source_segments
            .iter()
            .filter_map(|segment| segment.preedit_backing_byte_range.clone())
            .flat_map(|range| self.underline_rects_for_backing_byte_range(range))
            .collect()
    }

    pub(crate) fn preedit_caret_geometry_for_char(
        &self,
        char_index: usize,
    ) -> Option<TextAreaUnifiedIfcCaretGeometry> {
        let segment = self
            .source_segments
            .iter()
            .find(|segment| self.preedit_caret_char_for_segment(segment) == Some(char_index))?;
        let byte_index = segment.preedit_caret_backing_byte?;
        let mut geometry = self
            .ifc
            .caret_geometry_for_byte(byte_index, InlineIfcCaretAffinity::Downstream)?;
        // Parley's line attribution keys off the cursor y, which misfires
        // when adjacent line bands overlap (line gap < line height) — e.g.
        // a preedit at a wrapped hard-newline tail. Repair from the byte
        // range like the committed-caret stops do.
        if let Some(line_index) =
            self.line_index_for_backing_byte(byte_index, InlineIfcCaretAffinity::Downstream)
        {
            geometry.line_index = line_index;
        }
        Some(self.root_caret_geometry_from_ifc(char_index, &geometry))
    }

    pub(crate) fn caret_geometry_for_char(
        &self,
        char_index: usize,
        affinity: super::caret_map::CaretAffinity,
    ) -> Option<TextAreaUnifiedIfcCaretGeometry> {
        if let Some(geometry) = self.preedit_caret_geometry_for_char(char_index) {
            return Some(geometry);
        }
        let lines = self.visual_caret_lines_ref();
        let mut found: Option<&TextAreaUnifiedIfcCaretStop> = None;
        for line in lines {
            if let Some(stop) = line.stops.iter().find(|stop| stop.char_index == char_index) {
                match affinity {
                    super::caret_map::CaretAffinity::Upstream => {
                        if found.is_none() {
                            found = Some(stop);
                        }
                    }
                    super::caret_map::CaretAffinity::Downstream => {
                        found = Some(stop);
                    }
                }
            }
        }
        found.map(|stop| TextAreaUnifiedIfcCaretGeometry {
            char_index: stop.char_index,
            x: stop.x,
            y_top: stop.y_top,
            height: stop.height,
        })
    }

    #[cfg(test)]
    pub(crate) fn visual_caret_lines(&self) -> Vec<TextAreaUnifiedIfcCaretLine> {
        self.visual_caret_lines_ref().to_vec()
    }

    pub(crate) fn visual_caret_lines_ref(&self) -> &[TextAreaUnifiedIfcCaretLine] {
        self.visual_caret_lines_cache.get_or_init(|| {
            let mut lines = CaretLines::default();
            let consumed_wrap_whitespace = self.ifc.soft_wrap_trailing_whitespace_ranges();
            // Where projections and atoms start and end, in the order of the
            // text.
            let projections: Vec<Range<usize>> = self
                .source_segments
                .iter()
                .filter(|segment| segment.kind.is_in_segment())
                .map(|segment| segment.char_range.clone())
                .collect();
            for segment in self
                .source_segments
                .iter()
                .filter(|segment| !segment.kind.is_box())
            {
                self.push_text_segment_committed_caret_stops(
                    segment,
                    &consumed_wrap_whitespace,
                    &projections,
                    &mut lines,
                );
            }
            self.push_missing_empty_paragraph_caret_stops(&mut lines);
            for segment in self
                .source_segments
                .iter()
                .filter(|segment| segment.kind.is_box())
            {
                self.push_projection_atomic_caret_stops(segment, &mut lines);
            }
            if lines.0.iter().all(Option::is_none) {
                // No text and no box: the caret waits where the text will start.
                push_root_caret_stop(
                    &mut lines,
                    0,
                    TextAreaUnifiedIfcCaretStop {
                        char_index: 0,
                        affinity: super::caret_map::CaretAffinity::Downstream,
                        x: 0.0,
                        y_top: 0.0,
                        height: self.text_line_height(),
                        is_line_head: true,
                        is_line_tail: true,
                    },
                );
            }
            normalize_root_caret_lines(lines)
        })
    }

    /// Parley preserves the vertical gap between consecutive hard line
    /// breaks, but does not emit a shaped line for that empty paragraph.
    /// Add a caret stop in the gap so it remains clickable and reachable by
    /// keyboard navigation.
    fn push_missing_empty_paragraph_caret_stops(&self, lines: &mut CaretLines) {
        let snapshot = self.ifc.text_layout_snapshot_ref();
        for line in snapshot.lines.iter().filter(|line| line.glyphs.is_empty()) {
            if lines.0.get(line.line_index).is_some_and(Option::is_some) {
                continue;
            }
            let first = self
                .source_segments
                .partition_point(|segment| segment.backing_byte_range.start < line.range.start);
            let Some(line_break) = self.source_segments[first..]
                .iter()
                .take_while(|segment| segment.backing_byte_range.start < line.range.end)
                .find(|segment| {
                    segment.kind == TextAreaUnifiedIfcSourceKind::LineBreak
                        && segment.backing_byte_range.end <= line.range.end
                })
            else {
                continue;
            };
            push_root_caret_stop(
                lines,
                line.line_index,
                TextAreaUnifiedIfcCaretStop {
                    char_index: line_break.char_range.start,
                    affinity: super::caret_map::CaretAffinity::Downstream,
                    x: line.x,
                    y_top: line.y,
                    height: line.height.max(1.0),
                    is_line_head: true,
                    is_line_tail: true,
                },
            );
        }
    }

    fn push_text_segment_committed_caret_stops(
        &self,
        segment: &TextAreaUnifiedIfcSourceSegment,
        consumed_wrap_whitespace: &[Range<usize>],
        projections: &[Range<usize>],
        lines: &mut CaretLines,
    ) {
        let span = segment
            .char_range
            .end
            .saturating_sub(segment.char_range.start);
        // Atomic boxes are zero-width slots in the backing text, so a
        // committed run's boundary byte resolves THROUGH the slot to the
        // text on the atomic's far side. The atomic pushes its own head
        // and tail stops from its placement rect; leaking the run's
        // cross-slot geometry onto the shared char index would override
        // them (e.g. the chip-head stop inheriting the chip-tail x). A
        // projection has its own too, at the edges of its box.
        let is_projection = segment.kind == TextAreaUnifiedIfcSourceKind::Projection;
        let atomic_starts_at_end = projections
            .binary_search_by_key(&segment.char_range.end, |range| range.start)
            .is_ok();
        let atomic_ends_at_start = projections
            .binary_search_by_key(&segment.char_range.start, |range| range.end)
            .is_ok();
        let backing_text = self.ifc.backing_text();
        let mut backing_bytes = self.committed_char_bytes(segment);
        for local_char in 0..=span {
            let byte_index = backing_bytes
                .next()
                .unwrap_or(segment.backing_byte_range.end);
            // What follows a hard line break is on the next line only.
            let starts_paragraph = backing_text[..byte_index].ends_with('\n');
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
                if starts_paragraph && affinity == InlineIfcCaretAffinity::Upstream {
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
                    .line_index_for_backing_byte(byte_index, affinity)
                    .unwrap_or(line_index);
                let Some((y_top, height)) = self.caret_line_top_height(line_index) else {
                    continue;
                };
                let x = if is_projection && (local_char == 0 || local_char == span) {
                    self.projection_edge(segment.child_key, line_index, x)
                } else {
                    x
                };
                push_root_caret_stop(
                    lines,
                    line_index,
                    TextAreaUnifiedIfcCaretStop {
                        char_index: segment.char_range.start + local_char,
                        affinity: caret_affinity_from_ifc(affinity),
                        x,
                        y_top,
                        height,
                        is_line_head: false,
                        is_line_tail: false,
                    },
                );
            }
        }
    }

    /// The edge of a projection's box on a line that is next to `x`, where its
    /// text starts or ends.
    fn projection_edge(&self, child_key: NodeKey, line_index: usize, x: f32) -> f32 {
        self.projection_boxes(child_key)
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

    fn caret_line_rects_for_segment(&self, segment: &TextAreaUnifiedIfcSourceSegment) -> Vec<Rect> {
        // The text goes on from line to line.
        let lines = self.visual_caret_lines_ref();
        let first = lines.partition_point(|line| line.last_char < segment.char_range.start);
        lines[first..]
            .iter()
            .take_while(|line| line.first_char <= segment.char_range.end)
            .filter_map(|line| {
                let (left, right) = line
                    .stops
                    .iter()
                    .filter(|stop| {
                        segment.char_range.start <= stop.char_index
                            && stop.char_index <= segment.char_range.end
                    })
                    .fold(None, |extent: Option<(f32, f32)>, stop| {
                        let (left, right) = extent.unwrap_or((stop.x, stop.x));
                        Some((left.min(stop.x), right.max(stop.x)))
                    })?;
                Some(Rect {
                    x: left,
                    y: line.y_top,
                    width: right - left,
                    height: (line.y_bottom - line.y_top).max(1.0),
                })
            })
            .collect()
    }

    fn line_index_for_backing_byte(
        &self,
        byte_index: usize,
        affinity: InlineIfcCaretAffinity,
    ) -> Option<usize> {
        // Lines may share a boundary. One that only has boxes has no bytes,
        // and is not in the order of the others.
        let lines = self.text_lines_cache.get_or_init(|| {
            let lines = &self.ifc.text_layout_snapshot_ref().lines;
            lines
                .iter()
                .filter(|line| line.range.start <= line.range.end)
                .map(|line| (line.range.clone(), line.line_index))
                .collect()
        });
        let starts_at = || {
            let index = lines.partition_point(|(range, _)| range.start < byte_index);
            lines
                .get(index)
                .filter(|(range, _)| range.start == byte_index)
        };
        let ends_at = || {
            let index = lines.partition_point(|(range, _)| range.end <= byte_index);
            lines[..index]
                .last()
                .filter(|(range, _)| range.end == byte_index)
        };
        let holds = || {
            let index = lines.partition_point(|(range, _)| range.start < byte_index);
            lines[..index]
                .last()
                .filter(|(range, _)| byte_index < range.end)
        };
        match affinity {
            InlineIfcCaretAffinity::Downstream => starts_at().or_else(holds).or_else(ends_at),
            InlineIfcCaretAffinity::Upstream => ends_at().or_else(holds).or_else(starts_at),
        }
        .map(|(_, line_index)| *line_index)
    }

    fn caret_line_top_height(&self, line_index: usize) -> Option<(f32, f32)> {
        let snapshot = self.ifc.text_layout_snapshot_ref();
        let line = snapshot.lines.get(line_index)?;
        Some((line.y, line.height.max(1.0)))
    }

    /// The backing byte of each char of a segment and of its end, leaving out
    /// what is being composed in it.
    fn committed_char_bytes(
        &self,
        segment: &TextAreaUnifiedIfcSourceSegment,
    ) -> impl Iterator<Item = usize> + '_ {
        let bytes = segment.backing_byte_range.clone();
        let preedit = segment
            .preedit_backing_byte_range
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

    fn root_caret_geometry_from_ifc(
        &self,
        char_index: usize,
        geometry: &InlineIfcCaretGeometry,
    ) -> TextAreaUnifiedIfcCaretGeometry {
        let (y_top, height) = self
            .caret_line_top_height(geometry.line_index)
            .unwrap_or((geometry.y, geometry.height));
        TextAreaUnifiedIfcCaretGeometry {
            char_index,
            x: geometry.x,
            y_top,
            height,
        }
    }

    fn push_projection_atomic_caret_stops(
        &self,
        segment: &TextAreaUnifiedIfcSourceSegment,
        lines: &mut CaretLines,
    ) {
        let atomic_package = self.aligned_atomic_box_placement_package(segment.source);
        let Some(atomic) = atomic_package.placements.first() else {
            return;
        };
        let span = segment
            .char_range
            .end
            .saturating_sub(segment.char_range.start);
        for local in 0..=span {
            // The caret never goes inside an atom.
            if segment.kind == TextAreaUnifiedIfcSourceKind::Atom && local % span.max(1) != 0 {
                continue;
            }
            let fraction = if span == 0 {
                0.0
            } else {
                (local as f32 / span as f32).clamp(0.0, 1.0)
            };
            let affinity = if local == 0 {
                super::caret_map::CaretAffinity::Downstream
            } else {
                super::caret_map::CaretAffinity::Upstream
            };
            push_root_caret_stop(
                lines,
                atomic.line_index,
                TextAreaUnifiedIfcCaretStop {
                    char_index: segment.char_range.start + local,
                    affinity,
                    x: atomic.rect.x + atomic.rect.width * fraction,
                    y_top: atomic.rect.y,
                    height: atomic.rect.height.max(1.0),
                    is_line_head: local == 0,
                    is_line_tail: local == span,
                },
            );
        }
    }

    fn preedit_caret_char_for_segment(
        &self,
        segment: &TextAreaUnifiedIfcSourceSegment,
    ) -> Option<usize> {
        let preedit_range = segment.preedit_backing_byte_range.clone()?;
        let before = self.backing_char_count(segment.backing_byte_range.start..preedit_range.start);
        Some(segment.char_range.start + before)
    }

    fn root_char_for_backing_byte(
        &self,
        segment: &TextAreaUnifiedIfcSourceSegment,
        byte_index: usize,
    ) -> usize {
        let byte_index = byte_index.clamp(
            segment.backing_byte_range.start,
            segment.backing_byte_range.end,
        );
        if let Some(preedit_range) = segment.preedit_backing_byte_range.as_ref() {
            if byte_index <= preedit_range.start {
                return segment.char_range.start
                    + self.backing_char_count(segment.backing_byte_range.start..byte_index);
            }
            let before =
                self.backing_char_count(segment.backing_byte_range.start..preedit_range.start);
            if byte_index <= preedit_range.end {
                return segment.char_range.start + before;
            }
            let after = self.backing_char_count(preedit_range.end..byte_index);
            return (segment.char_range.start + before + after).min(segment.char_range.end);
        }
        (segment.char_range.start
            + self.backing_char_count(segment.backing_byte_range.start..byte_index))
        .min(segment.char_range.end)
    }

    fn backing_char_count(&self, range: Range<usize>) -> usize {
        self.ifc.backing_text()[range].chars().count()
    }

    fn underline_rects_for_backing_byte_range(&self, range: Range<usize>) -> Vec<Rect> {
        if range.start >= range.end {
            return Vec::new();
        }

        let paint_input = self.ifc.text_pass_paint_input_ref();
        let text_height = self.text_line_height();
        let text_baseline = self.inline_baseline_for_line_height(text_height);
        // Left, right and baseline of what is underlined on each line. Glyphs
        // come line by line.
        let mut extents: Vec<(u32, f32, f32, f32)> = Vec::new();
        for glyph in paint_input.glyphs.iter().filter(|glyph| {
            (glyph.cluster_start as usize) < range.end && glyph.cluster_end as usize > range.start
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
        extents
            .into_iter()
            .filter(|(_, left, right, _)| right > left)
            .map(|(_, left, right, baseline)| Rect {
                x: left,
                // Follow the already-aligned glyph baseline, including tall
                // projection lines, rather than applying alignment again.
                y: baseline + (text_height - text_baseline) - 1.0,
                width: (right - left).max(1.0),
                height: 1.0,
            })
            .collect()
    }

    fn aligned_atomic_box_placement_package(
        &self,
        source: InlineIfcSourceId,
    ) -> InlineIfcAtomicBoxPlacementPackage {
        let mut package = self.ifc.atomic_box_placement_package(source);
        let snapshot = self.ifc.text_layout_snapshot_ref();
        for placement in &mut package.placements {
            let Some(line) = snapshot.lines.get(placement.line_index) else {
                continue;
            };
            let item_height = placement.rect.height.max(0.0);
            let align_offset = baseline_cross_offset(
                line.baseline,
                line.height,
                placement.measurement.baseline(),
                item_height,
                self.vertical_align,
            );
            placement.rect.y = line.y + align_offset;
        }
        package
    }

    fn text_line_height(&self) -> f32 {
        let style = &self.default_style;
        (style.font_size.max(1.0) * style.line_height.max(0.8)).max(1.0)
    }

    fn inline_baseline_for_line_height(&self, height: f32) -> f32 {
        let style = &self.default_style;
        let font_size = style.font_size.max(1.0);
        let leading = (height.max(font_size) - font_size).max(0.0);
        (font_size * 0.8779297 + leading / 2.0).max(0.0)
    }

    fn line_rects_for_backing_range(&self, range: Range<usize>) -> Vec<Rect> {
        let snapshot = self.ifc.text_layout_snapshot_ref();
        snapshot
            .lines
            .iter()
            .filter(|line| {
                let overlaps = line.range.start < range.end && range.start < line.range.end;
                let boundary = range.start == range.end
                    && line.range.start <= range.start
                    && range.start <= line.range.end;
                overlaps || boundary
            })
            .map(|line| Rect {
                x: line.x,
                y: line.y,
                width: line.width,
                height: line.height,
            })
            .collect()
    }

    fn expand_tall_text_rects(&self, rects: Vec<Rect>) -> Vec<Rect> {
        let line_height = self.text_line_height();
        if line_height <= 0.0 {
            return rects;
        }
        let mut out = Vec::new();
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

fn byte_offset_for_char_count(backing_text: &str, range: Range<usize>, char_count: usize) -> usize {
    let slice = &backing_text[range.clone()];
    slice
        .char_indices()
        .nth(char_count)
        .map(|(offset, _)| offset)
        .unwrap_or(range.end - range.start)
}

impl TextArea {
    #[cfg(test)]
    pub(crate) fn unified_inline_ifc_root_package(
        &self,
        arena: &NodeArena,
    ) -> Option<TextAreaUnifiedIfcRootPackage> {
        self.build_unified_inline_ifc_root_source(arena)
            .map(|source| source.into_package(arena))
    }

    pub(crate) fn bump_unified_ifc_source_revision(&self) {
        self.unified_ifc_source_revision
            .set(self.unified_ifc_source_revision.get().wrapping_add(1));
    }

    /// O(1)-ish check that the cached package still describes the current
    /// inputs: content/structure changes bump the source revision, and
    /// everything else that feeds `build_unified_inline_ifc_root_source`
    /// is compared directly. Rebuilding the source per call cloned every
    /// run's text and hashed the whole backing string — per frame, per
    /// query — which dominated drag frames on editor-sized content.
    fn unified_ifc_cache_entry_is_current(
        &self,
        entry: &TextAreaUnifiedIfcRootCacheEntry,
        arena: &NodeArena,
    ) -> bool {
        entry.source_revision == self.unified_ifc_source_revision.get()
            && entry.children_snapshot == self.children
            && entry.key.vertical_align == self.vertical_align
            && entry.key.allow_wrap == self.auto_wrap
            && entry.key.ime_preedit_cursor == self.ime_preedit_cursor
            && entry.package.width_constraint == self.current_unified_ifc_width_constraint()
            && self.unified_ifc_style_matches(&entry.style_probe)
            // Projection segments receive char_range updates straight from
            // fiber prop application (segment.rs), bypassing every TextArea
            // choke point that bumps the source revision — compare the live
            // ranges against the ones the package was built from, or a
            // caret next to a chip keeps resolving against stale ranges.
            && entry
                .package
                .source_segments
                .iter()
                .filter(|segment| segment.kind.is_in_segment())
                .all(|segment| {
                    arena.get(segment.child_key).is_some_and(|node| {
                        node.element
                            .as_any()
                            .downcast_ref::<TextAreaProjectionSegment>()
                            .is_some_and(|projection| {
                                projection.char_range() == segment.char_range
                            })
                    })
                })
    }

    fn unified_ifc_style_matches(&self, style: &InlineIfcStyle) -> bool {
        style.font_size == self.font_size
            && style.line_height == self.line_height
            && style.font_weight == self.font_weight
            && style.font_variant == self.font_variant
            && style.brush == self.color.to_rgba_u8()
            && style.font_families.as_ref() == self.font_families.as_slice()
    }

    fn current_unified_ifc_width_constraint(&self) -> Option<f32> {
        if self.auto_wrap {
            let width = if self.viewport_size.width > 0.0 {
                self.viewport_size.width
            } else {
                self.layout_state.layout_size.width
            }
            .max(1.0);
            Some(width)
        } else {
            None
        }
    }

    /// True when the cached unified package is valid for the current
    /// inputs without rebuilding the source (see
    /// `unified_ifc_cache_entry_is_current`).
    pub(crate) fn unified_ifc_package_cache_is_current(&self, arena: &NodeArena) -> bool {
        self.unified_inline_ifc_root_cache
            .borrow()
            .entry
            .as_ref()
            .is_some_and(|entry| self.unified_ifc_cache_entry_is_current(entry, arena))
    }

    /// Borrow the unified package only when the already-installed cache entry
    /// is current. Unlike [`Self::unified_inline_ifc_render_package`], this is
    /// a paint-read API: it never rebuilds source data, shapes text, or updates
    /// cache validity state.
    pub(crate) fn strictly_current_unified_inline_ifc_render_package(
        &self,
        arena: &NodeArena,
    ) -> Option<Ref<'_, TextAreaUnifiedIfcRootPackage>> {
        let cache = self.unified_inline_ifc_root_cache.borrow();
        let is_current = cache
            .entry
            .as_ref()
            .is_some_and(|entry| self.unified_ifc_cache_entry_is_current(entry, arena));
        if !is_current {
            return None;
        }
        Ref::filter_map(cache, |cache| {
            cache.entry.as_ref().map(|entry| &entry.package)
        })
        .ok()
    }

    fn cached_unified_inline_ifc_root_package(
        &self,
        arena: &NodeArena,
    ) -> Option<Ref<'_, TextAreaUnifiedIfcRootPackage>> {
        let is_current = self
            .unified_inline_ifc_root_cache
            .borrow()
            .entry
            .as_ref()
            .is_some_and(|entry| self.unified_ifc_cache_entry_is_current(entry, arena));
        if !is_current {
            let source = self.build_unified_inline_ifc_root_source(arena)?;
            let needs_update = self
                .unified_inline_ifc_root_cache
                .borrow()
                .entry
                .as_ref()
                .is_none_or(|entry| {
                    entry.key != source.key
                        || entry.package.source_segments != source.source_segments
                });
            let mut cache = self.unified_inline_ifc_root_cache.borrow_mut();
            if needs_update {
                let style_probe = source.input.default_style.clone();
                cache.entry = Some(Box::new(TextAreaUnifiedIfcRootCacheEntry {
                    key: source.key.clone(),
                    source_revision: self.unified_ifc_source_revision.get(),
                    children_snapshot: self.children.clone(),
                    style_probe,
                    package: source.into_package(arena),
                }));
                #[cfg(test)]
                {
                    cache.build_count += 1;
                }
            } else if let Some(entry) = cache.entry.as_mut() {
                // Same shaped inputs reached through a changed scalar
                // (e.g. width restored): refresh the validity state so
                // the fast check passes again.
                entry.source_revision = self.unified_ifc_source_revision.get();
                entry.children_snapshot = self.children.clone();
                entry.style_probe = source.input.default_style.clone();
            }
        }

        Ref::filter_map(self.unified_inline_ifc_root_cache.borrow(), |cache| {
            cache.entry.as_ref().map(|entry| &entry.package)
        })
        .ok()
    }

    fn build_unified_inline_ifc_root_source(
        &self,
        arena: &NodeArena,
    ) -> Option<TextAreaUnifiedIfcRootSource> {
        if self.children.is_empty() {
            return None;
        }

        let style = InlineIfcStyle {
            font_size: self.font_size,
            line_height: self.line_height,
            font_weight: self.font_weight,
            font_variant: self.font_variant,
            brush: self.color.to_rgba_u8(),
            font_families: Arc::from(self.font_families.as_slice()),
            vertical_align: self.vertical_align,
        };
        let width_constraint = if self.auto_wrap {
            let width = if self.viewport_size.width > 0.0 {
                self.viewport_size.width
            } else {
                self.layout_state.layout_size.width
            }
            .max(1.0);
            Some(width)
        } else {
            None
        };

        let mut items = Vec::new();
        let mut source_segments = Vec::new();
        let mut atomic_sources = Vec::new();
        let mut backing_byte_cursor = 0usize;
        let mut projection_boxes = InlineIfcElementPackageDistributionInput::new();

        for (index, &child_key) in self.children.iter().enumerate() {
            if let Some(span) = self.projection_span(arena, index)
                && let Some((item, segment)) = self.projection_source(
                    arena,
                    child_key,
                    span,
                    backing_byte_cursor,
                    &mut projection_boxes,
                )
            {
                backing_byte_cursor = segment.backing_byte_range.end;
                source_segments.push(segment);
                items.push(item);
                continue;
            }
            let child_item = arena
                .with_element_taken_ref(child_key, |child, arena| {
                    let source = InlineIfcSourceId(child.stable_id());
                    if let Some(run) = child.as_any().downcast_ref::<TextAreaTextRun>() {
                        let start = backing_byte_cursor;
                        let effective_text = run.effective_text();
                        let preedit_backing_byte_range =
                            run.effective_preedit_backing_byte_range(start);
                        let preedit_caret_backing_byte =
                            run.effective_preedit_caret_backing_byte(start);
                        backing_byte_cursor += effective_text.len();
                        let end = backing_byte_cursor;
                        source_segments.push(TextAreaUnifiedIfcSourceSegment {
                            child_key,
                            source,
                            kind: TextAreaUnifiedIfcSourceKind::TextRun,
                            char_range: run.char_range.clone(),
                            backing_byte_range: start..end,
                            preedit_backing_byte_range,
                            preedit_caret_backing_byte,
                            span: None,
                        });
                        let mut style = style.clone();
                        if run.is_placeholder {
                            style.brush = self.placeholder_color.to_rgba_u8();
                        }
                        return Some(InlineIfcItem::TextSpan {
                            source,
                            text: effective_text.into_owned(),
                            style: Some(style),
                        });
                    }

                    if let Some(line_break) = child.as_any().downcast_ref::<TextAreaLineBreak>() {
                        let start = backing_byte_cursor;
                        backing_byte_cursor += "\n".len();
                        let end = backing_byte_cursor;
                        source_segments.push(TextAreaUnifiedIfcSourceSegment {
                            child_key,
                            source,
                            kind: TextAreaUnifiedIfcSourceKind::LineBreak,
                            char_range: line_break.char_range.clone(),
                            backing_byte_range: start..end,
                            preedit_backing_byte_range: None,
                            preedit_caret_backing_byte: None,
                            span: None,
                        });
                        return Some(InlineIfcItem::TextSpan {
                            source,
                            text: "\n".to_string(),
                            style: Some(style.clone()),
                        });
                    }

                    if let Some(projection) =
                        child.as_any().downcast_ref::<TextAreaProjectionSegment>()
                    {
                        let snapshot = child.box_model_snapshot();
                        let measurement = InlineIfcMeasuredAtomicBox::new(
                            InlineIfcSize::new(snapshot.width, snapshot.height),
                            InlineIfcAtomicMeasureConstraints::new(width_constraint),
                        )
                        .with_align(match self.vertical_align {
                            VerticalAlign::Baseline => {
                                InlineIfcAtomicAlign::Baseline(child.first_baseline(arena))
                            }
                            _ => InlineIfcAtomicAlign::Line,
                        });
                        source_segments.push(TextAreaUnifiedIfcSourceSegment {
                            child_key,
                            source,
                            kind: match self.child_slots.get(index) {
                                Some(ChildSlot::Atom(_)) => TextAreaUnifiedIfcSourceKind::Atom,
                                _ => TextAreaUnifiedIfcSourceKind::ProjectionBox,
                            },
                            char_range: projection.char_range(),
                            backing_byte_range: backing_byte_cursor..backing_byte_cursor,
                            preedit_backing_byte_range: None,
                            preedit_caret_backing_byte: None,
                            span: None,
                        });
                        atomic_sources.push(source);
                        return Some(InlineIfcItem::AtomicInlineBox {
                            source,
                            measurement,
                        });
                    }

                    None
                })
                .flatten();

            if let Some(item) = child_item {
                items.push(item);
            }
        }

        if items.is_empty() {
            return None;
        }

        let mut input = InlineIfcInput::new(items);
        input.default_style = style;
        if let Some(width_constraint) = width_constraint {
            input = input.with_max_width(width_constraint);
        }
        let layout_options = InlineIfcLayoutOptions::new(width_constraint, self.auto_wrap);
        let key = TextAreaUnifiedIfcRootCacheKey {
            ifc: input.cache_key_with_layout_options(layout_options),
            ime_preedit_cursor: self.ime_preedit_cursor,
            vertical_align: self.vertical_align,
            allow_wrap: self.auto_wrap,
            projection_boxes,
        };
        Some(TextAreaUnifiedIfcRootSource {
            key,
            input,
            layout_options,
            source_segments,
            atomic_sources,
            width_constraint,
            allow_wrap: self.auto_wrap,
            vertical_align: self.vertical_align,
        })
    }

    /// The nodes of the projection that is the child at `index`, if its text
    /// breaks with the text around it. As with any inline element, a size or a
    /// layout of its own makes it one box in the line instead.
    fn projection_span(&self, arena: &NodeArena, index: usize) -> Option<TextAreaProjectionSpan> {
        let Some(ChildSlot::Projection(_)) = self.child_slots.get(index) else {
            return None;
        };
        let &child_key = self.children.get(index)?;
        let &frame_key = arena.children_of(child_key).first()?;
        let text_key = projection_text(arena, child_key)?;
        let frame = arena.get(frame_key)?;
        let text = arena.get(text_key)?;
        let element = frame.element.as_any().downcast_ref::<Element>()?;
        let breaks = element.is_fragmentable_inline_element()
            && !element.is_absolute_positioned_for_hit_test()
            && text.element.as_any().is::<Text>();
        breaks.then(|| {
            let source =
                |key, element: &dyn ElementTrait| (key, element_inline_ifc_source_id(key, element));
            TextAreaProjectionSpan {
                frame: source(frame_key, frame.element.as_ref()),
                text: source(text_key, text.element.as_ref()),
            }
        })
    }

    /// The text of a projection in its frame, `start` bytes into the package.
    fn projection_source(
        &self,
        arena: &NodeArena,
        child_key: NodeKey,
        span: TextAreaProjectionSpan,
        start: usize,
        boxes: &mut InlineIfcElementPackageDistributionInput,
    ) -> Option<(InlineIfcItem, TextAreaUnifiedIfcSourceSegment)> {
        let child = arena.get(child_key)?;
        let segment = child
            .element
            .as_any()
            .downcast_ref::<TextAreaProjectionSegment>()?;
        let (frame_key, frame_source) = span.frame;
        let (text_key, text_source) = span.text;
        let frame = arena.get(frame_key)?;
        let frame = frame.element.as_any().downcast_ref::<Element>()?;
        let text = arena.get(text_key)?;
        let text = text.element.as_any().downcast_ref::<Text>()?;

        let char_range = segment.char_range();
        // The text already holds what is composed in it.
        let content = text.content();
        let preedit = (!self.ime_preedit.is_empty() && char_range.contains(&self.cursor_char))
            .then(|| byte_index_at_char(content, self.cursor_char - char_range.start))
            .filter(|&at| content[at..].starts_with(&self.ime_preedit))
            .map(|at| start + at);
        let decoration = frame.inline_ifc_decoration_package_source(frame_source);
        let edge_insets = [decoration.slice_insets.left, decoration.slice_insets.right];
        boxes.decoration_sources.push(decoration);

        let item = InlineIfcItem::Span {
            source: frame_source,
            style: Some(frame.inline_ifc_style_metadata()),
            children: vec![InlineIfcItem::TextSpan {
                source: text_source,
                text: content.to_string(),
                style: Some(inline_ifc_style_from_text_metadata(
                    text.inline_ifc_text_style_metadata(),
                )),
            }],
            edge_insets,
        };
        let segment = TextAreaUnifiedIfcSourceSegment {
            child_key,
            source: InlineIfcSourceId(child.element.stable_id()),
            kind: TextAreaUnifiedIfcSourceKind::Projection,
            char_range,
            backing_byte_range: start..start + content.len(),
            preedit_backing_byte_range: preedit.map(|at| at..at + self.ime_preedit.len()),
            preedit_caret_backing_byte: preedit.map(|at| {
                at + preedit_caret_byte_offset(&self.ime_preedit, self.ime_preedit_cursor)
            }),
            span: Some(span),
        };
        Some((item, segment))
    }

    /// Prepares a projection for the package to lay out, or for a layout of
    /// its own if `span` is `None`. Returns whether it is still what the
    /// package was built from.
    fn measure_projection_span(
        arena: &mut NodeArena,
        child_key: NodeKey,
        span: Option<TextAreaProjectionSpan>,
        constraints: LayoutConstraints,
    ) -> bool {
        let Some(&frame_key) = arena.children_of(child_key).first() else {
            return true;
        };
        let owned = arena.get(frame_key).is_some_and(|frame| {
            let frame = frame.element.as_any().downcast_ref::<Element>();
            frame.is_some_and(Element::is_inline_ifc_owned)
        });
        let Some(span) = span else {
            if owned {
                clear_inline_ifc_node_install(arena, frame_key);
                if let Some(text_key) = projection_text(arena, child_key) {
                    clear_inline_ifc_node_install(arena, text_key);
                }
            }
            return !owned;
        };
        let mut is_same = owned;
        for key in [child_key, span.frame.0, span.text.0] {
            arena.with_element_taken(key, |node, _| {
                let is_dirty = node.local_dirty_flags().intersects(DirtyPassMask::LAYOUT);
                is_same &= !is_dirty;
                if let Some(frame) = node.as_any_mut().downcast_mut::<Element>() {
                    let insets = |frame: &Element| {
                        let source = frame.inline_ifc_decoration_package_source(span.frame.1);
                        source.slice_insets
                    };
                    let before = insets(frame);
                    frame.measure_as_inline_ifc_span(constraints);
                    is_same &= insets(frame) == before;
                } else if is_dirty {
                    node.clear_local_dirty_flags(DirtyPassMask::LAYOUT);
                }
            });
        }
        is_same
    }

    pub(crate) fn measure_unified_inline_ifc_atomic_children(
        &self,
        constraints: LayoutConstraints,
        arena: &mut NodeArena,
    ) {
        let child_keys = self.children.clone();
        let mut any_resized = false;
        for (index, child_key) in child_keys.into_iter().enumerate() {
            if let Some(ChildSlot::Projection(_)) = self.child_slots.get(index) {
                let span = self.projection_span(arena, index);
                any_resized |= !Self::measure_projection_span(arena, child_key, span, constraints);
                if span.is_some() {
                    continue;
                }
            }
            arena.with_element_taken(child_key, |child, arena| {
                if child
                    .as_any()
                    .downcast_ref::<TextAreaProjectionSegment>()
                    .is_none()
                {
                    return;
                }
                let shape = |child: &dyn ElementTrait, arena: &NodeArena| {
                    let snapshot = child.box_model_snapshot();
                    let baseline = child.first_baseline(arena);
                    (snapshot.width, snapshot.height, baseline)
                };
                let before = shape(child.as_ref(), arena);
                child.measure(
                    LayoutConstraints {
                        max_width: constraints.max_width.max(0.0),
                        max_height: constraints.max_height.max(0.0),
                        viewport_width: constraints.viewport_width,
                        viewport_height: constraints.viewport_height,
                        percent_base_width: constraints.percent_base_width,
                        percent_base_height: constraints.percent_base_height,
                    },
                    arena,
                );
                any_resized |= before != shape(child.as_ref(), arena);
            });
        }
        if any_resized {
            // The size and baseline of an atomic box feed the unified IFC source,
            // as the text and the insets of a projection do; invalidate the revision fast path so the package rebuilds.
            self.bump_unified_ifc_source_revision();
        }
    }

    pub(crate) fn clear_generated_text_children_layout_dirty(&self, arena: &mut NodeArena) {
        let child_keys = self.children.clone();
        for child_key in child_keys {
            arena.with_element_taken(child_key, |child, _arena| {
                if child.as_any().downcast_ref::<TextAreaTextRun>().is_none()
                    && child.as_any().downcast_ref::<TextAreaLineBreak>().is_none()
                {
                    return;
                }
                // The unified pass is these children's measure: clear
                // their local LAYOUT dirt like Element::measure would,
                // or the TextArea's subtree aggregate stays LAYOUT-dirty
                // forever and the clean measure fast path never engages.
                if let Some(run) = child.as_any_mut().downcast_mut::<TextAreaTextRun>() {
                    run.dirty_flags = run.dirty_flags.without(DirtyFlags::LAYOUT);
                } else if let Some(line_break) =
                    child.as_any_mut().downcast_mut::<TextAreaLineBreak>()
                {
                    line_break.dirty_flags = line_break.dirty_flags.without(DirtyFlags::LAYOUT);
                }
            });
        }
    }

    pub(crate) fn apply_unified_inline_ifc_child_placements(
        &self,
        arena: &mut NodeArena,
        placement: LayoutPlacement,
    ) -> bool {
        let Some(package) = self.cached_unified_inline_ifc_root_package(arena) else {
            return false;
        };

        let origin_x = self.layout_state.layout_position.x - self.scroll_x;
        let origin_y = self.layout_state.layout_position.y - self.scroll_y;

        // Same shaped package applied at the same origin: every child's
        // installed geometry is already correct. A pure move only shifts
        // absolute coordinates, so delta-shift text runs and line breaks
        // in place instead of recomputing per-child fragment rects.
        // Projection atomic boxes still go through child.place so their
        // own placement gate decides.
        let revision = self.unified_ifc_source_revision.get();
        if let Some((last_x, last_y, last_revision)) = self.last_unified_apply.get() {
            if last_revision == revision {
                let dx = origin_x - last_x;
                let dy = origin_y - last_y;
                let moved = dx != 0.0 || dy != 0.0;
                let has_atomic = package
                    .source_segments
                    .iter()
                    .any(|segment| segment.kind.is_box());
                for (&child_key, plan) in &package.projection_plans {
                    let change =
                        if arena.subtree_dirty_intersects(child_key, DirtyPassMask::PLACEMENT) {
                            NodeChange::Mutation
                        } else if moved {
                            NodeChange::Translation
                        } else {
                            continue;
                        };
                    install_projection(arena, child_key, plan, [origin_x, origin_y], change);
                }
                if !moved && !has_atomic {
                    return true;
                }
                let atomic_rects: Vec<(NodeKey, Rect)> = if has_atomic {
                    package
                        .source_segments
                        .iter()
                        .filter(|segment| segment.kind.is_box())
                        .filter_map(|segment| {
                            package
                                .child_fragment_rects(segment.child_key)
                                .first()
                                .map(|rect| (segment.child_key, *rect))
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let shift_keys: Vec<(NodeKey, TextAreaUnifiedIfcSourceKind)> = package
                    .source_segments
                    .iter()
                    .filter(|segment| !segment.kind.is_box())
                    .map(|segment| (segment.child_key, segment.kind))
                    .collect();
                drop(package);
                if moved {
                    for (child_key, kind) in shift_keys {
                        arena.with_element_taken(child_key, |child, _arena| match kind {
                            TextAreaUnifiedIfcSourceKind::TextRun => {
                                if let Some(run) =
                                    child.as_any_mut().downcast_mut::<TextAreaTextRun>()
                                {
                                    shift_layout_state_and_fragments(
                                        &mut run.layout_state,
                                        &mut run.inline_paint_fragments,
                                        dx,
                                        dy,
                                    );
                                }
                            }
                            TextAreaUnifiedIfcSourceKind::LineBreak => {
                                if let Some(line_break) =
                                    child.as_any_mut().downcast_mut::<TextAreaLineBreak>()
                                {
                                    let mut fragments = Vec::new();
                                    shift_layout_state_and_fragments(
                                        &mut line_break.layout_state,
                                        &mut fragments,
                                        dx,
                                        dy,
                                    );
                                    for fragment in line_break.caret_fragments.iter_mut().flatten()
                                    {
                                        fragment.x += dx;
                                        fragment.y += dy;
                                    }
                                }
                            }
                            TextAreaUnifiedIfcSourceKind::Projection
                            | TextAreaUnifiedIfcSourceKind::ProjectionBox
                            | TextAreaUnifiedIfcSourceKind::Atom => {}
                        });
                    }
                }
                for (child_key, rect) in atomic_rects {
                    arena.with_element_taken(child_key, |child, arena| {
                        child.set_layout_offset(rect.x, rect.y);
                        child.place(
                            LayoutPlacement {
                                parent_x: origin_x,
                                parent_y: origin_y,
                                visual_offset_x: 0.0,
                                visual_offset_y: 0.0,
                                available_width: rect.width.max(1.0),
                                available_height: rect.height.max(1.0),
                                viewport_width: placement.viewport_width,
                                viewport_height: placement.viewport_height,
                                percent_base_width: placement.percent_base_width,
                                percent_base_height: placement.percent_base_height,
                            },
                            arena,
                        );
                    });
                }
                self.last_unified_apply
                    .set(Some((origin_x, origin_y, revision)));
                return true;
            }
        }
        let mut applied = false;
        for segment in &package.source_segments {
            if segment.span.is_some() {
                let plan = package.projection_plan(segment.child_key);
                install_projection(
                    arena,
                    segment.child_key,
                    plan,
                    [origin_x, origin_y],
                    NodeChange::Mutation,
                );
                applied = true;
                continue;
            }
            let rects = package.child_fragment_rects(segment.child_key);
            if rects.is_empty() {
                continue;
            }
            arena.with_element_taken(segment.child_key, |child, arena| match segment.kind {
                TextAreaUnifiedIfcSourceKind::TextRun => {
                    if let Some(run) = child.as_any_mut().downcast_mut::<TextAreaTextRun>() {
                        apply_root_rects_to_layout_state(
                            &mut run.layout_state,
                            &mut run.inline_paint_fragments,
                            origin_x,
                            origin_y,
                            &rects,
                            true,
                        );
                        run.dirty_flags = run.dirty_flags.without(
                            DirtyFlags::PLACE
                                .union(DirtyFlags::BOX_MODEL)
                                .union(DirtyFlags::HIT_TEST),
                        );
                    }
                }
                TextAreaUnifiedIfcSourceKind::LineBreak => {
                    if let Some(line_break) = child.as_any_mut().downcast_mut::<TextAreaLineBreak>()
                    {
                        let mut paint_fragments = Vec::new();
                        apply_root_rects_to_layout_state(
                            &mut line_break.layout_state,
                            &mut paint_fragments,
                            origin_x,
                            origin_y,
                            &rects,
                            false,
                        );
                        line_break.caret_fragments = [
                            paint_fragments.first().copied(),
                            paint_fragments.last().copied(),
                        ];
                        line_break.dirty_flags = line_break.dirty_flags.without(
                            DirtyFlags::PLACE
                                .union(DirtyFlags::BOX_MODEL)
                                .union(DirtyFlags::HIT_TEST),
                        );
                    }
                }
                // Installed above.
                TextAreaUnifiedIfcSourceKind::Projection => {}
                TextAreaUnifiedIfcSourceKind::ProjectionBox
                | TextAreaUnifiedIfcSourceKind::Atom => {
                    let rect = rects[0];
                    child.set_layout_offset(rect.x, rect.y);
                    child.place(
                        LayoutPlacement {
                            parent_x: origin_x,
                            parent_y: origin_y,
                            visual_offset_x: 0.0,
                            visual_offset_y: 0.0,
                            available_width: rect.width.max(1.0),
                            available_height: rect.height.max(1.0),
                            viewport_width: placement.viewport_width,
                            viewport_height: placement.viewport_height,
                            percent_base_width: placement.percent_base_width,
                            percent_base_height: placement.percent_base_height,
                        },
                        arena,
                    );
                }
            });
            applied = true;
        }
        if applied {
            self.last_unified_apply
                .set(Some((origin_x, origin_y, revision)));
        }
        applied
    }

    pub(crate) fn unified_inline_ifc_render_package(
        &self,
        arena: &NodeArena,
    ) -> Option<Ref<'_, TextAreaUnifiedIfcRootPackage>> {
        self.cached_unified_inline_ifc_root_package(arena)
    }

    #[cfg(test)]
    pub(crate) fn unified_inline_ifc_root_cache_build_count(&self) -> usize {
        self.unified_inline_ifc_root_cache.borrow().build_count
    }

    #[cfg(test)]
    pub(crate) fn tamper_cached_unified_segment_char_range_for_test(
        &self,
        index: usize,
        range: Range<usize>,
    ) {
        if let Some(segment) = self
            .unified_inline_ifc_root_cache
            .borrow_mut()
            .entry
            .as_mut()
            .and_then(|entry| entry.package.source_segments.get_mut(index))
        {
            segment.char_range = range;
        }
    }

    #[cfg(test)]
    pub(crate) fn tamper_cached_unified_segment_backing_range_for_test(
        &self,
        index: usize,
        range: Range<usize>,
    ) {
        if let Some(segment) = self
            .unified_inline_ifc_root_cache
            .borrow_mut()
            .entry
            .as_mut()
            .and_then(|entry| entry.package.source_segments.get_mut(index))
        {
            segment.backing_byte_range = range;
        }
    }

    #[cfg(test)]
    pub(crate) fn tamper_cached_unified_segment_preedit_range_for_test(
        &self,
        index: usize,
        range: Option<Range<usize>>,
    ) {
        if let Some(segment) = self
            .unified_inline_ifc_root_cache
            .borrow_mut()
            .entry
            .as_mut()
            .and_then(|entry| entry.package.source_segments.get_mut(index))
        {
            segment.preedit_backing_byte_range = range;
        }
    }

    #[cfg(test)]
    pub(crate) fn tamper_cached_unified_segment_preedit_caret_for_test(
        &self,
        index: usize,
        caret: Option<usize>,
    ) {
        if let Some(segment) = self
            .unified_inline_ifc_root_cache
            .borrow_mut()
            .entry
            .as_mut()
            .and_then(|entry| entry.package.source_segments.get_mut(index))
        {
            segment.preedit_caret_backing_byte = caret;
        }
    }

    #[cfg(test)]
    pub(crate) fn tamper_cached_unified_segment_source_for_test(&self, index: usize) {
        if let Some(segment) = self
            .unified_inline_ifc_root_cache
            .borrow_mut()
            .entry
            .as_mut()
            .and_then(|entry| entry.package.source_segments.get_mut(index))
        {
            segment.source.0 = segment.source.0.wrapping_add(1);
        }
    }

    #[cfg(test)]
    pub(crate) fn tamper_cached_unified_atomic_sources_for_test(&self, duplicate: bool) {
        if let Some(atomic_sources) = self
            .unified_inline_ifc_root_cache
            .borrow_mut()
            .entry
            .as_mut()
            .map(|entry| &mut entry.package.atomic_sources)
        {
            if duplicate {
                if let Some(source) = atomic_sources.first().copied() {
                    atomic_sources.push(source);
                }
            } else {
                atomic_sources.clear();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn tamper_cached_unified_atomic_measurement_for_test(
        &self,
        index: usize,
        constraint: bool,
    ) {
        if let Some(package) = self
            .unified_inline_ifc_root_cache
            .borrow_mut()
            .entry
            .as_mut()
            .map(|entry| &mut entry.package)
        {
            let source = package.source_segments[index].source;
            package
                .ifc
                .tamper_atomic_measurement_for_test(source, constraint);
        }
    }

    #[cfg(test)]
    pub(crate) fn tamper_cached_unified_atomic_insertion_for_test(&self, index: usize) {
        if let Some(package) = self
            .unified_inline_ifc_root_cache
            .borrow_mut()
            .entry
            .as_mut()
            .map(|entry| &mut entry.package)
        {
            let source = package.source_segments[index].source;
            package.ifc.tamper_atomic_insertion_byte_for_test(source);
        }
    }
}

/// Puts the text of a projection and the boxes around it where `plan` has them
/// from `origin`, that of the content.
fn install_projection(
    arena: &mut NodeArena,
    child_key: NodeKey,
    plan: &[InlineIfcNodeInstallOp],
    origin: [f32; 2],
    change: NodeChange,
) {
    let boxes: Vec<_> = plan
        .iter()
        .flat_map(InlineIfcNodeInstallOp::span_boxes)
        .map(|fragment| Rect {
            x: origin[0] + fragment.rect.x,
            y: origin[1] + fragment.rect.y,
            width: fragment.rect.width,
            height: fragment.rect.height,
        })
        .collect();
    arena.with_element_taken(child_key, |child, _| {
        if let Some(segment) = child
            .as_any_mut()
            .downcast_mut::<TextAreaProjectionSegment>()
        {
            segment.place_around_text(origin, boxes);
        }
    });
    // The frame may be placed from the segment.
    for op in plan {
        op.install(arena, origin, change);
    }
    if let Some(text_key) = projection_text(arena, child_key) {
        arena.with_element_taken(text_key, |text, _| {
            if let Some(text) = text.as_any_mut().downcast_mut::<Text>() {
                text.snap_inline_ifc_owned_at(origin);
            }
        });
    }
}

/// In-place delta shift for a run/line-break whose owning TextArea moved
/// without reshaping: mirrors what `apply_root_rects_to_layout_state`
/// would produce at the new origin.
fn shift_layout_state_and_fragments(
    layout_state: &mut LayoutState,
    paint_fragments: &mut [Rect],
    dx: f32,
    dy: f32,
) {
    for fragment in paint_fragments.iter_mut() {
        fragment.x += dx;
        fragment.y += dy;
    }
    layout_state.layout_position.x += dx;
    layout_state.layout_position.y += dy;
    layout_state.layout_inner_position = layout_state.layout_position;
    layout_state.layout_flow_position = layout_state.layout_position;
    layout_state.layout_flow_inner_position = layout_state.layout_position;
}

fn apply_root_rects_to_layout_state(
    layout_state: &mut LayoutState,
    paint_fragments: &mut Vec<Rect>,
    origin_x: f32,
    origin_y: f32,
    rects: &[Rect],
    should_render: bool,
) {
    paint_fragments.clear();
    for rect in rects {
        paint_fragments.push(Rect {
            x: origin_x + rect.x,
            y: origin_y + rect.y,
            width: rect.width.max(0.0),
            height: rect.height.max(0.0),
        });
    }
    let Some(bounds) = merge_ui_rects(paint_fragments.iter().copied()) else {
        return;
    };
    layout_state.layout_position = Position {
        x: bounds.x,
        y: bounds.y,
    };
    layout_state.layout_size = Size {
        width: bounds.width.max(0.0),
        height: bounds.height.max(0.0),
    };
    layout_state.layout_inner_position = layout_state.layout_position;
    layout_state.layout_inner_size = layout_state.layout_size;
    layout_state.layout_flow_position = layout_state.layout_position;
    layout_state.layout_flow_inner_position = layout_state.layout_inner_position;
    layout_state.content_size = layout_state.layout_size;
    layout_state.should_render = should_render
        && layout_state.layout_size.width > 0.0
        && layout_state.layout_size.height > 0.0;
}

fn merge_ui_rects(rects: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    let mut out: Option<Rect> = None;
    for rect in rects {
        let left = rect.x;
        let top = rect.y;
        let right = rect.x + rect.width.max(0.0);
        let bottom = rect.y + rect.height.max(0.0);
        out = Some(match out {
            None => Rect {
                x: left,
                y: top,
                width: (right - left).max(0.0),
                height: (bottom - top).max(0.0),
            },
            Some(current) => {
                let current_right = current.x + current.width.max(0.0);
                let current_bottom = current.y + current.height.max(0.0);
                let next_left = current.x.min(left);
                let next_top = current.y.min(top);
                let next_right = current_right.max(right);
                let next_bottom = current_bottom.max(bottom);
                Rect {
                    x: next_left,
                    y: next_top,
                    width: (next_right - next_left).max(0.0),
                    height: (next_bottom - next_top).max(0.0),
                }
            }
        });
    }
    out
}

fn merge_rect(current: Option<InlineIfcPaintRect>, next: InlineIfcPaintRect) -> InlineIfcPaintRect {
    let Some(current) = current else {
        return next;
    };
    let left = current.x.min(next.x);
    let top = current.y.min(next.y);
    let right = (current.x + current.width.max(0.0)).max(next.x + next.width.max(0.0));
    let bottom = (current.y + current.height.max(0.0)).max(next.y + next.height.max(0.0));
    InlineIfcPaintRect {
        x: left,
        y: top,
        width: (right - left).max(0.0),
        height: (bottom - top).max(0.0),
    }
}

/// Caret lines by the index of their line.
#[derive(Default)]
struct CaretLines(Vec<Option<TextAreaUnifiedIfcCaretLine>>);

fn push_root_caret_stop(
    lines: &mut CaretLines,
    line_index: usize,
    stop: TextAreaUnifiedIfcCaretStop,
) {
    if lines.0.len() <= line_index {
        lines.0.resize(line_index + 1, None);
    }
    let line = lines.0[line_index].get_or_insert_with(|| TextAreaUnifiedIfcCaretLine {
        y_top: stop.y_top,
        y_bottom: stop.y_top + stop.height,
        first_char: stop.char_index,
        last_char: stop.char_index,
        stops: Vec::new(),
    });
    line.y_top = line.y_top.min(stop.y_top);
    line.y_bottom = line.y_bottom.max(stop.y_top + stop.height);
    line.first_char = line.first_char.min(stop.char_index);
    line.last_char = line.last_char.max(stop.char_index);
    line.stops.push(stop);
}

fn normalize_root_caret_lines(lines: CaretLines) -> Vec<TextAreaUnifiedIfcCaretLine> {
    let mut lines: Vec<_> = lines.0.into_iter().flatten().collect();
    lines.sort_by(|a, b| a.y_top.total_cmp(&b.y_top));
    let mut kept_at = rustc_hash::FxHashMap::default();
    for line in &mut lines {
        line.stops.sort_by(|a, b| a.x.total_cmp(&b.x));
        kept_at.clear();
        let mut deduped: Vec<TextAreaUnifiedIfcCaretStop> = Vec::with_capacity(line.stops.len());
        for stop in line.stops.drain(..) {
            match kept_at.entry(stop.char_index) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(deduped.len());
                    deduped.push(stop);
                }
                std::collections::hash_map::Entry::Occupied(entry) => {
                    let existing = &mut deduped[*entry.get()];
                    if stop.x > existing.x
                        || stop.affinity == super::caret_map::CaretAffinity::Downstream
                    {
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

fn caret_affinity_from_ifc(affinity: InlineIfcCaretAffinity) -> super::caret_map::CaretAffinity {
    match affinity {
        InlineIfcCaretAffinity::Downstream => super::caret_map::CaretAffinity::Downstream,
        InlineIfcCaretAffinity::Upstream => super::caret_map::CaretAffinity::Upstream,
    }
}

#[cfg(test)]
mod tests;
