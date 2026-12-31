use crate::view::node_arena::InvalidationContext;

/// Whether `new`, which is not equal to `old`, differs from it only in
/// colors, gradients and shadows that leave the box as visible as it was, or
/// in whether the pointer passes through.
/// Placement reads none of them beyond that visibility.
fn paints_differently_only(old: &ElementStyle, new: &ElementStyle) -> bool {
    let visibility = |style: &SharedStyle| {
        (
            style.background_color.to_rgba_f32()[3] > 0.0 || style.background_image.is_some(),
            style.box_shadow.is_empty(),
        )
    };
    if !old.placement_eq(new) || visibility(old) != visibility(new) {
        return false;
    }
    let mut old = SharedStyle::clone(old);
    old.background_color = new.background_color;
    old.background_image.clone_from(&new.background_image);
    old.border_image.clone_from(&new.border_image);
    old.border_color = new.border_color;
    old.border_colors = new.border_colors;
    old.box_shadow.clone_from(&new.box_shadow);
    // Placement resolves the lengths of a backdrop.
    if !new.backdrop.iter().any(|step| step.depends_on_viewport()) {
        old.backdrop.clone_from(&new.backdrop);
    }
    old.scrollbar_theme = new.scrollbar_theme;
    old.ignore_pointer = new.ignore_pointer;
    old == **new
}

impl Element {
    const SHOULD_RENDER_OVERSCAN_PX: f32 = 24.0;

    fn has_visible_background(&self) -> bool {
        self.computed_style.background_color.to_rgba_f32()[3] > 0.0
            // A gradient paints independently of background-color. Do not
            // cull its commands before the recorder can consume them.
            || self.computed_style.background_image.is_some()
    }

    fn has_visible_border(&self, viewport_width: f32, viewport_height: f32) -> bool {
        let widths = self.box_lengths().border_widths;
        [widths.left, widths.right, widths.top, widths.bottom]
            .into_iter()
            .any(|width| resolve_box_length(width, viewport_width, viewport_height) > 0.0)
    }

    fn has_visible_self_paint(&self, viewport_width: f32, viewport_height: f32) -> bool {
        self.has_visible_background()
            || self.has_visible_border(viewport_width, viewport_height)
            || !self.computed_style.box_shadow.is_empty()
    }

    fn inner_rect_for_frame_size(&self, frame_width: f32, frame_height: f32) -> Rect {
        let local = self.local_inner_rect_for_frame_size(frame_width, frame_height);
        Rect {
            x: self.layout_state.layout_position.x + local.x,
            y: self.layout_state.layout_position.y + local.y,
            ..local
        }
    }

    /// The left, right, top and bottom border of a box of `size`.
    fn border_widths_within(&self, size: [f32; 2]) -> [f32; 4] {
        let widths = &self.border_widths;
        fit_border_widths([widths.left, widths.right, widths.top, widths.bottom], size)
    }

    /// The inner (padding) box in this element's own layout frame.
    fn local_inner_rect_for_frame_size(&self, frame_width: f32, frame_height: f32) -> Rect {
        let [border_left, border_right, border_top, border_bottom] =
            self.border_widths_within([frame_width, frame_height]);
        let inset_left = border_left + self.padding.left.max(0.0);
        let inset_right = border_right + self.padding.right.max(0.0);
        let inset_top = border_top + self.padding.top.max(0.0);
        let inset_bottom = border_bottom + self.padding.bottom.max(0.0);
        Rect {
            x: inset_left,
            y: inset_top,
            width: (frame_width - inset_left - inset_right).max(0.0),
            height: (frame_height - inset_top - inset_bottom).max(0.0),
        }
    }

    fn transition_inner_rect(&self) -> Rect {
        let (frame_width, frame_height) = self.current_layout_frame_size();
        self.inner_rect_for_frame_size(frame_width, frame_height)
    }

    fn has_inner_render_area(&self) -> bool {
        let inner = self.transition_inner_rect();
        inner.width > 0.0 && inner.height > 0.0
    }

    pub(crate) fn absolute_clip_scissor_rect(&self) -> Option<[u32; 4]> {
        if self.computed_style.position.mode() != PositionMode::Absolute {
            return None;
        }
        match self.computed_style.position.clip_mode() {
            ClipMode::Parent => None,
            ClipMode::Viewport => {
                // The rect is the viewport in this element's layout space;
                // in the viewport it starts at the origin.
                if let Some(rect) = self.absolute_clip_rect {
                    rect_to_scissor_rect(Rect {
                        x: 0.0,
                        y: 0.0,
                        ..rect
                    })
                } else {
                    let (viewport_w, viewport_h) = self.viewport_size_from_runtime(
                        self.layout_state.layout_size.width,
                        self.layout_state.layout_size.height,
                    );
                    rect_to_scissor_rect(Rect {
                        x: 0.0,
                        y: 0.0,
                        width: viewport_w.max(0.0),
                        height: viewport_h.max(0.0),
                    })
                }
            }
            ClipMode::AnchorParent => self.absolute_clip_rect.and_then(rect_to_scissor_rect),
        }
    }

    /// Retained geometry of the clip `absolute_clip_scissor_rect` applies.
    /// A viewport clip is viewport-fixed. An `AnchorParent` clip moves with
    /// its owner, so it is kept in the owner's layout frame.
    pub(crate) fn self_clip_geometry(
        &self,
    ) -> Option<crate::view::compositor::property_tree::ClipGeometry> {
        use crate::view::compositor::property_tree::ClipGeometry;
        let scissor = self.absolute_clip_scissor_rect()?;
        match self.computed_style.position.clip_mode() {
            ClipMode::Parent => None,
            ClipMode::Viewport => Some(ClipGeometry::Viewport(scissor)),
            ClipMode::AnchorParent => {
                let rect = self.absolute_clip_rect?;
                let origin = self.layout_state.layout_position;
                Some(ClipGeometry::OwnerLocal(Rect {
                    x: rect.x - origin.x,
                    y: rect.y - origin.y,
                    ..rect
                }))
            }
        }
    }

    /// Exact resolved self-clip payload of an `AnchorParent` leaf. Keep this
    /// deliberately narrower than `self_clip_geometry`: viewport/deferred
    /// clips and non-leaf contents scopes are resolved elsewhere.
    pub(crate) fn anchor_parent_leaf_self_clip_geometry(
        &self,
    ) -> Option<crate::view::compositor::property_tree::ClipGeometry> {
        if !self.children.is_empty()
            || self.computed_style.position.mode() != PositionMode::Absolute
            || self.computed_style.position.clip_mode() != ClipMode::AnchorParent
        {
            return None;
        }
        self.self_clip_geometry()
    }

    /// Exact retained self-clip for a viewport-clipped absolute node.
    ///
    /// The authored-tree walk omits this complete subtree at its original
    /// position and the deferred late-phase DFS records it once. Descendants
    /// remain in that late subtree; nested viewport-deferred descendants are
    /// cut out again and emitted as their own later roots in document order.
    pub(crate) fn exact_deferred_viewport_root_self_clip_geometry(
        &self,
        _owner: crate::view::node_arena::NodeKey,
        _arena: &crate::view::node_arena::NodeArena,
        _is_frame_root: bool,
    ) -> Option<crate::view::compositor::property_tree::ClipGeometry> {
        if self.computed_style.position.mode() != PositionMode::Absolute
            || self.computed_style.position.clip_mode() != ClipMode::Viewport
            || !self.should_append_to_root_viewport_render()
        {
            return None;
        }
        self.self_clip_geometry()
    }

