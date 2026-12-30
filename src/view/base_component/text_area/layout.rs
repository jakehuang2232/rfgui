//! `Layoutable` impl for `TextArea`.
//!
//! Drives TextArea layout from the unified IFC root package. Projection
//! and atom child boxes are installed from root-owned fragment
//! geometry so editable layout, hit-test, and caret geometry share one
//! source.

use crate::view::base_component::{
    DirtyFlags, ElementTrait, EventTarget, FlexProps, LayoutConstraints, LayoutPlacement,
    Layoutable, Position, Size, align_to_device_pixel, current_child_cull_rect,
};
use crate::view::layout::FlexLayoutInfo;

use super::TextArea;

impl Layoutable for TextArea {
    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        crate::ui::work_profile::count(|p| p.measure_calls += 1);
        // Clean fast path: nothing feeding the unified IFC changed, the
        // subtree carries no LAYOUT dirt, and the constraints match the
        // previous full measure — every derived size is already correct,
        // so skip the loops over the children.
        if !self.children_dirty
            && self.last_measure_constraints == Some(constraints)
            && self.unified_ifc_package_cache_is_current()
            && self.self_node_key.is_some_and(|key| {
                !arena.subtree_dirty_intersects(
                    key,
                    crate::view::base_component::DirtyPassMask::LAYOUT,
                )
            })
        {
            // What the parent assigned since then is not measured size.
            self.layout_state.layout_size = self.measured_layout_size;
            self.viewport_size = self.measured_viewport_size;
            return;
        }

        // Sync what is shown to latest `content` before measuring (edits
        // flag `children_dirty`; see projection.rs).
        self.rebuild_children_if_dirty(
            arena,
            constraints.viewport_width,
            constraints.viewport_height,
        );

        let inner_width = constraints.max_width.max(0.0);
        self.viewport_size.width = inner_width;
        self.measure_unified_inline_ifc_atomic_children(constraints, arena);

        let (content_size, content_overhang, flex_info) =
            if let Some(package) = self.unified_inline_ifc_render_package(arena) {
                let content_size = package.content_size();
                (
                    content_size,
                    package.paint_overhang(content_size.height),
                    package.flex_info(),
                )
            } else {
                (
                    Size {
                        width: 0.0,
                        height: self.font_size.max(1.0) * self.line_height.max(0.8),
                    },
                    [0.0; 3],
                    FlexLayoutInfo {
                        lines: Vec::new(),
                        line_main_sum: Default::default(),
                        line_cross_max: Default::default(),
                        total_main: 0.0,
                        total_cross: 0.0,
                    },
                )
            };
        self.content_overhang = content_overhang;
        self.layout_state.content_size = content_size;
        self.viewport_size = Size {
            width: inner_width,
            height: content_size
                .height
                .min(constraints.max_height.max(0.0))
                .max(0.0),
        };
        self.layout_state.layout_size = content_size;
        self.layout_state.layout_inner_size = self.layout_state.layout_size;
        self.measured_layout_size = self.layout_state.layout_size;
        self.measured_viewport_size = self.viewport_size;
        self.flex_info = Some(flex_info);
        self.last_measure_constraints = Some(constraints);
        self.dirty_flags = self
            .dirty_flags
            .without(DirtyFlags::LAYOUT)
            .union(DirtyFlags::PLACE)
            .union(DirtyFlags::BOX_MODEL)
            .union(DirtyFlags::HIT_TEST)
            .union(DirtyFlags::PAINT);
    }

    fn place(
        &mut self,
        placement: LayoutPlacement,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        crate::ui::work_profile::count(|p| p.place_calls += 1);
        // `measure` clamps the viewport to its incoming max-height, but an
        // auto-height parent can then grow from TextArea's measured content.
        // By place time `layout_size.height` is the final assigned height
        // (or the measured content height when no setter was needed), so use
        // it to reveal rows added by a wrap reflow. Do not derive this from
        // `content_size`: an explicitly shorter parent assignment must stay
        // authoritative so caret-follow scrolling continues to work.
        let final_height = self.layout_state.layout_size.height.max(0.0);
        if final_height <= placement.available_height.max(0.0) + f32::EPSILON
            && (self.viewport_size.height - final_height).abs() > f32::EPSILON
        {
            self.viewport_size.height = final_height;
        }
        // Only now is the size final. A size tried on the way here must not
        // scroll the text back.
        self.device_scale = arena.device_scale();
        self.clamp_scroll_to_content();

        let x = placement.parent_x + placement.visual_offset_x + self.flow_offset.x;
        let y = placement.parent_y + placement.visual_offset_y + self.flow_offset.y;
        self.spatial_placement = Some(crate::view::base_component::SpatialPlacementSnapshot::new(
            crate::view::base_component::SpatialPositionReferenceSnapshot::LayoutParent(
                self.parent_id,
            ),
            [self.flow_offset.x, self.flow_offset.y],
            [
                placement.parent_x + self.flow_offset.x,
                placement.parent_y + self.flow_offset.y,
            ],
            [0.0, 0.0],
        ));
        self.layout_state.layout_position = Position { x, y };
        self.layout_state.layout_inner_position = Position { x, y };
        self.layout_state.layout_inner_size = self.layout_state.layout_size;
        self.layout_state.layout_flow_position = self.layout_state.layout_position;
        self.layout_state.layout_flow_inner_position = self.layout_state.layout_inner_position;

        self.last_atomic_placement = Some(placement);
        self.place_inline_children(placement, arena);
        if self.pending_caret_scroll {
            self.pending_caret_scroll = false;
            if self.scroll_caret_into_view(arena) {
                self.place_inline_children(placement, arena);
            }
        }
        self.shown_band = self.band_in_view(arena);
        self.dirty_flags = self.dirty_flags.without(
            DirtyFlags::PLACE
                .union(DirtyFlags::BOX_MODEL)
                .union(DirtyFlags::HIT_TEST),
        );
    }

    fn measured_size(&self) -> (f32, f32) {
        (
            self.layout_state.layout_size.width,
            self.layout_state.layout_size.height,
        )
    }

    fn set_layout_width(&mut self, width: f32) {
        self.layout_state.layout_size.width = width.max(0.0);
        self.viewport_size.width = self
            .viewport_size
            .width
            .min(self.layout_state.layout_size.width);
    }

    fn set_layout_height(&mut self, height: f32) {
        self.layout_state.layout_size.height = height.max(0.0);
        self.viewport_size.height = self
            .viewport_size
            .height
            .min(self.layout_state.layout_size.height);
    }

    /// This is as large as its text, as `Text` is, unless it grows. Then it
    /// takes what is left and scrolls in there. Text that wraps is measured
    /// again at the width it gets in a row.
    fn flex_props(&self) -> FlexProps {
        let text = self.measured_layout_size;
        let grows = self.flex.grow > 0.0;
        // One long line must not push its neighbors away.
        let line_scrolls = grows && !self.auto_wrap;
        FlexProps {
            grow: self.flex.grow,
            shrink: self.flex.shrink,
            basis: self.flex.basis,
            has_explicit_min_width: line_scrolls,
            has_explicit_min_height: grows,
            allows_cross_stretch_when_row: true,
            allows_cross_stretch_when_col: true,
            intrinsic_width: (!line_scrolls).then_some(text.width),
            intrinsic_height: Some(text.height),
            intrinsic_feeds_auto_min: true,
            intrinsic_feeds_auto_base: true,
            ..FlexProps::default()
        }
    }

    fn set_layout_offset(&mut self, x: f32, y: f32) {
        self.flow_offset = Position { x, y };
    }

    fn rebase_inline_atomic_spatial_reference(&mut self, offset: [f32; 2]) {
        self.spatial_placement = self
            .spatial_placement
            .map(|snapshot| snapshot.with_reference_offset(offset));
    }

    fn inline_relative_position(&self) -> (f32, f32) {
        (self.flow_offset.x, self.flow_offset.y)
    }
}

