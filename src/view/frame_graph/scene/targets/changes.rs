//! Where a target does not show the same as in the last frame, for what
//! reads the picture behind it.

use super::{Composite, DrawState, Entry};
use crate::view::frame_graph::scene::bounds::{Bounds, moved};
use crate::view::frame_graph::scene::{Command, Scene};

/// From start to end, in physical pixels of a target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area {
    pub start: [f32; 2],
    pub end: [f32; 2],
}

/// Something that came, went or draws differently.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Change {
    pub area: Area,
    /// The first entry that is drawn on top of it.
    pub below: usize,
}

/// How a list differs from what it was in the last frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Changes {
    pub all: Vec<Change>,
    /// The list got longer or shorter. Otherwise an entry has the same ones
    /// below it only at the same index.
    pub is_resized: bool,
}

/// Where a command draws, in the coordinates of its segment.
pub(crate) type Extent<'a, C> = &'a dyn Fn(&Command<C>) -> Option<Bounds>;

impl Area {
    pub(crate) const EVERYWHERE: Self = Self {
        start: [f32::NEG_INFINITY; 2],
        end: [f32::INFINITY; 2],
    };

    fn overlaps(&self, other: &Self) -> bool {
        (0..2).all(|axis| self.start[axis] < other.end[axis] && other.start[axis] < self.end[axis])
    }

    /// What an entry of a target can change there. `scale` turns logical
    /// pixels of the target into physical ones.
    pub(super) fn of<C>(
        entry: &Entry,
        scene: &Scene<C>,
        extent: Extent<'_, C>,
        scale: f32,
    ) -> Self {
        let (bounds, scissor) = match entry {
            Entry::Draw(draw) => {
                let bounds = scene.command(draw.command).and_then(extent);
                (placed(bounds, &draw.state), draw.state.scissor)
            }
            // What is drawn inside shows or hides there.
            Entry::PushMask(mask) | Entry::PopMask(mask) => {
                let rect = mask.rect;
                let bounds = [rect.x, rect.y, rect.width, rect.height];
                (placed(Some(bounds), &mask.state), mask.state.scissor)
            }
            Entry::Composite(composite) => (enclosing(composite), composite.scissor),
            Entry::Layer(layer) => (None, layer.scissor),
        };
        let mut area = bounds.map_or(Self::EVERYWHERE, |[x, y, width, height]| Self {
            // No command draws further than a pixel outside.
            start: [x, y].map(|start| start * scale - 1.0),
            end: [x + width, y + height].map(|end| end * scale + 1.0),
        });
        if let Some([x, y, width, height]) = scissor {
            let (from, size) = ([x, y], [width, height]);
            for axis in 0..2 {
                let start = from[axis] as f32;
                area.start[axis] = area.start[axis].max(start);
                area.end[axis] = area.end[axis].min(start + size[axis] as f32);
            }
        }
        area
    }
}

fn placed(bounds: Option<Bounds>, state: &DrawState) -> Option<Bounds> {
    moved(state.placement.apply(bounds?)?, state.delta)
}

fn enclosing(composite: &Composite) -> Option<Bounds> {
    let Some(corners) = composite.quad else {
        return Some(composite.destination);
    };
    let ends = |pick: fn(f32, f32) -> f32| {
        let [first, rest @ ..] = corners;
        let both = |[x, y]: [f32; 2], [a, b]: [f32; 2]| [pick(x, a), pick(y, b)];
        rest.into_iter().fold(first, both)
    };
    let ([x, y], [right, bottom]) = (ends(f32::min), ends(f32::max));
    let bounds = [x, y, right - x, bottom - y];
    bounds.iter().all(|it| it.is_finite()).then_some(bounds)
}

impl Changes {
    pub(super) fn everything() -> Self {
        let everything = Change {
            area: Area::EVERYWHERE,
            below: 0,
        };
        Self {
            all: vec![everything],
            is_resized: true,
        }
    }

    /// What takes the place of `old` at `index` draws differently.
    pub(super) fn replace(&mut self, index: usize, old: Area, new: Area) {
        let below = index + 1;
        self.all
            .extend([old, new].map(|area| Change { area, below }));
    }

    /// `is_same` tells whether two entries, one of each list, draw the same.
    pub(super) fn between(
        old: &[Area],
        new: &[Area],
        is_same: impl Fn(usize, usize) -> bool,
    ) -> Self {
        let mut changes = Self::default();
        if old.len() == new.len() {
            for index in (0..new.len()).filter(|&index| !is_same(index, index)) {
                changes.replace(index, old[index], new[index]);
            }
            return changes;
        }
        changes.is_resized = true;
        let shorter = old.len().min(new.len());
        let start = (0..shorter).take_while(|&at| is_same(at, at)).count();
        let end = (1..=shorter - start)
            .take_while(|&at| is_same(old.len() - at, new.len() - at))
            .count();
        let gone = old[start..old.len() - end]
            .iter()
            .map(|&area| Change { area, below: start });
        let came = (start..new.len() - end).map(|index| Change {
            area: new[index],
            below: index + 1,
        });
        changes.all.extend(gone.chain(came));
        changes
    }

    /// Whether anything below the entry at `index` changed in `area`.
    pub(super) fn reach(&self, area: &Area, index: usize) -> bool {
        let mut below = self.all.iter().filter(|change| change.below <= index);
        below.any(|change| change.area.overlaps(area))
    }
}