    /// Exact `AnchorParent` self clip that the artifact walk may own.
    ///
    /// Nested `AnchorParent` children paint in a second, overflow-only phase
    /// after their normal siblings. The coverage walk visits a phase-ordered
    /// parent's children in that order, so the clip is admissible whatever the
    /// arena order is.
    pub(crate) fn exact_anchor_parent_leaf_self_clip_geometry(
        &self,
        owner: crate::view::node_arena::NodeKey,
        arena: &crate::view::node_arena::NodeArena,
        is_frame_root: bool,
    ) -> Option<crate::view::compositor::property_tree::ClipGeometry> {
        let geometry = self.anchor_parent_leaf_self_clip_geometry()?;
        if !arena.children_of(owner).is_empty() {
            return None;
        }
        self.anchor_parent_self_clip_with_phase_ordered_parent(
            geometry,
            owner,
            arena,
            is_frame_root,
        )
    }

    /// The generic recorder can retain a nonempty scope when the child mirrors
    /// agree with the arena and the parent paints its children in phases.
    /// Descendants are still visited and validated individually by coverage;
    /// this proof does not authorize unsupported paint inside the subtree.
    pub(crate) fn exact_anchor_parent_subtree_self_clip_geometry(
        &self,
        owner: crate::view::node_arena::NodeKey,
        arena: &crate::view::node_arena::NodeArena,
        is_frame_root: bool,
    ) -> Option<crate::view::compositor::property_tree::ClipGeometry> {
        if self.children.is_empty()
            || self.computed_style.position.mode() != PositionMode::Absolute
            || self.computed_style.position.clip_mode() != ClipMode::AnchorParent
        {
            return None;
        }
        let node = arena.get(owner)?;
        if node.element.stable_id() != self.stable_id()
            || node.children() != self.children.as_slice()
        {
            return None;
        }
        let mut seen = rustc_hash::FxHashSet::default();
        for child in self.children.iter().copied() {
            if !seen.insert(child) || arena.get(child)?.parent() != Some(owner) {
                return None;
            }
        }
        self.anchor_parent_self_clip_with_phase_ordered_parent(
            self.self_clip_geometry()?,
            owner,
            arena,
            is_frame_root,
        )
    }

    fn anchor_parent_self_clip_with_phase_ordered_parent(
        &self,
        geometry: crate::view::compositor::property_tree::ClipGeometry,
        owner: crate::view::node_arena::NodeKey,
        arena: &crate::view::node_arena::NodeArena,
        is_frame_root: bool,
    ) -> Option<crate::view::compositor::property_tree::ClipGeometry> {
        if is_frame_root {
            return Some(geometry);
        }

        let parent_key = arena.parent_of(owner)?;
        let parent_node = arena.get(parent_key)?;
        if parent_node.children() != parent_node.element.children()
            || !parent_node.children().contains(&owner)
        {
            return None;
        }
        // Only a phase-ordered parent has its escaping children walked after
        // their normal siblings; any other host keeps arena order.
        parent_node
            .element
            .retains_absolute_clip_child_phase_order()
            .then_some(geometry)
    }

    pub(crate) fn inner_clip_rect(&self) -> Rect {
        let (frame_width, frame_height) = self.current_clip_layout_size();
        self.inner_rect_for_frame_size(frame_width, frame_height)
    }

    fn local_inner_clip_rect(&self) -> Rect {
        let (frame_width, frame_height) = self.current_clip_layout_size();
        self.local_inner_rect_for_frame_size(frame_width, frame_height)
    }

    fn inner_clip_radii(&self, outer_radii: CornerRadii) -> CornerRadii {
        let outer_x = self.layout_state.layout_position.x;
        let outer_y = self.layout_state.layout_position.y;
        let outer_w = self.layout_state.layout_size.width.max(0.0);
        let outer_h = self.layout_state.layout_size.height.max(0.0);
        let inner = self.inner_clip_rect();
        let inset_left = (inner.x - outer_x).max(0.0);
        let inset_top = (inner.y - outer_y).max(0.0);
        let inset_right = (outer_x + outer_w - (inner.x + inner.width)).max(0.0);
        let inset_bottom = (outer_y + outer_h - (inner.y + inner.height)).max(0.0);
        normalize_corner_radii(
            CornerRadii {
                top_left: (outer_radii.top_left - inset_left.max(inset_top)).max(0.0),
                top_right: (outer_radii.top_right - inset_right.max(inset_top)).max(0.0),
                bottom_right: (outer_radii.bottom_right - inset_right.max(inset_bottom)).max(0.0),
                bottom_left: (outer_radii.bottom_left - inset_left.max(inset_bottom)).max(0.0),
            },
            inner.width,
            inner.height,
        )
    }

    fn intersects_rect(a: Rect, b: Rect) -> bool {
        let a_right = a.x + a.width;
        let a_bottom = a.y + a.height;
        let b_right = b.x + b.width;
        let b_bottom = b.y + b.height;
        a.x < b_right && b.x < a_right && a.y < b_bottom && b.y < a_bottom
    }

    fn child_touches_inner_corner_clip(
        &self,
        child_rect: Rect,
        inner: Rect,
        inner_radii: CornerRadii,
    ) -> bool {
        let tl = inner_radii.top_left.max(0.0);
        if tl > 0.0
            && Self::intersects_rect(
                child_rect,
                Rect {
                    x: inner.x,
                    y: inner.y,
                    width: tl,
                    height: tl,
                },
            )
        {
            return true;
        }
        let tr = inner_radii.top_right.max(0.0);
        if tr > 0.0
            && Self::intersects_rect(
                child_rect,
                Rect {
                    x: inner.x + inner.width - tr,
                    y: inner.y,
                    width: tr,
                    height: tr,
                },
            )
        {
            return true;
        }
        let br = inner_radii.bottom_right.max(0.0);
        if br > 0.0
            && Self::intersects_rect(
                child_rect,
                Rect {
                    x: inner.x + inner.width - br,
                    y: inner.y + inner.height - br,
                    width: br,
                    height: br,
                },
            )
        {
            return true;
        }
        let bl = inner_radii.bottom_left.max(0.0);
        bl > 0.0
            && Self::intersects_rect(
                child_rect,
                Rect {
                    x: inner.x,
                    y: inner.y + inner.height - bl,
                    width: bl,
                    height: bl,
                },
            )
    }

    /// Whether the children overflow this element, if that does not depend on
    /// where they are.
    fn overflows_with_any_children(&self, inner_radii: CornerRadii) -> Option<bool> {
        if self.is_fragmentable_inline_element() && self.inline_span.paint_fragments.len() > 1 {
            return Some(false);
        }
        if self.children.is_empty() {
            return Some(false);
        }
        if !self.has_inner_render_area() {
            return Some(self.has_active_layout_transition());
        }
        // Covers glyph/AA bleed past rounded inner rrect.
        if inner_radii.has_any_rounding() {
            return Some(true);
        }
        let (max_scroll_x, max_scroll_y) = self.max_scroll();
        (max_scroll_x > 0.0 || max_scroll_y > 0.0).then_some(true)
    }

    fn should_clip_children(
        &self,
        overflow_child_indices: &[bool],
        inner_radii: CornerRadii,
        arena: &crate::view::node_arena::NodeArena,
    ) -> bool {
        !self.shows_overflow() && self.children_overflow(overflow_child_indices, inner_radii, arena)
    }

