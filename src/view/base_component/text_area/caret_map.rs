//! `CaretNavigationMap` — single source of truth for TextArea caret
//! geometry, vertical navigation, and pointer hit-test.
//!
//! See `docs/design/textarea-caret-navigation.md` for the design.
//!
//! It is made of the stops of the paragraphs around the place that is asked
//! about: the text in them has a stop at each char, a projection those of
//! the text in it, and an atom one at each end of its box.

use std::ops::Range;

use crate::platform::word_segmenter::word_segmenter;
use crate::view::base_component::Text;
use crate::view::node_arena::{NodeArena, NodeKey};

use super::TextArea;
use super::edit::byte_index_at_char;
use super::inline_ifc::{TextAreaUnifiedIfcRootPackage, TextAreaUnifiedIfcSourceKind};
use super::projection::projection_text;

pub(super) struct CaretNavigationMapCache {
    origin_bits: [u32; 2],
    /// What the children were made of: the text in a projection can move
    /// inside its box, which leaves the package as it is.
    source_revision: u64,
    paragraphs: Range<usize>,
    map: std::rc::Rc<CaretNavigationMap>,
}

/// One caret stop in screen coordinates. `char_index` is in the root
/// content's char space (i.e. directly comparable with
/// `TextArea::cursor_char`).
#[derive(Clone, Copy, Debug)]
pub(super) struct CaretStop {
    pub char_index: usize,
    pub x: f32,
    pub y_top: f32,
    pub height: f32,
    pub affinity: Option<CaretAffinity>,
}

/// One visual line — a contiguous horizontal band of caret stops the user
/// would consider a single row when pressing Up / Down.
#[derive(Clone, Debug)]
pub(super) struct CaretVisualLine {
    pub y_top: f32,
    pub y_bottom: f32,
    pub stops: Vec<CaretStop>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum VerticalDirection {
    Up,
    Down,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct VerticalTarget {
    pub char_index: usize,
    pub affinity: CaretAffinity,
}

/// Caret affinity at a soft-wrap boundary. `Downstream` = caret renders
/// at the start of the **lower** visual line (the char's own glyph);
/// `Upstream` = caret sticks to the **end** of the upper line. Mirrors
/// Cocoa's `NSSelectionAffinity` and Flutter's `TextAffinity`.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum CaretAffinity {
    Upstream,
    Downstream,
}

impl Default for CaretAffinity {
    fn default() -> Self {
        Self::Downstream
    }
}

#[derive(Default, Debug)]
pub(super) struct CaretNavigationMap {
    pub(super) lines: Vec<CaretVisualLine>,
}

impl CaretNavigationMap {
    /// The map of the lines around `char_index`: those of its paragraph and of
    /// the ones next to it.
    pub(super) fn around_char(
        text_area: &TextArea,
        arena: &NodeArena,
        char_index: usize,
    ) -> std::rc::Rc<Self> {
        Self::around(text_area, arena, |package| {
            package.paragraph_of_char(char_index)
        })
    }

    /// The map of the lines around `y` on the screen.
    pub(super) fn around_y(text_area: &TextArea, arena: &NodeArena, y: f32) -> std::rc::Rc<Self> {
        let y = y - (text_area.layout_state.layout_position.y - text_area.scroll_y);
        Self::around(text_area, arena, |package| package.paragraph_at(y))
    }

    fn around(
        text_area: &TextArea,
        arena: &NodeArena,
        paragraph: impl FnOnce(&TextAreaUnifiedIfcRootPackage) -> usize,
    ) -> std::rc::Rc<Self> {
        let Some(package) = text_area.unified_inline_ifc_render_package(arena) else {
            return Default::default();
        };
        let at = paragraph(&package);
        let end = (at + 2).min(package.paragraphs.len());
        Self::of_paragraphs(text_area, arena, &package, at.saturating_sub(1)..end)
    }

    /// The map of all lines.
    #[cfg(test)]
    pub(super) fn build(text_area: &TextArea, arena: &NodeArena) -> std::rc::Rc<Self> {
        let Some(package) = text_area.unified_inline_ifc_render_package(arena) else {
            return Default::default();
        };
        Self::of_paragraphs(text_area, arena, &package, 0..package.paragraphs.len())
    }

