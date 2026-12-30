//! The text of a [`TextArea`]: the paragraphs it is laid out in, and where
//! each one is.
//!
//! See `docs/design/textarea-paragraph-layout.md`.

use std::cell::Ref;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use crate::style::VerticalAlign;
use crate::ui::Rect;
use crate::view::base_component::{
    DirtyPassMask, Element, ElementTrait, InlineIfcNodeInstallOp, InstallPart, LayoutConstraints,
    LayoutPlacement, Size, Text, clear_inline_ifc_node_install,
    inline_ifc_style_from_text_metadata,
};
use crate::view::inline_formatting_context::{
    InlineIfcAtomicAlign, InlineIfcAtomicMeasureConstraints,
    InlineIfcElementPackageDistributionInput, InlineIfcInput, InlineIfcItem,
    InlineIfcLayoutOptions, InlineIfcMeasuredAtomicBox, InlineIfcSize, InlineIfcSourceId,
    InlineIfcStyle, span_edge_backing_len,
};
use crate::view::layout::{FlexLayoutInfo, LineSizes};
use crate::view::node_arena::{NodeArena, NodeChange, NodeKey};
use crate::view::render_pass::text_pass::TextPassPreparedStagingInput;

use super::caret_map::{CaretAffinity, CaretNavigationMapCache};
use super::edit::byte_index_at_char;
use super::paragraph::{
    ParagraphContext, ParagraphLayout, ParagraphSegment, ParagraphSource, TextAreaProjectionSpan,
};
use super::projection::{ChildSlot, Piece, projection_text};
use super::render::preedit_caret_byte_offset;
use super::segment::{InstalledPlan, InstalledText};
use super::{TextArea, TextAreaProjectionSegment};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TextAreaUnifiedIfcSourceKind {
    TextRun,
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
    pub(crate) fn is_in_segment(self) -> bool {
        self.is_projection() || self == Self::Atom
    }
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
    pub(crate) stops: Vec<TextAreaUnifiedIfcCaretStop>,
}

/// Where a paragraph is.
#[derive(Clone)]
pub(crate) struct PlacedParagraph {
    pub(crate) layout: Rc<ParagraphLayout>,
    /// Its first char in the content.
    pub(crate) char_start: usize,
    /// Its top in the content, a whole number.
    pub(crate) y: f32,
    /// Its first projection or atom, among the children of the text area.
    /// Those of the others follow.
    pub(crate) first_child: usize,
}

impl PlacedParagraph {
    fn rects_of(&self, segment: usize) -> impl Iterator<Item = Rect> + '_ {
        let rects = self.layout.segment_rects(segment).iter();
        rects.map(|&rect| self.placed(rect))
    }

    fn placed(&self, rect: Rect) -> Rect {
        Rect {
            y: self.y + rect.y,
            ..rect
        }
    }

    fn placed_caret(
        &self,
        geometry: TextAreaUnifiedIfcCaretGeometry,
    ) -> TextAreaUnifiedIfcCaretGeometry {
        TextAreaUnifiedIfcCaretGeometry {
            char_index: self.char_start + geometry.char_index,
            y_top: self.y + geometry.y_top,
            ..geometry
        }
    }
}

pub(crate) struct TextAreaUnifiedIfcRootPackage {
    context: Rc<ParagraphContext>,
    /// At least one, from top to bottom.
    pub(crate) paragraphs: Vec<PlacedParagraph>,
    /// The children of the text area these were laid out for.
    children: Vec<NodeKey>,
    projections: Vec<PlacedProjection>,
    split: Vec<SplitProjection>,
    pub(super) caret_navigation_map_cache: std::cell::RefCell<Option<CaretNavigationMapCache>>,
    /// The furthest that glyphs or the boxes of projections reach above or
    /// below their paragraph.
    pub(super) reach: f32,
    drawn: std::cell::RefCell<Option<Rc<DrawnText>>>,
}

/// The text of some paragraphs, ready to be drawn. It stays the same, and so
/// what is made from it, for as long as they do.
pub(super) struct DrawnText {
    paragraphs: Range<usize>,
    /// The top of the first one, which `glyphs` are relative to.
    pub(super) top: f32,
    /// From there. The left edge is that of the content.
    pub(super) size: [f32; 2],
    pub(super) overhang: [f32; 3],
    pub(super) glyphs: Arc<TextPassPreparedStagingInput>,
}

/// A projection or an atom among the children.
struct PlacedProjection {
    child: NodeKey,
    kind: TextAreaUnifiedIfcSourceKind,
}

/// What a paragraph has of a projection that holds line breaks.
struct ProjectionPart {
    paragraph: usize,
    segment: usize,
    /// The chars and the bytes of the projection's text ahead of it.
    chars: usize,
    bytes: usize,
}

/// A projection that holds line breaks. Each paragraph lays out what it has of
/// it, and the nodes get all of that at once.
struct SplitProjection {
    child: NodeKey,
    /// From top to bottom. A line without text has none.
    parts: Vec<ProjectionPart>,
    /// What `plan` was joined from, and how far each is below the first one.
    joined: Vec<(Rc<ParagraphLayout>, f32)>,
    /// Relative to the paragraph of the first part.
    plan: Rc<Vec<InlineIfcNodeInstallOp>>,
}

