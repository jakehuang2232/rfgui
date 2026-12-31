#[derive(Clone)]
pub(super) struct SelfDecorationPaintOps {
    fill: Option<crate::view::paint::DrawRectOp>,
    border: Option<crate::view::paint::DrawRectOp>,
}

/// Per-child "renders outside the inner clip" flags, in child order, and
/// whether the remaining children need the inner clip.
#[derive(Clone)]
pub(super) struct ChildClipClassification {
    outside_inner_clip: std::sync::Arc<[bool]>,
    clip_children: bool,
}

#[derive(Clone, Copy)]
struct SelfPaintRecordingGeometry {
    bounds: crate::view::base_component::Rect,
}

struct PreparedSelfPaintRecord {
    geometry: SelfPaintRecordingGeometry,
    shadows: std::sync::Arc<[crate::view::paint::PreparedShadowOp]>,
    decoration: SelfDecorationPaintOps,
    payload_identity: crate::view::paint::PaintPayloadIdentity,
}

impl PreparedSelfPaintRecord {
    /// The border box grown to cover the outer shadows.
    fn ink_bounds(&self) -> crate::view::base_component::Rect {
        crate::view::paint::bounds_with_shadow_ink(self.geometry.bounds, &self.shadows)
    }
}

impl SelfDecorationPaintOps {
    const fn empty() -> Self {
        Self {
            fill: None,
            border: None,
        }
    }