    /// Visual lines that share a vertical band are normalized so a
    /// sentence split across text and projections still navigates as one row.
    fn of_paragraphs(
        text_area: &TextArea,
        arena: &NodeArena,
        package: &TextAreaUnifiedIfcRootPackage,
        paragraphs: Range<usize>,
    ) -> std::rc::Rc<Self> {
        let origin_x = text_area.layout_state.layout_position.x - text_area.scroll_x;
        let origin_y = text_area.layout_state.layout_position.y - text_area.scroll_y;
        let origin_bits = [origin_x.to_bits(), origin_y.to_bits()];
        let source_revision = text_area.unified_ifc_source_revision.get();
        if let Some(cached) = package.caret_navigation_map_cache.borrow().as_ref()
            && cached.origin_bits == origin_bits
            && cached.source_revision == source_revision
            && cached.paragraphs == paragraphs
        {
            return cached.map.clone();
        }
        let mut lines = Vec::new();
        for paragraph in &package.paragraphs[paragraphs.clone()] {
            let origin_y = origin_y + paragraph.y;
            let caret_lines = paragraph.layout.caret_lines().iter();
            lines.extend(caret_lines.map(|line| {
                CaretVisualLine {
                    y_top: origin_y + line.y_top,
                    y_bottom: origin_y + line.y_bottom,
                    stops: line
                        .stops
                        .iter()
                        .map(|stop| CaretStop {
                            char_index: paragraph.char_start + stop.char_index,
                            x: origin_x + stop.x,
                            y_top: origin_y + stop.y_top,
                            height: stop.height,
                            affinity: Some(stop.affinity),
                        })
                        .collect(),
                }
            }));
        }
        for index in paragraphs.clone() {
            place_stops_at_projected_text(&mut lines, package, index, origin_y, arena);
        }
        if !text_area.content.is_ascii() {
            // The caret never goes inside what is seen as one character.
            let content = &text_area.content;
            let start = package.paragraphs[paragraphs.start].char_start;
            let from = &content[byte_index_at_char(content, start)..];
            let shown = match package.paragraphs.get(paragraphs.end) {
                Some(next) => &from[..byte_index_at_char(from, next.char_start - start)],
                None => from,
            };
            let boundaries = word_segmenter().grapheme_boundaries_char_indices(shown);
            for line in &mut lines {
                line.stops.retain(|stop| {
                    (stop.char_index.checked_sub(start))
                        .is_some_and(|at| boundaries.binary_search(&at).is_ok())
                });
            }
            lines.retain(|line| !line.stops.is_empty());
        }
        normalize_caret_navigation_lines(&mut lines);
        let map = std::rc::Rc::new(Self { lines });
        *package.caret_navigation_map_cache.borrow_mut() = Some(CaretNavigationMapCache {
            origin_bits,
            source_revision,
            paragraphs,
            map: map.clone(),
        });
        map
    }

    pub(super) fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Find the visual line index that owns `char_index`. Boundary
    /// chars shared by two lines (soft-wrap point) resolve via
    /// `affinity`: `Upstream` → upper line, `Downstream` → lower line
    /// (`cursor == range.end` belongs to the following sibling).
    pub(super) fn line_index_for_char(
        &self,
        char_index: usize,
        affinity: CaretAffinity,
    ) -> Option<usize> {
        let mut found: Option<usize> = None;
        for (idx, line) in self.lines.iter().enumerate() {
            if line.stops.iter().any(|s| s.char_index == char_index) {
                match affinity {
                    CaretAffinity::Upstream => {
                        if found.is_none() {
                            found = Some(idx);
                        }
                    }
                    CaretAffinity::Downstream => {
                        found = Some(idx);
                    }
                }
            }
        }
        found
    }

    /// First char on the visual line that owns `char_index`. Used by
    /// macOS Cmd+Left to jump to the wrap-aware line head (vs paragraph
    /// head, which is `\n`-based).
    pub(super) fn visual_line_home_for_char(
        &self,
        char_index: usize,
        affinity: CaretAffinity,
    ) -> Option<usize> {
        let idx = self.line_index_for_char(char_index, affinity)?;
        self.lines[idx].stops.first().map(|s| s.char_index)
    }