impl SplitProjection {
    /// `previous` is the same projection before an edit: what the edit left
    /// alone need not be joined, nor drawn, again.
    fn new(
        child: NodeKey,
        parts: Vec<ProjectionPart>,
        paragraphs: &[PlacedParagraph],
        previous: Option<&Self>,
    ) -> Self {
        let top = paragraphs[parts[0].paragraph].y;
        let joined: Vec<_> = parts
            .iter()
            .map(|part| {
                let paragraph = &paragraphs[part.paragraph];
                (paragraph.layout.clone(), paragraph.y - top)
            })
            .collect();
        let is_same = |previous: &&Self| {
            previous.joined.len() == joined.len()
                && std::iter::zip(&previous.joined, &joined)
                    .all(|(old, new)| Rc::ptr_eq(&old.0, &new.0) && old.1 == new.1)
                // One layout may hold several projections.
                && std::iter::zip(&previous.parts, &parts).all(|(old, new)| {
                    [old.segment, old.chars, old.bytes] == [new.segment, new.chars, new.bytes]
                })
        };
        let plan = match previous.filter(is_same) {
            Some(previous) => previous.plan.clone(),
            None => {
                let plans: Vec<_> = std::iter::zip(&parts, &joined)
                    .map(|(part, (layout, y))| (part, layout.projection_plan(part.segment), *y))
                    .collect();
                let ops = plans
                    .iter()
                    .map(|(_, plan, _)| plan.len())
                    .min()
                    .unwrap_or(0);
                let joined = (0..ops)
                    .filter_map(|op| {
                        let parts: Vec<_> = plans
                            .iter()
                            .map(|&(part, plan, y)| InstallPart {
                                op: &plan[op],
                                y,
                                chars: part.chars,
                                bytes: part.bytes,
                            })
                            .collect();
                        InlineIfcNodeInstallOp::joined(&parts)
                    })
                    .collect();
                Rc::new(joined)
            }
        };
        Self {
            child,
            parts,
            joined,
            plan,
        }
    }
}

#[derive(Default)]
pub(crate) struct TextAreaUnifiedIfcRootCache {
    entry: Option<Box<TextAreaUnifiedIfcRootCacheEntry>>,
    /// How many paragraphs were laid out.
    #[cfg(test)]
    layout_count: usize,
}

struct TextAreaUnifiedIfcRootCacheEntry {
    package: TextAreaUnifiedIfcRootPackage,
    /// Cheap validity state: revision + the input scalars a fast check
    /// can compare without rebuilding the full source (which goes over
    /// all of the text).
    source_revision: u64,
    ime_preedit_cursor: Option<(usize, usize)>,
}

/// A paragraph that is not laid out yet, and what was before it.
struct PlacedSource {
    paragraph: ParagraphSource,
    char_start: usize,
    first_child: usize,
}

struct TextAreaUnifiedIfcRootSource {
    context: ParagraphContext,
    paragraphs: Vec<PlacedSource>,
    children: Vec<NodeKey>,
    projections: Vec<PlacedProjection>,
    split: Vec<(NodeKey, Vec<ProjectionPart>)>,
}

impl TextAreaUnifiedIfcRootSource {
    /// Ends `paragraph` with a line break. The next one starts at `char_start`.
    fn end_paragraph(&mut self, paragraph: &mut ParagraphBuilder, char_start: usize) {
        let next = ParagraphBuilder {
            char_start,
            ..Default::default()
        };
        let ended = std::mem::replace(paragraph, next);
        self.paragraphs.push(ended.build(&self.context));
    }

    /// Lays the paragraphs out that are not in `previous`, and says how many
    /// those are.
    fn into_package(
        self,
        previous: Option<&TextAreaUnifiedIfcRootPackage>,
        arena: &NodeArena,
    ) -> (TextAreaUnifiedIfcRootPackage, usize) {
        let context = previous
            .map(|previous| &previous.context)
            .filter(|context| ***context == self.context)
            .cloned()
            .unwrap_or_else(|| Rc::new(self.context));
        let old = previous.map_or(&[][..], |previous| &previous.paragraphs);
        // An edit leaves what is before and after it as it was.
        let is_same = |(old, new): (&PlacedParagraph, &PlacedSource)| {
            old.layout.is_of(&new.paragraph, &context)
        };
        let before = std::iter::zip(old, &self.paragraphs)
            .take_while(|&pair| is_same(pair))
            .count();
        let after = std::iter::zip(
            old[before..].iter().rev(),
            self.paragraphs[before..].iter().rev(),
        )
        .take_while(|&pair| is_same(pair))
        .count();
        let count = self.paragraphs.len();

        let mut laid_out = 0;
        let mut empty: Option<Rc<ParagraphLayout>> = None;
        let mut paragraphs = Vec::with_capacity(count);
        let mut top = 0.0_f64;
        for (index, source) in self.paragraphs.into_iter().enumerate() {
            let layout = if index < before {
                old[index].layout.clone()
            } else if index >= count - after {
                old[old.len() - (count - index)].layout.clone()
            } else {
                let paragraph = source.paragraph;
                let is_empty = paragraph.segments.is_empty();
                match empty.as_ref().filter(|_| is_empty) {
                    Some(empty) => empty.clone(),
                    None => {
                        laid_out += 1;
                        let previous = old.get(index).map(|old| &*old.layout);
                        let layout =
                            Rc::new(ParagraphLayout::new(paragraph, &context, previous, arena));
                        if is_empty {
                            empty = Some(layout.clone());
                        }
                        layout
                    }
                }
            };
            let y = top.round() as f32;
            top += layout.advance;
            paragraphs.push(PlacedParagraph {
                layout,
                char_start: source.char_start,
                y,
                first_child: source.first_child,
            });
        }
        let mut old_split: rustc_hash::FxHashMap<_, _> = previous
            .filter(|_| !self.split.is_empty())
            .into_iter()
            .flat_map(|previous| &previous.split)
            .map(|split| (split.child, split))
            .collect();
        let split = (self.split.into_iter())
            .map(|(child, parts)| {
                SplitProjection::new(child, parts, &paragraphs, old_split.remove(&child))
            })
            .collect();
        let reach = paragraphs
            .iter()
            .map(|paragraph| {
                let ParagraphLayout {
                    overhang: [above, below, _],
                    projection_band,
                    bottom,
                    ..
                } = *paragraph.layout;
                let (box_top, box_bottom) = projection_band.unwrap_or_default();
                above.max(below).max(-box_top).max(box_bottom - bottom)
            })
            .fold(0.0, f32::max);
        let package = TextAreaUnifiedIfcRootPackage {
            context,
            paragraphs,
            children: self.children,
            projections: self.projections,
            split,
            caret_navigation_map_cache: std::cell::RefCell::default(),
            reach,
            drawn: std::cell::RefCell::default(),
        };
        (package, laid_out)
    }
}

