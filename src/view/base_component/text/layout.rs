//! `Layoutable` impl for Text.

use crate::style::TextWrap;
use crate::view::base_component::{
    DirtyFlags, FlexProps, LayoutConstraints, LayoutPlacement, Layoutable, Position, Rect, Size,
    current_child_cull_rect,
};
use crate::view::node_arena::NodeArena;

use super::Text;

impl Layoutable for Text {
    fn measured_size(&self) -> (f32, f32) {
        (self.size.width, self.size.height)
    }

    fn set_layout_width(&mut self, width: f32) {
        self.layout_override_width = Some(width.max(0.0));
    }

    fn set_layout_height(&mut self, height: f32) {
        self.layout_override_height = Some(height.max(0.0));
    }

    fn flex_props(&self) -> FlexProps {
        use crate::style::{Length, SizeValue};
        let (measured_w, measured_h) = self.measured_size();
        FlexProps {
            width: if self.auto_width {
                SizeValue::Auto
            } else {
                SizeValue::Length(Length::Px(self.size.width))
            },
            height: if self.auto_height {
                SizeValue::Auto
            } else {
                SizeValue::Length(Length::Px(self.size.height))
            },
            allows_cross_stretch_when_row: self.auto_height,
            allows_cross_stretch_when_col: self.auto_width,
            intrinsic_width: Some(measured_w),
            intrinsic_height: Some(measured_h),
            intrinsic_feeds_auto_min: true,
            intrinsic_feeds_auto_base: false,
            ..FlexProps::default()
        }
    }

    fn inline_relative_position(&self) -> (f32, f32) {
        (self.position.x, self.position.y)
    }

    fn set_layout_offset(&mut self, x: f32, y: f32) {
        self.position = Position { x, y };
        self.dirty_flags = self.dirty_flags.union(DirtyFlags::RUNTIME);
    }

    fn measure(&mut self, constraints: LayoutConstraints, _arena: &mut NodeArena) {
        crate::ui::work_profile::count(|p| p.measure_calls += 1);
        if !self.dirty_flags.intersects(DirtyFlags::LAYOUT)
            && self.last_layout_constraints == Some(constraints)
            && !self.needs_standalone_preparation()
        {
            return;
        }
        self.layout_override_width = None;
        self.layout_override_height = None;
        let parent_width_is_constrained = constraints.percent_base_width.is_some();
        let allow_wrap = self.text_wrap == TextWrap::Wrap && parent_width_is_constrained;
        self.shaped_context = None;

        if !self.auto_width && !self.auto_height {
            let layout = self.relayout_from_base(Some(self.size.width.max(1.0)), allow_wrap);
            self.shaped_context = Some(layout.context);
            self.shaped_context
                .as_ref()
                .expect("fixed-size text installs shaped context")
                .prepare_text_pass_paint_input();
            self.dirty_flags = self.dirty_flags.without(DirtyFlags::LAYOUT);
            self.last_layout_constraints = Some(constraints);
            return;
        }
        let mut intrinsic_layout = None;
        let mut shaped = None;
        if self.auto_width {
            let intrinsic_width = if allow_wrap {
                let (width, shaping) = self.measure_natural_width();
                shaped = shaping;
                width
            } else {
                let next_intrinsic_layout = self.relayout_from_base(None, false);
                let width = next_intrinsic_layout.width;
                self.natural_width = Some(width);
                intrinsic_layout = Some(next_intrinsic_layout);
                width
            };
            let available = if parent_width_is_constrained {
                constraints.max_width.max(1.0)
            } else {
                f32::INFINITY
            };
            self.size.width = intrinsic_width.min(available).max(0.0);
        }
        if self.auto_height {
            let effective_width = if self.auto_width {
                self.size.width.max(1.0)
            } else {
                self.size.width.min(constraints.max_width.max(1.0)).max(1.0)
            };
            if let Some(layout) = intrinsic_layout.as_ref()
                && (effective_width - layout.width.max(1.0)).abs() <= 0.01
            {
                self.size.height = layout.height.max(1.0);
                self.shaped_context = Some(layout.context.clone());
            } else {
                let layout =
                    self.relayout_from_shaping(Some(effective_width), allow_wrap, shaped.as_ref());
                let measured_height = layout.height;
                self.size.height = measured_height.max(1.0);
                self.shaped_context = Some(layout.context);
            }
        } else {
            let final_width = if self.auto_width {
                self.size.width.max(1.0)
            } else {
                self.size.width.max(1.0)
            };
            if let Some(layout) = intrinsic_layout
                && (final_width - layout.width.max(1.0)).abs() <= 0.01
            {
                self.shaped_context = Some(layout.context);
            } else {
                let layout =
                    self.relayout_from_shaping(Some(final_width), allow_wrap, shaped.as_ref());
                self.shaped_context = Some(layout.context);
            }
        }
        self.shaped_context
            .as_ref()
            .expect("measured text installs shaped context")
            .prepare_text_pass_paint_input();
        self.dirty_flags = self.dirty_flags.without(DirtyFlags::LAYOUT);
        self.last_layout_constraints = Some(constraints);
    }

    fn place(&mut self, placement: LayoutPlacement, _arena: &mut NodeArena) {
        crate::ui::work_profile::count(|p| p.place_calls += 1);
        if !self.dirty_flags.intersects(
            DirtyFlags::PLACE
                .union(DirtyFlags::BOX_MODEL)
                .union(DirtyFlags::HIT_TEST),
        ) && self.last_layout_placement == Some(placement)
            // Scrolling around it changes only what culls it.
            && self.layout_state.should_render == self.may_show(placement)
        {
            return;
        }
        let available_width = placement.available_width.max(0.0);
        let available_height = placement.available_height.max(0.0);
        let max_width = (available_width - self.position.x.max(0.0)).max(0.0);
        let max_height = (available_height - self.position.y.max(0.0)).max(0.0);
        let layout_width = self.layout_override_width.unwrap_or(self.size.width);
        let layout_height = self.layout_override_height.unwrap_or(self.size.height);
        self.layout_state.layout_size = Size {
            width: layout_width.max(0.0).min(max_width),
            height: layout_height.max(0.0).min(max_height),
        };
        self.layout_state.layout_position = Position {
            x: placement.parent_x + self.position.x + placement.visual_offset_x,
            y: placement.parent_y + self.position.y + placement.visual_offset_y,
        };

        self.update_resolved_transform();
        self.layout_state.should_render = self.may_show(placement);
        self.last_layout_placement = Some(placement);
        self.dirty_flags = self.dirty_flags.without(
            DirtyFlags::PLACE
                .union(DirtyFlags::BOX_MODEL)
                .union(DirtyFlags::HIT_TEST),
        );
    }
}

impl Text {
    /// Whether some of this text, where it was last placed, may show in what
    /// the parent placing it at `placement` culls its children by.
    fn may_show(&self, placement: LayoutPlacement) -> bool {
        let size = self.layout_state.layout_size;
        if size.width <= 0.0 || size.height <= 0.0 {
            return false;
        }
        // A transform may move it back to where it shows.
        if self.resolved_transform.is_some() {
            return true;
        }
        let cull = current_child_cull_rect().unwrap_or(Rect {
            x: placement.parent_x + placement.visual_offset_x,
            y: placement.parent_y + placement.visual_offset_y,
            width: placement.available_width.max(0.0),
            height: placement.available_height.max(0.0),
        });
        self.standalone_paint_bounds().intersects(cull)
    }
}
