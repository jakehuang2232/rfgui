//! Content-width and baseline queries for `Element`, answered on demand
//! from the latest measurement. Nothing here runs unless a custom layout
//! policy asks.

use super::*;
use crate::view::layout::ContentWidths;
use crate::view::node_arena::NodeArena;

impl Element {
    /// Border-box content widths from the latest measurement, or `None`
    /// when this element cannot tell: never measured, a custom layout that
    /// does not report them, an inline element its root formats, a layout without a content-width
    /// rule, or an in-flow child that cannot tell.
    pub(super) fn intrinsic_content_widths(&self, arena: &NodeArena) -> Option<ContentWidths> {
        let proposal = self.last_layout_proposal?;
        if self.computed_style.width != SizeValue::Auto {
            return Some(ContentWidths::fixed(self.measured_size().0.max(0.0)));
        }
        let insets = resolve_layout_insets(
            self.box_lengths().border_widths,
            self.box_lengths().padding,
            proposal.percent_base_width,
            proposal.percent_base_height,
            proposal.viewport_width,
            proposal.viewport_height,
        );
        let content = if let Some(layout) = &self.features.custom_layout {
            layout.content_widths(&self.features.custom_layout_cache)?
        } else if self.is_owning_inline_ifc_root_role() {
            self.inline_root_content_widths(arena)?
        } else if matches!(
            self.computed_style.layout,
            Layout::Flex { .. } | Layout::Flow { .. }
        ) {
            self.axis_content_widths(arena, proposal, insets)?
        } else if self.computed_style.layout == Layout::Inline
            && self.children.is_empty()
            && !self.inline_ifc_owned_by_root
        {
            // An empty box: only its insets.
            ContentWidths::fixed(0.0)
        } else {
            return None;
        };
        Some(self.clamp_content_widths(content.grown_by(insets.horizontal()), proposal))
    }

    /// The widths of the formatting context this inline root shaped last.
    ///
    /// The context counts each atomic child at the width it measured to,
    /// which follows the width the root was measured at. Atomic children
    /// that report their own content widths correct that: their extra
    /// natural width adds to the maximum, and their minimums bound the
    /// minimum. With several hard-broken paragraphs the maximum can
    /// overestimate; when no word outgrows the widest atomic box the
    /// minimum is the largest atomic minimum and can miss a longer word.
    fn inline_root_content_widths(&self, arena: &NodeArena) -> Option<ContentWidths> {
        const EPSILON: f32 = 0.01;
        let site = self.inline_ifc_layout_call_site.as_ref()?;
        // A measure that reshaped leaves its plan pending until place.
        let (cache_key, plan) = match (site.pending.as_ref(), site.current.as_ref()) {
            (Some(pending), _) => (&pending.cache_key, &pending.plan),
            (None, Some(install)) => (&install.cache_key, &install.plan),
            (None, None) => return None,
        };
        let context = site.cache.context_for(cache_key)?;
        let shaped = context.content_widths();

        let mut rigid = true;
        let mut extra_max = 0.0_f32;
        let mut widest_measured = 0.0_f32;
        let mut widest_min = 0.0_f32;
        for op in plan {
            let InlineIfcNodeInstallOp::Atomic { atomic } = op else {
                continue;
            };
            let measured = atomic.aligned_rect.width.max(0.0);
            // An atomic child that cannot tell leaves the root unable to.
            let own = arena
                .get(atomic.node_key)?
                .element
                .content_widths(arena)
                .filter(|widths| widths.min.is_finite() && widths.max.is_finite())?;
            rigid &= (own.min - measured).abs() <= EPSILON && (own.max - measured).abs() <= EPSILON;
            extra_max += own.max - measured;
            widest_measured = widest_measured.max(measured);
            widest_min = widest_min.max(own.min);
        }
        if rigid {
            return Some(shaped);
        }
        let max = (shaped.max + extra_max).max(0.0);
        let min = if !context.allows_wrap() {
            max
        } else if shaped.min > widest_measured + EPSILON {
            // A word is wider than every atomic box: text sets the minimum.
            shaped.min.max(widest_min)
        } else {
            widest_min
        };
        Some(ContentWidths {
            min: min.clamp(0.0, max),
            max,
        })
    }