impl TextAreaUnifiedIfcRootPackage {
    /// The index of the paragraph a char is in, or the caret before it.
    pub(super) fn paragraph_of_char(&self, char_index: usize) -> usize {
        self.paragraphs
            .partition_point(|paragraph| paragraph.char_start <= char_index)
            .saturating_sub(1)
    }

    /// The index of the paragraph at `y` of the content, or the one above.
    pub(super) fn paragraph_at(&self, y: f32) -> usize {
        self.paragraphs
            .partition_point(|paragraph| paragraph.y <= y)
            .saturating_sub(1)
    }

    /// The segments in the paragraph at `index`, with where each is among
    /// them. Text of the text area itself has no node.
    pub(super) fn segments_of(
        &self,
        index: usize,
    ) -> impl Iterator<Item = (usize, &ParagraphSegment, Option<NodeKey>)> {
        let paragraph = &self.paragraphs[index];
        let mut children = self.children[paragraph.first_child..].iter().copied();
        let segments = paragraph.layout.segments.iter().enumerate();
        segments.map(move |(at, segment)| {
            let child = segment.kind.is_in_segment().then(|| children.next());
            (at, segment, child.flatten())
        })
    }

    /// The paragraphs that hold any of `chars`.
    fn paragraphs_in(&self, chars: &Range<usize>) -> &[PlacedParagraph] {
        let end = self
            .paragraphs
            .partition_point(|paragraph| paragraph.char_start < chars.end);
        let start = self.paragraph_of_char(chars.start).min(end);
        &self.paragraphs[start..end]
    }

    /// The kind of the projection or atom that is in `child`.
    pub(crate) fn kind_of_child(&self, child: NodeKey) -> Option<TextAreaUnifiedIfcSourceKind> {
        let projection = self.projections.iter().find(|it| it.child == child)?;
        Some(projection.kind)
    }

    /// How far glyphs reach above, below and beside the first `height` of the
    /// content.
    pub(crate) fn overhang(&self, height: f32) -> [f32; 3] {
        let (Some(first), Some(last)) = (self.paragraphs.first(), self.paragraphs.last()) else {
            return [0.0; 3];
        };
        let [above, _, _] = first.layout.ifc.overhang(height);
        let [_, below, _] = last.layout.ifc.overhang(height - last.y);
        let beside = self
            .paragraphs
            .iter()
            .map(|paragraph| paragraph.layout.overhang[2])
            .fold(0.0, f32::max);
        [above, below, beside]
    }

    /// The same of glyphs and of the boxes of projections, which the lines do
    /// not make room for.
    pub(crate) fn paint_overhang(&self, height: f32) -> [f32; 3] {
        self.paragraphs
            .iter()
            .filter_map(|paragraph| {
                let (top, bottom) = paragraph.layout.projection_band?;
                Some((paragraph.y + top, paragraph.y + bottom))
            })
            .fold(
                self.overhang(height),
                |[above, below, beside], (top, bottom)| {
                    [above.max(-top), below.max(bottom - height), beside]
                },
            )
    }

    pub(crate) fn content_size(&self) -> Size {
        let paragraphs = self.paragraphs.iter();
        // A line is never less than its text style asks for.
        let least = self.context.line_height() * self.paragraphs.len() as f32;
        Size {
            width: paragraphs
                .clone()
                .map(|it| it.layout.width)
                .fold(0.0, f32::max),
            height: paragraphs
                .map(|paragraph| paragraph.y + paragraph.layout.bottom)
                .fold(least, f32::max),
        }
    }

    pub(crate) fn flex_info(&self) -> FlexLayoutInfo {
        let lines = || self.paragraphs.iter().flat_map(|it| &it.layout.lines);
        let line_main_sum: LineSizes = lines().map(|line| line.width).collect();
        let line_cross_max: LineSizes = lines().map(|line| line.height.max(1.0)).collect();
        FlexLayoutInfo {
            lines: vec![Vec::new(); line_main_sum.len()],
            total_main: line_main_sum.iter().copied().fold(0.0_f32, f32::max),
            total_cross: line_cross_max.iter().sum(),
            line_main_sum,
            line_cross_max,
        }
    }