impl TextArea {
    pub(super) fn max_scroll(&self) -> (f32, f32) {
        (
            (self.layout_state.content_size.width - self.viewport_size.width).max(0.0),
            (self.layout_state.content_size.height - self.viewport_size.height).max(0.0),
        )
    }

    fn clamp_scroll_to_content(&mut self) {
        let (max_x, max_y) = self.max_scroll();
        let (wanted_x, wanted_y) = self.get_scroll_offset();
        self.scroll_x = self.scroll_x.clamp(0.0, max_x);
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
        self.scroll_rest = (
            wanted_x.clamp(0.0, max_x) - self.scroll_x,
            wanted_y.clamp(0.0, max_y) - self.scroll_y,
        );
    }

    /// Scrolls the text to `offset`, drawn on whole device pixels. Placement
    /// keeps it inside the content, whose size may not be known yet.
    pub(super) fn scroll_text_to(&mut self, (x, y): (f32, f32)) {
        let drawn = (
            align_to_device_pixel(x, self.device_scale),
            align_to_device_pixel(y, self.device_scale),
        );
        if drawn != (self.scroll_x, self.scroll_y) {
            (self.scroll_x, self.scroll_y) = drawn;
            self.dirty_flags = self.dirty_flags.union(DirtyFlags::RUNTIME);
        }
        self.scroll_rest = (x - drawn.0, y - drawn.1);
    }

    /// Scrolls the caret into view because of input. A wheel animation still
    /// running would take it away again. The scroll containers around this
    /// follow once the input is laid out.
    pub(super) fn reveal_caret(
        &mut self,
        control: &mut crate::view::viewport::ViewportControl<'_>,
        arena: &crate::view::node_arena::NodeArena,
    ) -> bool {
        control.stop_smooth_scroll(self.stable_id());
        self.pending_ancestor_scroll = true;
        self.scroll_caret_into_view(arena)
    }

    /// After layout: scrolls what is around this as input asked for.
    pub(crate) fn finish_reveal_caret(
        &mut self,
        arena: &crate::view::node_arena::NodeArena,
    ) -> bool {
        std::mem::take(&mut self.pending_ancestor_scroll)
            && self.scroll_caret_into_ancestor_views(arena)
    }