    /// Flex and Flow content: children side by side on a line add up with
    /// the gaps; stacked or wrapping children take the widest. `None` when
    /// an in-flow child cannot tell.
    fn axis_content_widths(
        &self,
        arena: &NodeArena,
        proposal: LayoutProposal,
        insets: ResolvedLayoutInsets,
    ) -> Option<ContentWidths> {
        let is_row = matches!(
            self.computed_style.layout_axis_direction(),
            FlowDirection::Row
        );
        let wraps = matches!(self.computed_style.layout, Layout::Flow { .. })
            && matches!(self.computed_style.layout_flow_wrap(), FlowWrap::Wrap);
        let absolute_mask = self.compute_children_absolute_mask(arena);
        let mut count = 0_usize;
        let mut sum = ContentWidths::fixed(0.0);
        let mut widest = ContentWidths::fixed(0.0);
        for (&child_key, &absolute) in self.children.iter().zip(&absolute_mask) {
            if absolute {
                continue;
            }
            let Some(node) = arena.get(child_key) else {
                continue;
            };
            let widths = node
                .element
                .content_widths(arena)
                .filter(|widths| widths.min.is_finite() && widths.max.is_finite())?;
            count += 1;
            sum.min += widths.min;
            sum.max += widths.max;
            widest.min = widest.min.max(widths.min);
            widest.max = widest.max.max(widths.max);
        }
        if !is_row {
            return Some(widest);
        }
        let (width, _) = self.measured_size();
        let gap = resolve_px(
            self.box_lengths().gap,
            (width - insets.horizontal()).max(0.0),
            proposal.viewport_width,
            proposal.viewport_height,
        );
        let gaps = gap * count.saturating_sub(1) as f32;
        Some(if wraps {
            ContentWidths {
                min: widest.min,
                max: sum.max + gaps,
            }
        } else {
            sum.grown_by(gaps)
        })
    }

    /// Applies `min_width` / `max_width` as measuring does.
    fn clamp_content_widths(
        &self,
        widths: ContentWidths,
        proposal: LayoutProposal,
    ) -> ContentWidths {
        let resolve = |value| {
            Self::resolve_size_constraint(
                value,
                proposal.percent_base_width,
                proposal.viewport_width,
                proposal.viewport_height,
            )
        };
        let min = resolve(self.computed_style.min_width).unwrap_or(0.0);
        let max = resolve(self.computed_style.max_width).map(|max| max.max(min));
        let clamp = |width: f32| {
            let width = width.max(min);
            max.map_or(width, |max| width.min(max))
        };
        ContentWidths {
            min: clamp(widths.min),
            max: clamp(widths.max),
        }
    }
}

impl Element {
    /// Distance from the top of the border box to the first text baseline,
    /// from the latest measurement, or `None` when this element has no
    /// text or cannot tell: never measured, a custom layout that does not
    /// report one, or an inline element whose root formats it.
    pub(super) fn intrinsic_first_baseline(&self, arena: &NodeArena) -> Option<f32> {
        if self.inline_ifc_owned_by_root {
            return None;
        }
        let proposal = self.last_layout_proposal?;
        let baseline = if let Some(layout) = &self.features.custom_layout {
            let (width, height) = self.measured_size();
            layout.first_baseline(&self.features.custom_layout_cache)?
                + self.local_inner_rect_for_frame_size(width, height).y
        } else if self.is_owning_inline_ifc_root_role() {
            let (width, height) = self.measured_size();
            self.inline_root_first_baseline(arena)?
                + self.local_inner_rect_for_frame_size(width, height).y
        } else if matches!(
            self.computed_style.layout,
            Layout::Flex { .. } | Layout::Flow { .. }
        ) {
            self.axis_first_baseline(arena, proposal)?
        } else {
            return None;
        };
        (baseline.is_finite() && baseline >= 0.0).then_some(baseline)
    }