    /// The paragraphs that are in `band`, two heights of the content.
    pub(super) fn paragraphs_in_band(&self, band: &Range<f32>) -> Range<usize> {
        let ends_above =
            |paragraph: &PlacedParagraph| paragraph.y + paragraph.layout.bottom < band.start;
        let start = self.paragraphs.partition_point(ends_above);
        let starts_above = |paragraph: &PlacedParagraph| paragraph.y <= band.end;
        let end = self.paragraphs.partition_point(starts_above);
        start.min(end)..end
    }

    /// The chars in `paragraphs`, with the line break after the last one.
    pub(super) fn chars_of(&self, paragraphs: &Range<usize>) -> Range<usize> {
        let start = |index: usize| self.paragraphs.get(index).map(|it| it.char_start);
        let end = start(paragraphs.end).unwrap_or(usize::MAX);
        start(paragraphs.start).unwrap_or(end)..end
    }

    pub(super) fn drawn_text(&self, paragraphs: Range<usize>) -> Option<Rc<DrawnText>> {
        if let Some(drawn) = &*self.drawn.borrow()
            && drawn.paragraphs == paragraphs
        {
            return Some(drawn.clone());
        }
        let shown = &self.paragraphs[paragraphs.clone()];
        let (first, last) = (shown.first()?, shown.last()?);
        let extents = shown.iter().filter_map(|paragraph| {
            let [_, _, right, bottom] = paragraph.layout.bounds()?;
            Some([right, paragraph.y + bottom - first.y])
        });
        let size = extents.reduce(|a, b| [a[0].max(b[0]), a[1].max(b[1])])?;
        let mut glyphs = TextPassPreparedStagingInput {
            scale_factor: 1.0,
            glyphs: Vec::new(),
            rules: Vec::new(),
        };
        for paragraph in shown {
            let y = paragraph.y - first.y;
            paragraph.layout.stage_text(y, &mut glyphs);
        }
        let beside = shown.iter().map(|it| it.layout.overhang[2]);
        let drawn = Rc::new(DrawnText {
            paragraphs,
            top: first.y,
            size: size.map(|side| side.max(1.0)),
            overhang: [
                first.layout.overhang[0],
                last.layout.overhang[1],
                beside.fold(0.0, f32::max),
            ],
            glyphs: Arc::new(glyphs),
        });
        *self.drawn.borrow_mut() = Some(drawn.clone());
        Some(drawn)
    }

    pub(crate) fn selection_rects_for_char_range(&self, range: Range<usize>) -> Vec<Rect> {
        if range.start >= range.end {
            return Vec::new();
        }
        let selected = self.paragraphs_in(&range).iter();
        selected
            .flat_map(|paragraph| {
                let start = range.start.saturating_sub(paragraph.char_start);
                let chars = start..range.end - paragraph.char_start;
                let rects = paragraph.layout.selection_rects(chars).into_iter();
                rects.map(|rect| paragraph.placed(rect))
            })
            .collect()
    }

    /// Where the atoms are that `range` holds all of.
    pub(crate) fn atom_rects_in(&self, range: Range<usize>) -> Vec<Rect> {
        let mut rects = Vec::new();
        for paragraph in self.paragraphs_in(&range) {
            for (index, segment) in paragraph.layout.segments.iter().enumerate() {
                if segment.kind == TextAreaUnifiedIfcSourceKind::Atom
                    && range.start <= paragraph.char_start + segment.chars.start
                    && paragraph.char_start + segment.chars.end <= range.end
                {
                    rects.extend(paragraph.rects_of(index));
                }
            }
        }
        rects
    }

    pub(crate) fn preedit_underline_rects(&self) -> Vec<Rect> {
        let paragraphs = self.paragraphs.iter();
        paragraphs
            .flat_map(|paragraph| {
                let rects = paragraph.layout.preedit_underline_rects();
                rects.map(|rect| paragraph.placed(rect))
            })
            .collect()
    }

    pub(crate) fn preedit_caret_geometry_for_char(
        &self,
        char_index: usize,
    ) -> Option<TextAreaUnifiedIfcCaretGeometry> {
        let paragraph = &self.paragraphs[self.paragraph_of_char(char_index)];
        let geometry = paragraph
            .layout
            .preedit_caret(char_index - paragraph.char_start)?;
        Some(paragraph.placed_caret(geometry))
    }

    pub(crate) fn caret_geometry_for_char(
        &self,
        char_index: usize,
        affinity: CaretAffinity,
    ) -> Option<TextAreaUnifiedIfcCaretGeometry> {
        let paragraph = &self.paragraphs[self.paragraph_of_char(char_index)];
        let geometry = paragraph
            .layout
            .caret(char_index - paragraph.char_start, affinity)?;
        Some(paragraph.placed_caret(geometry))
    }
}

/// The nodes a projection is made of when its text breaks with the text around
/// it.
#[derive(Clone, Copy)]
struct ProjectionSpanNodes {
    frame: NodeKey,
    text: NodeKey,
}

/// Collects what is in one paragraph.
#[derive(Default)]
struct ParagraphBuilder {
    char_start: usize,
    /// Of the first segment that is a child, once there is one.
    first_child: Option<usize>,
    items: Vec<InlineIfcItem>,
    segments: Vec<ParagraphSegment>,
    boxes: InlineIfcElementPackageDistributionInput,
    bytes: usize,
    source_count: u64,
}

