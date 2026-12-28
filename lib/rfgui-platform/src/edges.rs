//! Resizing a window without borders, which the system leaves to the app.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// How far the edge reaches into the window, in logical pixels.
const REACH: f64 = 6.;

/// The edge or corner at a position in the window. All in physical pixels.
pub(crate) fn at((x, y): (f64, f64), (width, height): (f64, f64), scale: f64) -> Option<Edge> {
    let reach = REACH * scale;
    let side = |at: f64, length: f64| match at {
        at if at < reach => -1,
        at if at >= length - reach => 1,
        _ => 0,
    };
    Some(match (side(x, width), side(y, height)) {
        (0, 0) => return None,
        (0, -1) => Edge::Top,
        (0, _) => Edge::Bottom,
        (-1, 0) => Edge::Left,
        (_, 0) => Edge::Right,
        (-1, -1) => Edge::TopLeft,
        (-1, _) => Edge::BottomLeft,
        (_, -1) => Edge::TopRight,
        (_, _) => Edge::BottomRight,
    })
}

#[cfg(test)]
mod tests;