    /// The first line's baseline in this inline root's content box.
    ///
    /// Inline layout sits an atomic box with its bottom edge on the line's
    /// baseline. A first line of atomic boxes only therefore has no text of
    /// its own, and the baseline is that of the first box that reports one,
    /// where the line put it.
    fn inline_root_first_baseline(&self, arena: &NodeArena) -> Option<f32> {
        let site = self.inline_ifc_layout_call_site.as_ref()?;
        // A measure that reshaped leaves its plan pending until place.
        let (cache_key, plan, top_offset) = match (site.pending.as_ref(), site.current.as_ref()) {
            (Some(pending), _) => (
                &pending.cache_key,
                &pending.plan,
                pending.content_top_offset,
            ),
            (None, Some(install)) => (
                &install.cache_key,
                &install.plan,
                install.content_top_offset,
            ),
            (None, None) => return None,
        };
        let context = site.cache.context_for(cache_key)?;
        if let Some(line_bottom) = context.first_line_bottom_without_text() {
            let boxed = plan.iter().find_map(|op| {
                let InlineIfcNodeInstallOp::Atomic { atomic } = op else {
                    return None;
                };
                if atomic.aligned_rect.y >= line_bottom {
                    return None;
                }
                let baseline = arena.get(atomic.node_key)?.element.first_baseline(arena)?;
                Some(atomic.aligned_rect.y + baseline)
            });
            if let Some(baseline) = boxed {
                return Some(baseline - top_offset);
            }
        }
        Some(context.first_baseline()? - top_offset)
    }

    /// The baseline of the first in-flow child that reports one (in a row,
    /// on the first line only), offset by where the axis layout puts that
    /// child. Walks the retained solver plan with the offset helpers
    /// placement uses; a child's cross size is its measured size, or the
    /// line's when it stretches.
    fn axis_first_baseline(&self, arena: &NodeArena, proposal: LayoutProposal) -> Option<f32> {
        let info = self.flex_info.as_deref()?;
        let is_row = matches!(
            self.computed_style.layout_axis_direction(),
            FlowDirection::Row
        );
        let frame = self.resolve_layout_sizes(proposal).axis_place_constraint;
        let inner = self.local_inner_rect_for_frame_size(frame.width, frame.height);
        let (main_limit, cross_limit) = if is_row {
            (inner.width, inner.height)
        } else {
            (inner.height, inner.width)
        };
        let gap = resolve_px(
            self.box_lengths().gap,
            main_limit,
            proposal.viewport_width,
            proposal.viewport_height,
        );
        let align = self.computed_style.layout_axis_align();
        let justify = self.computed_style.layout_axis_justify_content();
        let stretches =
            self.computed_style.layout_axis_cross_size() == crate::style::CrossSize::Stretch;
        let main_offset = self.scroll.window.as_ref().map_or(0.0, |w| w.leading());

        let cross_cursor = cross_start_offset(cross_limit, info.total_cross, align);
        for (line_index, line) in info.lines.iter().enumerate() {
            if is_row && line_index > 0 {
                break;
            }
            let line_main = info.line_main_sum.get(line_index).copied()?;
            let line_cross = info.line_cross_max.get(line_index).copied()?;
            let mut item_count = 0_usize;
            let mut previous = None;
            for item in line {
                if previous != Some(item.child_index) {
                    item_count += 1;
                    previous = Some(item.child_index);
                }
            }
            let (mut main_cursor, distributed_gap) =
                main_axis_start_and_gap(main_limit, line_main, gap, item_count, justify);
            main_cursor += main_offset;
            for (item_index, item) in line.iter().enumerate() {
                let child = self
                    .children
                    .get(item.child_index)
                    .and_then(|&key| arena.get(key));
                if let Some(node) = child
                    && let Some(baseline) = node.element.first_baseline(arena)
                {
                    let child = &**node.element;
                    let y = if is_row {
                        let stretched = stretches && child.flex_props().allows_cross_stretch(true);
                        let cross = if stretched {
                            line_cross
                        } else {
                            child.measured_size().1
                        };
                        cross_cursor + cross_item_offset(line_cross, cross.max(0.0), align)
                    } else {
                        main_cursor
                    };
                    return Some(inner.y + y + baseline);
                }
                main_cursor += item.main;
                if line
                    .get(item_index + 1)
                    .is_some_and(|next| next.child_index != item.child_index)
                {
                    main_cursor += distributed_gap;
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
