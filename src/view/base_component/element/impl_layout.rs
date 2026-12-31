impl Element {
    const LAYOUT_TRANSITION_FINISH_EPSILON: f32 = 0.05;

    fn measure_self(&mut self, proposal: LayoutProposal) {
        if let SizeValue::Length(width) = self.layout_width(&proposal) {
            if let Some(resolved) = resolve_px_with_base(
                width,
                proposal.percent_base_width,
                proposal.viewport_width,
                proposal.viewport_height,
            ) {
                self.core.set_width(resolved);
            }
        }
        if let SizeValue::Length(height) = self.layout_height(&proposal) {
            if let Some(resolved) = resolve_px_with_base(
                height,
                proposal.percent_base_height,
                proposal.viewport_width,
                proposal.viewport_height,
            ) {
                self.core.set_height(resolved);
            }
        }
    }

    fn resolve_size_constraint(
        value: SizeValue,
        percent_base: Option<f32>,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Option<f32> {
        let SizeValue::Length(length) = value else {
            return None;
        };
        resolve_px_with_base(length, percent_base, viewport_width, viewport_height)
            .map(|v| v.max(0.0))
    }

    /// What `insets` leave of a measured outer size on one axis.
    fn inner_extent(
        &self,
        proposal: &LayoutProposal,
        outer: f32,
        insets: f32,
        is_width: bool,
    ) -> f32 {
        let size = if is_width {
            self.layout_width(proposal)
        } else {
            self.layout_height(proposal)
        };
        if size == SizeValue::Auto {
            crate::view::layout::content_extent(outer, insets)
        } else {
            (outer - insets).max(0.0)
        }
    }

    /// The least width or height the style leaves for the content.
    fn min_content_extent(
        &self,
        proposal: LayoutProposal,
        insets: &ResolvedLayoutInsets,
        is_width: bool,
    ) -> f32 {
        let (min, base, insets) = if is_width {
            (
                self.computed_style.min_width,
                proposal.percent_base_width,
                insets.horizontal(),
            )
        } else {
            (
                self.computed_style.min_height,
                proposal.percent_base_height,
                insets.vertical(),
            )
        };
        Self::resolve_size_constraint(min, base, proposal.viewport_width, proposal.viewport_height)
            .map_or(0.0, |min| (min - insets).max(0.0))
    }

    fn apply_size_constraints(&mut self, proposal: LayoutProposal, include_auto: bool) {
        let min_width = Self::resolve_size_constraint(
            self.computed_style.min_width,
            proposal.percent_base_width,
            proposal.viewport_width,
            proposal.viewport_height,
        )
        .unwrap_or(0.0);
        let min_height = Self::resolve_size_constraint(
            self.computed_style.min_height,
            proposal.percent_base_height,
            proposal.viewport_width,
            proposal.viewport_height,
        )
        .unwrap_or(0.0);

        let mut max_width = Self::resolve_size_constraint(
            self.computed_style.max_width,
            proposal.percent_base_width,
            proposal.viewport_width,
            proposal.viewport_height,
        );
        let mut max_height = Self::resolve_size_constraint(
            self.computed_style.max_height,
            proposal.percent_base_height,
            proposal.viewport_width,
            proposal.viewport_height,
        );

        if let Some(value) = max_width {
            max_width = Some(value.max(min_width));
        }
        if let Some(value) = max_height {
            max_height = Some(value.max(min_height));
        }

        // The parent and insets on opposite sides decide the size alone.
        let [inset_width, inset_height] = self.features.inset_size;
        let is_width_decided = proposal.given.width || inset_width.is_some();
        let is_height_decided = proposal.given.height || inset_height.is_some();
        if !is_width_decided && (include_auto || self.layout_width(&proposal) != SizeValue::Auto) {
            let mut width = self.core.size.width.max(0.0).max(min_width);
            if let Some(max_width) = max_width {
                width = width.min(max_width);
            }
            self.core.set_width(width);
        }

        if !is_height_decided && (include_auto || self.layout_height(&proposal) != SizeValue::Auto)
        {
            let mut height = self.core.size.height.max(0.0).max(min_height);
            if let Some(max_height) = max_height {
                height = height.min(max_height);
            }
            self.core.set_height(height);
        }
    }

    /// The most `max_width` allows, which is never less than `min_width`.
    fn max_width_limit(&self, proposal: &LayoutProposal) -> Option<f32> {
        let resolve = |size| {
            Self::resolve_size_constraint(
                size,
                proposal.percent_base_width,
                proposal.viewport_width,
                proposal.viewport_height,
            )
        };
        let min_width = resolve(self.computed_style.min_width).unwrap_or(0.0);
        resolve(self.computed_style.max_width).map(|max_width| max_width.max(min_width))
    }

    fn width_is_known(&self, proposal: LayoutProposal) -> bool {
        self.layout_width(&proposal) != SizeValue::Auto
            || (proposal.percent_base_width.is_some()
                && (self.computed_style.position.mode() != PositionMode::Absolute
                    || self.max_width_limit(&proposal).is_some()))
    }

    fn height_is_known(&self, proposal: LayoutProposal) -> bool {
        self.layout_height(&proposal) != SizeValue::Auto
            || self.layout_assigned_height.is_some()
            || (self.intrinsic_size_is_percent_base
                && proposal.percent_base_height.is_some()
                && self.core.size.height > 0.0)
    }

    fn resolve_lengths_from_parent_inner(&mut self, proposal: LayoutProposal) {
        let lengths = self.box_lengths();
        let resolve =
            |length| resolve_box_length(length, proposal.viewport_width, proposal.viewport_height);
        let border_widths = EdgeInsets {
            left: resolve(lengths.border_widths.left),
            right: resolve(lengths.border_widths.right),
            top: resolve(lengths.border_widths.top),
            bottom: resolve(lengths.border_widths.bottom),
        };

        use crate::style::PropertyId;
        let mut padding = self.padding;
        // Only a side that would change asks whether the style may set it.
        let resolve_side = |side: &mut f32, length, property| {
            let resolved = resolve(length);
            if resolved.to_bits() != side.to_bits() && self.style_sets_padding(property) {
                *side = resolved;
            }
        };
        let of_style = &lengths.padding;
        resolve_side(&mut padding.left, of_style.left, PropertyId::PaddingLeft);
        resolve_side(&mut padding.right, of_style.right, PropertyId::PaddingRight);
        resolve_side(&mut padding.top, of_style.top, PropertyId::PaddingTop);
        resolve_side(
            &mut padding.bottom,
            of_style.bottom,
            PropertyId::PaddingBottom,
        );
        self.border_widths = border_widths;
        self.padding = padding;
    }

    /// Whether the style sets this padding side, rather than the `padding`
    /// prop: its base or hover style declares it, or a transition can move
    /// it.
    fn style_sets_padding(&self, property: crate::style::PropertyId) -> bool {
        let declares = |style: &Style| style.get(property).is_some();
        declares(&self.authored_style)
            || self.authored_style.hover().is_some_and(declares)
            || self
                .computed_style
                .transition
                .as_slice()
                .iter()
                .any(|transition| {
                    matches!(
                        transition.property,
                        TransitionProperty::All | TransitionProperty::Padding
                    )
                })
    }

    fn resolve_corner_radii_from_self_box(&mut self, proposal: LayoutProposal) {
        let radius_base = self
            .layout_state
            .layout_size
            .width
            .min(self.layout_state.layout_size.height)
            .max(0.0);
        self.border_radii = CornerRadii {
            top_left: resolve_px(
                self.computed_style.border_radii.top_left,
                radius_base,
                proposal.viewport_width,
                proposal.viewport_height,
            ),
            top_right: resolve_px(
                self.computed_style.border_radii.top_right,
                radius_base,
                proposal.viewport_width,
                proposal.viewport_height,
            ),
            bottom_right: resolve_px(
                self.computed_style.border_radii.bottom_right,
                radius_base,
                proposal.viewport_width,
                proposal.viewport_height,
            ),
            bottom_left: resolve_px(
                self.computed_style.border_radii.bottom_left,
                radius_base,
                proposal.viewport_width,
                proposal.viewport_height,
            ),
        };
        self.border_radius = self.border_radii.max();
    }

    /// The corners the computed style resolves to.
    fn computed_border_radii(&self) -> CornerRadii {
        let proposal = self.last_layout_proposal.unwrap_or(LayoutProposal {
            width: self.layout_state.layout_size.width.max(0.0),
            height: self.layout_state.layout_size.height.max(0.0),
            viewport_width: 0.0,
            viewport_height: 0.0,
            percent_base_width: None,
            percent_base_height: None,
            given: GivenAxes::default(),
        });
        let radius_base = self
            .layout_state
            .layout_size
            .width
            .min(self.layout_state.layout_size.height)
            .max(0.0);
        CornerRadii {
            top_left: resolve_px(
                self.computed_style.border_radii.top_left,
                radius_base,
                proposal.viewport_width,
                proposal.viewport_height,
            ),
            top_right: resolve_px(
                self.computed_style.border_radii.top_right,
                radius_base,
                proposal.viewport_width,
                proposal.viewport_height,
            ),
            bottom_right: resolve_px(
                self.computed_style.border_radii.bottom_right,
                radius_base,
                proposal.viewport_width,
                proposal.viewport_height,
            ),
            bottom_left: resolve_px(
                self.computed_style.border_radii.bottom_left,
                radius_base,
                proposal.viewport_width,
                proposal.viewport_height,
            ),
        }
    }

    /// Draws sampled corners, clockwise from the top left one.
    pub(crate) fn set_border_radii_sample_with_invalidation(
        &mut self,
        radii: [f32; 4],
        cx: &mut crate::view::node_arena::InvalidationContext<'_>,
    ) {
        self.border_radii = CornerRadii::from_array(radii.map(|radius| radius.max(0.0)));
        self.border_radius = self.border_radii.max();
        self.mark_paint_dirty_with(cx);
    }

    fn update_content_size_from_children(
        &mut self,
        arena: &crate::view::node_arena::NodeArena,
        absolute_mask: &[bool],
    ) {
        if self.children.is_empty() {
            self.layout_state.content_size = Size {
                width: 0.0,
                height: 0.0,
            };
            return;
        }
        let mut max_x = 0.0_f32;
        let mut max_y = 0.0_f32;
        for (idx, child_key) in self.children.iter().copied().enumerate() {
            if absolute_mask.get(idx).copied().unwrap_or(false) {
                continue;
            }
            let Some(child_node) = arena.get(child_key) else {
                continue;
            };
            let snapshot = child_node.element.box_model_snapshot();
            let (child_flow_x, child_flow_y) = child_node
                .element
                .as_any()
                .downcast_ref::<Element>()
                .map(|el| {
                    (
                        el.layout_state.layout_flow_position.x,
                        el.layout_state.layout_flow_position.y,
                    )
                })
                .unwrap_or((snapshot.x, snapshot.y));
            let rel_x = child_flow_x - self.layout_state.layout_flow_inner_position.x;
            let rel_y = child_flow_y - self.layout_state.layout_flow_inner_position.y;
            max_x = max_x.max(rel_x + snapshot.width.max(0.0));
            max_y = max_y.max(rel_y + snapshot.height.max(0.0));
        }
        self.layout_state.content_size = Size {
            width: max_x.max(0.0),
            height: max_y.max(0.0),
        };
    }

    /// Keeps the scroll offset inside the content, on the pixel grid of
    /// `device_scale`. An element that does not scroll goes back to its start.
    fn clamp_scroll_offset(&mut self, device_scale: f32) {
        self.device_scale = device_scale;
        let (max_x, max_y) = match self.scroll_direction {
            ScrollDirection::None => (0.0, 0.0),
            _ => self.scroll_limits(),
        };
        let _ = self.scroll_to(Position {
            x: self.scroll.requested_offset.x.clamp(0.0, max_x),
            y: self.scroll.requested_offset.y.clamp(0.0, max_y),
        });
    }

    fn update_size_from_measured_children(
        &mut self,
        arena: &crate::view::node_arena::NodeArena,
        absolute_mask: &[bool],
        proposal: LayoutProposal,
    ) {
        let has_in_flow_children = absolute_mask.iter().any(|is_abs| !*is_abs)
            && absolute_mask.len() == self.children.len();

        let mut max_w = 0.0_f32;
        let mut max_h = 0.0_f32;
        if has_in_flow_children {
            for (idx, child_key) in self.children.iter().copied().enumerate() {
                if absolute_mask.get(idx).copied().unwrap_or(false) {
                    continue;
                }
                let Some(child_node) = arena.get(child_key) else {
                    continue;
                };
                let (w, h) = child_node.element.measured_size();
                max_w = max_w.max(w);
                max_h = max_h.max(h);
            }
        }

        let insets = resolve_layout_insets(
            self.box_lengths().border_widths,
            self.box_lengths().padding,
            proposal.viewport_width,
            proposal.viewport_height,
        );

        if self.layout_width(&proposal) == SizeValue::Auto {
            self.core.set_width(max_w + insets.horizontal());
        }
        if self.layout_height(&proposal) == SizeValue::Auto {
            self.core.set_height(max_h + insets.vertical());
        }
    }

    /// The width layout goes by: the one the parent gives, or the one between
    /// insets on both sides, or else that of the style. A percentage of
    /// nothing known is none at all.
    fn layout_width(&self, proposal: &LayoutProposal) -> SizeValue {
        let given = proposal.given.width.then_some(proposal.width);
        match given.or(self.features.inset_size[0]) {
            Some(width) => SizeValue::Length(Length::px(width)),
            None => size_or_auto(self.computed_style.width, proposal.percent_base_width),
        }
    }

    /// Like [`Self::layout_width`].
    fn layout_height(&self, proposal: &LayoutProposal) -> SizeValue {
        let given = proposal.given.height.then_some(proposal.height);
        match given.or(self.features.inset_size[1]) {
            Some(height) => SizeValue::Length(Length::px(height)),
            None => size_or_auto(self.computed_style.height, proposal.percent_base_height),
        }
    }

    /// Whether insets on opposite sides decide the width or the height.
    fn has_inset_size(&self) -> bool {
        let position = &self.computed_style.position;
        position.mode() == PositionMode::Absolute
            && (position.left_inset().is_some() && position.right_inset().is_some()
                || position.top_inset().is_some() && position.bottom_inset().is_some())
    }

    /// The width and height that insets on opposite sides leave of an anchor
    /// of the size `anchor`. An axis `None` there keeps the last answer.
    fn inset_size(&self, anchor: [Option<f32>; 2], proposal: LayoutProposal) -> [Option<f32>; 2] {
        if !self.has_inset_size() {
            return [None; 2];
        }
        let position = &self.computed_style.position;
        let [kept_width, kept_height] = self.features.inset_size;
        let between = |start: Option<Length>, end: Option<Length>, whole, kept| {
            let (start, end) = start.zip(end)?;
            let Some(whole) = whole else { return kept };
            let resolve = |inset| {
                resolve_signed_px_with_base(
                    inset,
                    Some(whole),
                    proposal.viewport_width,
                    proposal.viewport_height,
                )
            };
            Some((whole - resolve(start)? - resolve(end)?).max(0.0))
        };
        [
            between(
                position.left_inset(),
                position.right_inset(),
                anchor[0],
                kept_width,
            ),
            between(
                position.top_inset(),
                position.bottom_inset(),
                anchor[1],
                kept_height,
            ),
        ]
    }

    /// What this absolutely positioned element is placed against: its anchor,
    /// or else the content box of its parent. Of a parent that scrolls that is
    /// what shows at a time, not the room its content may take.
    fn positioning_anchor(
        &self,
        proposal: LayoutProposal,
        [x, y]: [f32; 2],
        parent_clip_rect: Rect,
    ) -> AnchorSnapshot {
        self.resolve_anchor_snapshot(AnchorSnapshot {
            stable_id: self.core.parent_id,
            x,
            y,
            width: proposal
                .percent_base_width
                .unwrap_or(proposal.width)
                .max(0.0),
            height: proposal
                .percent_base_height
                .unwrap_or(proposal.height)
                .max(0.0),
            parent_clip_rect,
        })
    }

    fn place_self(
        &mut self,
        proposal: LayoutProposal,
        parent_x: f32,
        parent_y: f32,
        parent_visual_offset_x: f32,
        parent_visual_offset_y: f32,
    ) {
        let fallback_parent_rect = Rect {
            x: parent_x + parent_visual_offset_x,
            y: parent_y + parent_visual_offset_y,
            width: proposal.width.max(0.0),
            height: proposal.height.max(0.0),
        };
        let parent_clip = self.current_parent_child_clip().unwrap_or(ChildClip {
            rect: fallback_parent_rect,
            in_transform: fallback_parent_rect,
        });
        let parent_clip_rect = parent_clip.rect;
        self.anchor_parent_clip_rect = Some(parent_clip_rect);
        // The current layout pass must always start from the latest assigned size.
        // Active transition targets are historical state used only for retarget detection.
        let mut target_width = self
            .layout_assigned_width
            .unwrap_or(self.core.size.width)
            .max(0.0);
        let mut target_height = self
            .layout_assigned_height
            .unwrap_or(self.core.size.height)
            .max(0.0);
        let mut target_rel_x = self.core.position.x;
        let mut target_rel_y = self.core.position.y;
        let is_absolute = self.computed_style.position.mode() == PositionMode::Absolute;
        let mut spatial_reference =
            SpatialPositionReferenceSnapshot::LayoutParent(self.core.parent_id);
        let mut spatial_reference_origin = Position {
            x: parent_x,
            y: parent_y,
        };
        let mut absolute_clip_rect: Option<Rect> = None;
        if is_absolute {
            // The viewport, in this element's layout space.
            let scroll_chain = self.current_scroll_chain();
            let anchor = self.positioning_anchor(proposal, [parent_x, parent_y], parent_clip_rect);
            if let Some(anchor_ref) = self.computed_style.position.anchor_ref() {
                match anchor_ref {
                    crate::style::Anchor::Viewport => {
                        spatial_reference = SpatialPositionReferenceSnapshot::Viewport;
                        spatial_reference_origin = Position {
                            x: scroll_chain[0],
                            y: scroll_chain[1],
                        };
                    }
                    crate::style::Anchor::Name(_)
                    | crate::style::Anchor::Parent
                    | crate::style::Anchor::Ancestor(_) => {
                        if let Some(stable_id) = anchor.stable_id {
                            spatial_reference = SpatialPositionReferenceSnapshot::Anchor(stable_id);
                            spatial_reference_origin = Position {
                                x: anchor.x,
                                y: anchor.y,
                            };
                        }
                    }
                }
            }
            let left = self.computed_style.position.left_inset().and_then(|v| {
                resolve_signed_px_with_base(
                    v,
                    Some(anchor.width),
                    proposal.viewport_width,
                    proposal.viewport_height,
                )
            });
            let right = self.computed_style.position.right_inset().and_then(|v| {
                resolve_signed_px_with_base(
                    v,
                    Some(anchor.width),
                    proposal.viewport_width,
                    proposal.viewport_height,
                )
            });
            let top = self.computed_style.position.top_inset().and_then(|v| {
                resolve_signed_px_with_base(
                    v,
                    Some(anchor.height),
                    proposal.viewport_width,
                    proposal.viewport_height,
                )
            });
            let bottom = self.computed_style.position.bottom_inset().and_then(|v| {
                resolve_signed_px_with_base(
                    v,
                    Some(anchor.height),
                    proposal.viewport_width,
                    proposal.viewport_height,
                )
            });

            let [inset_width, inset_height] = self.features.inset_size;
            target_width = inset_width.unwrap_or(target_width);
            target_height = inset_height.unwrap_or(target_height);

            target_rel_x = if let Some(l) = left {
                (anchor.x - parent_x) + l
            } else if let Some(r) = right {
                (anchor.x - parent_x) + (anchor.width - r - target_width)
            } else {
                anchor.x - parent_x
            };
            target_rel_y = if let Some(t) = top {
                (anchor.y - parent_y) + t
            } else if let Some(b) = bottom {
                (anchor.y - parent_y) + (anchor.height - b - target_height)
            } else {
                anchor.y - parent_y
            };

            if let Some(origin) = self.computed_style.position.self_origin() {
                let ox = origin
                    .x()
                    .resolve_with_base(
                        Some(target_width),
                        proposal.viewport_width,
                        proposal.viewport_height,
                    )
                    .unwrap_or(0.0);
                let oy = origin
                    .y()
                    .resolve_with_base(
                        Some(target_height),
                        proposal.viewport_width,
                        proposal.viewport_height,
                    )
                    .unwrap_or(0.0);
                target_rel_x -= ox;
                target_rel_y -= oy;
            }

            let mut abs_x = parent_x + target_rel_x;
            let mut abs_y = parent_y + target_rel_y;
            let boundary = match self.computed_style.position.collision_boundary() {
                CollisionBoundary::Parent => Rect {
                    x: parent_x,
                    y: parent_y,
                    width: proposal.width.max(0.0),
                    height: proposal.height.max(0.0),
                },
                CollisionBoundary::Viewport => {
                    let (vw, vh) = self.viewport_size_from_runtime(proposal.width, proposal.height);
                    Rect {
                        x: scroll_chain[0],
                        y: scroll_chain[1],
                        width: vw,
                        height: vh,
                    }
                }
            };
            let clip_mode = self.computed_style.position.clip_mode();
            let has_anchor = self.computed_style.position.anchor_ref().is_some();
            absolute_clip_rect = Some(match clip_mode {
                ClipMode::Parent => parent_clip.in_transform,
                ClipMode::Viewport => {
                    let (vw, vh) = self.viewport_size_from_runtime(proposal.width, proposal.height);
                    Rect {
                        x: scroll_chain[0],
                        y: scroll_chain[1],
                        width: vw.max(0.0),
                        height: vh.max(0.0),
                    }
                }
                ClipMode::AnchorParent if has_anchor => anchor.parent_clip_rect,
                ClipMode::AnchorParent => PLACEMENT_RUNTIME
                    .with(|r| {
                        r.borrow()
                            .ancestor_stack
                            .last()
                            .map(|s| s.shifted(scroll_chain).parent_clip_rect)
                    })
                    .unwrap_or(parent_clip_rect),
            });
            apply_collision(
                self.computed_style.position.collision_mode(),
                boundary,
                &mut abs_x,
                &mut abs_y,
                target_width,
                target_height,
                anchor,
                left,
                right,
                top,
                bottom,
            );
            target_rel_x = abs_x - parent_x;
            target_rel_y = abs_y - parent_y;
            self.layout_assigned_width = Some(target_width.max(0.0));
            self.layout_assigned_height = Some(target_height.max(0.0));
        }
        let has_x_transition = self.computed_style.transition.as_slice().iter().any(|t| {
            matches!(
                t.property,
                TransitionProperty::Position
                    | TransitionProperty::PositionX
                    | TransitionProperty::X
            )
        });
        let has_y_transition = self.computed_style.transition.as_slice().iter().any(|t| {
            matches!(
                t.property,
                TransitionProperty::Position
                    | TransitionProperty::PositionY
                    | TransitionProperty::Y
            )
        });
        let has_width_transition = self.computed_style.transition.as_slice().iter().any(|t| {
            matches!(
                t.property,
                TransitionProperty::All | TransitionProperty::Width
            )
        });
        let has_height_transition = self.computed_style.transition.as_slice().iter().any(|t| {
            matches!(
                t.property,
                TransitionProperty::All | TransitionProperty::Height
            )
        });
        if let Some(values) = self.layout_transition.get_mut() {
            if !has_x_transition {
                values.visual_offset_x = 0.0;
                values.target_x = None;
            }
            if !has_y_transition {
                values.visual_offset_y = 0.0;
                values.target_y = None;
            }
            let arrived = |current: Option<f32>, target: Option<f32>| {
                current
                    .zip(target)
                    .is_some_and(|(current, target)| approx_eq(current, target))
            };
            if !has_width_transition || arrived(values.override_width, values.target_width) {
                values.override_width = None;
                values.target_width = None;
            }
            if !has_height_transition || arrived(values.override_height, values.target_height) {
                values.override_height = None;
                values.target_height = None;
            }
        }
        let current_visual_rel_x = (self.layout_state.layout_flow_position.x
            - self.last_parent_layout_x)
            + self.layout_transition.visual_offset_x;
        let current_visual_rel_y = (self.layout_state.layout_flow_position.y
            - self.last_parent_layout_y)
            + self.layout_transition.visual_offset_y;
        let prev_target_rel_x =
            self.layout_state.layout_flow_position.x - self.last_parent_layout_x;
        let prev_target_rel_y =
            self.layout_state.layout_flow_position.y - self.last_parent_layout_y;
        let current_offset_x = current_visual_rel_x - target_rel_x;
        let current_offset_y = current_visual_rel_y - target_rel_y;
        let prev_width = self.layout_state.layout_size.width.max(0.0);
        let prev_height = self.layout_state.layout_size.height.max(0.0);
        // If visual target changes while track is active, always rebase from current rendered
        // position and restart. This keeps the visual track start anchored to "where it is now".
        if self
            .layout_transition
            .target_x
            .is_some_and(|active| !approx_eq(active, target_rel_x))
        {
            set_rare!(self.layout_transition, visual_offset_x, current_offset_x);
            set_rare!(self.layout_transition, target_x, None);
            if approx_eq(current_offset_x, 0.0) {
                self.end_visual_transition(VisualField::X);
            }
        }
        if self
            .layout_transition
            .target_y
            .is_some_and(|active| !approx_eq(active, target_rel_y))
        {
            set_rare!(self.layout_transition, visual_offset_y, current_offset_y);
            set_rare!(self.layout_transition, target_y, None);
            if approx_eq(current_offset_y, 0.0) {
                self.end_visual_transition(VisualField::Y);
            }
        }
        if self.has_layout_snapshot {
            self.collect_layout_transition_requests(
                current_offset_x,
                current_offset_y,
                prev_target_rel_x,
                prev_target_rel_y,
                prev_width,
                prev_height,
                target_rel_x,
                target_rel_y,
                target_width,
                target_height,
            );
        }
        self.has_layout_snapshot = true;

        let frame_rel_x = target_rel_x;
        let frame_rel_y = target_rel_y;
        let frame_width = self
            .layout_transition
            .override_width
            .unwrap_or(target_width)
            .max(0.0);
        let frame_height = self
            .layout_transition
            .override_height
            .unwrap_or(target_height)
            .max(0.0);
        let flow_position = Position {
            x: parent_x + frame_rel_x,
            y: parent_y + frame_rel_y,
        };
        // Freeze the local layout edge while the relative target and its
        // reference are still available. For a layout-parent edge the
        // parent origin cancels, leaving the relative placement.
        let translation_at_scroll_zero = Position {
            x: flow_position.x - spatial_reference_origin.x,
            y: flow_position.y - spatial_reference_origin.y,
        };
        self.layout_state.layout_flow_position = Position {
            x: flow_position.x,
            y: flow_position.y,
        };
        let frame = LayoutFrame {
            x: self.layout_state.layout_flow_position.x
                + parent_visual_offset_x
                + self.layout_transition.visual_offset_x,
            y: self.layout_state.layout_flow_position.y
                + parent_visual_offset_y
                + self.layout_transition.visual_offset_y,
            width: frame_width,
            height: frame_height,
        };
        self.layout_state.layout_position = Position {
            x: frame.x,
            y: frame.y,
        };
        self.spatial_placement_snapshot = Some(SpatialPlacementSnapshot::new(
            spatial_reference,
            [
                translation_at_scroll_zero.x,
                translation_at_scroll_zero.y,
            ],
            [flow_position.x, flow_position.y],
            [
                self.layout_transition.visual_offset_x,
                self.layout_transition.visual_offset_y,
            ],
        ));
        self.layout_state.layout_size = Size {
            width: frame.width,
            height: frame.height,
        };
        self.update_resolved_transform();

        self.absolute_clip_rect = if is_absolute {
            absolute_clip_rect
        } else {
            None
        };
        // Only an ancestor's overscanned child interest is inherited. The root
        // and absolute nodes, culled against exact clips, keep their own.
        self.inherited_paint_cull_rect = if is_absolute {
            None
        } else {
            self.current_parent_child_clip_rect()
        };
        let cull = self.current_child_cull().unwrap_or(ChildCull {
            rect: parent_clip_rect,
            moved: moved_cull::current_moved_cull(),
            is_in_transform: false,
        });
        let viewport = [proposal.viewport_width, proposal.viewport_height];
        if self.uses_backdrop() && self.features.backdrop_viewport != viewport {
            self.resolve_backdrop(viewport);
        }
        let has_visible_self_paint =
            self.has_visible_self_paint(proposal.viewport_width, proposal.viewport_height);

        self.layout_state.should_render = self.frame_may_show(frame, cull);
        // Padding and border alone paint like any box, as in CSS: an empty
        // content box does not hide the background, border or shadow.
        self.core.should_paint = self.layout_state.should_render
            && has_visible_self_paint;
        self.last_parent_layout_x = parent_x;
        self.last_parent_layout_y = parent_y;
    }

    /// The element belongs where it is drawn again.
    fn end_visual_transition(&mut self, field: VisualField) {
        queue_transition_requests(&mut self.transition_requests)
            .visual
            .push(VisualTrackRequest {
                target: self.core.id,
                field,
                from: 0.0,
                to: 0.0,
                transition: RuntimeVisualTransition {
                    duration_ms: 0,
                    delay_ms: 0,
                    timing: crate::transition::TimeFunction::Linear,
                },
            });
    }

    /// The element is to be as large as it is drawn again.
    fn end_layout_transition(&mut self, field: LayoutField, size: f32) {
        queue_transition_requests(&mut self.transition_requests)
            .layout
            .push(LayoutTrackRequest {
                target: self.core.id,
                field,
                from: size,
                to: size,
                transition: RuntimeLayoutTransition::new(0),
            });
    }

    fn collect_layout_transition_requests(
        &mut self,
        prev_offset_x: f32,
        prev_offset_y: f32,
        prev_target_rel_x: f32,
        prev_target_rel_y: f32,
        prev_width: f32,
        prev_height: f32,
        target_rel_x: f32,
        target_rel_y: f32,
        target_width: f32,
        target_height: f32,
    ) {
        // Size samples land on whole pixels, so a track runs between the
        // whole pixels nearest a fractional size and its target. Compared
        // with the exact sizes, the track could never finish, and a box
        // that settled on a fractional size would start one again.
        let target_width = round_layout_value(target_width);
        let target_height = round_layout_value(target_height);
        let current_width = round_layout_value(
            self.layout_transition
                .override_width
                .unwrap_or(prev_width)
                .max(0.0),
        );
        let current_height = round_layout_value(
            self.layout_transition
                .override_height
                .unwrap_or(prev_height)
                .max(0.0),
        );
        let width_is_close_enough =
            (current_width - target_width).abs() < Self::LAYOUT_TRANSITION_FINISH_EPSILON;
        let height_is_close_enough =
            (current_height - target_height).abs() < Self::LAYOUT_TRANSITION_FINISH_EPSILON;
        let is_elsewhere =
            |active: Option<f32>, target| active.is_some_and(|active| !approx_eq(active, target));
        if width_is_close_enough {
            if is_elsewhere(self.layout_transition.target_width, target_width) {
                self.end_layout_transition(LayoutField::Width, target_width);
            }
            set_rare!(self.layout_transition, override_width, None);
            set_rare!(self.layout_transition, target_width, None);
        }
        if height_is_close_enough {
            if is_elsewhere(self.layout_transition.target_height, target_height) {
                self.end_layout_transition(LayoutField::Height, target_height);
            }
            set_rare!(self.layout_transition, override_height, None);
            set_rare!(self.layout_transition, target_height, None);
        }
        for transition in self.computed_style.transition.as_slice() {
            let runtime_layout = RuntimeLayoutTransition {
                duration_ms: transition.duration_ms,
                delay_ms: transition.delay_ms,
                timing: map_transition_timing(transition.timing),
            };
            let runtime_visual = RuntimeVisualTransition {
                duration_ms: transition.duration_ms,
                delay_ms: transition.delay_ms,
                timing: map_transition_timing(transition.timing),
            };
            match transition.property {
                TransitionProperty::All => {
                    let should_start_width = self
                        .layout_transition
                        .target_width
                        .is_none_or(|active| !approx_eq(active, target_width));
                    if should_start_width && !width_is_close_enough {
                        queue_transition_requests(&mut self.transition_requests)
                            .layout
                            .push(LayoutTrackRequest {
                                target: self.core.id,
                                field: LayoutField::Width,
                                from: current_width,
                                to: target_width,
                                transition: runtime_layout,
                            });
                        set_rare!(self.layout_transition, override_width, Some(current_width));
                        set_rare!(self.layout_transition, target_width, Some(target_width));
                    }
                    let should_start_height = self
                        .layout_transition
                        .target_height
                        .is_none_or(|active| !approx_eq(active, target_height));
                    if should_start_height && !height_is_close_enough {
                        queue_transition_requests(&mut self.transition_requests)
                            .layout
                            .push(LayoutTrackRequest {
                                target: self.core.id,
                                field: LayoutField::Height,
                                from: current_height,
                                to: target_height,
                                transition: runtime_layout,
                            });
                        set_rare!(
                            self.layout_transition,
                            override_height,
                            Some(current_height)
                        );
                        set_rare!(self.layout_transition, target_height, Some(target_height));
                    }
                }
                TransitionProperty::Position => {
                    let should_start_x = self.layout_transition.target_x.is_none();
                    if should_start_x
                        && !approx_eq(prev_offset_x, 0.0)
                        && !approx_eq(prev_target_rel_x, target_rel_x)
                    {
                        queue_transition_requests(&mut self.transition_requests)
                            .visual
                            .push(VisualTrackRequest {
                                target: self.core.id,
                                field: VisualField::X,
                                from: prev_offset_x,
                                to: 0.0,
                                transition: runtime_visual,
                            });
                        set_rare!(self.layout_transition, visual_offset_x, prev_offset_x);
                        set_rare!(self.layout_transition, target_x, Some(target_rel_x));
                    }
                    let should_start_y = self.layout_transition.target_y.is_none();
                    if should_start_y
                        && !approx_eq(prev_offset_y, 0.0)
                        && !approx_eq(prev_target_rel_y, target_rel_y)
                    {
                        queue_transition_requests(&mut self.transition_requests)
                            .visual
                            .push(VisualTrackRequest {
                                target: self.core.id,
                                field: VisualField::Y,
                                from: prev_offset_y,
                                to: 0.0,
                                transition: runtime_visual,
                            });
                        set_rare!(self.layout_transition, visual_offset_y, prev_offset_y);
                        set_rare!(self.layout_transition, target_y, Some(target_rel_y));
                    }
                }
                TransitionProperty::Width => {
                    let should_start_width = self
                        .layout_transition
                        .target_width
                        .is_none_or(|active| !approx_eq(active, target_width));
                    if should_start_width && !width_is_close_enough {
                        queue_transition_requests(&mut self.transition_requests)
                            .layout
                            .push(LayoutTrackRequest {
                                target: self.core.id,
                                field: LayoutField::Width,
                                from: current_width,
                                to: target_width,
                                transition: runtime_layout,
                            });
                        set_rare!(self.layout_transition, override_width, Some(current_width));
                        set_rare!(self.layout_transition, target_width, Some(target_width));
                    }
                }
                TransitionProperty::Height => {
                    let should_start_height = self
                        .layout_transition
                        .target_height
                        .is_none_or(|active| !approx_eq(active, target_height));
                    if should_start_height && !height_is_close_enough {
                        queue_transition_requests(&mut self.transition_requests)
                            .layout
                            .push(LayoutTrackRequest {
                                target: self.core.id,
                                field: LayoutField::Height,
                                from: current_height,
                                to: target_height,
                                transition: runtime_layout,
                            });
                        set_rare!(
                            self.layout_transition,
                            override_height,
                            Some(current_height)
                        );
                        set_rare!(self.layout_transition, target_height, Some(target_height));
                    }
                }
                TransitionProperty::X | TransitionProperty::PositionX => {
                    let should_start_x = self.layout_transition.target_x.is_none();
                    if should_start_x
                        && !approx_eq(prev_offset_x, 0.0)
                        && !approx_eq(prev_target_rel_x, target_rel_x)
                    {
                        queue_transition_requests(&mut self.transition_requests)
                            .visual
                            .push(VisualTrackRequest {
                                target: self.core.id,
                                field: VisualField::X,
                                from: prev_offset_x,
                                to: 0.0,
                                transition: runtime_visual,
                            });
                        set_rare!(self.layout_transition, visual_offset_x, prev_offset_x);
                        set_rare!(self.layout_transition, target_x, Some(target_rel_x));
                    }
                }
                TransitionProperty::Y | TransitionProperty::PositionY => {
                    let should_start_y = self.layout_transition.target_y.is_none();
                    if should_start_y
                        && !approx_eq(prev_offset_y, 0.0)
                        && !approx_eq(prev_target_rel_y, target_rel_y)
                    {
                        queue_transition_requests(&mut self.transition_requests)
                            .visual
                            .push(VisualTrackRequest {
                                target: self.core.id,
                                field: VisualField::Y,
                                from: prev_offset_y,
                                to: 0.0,
                                transition: runtime_visual,
                            });
                        set_rare!(self.layout_transition, visual_offset_y, prev_offset_y);
                        set_rare!(self.layout_transition, target_y, Some(target_rel_y));
                    }
                }
                _ => {}
            }
        }
    }

    fn child_layout_limits_for_inner_size(
        &self,
        inner_width: f32,
        inner_height: f32,
    ) -> (f32, f32) {
        use crate::view::layout::SCROLL_EXPANDED_LIMIT;
        match self.scroll_direction {
            ScrollDirection::None => (inner_width, inner_height),
            ScrollDirection::Vertical => (inner_width, SCROLL_EXPANDED_LIMIT),
            ScrollDirection::Horizontal => (SCROLL_EXPANDED_LIMIT, inner_height),
            ScrollDirection::Both => (SCROLL_EXPANDED_LIMIT, SCROLL_EXPANDED_LIMIT),
        }
    }

    /// Translation fast-path: shift this node's already-resolved absolute
    /// geometry by `(dx, dy)` without re-running place. Valid only when a
    /// pure ancestor move left this node's relative layout untouched (the
    /// caller gates on `subtree_dirty_intersects` + translatable
    /// eligibility). Relative state (`core.position`, sizes, `flex_info`,
    /// clip *sizes*) is invariant under translation and left alone; only
    /// the absolute outputs move.
    pub(crate) fn translate_placed_geometry(&mut self, dx: f32, dy: f32) {
        let shift_pos = |p: &mut Position| {
            p.x += dx;
            p.y += dy;
        };
        shift_pos(&mut self.layout_state.layout_position);
        shift_pos(&mut self.layout_state.layout_inner_position);
        shift_pos(&mut self.layout_state.layout_flow_position);
        shift_pos(&mut self.layout_state.layout_flow_inner_position);

        let shift_rect = |r: &mut Rect| {
            r.x += dx;
            r.y += dy;
        };
        if let Some(rect) = self.anchor_parent_clip_rect.as_mut() {
            shift_rect(rect);
        }
        if let Some(rect) = self.absolute_clip_rect.as_mut() {
            shift_rect(rect);
        }
        if let Some(clip) = self.last_child_clip.as_mut() {
            shift_rect(&mut clip.rect);
            shift_rect(&mut clip.in_transform);
        }
        if let Some(rect) = self.inherited_paint_cull_rect.as_mut() {
            shift_rect(rect);
        }
        if let Some(rect) = self.last_child_paint_cull_rect.as_mut() {
            shift_rect(rect);
        }
        if let Some(moved_cull) = self.moved_cull.as_deref_mut() {
            moved_cull.iter_mut().flatten().for_each(shift_rect);
        }
        self.last_parent_layout_x += dx;
        self.last_parent_layout_y += dy;
        if let Some(placement) = self.last_layout_placement.as_mut() {
            placement.parent_x += dx;
            placement.parent_y += dy;
        }
        // The resolved transform bakes the absolute layout origin (see
        // `compute_transform_matrix`), so refresh it after the shift. Cheap
        // no-op when the node has no `transform`.
        self.update_resolved_transform();
        // `should_render` is invariant: the node and its clip moved by the
        // same `(dx, dy)`, so the frame-vs-clip overlap is unchanged.
    }

    fn begin_place_scope(&self, placement: LayoutPlacement) {
        PLACEMENT_RUNTIME.with(|runtime| {
            let mut runtime = runtime.borrow_mut();
            if runtime.depth == 0 {
                runtime.anchors.clear();
                runtime.has_moved_anchor = false;
                runtime.has_moved_context = false;
                runtime.ancestor_stack.clear();
                runtime.child_clip_stack.clear();
                runtime.clip_stack.clear();
                runtime.scroll_chain_stack.clear();
                runtime.viewport_width = placement.viewport_width.max(0.0);
                runtime.viewport_height = placement.viewport_height.max(0.0);
            }
            runtime.depth += 1;
        });
    }

    fn end_place_scope(&self) {
        PLACEMENT_RUNTIME.with(|runtime| {
            let mut runtime = runtime.borrow_mut();
            if runtime.depth > 0 {
                runtime.depth -= 1;
            }
            if runtime.depth == 0 {
                runtime.anchors.clear();
                runtime.has_moved_anchor = false;
                runtime.has_moved_context = false;
                runtime.ancestor_stack.clear();
                runtime.child_clip_stack.clear();
                runtime.clip_stack.clear();
                runtime.scroll_chain_stack.clear();
            }
        });
    }

    /// Children are placed at their scroll-zero positions: their layout
    /// space is this element's moved by its scroll offset, on top of the
    /// offsets of every scroll container above it.
    fn push_children_scroll_scope(&self) {
        let [x, y] = self.current_scroll_chain();
        PLACEMENT_RUNTIME.with(|runtime| {
            runtime
                .borrow_mut()
                .scroll_chain_stack
                .push([x + self.scroll.offset.x, y + self.scroll.offset.y]);
        });
    }

    fn pop_children_scroll_scope(&self) {
        PLACEMENT_RUNTIME.with(|runtime| {
            runtime.borrow_mut().scroll_chain_stack.pop();
        });
    }

    /// The scroll offsets of every scroll container above the element being
    /// placed: how far its layout space is from the viewport.
    pub(crate) fn current_scroll_chain(&self) -> [f32; 2] {
        PLACEMENT_RUNTIME.with(|runtime| {
            runtime
                .borrow()
                .scroll_chain_stack
                .last()
                .copied()
                .unwrap_or([0.0, 0.0])
        })
    }

    fn push_child_clip_scope(&self, rect: Rect) {
        let cull = self.child_cull(rect);
        PLACEMENT_RUNTIME.with(|runtime| {
            runtime.borrow_mut().child_clip_stack.push(cull);
        });
    }

    fn pop_child_clip_scope(&self) {
        PLACEMENT_RUNTIME.with(|runtime| {
            runtime.borrow_mut().child_clip_stack.pop();
        });
    }

    fn current_parent_child_clip_rect(&self) -> Option<Rect> {
        self.current_child_cull().map(|cull| cull.rect)
    }

    /// An in-flow node inherits its parent's child interest; a clean place
    /// may be skipped only while that input is unchanged.
    pub(crate) fn paint_cull_matches_current_scope(&self) -> bool {
        self.moved_cull_matches()
            && (self.computed_style.position.mode() == PositionMode::Absolute
                || rect_approx_eq(
                    self.inherited_paint_cull_rect,
                    self.current_parent_child_clip_rect(),
                ))
    }

    /// Takes the parent's current child interest without placing again,
    /// when it changes neither whether this node renders nor the interest
    /// handed to its children; false when the node must place.
    fn adopt_paint_cull_scope(&mut self, arena: &crate::view::node_arena::NodeArena) -> bool {
        if self.paint_cull_matches_current_scope() {
            return true;
        }
        let Some(cull) = self.current_child_cull() else {
            return false;
        };
        if self.shows_moved_under(cull.moved, arena) != Some(self.shows_moved_descendant) {
            return false;
        }
        let should_render =
            self.shows_moved_descendant || self.may_show_unclipped(cull, arena);
        if should_render != self.layout_state.should_render {
            return false;
        }
        let previous = self.inherited_paint_cull_rect;
        if self.computed_style.position.mode() != PositionMode::Absolute {
            self.inherited_paint_cull_rect = Some(cull.rect);
        }
        if !self.children.is_empty() && !self.child_paint_cull_matches_last_place() {
            self.inherited_paint_cull_rect = previous;
            return false;
        }
        let below = self.child_moved_cull(cull.moved);
        if let Some(moved_cull) = self.moved_cull.as_deref_mut() {
            *moved_cull = [cull.moved, below];
        }
        with_layout_place_profile(|p| p.place_cull_adopted += 1);
        true
    }

    pub(crate) fn child_paint_cull_matches_last_place(&self) -> bool {
        rect_approx_eq(
            self.last_child_paint_cull_rect,
            Some(self.child_paint_cull_rect()),
        )
    }

    /// Conservative paint interest, separate from the exact drawing and hit
    /// test clips. Keep the existing overscan, but align moving axes in content
    /// space so small scroll deltas do not change the recorded child set.
    ///
    /// Descendants are clipped by every ancestor, so the interest is this
    /// node's own rect within the interest it was culled against, both in
    /// the children's layout space. A transform places children in another
    /// space; there the own rect alone applies.
    fn child_paint_cull_rect(&self) -> Rect {
        if self.shows_overflow() {
            return self.overflow_cull_rect();
        }
        let own = self.own_child_paint_cull_rect();
        match self.inherited_paint_cull_rect {
            Some(inherited) if self.resolved_transform.is_none() => {
                intersect_rect(own, self.inherited_cull_in_children_space(inherited))
            }
            _ => own,
        }
    }

    fn own_child_paint_cull_rect(&self) -> Rect {
        let overscan = Self::SHOULD_RENDER_OVERSCAN_PX.max(0.0);
        // In the children's layout space: the viewed part of the contents
        // starts `offset` past their scroll-zero origin.
        let axis = |origin: f32, extent: f32, offset: f32| {
            let offset = if offset.is_finite() { offset } else { 0.0 };
            let size = (extent + overscan * 2.0).max(0.0);
            (origin - overscan + offset, size)
        };
        let origin = self.layout_state.layout_inner_position;
        let extent = self.layout_state.layout_inner_size;
        let (x, width) = axis(origin.x, extent.width, self.scroll.offset.x);
        let (y, height) = axis(origin.y, extent.height, self.scroll.offset.y);
        self.align_scrolling_cull(Rect {
            x,
            y,
            width,
            height,
        })
    }

    /// The interest this element was culled against, in its children's layout
    /// space. It stays where it is while they scroll under it, so it needs the
    /// same alignment as the element's own.
    pub(super) fn inherited_cull_in_children_space(&self, inherited: Rect) -> Rect {
        self.align_scrolling_cull(self.to_children_space(inherited))
    }

    /// Grows `rect`, in the children's layout space, to whole steps of the
    /// contents on the axes this element scrolls.
    fn align_scrolling_cull(&self, rect: Rect) -> Rect {
        // Bound extra preparation to less than four existing overscan
        // margins per edge; do not record the entire scrolling contents.
        let step = Self::SHOULD_RENDER_OVERSCAN_PX * 4.0;
        let axis = |origin: f32, start: f32, size: f32, scrolls: bool| {
            if !scrolls || step <= 0.0 || size <= 0.0 {
                return (start, size);
            }
            let low = ((start - origin) / step).floor() * step;
            let high = ((start - origin + size) / step).ceil() * step;
            let (aligned_start, aligned_size) = (origin + low, high - low);
            if !aligned_start.is_finite()
                || !aligned_size.is_finite()
                || aligned_start > start
                || aligned_start + aligned_size < start + size
            {
                return (start, size);
            }
            (aligned_start, aligned_size)
        };
        let origin = self.layout_state.layout_inner_position;
        let (x, width) = axis(
            origin.x,
            rect.x,
            rect.width,
            matches!(
                self.scroll_direction,
                ScrollDirection::Horizontal | ScrollDirection::Both
            ),
        );
        let (y, height) = axis(
            origin.y,
            rect.y,
            rect.height,
            matches!(
                self.scroll_direction,
                ScrollDirection::Vertical | ScrollDirection::Both
            ),
        );
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn push_hit_test_clip_scope(&self, clip: ChildClip) {
        PLACEMENT_RUNTIME.with(|runtime| {
            runtime.borrow_mut().clip_stack.push(clip);
        });
    }

    fn pop_hit_test_clip_scope(&self) {
        PLACEMENT_RUNTIME.with(|runtime| {
            runtime.borrow_mut().clip_stack.pop();
        });
    }

    fn current_parent_child_clip(&self) -> Option<ChildClip> {
        PLACEMENT_RUNTIME.with(|runtime| runtime.borrow().clip_stack.last().copied())
    }

    pub(crate) fn current_inherited_hit_test_clip_rect(&self, placement: LayoutPlacement) -> Rect {
        let clip = self.current_parent_child_clip();
        clip.map(|clip| clip.rect).unwrap_or(Rect {
            x: placement.parent_x + placement.visual_offset_x,
            y: placement.parent_y + placement.visual_offset_y,
            width: placement.available_width.max(0.0),
            height: placement.available_height.max(0.0),
        })
    }

    /// Whether this element last inherited the clip placement now gives it.
    pub(crate) fn parent_clip_matches_current_placement(&self, placement: LayoutPlacement) -> bool {
        if self.computed_style.position.mode() == PositionMode::Absolute {
            return true;
        }
        self.inherited_clip_matches_current_placement(placement)
    }

    pub(crate) fn inherited_clip_matches_current_placement(
        &self,
        placement: LayoutPlacement,
    ) -> bool {
        rect_approx_eq(
            self.anchor_parent_clip_rect,
            Some(self.current_inherited_hit_test_clip_rect(placement)),
        )
    }

    /// Tells what is placed from here on whether something around it moved.
    pub(crate) fn set_moved_context(has_moved: bool) {
        PLACEMENT_RUNTIME.with(|runtime| runtime.borrow_mut().has_moved_context = has_moved);
    }

    pub(crate) fn is_in_moved_context(&self) -> bool {
        PLACEMENT_RUNTIME.with(|runtime| runtime.borrow().has_moved_context)
    }

    fn current_child_clip(&self) -> ChildClip {
        let inner = if self.shows_overflow() {
            moved_cull::EVERYWHERE
        } else {
            self.inner_clip_rect()
        };
        let own = self.anchor_parent_clip_rect.map_or(
            Rect {
                x: self.layout_state.layout_position.x,
                y: self.layout_state.layout_position.y,
                width: self.layout_state.layout_size.width.max(0.0),
                height: self.layout_state.layout_size.height.max(0.0),
            },
            |inherited| self.own_hit_test_clip_rect(inherited),
        );
        let in_transform = match self.current_parent_child_clip() {
            _ if self.is_transformed() => inner,
            Some(around) => {
                let own = self.own_hit_test_clip_rect(around.in_transform);
                intersect_rect(own, inner)
            }
            None => intersect_rect(own, inner),
        };
        ChildClip {
            rect: self.to_children_space(intersect_rect(own, inner)),
            in_transform: self.to_children_space(in_transform),
        }
    }

    /// Whether the children last had the clips they have now.
    fn child_clip_matches_last_place(&self) -> bool {
        let now = self.current_child_clip();
        self.last_child_clip.is_some_and(|last| {
            rect_approx_eq(Some(last.rect), Some(now.rect))
                && rect_approx_eq(Some(last.in_transform), Some(now.in_transform))
        })
    }

    /// The clip placement hands on through this element, given the clip it
    /// inherits.
    fn own_hit_test_clip_rect(&self, inherited: Rect) -> Rect {
        if self.computed_style.position.mode() != PositionMode::Absolute {
            return inherited;
        }
        match self.computed_style.position.clip_mode() {
            // Viewport / AnchorParent escape the immediate ancestor's hit
            // test clip — their resolved rect already encodes the upstream
            // chain. Intersecting with the inherited clip would clip the hit
            // region back to the immediate parent and undo the escape
            // (mirrors the scissor handling in apply_self_clip_scissor).
            ClipMode::Viewport | ClipMode::AnchorParent => {
                self.absolute_clip_rect.unwrap_or(inherited)
            }
            ClipMode::Parent => self
                .absolute_clip_rect
                .map(|rect| intersect_rect(rect, inherited))
                .unwrap_or(inherited),
        }
    }

    /// The clip that replaces those of the ancestors around this element, in
    /// the space it is laid out in.
    pub(crate) fn replaced_hit_clip(&self) -> Option<(ClipMode, Rect)> {
        if self.computed_style.position.mode() != PositionMode::Absolute {
            return None;
        }
        match self.computed_style.position.clip_mode() {
            ClipMode::Parent => None,
            mode @ (ClipMode::Viewport | ClipMode::AnchorParent) => {
                self.absolute_clip_rect.map(|clip| (mode, clip))
            }
        }
    }

    /// Whether painting cuts what children show outside the inner clip.
    pub(crate) fn clips_children(&self, arena: &crate::view::node_arena::NodeArena) -> bool {
        self.child_clip_classification(arena).clip_children
    }

    pub(crate) fn is_transformed(&self) -> bool {
        self.resolved_transform.is_some()
    }

    /// `rect`, in this element's layout space, in its children's: they sit
    /// at their scroll-zero positions under its scroll offset.
    pub(crate) fn to_children_space(&self, rect: Rect) -> Rect {
        Rect {
            x: rect.x + self.scroll.offset.x,
            y: rect.y + self.scroll.offset.y,
            ..rect
        }
    }

    /// The scroll offset between this element's layout space and its
    /// children's.
    pub(crate) fn children_space_offset(&self) -> (f32, f32) {
        (self.scroll.offset.x, self.scroll.offset.y)
    }

    /// The clip a root inherits: the box its placement offered it.
    pub(crate) fn root_hit_test_clip_rect(&self) -> Option<Rect> {
        self.last_layout_placement.map(|placement| Rect {
            x: placement.parent_x + placement.visual_offset_x,
            y: placement.parent_y + placement.visual_offset_y,
            width: placement.available_width.max(0.0),
            height: placement.available_height.max(0.0),
        })
    }

    /// Makes this element known as an anchor once it is placed.
    fn update_anchor_snapshot(&mut self) {
        if self.features.anchor_name.is_none() {
            return;
        }
        let snapshot = self.register_anchor_snapshot();
        if snapshot != self.features.placed_anchor.as_deref().copied() {
            set_rare!(self.features, placed_anchor, snapshot.map(Box::new));
            PLACEMENT_RUNTIME.with(|runtime| runtime.borrow_mut().has_moved_anchor = true);
        }
    }

    /// Makes the anchors in this subtree known, which keeps its placement, in
    /// the order in which placing it would.
    fn register_subtree_anchors(&self, arena: &crate::view::node_arena::NodeArena) {
        // Nothing outside of a root looks for them.
        if PLACEMENT_RUNTIME.with(|runtime| runtime.borrow().depth == 0) {
            return;
        }
        self.register_anchor_snapshot();
        let has_anchor =
            |child| arena.cached_placement_eligibility_metadata(child).contains_anchor_name;
        if !self.children.iter().copied().any(has_anchor) {
            return;
        }
        self.push_children_scroll_scope();
        let is_absolute = self.compute_children_absolute_mask(arena);
        for absolute in [false, true] {
            for (index, &child) in self.children.iter().enumerate() {
                if is_absolute.get(index).copied().unwrap_or(false) == absolute && has_anchor(child)
                {
                    register_anchors_below(child, arena);
                }
            }
        }
        self.pop_children_scroll_scope();
    }

    /// Whether something in this subtree hangs from an anchor and one of
    /// those placed so far has moved.
    fn hangs_from_a_moved_anchor(&self, arena: &crate::view::node_arena::NodeArena) -> bool {
        PLACEMENT_RUNTIME.with(|runtime| runtime.borrow().has_moved_anchor)
            && (self.computed_style.position.anchor_ref().is_some()
                || self.children.iter().any(|&child| {
                    arena.cached_placement_eligibility_metadata(child).contains_anchor_ref
                }))
    }

    fn register_anchor_snapshot(&self) -> Option<AnchorSnapshot> {
        let anchor_name = self.features.anchor_name.as_ref()?;
        let parent_clip_rect = self.anchor_parent_clip_rect.unwrap_or(Rect {
            x: self.last_parent_layout_x,
            y: self.last_parent_layout_y,
            width: 0.0,
            height: 0.0,
        });
        let snapshot = self.viewport_anchor_snapshot(parent_clip_rect);
        PLACEMENT_RUNTIME.with(|runtime| {
            runtime
                .borrow_mut()
                .anchors
                .insert(anchor_name.as_str().to_string(), snapshot);
        });
        Some(snapshot)
    }

    /// The anchor this element is positioned against, in its own layout
    /// space. Anchors are kept in the viewport; `fallback` is already in
    /// this element's space.
    fn resolve_anchor_snapshot(&self, fallback: AnchorSnapshot) -> AnchorSnapshot {
        let Some(anchor_ref) = self.computed_style.position.anchor_ref() else {
            return fallback;
        };
        let scroll_chain = self.current_scroll_chain();
        PLACEMENT_RUNTIME.with(|runtime| {
            let runtime = runtime.borrow();
            let anchor = match anchor_ref {
                crate::style::Anchor::Name(name) => runtime.anchors.get(name.as_str()).copied(),
                crate::style::Anchor::Parent => runtime.ancestor_stack.last().copied(),
                crate::style::Anchor::Viewport => {
                    let vw = runtime.viewport_width.max(0.0);
                    let vh = runtime.viewport_height.max(0.0);
                    if vw <= 0.0 && vh <= 0.0 {
                        runtime.ancestor_stack.first().copied()
                    } else {
                        Some(AnchorSnapshot {
                            stable_id: None,
                            x: 0.0,
                            y: 0.0,
                            width: vw,
                            height: vh,
                            parent_clip_rect: Rect {
                                x: 0.0,
                                y: 0.0,
                                width: vw,
                                height: vh,
                            },
                        })
                    }
                }
                // Counts from 1 (the parent); 0 or a count past the root
                // falls back to the default anchor.
                crate::style::Anchor::Ancestor(n) => {
                    let stack = &runtime.ancestor_stack;
                    stack
                        .len()
                        .checked_sub(*n)
                        .and_then(|idx| stack.get(idx))
                        .copied()
                }
            };
            anchor.map_or(fallback, |anchor| anchor.shifted(scroll_chain))
        })
    }

    pub(crate) fn push_ancestor_anchor_scope(&self) {
        let parent_clip_rect = self.anchor_parent_clip_rect.unwrap_or(Rect {
            x: self.last_parent_layout_x,
            y: self.last_parent_layout_y,
            width: 0.0,
            height: 0.0,
        });
        let snapshot = self.viewport_anchor_snapshot(parent_clip_rect);
        PLACEMENT_RUNTIME.with(|runtime| {
            runtime.borrow_mut().ancestor_stack.push(snapshot);
        });
    }

    /// This element as an anchor, in the viewport, so an element in another
    /// scroll container can take it into its own layout space.
    fn viewport_anchor_snapshot(&self, parent_clip_rect: Rect) -> AnchorSnapshot {
        let [x, y] = self.current_scroll_chain();
        AnchorSnapshot {
            stable_id: Some(self.core.id),
            x: self.layout_state.layout_position.x,
            y: self.layout_state.layout_position.y,
            width: self.layout_state.layout_size.width.max(0.0),
            height: self.layout_state.layout_size.height.max(0.0),
            parent_clip_rect,
        }
        .shifted([-x, -y])
    }

    pub(crate) fn pop_ancestor_anchor_scope(&self) {
        PLACEMENT_RUNTIME.with(|runtime| {
            runtime.borrow_mut().ancestor_stack.pop();
        });
    }

    fn viewport_size_from_runtime(&self, fallback_width: f32, fallback_height: f32) -> (f32, f32) {
        PLACEMENT_RUNTIME.with(|runtime| {
            let runtime = runtime.borrow();
            let width = if runtime.viewport_width > 0.0 {
                runtime.viewport_width
            } else {
                fallback_width.max(0.0)
            };
            let height = if runtime.viewport_height > 0.0 {
                runtime.viewport_height
            } else {
                fallback_height.max(0.0)
            };
            (width, height)
        })
    }
    /// Build a parallel `Vec<bool>` matching `self.children` indices where
    /// each entry is `child_is_absolute(idx)`. Running this once at the top
    /// of `place_children` (and then re-using the slice across the two
    /// place passes + `update_size_from_measured_children` +
    /// `update_content_size_from_children`) converts 3–5 redundant per-child
    /// downcasts into a single pass. Cheap to call; caller owns the buffer.
    pub(crate) fn compute_children_absolute_mask(
        &self,
        arena: &crate::view::node_arena::NodeArena,
    ) -> smallvec::SmallVec<[bool; 16]> {
        let mut mask = smallvec::SmallVec::with_capacity(self.children.len());
        for child_key in &self.children {
            let is_abs = arena
                .get(*child_key)
                .and_then(|node| {
                    node.element
                        .as_any()
                        .downcast_ref::<Element>()
                        .map(|el| el.computed_style.position.mode() == PositionMode::Absolute)
                })
                .unwrap_or(false);
            mask.push(is_abs);
        }
        mask
    }

    /// Which children render outside the inner clip.
    fn children_outside_inner_clip(
        &self,
        arena: &crate::view::node_arena::NodeArena,
    ) -> std::sync::Arc<[bool]> {
        let is_outside = |&child: &crate::view::node_arena::NodeKey| {
            arena.get(child).is_some_and(|node| {
                node.element
                    .retained_absolute_clip_mode_witness(child, arena)
                    != RetainedAbsoluteClipModeWitness::Normal
            })
        };
        // None of the settled children is positioned.
        if let Some(unsettled) = arena.unsettled_of_list(&self.children)
            && !unsettled.iter().any(is_outside)
        {
            return self.children.iter().map(|_| false).collect();
        }
        self.children.iter().map(is_outside).collect()
    }

    fn recompute_absolute_descendant_for_hit_test(
        &mut self,
        arena: &crate::view::node_arena::NodeArena,
    ) {
        // A long list keeps the children a hit can land in: one that renders
        // or has a positioned descendant that may escape it. Every child of
        // an axis layout was just placed, which is where both can change.
        let narrow = self.children.len() > scrolled_children::LONG_LIST
            && matches!(
                self.computed_style.layout,
                Layout::Flex { .. } | Layout::Flow { .. }
            );
        let mut candidates = narrow.then(Vec::new);
        let mut escapes = false;
        let mut lets_out = false;
        for (index, &child_key) in self.children.iter().enumerate() {
            let Some(node) = arena.get(child_key) else {
                continue;
            };
            let child = node.element.as_ref();
            lets_out |= lets_out_with(child_key, child, arena);
            escapes |= child
                .as_any()
                .downcast_ref::<Element>()
                .is_some_and(scrolled_children::has_hit_escape);
            if let Some(candidates) = candidates.as_mut()
                && scrolled_children::is_hit_candidate(child)
            {
                candidates.push(index as u32);
            }
        }
        self.has_absolute_descendant_for_hit_test = escapes;
        self.lets_out_descendant = lets_out;
        set_rare!(
            self.features,
            hit_test_children,
            candidates.map(Vec::into_boxed_slice)
        );
    }

    pub(crate) fn active_layout_transition_runtime_state(&self) -> bool {
        !approx_eq(self.layout_transition.visual_offset_x, 0.0)
            || !approx_eq(self.layout_transition.visual_offset_y, 0.0)
            || self.layout_transition.override_width.is_some()
            || self.layout_transition.override_height.is_some()
            || self.layout_transition.target_x.is_some()
            || self.layout_transition.target_y.is_some()
            || self.layout_transition.target_width.is_some()
            || self.layout_transition.target_height.is_some()
    }

    pub(crate) fn exact_sampled_layout_transition_snapshot_for_paint_signature(
        &self,
        paint_signature: u64,
    ) -> Option<super::RetainedSampledLayoutTransitionSnapshot> {
        if !self.active_layout_transition_runtime_state()
            || !self.has_layout_snapshot
            || self.last_layout_placement.is_none()
            || self.layout_dirty
            || self
                .dirty_flags
                .intersects(super::DirtyPassMask::LAYOUT.union(super::DirtyPassMask::PLACEMENT))
        {
            return None;
        }
        let snapshot = self.box_model_snapshot();
        let visual_offsets = [
            self.layout_transition.visual_offset_x,
            self.layout_transition.visual_offset_y,
        ];
        let override_size = [
            self.layout_transition.override_width,
            self.layout_transition.override_height,
        ];
        let target_position = [
            self.layout_transition.target_x,
            self.layout_transition.target_y,
        ];
        let target_size = [
            self.layout_transition.target_width,
            self.layout_transition.target_height,
        ];
        if snapshot.node_id != self.stable_id()
            || [snapshot.x, snapshot.y, snapshot.width, snapshot.height]
                .iter()
                .any(|value| !value.is_finite())
            || snapshot.width < 0.0
            || snapshot.height < 0.0
            || visual_offsets.iter().any(|value| !value.is_finite())
            || override_size
                .iter()
                .chain(target_position.iter())
                .chain(target_size.iter())
                .flatten()
                .any(|value| !value.is_finite())
        {
            return None;
        }
        Some(super::RetainedSampledLayoutTransitionSnapshot {
            stable_id: snapshot.node_id,
            bounds_bits: [snapshot.x, snapshot.y, snapshot.width, snapshot.height]
                .map(f32::to_bits),
            visual_offset_bits: visual_offsets.map(f32::to_bits),
            override_size_bits: override_size.map(|value| value.map(f32::to_bits)),
            target_position_bits: target_position.map(|value| value.map(f32::to_bits)),
            target_size_bits: target_size.map(|value| value.map(f32::to_bits)),
            paint_signature,
        })
    }

    /// Whether placing this element or a descendant reads the context it is
    /// placed in, beyond its placement: anchors and anchored or absolutely
    /// positioned boxes resolve against the clips above them, the viewport
    /// and other scroll containers.
    pub(crate) fn subtree_reads_placement_context(
        &self,
        arena: &crate::view::node_arena::NodeArena,
    ) -> bool {
        reads_placement_context(self.local_placement_eligibility_metadata())
            || self.children_read_placement_context(arena)
    }

    /// Whether a child's subtree reads the context it is placed in, as
    /// [`Self::subtree_reads_placement_context`] says.
    pub(crate) fn children_read_placement_context(
        &self,
        arena: &crate::view::node_arena::NodeArena,
    ) -> bool {
        self.children.iter().any(|&child| {
            reads_placement_context(arena.cached_placement_eligibility_metadata(child))
        })
    }

    pub(crate) fn local_placement_eligibility_metadata(
        &self,
    ) -> crate::view::node_arena::PlacementEligibilityMetadata {
        crate::view::node_arena::PlacementEligibilityMetadata {
            contains_non_base_element: false,
            contains_anchor_name: self.features.anchor_name.is_some(),
            contains_anchor_ref: self.computed_style.position.anchor_ref().is_some(),
            contains_absolute_descendant: self.is_absolute_positioned_for_hit_test()
                || self.has_absolute_descendant_for_hit_test,
            contains_runtime_layout_state: self.active_layout_transition_runtime_state(),
            // Element implements `translate_in_place`. An inline formatting
            // context root installs its descendants' geometry again at the
            // moved origin (`translate_owned_descendants`), when
            // `translation_ready` accepts its install.
            contains_non_translatable_host: false,
        }
    }

    fn clean_placement_skip_self_failure(
        &self,
        placement: LayoutPlacement,
    ) -> Option<PlacementSkipFailureReason> {
        if self.features.anchor_name.is_some() {
            return Some(PlacementSkipFailureReason::AnchorName);
        }
        if self.computed_style.position.anchor_ref().is_some() {
            return Some(PlacementSkipFailureReason::AnchorRef);
        }
        if self.has_absolute_descendant_for_hit_test {
            return Some(PlacementSkipFailureReason::AbsoluteDescendant);
        }
        if self.active_layout_transition_runtime_state() {
            return Some(PlacementSkipFailureReason::RuntimeState);
        }
        if self.last_layout_placement != Some(placement) {
            return Some(PlacementSkipFailureReason::PlacementMismatch);
        }
        if self.dirty_flags.intersects(DirtyPassMask::PLACEMENT) {
            return Some(PlacementSkipFailureReason::PlacementDirtySelf);
        }
        if !self.paint_cull_matches_current_scope() {
            return Some(PlacementSkipFailureReason::PaintCullMismatch);
        }
        None
    }

    fn clean_placement_skip_subtree_failure(
        &self,
        arena: &crate::view::node_arena::NodeArena,
    ) -> Option<PlacementSkipFailureReason> {
        if !self.children.is_empty() && !self.child_paint_cull_matches_last_place() {
            return Some(PlacementSkipFailureReason::PaintCullMismatch);
        }
        for child_key in &self.children {
            if let Some(reason) = clean_placement_skip_node_failure(arena, *child_key) {
                return Some(reason);
            }
        }
        None
    }

    pub(crate) fn flex_axis_placement_replay_failure(
        &self,
        arena: &crate::view::node_arena::NodeArena,
        placement: LayoutPlacement,
        target_width: f32,
        target_height: f32,
        offset_x: f32,
        offset_y: f32,
    ) -> Option<PlacementSkipFailureReason> {
        if let Some(reason) = self.clean_placement_skip_self_failure(placement) {
            return Some(reason);
        }
        if !approx_eq(self.layout_state.layout_size.width, target_width)
            || !approx_eq(self.layout_state.layout_size.height, target_height)
        {
            return Some(PlacementSkipFailureReason::PlacementMismatch);
        }
        if !approx_eq(self.core.position.x, offset_x) || !approx_eq(self.core.position.y, offset_y)
        {
            return Some(PlacementSkipFailureReason::PlacementMismatch);
        }
        if let Some(reason) = self.clean_placement_skip_subtree_failure(arena) {
            return Some(reason);
        }
        None
    }

    pub(crate) fn restore_flex_axis_replay_state(
        &mut self,
        target_width: f32,
        target_height: f32,
        offset_x: f32,
        offset_y: f32,
        assign_width: bool,
        assign_height: bool,
    ) {
        self.reusable_measure_assignment = None;
        if assign_width {
            self.layout_assigned_width = Some(target_width.max(0.0));
        }
        if assign_height {
            self.layout_assigned_height = Some(target_height.max(0.0));
        }
        self.core.set_position(offset_x, offset_y);
    }

    /// Why `child`, taken out of the arena at `child_key`, must be placed
    /// again at `placement`; `None` when its whole subtree can keep its
    /// placement. The child's own dirty flags count, so layout setters
    /// applied just before are seen.
    pub(crate) fn in_flow_placement_skip_failure(
        child: &dyn ElementTrait,
        child_key: crate::view::node_arena::NodeKey,
        arena: &crate::view::node_arena::NodeArena,
        placement: LayoutPlacement,
    ) -> Option<PlacementSkipFailureReason> {
        if arena.subtree_dirty_intersects(child_key, DirtyPassMask::PLACEMENT) {
            return Some(PlacementSkipFailureReason::DirtySubtree);
        }
        let Some(child) = child.as_any().downcast_ref::<Element>() else {
            return Some(PlacementSkipFailureReason::NonBaseElement);
        };
        if let Some(reason) = child.clean_placement_skip_self_failure(placement) {
            return Some(reason);
        }
        child.clean_placement_skip_subtree_failure(arena)
    }

    fn place_children(
        &mut self,
        viewport_width: f32,
        viewport_height: f32,
        child_percent_base_width: Option<f32>,
        child_percent_base_height: Option<f32>,
        child_available_width: f32,
        child_available_height: f32,
        child_inner_width: f32,
        child_inner_height: f32,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        // The solver has measured these rows at their real width. Account
        // for rows outside the mounted interval before placing or hit testing.
        if let Some(window) = &self.scroll.window
            && let Some((y, extent)) = window.measure_rows(
                child_inner_width,
                child_inner_height,
                self.scroll.requested_offset.y,
                self.children.iter().map(|&key| {
                    arena.get(key).map_or(0., |node| node.element.measured_size().1)
                }),
            )
        {
            self.scroll.make_mut().requested_offset.y = y;
            if let Some(extent) = extent {
                self.layout_state.content_size.height = extent;
                self.clamp_scroll_offset(arena.device_scale());
            }
        }
        let placed_offset = self.scroll.offset;
        self.place_children_at_current_scroll_offset(
            viewport_width,
            viewport_height,
            child_percent_base_width,
            child_percent_base_height,
            child_available_width,
            child_available_height,
            child_inner_width,
            child_inner_height,
            arena,
        );
        profile_layout_place_time(LayoutPlaceTiming::ClampScroll, || {
            self.clamp_scroll_offset(arena.device_scale());
        });
        if placed_offset.x != self.scroll.offset.x || placed_offset.y != self.scroll.offset.y {
            // Content extent is known only after placement. If resize/content
            // removal clamps the offset, the children keep their positions,
            // but the interest they were culled against moved: place them
            // again against it in this same pass. Children whose culling it
            // leaves alone take it without placing. Profiling includes both
            // attempts: UpdateContentSize and RecomputeHitTest run again
            // here; ClampScroll runs only once.
            self.place_children_at_current_scroll_offset(
                viewport_width,
                viewport_height,
                child_percent_base_width,
                child_percent_base_height,
                child_available_width,
                child_available_height,
                child_inner_width,
                child_inner_height,
                arena,
            );
        }
    }

    /// Whether [`Self::finish_place_without_children`] can stand in for
    /// placing the children.
    pub(super) fn has_no_children_to_place(&self) -> bool {
        self.children.is_empty()
            && self.features.custom_layout.is_none()
            && self.scroll.window.is_none()
    }

    /// What placing the children leaves behind when there are none.
    pub(super) fn finish_place_without_children(&mut self, arena: &NodeArena) {
        // Nothing was handed down. Children that come later compare with that.
        self.last_child_clip = None;
        self.last_child_paint_cull_rect = None;
        self.update_content_size_from_children(arena, &[]);
        self.recompute_absolute_descendant_for_hit_test(arena);
        self.clamp_scroll_offset(arena.device_scale());
    }

    fn place_children_at_current_scroll_offset(
        &mut self,
        viewport_width: f32,
        viewport_height: f32,
        child_percent_base_width: Option<f32>,
        child_percent_base_height: Option<f32>,
        child_available_width: f32,
        child_available_height: f32,
        child_inner_width: f32,
        child_inner_height: f32,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        let absolute_mask = self.compute_children_absolute_mask(arena);
        let child_clip = self.current_child_clip();
        self.last_child_clip = Some(child_clip);
        self.push_hit_test_clip_scope(child_clip);
        let child_paint_cull = self.child_paint_cull_rect();
        self.last_child_paint_cull_rect = Some(child_paint_cull);
        self.push_child_clip_scope(child_paint_cull);
        self.push_children_scroll_scope();
        // Inline is NOT an axis layout here: its children are placed by the
        // inline IFC install (`run_inline_ifc_root_after_place`), not the
        // flex/flow solver, and the positioned ones after them
        // (`place_positioned_children_of_lines`). Routing inline through
        // `place_flex_children` would place every inline child twice (old
        // solver + IFC) — the S1 regression. This must mirror the measure
        // side, which already excludes Inline.
        let is_axis_layout = matches!(
            self.computed_style.layout,
            Layout::Flex { .. } | Layout::Flow { .. }
        );
        if self.features.custom_layout.is_some() {
            profile_layout_place_time(LayoutPlaceTiming::PlaceLayoutCustom, || {
                self.place_custom_children(
                    child_inner_width,
                    child_inner_height,
                    child_available_width,
                    child_available_height,
                    viewport_width,
                    viewport_height,
                    child_percent_base_width,
                    child_percent_base_height,
                    &absolute_mask,
                    arena,
                );
            });
        } else if is_axis_layout {
            let layout_timing = match self.computed_style.layout {
                Layout::Inline => LayoutPlaceTiming::PlaceLayoutInline,
                Layout::Flex { .. } => LayoutPlaceTiming::PlaceLayoutFlex,
                Layout::Flow { .. } => LayoutPlaceTiming::PlaceLayoutFlow,
            };
            profile_layout_place_time(LayoutPlaceTiming::PlaceFlexChildren, || {
                profile_layout_place_time(layout_timing, || {
                    self.place_flex_children(
                        child_inner_width,
                        child_inner_height,
                        child_available_width,
                        child_available_height,
                        viewport_width,
                        viewport_height,
                        child_percent_base_width,
                        child_percent_base_height,
                        child_clip.rect,
                        &absolute_mask,
                        arena,
                    );
                });
            });
        }
        profile_layout_place_time(LayoutPlaceTiming::UpdateContentSize, || {
            self.update_content_size_from_children(arena, &absolute_mask);
            if let Some(extent) = self.scroll.window.as_ref().and_then(|w| w.extent()) {
                self.layout_state.content_size.height = extent;
            }
        });
        if !self.has_children_in_lines() {
            self.note_placed_children(arena);
        }
        self.pop_children_scroll_scope();
        self.pop_child_clip_scope();
        self.pop_hit_test_clip_scope();
    }

    /// Keeps what hit tests and scrolling need to know about the children,
    /// once all of them are placed.
    fn note_placed_children(&mut self, arena: &NodeArena) {
        profile_layout_place_time(LayoutPlaceTiming::RecomputeHitTest, || {
            self.recompute_absolute_descendant_for_hit_test(arena);
        });
        self.note_child_order(arena);
    }

    /// Whether the children in the flow go into lines, after
    /// [`Self::place_children`].
    pub(super) fn has_children_in_lines(&self) -> bool {
        self.computed_style.layout == Layout::Inline && self.features.custom_layout.is_none()
    }

    /// Places the positioned children of an element whose other children are
    /// in lines, once those are placed: they may be the anchors.
    pub(super) fn place_positioned_children_of_lines(
        &mut self,
        available: Size,
        percent_base: [Option<f32>; 2],
        viewport: [f32; 2],
        arena: &mut NodeArena,
    ) {
        let absolute_mask = self.compute_children_absolute_mask(arena);
        if absolute_mask.contains(&true) {
            self.push_hit_test_clip_scope(self.current_child_clip());
            self.push_child_clip_scope(self.child_paint_cull_rect());
            self.push_children_scroll_scope();
            let origin = self.layout_state.layout_flow_inner_position;
            let (position, flow) = (
                self.layout_state.layout_position,
                self.layout_state.layout_flow_position,
            );
            let placement = LayoutPlacement {
                parent_x: origin.x,
                parent_y: origin.y,
                visual_offset_x: position.x - flow.x,
                visual_offset_y: position.y - flow.y,
                available_width: available.width,
                available_height: available.height,
                viewport_width: viewport[0],
                viewport_height: viewport[1],
                percent_base_width: percent_base[0],
                percent_base_height: percent_base[1],
            };
            profile_layout_place_time(LayoutPlaceTiming::AbsoluteChildPlace, || {
                for (index, is_absolute) in absolute_mask.into_iter().enumerate() {
                    if !is_absolute {
                        continue;
                    }
                    with_layout_place_profile(|profile| {
                        profile.child_place_calls += 1;
                        profile.absolute_child_place_calls += 1;
                    });
                    place_child(arena, self.children[index], placement);
                }
            });
            self.pop_children_scroll_scope();
            self.pop_child_clip_scope();
            self.pop_hit_test_clip_scope();
        }
        self.note_placed_children(arena);
    }

    fn place_flex_children(
        &mut self,
        child_inner_width: f32,
        child_inner_height: f32,
        child_available_width: f32,
        child_available_height: f32,
        viewport_width: f32,
        viewport_height: f32,
        child_percent_base_width: Option<f32>,
        child_percent_base_height: Option<f32>,
        child_parent_hit_test_clip: Rect,
        absolute_mask: &[bool],
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        if self.children.is_empty() {
            return;
        }

        let is_row = matches!(
            self.computed_style.layout_axis_direction(),
            FlowDirection::Row
        );
        let main_limit = if is_row {
            child_inner_width
        } else {
            child_inner_height
        };
        let cross_limit = if is_row {
            child_inner_height
        } else {
            child_inner_width
        };
        let gap = resolve_box_length(
            self.box_lengths().gap,
            viewport_width,
            viewport_height,
        );
        let origin_x = self.layout_state.layout_flow_inner_position.x;
        let origin_y = self.layout_state.layout_flow_inner_position.y;
        let visual_offset_x =
            self.layout_state.layout_position.x - self.layout_state.layout_flow_position.x;
        let visual_offset_y =
            self.layout_state.layout_position.y - self.layout_state.layout_flow_position.y;

        if self.flex_info.is_none() {
            let is_real_flex = matches!(self.computed_style.layout, Layout::Flex { .. });
            let solver_wrap =
                !is_real_flex && matches!(self.computed_style.layout_flow_wrap(), FlowWrap::Wrap);
            self.flex_info = Some(Box::new(
                crate::view::layout::flex_solver::compute_flex_info(
                    crate::view::layout::flex_solver::FlexSolverInputs {
                        layout_kind: self.computed_style.layout,
                        children: &self.children,
                        absolute_mask: &absolute_mask,
                        sizes: &[],
                        cut: &[],
                        is_row,
                        is_real_flex,
                        wrap: solver_wrap,
                        gap,
                        main_limit,
                        main_min: 0.0,
                        child_available_width,
                        child_available_height,
                        viewport_width,
                        viewport_height,
                        child_percent_base_width,
                        child_percent_base_height,
                    },
                    arena,
                ),
            ));
        }
        let info = self
            .flex_info
            .as_ref()
            .expect("axis layout must retain a flex plan after measure or fallback solve");

        crate::view::layout::place::place_axis_children(
            crate::view::layout::place::PlaceAxisChildrenInputs {
                layout: self.computed_style.layout,
                children: &self.children,
                flex_info: info,
                is_row,
                gap,
                main_limit,
                cross_limit,
                origin_x,
                origin_y,
                main_offset: self.scroll.window.as_ref().map_or(0., |w| w.leading()),
                visual_offset_x,
                visual_offset_y,
                child_available_width,
                child_available_height,
                child_parent_hit_test_clip: Some(child_parent_hit_test_clip),
                viewport_width,
                viewport_height,
                child_percent_base_width,
                child_percent_base_height,
                align: self.computed_style.layout_axis_align(),
                justify_content: self.computed_style.layout_axis_justify_content(),
                cross_size: self.computed_style.layout_axis_cross_size(),
            },
            arena,
        );

        crate::view::layout::place::place_absolute_children(
            crate::view::layout::place::PlaceAbsoluteChildrenInputs {
                children: &self.children,
                absolute_mask,
                origin_x,
                origin_y,
                visual_offset_x,
                visual_offset_y,
                child_available_width,
                child_available_height,
                viewport_width,
                viewport_height,
                child_percent_base_width,
                child_percent_base_height,
            },
            arena,
        );
    }

    /// Places the in-flow children through the custom layout policy, then
    /// the absolutely positioned ones as the axis layouts do.
    fn place_custom_children(
        &mut self,
        child_inner_width: f32,
        child_inner_height: f32,
        child_available_width: f32,
        child_available_height: f32,
        viewport_width: f32,
        viewport_height: f32,
        child_percent_base_width: Option<f32>,
        child_percent_base_height: Option<f32>,
        absolute_mask: &[bool],
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        let Some(layout) = self.features.custom_layout.clone() else {
            return;
        };
        let origin_x = self.layout_state.layout_flow_inner_position.x;
        let origin_y = self.layout_state.layout_flow_inner_position.y;
        let visual_offset_x =
            self.layout_state.layout_position.x - self.layout_state.layout_flow_position.x;
        let visual_offset_y =
            self.layout_state.layout_position.y - self.layout_state.layout_flow_position.y;
        let in_flow = self.in_flow_children(absolute_mask);
        let (width_is_definite, height_is_definite) =
            self.last_layout_proposal.map_or((false, false), |last| {
                self.custom_layout_definite_axes(last)
            });
        // Measures first only when no measure has left a cache, as the axis
        // layouts solve again without a retained plan.
        let space = crate::view::layout::LayoutSpace::new(
            child_available_width,
            child_available_height,
            width_is_definite,
            height_is_definite,
            crate::view::layout::Size::new(viewport_width, viewport_height),
            child_percent_base_width,
            child_percent_base_height,
        );
        let mut cache = self.features.make_mut().custom_layout_cache.take();
        crate::view::layout::policy::place_children(
            &layout,
            &mut cache,
            arena,
            &in_flow,
            space,
            crate::view::layout::Size::new(child_inner_width, child_inner_height),
            LayoutPlacement {
                parent_x: origin_x,
                parent_y: origin_y,
                visual_offset_x,
                visual_offset_y,
                available_width: child_available_width,
                available_height: child_available_height,
                viewport_width,
                viewport_height,
                percent_base_width: child_percent_base_width,
                percent_base_height: child_percent_base_height,
            },
        );
        self.features.make_mut().custom_layout_cache = cache;

        crate::view::layout::place::place_absolute_children(
            crate::view::layout::place::PlaceAbsoluteChildrenInputs {
                children: &self.children,
                absolute_mask,
                origin_x,
                origin_y,
                visual_offset_x,
                visual_offset_y,
                child_available_width,
                child_available_height,
                viewport_width,
                viewport_height,
                child_percent_base_width,
                child_percent_base_height,
            },
            arena,
        );
    }

    /// The children a custom layout policy sees: all but the absolutely
    /// positioned ones, in order.
    fn in_flow_children(&self, absolute_mask: &[bool]) -> Vec<crate::view::node_arena::NodeKey> {
        self.children
            .iter()
            .zip(absolute_mask)
            .filter(|(_, absolute)| !**absolute)
            .map(|(key, _)| *key)
            .collect()
    }

    pub(crate) fn scrolls_along(&self, is_row: bool) -> bool {
        match self.scroll_direction {
            ScrollDirection::None => false,
            ScrollDirection::Horizontal => is_row,
            ScrollDirection::Vertical => !is_row,
            ScrollDirection::Both => true,
        }
    }

    pub(crate) fn has_children_to_measure(&self) -> bool {
        !self.children.is_empty()
    }

    /// Whether a flex container in here, sized by its content, fits its
    /// children into the height this is offered.
    pub(crate) fn fits_its_height(&self, arena: &crate::view::node_arena::NodeArena) -> bool {
        if self.scrolls_along(false)
            || !matches!(self.computed_style.height, SizeValue::Auto)
            || self.children.is_empty()
        {
            return false;
        }
        if self.features.custom_layout.is_some() {
            return true;
        }
        let is_column = self.computed_style.layout_axis_direction() == FlowDirection::Column;
        let (is_flex, wraps) = match self.computed_style.layout {
            Layout::Flex { .. } => (true, false),
            Layout::Flow { .. } => (
                false,
                matches!(self.computed_style.layout_flow_wrap(), FlowWrap::Wrap),
            ),
            _ => (false, false),
        };
        if is_column && wraps {
            return true;
        }
        self.children.iter().any(|&key| {
            let Some(child) = arena.get(key) else {
                return false;
            };
            if is_flex && is_column {
                let props = child.element.flex_props();
                if props.grow > 0.0 || props.main_size(false) != SizeValue::Auto {
                    return true;
                }
            }
            match child.element.as_any().downcast_ref::<Element>() {
                Some(child) => {
                    is_flex && is_column && child.scrolls_along(false)
                        || child.fits_its_height(arena)
                }
                // Other hosts do not say what they read.
                None => !child.element.as_any().is::<Text>(),
            }
        })
    }

    /// Whether this container's content width and height are fixed rather
    /// than derived from its content: an explicit size on an axis that does
    /// not scroll.
    fn custom_layout_definite_axes(&self, proposal: LayoutProposal) -> (bool, bool) {
        let scrolls_x = matches!(
            self.scroll_direction,
            ScrollDirection::Horizontal | ScrollDirection::Both
        );
        let scrolls_y = matches!(
            self.scroll_direction,
            ScrollDirection::Vertical | ScrollDirection::Both
        );
        (
            !scrolls_x && self.layout_width(&proposal) != SizeValue::Auto,
            !scrolls_y && self.layout_height(&proposal) != SizeValue::Auto,
        )
    }
}

/// Recursively verify a node's subtree can skip re-placement. `Element`
/// children contribute their own anchor/absolute/runtime/clip checks;
/// non-Element nodes (Text/Image/Svg/TextArea family) contribute no
/// blockers of their own — their declared placement-eligibility metadata
/// is transparent — so the walk passes through them into any Element
/// descendant. The caller has already verified the whole subtree is
/// PLACEMENT-clean, so per-node dirty re-checks are only kept on the
/// Element path for parity with the cached metadata.
fn clean_placement_skip_node_failure(
    arena: &crate::view::node_arena::NodeArena,
    key: crate::view::node_arena::NodeKey,
) -> Option<PlacementSkipFailureReason> {
    let Some(node) = arena.get(key) else {
        return Some(PlacementSkipFailureReason::NonBaseElement);
    };
    if let Some(child) = node.element.as_any().downcast_ref::<Element>() {
        if child.features.anchor_name.is_some() {
            return Some(PlacementSkipFailureReason::AnchorName);
        }
        if child.computed_style.position.anchor_ref().is_some() {
            return Some(PlacementSkipFailureReason::AnchorRef);
        }
        if child.is_absolute_positioned_for_hit_test() {
            return Some(PlacementSkipFailureReason::AbsoluteDescendant);
        }
        if child.has_absolute_descendant_for_hit_test {
            return Some(PlacementSkipFailureReason::AbsoluteDescendant);
        }
        if child.active_layout_transition_runtime_state() {
            return Some(PlacementSkipFailureReason::RuntimeState);
        }
        if child.dirty_flags.intersects(DirtyPassMask::PLACEMENT) {
            return Some(PlacementSkipFailureReason::PlacementDirtySelf);
        }
        child.clean_placement_skip_subtree_failure(arena)
    } else {
        // Non-Element node: honour the blockers it declares for itself
        // (e.g. the TextArea family blocks), then recurse into its arena
        // children so any Element descendant is still verified.
        if let Some(reason) = node
            .element
            .placement_eligibility_metadata()
            .first_blocker()
        {
            return Some(reason);
        }
        drop(node);
        for child_key in arena.children_of(key) {
            if let Some(reason) = clean_placement_skip_node_failure(arena, child_key) {
                return Some(reason);
            }
        }
        None
    }
}

fn reads_placement_context(
    metadata: crate::view::node_arena::PlacementEligibilityMetadata,
) -> bool {
    metadata.contains_anchor_name
        || metadata.contains_anchor_ref
        || metadata.contains_absolute_descendant
}

fn register_anchors_below(
    key: crate::view::node_arena::NodeKey,
    arena: &crate::view::node_arena::NodeArena,
) {
    let Some(node) = arena.get(key) else {
        return;
    };
    match node.element.as_any().downcast_ref::<Element>() {
        Some(element) => element.register_subtree_anchors(arena),
        None => {
            for &child in node.element.children() {
                register_anchors_below(child, arena);
            }
        }
    }
}

/// Whether an `AnchorParent` clip lets `child`, or something below it, out of
/// its parent.
fn lets_out_with(
    key: crate::view::node_arena::NodeKey,
    child: &dyn super::ElementTrait,
    arena: &crate::view::node_arena::NodeArena,
) -> bool {
    child.lets_out_descendant()
        || child.retained_absolute_clip_mode_witness(key, arena)
            == super::RetainedAbsoluteClipModeWitness::AnchorParentEscape
}