impl ParagraphBuilder {
    /// What the next item is in the paragraph.
    fn next_source(&mut self) -> InlineIfcSourceId {
        let source = InlineIfcSourceId(self.source_count);
        self.source_count += 1;
        source
    }

    /// From chars of the content to those of the paragraph.
    fn chars(&self, chars: Range<usize>) -> Range<usize> {
        chars.start.saturating_sub(self.char_start)..chars.end.saturating_sub(self.char_start)
    }

    fn push(&mut self, item: InlineIfcItem, segment: ParagraphSegment) {
        self.bytes += item.backing_len();
        self.items.push(item);
        self.segments.push(segment);
    }

    /// Adds text that shows `chars` of the content, and says where in it the
    /// caret is if it is being composed.
    fn push_text(
        &mut self,
        text: String,
        chars: Range<usize>,
        style: InlineIfcStyle,
        preedit_caret: Option<usize>,
    ) {
        let source = self.next_source();
        let start = self.bytes;
        let bytes = start..start + text.len();
        let segment = ParagraphSegment {
            source,
            kind: TextAreaUnifiedIfcSourceKind::TextRun,
            chars: self.chars(chars),
            preedit_bytes: preedit_caret.map(|_| bytes.clone()),
            preedit_caret_byte: preedit_caret.map(|at| start + at),
            bytes,
            span: None,
        };
        let style = Some(style);
        let item = InlineIfcItem::TextSpan {
            source,
            text,
            style,
        };
        self.push(item, segment);
    }

    fn push_box(
        &mut self,
        child: usize,
        kind: TextAreaUnifiedIfcSourceKind,
        char_range: Range<usize>,
        measurement: InlineIfcMeasuredAtomicBox,
    ) {
        let source = self.next_source();
        let segment = ParagraphSegment {
            source,
            kind,
            chars: self.chars(char_range),
            bytes: self.bytes..self.bytes,
            preedit_bytes: None,
            preedit_caret_byte: None,
            span: None,
        };
        let item = InlineIfcItem::AtomicInlineBox {
            source,
            measurement,
        };
        self.first_child.get_or_insert(child);
        self.push(item, segment);
    }

    fn build(self, context: &ParagraphContext) -> PlacedSource {
        let mut input = InlineIfcInput::new(self.items);
        input.default_style = context.style.clone();
        input.max_width = context.options.max_width;
        PlacedSource {
            paragraph: ParagraphSource {
                input,
                segments: self.segments,
                boxes: self.boxes,
            },
            char_start: self.char_start,
            first_child: self.first_child.unwrap_or(0),
        }
    }
}

impl TextArea {
    pub(crate) fn bump_unified_ifc_source_revision(&self) {
        self.unified_ifc_source_revision
            .set(self.unified_ifc_source_revision.get().wrapping_add(1));
    }

    /// O(1)-ish check that the cached package still describes the current
    /// inputs: content/structure changes bump the source revision, and
    /// everything else that feeds `build_unified_inline_ifc_root_source`
    /// is compared directly. Rebuilding the source goes over all of the
    /// text, too much for each frame and query on editor-sized content.
    fn unified_ifc_cache_entry_is_current(&self, entry: &TextAreaUnifiedIfcRootCacheEntry) -> bool {
        let package = &entry.package;
        entry.source_revision == self.unified_ifc_source_revision.get()
            && entry.ime_preedit_cursor == self.ime_preedit_cursor
            && package.children == self.children
            && package.context.options == self.unified_ifc_layout_options()
            && self.unified_ifc_style_matches(&package.context.style)
    }

    fn unified_ifc_style_matches(&self, style: &InlineIfcStyle) -> bool {
        style.font_size == self.font_size
            && style.line_height == self.line_height
            && style.font_weight == self.font_weight
            && style.font_variant == self.font_variant
            && style.brush == self.color.to_rgba_u8()
            && style.font_families.as_ref() == self.font_families.as_slice()
            && style.vertical_align == self.vertical_align
    }

