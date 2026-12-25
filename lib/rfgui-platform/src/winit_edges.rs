//! Resizing a window without borders. winit leaves that to the app.
use winit::window::ResizeDirection;

/// How far the edge reaches into the window, in logical pixels.
const REACH: f64 = 6.;

/// The edge or corner at a position in the window. All in physical pixels.
pub(crate) fn at(
    (x, y): (f64, f64),
    (width, height): (f64, f64),
    scale: f64,
) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let reach = REACH * scale;
    let side = |at: f64, length: f64| match at {
        at if at < reach => -1,
        at if at >= length - reach => 1,
        _ => 0,
    };
    Some(match (side(x, width), side(y, height)) {
        (0, 0) => return None,
        (0, -1) => North,
        (0, _) => South,
        (-1, 0) => West,
        (_, 0) => East,
        (-1, -1) => NorthWest,
        (-1, _) => SouthWest,
        (_, -1) => NorthEast,
        (_, _) => SouthEast,
    })
}

#[cfg(test)]
mod tests;
