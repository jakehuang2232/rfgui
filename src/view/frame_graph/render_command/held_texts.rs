use std::ops::Range;

use super::*;

/// Texts whose drawing waits for more texts to share a draw with.
///
/// They may wait while nothing is drawn where they are, as the order of what
/// does not overlap cannot be seen.
#[derive(Default)]
pub(super) struct HeldTexts {
    ranges: Vec<Range<usize>>,
    /// Where each text is, and each [`GROUP`] of them, so that a check looks
    /// at the texts of few groups.
    texts: Vec<Extent>,
    groups: Vec<Extent>,
}

const GROUP: usize = 16;
/// Bounds what a check costs.
const LIMIT: usize = 64 * GROUP;

impl HeldTexts {
    pub(super) fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    pub(super) fn is_full(&self) -> bool {
        self.texts.len() == LIMIT
    }

    /// Holds the text at `index`, which is drawn after the ones held already.
    pub(super) fn hold(&mut self, index: usize, bounds: Option<Rect>) {
        match self.ranges.last_mut() {
            Some(range) if range.end == index => range.end += 1,
            _ => self.ranges.push(index..index + 1),
        }
        let extent = Extent::of(bounds);
        if self.texts.len().is_multiple_of(GROUP) {
            self.groups.push(extent);
        } else if let Some(group) = self.groups.last_mut() {
            *group = group.union(extent);
        }
        self.texts.push(extent);
    }

    /// Whether drawing within `bounds`, give or take `margin`, may draw over a
    /// held text.
    pub(super) fn is_touched_by(&self, bounds: Option<Rect>, margin: f32) -> bool {
        let extent = Extent::of(bounds).grown(margin);
        std::iter::zip(&self.groups, self.texts.chunks(GROUP)).any(|(group, texts)| {
            group.overlaps(extent) && texts.iter().any(|text| text.overlaps(extent))
        })
    }

    /// Lets go of the texts, in drawing order.
    pub(super) fn release(&mut self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.texts.clear();
        self.groups.clear();
        self.ranges.drain(..)
    }
}

#[derive(Clone, Copy)]
struct Extent {
    min: [f32; 2],
    max: [f32; 2],
}

impl Extent {
    /// Everywhere, if it is not known where.
    fn of(bounds: Option<Rect>) -> Self {
        match bounds {
            Some(Rect {
                x,
                y,
                width,
                height,
            }) => Self {
                min: [x, y],
                max: [x + width, y + height],
            },
            None => Self {
                min: [f32::NEG_INFINITY; 2],
                max: [f32::INFINITY; 2],
            },
        }
    }

    fn grown(self, margin: f32) -> Self {
        Self {
            min: self.min.map(|value| value - margin),
            max: self.max.map(|value| value + margin),
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            min: [0, 1].map(|axis| self.min[axis].min(other.min[axis])),
            max: [0, 1].map(|axis| self.max[axis].max(other.max[axis])),
        }
    }

    fn overlaps(self, other: Self) -> bool {
        [0, 1]
            .iter()
            .all(|&axis| self.min[axis] < other.max[axis] && other.min[axis] < self.max[axis])
    }
}
