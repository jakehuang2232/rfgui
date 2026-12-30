//! What only tests ask of the paragraphs, by the nodes that show them.

use super::*;
use crate::view::inline_formatting_context::InlineIfcAtomicBoxPlacementPackage;

/// A segment and where it is.
pub(crate) struct PlacedSegment<'a> {
    /// None for text of the text area itself.
    pub(crate) child_key: Option<NodeKey>,
    pub(crate) paragraph: &'a PlacedParagraph,
    pub(crate) segment: &'a ParagraphSegment,
    pub(crate) rects: Vec<Rect>,
}

impl PlacedSegment<'_> {
    pub(crate) fn char_range(&self) -> Range<usize> {
        let start = self.paragraph.char_start;
        start + self.segment.chars.start..start + self.segment.chars.end
    }

    /// Where the lines put it, if it is a box.
    pub(crate) fn box_placement(&self) -> InlineIfcAtomicBoxPlacementPackage {
        let layout = &self.paragraph.layout;
        let mut package = layout.box_placement(self.segment.source);
        for placement in &mut package.placements {
            placement.rect.y += self.paragraph.y;
        }
        package
    }
}

impl TextAreaUnifiedIfcRootPackage {
    pub(crate) fn segments(&self) -> impl Iterator<Item = PlacedSegment<'_>> {
        (self.paragraphs.iter().enumerate()).flat_map(move |(at, paragraph)| {
            let segments = self.segments_of(at);
            segments.map(move |(index, segment, child_key)| PlacedSegment {
                child_key,
                paragraph,
                segment,
                rects: paragraph.rects_of(index).collect(),
            })
        })
    }

    pub(crate) fn segment_of(&self, child_key: NodeKey) -> PlacedSegment<'_> {
        let mut segments = self.segments();
        let segment = segments.find(|segment| segment.child_key == Some(child_key));
        segment.expect("the child shows a segment")
    }

    /// The text laid out, a line for each paragraph.
    pub(crate) fn text(&self) -> String {
        let paragraphs = self.paragraphs.iter();
        let texts: Vec<_> = paragraphs.map(|it| it.layout.ifc.backing_text()).collect();
        texts.join("\n")
    }

    pub(crate) fn visual_line_rects(&self) -> Vec<Rect> {
        let mut rects = Vec::new();
        for paragraph in &self.paragraphs {
            rects.extend(paragraph.layout.lines.iter().map(|line| {
                paragraph.placed(Rect {
                    x: line.x,
                    y: line.y,
                    width: line.width,
                    height: line.height.max(1.0),
                })
            }));
        }
        rects
    }

    pub(crate) fn visual_caret_lines(&self) -> Vec<TextAreaUnifiedIfcCaretLine> {
        let mut lines = Vec::new();
        for paragraph in &self.paragraphs {
            for line in paragraph.layout.caret_lines() {
                let mut line = line.clone();
                line.y_top += paragraph.y;
                line.y_bottom += paragraph.y;
                for stop in &mut line.stops {
                    stop.char_index += paragraph.char_start;
                    stop.y_top += paragraph.y;
                }
                lines.push(line);
            }
        }
        lines
    }

    /// What the nodes of each projection get, and the top of what that is
    /// relative to.
    fn projection_plans(&self) -> impl Iterator<Item = (f32, &[InlineIfcNodeInstallOp])> {
        let is_part = |paragraph: usize, segment: usize| {
            let mut parts = self.split.iter().flat_map(|split| &split.parts);
            parts.any(|part| (part.paragraph, part.segment) == (paragraph, segment))
        };
        let whole = (self.paragraphs.iter().enumerate()).flat_map(move |(at, paragraph)| {
            (0..paragraph.layout.segments.len())
                .filter(move |&segment| !is_part(at, segment))
                .map(|segment| (paragraph.y, paragraph.layout.projection_plan(segment)))
        });
        let split = self.split.iter().map(|split| {
            let first = &self.paragraphs[split.parts[0].paragraph];
            (first.y, &split.plan[..])
        });
        whole.chain(split)
    }

    /// All that the text area draws itself, relative to the content.
    pub(crate) fn staged_text(&self) -> TextPassPreparedStagingInput {
        let text = self.drawn_text(0..self.paragraphs.len());
        text.map_or_else(
            || TextPassPreparedStagingInput {
                scale_factor: 1.0,
                glyphs: Vec::new(),
                rules: Vec::new(),
            },
            |text| (*text.glyphs).clone(),
        )
    }

    /// The boxes around projections, and whether each has the start and the end.
    pub(crate) fn projection_boxes(&self) -> Vec<(Rect, bool, bool)> {
        self.projection_plans()
            .flat_map(|(y, plan)| plan.iter().map(move |op| (y, op)))
            .flat_map(|(y, op)| op.span_boxes().iter().map(move |it| (y, it)))
            .map(|(y, it)| {
                let rect = Rect {
                    x: it.rect.x,
                    y: y + it.rect.y,
                    width: it.rect.width,
                    height: it.rect.height,
                };
                (rect, it.is_first_for_source, it.is_last_for_source)
            })
            .collect()
    }

    /// Where the glyphs are that a projection draws itself, or the text area
    /// does.
    pub(crate) fn glyph_positions(&self) -> Vec<[f32; 2]> {
        let staged = self.staged_text();
        let mut positions: Vec<_> = staged.glyphs.iter().map(|it| it.paint.local_pos).collect();
        for (y, plan) in self.projection_plans() {
            for op in plan {
                if let InlineIfcNodeInstallOp::Text {
                    paint_input,
                    paint_bounds,
                    ..
                } = op
                {
                    let staged = crate::view::inline_text_pass_adapter::inline_ifc_paint_input_to_text_pass_staging_input(paint_input, 1.0, 0, 1.0);
                    positions.extend(staged.glyphs.iter().map(|it| {
                        let [left, top] = it.paint.local_pos;
                        [paint_bounds.x + left, y + paint_bounds.y + top]
                    }));
                }
            }
        }
        positions.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])));
        positions
    }

    /// All that is laid out, a text for each paragraph.
    pub(crate) fn describe(&self) -> Vec<String> {
        let paragraphs = self.paragraphs.iter().map(|paragraph| {
            let layout = &paragraph.layout;
            let segments = 0..layout.segments.len();
            let rects: Vec<_> = segments.map(|at| layout.segment_rects(at)).collect();
            let mut staged = TextPassPreparedStagingInput {
                scale_factor: 1.0,
                glyphs: Vec::new(),
                rules: Vec::new(),
            };
            layout.stage_text(paragraph.y, &mut staged);
            let glyphs: Vec<_> = staged.glyphs.iter().map(|it| it.paint.local_pos).collect();
            format!(
                "{:?} at char {} and {}, child {}\n{:?}\n{:?}\n{rects:?}\n{:?}\n{glyphs:?}",
                layout.ifc.backing_text(),
                paragraph.char_start,
                paragraph.y,
                paragraph.first_child,
                layout.segments,
                layout.lines,
                layout.caret_lines(),
            )
        });
        let size = self.content_size();
        let sizes = format!("{size:?} {:?}", self.paint_overhang(size.height));
        let projections = self.projection_plans().map(|(y, plan)| {
            let texts = plan.iter().filter_map(|op| match op {
                InlineIfcNodeInstallOp::Text { lines, carets, .. } => Some((lines, carets.lines())),
                _ => None,
            });
            format!("{y} {:?}", texts.collect::<Vec<_>>())
        });
        let boxes = format!(
            "{:?}\n{:?}",
            self.projection_boxes(),
            self.glyph_positions()
        );
        paragraphs
            .chain(projections)
            .chain([boxes, sizes])
            .collect()
    }
}

