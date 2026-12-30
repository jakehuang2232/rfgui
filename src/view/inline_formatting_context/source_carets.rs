use super::*;
use smallvec::SmallVec;
use std::cell::OnceCell;
use std::rc::Rc;

/// The caret positions of one text source, computed when first asked for. The
/// text may be in several contexts, one below the other.
/// Only clicks, carets and selections read them, so a text that is only
/// shown never pays for a stop at each of its characters.
pub(crate) struct InlineIfcSourceCarets {
    texts: SmallVec<[(Rc<InlineIfcShaped>, InlineIfcSourceId); 1]>,
    lines: OnceCell<Vec<Vec<f32>>>,
}

impl InlineIfcSourceCarets {
    /// For each visual line of the source, one x per caret stop in text
    /// order, in the content coordinates of the formatting context.
    pub(crate) fn lines(&self) -> &[Vec<f32>] {
        self.lines.get_or_init(|| {
            // Contexts of its own, so that what they derive on the way is
            // dropped with them.
            let texts = self.texts.iter();
            texts
                .flat_map(|(shaped, source)| {
                    InlineFormattingContext::from_shaped(Rc::clone(shaped))
                        .caret_xs_by_line(*source)
                })
                .collect()
        })
    }

    /// Those of a text that goes on from one part to the next.
    pub(crate) fn joined(parts: &[&Self]) -> Self {
        Self {
            texts: parts.iter().flat_map(|part| part.texts.clone()).collect(),
            lines: OnceCell::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn is_computed_for_test(&self) -> bool {
        self.lines.get().is_some()
    }
}

/// How far the caret stops of one source reach on one visual line: the stops
/// at its lowest and at its highest byte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineIfcCaretExtent {
    pub(crate) line_index: usize,
    pub(crate) source: InlineIfcSourceId,
    pub(crate) first_byte: usize,
    pub(crate) first_x: f32,
    pub(crate) last_byte: usize,
    pub(crate) last_x: f32,
}

/// A place a caret stop may be at. Without `placed` the text decides where it
/// is, and whether it is on this line at all.
pub(super) struct InlineIfcCaretCandidate {
    pub(super) line_index: usize,
    pub(super) byte_index: usize,
    pub(super) affinity: InlineIfcCaretAffinity,
    pub(super) is_line_head: bool,
    pub(super) is_line_tail: bool,
    pub(super) is_soft_wrap_boundary: bool,
    pub(super) placed: Option<InlineIfcPlacedCaret>,
}

#[derive(Clone, Copy)]
pub(super) struct InlineIfcPlacedCaret {
    pub(super) source: InlineIfcSourceId,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) height: f32,
}

impl InlineFormattingContext {
    pub(crate) fn carets_for_source(&self, source: InlineIfcSourceId) -> InlineIfcSourceCarets {
        InlineIfcSourceCarets {
            texts: smallvec::smallvec![(Rc::clone(&self.shaped), source)],
            lines: OnceCell::new(),
        }
    }

    fn caret_xs_by_line(&self, source: InlineIfcSourceId) -> Vec<Vec<f32>> {
        let mut lines: Vec<(usize, Vec<(usize, f32)>)> = Vec::new();
        for stop in self
            .visual_caret_stops_ref()
            .iter()
            .filter(|stop| stop.source == source)
        {
            match lines.binary_search_by_key(&stop.line_index, |(line_index, _)| *line_index) {
                Ok(index) => lines[index].1.push((stop.byte_index, stop.x)),
                Err(index) => {
                    lines.insert(index, (stop.line_index, vec![(stop.byte_index, stop.x)]));
                }
            }
        }
        lines
            .into_iter()
            .map(|(_, mut stops)| {
                stops.sort_by_key(|(byte, _)| *byte);
                stops.dedup_by_key(|(byte, _)| *byte);
                stops.into_iter().map(|(_, x)| x).collect()
            })
            .collect()
    }