    fn unified_ifc_layout_options(&self) -> InlineIfcLayoutOptions {
        InlineIfcLayoutOptions::new(self.current_unified_ifc_width_constraint(), self.auto_wrap)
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
    pub(crate) fn unified_ifc_package_cache_is_current(&self) -> bool {
        self.unified_inline_ifc_root_cache
            .borrow()
            .entry
            .as_ref()
            .is_some_and(|entry| self.unified_ifc_cache_entry_is_current(entry))
    }

    /// Borrow the unified package only when the already-installed cache entry
    /// is current. Unlike [`Self::unified_inline_ifc_render_package`], this is
    /// a paint-read API: it never rebuilds source data, shapes text, or updates
    /// cache validity state.
    pub(crate) fn strictly_current_unified_inline_ifc_render_package(
        &self,
    ) -> Option<Ref<'_, TextAreaUnifiedIfcRootPackage>> {
        let cache = self.unified_inline_ifc_root_cache.borrow();
        let is_current = cache
            .entry
            .as_ref()
            .is_some_and(|entry| self.unified_ifc_cache_entry_is_current(entry));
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
            .is_some_and(|entry| self.unified_ifc_cache_entry_is_current(entry));
        if !is_current {
            let source = self.build_unified_inline_ifc_root_source(arena)?;
            let mut cache = self.unified_inline_ifc_root_cache.borrow_mut();
            let previous = cache.entry.as_ref().map(|entry| &entry.package);
            let (package, _laid_out) = source.into_package(previous, arena);
            cache.entry = Some(Box::new(TextAreaUnifiedIfcRootCacheEntry {
                package,
                source_revision: self.unified_ifc_source_revision.get(),
                ime_preedit_cursor: self.ime_preedit_cursor,
            }));
            #[cfg(test)]
            {
                cache.layout_count += _laid_out;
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
        if self.shown.pieces.is_empty() {
            return None;
        }
        let context = ParagraphContext {
            style: InlineIfcStyle {
                font_size: self.font_size,
                line_height: self.line_height,
                font_weight: self.font_weight,
                font_variant: self.font_variant,
                brush: self.color.to_rgba_u8(),
                font_families: Arc::from(self.font_families.as_slice()),
                vertical_align: self.vertical_align,
            },
            options: self.unified_ifc_layout_options(),
        };
        let mut source = TextAreaUnifiedIfcRootSource {
            context,
            paragraphs: Vec::new(),
            children: Vec::with_capacity(self.children.len()),
            projections: Vec::new(),
            split: Vec::new(),
        };
        let mut paragraph = ParagraphBuilder::default();
        for piece in &self.shown.pieces {
            let index = match piece {
                Piece::Text {
                    chars,
                    bytes,
                    style,
                } => {
                    let mut style = style.as_deref().unwrap_or(&source.context.style).clone();
                    if self.shown.is_placeholder {
                        style.brush = self.placeholder_color.to_rgba_u8();
                    }
                    let text = self.shown.text[bytes.clone()].to_string();
                    paragraph.push_text(text, chars.clone(), style, None);
                    continue;
                }
                Piece::Preedit { at, style } => {
                    let style = style.as_deref().unwrap_or(&source.context.style).clone();
                    let text = self.ime_preedit.clone();
                    let caret = preedit_caret_byte_offset(&text, self.ime_preedit_cursor);
                    paragraph.push_text(text, *at..*at, style, Some(caret));
                    continue;
                }
                Piece::LineBreak { at } => {
                    source.end_paragraph(&mut paragraph, at + 1);
                    continue;
                }
                Piece::Projection { child, .. } | Piece::Atom { child, .. } => *child,
            };
            let Some(&child_key) = self.children.get(index) else {
                continue;
            };
            let Some(child) = arena.get(child_key) else {
                continue;
            };
            if let Some(segment) = child
                .element
                .as_any()
                .downcast_ref::<TextAreaProjectionSegment>()
            {
                // Among those that are laid out.
                let at = source.children.len();
                source.children.push(child_key);
                let chars = segment.char_range();
                let mut placed = PlacedProjection {
                    child: child_key,
                    kind: TextAreaUnifiedIfcSourceKind::Projection,
                };
                let span = self.projection_span(arena, index);
                if span.is_some_and(|span| {
                    self.push_projection(arena, &chars, span, at, &mut source, &mut paragraph)
                }) {
                    source.projections.push(placed);
                    continue;
                }
                let snapshot = child.element.box_model_snapshot();
                let measurement = InlineIfcMeasuredAtomicBox::new(
                    InlineIfcSize::new(snapshot.width, snapshot.height),
                    InlineIfcAtomicMeasureConstraints::new(source.context.options.max_width),
                )
                .with_align(match self.vertical_align {
                    VerticalAlign::Baseline => {
                        InlineIfcAtomicAlign::Baseline(child.element.first_baseline(arena))
                    }
                    _ => InlineIfcAtomicAlign::Line,
                });
                let kind = match self.child_slots.get(index) {
                    Some(ChildSlot::Atom(_)) => TextAreaUnifiedIfcSourceKind::Atom,
                    _ => TextAreaUnifiedIfcSourceKind::ProjectionBox,
                };
                paragraph.push_box(at, kind, chars, measurement);
                placed.kind = kind;
                source.projections.push(placed);
            }
        }
        source.paragraphs.push(paragraph.build(&source.context));
        Some(source)
    }

    /// The nodes of the projection that is the child at `index`, if its text
    /// breaks with the text around it. As with any inline element, a size or a
    /// layout of its own makes it one box in the line instead.
    fn projection_span(&self, arena: &NodeArena, index: usize) -> Option<ProjectionSpanNodes> {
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
        breaks.then_some(ProjectionSpanNodes {
            frame: frame_key,
            text: text_key,
        })
    }

    /// Adds the text of the projection of `char_range`, the child at `child`, in
    /// its frame to `paragraph`, and to those after its line breaks. Returns
    /// whether it has any.
    fn push_projection(
        &self,
        arena: &NodeArena,
        char_range: &Range<usize>,
        nodes: ProjectionSpanNodes,
        child: usize,
        root: &mut TextAreaUnifiedIfcRootSource,
        paragraph: &mut ParagraphBuilder,
    ) -> bool {
        let (Some(frame), Some(text)) = (arena.get(nodes.frame), arena.get(nodes.text)) else {
            return false;
        };
        let (Some(frame), Some(text)) = (
            frame.element.as_any().downcast_ref::<Element>(),
            text.element.as_any().downcast_ref::<Text>(),
        ) else {
            return false;
        };

        // The text already holds what is composed in it.
        let content = text.content();
        let preedit = (!self.ime_preedit.is_empty() && char_range.contains(&self.cursor_char))
            .then(|| byte_index_at_char(content, self.cursor_char - char_range.start))
            .filter(|&at| content[at..].starts_with(&self.ime_preedit))
            .map(|at| at..at + self.ime_preedit.len());
        let lines = projection_lines(content, preedit.as_ref());
        // The box of a line without text would have nothing in it.
        let Some(first) = lines.iter().position(|line| !line.is_empty()) else {
            return false;
        };
        let last = lines.iter().rposition(|line| !line.is_empty());

        let text_style = inline_ifc_style_from_text_metadata(text.inline_ifc_text_style_metadata());
        let mut char_start = char_range.start;
        let mut text_chars = 0;
        let mut parts = Vec::new();
        for (index, bytes) in lines.iter().enumerate() {
            if index > 0 {
                char_start += 1;
                text_chars += 1;
                root.end_paragraph(paragraph, char_start);
            }
            if bytes.is_empty() {
                continue;
            }
            let shown = &content[bytes.clone()];
            let preedit = (preedit.clone())
                .filter(|preedit| bytes.start <= preedit.start && preedit.end <= bytes.end);
            let shown_chars = shown.chars().count();
            let chars = shown_chars
                - (preedit.as_ref()).map_or(0, |preedit| content[preedit.clone()].chars().count());
            let (starts, ends) = (index == first, Some(index) == last);

            let frame_source = paragraph.next_source();
            let text_source = paragraph.next_source();
            let mut decoration = frame.inline_ifc_decoration_package_source(frame_source);
            if !starts {
                decoration.slice_insets.left = 0.0;
            }
            if !ends {
                decoration.slice_insets.right = 0.0;
            }
            let edge_insets = [decoration.slice_insets.left, decoration.slice_insets.right];
            paragraph.boxes.decoration_sources.push(decoration);
            let start = paragraph.bytes + span_edge_backing_len(edge_insets[0]);
            // From bytes of its text to those of the paragraph.
            let in_paragraph = |at: usize| start + at - bytes.start;

            parts.push(ProjectionPart {
                paragraph: root.paragraphs.len(),
                segment: paragraph.segments.len(),
                chars: text_chars,
                bytes: bytes.start,
            });
            let item = InlineIfcItem::Span {
                source: frame_source,
                style: Some(frame.inline_ifc_style_metadata()),
                children: vec![InlineIfcItem::TextSpan {
                    source: text_source,
                    text: shown.to_string(),
                    style: Some(text_style.clone()),
                }],
                edge_insets,
            };
            let segment = ParagraphSegment {
                source: frame_source,
                kind: TextAreaUnifiedIfcSourceKind::Projection,
                chars: paragraph.chars(char_start..char_start + chars),
                bytes: start..start + shown.len(),
                preedit_caret_byte: preedit.as_ref().map(|preedit| {
                    in_paragraph(preedit.start)
                        + preedit_caret_byte_offset(&self.ime_preedit, self.ime_preedit_cursor)
                }),
                preedit_bytes: preedit
                    .map(|preedit| in_paragraph(preedit.start)..in_paragraph(preedit.end)),
                span: Some(TextAreaProjectionSpan {
                    frame: (nodes.frame, frame_source),
                    text: (nodes.text, text_source),
                    starts,
                    ends,
                }),
            };
            paragraph.first_child.get_or_insert(child);
            paragraph.push(item, segment);
            char_start += chars;
            text_chars += shown_chars;
        }
        if lines.len() > 1 {
            root.split.push((root.children[child], parts));
        }
        true
    }

    /// Prepares a projection for the package to lay out, or for a layout of
    /// its own if `span` is `None`. Returns whether it is still what the
    /// package was built from.
    fn measure_projection_span(
        arena: &mut NodeArena,
        child_key: NodeKey,
        span: Option<ProjectionSpanNodes>,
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
            Self::forget_installed(arena, child_key);
            if owned {
                clear_inline_ifc_node_install(arena, frame_key);
                if let Some(text_key) = projection_text(arena, child_key) {
                    clear_inline_ifc_node_install(arena, text_key);
                }
            }
            return !owned;
        };
        let mut is_same = owned;
        Self::forget_installed(arena, child_key);
        for key in [child_key, span.frame, span.text] {
            arena.with_element_taken(key, |node, _| {
                let is_dirty = node.local_dirty_flags().intersects(DirtyPassMask::LAYOUT);
                is_same &= !is_dirty;
                if let Some(frame) = node.as_any_mut().downcast_mut::<Element>() {
                    let insets = |frame: &Element| {
                        // Whatever it is in its paragraph.
                        let source = InlineIfcSourceId(0);
                        let source = frame.inline_ifc_decoration_package_source(source);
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

    fn forget_installed(arena: &mut NodeArena, child_key: NodeKey) {
        arena.with_element_taken(child_key, |child, _| {
            if let Some(segment) = child
                .as_any_mut()
                .downcast_mut::<TextAreaProjectionSegment>()
            {
                segment.forget_installed();
            }
        });
    }

    pub(crate) fn measure_unified_inline_ifc_atomic_children(
        &self,
        constraints: LayoutConstraints,
        arena: &mut NodeArena,
    ) {
        let mut any_resized = false;
        let is_measured_alike = self.last_measure_constraints == Some(constraints);
        for (index, &child_key) in self.children.iter().enumerate() {
            if let Some(ChildSlot::Projection(_)) = self.child_slots.get(index) {
                // It is as it was when it was placed.
                if is_measured_alike
                    && !arena.subtree_dirty_intersects(child_key, DirtyPassMask::LAYOUT)
                    && has_installed(arena, child_key)
                {
                    continue;
                }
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

        // The same plan at the same place: what a projection has is already
        // right, and a pure move only shifts it. Boxes still go through
        // `child.place`, so their own placement gate decides.
        let origin = [origin_x, origin_y];
        let place_projection = |arena: &mut NodeArena, child_key, plan: InstalledPlan, y: f32| {
            let is_clean = !arena.subtree_dirty_intersects(child_key, DirtyPassMask::PLACEMENT);
            let moved = arena.get(child_key).and_then(|child| {
                let segment = child.element.as_any();
                let segment = segment.downcast_ref::<TextAreaProjectionSegment>()?;
                let installed = segment.installed()?;
                let is_moved = installed.origin != origin || installed.y != y;
                (is_clean && installed.plan.is(&plan)).then_some(is_moved)
            });
            let change = match moved {
                Some(false) => return,
                Some(true) => NodeChange::Translation,
                None => NodeChange::Mutation,
            };
            install_projection(arena, child_key, InstalledText { plan, origin, y }, change);
        };
        for split in &package.split {
            let y = package.paragraphs[split.parts[0].paragraph].y;
            place_projection(
                arena,
                split.child,
                InstalledPlan::Joined(split.plan.clone()),
                y,
            );
        }
        let mut split_parts = package.split.iter().flat_map(|it| &it.parts).peekable();
        for (index, paragraph) in package.paragraphs.iter().enumerate() {
            for (segment_index, segment, child_key) in package.segments_of(index) {
                let Some(child_key) = child_key else {
                    continue;
                };
                match segment.kind {
                    TextAreaUnifiedIfcSourceKind::Projection => {
                        let is_part = |part: &&ProjectionPart| {
                            (part.paragraph, part.segment) == (index, segment_index)
                        };
                        if split_parts.next_if(is_part).is_none() {
                            let layout = paragraph.layout.clone();
                            let plan = InstalledPlan::Segment(layout, segment_index);
                            place_projection(arena, child_key, plan, paragraph.y);
                        }
                    }
                    TextAreaUnifiedIfcSourceKind::TextRun => {}
                    TextAreaUnifiedIfcSourceKind::ProjectionBox
                    | TextAreaUnifiedIfcSourceKind::Atom => {
                        let rects = paragraph.layout.segment_rects(segment_index);
                        let Some(rect) = rects.first() else {
                            continue;
                        };
                        arena.with_element_taken(child_key, |child, arena| {
                            child.set_layout_offset(rect.x, paragraph.y + rect.y);
                            child.place(
                                LayoutPlacement {
                                    parent_x: origin_x,
                                    parent_y: origin_y,
                                    visual_offset_x: 0.0,
                                    visual_offset_y: 0.0,
                                    available_width: rect.width.max(1.0),
                                    available_height: rect.height.max(1.0),
                                    ..placement
                                },
                                arena,
                            );
                        });
                    }
                }
            }
        }
        true
    }

    pub(crate) fn unified_inline_ifc_render_package(
        &self,
        arena: &NodeArena,
    ) -> Option<Ref<'_, TextAreaUnifiedIfcRootPackage>> {
        self.cached_unified_inline_ifc_root_package(arena)
    }

    #[cfg(test)]
    pub(crate) fn laid_out_paragraph_count(&self) -> usize {
        self.unified_inline_ifc_root_cache.borrow().layout_count
    }
}

/// The bytes of each line of the text of a projection. What is composed in it
/// is all on one.
fn projection_lines(text: &str, preedit: Option<&Range<usize>>) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices('\n') {
        if preedit.is_none_or(|preedit| !preedit.contains(&at)) {
            lines.push(start..at);
            start = at + 1;
        }
    }
    lines.push(start..text.len());
    lines
}

fn has_installed(arena: &NodeArena, child_key: NodeKey) -> bool {
    arena.get(child_key).is_some_and(|child| {
        let segment = child.element.as_any();
        let segment = segment.downcast_ref::<TextAreaProjectionSegment>();
        segment.is_some_and(|segment| segment.installed().is_some())
    })
}

/// Puts the text of a projection and the boxes around it where `text` has them.
fn install_projection(
    arena: &mut NodeArena,
    child_key: NodeKey,
    text: InstalledText,
    change: NodeChange,
) {
    let InstalledText { plan, origin, y } = text.clone();
    let plan = plan.ops();
    let boxes: Vec<_> = plan
        .iter()
        .flat_map(InlineIfcNodeInstallOp::span_boxes)
        .map(|fragment| Rect {
            x: origin[0] + fragment.rect.x,
            y: origin[1] + y + fragment.rect.y,
            width: fragment.rect.width,
            height: fragment.rect.height,
        })
        .collect();
    arena.with_element_taken(child_key, |child, _| {
        if let Some(segment) = child
            .as_any_mut()
            .downcast_mut::<TextAreaProjectionSegment>()
        {
            segment.place_around_text(text, boxes);
        }
    });
    // The frame may be placed from the segment.
    for op in plan {
        op.install(arena, [origin[0], origin[1] + y], change);
    }
    if let Some(text_key) = projection_text(arena, child_key) {
        arena.with_element_taken(text_key, |text, _| {
            if let Some(text) = text.as_any_mut().downcast_mut::<Text>() {
                text.snap_inline_ifc_owned_at(origin);
            }
        });
    }
}

#[cfg(test)]
mod test_queries;
#[cfg(test)]
pub(crate) use test_queries::PlacedSegment;
#[cfg(test)]
mod tests;