impl TextArea {
    /// What is shown one after another, the text with its chars in the content.
    pub(crate) fn shown_pieces(&self) -> Vec<String> {
        let pieces = self.shown.pieces.iter().map(|piece| match piece {
            Piece::Text { chars, bytes, .. } => {
                format!("{:?} {chars:?}", &self.shown.text[bytes.clone()])
            }
            Piece::Preedit { at, .. } => format!("composed {:?} at {at}", self.ime_preedit),
            Piece::LineBreak { at } => format!("line break at {at}"),
            Piece::Projection { chars, .. } => format!("projection {chars:?}"),
            Piece::Atom { chars, .. } => format!("atom {chars:?}"),
        });
        pieces.collect()
    }

    /// Where the text area itself draws the text around `needle` that goes on
    /// up to a line break, a projection or an atom: a rect for each line.
    pub(crate) fn rects_of_text(&self, arena: &NodeArena, needle: &str) -> Vec<Rect> {
        let package = self.unified_inline_ifc_render_package(arena).unwrap();
        let holds_needle = |it: &PlacedSegment<'_>| {
            let text = it.paragraph.layout.ifc.backing_text();
            it.child_key.is_none() && text[it.segment.bytes.clone()].contains(needle)
        };
        let mut rects = package.segments().find(holds_needle).unwrap().rects;
        for rect in &mut rects {
            rect.x += self.layout_state.layout_position.x - self.scroll_x;
            rect.y += self.layout_state.layout_position.y - self.scroll_y;
        }
        rects
    }

    /// The package with nothing taken over from the last one.
    pub(crate) fn fresh_unified_package(
        &self,
        arena: &NodeArena,
    ) -> Option<TextAreaUnifiedIfcRootPackage> {
        let source = self.build_unified_inline_ifc_root_source(arena)?;
        Some(source.into_package(None, arena).0)
    }
}

impl TextArea {
    /// Between which heights of the window its own text is drawn.
    pub(crate) fn drawn_heights(&self, arena: &NodeArena) -> Range<f32> {
        let bounds = self
            .prepared_plain_shadow_text_payload(arena, [0.0; 2])
            .glyph_bounds;
        bounds.y..bounds.y + bounds.height
    }

    /// Which of its projections and atoms are not drawn.
    pub(crate) fn left_out_children(&self, arena: &NodeArena) -> Vec<bool> {
        let children = self.children.iter();
        children
            .filter(|&&key| {
                let node = arena.get(key).unwrap();
                node.element.as_any().is::<TextAreaProjectionSegment>()
            })
            .map(|&key| self.is_out_of_band(key, arena))
            .collect()
    }
}
