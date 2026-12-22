//! Where a target lands in the one that shows it, and back.

use glam::{Mat3, Mat4, Vec3};

use crate::view::frame_graph::scene::bounds::{Bounds, moved};
use crate::view::frame_graph::scene::isolate::SectionEffect;

/// Closer to the eye than this, a point has no place on the plane.
const NEAREST_W: f32 = 0.000_001;

/// A 256 pixel grid keeps a target's size and place while it scrolls a
/// little. One pixel more on each side is there for the filter to read.
const WINDOW_GRID: f32 = 256.0;

/// How a target is shown.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mapping {
    pub effect: SectionEffect,
    /// What the host's offset adds.
    pub host_delta: [f32; 2],
    /// The translations around the target that were drawn directly.
    pub shift: [f32; 2],
}

/// What of a target its receiver can show, in the receiver's content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shown {
    Anything,
    Within(Bounds),
    Nothing,
}

/// Part of a target's content as it lands in the receiver's content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Projection {
    pub destination: Bounds,
    /// For a transform, the corners from the destination's origin: bottom
    /// left, bottom right, top right, top left, the order of the texture's.
    pub corners: Option<[[f32; 2]; 4]>,
}

impl Projection {
    /// The corners of `destination`, which only has to have the same size.
    pub(super) fn quad(&self, destination: Bounds) -> Option<[[f32; 2]; 4]> {
        let [x, y, ..] = destination;
        let corners = self.corners?;
        Some(corners.map(|corner| [x + corner[0], y + corner[1]]))
    }

    fn is_upright(&self) -> bool {
        let [x, y, w, h] = self.destination;
        self.quad(self.destination)
            .is_none_or(|quad| quad == [[x, y + h], [x + w, y + h], [x + w, y], [x, y]])
    }
}

impl Mapping {
    /// `None` when `source` has no place: it is seen edge-on, has collapsed,
    /// or reaches the eye.
    pub(super) fn project(&self, source: Bounds) -> Option<Projection> {
        let (at_host, corners) = match self.effect {
            SectionEffect::Opacity(_) => (moved(source, self.host_delta)?, None),
            SectionEffect::Transform { matrix, .. } => {
                let (destination, corners) = project_corners(source, matrix, self.host_delta)?;
                (destination, Some(corners))
            }
        };
        Some(Projection {
            destination: moved(at_host, self.shift)?,
            corners,
        })
    }

    /// The part of the content that shows inside `shown`, which is in the
    /// receiver's content. `full` is any part of the content and what became
    /// of it. Not finite when it cannot be told.
    pub(super) fn read(
        &self,
        full: Bounds,
        projection: Option<Projection>,
        shown: Bounds,
    ) -> Bounds {
        match (self.effect, projection) {
            (_, Some(projection)) if projection.is_upright() => {
                let to = projection.destination;
                let ratio = [full[2] / to[2], full[3] / to[3]];
                [
                    full[0] + (shown[0] - to[0]) * ratio[0],
                    full[1] + (shown[1] - to[1]) * ratio[1],
                    shown[2] * ratio[0],
                    shown[3] * ratio[1],
                ]
            }
            (SectionEffect::Transform { matrix, .. }, _) => {
                let offset = [
                    self.host_delta[0] + self.shift[0],
                    self.host_delta[1] + self.shift[1],
                ];
                // A corner behind the eye comes from nowhere on the plane.
                // Any of the content may then show.
                preimage(matrix, offset, shown).unwrap_or(full)
            }
            (SectionEffect::Opacity(_), _) => full,
        }
    }

    /// The part of `full` worth drawing at `scale` when only `shown` can be
    /// seen of it, or none of it. `None` when nothing says how much that is.
    pub(super) fn window(&self, full: Bounds, shown: Shown, scale: f32) -> Option<Bounds> {
        let projection = self.project(full);
        let shown = match (shown, projection) {
            (Shown::Within(shown), _) => shown,
            // A corner without any size: the least a target can hold.
            (Shown::Nothing, Some(projection)) => {
                let [x, y, ..] = projection.destination;
                [x, y, 0.0, 0.0]
            }
            (Shown::Nothing, None) | (Shown::Anything, _) => return None,
        };
        let read = self.read(full, projection, shown);
        let mut window = [0.0; 4];
        for axis in 0..2 {
            let [start, end] = [read[axis], read[axis] + read[axis + 2]];
            if !start.is_finite() || !end.is_finite() {
                return None;
            }
            let grid = |pixels: f32| pixels * WINDOW_GRID / scale;
            let low = grid(((start * scale - 1.0) / WINDOW_GRID).floor()).max(full[axis]);
            let high =
                grid(((end * scale + 1.0) / WINDOW_GRID).ceil()).min(full[axis] + full[axis + 2]);
            [window[axis], window[axis + 2]] = if high > low {
                [low, high - low]
            } else {
                [full[axis], full[axis + 2].min(1.0 / scale)]
            };
        }
        Some(window)
    }
}

fn project_corners(
    [x, y, width, height]: Bounds,
    matrix: Mat4,
    offset: [f32; 2],
) -> Option<(Bounds, [[f32; 2]; 4])> {
    let corners = [
        [x, y + height],
        [x + width, y + height],
        [x + width, y],
        [x, y],
    ];
    let mut points = [[0.0; 2]; 4];
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for (point, [x, y]) in points.iter_mut().zip(corners) {
        let projected = matrix * Vec3::new(x, y, 0.0).extend(1.0);
        if !projected.is_finite() || projected.w.abs() <= NEAREST_W {
            return None;
        }
        *point = [projected.x / projected.w, projected.y / projected.w];
        for axis in 0..2 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    // The offset moves the origin only. The difference of two moved ends
    // could round to another size.
    let bounds = [
        min[0] + offset[0],
        min[1] + offset[1],
        max[0] - min[0],
        max[1] - min[1],
    ];
    let finite = points.iter().flatten().chain(&bounds);
    let is_quad =
        finite.into_iter().all(|value| value.is_finite()) && bounds[2] > 0.0 && bounds[3] > 0.0;
    let relative = points.map(|point| [point[0] - min[0], point[1] - min[1]]);
    is_quad.then_some((bounds, relative))
}

/// The bounds of what `matrix`, followed by `offset`, maps into `shown`.
/// `None` when a corner of `shown` has nothing in front of the eye.
fn preimage(matrix: Mat4, offset: [f32; 2], shown: Bounds) -> Option<Bounds> {
    // The content is flat, so its z does not take part.
    let flat = Mat3::from_cols(
        Vec3::new(matrix.x_axis.x, matrix.x_axis.y, matrix.x_axis.w),
        Vec3::new(matrix.y_axis.x, matrix.y_axis.y, matrix.y_axis.w),
        Vec3::new(matrix.w_axis.x, matrix.w_axis.y, matrix.w_axis.w),
    );
    let inverse = flat.inverse();
    if !inverse.is_finite() {
        return None;
    }
    let [x, y, width, height] = shown;
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for [x, y] in [
        [x, y],
        [x + width, y],
        [x, y + height],
        [x + width, y + height],
    ] {
        let point = inverse * Vec3::new(x - offset[0], y - offset[1], 1.0);
        if !point.is_finite() || point.z <= NEAREST_W {
            return None;
        }
        for (axis, value) in [point.x / point.z, point.y / point.z]
            .into_iter()
            .enumerate()
        {
            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
    }
    let bounds = [min[0], min[1], max[0] - min[0], max[1] - min[1]];
    bounds
        .iter()
        .all(|value| value.is_finite())
        .then_some(bounds)
}
