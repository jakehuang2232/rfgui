//! Clip rectangles in whole logical pixels of the viewport.

use glam::Vec2;
use rustc_hash::FxHashMap;

use super::error::{ResolveError, Resolved};
use super::positions::Positions;
use super::properties::{self, PropertySource};
use crate::view::base_component::{Rect, exact_logical_scissor_for_rect};
use crate::view::compositor::property_tree::{ClipBehavior, ClipNodeId};

/// One clip without the ones above it. The rectangle is x, y, width, height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlacedClip {
    pub scissor: [u32; 4],
    pub behavior: ClipBehavior,
}

/// What clipping leaves visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipArea {
    Unclipped,
    /// x, y, width, height; never empty.
    Scissor([u32; 4]),
    Empty,
}

impl ClipArea {
    fn new(scissor: [u32; 4]) -> Self {
        if scissor[2] == 0 || scissor[3] == 0 {
            Self::Empty
        } else {
            Self::Scissor(scissor)
        }
    }

    pub(crate) fn intersect(self, scissor: [u32; 4]) -> Self {
        let [x, y, width, height] = match self {
            Self::Unclipped => return Self::new(scissor),
            Self::Empty => return Self::Empty,
            Self::Scissor(current) => current,
        };
        let [left, width] = overlap([x, width], [scissor[0], scissor[2]]);
        let [top, height] = overlap([y, height], [scissor[1], scissor[3]]);
        Self::new([left, top, width, height])
    }
}

/// What two areas share.
impl std::ops::BitAnd for ClipArea {
    type Output = Self;

    fn bitand(self, other: Self) -> Self {
        match other {
            Self::Unclipped => self,
            Self::Scissor(scissor) => self.intersect(scissor),
            Self::Empty => Self::Empty,
        }
    }
}

/// The span two spans share. Each is a start and a length.
fn overlap(a: [u32; 2], b: [u32; 2]) -> [u32; 2] {
    let end = |[start, length]: [u32; 2]| u64::from(start) + u64::from(length);
    let start = a[0].max(b[0]);
    let length = end(a).min(end(b)).saturating_sub(u64::from(start));
    [start, u32::try_from(length).unwrap_or(u32::MAX)]
}

/// A whole clip chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FoldedClip {
    pub area: ClipArea,
    /// A clip in the chain replaces everything above it, including a scissor
    /// that comes from outside the scene.
    pub severs_incoming: bool,
}

impl FoldedClip {
    pub(super) const UNCLIPPED: Self = Self {
        area: ClipArea::Unclipped,
        severs_incoming: false,
    };

    /// The area under a scissor from outside the scene.
    pub(crate) fn within(self, incoming: Option<[u32; 4]>) -> ClipArea {
        match incoming {
            Some(scissor) if !self.severs_incoming => self.area.intersect(scissor),
            _ => self.area,
        }
    }

    /// Everything here moved by `delta`, back on whole pixels.
    pub(crate) fn moved(self, delta: [f32; 2]) -> Self {
        let ClipArea::Scissor([x, y, width, height]) = self.area else {
            return self;
        };
        let scissor = exact_logical_scissor_for_rect(Rect {
            x: x as f32 + delta[0],
            y: y as f32 + delta[1],
            width: width as f32,
            height: height as f32,
        });
        Self {
            area: scissor.map_or(ClipArea::Empty, ClipArea::Scissor),
            ..self
        }
    }

    pub(super) fn clipped_by(self, clip: PlacedClip) -> Self {
        match clip.behavior {
            ClipBehavior::Replace => Self {
                area: ClipArea::new(clip.scissor),
                severs_incoming: true,
            },
            ClipBehavior::Intersect => Self {
                area: self.area.intersect(clip.scissor),
                ..self
            },
        }
    }
}

/// The clip `id` narrows. A clip that replaces depends on nothing above it.
pub(super) fn above(
    properties: &impl PropertySource,
    id: ClipNodeId,
) -> Resolved<Option<ClipNodeId>> {
    let node = properties::clip(properties, id)?;
    Ok(match node.behavior {
        ClipBehavior::Replace => None,
        ClipBehavior::Intersect => node.parent,
    })
}

pub(super) fn place<P: PropertySource>(
    placed: &mut FxHashMap<ClipNodeId, Resolved<PlacedClip>>,
    positions: &mut Positions<'_, P>,
    id: ClipNodeId,
) -> Resolved<PlacedClip> {
    if let Some(resolved) = placed.get(&id) {
        return *resolved;
    }
    let resolved = place_anew(positions, id);
    placed.insert(id, resolved);
    resolved
}

fn place_anew<P: PropertySource>(
    positions: &mut Positions<'_, P>,
    id: ClipNodeId,
) -> Resolved<PlacedClip> {
    let node = properties::clip(positions.properties, id)?;
    let origin = if node.geometry.is_owner_local() {
        positions.frame_origin(node.owner)?
    } else {
        Vec2::ZERO
    };
    let geometry = node.geometry.placed_at(origin);
    let scissor = geometry.and_then(|geometry| geometry.viewport_scissor());
    Ok(PlacedClip {
        scissor: scissor.ok_or(ResolveError::Invalid(id.into()))?,
        behavior: node.behavior,
    })
}