    /// Last char on the visual line that owns `char_index`. Used by
    /// macOS Cmd+Right.
    pub(super) fn visual_line_end_for_char(
        &self,
        char_index: usize,
        affinity: CaretAffinity,
    ) -> Option<usize> {
        let idx = self.line_index_for_char(char_index, affinity)?;
        self.lines[idx].stops.last().map(|s| s.char_index)
    }

    pub(super) fn caret_stop_for_char(
        &self,
        char_index: usize,
        affinity: CaretAffinity,
    ) -> Option<CaretStop> {
        let line_idx = self.line_index_for_char(char_index, affinity)?;
        let line = &self.lines[line_idx];
        // Per-line dedup keeps a single stop per char_index, so a
        // straight find suffices once `affinity` has picked the right
        // line.
        line.stops
            .iter()
            .find(|s| s.char_index == char_index)
            .copied()
    }

    /// Pointer hit-test: `(x, y)` screen → root-content char index, in
    /// the same three-step shape as the design note —
    /// (1) pick a visual line by `y`, (2) pick the nearest stop by `x`
    /// within that line, (3) return its `char_index`. Clicks above the
    /// first / below the last line clamp to the nearest line. Returns
    /// `None` only when the map is empty (no children at all).
    /// Nearest line by vertical distance. `vertical_distance` returns 0
    /// inside the band, so clicks landing inside a line win outright. Stable
    /// order (insertion / y_top sort) breaks ties at a shared edge in favor of
    /// the upper line.
    fn line_nearest(&self, y: f32) -> Option<(usize, &CaretVisualLine)> {
        self.lines.iter().enumerate().min_by(|(_, a), (_, b)| {
            vertical_distance(a, y)
                .partial_cmp(&vertical_distance(b, y))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    }

    /// The char shown at a point, or the nearest one of its line. That is not
    /// always the one after the nearest stop: the right half of a char is
    /// closer to the stop behind it. A line without text gives where it starts.
    pub(super) fn char_at_point(&self, x: f32, y: f32) -> Option<usize> {
        let stops = &self.line_nearest(y)?.1.stops;
        let after = stops
            .partition_point(|stop| stop.x <= x)
            .clamp(1, stops.len().saturating_sub(1).max(1));
        let before = stops.get(after - 1)?.char_index;
        // Text may run from right to left.
        Some(
            stops
                .get(after)
                .map_or(before, |stop| before.min(stop.char_index)),
        )
    }

    pub(super) fn pointer_target(&self, x: f32, y: f32) -> Option<VerticalTarget> {
        let (line_idx, line) = self.line_nearest(y)?;
        // Nearest stop by horizontal distance. Stops are sorted
        // by `x` after build / dedup, so a linear scan is fine.
        let stop = line.stops.iter().min_by(|a, b| {
            let ad = (a.x - x).abs();
            let bd = (b.x - x).abs();
            ad.partial_cmp(&bd)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.char_index.cmp(&b.char_index))
        })?;
        Some(VerticalTarget {
            char_index: stop.char_index,
            affinity: self.affinity_for_char_on_line(stop.char_index, line_idx),
        })
    }

    pub(super) fn vertical_target(
        &self,
        current_char: usize,
        current_affinity: CaretAffinity,
        sticky_x: f32,
        direction: VerticalDirection,
    ) -> Option<usize> {
        self.vertical_target_with_affinity(current_char, current_affinity, sticky_x, direction)
            .map(|target| target.char_index)
    }

    pub(super) fn vertical_target_with_affinity(
        &self,
        current_char: usize,
        current_affinity: CaretAffinity,
        sticky_x: f32,
        direction: VerticalDirection,
    ) -> Option<VerticalTarget> {
        let current_line = self.line_index_for_char(current_char, current_affinity)?;
        let target_idx = match direction {
            VerticalDirection::Up => current_line.checked_sub(1)?,
            VerticalDirection::Down => {
                let next = current_line + 1;
                if next >= self.lines.len() {
                    return None;
                }
                next
            }
        };
        let line = &self.lines[target_idx];
        // Snap to nearest x. Stops are sorted by x; linear scan is fine —
        // visual lines rarely exceed a few hundred glyphs.
        let mut best: Option<&CaretStop> = None;
        let mut best_d = f32::INFINITY;
        for stop in line.stops.iter() {
            let d = (stop.x - sticky_x).abs();
            if d < best_d {
                best_d = d;
                best = Some(stop);
            }
        }
        let stop = best?;
        Some(VerticalTarget {
            char_index: stop.char_index,
            affinity: self.affinity_for_char_on_line(stop.char_index, target_idx),
        })
    }

    fn affinity_for_char_on_line(&self, char_index: usize, line_idx: usize) -> CaretAffinity {
        if let Some(affinity) = self
            .lines
            .get(line_idx)
            .and_then(|line| line.stops.iter().find(|stop| stop.char_index == char_index))
            .and_then(|stop| stop.affinity)
        {
            return affinity;
        }

        let first = self
            .lines
            .iter()
            .position(|line| line.stops.iter().any(|s| s.char_index == char_index));
        let last = self
            .lines
            .iter()
            .rposition(|line| line.stops.iter().any(|s| s.char_index == char_index));

        match (first, last) {
            (Some(first), Some(last)) if first != last && line_idx == first => {
                CaretAffinity::Upstream
            }
            _ => CaretAffinity::Downstream,
        }
    }
}

#[cfg(test)]
mod tests;

/// A projection that is a box with several lines of text in it.
struct LinesInBox {
    chars: Range<usize>,
    lines: Vec<CaretVisualLine>,
    /// The line the box is on, and the middle of the text beside it.
    around: usize,
    middle: f32,
}

/// The unified package spreads the stops in a projection that is a box evenly.
/// This moves those of the paragraph at `index` to the chars of its text, where
/// the caret is drawn. The lines of text in a box become lines of the map, and
/// what is beside the box is on the one it is level with. `origin_y` is that of
/// the content.
fn place_stops_at_projected_text(
    lines: &mut Vec<CaretVisualLine>,
    package: &TextAreaUnifiedIfcRootPackage,
    index: usize,
    origin_y: f32,
    arena: &NodeArena,
) {
    let paragraph = &package.paragraphs[index];
    let mut boxes: Vec<LinesInBox> = Vec::new();
    for (_, segment, key) in package.segments_of(index) {
        let Some(key) = key else {
            continue;
        };
        let start = paragraph.char_start + segment.chars.start;
        let chars = start..start + segment.chars.len();
        if chars.len() < 2 || segment.kind != TextAreaUnifiedIfcSourceKind::ProjectionBox {
            continue;
        }
        let Some(text) = projection_text_lines(arena, key, chars.start, chars.len()) else {
            continue;
        };
        // The stops at both ends are those of the box.
        let is_inside =
            |stop: &CaretStop| chars.start < stop.char_index && stop.char_index < chars.end;
        let holds_box = |line: &CaretVisualLine| line.stops.iter().any(is_inside);
        let Some(around) = lines.iter().position(holds_box) else {
            continue;
        };
        let stops = &mut lines[around].stops;
        if let [text] = text.as_slice() {
            for stop in stops.iter_mut().filter(|stop| is_inside(stop)) {
                if let Some(at) = text.stops.get(stop.char_index - chars.start) {
                    stop.x = at.x;
                }
            }
            continue;
        }
        stops.retain(|stop| !is_inside(stop));
        boxes.push(LinesInBox {
            around,
            middle: origin_y + paragraph.y + paragraph.layout.text_middle(segment.source),
            chars,
            lines: text,
        });
    }

    for boxes in boxes.chunk_by_mut(|a, b| a.around == b.around) {
        let LinesInBox { around, middle, .. } = boxes[0];
        let distance = |line: &CaretVisualLine| ((line.y_top + line.y_bottom) / 2.0 - middle).abs();
        let level = boxes
            .iter_mut()
            .flat_map(|it| it.lines.iter_mut().map(|line| (&it.chars, line)))
            .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)));
        if let Some((chars, line)) = level {
            line.stops
                .retain(|stop| stop.char_index != chars.start && stop.char_index != chars.end);
            lines[around].y_top = line.y_top;
            lines[around].y_bottom = line.y_bottom;
        }
        let inside = boxes.iter_mut().flat_map(|it| it.lines.drain(..));
        lines.extend(inside.filter(|line| !line.stops.is_empty()));
    }
}