    /// Whether some of the children is outside of what clips them, unless
    /// [`Self::shows_overflow`].
    fn children_overflow(
        &self,
        overflow_child_indices: &[bool],
        inner_radii: CornerRadii,
        arena: &crate::view::node_arena::NodeArena,
    ) -> bool {
        if let Some(overflows) = self.overflows_with_any_children(inner_radii) {
            return overflows;
        }
        // Keeps moving children inside.
        if self.children.iter().any(|child_key| {
            arena
                .get(*child_key)
                .map(|n| n.element.has_active_animator())
                .unwrap_or(false)
        }) {
            return true;
        }
        let inner = self.inner_clip_rect();
        let overflows = |rect: Rect| {
            rect.width > 0.0
                && rect.height > 0.0
                && (rect.x < inner.x - LAYOUT_FIT_TOLERANCE
                    || rect.y < inner.y - LAYOUT_FIT_TOLERANCE
                    || rect.x + rect.width > inner.x + inner.width + LAYOUT_FIT_TOLERANCE
                    || rect.y + rect.height > inner.y + inner.height + LAYOUT_FIT_TOLERANCE
                    || (inner_radii.has_any_rounding()
                        && self.child_touches_inner_corner_clip(rect, inner, inner_radii)))
        };
        for (idx, child_key) in self.children.iter().enumerate() {
            if overflow_child_indices.get(idx).copied().unwrap_or(false) {
                continue;
            }
            let Some(child_node) = arena.get(*child_key) else {
                continue;
            };
            if child_node.element.is_deferred_to_root_viewport_render() {
                continue;
            }
            let snapshot = child_node.element.box_model_snapshot();
            // A culled child has nothing to clip, but one that a transform
            // moves out is clipped for the siblings that overflow.
            let is_seen = snapshot.should_render || self.shows_moved_descendant;
            if !is_seen {
                continue;
            }
            let child_rect = Rect {
                x: snapshot.x,
                y: snapshot.y,
                width: snapshot.width,
                height: snapshot.height,
            };
            // What a child does not clip itself is for this element to clip.
            if overflows(child_rect)
                || crate::view::base_component::host_element(child_node.element.as_ref())
                    .is_some_and(|child| {
                        child.any_overflowing_box(arena, &mut |rect| overflows(rect))
                    })
            {
                return true;
            }
        }
        false
    }

    fn current_layout_transition_size(&self) -> (f32, f32) {
        (
            self.layout_transition
                .override_width
                .unwrap_or(self.core.size.width)
                .max(0.0),
            self.layout_transition
                .override_height
                .unwrap_or(self.core.size.height)
                .max(0.0),
        )
    }

    fn has_active_layout_transition(&self) -> bool {
        self.layout_transition.override_width.is_some()
            || self.layout_transition.override_height.is_some()
    }

    fn current_layout_frame_size(&self) -> (f32, f32) {
        if self.has_active_layout_transition() {
            self.current_layout_transition_size()
        } else {
            (
                self.layout_state.layout_size.width.max(0.0),
                self.layout_state.layout_size.height.max(0.0),
            )
        }
    }

    fn current_clip_layout_size(&self) -> (f32, f32) {
        self.current_layout_frame_size()
    }

    fn current_layout_target_size(&self) -> (f32, f32) {
        (
            self.layout_assigned_width
                .unwrap_or(self.core.size.width)
                .max(0.0),
            self.layout_assigned_height
                .unwrap_or(self.core.size.height)
                .max(0.0),
        )
    }

    fn resolved_layout_target_size(&self) -> Size {
        let (width, height) = self.current_layout_target_size();
        Size { width, height }
    }

    fn has_width_layout_transition(&self) -> bool {
        self.computed_style.transition.as_slice().iter().any(|t| {
            matches!(
                t.property,
                TransitionProperty::All | TransitionProperty::Width
            )
        })
    }

    fn has_height_layout_transition(&self) -> bool {
        self.computed_style.transition.as_slice().iter().any(|t| {
            matches!(
                t.property,
                TransitionProperty::All | TransitionProperty::Height
            )
        })
    }

    fn resolve_layout_transition_state(&self, target: Size) -> LayoutTransitionState {
        let previous_width = self.layout_state.layout_size.width.max(0.0);
        let previous_height = self.layout_state.layout_size.height.max(0.0);
        let width_active = self.layout_transition.override_width.is_some();
        let height_active = self.layout_transition.override_height.is_some();
        let width_will_start = self.has_layout_snapshot && !approx_eq(previous_width, target.width);
        let height_will_start =
            self.has_layout_snapshot && !approx_eq(previous_height, target.height);
        let width_keeps_content_constraint = self.has_width_layout_transition()
            && (width_active || (width_will_start && previous_width > target.width));
        let height_keeps_content_constraint = self.has_height_layout_transition()
            && (height_active || (height_will_start && previous_height > target.height));

        LayoutTransitionState {
            frame: Size {
                width: self
                    .layout_transition
                    .override_width
                    .unwrap_or(target.width)
                    .max(0.0),
                height: self
                    .layout_transition
                    .override_height
                    .or_else(|| {
                        (self.has_height_layout_transition() && height_will_start)
                            .then_some(previous_height)
                    })
                    .unwrap_or(target.height)
                    .max(0.0),
            },
            width_keeps_content_constraint,
            height_keeps_content_constraint,
        }
    }

    fn resolve_layout_sizes(&self, proposal: LayoutProposal) -> ResolvedLayoutSizes {
        let target = self.resolved_layout_target_size();
        let transition = self.resolve_layout_transition_state(target);
        let axis_measure_constraint = Size {
            width: if self.layout_width(&proposal) == SizeValue::Auto
                || (approx_eq(target.width, 0.0) && transition.width_keeps_content_constraint)
            {
                proposal.width.max(0.0)
            } else {
                target.width
            },
            height: if self.layout_height(&proposal) == SizeValue::Auto
                || (approx_eq(target.height, 0.0) && transition.height_keeps_content_constraint)
            {
                proposal.height.max(0.0)
            } else {
                target.height
            },
        };
        let axis_place_constraint = Size {
            width: if approx_eq(target.width, 0.0) && transition.width_keeps_content_constraint {
                proposal.width.max(0.0)
            } else {
                target.width
            },
            height: if approx_eq(target.height, 0.0) && transition.height_keeps_content_constraint {
                proposal.height.max(0.0)
            } else {
                target.height
            },
        };

        ResolvedLayoutSizes {
            target,
            axis_measure_constraint,
            axis_place_constraint,
        }
    }

