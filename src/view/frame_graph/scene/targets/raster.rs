//! The pixels a target is made of.
//!
//! A target's content is in logical pixels of the viewport, before the
//! target's own transform. The target holds a rectangle of that, moved so
//! that whole physical pixels stay whole: its content can move by any number
//! of them without a pixel inside the target changing.

use glam::{Mat4, Vec2};

use crate::view::frame_graph::scene::bounds::Bounds;
use crate::view::frame_graph::scene::resolve::clip::ClipArea;
use crate::view::frame_graph::scene::view::View;

/// Color with depth and stencil, twice over for what the driver keeps.
const BYTES_PER_PIXEL: u64 = 12;
const LARGEST_WHOLE_BYTES: u64 = 32 * 1024 * 1024;
const LONGEST_WHOLE_SIDE: u32 = 8192;
/// The GPU rounds the corners of what it fills to this fraction of a pixel.
/// At a scale that is not whole, edges often lie on the center of one.
const SUBPIXELS: f32 = 256.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Raster {
    /// Physical pixels per logical pixel.
    pub scale: f32,
    pub size: [u32; 2],
    /// Carries the content into the target, in logical pixels.
    pub translation: [f32; 2],
    /// What the target holds, after the translation: it starts within the
    /// first pixel.
    pub source: Bounds,
    /// The physical pixel of the content that is the target's first.
    origin: [i64; 2],
}

impl Raster {
    /// The target that is not the scene's to size.
    pub(super) fn root(view: &View) -> Self {
        let [width, height] = view.target_size.map(|size| size as f32 / view.scale);
        Self {
            scale: view.scale,
            size: view.target_size,
            translation: [0.0; 2],
            source: [0.0, 0.0, width, height],
            origin: [0; 2],
        }
    }

    /// Room for `bounds` at `scale`. `None` when that is not a size.
    pub(crate) fn new([x, y, width, height]: Bounds, scale: f32) -> Option<Self> {
        let positive = [scale, width, height]
            .iter()
            .all(|value| value.is_finite() && *value > 0.0);
        if !positive || !x.is_finite() || !y.is_finite() {
            return None;
        }
        let (left, x) = first_pixel(x, scale)?;
        let (top, y) = first_pixel(y, scale)?;
        let origin = [left, top];
        let translation = origin.map(|pixel| -(pixel as f32 / scale));
        let source = [x, y, width, height];
        // Sized from the moved bounds. At a scale that is not whole the
        // original ones can round to one pixel more or less.
        let size = [
            whole(((source[0] + width) * scale).ceil())?,
            whole(((source[1] + height) * scale).ceil())?,
        ];
        let size = [u32::try_from(size[0]).ok()?, u32::try_from(size[1]).ok()?];
        (size[0] > 0 && size[1] > 0).then_some(Self {
            scale,
            size,
            translation,
            source,
            origin,
        })
    }

    /// Room for `bounds` in one texture, at less than `scale` if need be.
    pub(super) fn fitted(bounds: Bounds, scale: f32, longest_side: u32) -> Option<Self> {
        let mut raster = Self::new(bounds, scale)?;
        let longest = raster.size[0].max(raster.size[1]);
        if longest > longest_side {
            let fit = longest_side as f32 / longest as f32;
            // Rounding can leave the exact factor a pixel too large.
            for shrink in [fit, fit * 0.99, fit * 0.98, fit * 0.95, fit * 0.9] {
                raster = Self::new(bounds, scale * shrink)?;
                if raster.size[0].max(raster.size[1]) <= longest_side {
                    break;
                }
            }
        }
        Some(raster)
    }

    /// Whether the content lies exactly on the target's pixels, all of them.
    pub(crate) fn is_whole(&self) -> bool {
        let [x, y, width, height] = self.source;
        [x, y] == [0.0; 2]
            && width * self.scale == self.size[0] as f32
            && height * self.scale == self.size[1] as f32
    }

    /// Whether the target is too large to hold content nobody can see.
    pub(crate) fn needs_window(&self, view: &View) -> bool {
        let [width, height] = self.size;
        width.max(height) > view.max_texture_dimension.min(LONGEST_WHOLE_SIDE)
            || u64::from(width) * u64::from(height) * BYTES_PER_PIXEL > LARGEST_WHOLE_BYTES
    }

    /// `bounds` of the content, in logical pixels of the target.
    pub(super) fn place(&self, bounds: Bounds) -> Option<Bounds> {
        let [x, y, width, height] = bounds;
        // Zero first: it turns a negative zero into a positive one.
        let placed = [
            x + 0.0 + self.translation[0],
            y + 0.0 + self.translation[1],
            width,
            height,
        ];
        let finite = placed.iter().all(|value| value.is_finite());
        (finite && width > 0.0 && height > 0.0).then_some(placed)
    }