    /// The caret extents of `source`, by line. They equal the ends of its
    /// caret stops, without the positions of the stops in between.
    pub(crate) fn caret_extents_for_source(
        &self,
        source: InlineIfcSourceId,
    ) -> impl Iterator<Item = &InlineIfcCaretExtent> {
        let extents = self.caret_extents();
        let first = extents.partition_point(|extent| extent.source.0 < source.0);
        (extents[first..].iter()).take_while(move |extent| extent.source == source)
    }

    /// Sorted by source, those of a source by line.
    pub(super) fn caret_extents(&self) -> &[InlineIfcCaretExtent] {
        self.caret_extents_cache
            .get_or_init(|| self.compute_caret_extents())
    }

    fn compute_caret_extents(&self) -> Vec<InlineIfcCaretExtent> {
        // Two for each glyph, and the ends of the lines.
        let mut candidates = Vec::with_capacity(self.glyph_boxes().len() * 2 + 4);
        self.visit_caret_candidates(|candidate| {
            let source = match candidate.placed {
                Some(placed) => Some(placed.source),
                None => self.source_for_caret_byte(candidate.byte_index, candidate.affinity),
            };
            if let Some(source) = source {
                candidates.push((source, candidate));
            }
        });
        // Stable: of the stops at one byte the first one counts.
        candidates.sort_by_key(|(source, candidate)| {
            (candidate.line_index, source.0, candidate.byte_index)
        });

        let mut extents = Vec::new();
        for group in candidates.chunk_by(|(a_source, a), (b_source, b)| {
            a.line_index == b.line_index && a_source == b_source
        }) {
            let Some((first_byte, first_x)) = self.first_caret_on_line(group) else {
                continue;
            };
            let (last_byte, last_x) = group
                .chunk_by(|(_, a), (_, b)| a.byte_index == b.byte_index)
                .rev()
                .find_map(|same_byte| self.first_caret_on_line(same_byte))
                .unwrap_or((first_byte, first_x));
            let (source, candidate) = &group[0];
            extents.push(InlineIfcCaretExtent {
                line_index: candidate.line_index,
                source: *source,
                first_byte,
                first_x,
                last_byte,
                last_x,
            });
        }
        extents.sort_by_key(|extent: &InlineIfcCaretExtent| extent.source.0);
        into_exact_vec(extents)
    }

    /// The byte and x of the first candidate that is on its line.
    fn first_caret_on_line(
        &self,
        candidates: &[(InlineIfcSourceId, InlineIfcCaretCandidate)],
    ) -> Option<(usize, f32)> {
        candidates.iter().find_map(|(_, candidate)| {
            let byte_index = candidate.byte_index;
            if let Some(placed) = candidate.placed {
                return Some((byte_index, placed.x));
            }
            let (x, y) = self.caret_position(byte_index, candidate.affinity);
            let line_index = self.line_index_for_cursor_y(y)?;
            (candidate.is_soft_wrap_boundary || line_index == candidate.line_index)
                .then_some((byte_index, x))
        })
    }

    /// Where the caret is, without an index of all clusters when the text is
    /// plain: Parley finds the few places layout asks for there.
    fn caret_position(&self, byte_index: usize, affinity: InlineIfcCaretAffinity) -> (f32, f32) {
        let mut texts =
            (self.source_ranges.iter()).filter(|source| source.kind == InlineIfcSourceKind::Text);
        let is_plain = self.inline_boxes.is_empty() && texts.nth(1).is_none();
        if is_plain && self.caret_index_cache.get().is_none() {
            let cursor =
                ParleyCursor::from_byte_index(&self.layout, byte_index, affinity.to_parley())
                    .geometry(&self.layout, 0.0);
            return (cursor.x0 as f32, cursor.y0 as f32);
        }
        let rect = self.caret_rect(byte_index, affinity);
        (rect.x, rect.y)
    }
}