    fn current_parent_measure_size(&self) -> Size {
        let target = self.resolved_layout_target_size();
        let transition = self.resolve_layout_transition_state(target);
        Size {
            width: transition.frame.width,
            height: transition.frame.height,
        }
    }

    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self::new_with_id(0, x, y, width, height)
    }

    pub fn new_with_id(id: u64, x: f32, y: f32, width: f32, height: f32) -> Self {
        let mut style = Style::new();
        if width != 0.0 {
            style.insert(
                crate::style::PropertyId::Width,
                crate::style::ParsedValue::Length(Length::px(width)),
            );
        }
        if height != 0.0 {
            style.insert(
                crate::style::PropertyId::Height,
                crate::style::ParsedValue::Length(Length::px(height)),
            );
        }

        let authored = if style.declarations().is_empty() {
            Style::shared_empty()
        } else {
            Rc::new(style)
        };
        let mut el = Self::unstyled(id, x, y, width, height, authored);
        el.recompute_style();
        // Initial mount should not animate from constructor defaults to first user style.
        el.has_style_snapshot = false;
        el
    }

    /// A square element with `authored` as its first style, whose percentage
    /// children do not resolve against its intrinsic size.
    pub(crate) fn with_layered_style(
        id: u64,
        size: f32,
        inherited: InheritedElementStyle,
        authored: Rc<Style>,
    ) -> Box<Self> {
        let mut el = Box::new(Self::unstyled(id, 0.0, 0.0, size, size, authored));
        el.intrinsic_size_is_percent_base = false;
        el.inherited_style = inherited;
        el.recompute_style();
        el
    }

    /// An element whose style is yet to be computed.
    fn unstyled(
        id: u64,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        authored_style: Rc<Style>,
    ) -> Self {
        Element {
            core: if id == 0 {
                ElementCore::new(x, y, width, height)
            } else {
                ElementCore::new_with_id(id, x, y, width, height)
            },
            debug_type: DebugType::empty(),
            layout_state: crate::view::layout::LayoutState::new(x, y, width, height),
            intrinsic_size_is_percent_base: true,
            authored_style,
            inherited_style: InheritedElementStyle::default(),
            computed_style: ElementStyle::default(),
            drawn_overrides: DrawnOverrides::default(),
            padding: EdgeInsets {
                left: 0.0,
                right: 0.0,
                top: 0.0,
                bottom: 0.0,
            },
            paint_recording_inputs: RefCell::default(),
            child_mask_recording_inputs: RefCell::default(),
            child_clip_memo: RefCell::default(),
            border_widths: EdgeInsets {
                left: 0.0,
                right: 0.0,
                top: 0.0,
                bottom: 0.0,
            },
            border_radii: CornerRadii::zero(),
            border_radius: 0.0,
            resolved_transform: None,
            #[cfg(test)]
            resolved_local_transform_for_test: None,
            backface_culled: false,
            opacity: 1.0,
            opacity_is_animating: false,
            scroll_direction: ScrollDirection::None,
            scroll: Rare::default(),
            features: Rare::default(),
            device_scale: 1.0,
            inline_span: Rare::default(),
            inline_ifc_owned_by_root: false,
            inline_ifc_layout_call_site: None,
            transition_requests: None,
            last_started_animator: None,
            has_style_snapshot: false,
            has_layout_snapshot: false,
            layout_transition: Rare::default(),
            spatial_placement_snapshot: None,
            last_parent_layout_x: x,
            last_parent_layout_y: y,
            layout_assigned_width: None,
            layout_assigned_height: None,
            reusable_measure_assignment: None,
            place_change: Some(NodeChange::Mutation),
            is_hovered: false,
            event_handlers: None,
            layout_dirty: true,
            dirty_flags: DirtyFlags::ALL,
            last_layout_placement: None,
            last_scroll_chain: [0.0, 0.0],
            place_dirty_by_scroll_only: false,
            child_order: Default::default(),
            last_layout_proposal: None,
            measured: None,
            measured_before: None,
            measure_unsettled: false,
            flex_info: None,
            has_absolute_descendant_for_hit_test: false,
            lets_out_descendant: false,
            has_moved_descendant: false,
            shows_moved_descendant: false,
            moved_cull: None,
            absolute_clip_rect: None,
            anchor_parent_clip_rect: None,
            last_child_clip: None,
            inherited_paint_cull_rect: None,
            last_child_paint_cull_rect: None,
            children: Vec::new(),
        }
    }

    pub(crate) fn active_transition_channels(&self) -> Vec<ChannelId> {
        let mut channels = Vec::new();
        for transition in self.computed_style.transition.as_slice() {
            push_transition_channels(transition.property, &mut channels);
        }
        channels.sort_unstable_by_key(|channel| channel.0);
        channels.dedup();
        channels
    }

    /// Which of the visual x, visual y, width and height transition states
    /// remain set although their channel is no longer active.
    fn stale_transition_runtime_state(
        &self,
        active_channels: Option<&FxHashSet<ChannelId>>,
    ) -> [bool; 4] {
        let inactive =
            |channel| !active_channels.is_some_and(|channels| channels.contains(&channel));
        [
            inactive(CHANNEL_VISUAL_X)
                && (!approx_eq(self.layout_transition.visual_offset_x, 0.0)
                    || self.layout_transition.target_x.is_some()),
            inactive(CHANNEL_VISUAL_Y)
                && (!approx_eq(self.layout_transition.visual_offset_y, 0.0)
                    || self.layout_transition.target_y.is_some()),
            inactive(CHANNEL_LAYOUT_WIDTH)
                && (self.layout_transition.override_width.is_some()
                    || self.layout_transition.target_width.is_some()),
            inactive(CHANNEL_LAYOUT_HEIGHT)
                && (self.layout_transition.override_height.is_some()
                    || self.layout_transition.target_height.is_some()),
        ]
    }

    /// Whether [`Self::reconcile_transition_runtime_state`] would change
    /// anything.
    pub(crate) fn has_stale_transition_runtime_state(
        &self,
        active_channels: Option<&FxHashSet<ChannelId>>,
    ) -> bool {
        self.stale_transition_runtime_state(active_channels)
            .contains(&true)
    }

    pub(crate) fn reconcile_transition_runtime_state(
        &mut self,
        active_channels: Option<&FxHashSet<ChannelId>>,
    ) -> bool {
        let [stale_x, stale_y, stale_width, stale_height] =
            self.stale_transition_runtime_state(active_channels);
        if stale_x {
            set_rare!(self.layout_transition, visual_offset_x, 0.0);
            set_rare!(self.layout_transition, target_x, None);
        }
        if stale_y {
            set_rare!(self.layout_transition, visual_offset_y, 0.0);
            set_rare!(self.layout_transition, target_y, None);
        }
        if stale_width {
            set_rare!(self.layout_transition, override_width, None);
            set_rare!(self.layout_transition, target_width, None);
        }
        if stale_height {
            set_rare!(self.layout_transition, override_height, None);
            set_rare!(self.layout_transition, target_height, None);
        }
        let needs_layout = stale_width || stale_height;
        let needs_place = stale_x || stale_y;
        if needs_layout {
            self.mark_layout_dirty();
        } else if needs_place {
            self.mark_place_dirty();
        }

        needs_layout || needs_place
    }

    /// The element's own value for `field`, in the form a transition or
    /// animation sample writes it.
    pub(crate) fn computed_style_value(&self, field: StyleField) -> StyleValue {
        let computed = &self.computed_style;
        match field {
            StyleField::Opacity => StyleValue::Scalar(computed.opacity.clamp(0.0, 1.0)),
            StyleField::BorderRadius => {
                StyleValue::CornerRadii(self.computed_border_radii().to_array())
            }
            StyleField::BackgroundColor => StyleValue::Color(computed.background_color),
            StyleField::Color => StyleValue::Color(computed.color),
            StyleField::BorderTopColor => StyleValue::Color(computed.border_colors.top),
            StyleField::BorderRightColor => StyleValue::Color(computed.border_colors.right),
            StyleField::BorderBottomColor => StyleValue::Color(computed.border_colors.bottom),
            StyleField::BorderLeftColor => StyleValue::Color(computed.border_colors.left),
            StyleField::BoxShadow => StyleValue::BoxShadow(computed.box_shadow.clone()),
            StyleField::Backdrop => StyleValue::Backdrop(computed.backdrop.clone()),
            StyleField::Transform => StyleValue::Transform(computed.transform.list.clone()),
            StyleField::TransformOrigin => StyleValue::TransformOrigin(computed.transform.origin),
            StyleField::PaddingTop
            | StyleField::PaddingRight
            | StyleField::PaddingBottom
            | StyleField::PaddingLeft
            | StyleField::BorderTopWidth
            | StyleField::BorderRightWidth
            | StyleField::BorderBottomWidth
            | StyleField::BorderLeftWidth
            | StyleField::Gap => StyleValue::Length(
                BoxLengthsRef::of(computed)
                    .get(field)
                    .expect("a box length field"),
            ),
        }
    }

    #[cfg(test)]
    pub(crate) fn drawn_style_value(&self, field: StyleField) -> StyleValue {
        self.capture_style_snapshot().value_for(field)
    }

    /// Whether `value` is what the element draws `field` with now.
    pub(crate) fn draws_style_value(&self, field: StyleField, value: &StyleValue) -> bool {
        let is_color = |drawn: &dyn ColorLike, color: &Color| drawn.to_color() == *color;
        match (field, value) {
            (StyleField::Opacity, StyleValue::Scalar(value)) => self.opacity == *value,
            (StyleField::BorderRadius, StyleValue::CornerRadii(radii)) => {
                self.border_radii.to_array() == *radii
            }
            (StyleField::BackgroundColor, StyleValue::Color(color)) => {
                is_color(self.drawn_background_color(), color)
            }
            (StyleField::Color, StyleValue::Color(color)) => {
                self.drawn_foreground_color() == *color
            }
            (StyleField::BorderTopColor, StyleValue::Color(color)) => {
                self.drawn_border_colors().top == *color
            }
            (StyleField::BorderRightColor, StyleValue::Color(color)) => {
                self.drawn_border_colors().right == *color
            }
            (StyleField::BorderBottomColor, StyleValue::Color(color)) => {
                self.drawn_border_colors().bottom == *color
            }
            (StyleField::BorderLeftColor, StyleValue::Color(color)) => {
                self.drawn_border_colors().left == *color
            }
            (StyleField::BoxShadow, StyleValue::BoxShadow(shadows)) => {
                self.features.box_shadows == *shadows
            }
            (StyleField::Backdrop, StyleValue::Backdrop(steps)) => self.drawn_backdrop() == steps,
            (StyleField::Transform, StyleValue::Transform(transform)) => {
                self.drawn_transform().list == *transform
            }
            (StyleField::TransformOrigin, StyleValue::TransformOrigin(origin)) => {
                self.drawn_transform().origin == *origin
            }
            (field, StyleValue::Length(length)) => self.box_lengths().get(field) == Some(*length),
            _ => false,
        }
    }

    /// Writes one sampled padding, border width or gap. Layout resolves it,
    /// so the element lays out again.
    pub(crate) fn set_box_length_sample_with_invalidation(
        &mut self,
        field: StyleField,
        length: Length,
        cx: &mut crate::view::node_arena::InvalidationContext<'_>,
    ) -> bool {
        let Some(current) = self.box_lengths().get(field) else {
            return false;
        };
        if current != length {
            self.write_box_length(field, length);
            self.mark_layout_dirty_with(cx);
        }
        true
    }

    pub fn set_position(&mut self, x: f32, y: f32) {
        self.core.set_position(x, y);
        self.mark_place_dirty();
    }

    pub fn set_anchor_name(&mut self, name: Option<AnchorName>) {
        set_rare!(self.features, anchor_name, name);
        set_rare!(self.features, placed_anchor, None);
        self.mark_place_dirty();
    }

    pub fn debug_type(&self) -> DebugType {
        self.debug_type
    }

    pub fn set_debug_type(&mut self, debug_type: DebugType) {
        self.debug_type = debug_type;
    }

    pub fn set_x(&mut self, x: f32) {
        self.core.set_x(x);
        self.mark_place_dirty();
    }

    pub fn set_y(&mut self, y: f32) {
        self.core.set_y(y);
        self.mark_place_dirty();
    }

    pub fn set_size(&mut self, width: f32, height: f32) {
        self.core.set_size(width, height);
        self.mark_layout_dirty();
    }

    pub fn set_width(&mut self, width: f32) {
        self.core.set_width(width);
        self.mark_layout_dirty();
    }

    pub fn set_height(&mut self, height: f32) {
        self.core.set_height(height);
        self.mark_layout_dirty();
    }

    /// Lays out the in-flow children with `layout` instead of the `layout`
    /// style; `None` returns them to the style. An equal value keeps the
    /// current layout.
    pub fn set_custom_layout(&mut self, layout: Option<crate::view::layout::CustomLayout>) {
        if self.features.custom_layout == layout {
            return;
        }
        set_rare!(self.features, custom_layout, layout);
        if let Some(features) = self.features.get_mut() {
            features.custom_layout_cache = None;
        }
        self.mark_layout_dirty();
    }

    /// Data for the parent's custom layout policy. Changing it measures the
    /// parent again; an equal value does not.
    pub fn set_layout_data(&mut self, data: Option<crate::view::layout::LayoutData>) {
        if self.features.layout_data == data {
            return;
        }
        set_rare!(self.features, layout_data, data);
        self.mark_layout_dirty();
    }

    pub fn mark_layout_dirty(&mut self) {
        self.layout_dirty = true;
        self.mark_local_dirty(DirtyFlags::ALL);
    }

    pub fn mark_layout_dirty_with(&mut self, cx: &mut InvalidationContext<'_>) {
        self.mark_layout_dirty();
        cx.invalidate(DirtyFlags::ALL);
    }

    pub(crate) fn mark_place_dirty(&mut self) {
        // Placement does not by itself change resource identity or child order.
        self.mark_local_dirty(
            DirtyPassMask::PLACEMENT
                .union(DirtyFlags::PAINT)
                .union(DirtyFlags::COMPOSITE),
        );
    }

    #[allow(dead_code)]
    pub(crate) fn mark_place_dirty_with(&mut self, cx: &mut InvalidationContext<'_>) {
        self.mark_place_dirty();
        cx.invalidate(
            DirtyPassMask::PLACEMENT
                .union(DirtyFlags::PAINT)
                .union(DirtyFlags::COMPOSITE),
        );
    }

    pub(crate) fn mark_paint_dirty(&mut self) {
        self.mark_local_dirty(DirtyPassMask::PAINT);
    }

    pub(crate) fn mark_resource_dirty(&mut self) {
        // PAINT keeps redraw scheduling for consumers that watch paint dirt.
        self.mark_local_dirty(DirtyFlags::RESOURCE.union(DirtyFlags::PAINT));
    }

    pub(crate) fn mark_paint_dirty_with(&mut self, cx: &mut InvalidationContext<'_>) {
        self.mark_paint_dirty();
        cx.invalidate(DirtyPassMask::PAINT);
    }

    pub(crate) fn mark_local_dirty(&mut self, flags: DirtyFlags) {
        if flags.intersects(DirtyPassMask::PLACEMENT.union(DirtyPassMask::LAYOUT)) {
            self.place_dirty_by_scroll_only = false;
        }
        self.dirty_flags = self.dirty_flags.union(flags);
    }

    /// A new scroll offset of this element's own: it repaints and places
    /// again, but unless something else changed too, its children stay.
    pub(crate) fn mark_scroll_dirty(&mut self) {
        let scroll_only = self.place_dirty_by_scroll_only
            || !self
                .dirty_flags
                .intersects(DirtyPassMask::PLACEMENT.union(DirtyPassMask::LAYOUT));
        self.mark_place_dirty();
        self.place_dirty_by_scroll_only = scroll_only;
    }

    pub fn set_background_color<T: ColorLike + 'static>(&mut self, color: T) {
        self.write_background_color(StoredColor::new(color));
        self.mark_paint_dirty();
    }

    pub fn set_background_color_value(&mut self, color: Color) {
        self.write_background_color(StoredColor::Plain(color));
        self.mark_paint_dirty();
    }

    pub fn set_background_color_value_with_invalidation(
        &mut self,
        color: Color,
        cx: &mut InvalidationContext<'_>,
    ) {
        self.write_background_color(StoredColor::Plain(color));
        self.mark_paint_dirty_with(cx);
    }

    pub fn set_foreground_color(&mut self, color: Color) {
        self.write_foreground_color(color);
        self.mark_paint_dirty();
    }

    pub fn set_foreground_color_with_invalidation(
        &mut self,
        color: Color,
        cx: &mut InvalidationContext<'_>,
    ) {
        self.write_foreground_color(color);
        self.mark_paint_dirty_with(cx);
    }

    /// Writes one sampled `backdrop`.
    pub(crate) fn set_backdrop_sample_with_invalidation(
        &mut self,
        steps: &[Backdrop],
        cx: &mut InvalidationContext<'_>,
    ) {
        self.write_backdrop(steps);
        let viewport = self.features.backdrop_viewport;
        self.resolve_backdrop(viewport);
        self.mark_paint_dirty_with(cx);
        if viewport == [0.0; 2] && steps.iter().any(|step| step.depends_on_viewport()) {
            // Placement knows the size of the window.
            self.mark_place_dirty_with(cx);
        }
    }

    /// Brings `features.backdrop` up to date with what is drawn and the size
    /// of the window.
    fn resolve_backdrop(&mut self, viewport: [f32; 2]) {
        let steps = self.drawn_backdrop();
        let look = BackdropLook::of(steps, viewport).map(Arc::new);
        let viewport = if self.uses_backdrop() {
            viewport
        } else {
            [0.0; 2]
        };
        set_rare!(self.features, backdrop, look);
        set_rare!(self.features, backdrop_viewport, viewport);
    }

    pub fn set_box_shadows(&mut self, box_shadows: Vec<BoxShadow>) {
        set_rare!(self.features, box_shadows, box_shadows);
        self.mark_paint_dirty();
    }

    pub fn set_box_shadows_with_invalidation(
        &mut self,
        box_shadows: Vec<BoxShadow>,
        cx: &mut InvalidationContext<'_>,
    ) {
        set_rare!(self.features, box_shadows, box_shadows);
        self.mark_paint_dirty_with(cx);
    }

    pub fn set_transform_value(&mut self, transform: Transform) {
        self.write_transform(|style| style.list = transform);
        self.update_resolved_transform();
        self.mark_place_dirty();
    }

    pub fn set_transform_value_with_invalidation(
        &mut self,
        transform: Transform,
        cx: &mut InvalidationContext<'_>,
    ) {
        self.write_transform(|style| style.list = transform);
        self.update_resolved_transform();
        self.mark_place_dirty_with(cx);
    }

    pub fn set_transform_progress_value(&mut self, from: Transform, to: Transform, progress: f32) {
        let sample = interpolate_transform_with_reference_box(
            &from,
            &to,
            progress,
            glam::Vec2::new(
                self.layout_state.layout_size.width.max(0.0),
                self.layout_state.layout_size.height.max(0.0),
            ),
        );
        self.write_transform(|style| style.list = sample);
        self.update_resolved_transform();
        self.mark_place_dirty();
    }

    pub fn set_transform_progress_value_with_invalidation(
        &mut self,
        from: Transform,
        to: Transform,
        progress: f32,
        cx: &mut InvalidationContext<'_>,
    ) {
        let sample = interpolate_transform_with_reference_box(
            &from,
            &to,
            progress,
            glam::Vec2::new(
                self.layout_state.layout_size.width.max(0.0),
                self.layout_state.layout_size.height.max(0.0),
            ),
        );
        self.write_transform(|style| style.list = sample);
        self.update_resolved_transform();
        self.mark_place_dirty_with(cx);
    }

    pub fn set_transform_origin_value(&mut self, transform_origin: TransformOrigin) {
        self.write_transform(|style| style.origin = transform_origin);
        self.update_resolved_transform();
        self.mark_place_dirty();
    }

    pub fn set_transform_origin_value_with_invalidation(
        &mut self,
        transform_origin: TransformOrigin,
        cx: &mut InvalidationContext<'_>,
    ) {
        self.write_transform(|style| style.origin = transform_origin);
        self.update_resolved_transform();
        self.mark_place_dirty_with(cx);
    }

    pub fn set_transform_origin_progress_value(
        &mut self,
        from: TransformOrigin,
        to: TransformOrigin,
        progress: f32,
    ) {
        let sample = crate::style::interpolate_transform_origin_with_reference_box(
            from,
            to,
            progress,
            glam::Vec2::new(
                self.layout_state.layout_size.width.max(0.0),
                self.layout_state.layout_size.height.max(0.0),
            ),
        );
        self.write_transform(|style| style.origin = sample);
        self.update_resolved_transform();
        self.mark_place_dirty();
    }

    pub fn set_transform_origin_progress_value_with_invalidation(
        &mut self,
        from: TransformOrigin,
        to: TransformOrigin,
        progress: f32,
        cx: &mut InvalidationContext<'_>,
    ) {
        let sample = crate::style::interpolate_transform_origin_with_reference_box(
            from,
            to,
            progress,
            glam::Vec2::new(
                self.layout_state.layout_size.width.max(0.0),
                self.layout_state.layout_size.height.max(0.0),
            ),
        );
        self.write_transform(|style| style.origin = sample);
        self.update_resolved_transform();
        self.mark_place_dirty_with(cx);
    }

    pub fn set_layout_transition_x(&mut self, value: f32) {
        set_rare!(self.layout_transition, visual_offset_x, value);
        self.mark_place_dirty();
    }

    pub fn set_layout_transition_y(&mut self, value: f32) {
        set_rare!(self.layout_transition, visual_offset_y, value);
        self.mark_place_dirty();
    }

    pub fn set_layout_transition_width(&mut self, value: f32) {
        let value = round_layout_value(value.max(0.0));
        set_rare!(self.layout_transition, override_width, Some(value));
        self.layout_state.layout_size.width = value;
        self.mark_layout_dirty();
    }

    pub fn set_layout_transition_height(&mut self, value: f32) {
        let value = round_layout_value(value.max(0.0));
        set_rare!(self.layout_transition, override_height, Some(value));
        self.layout_state.layout_size.height = value;
        self.mark_layout_dirty();
    }

    /// Lets layout resolve the element's own width again. A layout
    /// transition still tracking its target re-applies its sample.
    pub(crate) fn clear_layout_transition_width(&mut self) {
        set_rare!(self.layout_transition, override_width, None);
        self.mark_layout_dirty();
    }

    /// Height counterpart of [`Self::clear_layout_transition_width`].
    pub(crate) fn clear_layout_transition_height(&mut self) {
        set_rare!(self.layout_transition, override_height, None);
        self.mark_layout_dirty();
    }

    pub fn seed_layout_transition_snapshot(
        &mut self,
        layout_x: f32,
        layout_y: f32,
        flow_x: f32,
        flow_y: f32,
        layout_width: f32,
        layout_height: f32,
        parent_layout_x: f32,
        parent_layout_y: f32,
    ) {
        self.layout_state.layout_position = round_layout_position(layout_x, layout_y);
        self.layout_state.layout_flow_position = round_layout_position(flow_x, flow_y);
        self.layout_state.layout_size = round_layout_size(layout_width, layout_height);
        self.update_resolved_transform();
        self.last_parent_layout_x = parent_layout_x;
        self.last_parent_layout_y = parent_layout_y;
        self.has_layout_snapshot = true;
    }

    pub(crate) fn can_seed_layout_transition_snapshot(&self) -> bool {
        self.has_layout_snapshot && self.last_layout_placement.is_some()
    }

    pub fn set_border_top_color(&mut self, color: Color) {
        self.write_border_color(|borders| borders.top = color);
        self.mark_paint_dirty();
    }

    pub fn set_border_top_color_with_invalidation(
        &mut self,
        color: Color,
        cx: &mut InvalidationContext<'_>,
    ) {
        self.write_border_color(|borders| borders.top = color);
        self.mark_paint_dirty_with(cx);
    }

    pub fn set_border_right_color(&mut self, color: Color) {
        self.write_border_color(|borders| borders.right = color);
        self.mark_paint_dirty();
    }

    pub fn set_border_right_color_with_invalidation(
        &mut self,
        color: Color,
        cx: &mut InvalidationContext<'_>,
    ) {
        self.write_border_color(|borders| borders.right = color);
        self.mark_paint_dirty_with(cx);
    }

    pub fn set_border_bottom_color(&mut self, color: Color) {
        self.write_border_color(|borders| borders.bottom = color);
        self.mark_paint_dirty();
    }

    pub fn set_border_bottom_color_with_invalidation(
        &mut self,
        color: Color,
        cx: &mut InvalidationContext<'_>,
    ) {
        self.write_border_color(|borders| borders.bottom = color);
        self.mark_paint_dirty_with(cx);
    }

    pub fn set_border_left_color(&mut self, color: Color) {
        self.write_border_color(|borders| borders.left = color);
        self.mark_paint_dirty();
    }

    pub fn set_border_left_color_with_invalidation(
        &mut self,
        color: Color,
        cx: &mut InvalidationContext<'_>,
    ) {
        self.write_border_color(|borders| borders.left = color);
        self.mark_paint_dirty_with(cx);
    }

    pub fn set_border_radius(&mut self, radius: f32) {
        let radius = radius.max(0.0);
        self.border_radii = CornerRadii::uniform(radius);
        self.border_radius = radius;
        self.mark_paint_dirty();
    }

    pub fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity;
        self.mark_local_dirty(DirtyPassMask::PAINT.union(DirtyPassMask::COMPOSITE));
    }

    pub(crate) fn set_opacity_is_animating(&mut self, is_animating: bool) {
        self.opacity_is_animating = is_animating;
    }

    pub fn set_opacity_with_invalidation(
        &mut self,
        opacity: f32,
        cx: &mut InvalidationContext<'_>,
    ) {
        self.opacity = opacity;
        let flags = DirtyPassMask::PAINT.union(DirtyPassMask::COMPOSITE);
        self.mark_local_dirty(flags);
        cx.invalidate(flags);
    }

    /// Crate-visible read for the incremental-commit tests (M4 #7).
    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn opacity(&self) -> f32 {
        self.opacity
    }

    pub fn set_padding(&mut self, value: f32) {
        let value = value.max(0.0);
        self.padding = EdgeInsets {
            left: value,
            right: value,
            top: value,
            bottom: value,
        };
        self.mark_layout_dirty();
    }

    pub fn set_padding_x(&mut self, value: f32) {
        let value = value.max(0.0);
        self.padding.left = value;
        self.padding.right = value;
        self.mark_layout_dirty();
    }

    pub fn set_padding_y(&mut self, value: f32) {
        let value = value.max(0.0);
        self.padding.top = value;
        self.padding.bottom = value;
        self.mark_layout_dirty();
    }

    pub fn set_padding_left(&mut self, value: f32) {
        self.padding.left = value.max(0.0);
        self.mark_layout_dirty();
    }

    pub fn set_padding_right(&mut self, value: f32) {
        self.padding.right = value.max(0.0);
        self.mark_layout_dirty();
    }

    pub fn set_padding_top(&mut self, value: f32) {
        self.padding.top = value.max(0.0);
        self.mark_layout_dirty();
    }

    pub fn set_padding_bottom(&mut self, value: f32) {
        self.padding.bottom = value.max(0.0);
        self.mark_layout_dirty();
    }

    pub(crate) fn width_is_auto(&self) -> bool {
        self.computed_style.width == SizeValue::Auto
    }

    pub(crate) fn height_is_auto(&self) -> bool {
        self.computed_style.height == SizeValue::Auto
    }

    pub(crate) fn inner_content_rect_for_render(&self) -> (f32, f32, f32, f32) {
        (
            self.layout_state.layout_inner_position.x,
            self.layout_state.layout_inner_position.y,
            self.layout_state.layout_inner_size.width.max(0.0),
            self.layout_state.layout_inner_size.height.max(0.0),
        )
    }

    pub fn apply_style(&mut self, style: Style) {
        let own = std::mem::replace(&mut self.authored_style, Style::shared_empty());
        self.authored_style = Rc::new(Rc::unwrap_or_clone(own) + style);
        self.recompute_style();
    }

    /// [`apply_style`](Self::apply_style) for the `transform`,
    /// `transform-origin`, `position` and `opacity` that `authored` declares,
    /// which otherwise is what the element was authored with before.
    /// No other computed value reads these four, so they are written
    /// through without recomputing the rest of the style.
    ///
    /// A hover style, a declared transition or animation, and requests still
    /// queued can each make the recompute do more than copy the values, so
    /// those take the full path.
    ///
    /// Returns [`NodeChange::Move`] when at most the insets of the position,
    /// the value of a transform that stays and an opacity that stays below 1
    /// changed, and that turned no back to or away from view: the next place
    /// decides what that moved.
    /// Anything else is a mutation.
    pub(crate) fn apply_placement_style(&mut self, authored: &Rc<Style>) -> NodeChange {
        use crate::style::{ParsedValue, PropertyId};

        let placement = [
            PropertyId::Transform,
            PropertyId::TransformOrigin,
            PropertyId::Position,
            PropertyId::Opacity,
        ]
        .into_iter()
        .filter_map(|property| authored.get(property));
        let direct = self.has_style_snapshot
            && !(self.is_hovered && self.authored_style.hover().is_some())
            && self.computed_style.transition.as_slice().is_empty()
            && self.computed_style.animator.is_none()
            && self.transition_requests.is_none();
        if !direct {
            self.set_layered_style(self.inherited_style, Rc::clone(authored));
            return NodeChange::Mutation;
        }

        let previous_mode = self.computed_style.position.mode();
        let previous_transform = self.resolved_transform.is_some();
        let previous_backface = self.backface_culled;
        let mut changed = false;
        // Whether every change so far only moved the node: new insets, a new
        // transform or transform origin, or another opacity below 1.
        let mut moves_only = true;
        for value in placement {
            match value {
                ParsedValue::Position(position) => {
                    if self.computed_style.position != *position {
                        moves_only &= self.computed_style.position.eq_ignoring_insets(position);
                        self.computed_style.position = Arc::clone(position);
                        changed = true;
                    }
                }
                ParsedValue::Transform(transform) => {
                    if self.computed_style.transform.list != *transform {
                        self.computed_style.transform.make_mut().list = transform.clone();
                        changed = true;
                    }
                }
                ParsedValue::TransformOrigin(origin) => {
                    if self.computed_style.transform.origin != *origin {
                        self.computed_style.transform.make_mut().origin = *origin;
                        changed = true;
                    }
                }
                ParsedValue::Opacity(opacity) => {
                    let opacity = opacity.value().clamp(0.0, 1.0);
                    if self.computed_style.opacity != opacity
                        || self.opacity.to_bits() != opacity.to_bits()
                    {
                        // Only drawing reads the value. Leaving or reaching
                        // 1 makes or drops the effect node.
                        moves_only &= self.opacity != 1.0 && opacity != 1.0;
                        self.computed_style.opacity = opacity;
                        self.opacity = opacity;
                        changed = true;
                    }
                }
                _ => {}
            }
        }

        self.authored_style = Rc::clone(authored);
        self.clear_drawn_transform();
        // The matrix also follows the layout size, as it does on a recompute.
        self.update_resolved_transform();
        if previous_mode != self.computed_style.position.mode() {
            self.mark_layout_dirty();
        } else if changed {
            self.mark_place_dirty();
        }
        // A transform that comes or goes makes or drops a property boundary,
        // and a turn that shows or hides the back changes what is recorded.
        // The next place's witness sees what else the matrix culls.
        if moves_only
            && previous_transform == self.resolved_transform.is_some()
            && previous_backface == self.backface_culled
        {
            NodeChange::Move
        } else {
            NodeChange::Mutation
        }
    }

    /// Swaps the authored style for `authored`, and what fills in where it
    /// sets nothing for `inherited`.
    pub(crate) fn set_layered_style(
        &mut self,
        inherited: InheritedElementStyle,
        authored: Rc<Style>,
    ) {
        self.inherited_style = inherited;
        self.authored_style = authored;
        self.recompute_style();
    }

    /// Non-additive counterpart of [`Self::apply_style`]: swaps the authored
    /// style outright with `style`. Declarations present before but absent
    /// in `style` are dropped (including `hover` / `selection` sub-styles
    /// if the incoming `style` does not set them).
    ///
    /// `recompute_style` snapshots the previous `computed_style` *before*
    /// rebuilding, so transition collection keeps the correct old→new
    /// diff. Layout-transition baselines and hover state flags live on
    /// `Element` (not its style) and are preserved.
    pub fn replace_style(&mut self, style: Style) {
        self.set_layered_style(InheritedElementStyle::default(), Rc::new(style));
    }

    #[cfg(test)]
    pub(crate) fn authored_style(&self) -> &Style {
        &self.authored_style
    }

    #[cfg(test)]
    pub(crate) fn computed_style(&self) -> &ElementStyle {
        &self.computed_style
    }

    /// Merges the text fields this element passes to its descendants onto
    /// `cascade`: those of its style, and of its hover style while hovered.
    pub(crate) fn merge_text_cascade_into(
        &self,
        cascade: &mut crate::view::renderer_adapter::StyleCascadeContext,
    ) {
        self.merge_text_cascade_with(&self.authored_style, cascade);
    }

    /// As [`merge_text_cascade_into`](Self::merge_text_cascade_into), once
    /// `style` is the style of this element.
    pub(crate) fn merge_text_cascade_with(
        &self,
        style: &Style,
        cascade: &mut crate::view::renderer_adapter::StyleCascadeContext,
    ) {
        cascade.merge_style(style, self.is_hovered);
    }

    pub(crate) fn font_size_follows_viewport(&self) -> bool {
        self.authored_style.font_size_follows_viewport()
    }

    /// Whether this element sets `property` for its descendants, in its
    /// style or, while hovered, in its hover style.
    pub(crate) fn sets_text_cascade_property(&self, property: crate::style::PropertyId) -> bool {
        let style = &self.authored_style;
        style.get(property).is_some()
            || (self.is_hovered
                && style
                    .hover()
                    .is_some_and(|hover| hover.get(property).is_some()))
    }

    /// Whether `next` in place of the authored style changes what this
    /// element sets of `properties` for its descendants.
    pub(crate) fn changes_text_cascade(
        &self,
        next: &Style,
        properties: &[crate::style::PropertyId],
    ) -> bool {
        let hover = |style: &Style, property| {
            self.is_hovered
                .then(|| style.hover()?.get(property).cloned())
                .flatten()
        };
        let current = &self.authored_style;
        properties.iter().any(|&property| {
            current.get(property) != next.get(property)
                || hover(current, property) != hover(next, property)
        })
    }

    /// Whether the hover style sets a field descendants inherit, so a hover
    /// change has to recascade them.
    pub(crate) fn hover_cascades_to_descendants(&self) -> bool {
        self.authored_style.hover().is_some_and(|hover| {
            hover.declarations().iter().any(|declaration| {
                crate::style::style_props::property_is_inherited(declaration.property)
            })
        })
    }

    pub fn set_intrinsic_size_as_percent_base(&mut self, enabled: bool) {
        self.intrinsic_size_is_percent_base = enabled;
    }

    fn recompute_style(&mut self) {
        let previous_snapshot = self
            .has_style_snapshot
            .then(|| self.capture_style_snapshot());
        let old_computed = self.computed_style.clone();
        let next_computed =
            compute_element_style(&self.inherited_style, &self.authored_style, self.is_hovered);
        ComputedStyleConsumer::apply_computed_style(
            self,
            next_computed,
            previous_snapshot.as_ref(),
        );
        self.has_style_snapshot = true;
        if !old_computed.layout_eq(&self.computed_style) {
            self.mark_layout_dirty();
        } else if old_computed == self.computed_style {
            // Nothing to redo.
        } else if paints_differently_only(&old_computed, &self.computed_style) {
            self.mark_paint_dirty();
        } else {
            self.mark_place_dirty();
        }
    }

    fn sync_animator_requests(&mut self) {
        let next_animator = self.computed_style.animator.clone();
        if self.last_started_animator.as_deref() == next_animator.as_ref() {
            return;
        }
        let animator = next_animator
            .clone()
            .unwrap_or_else(|| crate::style::Animator::from_vec(Vec::new()));
        queue_transition_requests(&mut self.transition_requests)
            .animation
            .push(crate::transition::AnimationRequest {
                target: self.core.id,
                animator,
            });
        self.last_started_animator = next_animator.map(Box::new);
    }

    /// Keeps the drawn values a queued transition starts from until its
    /// first sample: the transform, and the lengths layout resolves before
    /// this frame's transitions run.
    fn preserve_transition_baselines(&mut self, previous: &ElementStyleSnapshot) {
        let queued = |field| {
            self.transition_requests
                .as_ref()
                .is_some_and(|requests| requests.style.iter().any(|req| req.field == field))
        };
        let preserve_transform = queued(StyleField::Transform);
        let preserve_transform_origin = queued(StyleField::TransformOrigin);
        let box_fields = StyleField::ALL
            .into_iter()
            .filter(|field| field.is_box_length() && queued(*field))
            .collect::<Vec<_>>();

        if preserve_transform {
            self.write_transform(|style| style.list = previous.transform.clone());
        }
        if preserve_transform_origin {
            self.write_transform(|style| style.origin = previous.transform_origin);
        }
        if preserve_transform || preserve_transform_origin {
            self.update_resolved_transform();
        }
        for field in box_fields {
            if let Some(length) = previous.box_lengths.view().get(field) {
                self.write_box_length(field, length);
            }
        }
    }

    /// Asks for a transition of each field that is not drawn as the style now
    /// has it. A field the style moves back to what is drawn asks too, so that
    /// a transition to where it was going ends.
    fn collect_style_transition_requests(
        &mut self,
        previous: &ElementStyleSnapshot,
        previous_style: &ElementStyle,
    ) {
        if self.computed_style.transition.as_slice().is_empty() {
            return;
        }
        let changed_fields = previous.diff(previous_style, &self.computed_style);
        if changed_fields.is_empty() {
            return;
        }
        for transition in self.computed_style.transition.as_slice() {
            let mut channels = Vec::new();
            push_transition_channels(transition.property, &mut channels);
            let runtime = RuntimeStyleTransition {
                duration_ms: transition.duration_ms,
                delay_ms: transition.delay_ms,
                timing: map_transition_timing(transition.timing),
            };
            for &field in &changed_fields {
                if !channels.contains(&field.channel_id()) {
                    continue;
                }
                let to = previous.current_value_for(&self.computed_style, field);
                let mut from = previous.value_for(field);
                if !from.blends_with(&to) {
                    // There at once, and what still runs ends.
                    from = to.clone();
                }
                queue_transition_requests(&mut self.transition_requests)
                    .style
                    .push(StyleTrackRequest {
                        target: self.core.id,
                        field,
                        from,
                        to,
                        transition: runtime.clone(),
                    });
            }
        }
    }
}

impl ComputedStyleConsumer for Element {
    type Snapshot = ElementStyleSnapshot;

    fn apply_computed_style(
        &mut self,
        computed: ComputedStyle,
        previous_snapshot: Option<&ElementStyleSnapshot>,
    ) {
        let previous_opacity = self.opacity;
        let next_style = ElementStyle::new(computed, &self.computed_style);
        let previous_style = std::mem::replace(&mut self.computed_style, next_style);
        if let Some(previous_snapshot) = previous_snapshot {
            self.collect_style_transition_requests(previous_snapshot, &previous_style);
        }
        self.sync_props_from_computed_style();
        if previous_opacity.to_bits() != self.opacity.to_bits() {
            self.mark_local_dirty(DirtyPassMask::PAINT.union(DirtyPassMask::COMPOSITE));
        }
        if let Some(previous_snapshot) = previous_snapshot {
            self.preserve_transition_baselines(previous_snapshot);
        }
        self.sync_animator_requests();
    }
}
