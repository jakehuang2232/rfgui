//! Rectangles as x, y, width, height.
//!
//! What a target holds is sized from these to the pixel, so the order of the
//! additions is part of the result.

pub(crate) type Bounds = [f32; 4];

/// `None` when the result is not a finite rectangle.
pub(crate) fn moved([x, y, width, height]: Bounds, delta: [f32; 2]) -> Option<Bounds> {
    let bounds = [x + delta[0], y + delta[1], width, height];
    let ends = [bounds[0] + width, bounds[1] + height];
    let finite = bounds.iter().chain(&ends).all(|value| value.is_finite());
    (finite && width >= 0.0 && height >= 0.0).then_some(bounds)
}

pub(crate) fn has_area([_, _, width, height]: Bounds) -> bool {
    width > 0.0 && height > 0.0
}

/// The smallest rectangle around both. `None` when it is not finite.
pub(crate) fn union(a: Bounds, b: Bounds) -> Option<Bounds> {
    let min = [a[0].min(b[0]), a[1].min(b[1])];
    let max = [
        (a[0] + a[2]).max(b[0] + b[2]),
        (a[1] + a[3]).max(b[1] + b[3]),
    ];
    let bounds = [min[0], min[1], max[0] - min[0], max[1] - min[1]];
    (bounds.iter().all(|value| value.is_finite()) && has_area(bounds)).then_some(bounds)
}

/// Empty when they do not overlap.
pub(crate) fn intersection(a: Bounds, b: Bounds) -> Bounds {
    let start = [a[0].max(b[0]), a[1].max(b[1])];
    let end = [
        (a[0] + a[2]).min(b[0] + b[2]),
        (a[1] + a[3]).min(b[1] + b[3]),
    ];
    let size = [(end[0] - start[0]).max(0.0), (end[1] - start[1]).max(0.0)];
    [start[0], start[1], size[0], size[1]]
}