    pub(super) fn scroll_caret_into_view(
        &mut self,
        arena: &crate::view::node_arena::NodeArena,
    ) -> bool {
        let Some((cx, cy, line_height)) = self.shown_caret_position(arena) else {
            return false;
        };
        let viewport_left = self.layout_state.layout_position.x;
        let viewport_top = self.layout_state.layout_position.y;
        let viewport_right = viewport_left + self.viewport_size.width.max(0.0);
        let viewport_bottom = viewport_top + self.viewport_size.height.max(0.0);

        let caret_right = cx + 1.0;
        let caret_bottom = cy + line_height.max(1.0);
        let mut dx = 0.0;
        if cx < viewport_left {
            dx = cx - viewport_left;
        } else if caret_right > viewport_right {
            dx = caret_right - viewport_right;
        }
        let mut dy = 0.0;
        if cy < viewport_top {
            dy = cy - viewport_top;
        } else if caret_bottom > viewport_bottom {
            dy = caret_bottom - viewport_bottom;
        }

        let (content_max_x, content_max_y) = self.max_scroll();
        let max_x = content_max_x.max((self.scroll_x + dx).max(0.0));
        let max_y = content_max_y.max((self.scroll_y + dy).max(0.0));
        if max_x > content_max_x {
            self.layout_state.content_size.width = self.viewport_size.width + max_x;
        }
        if max_y > content_max_y {
            self.layout_state.content_size.height = self.viewport_size.height + max_y;
        }
        let old_x = self.scroll_x;
        let old_y = self.scroll_y;
        let next_x = (self.scroll_x + dx).clamp(0.0, max_x);
        let next_y = (self.scroll_y + dy).clamp(0.0, max_y);
        let changed = (next_x - self.scroll_x).abs() > f32::EPSILON
            || (next_y - self.scroll_y).abs() > f32::EPSILON;
        self.scroll_x = next_x;
        self.scroll_y = next_y;
        if changed {
            self.scroll_rest = (0.0, 0.0);
            self.scrollbars
                .note_scroll((old_x, old_y), (next_x, next_y));
            self.dirty_flags = self
                .dirty_flags
                .union(crate::view::base_component::DirtyFlags::RUNTIME);
        }
        self.scroll_rect_into_ancestor_views(
            arena,
            crate::ui::Rect::new(
                cx - (next_x - old_x),
                cy - (next_y - old_y),
                1.0,
                line_height.max(1.0),
            ),
        );
        changed
    }

    fn scroll_caret_into_ancestor_views(&self, arena: &crate::view::node_arena::NodeArena) -> bool {
        if self.self_node_key.is_none() {
            return false;
        }
        let Some((cx, cy, line_height)) = self.shown_caret_position(arena) else {
            return false;
        };
        self.scroll_rect_into_ancestor_views(
            arena,
            crate::ui::Rect::new(cx, cy, 1.0, line_height.max(1.0)),
        )
    }

    /// Scrolls the scroll containers above this text area until `rect`, in
    /// its layout space, is in view.
    fn scroll_rect_into_ancestor_views(
        &self,
        arena: &crate::view::node_arena::NodeArena,
        rect: crate::ui::Rect,
    ) -> bool {
        let Some(self_key) = self.self_node_key else {
            return false;
        };
        let [dx, dy] = arena.viewport_offset(self_key);
        crate::view::viewport::dispatch::scroll_rect_into_view_from(
            arena,
            self_key,
            crate::ui::Rect::new(rect.x + dx, rect.y + dy, rect.width, rect.height),
            false,
            true,
        )
    }

    /// Between which heights of the content something may show, given what the
    /// parent placing this culls its children by.
    ///
    /// Its ends are at whole steps of the content, so that a small scroll
    /// leaves what is drawn as it was.
    fn band_in_view(&self, arena: &crate::view::node_arena::NodeArena) -> std::ops::Range<f32> {
        const OVERSCAN: f32 = 24.0;
        const STEP: f32 = OVERSCAN * 4.0;
        let own = self.scroll_y - OVERSCAN..self.scroll_y + self.viewport_size.height + OVERSCAN;
        let origin = self.layout_state.layout_position.y - self.scroll_y;
        let around = current_child_cull_rect().map_or(own.clone(), |cull| {
            cull.y - origin..cull.y + cull.height - origin
        });
        let (start, end) = (own.start.max(around.start), own.end.min(around.end));
        if !start.is_finite() || !end.is_finite() {
            return f32::NEG_INFINITY..f32::INFINITY;
        }
        if start >= end {
            return 0.0..0.0;
        }
        // Glyphs and boxes may reach out of the lines they are in.
        let package = self.unified_inline_ifc_render_package(arena);
        let reach = package.map_or(0.0, |package| package.reach);
        (start / STEP).floor() * STEP - reach..(end / STEP).ceil() * STEP + reach
    }

    fn place_inline_children(
        &self,
        placement: LayoutPlacement,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        self.apply_unified_inline_ifc_child_placements(arena, placement);
    }
}

#[cfg(test)]
mod tests;
