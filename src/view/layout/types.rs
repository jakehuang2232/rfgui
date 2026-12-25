//! Shared layout data types.
//!
//! Phase F0/F2 of the layout functional refactor (see
//! `docs/design/layout-functional-refactor.md`).
//! - F0: `LayoutState` — sub-struct aggregating layout-output fields.
//! - F2: `FlexLayoutInfo` / `FlexLineItem` — axis-layout solver output,
//!   shared between solver (`flex_solver`) and place pipelines.

use crate::view::base_component::{Position, Size};

/// Aggregated layout-output state for a component.
///
/// Owned by host components (`Element`, `TextArea`, `Text`). Each host keeps
/// its own `LayoutState` slot rather than sharing a child node, so render and
/// event paths read post-place coordinates without arena lookups.
/// Written by layout free functions, read by render and event paths.
///
/// # Fields
///
/// - `layout_position` / `layout_size`: visual box (post-transform offsets
///   applied), used for hit-test and paint anchoring.
/// - `layout_inner_position` / `layout_inner_size`: content box (after
///   border + padding insets), used as origin for child layout.
/// - `layout_flow_position` / `layout_flow_inner_position`: flow-position
///   variants without transform offsets, used for layout transitions and
///   sibling flow.
/// - `content_size`: bounding box of placed children, drives auto-sizing
///   and scroll content metrics.
/// - `should_render`: whether the component contributes pixels to the
///   render tree.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LayoutState {
    pub layout_position: Position,
    pub layout_size: Size,
    pub layout_inner_position: Position,
    pub layout_inner_size: Size,
    pub layout_flow_position: Position,
    pub layout_flow_inner_position: Position,
    pub content_size: Size,
    pub should_render: bool,
}

impl LayoutState {
    /// Construct a `LayoutState` seeded from initial position/size.
    /// Inner / flow / content positions follow the visual box, and
    /// `should_render` defaults to `true`.
    pub(crate) fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        let position = Position { x, y };
        let size = Size {
            width: width.max(0.0),
            height: height.max(0.0),
        };
        Self {
            layout_position: position,
            layout_size: size,
            layout_inner_position: position,
            layout_inner_size: size,
            layout_flow_position: position,
            layout_flow_inner_position: position,
            content_size: Size {
                width: 0.0,
                height: 0.0,
            },
            should_render: true,
        }
    }
}

/// The widths content can take: `min` is the narrowest width at which it
/// does not overflow (for text, the longest piece that cannot wrap), `max`
/// the width at which nothing wraps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentWidths {
    /// The narrowest width without overflow.
    pub min: f32,
    /// The width when nothing wraps.
    pub max: f32,
}

impl ContentWidths {
    /// Content between `min` and `max` wide.
    pub fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    /// Content that is exactly `width` wide however it is measured.
    pub fn fixed(width: f32) -> Self {
        Self {
            min: width,
            max: width,
        }
    }

    /// Adds `extra` (insets, gaps) to both widths.
    pub(crate) fn grown_by(self, extra: f32) -> Self {
        Self {
            min: self.min + extra,
            max: self.max + extra,
        }
    }
}

/// One size per line. Most containers have a single line, and it takes no
/// more room than a `Vec`.
pub(crate) type LineSizes = smallvec::SmallVec<[f32; 2]>;

/// Output of the axis-layout solver (`flex_solver::compute_flex_info`).
///
/// One `FlexLayoutInfo` per axis-layout container (Inline / Flex / Flow).
/// Captures the line breakdown after wrap, gap distribution, and flex
/// grow/shrink resolution. Reused by the place pipeline until the next
/// measure replaces it.
#[derive(Clone, Debug)]
pub(crate) struct FlexLayoutInfo {
    pub lines: Vec<Vec<FlexLineItem>>,
    pub line_main_sum: LineSizes,
    /// Per-line cross-axis max item size.
    pub line_cross_max: LineSizes,
    pub total_main: f32,
    pub total_cross: f32,
}

/// One placeable item on a flex/inline line.
///
/// `child_index` indexes into the container's `children` vec.
/// `node_index` is the inline-fragment index within that child (always 0
/// for non-fragmentable inline children and for flex/flow items).
#[derive(Clone, Copy, Debug)]
pub(crate) struct FlexLineItem {
    pub child_index: usize,
    pub main: f32,
    pub cross: f32,
}

#[cfg(test)]
mod tests;