/// The caret stops in the text of the projection `root_key`, by line. `None`
/// when it does not show just its `span` chars of the content: what is composed
/// in it is there too, until the next layout.
fn projection_text_lines(
    arena: &NodeArena,
    root_key: NodeKey,
    char_offset: usize,
    span: usize,
) -> Option<Vec<CaretVisualLine>> {
    let text_key = projection_text(arena, root_key)?;
    let lines = arena.with_element_taken_ref(text_key, |el, _| {
        let text = el.as_any().downcast_ref::<Text>()?;
        (text.content().chars().count() == span).then(|| text.visual_caret_screen_lines())
    })??;
    let lines: Vec<_> = lines
        .into_iter()
        .map(|line| CaretVisualLine {
            y_top: line.y_top,
            y_bottom: line.y_bottom,
            stops: line
                .stops
                .into_iter()
                .map(|stop| CaretStop {
                    char_index: char_offset + stop.local_char,
                    x: stop.x,
                    y_top: stop.y_top,
                    height: stop.height,
                    affinity: None,
                })
                .collect(),
        })
        .filter(|line| !line.stops.is_empty())
        .collect();
    (!lines.is_empty()).then_some(lines)
}

fn vertical_distance(line: &CaretVisualLine, y: f32) -> f32 {
    if y < line.y_top {
        line.y_top - y
    } else if y > line.y_bottom {
        y - line.y_bottom
    } else {
        0.0
    }
}