    const fn fill(fill: crate::view::paint::DrawRectOp) -> Self {
        Self {
            fill: Some(fill),
            border: None,
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &crate::view::paint::DrawRectOp> {
        self.fill.iter().chain(&self.border)
    }

    /// These and the box's shadows, in paint order.
    pub(super) fn into_box_paint_ops(
        self,
        shadows: impl IntoIterator<Item = crate::view::paint::PreparedShadowOp>,
    ) -> Vec<crate::view::paint::PaintOp> {
        crate::view::paint::box_paint_ops(shadows, self.fill, self.border)
    }

    #[cfg(test)]
    fn test_len(&self) -> usize {
        usize::from(self.fill.is_some()) + usize::from(self.border.is_some())
    }
}

impl IntoIterator for SelfDecorationPaintOps {
    type Item = crate::view::paint::DrawRectOp;
    type IntoIter =
        std::iter::Flatten<std::array::IntoIter<Option<crate::view::paint::DrawRectOp>, 2>>;

    fn into_iter(self) -> Self::IntoIter {
        [self.fill, self.border].into_iter().flatten()
    }
}

impl Element {
    #[cfg(test)]
    pub(crate) fn hold_vertical_scrollbar_for_test(&mut self, is_held: bool) {
        let mut scrollbars = Scrollbars::HIDDEN;
        scrollbars.point_at(is_held.then_some((scrollbars::ScrollbarAxis::Vertical, scrollbar_visibility::Hold::On)));
        set_rare!(self.scroll, scrollbars, scrollbars);
    }

    #[cfg(test)]
    pub(crate) fn inline_ifc_decoration_package_for_test(
        &mut self,
    ) -> Option<
        &mut crate::view::inline_formatting_context::InlineIfcElementDecorationDrawRectPackage,
    > {
        self.inline_span
            .make_mut()
            .packages
            .as_deref_mut()?
            .decoration_draw_rect
            .as_mut()
    }

    #[cfg(test)]
    pub(crate) fn set_should_paint_for_test(&mut self, should_paint: bool) {
        self.core.should_paint = should_paint;
    }

    fn requires_child_mask_surface(&self, arena: &crate::view::node_arena::NodeArena) -> bool {
        !self.children.is_empty() && self.child_clip_classification(arena).clip_children
    }

    /// Which children render outside the inner clip, and whether the rest
    /// must be clipped. A coverage walk asks from several hooks per owner and
    /// reads the arena immutably, so one walk computes it once per owner.
    pub(super) fn child_clip_classification(
        &self,
        arena: &crate::view::node_arena::NodeArena,
    ) -> ChildClipClassification {
        if self.children.is_empty() {
            return ChildClipClassification {
                clip_children: false,
                outside_inner_clip: std::sync::Arc::default(),
            };
        }
        let memo_key =
            crate::view::paint::coverage_walk::active().map(|walk| (walk, arena.mutation_clock()));
        if let Some(key) = memo_key
            && let Some(memo) = self.child_clip_memo.borrow().as_ref()
            && memo.0 == key
        {
            return memo.1.clone();
        }
        let outside_inner_clip = self.children_outside_inner_clip(arena);
        let outer_radii = normalize_corner_radii(
            self.border_radii,
            self.layout_state.layout_size.width.max(0.0),
            self.layout_state.layout_size.height.max(0.0),
        );
        let inner_radii = self.inner_clip_radii(outer_radii);
        let classification = ChildClipClassification {
            clip_children: self.should_clip_children(&outside_inner_clip, inner_radii, arena),
            outside_inner_clip,
        };
        if let Some(key) = memo_key {
            *self.child_clip_memo.borrow_mut() = Some(Box::new((key, classification.clone())));
        }
        classification
    }

    pub(super) fn prepared_retained_child_mask_plan(
        &self,
        arena: &crate::view::node_arena::NodeArena,
        recording_context: &crate::view::paint::PaintRecordingContext,
    ) -> Option<crate::view::paint::RetainedChildMaskPlan> {
        if (self.scroll_direction != ScrollDirection::None
            && !recording_context.authorizes_generic_scroll_host_root(self.stable_id()))
            || (self.is_fragmentable_inline_element() && self.inline_span.paint_fragments.len() > 1)
            || !self.requires_child_mask_surface(arena)
        {
            return None;
        }
        let outer_radii = normalize_corner_radii(
            self.border_radii,
            self.layout_state.layout_size.width.max(0.0),
            self.layout_state.layout_size.height.max(0.0),
        );
        let inner_radii = self.inner_clip_radii(outer_radii);
        let bounds = self.inner_clip_rect();
        // The host's right to clip and the parts of its children are looked at
        // every time, also for changes without a dirty notification. Only the
        // lists of children are kept.
        let outside_inner_clip = self.child_clip_classification(arena).outside_inner_clip;
        let plan = crate::view::paint::RetainedChildMaskPlan::new(
            bounds,
            inner_radii.to_array(),
            &self.children,
            &outside_inner_clip,
            self.child_mask_recording_inputs.borrow().as_deref(),
        )?;
        *self.child_mask_recording_inputs.borrow_mut() = Some(Box::new(plan.clone()));
        Some(plan)
    }

    fn measure_flex_children(
        &mut self,
        proposal: LayoutProposal,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        let insets = resolve_layout_insets(
            self.box_lengths().border_widths,
            self.box_lengths().padding,
            proposal.viewport_width,
            proposal.viewport_height,
        );

        let sizes = self.resolve_layout_sizes(proposal);
        let measure_w = if self.layout_width(&proposal) == SizeValue::Auto {
            proposal.width.max(0.0)
        } else {
            sizes.axis_measure_constraint.width
        };
        let measure_h = if self.layout_height(&proposal) == SizeValue::Auto {
            proposal.height.max(0.0)
        } else {
            sizes.axis_measure_constraint.height
        };
        let inner_w = self.inner_extent(&proposal, measure_w, insets.horizontal(), true);
        let inner_h = self.inner_extent(&proposal, measure_h, insets.vertical(), false);

        let (child_available_width, child_available_height) = match self.scroll_direction {
            ScrollDirection::None => (inner_w, inner_h),
            ScrollDirection::Vertical => (inner_w, 1_000_000.0),
            ScrollDirection::Horizontal => (1_000_000.0, inner_h),
            ScrollDirection::Both => (1_000_000.0, 1_000_000.0),
        };

        let child_percent_base_width = if self.width_is_known(proposal) {
            Some(inner_w)
        } else {
            None
        };
        let child_percent_base_height = if self.height_is_known(proposal) {
            Some(inner_h)
        } else {
            None
        };

        let absolute_mask = self.compute_children_absolute_mask(arena);
        let is_row = matches!(
            self.computed_style.layout_axis_direction(),
            FlowDirection::Row
        );
        let is_real_flex = matches!(self.computed_style.layout, Layout::Flex { .. });
        let solver_wrap =
            !is_real_flex && matches!(self.computed_style.layout_flow_wrap(), FlowWrap::Wrap);
        let (main_size, mut main_limit) = if is_row {
            (self.layout_width(&proposal), inner_w)
        } else {
            (self.layout_height(&proposal), inner_h)
        };
        let mut main_min = 0.0;
        if main_size == SizeValue::Auto && main_limit >= crate::view::layout::SCROLL_EXPANDED_LIMIT
        {
            main_limit = f32::INFINITY;
            main_min = self.min_content_extent(proposal, &insets, is_row);
        }
        let solver_gap = resolve_box_length(
            self.box_lengths().gap,
            proposal.viewport_width,
            proposal.viewport_height,
        );
        let outputs = crate::view::layout::measure::measure_axis(
            crate::view::layout::measure::MeasureAxisInputs {
                layout: self.computed_style.layout,
                children: &self.children,
                absolute_mask: &absolute_mask,
                is_row,
                is_real_flex,
                solver_wrap,
                cross_size: self.computed_style.layout_axis_cross_size(),
                solver_gap,
                main_limit,
                main_min,
                child_available_width,
                child_available_height,
                child_percent_base_width,
                child_percent_base_height,
                viewport_width: proposal.viewport_width,
                viewport_height: proposal.viewport_height,
            },
            arena,
        );

        if self.layout_width(&proposal) == SizeValue::Auto {
            let auto_width = if is_row {
                outputs.flex_info.total_main
            } else {
                outputs.flex_info.total_cross
            };
            self.core.set_width(auto_width + insets.horizontal());
        }
        if self.layout_height(&proposal) == SizeValue::Auto {
            let auto_height = if is_row {
                outputs.flex_info.total_cross
            } else {
                outputs.flex_info.total_main
            };
            self.core.set_height(auto_height + insets.vertical());
        }

        self.layout_state.content_size = outputs.content_size;
        self.flex_info = Some(Box::new(outputs.flex_info));
    }

    /// Measures the children through the custom layout policy. Insets,
    /// available space, percentage bases and scrolling axes resolve as in
    /// [`Self::measure_flex_children`]; the policy's content size becomes
    /// the auto width and height.
    fn measure_custom_children(
        &mut self,
        proposal: LayoutProposal,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        let Some(layout) = self.features.custom_layout.clone() else {
            return;
        };
        let insets = resolve_layout_insets(
            self.box_lengths().border_widths,
            self.box_lengths().padding,
            proposal.viewport_width,
            proposal.viewport_height,
        );

        let sizes = self.resolve_layout_sizes(proposal);
        let measure_w = if self.layout_width(&proposal) == SizeValue::Auto {
            proposal.width.max(0.0)
        } else {
            sizes.axis_measure_constraint.width
        };
        let measure_h = if self.layout_height(&proposal) == SizeValue::Auto {
            proposal.height.max(0.0)
        } else {
            sizes.axis_measure_constraint.height
        };
        let inner_w = self.inner_extent(&proposal, measure_w, insets.horizontal(), true);
        let inner_h = self.inner_extent(&proposal, measure_h, insets.vertical(), false);
        let (child_available_width, child_available_height) =
            self.child_layout_limits_for_inner_size(inner_w, inner_h);
        let child_percent_base_width = self.width_is_known(proposal).then_some(inner_w);
        let child_percent_base_height = self.height_is_known(proposal).then_some(inner_h);

        // Absolutely positioned children are measured as in the axis
        // layouts; the policy never sees them.
        let absolute_mask = self.compute_children_absolute_mask(arena);
        let child_constraints = LayoutConstraints {
            max_width: child_available_width,
            max_height: child_available_height,
            viewport_width: proposal.viewport_width,
            viewport_height: proposal.viewport_height,
            percent_base_width: child_percent_base_width,
            percent_base_height: child_percent_base_height,
        };
        for (&child_key, _) in self
            .children
            .iter()
            .zip(&absolute_mask)
            .filter(|(_, absolute)| **absolute)
        {
            crate::view::layout::measure::measure_child_if_needed(
                arena,
                child_key,
                child_constraints,
            );
        }

        let in_flow = self.in_flow_children(&absolute_mask);
        let (width_is_definite, height_is_definite) = self.custom_layout_definite_axes(proposal);
        let mut cache = self.features.make_mut().custom_layout_cache.take();
        let content = crate::view::layout::policy::measure_children(
            &layout,
            &mut cache,
            arena,
            &in_flow,
            crate::view::layout::LayoutSpace::new(
                child_available_width,
                child_available_height,
                width_is_definite,
                height_is_definite,
                crate::view::layout::Size::new(proposal.viewport_width, proposal.viewport_height),
                child_percent_base_width,
                child_percent_base_height,
            ),
        );
        self.features.make_mut().custom_layout_cache = cache;

        if self.layout_width(&proposal) == SizeValue::Auto {
            self.core.set_width(content.width + insets.horizontal());
        }
        if self.layout_height(&proposal) == SizeValue::Auto {
            self.core.set_height(content.height + insets.vertical());
        }
        self.layout_state.content_size = Size {
            width: content.width,
            height: content.height,
        };
    }

    pub(super) fn self_decoration_paint_ops(
        &self,
        paint_offset: [f32; 2],
    ) -> SelfDecorationPaintOps {
        if !self.core.should_paint {
            return SelfDecorationPaintOps::empty();
        }
        let fill_color = self.drawn_background_color().to_rgba_f32();
        let gradient_paint = self.computed_style.background_image.as_ref().map(|g| {
            resolve_gradient_paint(
                g,
                self.layout_state.layout_size.width.max(0.0),
                self.layout_state.layout_size.height.max(0.0),
            )
        });
        let border_gradient_paint = self.computed_style.border_image.as_ref().map(|g| {
            resolve_gradient_paint(
                g,
                self.layout_state.layout_size.width.max(0.0),
                self.layout_state.layout_size.height.max(0.0),
            )
        });
        let max_bw = (self
            .layout_state
            .layout_size
            .width
            .min(self.layout_state.layout_size.height))
            * 0.5;
        let left = self.border_widths.left.clamp(0.0, max_bw);
        let right = self.border_widths.right.clamp(0.0, max_bw);
        let top = self.border_widths.top.clamp(0.0, max_bw);
        let bottom = self.border_widths.bottom.clamp(0.0, max_bw);

        let outer_radii = normalize_corner_radii(
            self.border_radii,
            self.layout_state.layout_size.width.max(0.0),
            self.layout_state.layout_size.height.max(0.0),
        );
        let position = [
            self.layout_state.layout_position.x + paint_offset[0],
            self.layout_state.layout_position.y + paint_offset[1],
        ];
        let mut fill = RectPassParams {
            position,
            size: [
                self.layout_state.layout_size.width,
                self.layout_state.layout_size.height,
            ],
            fill_color,
            opacity: 1.0,
            gradient: gradient_paint,
            ..Default::default()
        };
        fill.set_border_widths(left, right, top, bottom);
        fill.set_border_radii(outer_radii.to_array());
        let mut ops = SelfDecorationPaintOps::fill(crate::view::paint::DrawRectOp {
            params: fill,
            mode: RectRenderMode::FillOnly,
        });

        if left <= 0.0 && right <= 0.0 && top <= 0.0 && bottom <= 0.0 {
            return ops;
        }

        let mut border = RectPassParams {
            position,
            size: [
                self.layout_state.layout_size.width,
                self.layout_state.layout_size.height,
            ],
            fill_color: [0.0, 0.0, 0.0, 0.0],
            opacity: 1.0,
            border_gradient: border_gradient_paint,
            ..Default::default()
        };
        let border_colors = self.drawn_border_colors();
        border.set_border_side_colors(
            border_colors.left.to_rgba_f32(),
            border_colors.right.to_rgba_f32(),
            border_colors.top.to_rgba_f32(),
            border_colors.bottom.to_rgba_f32(),
        );
        border.set_border_widths(left, right, top, bottom);
        border.set_border_radii(outer_radii.to_array());
        ops.border = Some(crate::view::paint::DrawRectOp {
            params: border,
            mode: RectRenderMode::BorderOnly,
        });
        ops
    }

    pub(super) fn record_shadow_node_paint_artifact(
        &self,
        owner: crate::view::node_arena::NodeKey,
        properties: crate::view::compositor::property_tree::PropertyTreeState,
        content_revision: crate::view::paint::PaintContentRevision,
    ) -> Option<crate::view::paint::RecordedChunk> {
        use crate::view::paint::RecordedChunk;
        if !self.layout_state.should_render {
            return None;
        }
        let prepared = self.prepared_self_paint_record()?;
        let metadata = Self::self_paint_metadata(owner, properties, content_revision, &prepared);
        let shadows = prepared.shadows.iter().cloned();
        let ops = prepared.decoration.into_box_paint_ops(shadows);
        Some(RecordedChunk { metadata, ops })
    }

    pub(super) fn record_shadow_node_paint_metadata(
        &self,
        owner: crate::view::node_arena::NodeKey,
        properties: crate::view::compositor::property_tree::PropertyTreeState,
        content_revision: crate::view::paint::PaintContentRevision,
    ) -> Option<crate::view::paint::PaintChunkMetadata> {
        if !self.layout_state.should_render {
            return None;
        }
        let prepared = self.prepared_self_paint_record()?;
        Some(Self::self_paint_metadata(
            owner,
            properties,
            content_revision,
            &prepared,
        ))
    }

    /// The self-decoration chunk's metadata for one prepared record, so the
    /// metadata and the artifact of a record cannot disagree.
    fn self_paint_metadata(
        owner: crate::view::node_arena::NodeKey,
        properties: crate::view::compositor::property_tree::PropertyTreeState,
        content_revision: crate::view::paint::PaintContentRevision,
        prepared: &PreparedSelfPaintRecord,
    ) -> crate::view::paint::PaintChunkMetadata {
        use crate::view::paint::{PaintChunkId, PaintChunkMetadata, PaintChunkRole};
        PaintChunkMetadata {
            frame: crate::view::paint::PaintChunkFrame::Viewport,
            id: PaintChunkId {
                owner,
                scope: crate::view::paint::PaintPropertyScope::SelfPaint,
                phase: crate::view::paint::PaintNodePhase::BeforeChildren,
                slot: 0,
                role: PaintChunkRole::SelfDecoration,
            },
            owner,
            bounds: prepared.ink_bounds(),
            properties,
            content_revision,
            payload_identity: prepared.payload_identity.clone(),
        }
    }

    fn prepared_self_paint_record(&self) -> Option<PreparedSelfPaintRecord> {
        self.prepared_self_paint_from_inputs(self.self_paint_recording_geometry())
    }

    /// Produces the one geometry input shared by metadata-only and full
    /// artifact recording.
    fn self_paint_recording_geometry(&self) -> SelfPaintRecordingGeometry {
        SelfPaintRecordingGeometry {
            bounds: Rect {
                x: self.layout_state.layout_position.x,
                y: self.layout_state.layout_position.y,
                width: self.layout_state.layout_size.width.max(0.0),
                height: self.layout_state.layout_size.height.max(0.0),
            },
        }
    }

    /// The box an inset shadow falls in, which is `rect` within its border,
    /// and that box's corner radii. The border at the start and the end of a
    /// wrapped inline element is only on its first and its last rect.
    fn inset_shadow_box(&self, rect: Rect, is_first: bool, is_last: bool) -> (Rect, CornerRadii) {
        let max_width = rect.width.min(rect.height) * 0.5;
        let border = |width: f32, is_drawn: bool| {
            if is_drawn {
                width.clamp(0.0, max_width)
            } else {
                0.0
            }
        };
        let left = border(self.border_widths.left, is_first);
        let right = border(self.border_widths.right, is_last);
        let top = border(self.border_widths.top, true);
        let bottom = border(self.border_widths.bottom, true);
        let mut radii = self.border_radii;
        if !is_first {
            (radii.top_left, radii.bottom_left) = (0.0, 0.0);
        }
        if !is_last {
            (radii.top_right, radii.bottom_right) = (0.0, 0.0);
        }
        let radii = normalize_corner_radii(radii, rect.width, rect.height);
        let inner = Rect {
            x: rect.x + left,
            y: rect.y + top,
            width: rect.width - left - right,
            height: rect.height - top - bottom,
        };
        // Under a border with sides that differ, the wider one decides: the
        // border covers what the shadow has too much there.
        let radii = CornerRadii {
            top_left: radii.top_left - left.max(top),
            top_right: radii.top_right - right.max(top),
            bottom_right: radii.bottom_right - right.max(bottom),
            bottom_left: radii.bottom_left - left.max(bottom),
        };
        (
            inner,
            normalize_corner_radii(radii, inner.width, inner.height),
        )
    }

    /// Nothing where the background covers it.
    pub(super) fn backdrop_paint_ops(&self) -> Vec<crate::view::paint::PreparedBackdropOp> {
        let Some(look) = &self.features.backdrop else {
            return Vec::new();
        };
        let border = &self.border_widths;
        // A gradient is drawn instead of the color.
        let is_covered = self.computed_style.background_image.is_none()
            && self.drawn_background_color().to_rgba_f32()[3] >= 1.0
            && [border.left, border.right, border.top, border.bottom] == [0.0; 4];
        if !self.layout_state.should_render || is_covered {
            return Vec::new();
        }
        let own = [Rect {
            x: self.layout_state.layout_position.x,
            y: self.layout_state.layout_position.y,
            width: self.layout_state.layout_size.width,
            height: self.layout_state.layout_size.height,
        }];
        let fragments = &self.inline_span.paint_fragments;
        let rects = if self.is_fragmentable_inline_element() && !fragments.is_empty() {
            fragments.as_slice()
        } else {
            &own
        };
        let last = rects.len() - 1;
        let mut ops = Vec::with_capacity(rects.len());
        for (index, &rect) in rects.iter().enumerate() {
            let mut radii = self.border_radii;
            if index != 0 {
                (radii.top_left, radii.bottom_left) = (0.0, 0.0);
            }
            if index != last {
                (radii.top_right, radii.bottom_right) = (0.0, 0.0);
            }
            let radii = normalize_corner_radii(radii, rect.width, rect.height).to_array();
            ops.extend(crate::view::paint::PreparedBackdropOp::new(
                rect,
                radii,
                look.clone(),
            ));
        }
        ops
    }

    /// Outer shadows first, then inset ones, each in the order given.
    pub(super) fn prepared_shadow_ops(&self) -> Option<Vec<crate::view::paint::PreparedShadowOp>> {
        if !self.core.should_paint || self.features.box_shadows.is_empty() {
            return Some(Vec::new());
        }
        if let Some(prepared) = self.replay_prepared_shadow_ops() {
            return Some(prepared);
        }
        let fragment_rects = if self.is_fragmentable_inline_element()
            && !self.inline_span.paint_fragments.is_empty()
        {
            self.inline_span.paint_fragments.clone()
        } else {
            vec![Rect {
                x: self.layout_state.layout_position.x,
                y: self.layout_state.layout_position.y,
                width: self.layout_state.layout_size.width,
                height: self.layout_state.layout_size.height,
            }]
        };
        if fragment_rects.iter().any(|fragment| {
            [fragment.x, fragment.y, fragment.width, fragment.height]
                .iter()
                .any(|value| !value.is_finite())
                || fragment.width <= 0.0
                || fragment.height <= 0.0
        }) {
            return None;
        }
        let mut prepared =
            Vec::with_capacity(fragment_rects.len() * self.features.box_shadows.len());
        let mut inset = Vec::new();
        let last = fragment_rects.len() - 1;
        for (index, fragment) in fragment_rects.into_iter().enumerate() {
            let outer_radii =
                normalize_corner_radii(self.border_radii, fragment.width, fragment.height);
            for shadow in &self.features.box_shadows {
                if !shadow.offset_x.is_finite()
                    || !shadow.offset_y.is_finite()
                    || !shadow.blur.is_finite()
                    || !shadow.spread.is_finite()
                {
                    return None;
                }
                let color = shadow.color.to_rgba_f32();
                if !crate::style::color::is_drawable(&color) {
                    return None;
                }
                let spread = shadow.spread;
                let params = ShadowParams {
                    offset_x: shadow.offset_x,
                    offset_y: shadow.offset_y,
                    blur_radius: shadow.blur.max(0.0),
                    color,
                    opacity: 1.0,
                    inset: None,
                    caster: None,
                };
                if shadow.inset {
                    let (inner, radii) = self.inset_shadow_box(fragment, index == 0, index == last);
                    // A box that is all border has no inside.
                    if inner.width <= 0.0 || inner.height <= 0.0 {
                        continue;
                    }
                    let opening =
                        expand_corner_radii_for_spread(radii, -spread, inner.width, inner.height);
                    inset.push(crate::view::paint::PreparedShadowOp::new(
                        ShadowShape::rounded_rect_with_radii(
                            inner.x,
                            inner.y,
                            inner.width,
                            inner.height,
                            radii.to_array(),
                        ),
                        ShadowParams {
                            inset: Some(crate::view::render_pass::ShadowInset {
                                spread,
                                radii: opening.to_array(),
                            }),
                            ..params
                        },
                    )?);
                    continue;
                }
                let shadow_radii = expand_corner_radii_for_spread(
                    outer_radii,
                    spread,
                    fragment.width,
                    fragment.height,
                );
                let mesh = ShadowShape::rounded_rect_with_radii(
                    fragment.x - spread,
                    fragment.y - spread,
                    fragment.width + spread * 2.0,
                    fragment.height + spread * 2.0,
                    shadow_radii.to_array(),
                );
                // As in CSS, a spread that shrinks the shadow to nothing
                // leaves no shadow, whatever its blur.
                if mesh.width <= 0.0 || mesh.height <= 0.0 {
                    continue;
                }
                prepared.push(crate::view::paint::PreparedShadowOp::new(
                    mesh,
                    ShadowParams {
                        caster: Some(crate::view::render_pass::ShadowCaster {
                            spread,
                            radii: outer_radii.to_array(),
                        }),
                        ..params
                    },
                )?);
            }
        }
        prepared.append(&mut inset);
        Some(prepared)
    }

    fn install_inline_ifc_rollout_packages_from_candidate(
        &mut self,
        packages: Option<&InlineIfcDistributedElementPackages>,
    ) {
        match packages {
            Some(packages) => {
                self.inline_span.make_mut().packages = Some(Box::new(
                    ElementInlineIfcRolloutPackages::from_inline_ifc_distributed(packages),
                ));
            }
            None => {
                if let Some(span) = self.inline_span.get_mut() {
                    span.packages = None;
                }
            }
        }
    }

    fn inline_ifc_fragment_draw_rect_pass_metadata(
        &self,
        fragment: &crate::view::inline_formatting_context::InlineIfcElementDecorationDrawRect,
        paint_offset: [f32; 2],
    ) -> ElementInlineIfcDrawRectPassMetadata {
        let metadata = fragment.metadata;
        // Not those the box was laid out with: colors change without a layout.
        let fill_color = self.drawn_background_color().to_rgba_f32();
        let border_colors = self.drawn_border_colors();
        let border_colors = [
            border_colors.left.to_rgba_f32(),
            border_colors.right.to_rgba_f32(),
            border_colors.top.to_rgba_f32(),
            border_colors.bottom.to_rgba_f32(),
        ];
        let max_bw = metadata.size[0].min(metadata.size[1]) * 0.5;
        let left = if fragment.is_first_for_source {
            metadata.border_widths[0].clamp(0.0, max_bw)
        } else {
            0.0
        };
        let right = if fragment.is_last_for_source {
            metadata.border_widths[1].clamp(0.0, max_bw)
        } else {
            0.0
        };
        let top = metadata.border_widths[2].clamp(0.0, max_bw);
        let bottom = metadata.border_widths[3].clamp(0.0, max_bw);
        let mut fragment_radii = self.border_radii;
        if !fragment.is_first_for_source {
            fragment_radii.top_left = 0.0;
            fragment_radii.bottom_left = 0.0;
        }
        if !fragment.is_last_for_source {
            fragment_radii.top_right = 0.0;
            fragment_radii.bottom_right = 0.0;
        }
        let outer_radii =
            normalize_corner_radii(fragment_radii, metadata.size[0], metadata.size[1]);
        let mut fill = {
            let mut params = RectPassParams {
                position: [
                    metadata.position[0] + paint_offset[0],
                    metadata.position[1] + paint_offset[1],
                ],
                size: metadata.size,
                fill_color,
                opacity: 1.0,
                ..Default::default()
            };
            params.set_border_widths(left, right, top, bottom);
            params.set_border_radii(outer_radii.to_array());
            params
        };
        let border = if left <= 0.0 && right <= 0.0 && top <= 0.0 && bottom <= 0.0 {
            None
        } else {
            let mut params = RectPassParams {
                position: [
                    metadata.position[0] + paint_offset[0],
                    metadata.position[1] + paint_offset[1],
                ],
                size: metadata.size,
                fill_color: [0.0, 0.0, 0.0, 0.0],
                opacity: 1.0,
                border_color: border_colors[0],
                ..Default::default()
            };
            params.set_border_side_colors(
                border_colors[0],
                border_colors[1],
                border_colors[2],
                border_colors[3],
            );
            params.set_border_widths(left, right, top, bottom);
            params.set_border_radii(outer_radii.to_array());
            Some(params)
        };
        if let Some(border) = &border {
            fill.border_color = border.border_color;
            fill.border_side_colors = border.border_side_colors;
            fill.use_border_side_colors = border.use_border_side_colors;
        }
        ElementInlineIfcDrawRectPassMetadata { fill, border }
    }

    /// The decorations of an inline span the root's formatting context owns:
    /// one rect per installed fragment. `None` when it has nothing to draw.
    pub(super) fn prepared_inline_ifc_decoration_payload(
        &self,
    ) -> Option<PreparedElementInlineIfcDecorationPayload> {
        if !self.inline_ifc_owned_by_root
            || self
                .inline_span
                .packages
                .as_ref()
                .is_some_and(|packages| packages.atomic_placement.is_some())
        {
            return None;
        }
        if !self.core.should_paint {
            return Some(PreparedElementInlineIfcDecorationPayload {
                bounds: Rect {
                    x: self.layout_state.layout_position.x,
                    y: self.layout_state.layout_position.y,
                    width: self.layout_state.layout_size.width.max(0.0),
                    height: self.layout_state.layout_size.height.max(0.0),
                },
                shadows: Vec::new(),
                ops: Vec::new(),
            });
        }
        let shadows = self.prepared_shadow_ops()?;
        let package = self
            .inline_span
            .packages
            .as_deref()?
            .decoration_draw_rect
            .as_ref()?;
        let mut ops = Vec::with_capacity(package.fragments.len());
        let mut left = f32::INFINITY;
        let mut top = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        for fragment in &package.fragments {
            let prepared =
                self.inline_ifc_fragment_draw_rect_pass_metadata(fragment, [0.0, 0.0]);
            let descriptor = crate::view::paint::PreparedInlineIfcDecorationDescriptor {
                source: fragment.source.0,
                line_index: fragment.line_index,
                range: fragment.range.clone(),
                style_key: fragment.style_key.brush,
                slice_insets: [
                    fragment.slice_insets.left,
                    fragment.slice_insets.right,
                    fragment.slice_insets.top,
                    fragment.slice_insets.bottom,
                ],
                is_first_for_source: fragment.is_first_for_source,
                is_last_for_source: fragment.is_last_for_source,
            };
            let Some(op) = crate::view::paint::PreparedInlineIfcDecorationOp::new(
                descriptor,
                prepared.fill,
                prepared.border,
            ) else {
                continue;
            };
            left = left.min(op.fill.position[0]);
            top = top.min(op.fill.position[1]);
            right = right.max(op.fill.position[0] + op.fill.size[0]);
            bottom = bottom.max(op.fill.position[1] + op.fill.size[1]);
            ops.push(op);
        }
        let width = right - left;
        let height = bottom - top;
        if !(width > 0.0 && height > 0.0) {
            return None;
        }
        Some(PreparedElementInlineIfcDecorationPayload {
            bounds: crate::view::paint::bounds_with_shadow_ink(
                Rect {
                    x: left,
                    y: top,
                    width,
                    height,
                },
                &shadows,
            ),
            shadows,
            ops,
        })
    }

    fn sync_props_from_computed_style(&mut self) {
        self.clear_drawn_overrides();
        set_rare!(
            self.features,
            box_shadows,
            self.computed_style.box_shadow.clone()
        );
        self.resolve_backdrop(self.features.backdrop_viewport);
        self.border_widths.left =
            resolve_box_length(self.box_lengths().border_widths.left, 0.0, 0.0);
        self.border_widths.right =
            resolve_box_length(self.box_lengths().border_widths.right, 0.0, 0.0);
        self.border_widths.top = resolve_box_length(self.box_lengths().border_widths.top, 0.0, 0.0);
        self.border_widths.bottom =
            resolve_box_length(self.box_lengths().border_widths.bottom, 0.0, 0.0);
        let radius_base = self.core.size.width.min(self.core.size.height).max(0.0);
        self.border_radii = CornerRadii {
            top_left: resolve_px(
                self.computed_style.border_radii.top_left,
                radius_base,
                0.0,
                0.0,
            ),
            top_right: resolve_px(
                self.computed_style.border_radii.top_right,
                radius_base,
                0.0,
                0.0,
            ),
            bottom_right: resolve_px(
                self.computed_style.border_radii.bottom_right,
                radius_base,
                0.0,
                0.0,
            ),
            bottom_left: resolve_px(
                self.computed_style.border_radii.bottom_left,
                radius_base,
                0.0,
                0.0,
            ),
        };
        self.border_radius = self.border_radii.max();
        self.opacity = self.computed_style.opacity.clamp(0.0, 1.0);
        self.update_resolved_transform();
        self.scroll_direction = self.computed_style.scroll_direction;
        self.padding.left = resolve_box_length(self.box_lengths().padding.left, 0.0, 0.0);
        self.padding.right = resolve_box_length(self.box_lengths().padding.right, 0.0, 0.0);
        self.padding.top = resolve_box_length(self.box_lengths().padding.top, 0.0, 0.0);
        self.padding.bottom = resolve_box_length(self.box_lengths().padding.bottom, 0.0, 0.0);
    }

    fn update_resolved_transform(&mut self) {
        let matrix = self.compute_transform_matrix();
        self.resolved_transform = matrix.map(Box::new);
        let culled = self.computed_style.backface_visibility == BackfaceVisibility::Hidden
            && matrix.is_some_and(is_back_facing);
        if culled != self.backface_culled {
            // An animated transform turning past edge-on changes what is
            // recorded, not just where it is composited.
            self.backface_culled = culled;
            self.mark_paint_dirty();
        }
    }


    fn compute_local_transform_payload(&self) -> Option<(Mat4, Vec3)> {
        let style = self.drawn_transform();
        if style.list.as_slice().is_empty() {
            return None;
        }
        let size = self.layout_state.layout_size;
        let origin = Vec3::new(
            resolve_signed_px_with_base(style.origin.x(), Some(size.width.max(0.0)), 0.0, 0.0)
                .unwrap_or(0.0),
            resolve_signed_px_with_base(style.origin.y(), Some(size.height.max(0.0)), 0.0, 0.0)
                .unwrap_or(0.0),
            style.origin.z(),
        );
        let mut transform = Mat4::IDENTITY;
        for entry in style.list.as_slice() {
            let next = match entry.kind() {
                TransformKind::Translate { x, y, z } => Mat4::from_translation(Vec3::new(
                    resolve_signed_px_with_base(x, Some(size.width.max(0.0)), 0.0, 0.0)
                        .unwrap_or(0.0),
                    resolve_signed_px_with_base(y, Some(size.height.max(0.0)), 0.0, 0.0)
                        .unwrap_or(0.0),
                    z,
                )),
                TransformKind::Scale { x, y, z } => Mat4::from_scale(Vec3::new(x, y, z)),
                TransformKind::Rotate { x, y, z } => {
                    Mat4::from_rotation_x(x.to_radians())
                        * Mat4::from_rotation_y(y.to_radians())
                        * Mat4::from_rotation_z(z.to_radians())
                }
                TransformKind::Perspective { depth } => css_perspective_matrix(depth.max(0.0001)),
                TransformKind::Matrix { matrix } => Mat4::from_cols_array(&matrix),
            };
            transform *= next;
        }
        Some((transform, origin))
    }

    fn compute_transform_matrix(&self) -> Option<Mat4> {
        let (transform, origin) = self.compute_local_transform_payload()?;
        let origin_world = Vec3::new(
            self.layout_state.layout_position.x + origin.x,
            self.layout_state.layout_position.y + origin.y,
            origin.z,
        );
        Some(compose_transform_about_origin(transform, origin_world))
    }
}

#[cfg(test)]
mod paint_snap_tests;