    /// A clip of the content, in pixels of the target.
    pub(super) fn clip(&self, area: ClipArea) -> ClipArea {
        let ClipArea::Scissor([x, y, width, height]) = area else {
            return area;
        };
        let start = |at: u32, axis: usize| {
            (at as f32 * self.scale).floor().max(0.0) as i64 - self.origin[axis]
        };
        let end = |at: u32, length: u32, axis: usize| {
            let end = (at as f32 + length as f32) * self.scale;
            end.ceil().max(0.0) as i64 - self.origin[axis]
        };
        self.within([
            start(x, 0),
            start(y, 1),
            end(x, width, 0),
            end(y, height, 1),
        ])
    }

    /// The pixels with their centers in `placed`, which are those a rectangle
    /// drawn there covers. `placed` is in logical pixels of the target.
    pub(super) fn centers(&self, [x, y, width, height]: Bounds) -> ClipArea {
        let first = |at: f32| whole(((at * SUBPIXELS).round() / SUBPIXELS - 0.5).ceil());
        let [x, y, width, height] = [x, y, width, height].map(|at| at * self.scale);
        let edges = [first(x), first(y), first(x + width), first(y + height)];
        match edges {
            [Some(left), Some(top), Some(right), Some(bottom)] => {
                self.within([left, top, right, bottom])
            }
            _ => ClipArea::Empty,
        }
    }

    /// Whether nothing of `placed` shows inside `clip`, which is in pixels
    /// of the target.
    pub(super) fn misses(&self, [x, y, width, height]: Bounds, clip: ClipArea) -> bool {
        let clip = match clip {
            ClipArea::Unclipped => [0, 0, self.size[0], self.size[1]],
            ClipArea::Scissor(clip) => clip,
            ClipArea::Empty => return true,
        };
        // One pixel more on every side: edges are smoothed across it, and a
        // filter reads it.
        let apart = |at: f32, length: f32, start: u32, room: u32| {
            at * self.scale - 1.0 >= start as f32 + room as f32
                || (at + length) * self.scale + 1.0 <= start as f32
        };
        apart(x, width, clip[0], clip[2]) || apart(y, height, clip[1], clip[3])
    }

    /// Left, top, right and bottom, cut to the target.
    fn within(&self, [left, top, right, bottom]: [i64; 4]) -> ClipArea {
        let [width, height] = self.size.map(i64::from);
        let [left, right] = [left, right].map(|x| x.clamp(0, width) as u32);
        let [top, bottom] = [top, bottom].map(|y| y.clamp(0, height) as u32);
        if right > left && bottom > top {
            ClipArea::Scissor([left, top, right - left, bottom - top])
        } else {
            ClipArea::Empty
        }
    }
}

/// The physical pixel `at` lies in, and how far behind its edge that is in
/// logical pixels.
pub(crate) fn first_pixel(at: f32, scale: f32) -> Option<(i64, f32)> {
    let distance = |pixel: f32| at - pixel / scale;
    let pixel = (at * scale).floor();
    let behind = distance(pixel);
    if behind >= 0.0 && behind < 1.0 / scale {
        return Some((whole(pixel)?, behind));
    }
    // It lies on an edge, and rounding put it on the other side of that.
    let edge = (at * scale).round();
    let is_near = distance(edge).abs() < 1.0 / scale;
    is_near.then_some((whole(edge)?, 0.0))
}

fn whole(value: f32) -> Option<i64> {
    let fits = value.is_finite() && value >= i64::MIN as f32 && value <= i64::MAX as f32;
    fits.then_some(value as i64)
}

/// What a target is drawn at when what shows it is at `receiver`: the
/// resolution its content appears at. A rotation alone keeps it. The limits
/// keep the pixels of any finite content countable.
pub(super) fn display_scale(receiver: f32, matrix: Option<Mat4>, device: f32) -> f32 {
    let own = matrix.map_or(1.0, |matrix| {
        // The longer axis, so that neither is drawn too coarsely.
        let x = Vec2::new(matrix.x_axis.x, matrix.x_axis.y).length();
        let y = Vec2::new(matrix.y_axis.x, matrix.y_axis.y).length();
        let scale = x.max(y);
        if !scale.is_finite() || scale <= 0.0 || (scale - 1.0).abs() < 0.000_1 {
            1.0
        } else {
            scale
        }
    });
    (receiver * own).max(device / 1024.0).min(device * 256.0)
}