fn merge_visual_lines(lines: Vec<CaretVisualLine>) -> Vec<CaretVisualLine> {
    let mut out: Vec<CaretVisualLine> = Vec::with_capacity(lines.len());
    for line in lines {
        let merge_into_last = out
            .last()
            .map(|last| {
                // Same band when vertical extents overlap by more than
                // half of the smaller line's height — keeps stacked runs
                // separate while still merging side-by-side runs that
                // share a y_top within a few pixels of float drift.
                let smaller = (last.y_bottom - last.y_top)
                    .min(line.y_bottom - line.y_top)
                    .max(1.0);
                let overlap_top = last.y_top.max(line.y_top);
                let overlap_bottom = last.y_bottom.min(line.y_bottom);
                let overlap = (overlap_bottom - overlap_top).max(0.0);
                overlap >= smaller * 0.5
            })
            .unwrap_or(false);
        if merge_into_last {
            let last = out.last_mut().expect("checked above");
            last.y_top = last.y_top.min(line.y_top);
            last.y_bottom = last.y_bottom.max(line.y_bottom);
            last.stops.extend(line.stops);
        } else {
            out.push(line);
        }
    }
    out
}

fn normalize_caret_navigation_lines(lines: &mut Vec<CaretVisualLine>) {
    lines.sort_by(|a, b| {
        a.y_top
            .partial_cmp(&b.y_top)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let merged = merge_visual_lines(std::mem::take(lines));
    *lines = merged;
    let mut kept_at = rustc_hash::FxHashMap::default();
    for line in lines.iter_mut() {
        line.stops
            .sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
        kept_at.clear();
        let mut deduped: Vec<CaretStop> = Vec::with_capacity(line.stops.len());
        for stop in line.stops.drain(..) {
            match kept_at.entry(stop.char_index) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(deduped.len());
                    deduped.push(stop);
                }
                std::collections::hash_map::Entry::Occupied(entry) => {
                    let existing = &mut deduped[*entry.get()];
                    if stop.x > existing.x {
                        *existing = stop;
                    }
                }
            }
        }
        line.stops = deduped;
        for stop in line.stops.iter_mut() {
            stop.y_top = line.y_top;
            stop.height = (line.y_bottom - line.y_top).max(1.0);
        }
    }
}
