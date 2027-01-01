fn record_refreshed_layout_gate_child_candidates(
    children: &[crate::view::node_arena::NodeKey],
    arena: &crate::view::node_arena::NodeArena,
    mask: DirtyFlags,
    phase: LayoutGateCandidatePhase,
) -> bool {
    // The gate reads the cached subtree dirty aggregates refreshed once
    // per pass at the roots (viewport render.rs / test_support). A full
    // per-child subtree refresh here made every traversal O(n × depth):
    // each node was re-aggregated once per ancestor. Mid-pass dirty
    // changes only clear bits in this pass's mask or add bits outside it
    // (PAINT/RUNTIME), so a stale cache is conservatively dirty — it can
    // trigger a redundant place, never skip a required one.
    record_layout_gate_child_candidates(children, arena, mask, phase)
}

fn measure_inline_ifc_root_child(
    child_key: crate::view::node_arena::NodeKey,
    constraints: LayoutConstraints,
    arena: &mut crate::view::node_arena::NodeArena,
) {
    arena.with_element_taken(child_key, |child, arena| {
        if child.as_any().is::<Text>() {
            child.clear_local_dirty_flags(DirtyPassMask::LAYOUT);
            return;
        }

        child.measure(constraints, arena);
    });
}

fn measure_inline_ifc_root_children(
    children: &[crate::view::node_arena::NodeKey],
    absolute_mask: &[bool],
    constraints: LayoutConstraints,
    arena: &mut crate::view::node_arena::NodeArena,
) {
    for (child_index, child_key) in children.iter().copied().enumerate() {
        if absolute_mask.get(child_index).copied().unwrap_or(false) {
            arena.with_element_taken(child_key, |child, arena| {
                child.measure(constraints, arena);
            });
            continue;
        }

        measure_inline_ifc_root_child(child_key, constraints, arena);
    }
}

impl From<LayoutConstraints> for LayoutProposal {
    fn from(constraints: LayoutConstraints) -> Self {
        Self {
            width: constraints.max_width,
            height: constraints.max_height,
            viewport_width: constraints.viewport_width,
            viewport_height: constraints.viewport_height,
            percent_base_width: constraints.percent_base_width,
            percent_base_height: constraints.percent_base_height,
            given: GivenAxes::default(),
        }
    }
}

impl From<(LayoutConstraints, GivenAxes)> for LayoutProposal {
    fn from((constraints, given): (LayoutConstraints, GivenAxes)) -> Self {
        Self {
            given,
            ..constraints.into()
        }
    }
}

impl Element {
    /// The viewport has refreshed subtree dirty aggregates before this read.
    /// This is the native early-return contract, before taking mutable access.
    pub(crate) fn measure_is_noop(
        &self,
        proposal: impl Into<LayoutProposal>,
        arena: &NodeArena,
    ) -> bool {
        self.layout_assigned_width.is_none()
            && self.layout_assigned_height.is_none()
            && self.can_reuse_measure_output(proposal, arena)
    }

    pub(crate) fn clear_measure_assignment(&mut self) {
        self.reusable_measure_assignment = None;
        with_layout_place_profile(|p| {
            p.assignment_clears += usize::from(
                self.layout_assigned_width.is_some() || self.layout_assigned_height.is_some(),
            )
        });
        self.layout_assigned_width = None;
        self.layout_assigned_height = None;
    }

    /// Caller has proved `can_reuse_measure_output` for the current proposal
    /// and subtree. Retain only assignment provenance, never dirty validity.
    pub(crate) fn clear_reusable_measure_assignment(&mut self) {
        let previous = self.reusable_measure_assignment.or_else(|| {
            (self.last_layout_placement.is_some()
                && !self.active_layout_transition_runtime_state()
                && !self
                    .dirty_flags
                    .intersects(DirtyPassMask::LAYOUT.union(DirtyPassMask::PLACEMENT)))
            .then_some([self.layout_assigned_width, self.layout_assigned_height])
        });
        self.clear_measure_assignment();
        self.reusable_measure_assignment = previous;
    }

    /// Restore bookkeeping, not geometry. Normal setters, placement, IFC and
    /// paint gates still run. A removed cross-axis assignment is a mismatch.
    pub(crate) fn restore_reusable_axis_assignment(
        &mut self,
        is_row: bool,
        main: f32,
        cross: f32,
        stretch: bool,
    ) {
        let Some(previous) = self.reusable_measure_assignment.take() else {
            return;
        };
        if self.layout_dirty
            || self.active_layout_transition_runtime_state()
            || self
                .dirty_flags
                .intersects(DirtyPassMask::LAYOUT.union(DirtyPassMask::PLACEMENT))
        {
            return;
        }
        let mut next = [self.layout_assigned_width, self.layout_assigned_height];
        next[usize::from(!is_row)] = Some(main.max(0.0));
        if stretch && self.flex_props().allows_cross_stretch(is_row) {
            next[usize::from(is_row)] = Some(cross.max(0.0));
        }
        self.restore_reusable_assignment_exactly(previous, next);
    }

    /// [`Self::restore_reusable_axis_assignment`] for a layout that assigns
    /// both dimensions itself, as a custom layout policy does.
    pub(crate) fn restore_reusable_assignment(&mut self, next: [Option<f32>; 2]) {
        let Some(previous) = self.reusable_measure_assignment.take() else {
            return;
        };
        if self.layout_dirty
            || self.active_layout_transition_runtime_state()
            || self
                .dirty_flags
                .intersects(DirtyPassMask::LAYOUT.union(DirtyPassMask::PLACEMENT))
        {
            return;
        }
        self.restore_reusable_assignment_exactly(previous, next.map(|v| v.map(|v| v.max(0.0))));
    }

    /// For a layout that leaves this element at its measured size. An
    /// assignment cleared by measure-output reuse is then a removal, not
    /// bookkeeping: when the placed size no longer matches, placement is
    /// dirty so a clean-subtree skip cannot keep the stale size.
    pub(crate) fn release_reusable_assignment(&mut self) {
        self.reusable_measure_assignment = None;
        let (width, height) = self.current_layout_target_size();
        let placed = self.layout_state.layout_size;
        if !approx_eq(placed.width, width) || !approx_eq(placed.height, height) {
            self.mark_place_dirty();
        }
    }

    fn restore_reusable_assignment_exactly(
        &mut self,
        previous: [Option<f32>; 2],
        next: [Option<f32>; 2],
    ) {
        if previous.map(|v| v.map(f32::to_bits)) != next.map(|v| v.map(f32::to_bits)) {
            return;
        }
        self.layout_assigned_width = next[0];
        self.layout_assigned_height = next[1];
        with_layout_place_profile(|p| p.assignment_restores += 1);
    }

    /// Whether measuring this at `constraints` would leave everything as it
    /// is, but for the assignment `measure` resets first. Axis layout assigns
    /// dimensions again during placement.
    ///
    /// For an `Element` of the tree. One inside another host is measured
    /// whenever its constraints differ: the host may read any of them, and
    /// change this element by what it read.
    pub(crate) fn can_reuse_measure_output(
        &self,
        proposal: impl Into<LayoutProposal>,
        arena: &NodeArena,
    ) -> bool {
        !self.measure_unsettled
            && self
                .last_layout_proposal
                .is_some_and(|last| self.measures_alike(last, proposal.into()))
            && self.subtree_is_measured(arena)
    }

    /// Whether `a` and `b` differ only in what measuring this element does
    /// not read, given its style. Children, custom layouts included, get
    /// constraints made from what it does read, so theirs are the same too.
    ///
    /// Has to name everything `measure` reads of a proposal.
    fn measures_alike(&self, a: LayoutProposal, b: LayoutProposal) -> bool {
        if a == b {
            return true;
        }
        if a.viewport_width != b.viewport_width
            || a.viewport_height != b.viewport_height
            || a.given != b.given
            || self.has_width_layout_transition()
            || self.has_height_layout_transition()
            || self.active_layout_transition_runtime_state()
        {
            return false;
        }
        let style = &self.computed_style;
        let is_relative = |sizes: [SizeValue; 3]| {
            sizes.into_iter().any(|size| match size {
                SizeValue::Length(length) => length.needs_percent_base(),
                SizeValue::Auto => false,
            })
        };
        let auto_width = self.layout_width(&a) == SizeValue::Auto;
        let auto_height = self.layout_height(&a) == SizeValue::Auto;
        (a.width == b.width || !(auto_width || a.given.width))
            && (a.height == b.height || !(auto_height || a.given.height))
            && (a.percent_base_width == b.percent_base_width
                || !(auto_width || is_relative([style.width, style.min_width, style.max_width])))
            && (a.percent_base_height == b.percent_base_height
                || !(auto_height && self.intrinsic_size_is_percent_base
                    || is_relative([style.height, style.min_height, style.max_height])))
    }

    /// Whether nothing below changed since this was measured last. The dirty
    /// aggregates are those of the start of the pass, so they still name what
    /// this pass has measured since.
    fn subtree_is_measured(&self, arena: &NodeArena) -> bool {
        !self.layout_dirty
            && (self.was_measured_in(arena.measure_run.pass())
                || !arena.any_dirty(&self.children, DirtyPassMask::LAYOUT))
    }

    fn was_measured_in(&self, pass: Option<std::num::NonZeroU32>) -> bool {
        pass.is_some() && self.measured.map(|measured| measured.pass) == pass
    }

    /// The size this takes at `constraints`, if it was measured there before
    /// and nothing changed since.
    pub(crate) fn remembered_measured_size(
        &self,
        proposal: impl Into<LayoutProposal>,
        arena: &NodeArena,
    ) -> Option<(f32, f32)> {
        let measured = self.measured?;
        if !self.subtree_is_measured(arena) || self.active_layout_transition_runtime_state() {
            return None;
        }
        let proposal = proposal.into();
        let size = if self
            .last_layout_proposal
            .is_some_and(|last| self.measures_alike(last, proposal))
        {
            measured
        } else {
            std::iter::successors(self.measured_before.as_deref(), |before| {
                before.older.as_deref()
            })
            .find(|before| self.measures_alike(before.proposal, proposal))?
            .size
        };
        Some((size.width, size.height))
    }

    /// Makes room for a new measurement: the last one joins the earlier ones,
    /// unless the subtree changed since it was made.
    fn retire_measured_size(&mut self, proposal: LayoutProposal, arena: &NodeArena) {
        if !self.subtree_is_measured(arena) {
            self.measured_before = None;
            return;
        }
        let Some((last, size)) = self.last_layout_proposal.zip(self.measured) else {
            return;
        };
        if last == proposal {
            return;
        }
        // With the last one, enough for two flex containers around this: each
        // measures at two sizes for every one it is measured at.
        const KEPT: usize = 3;
        let mut kept = 0;
        let mut link = &mut self.measured_before;
        while let Some(mut before) = link.take() {
            if before.proposal == proposal || kept + 1 == KEPT {
                *link = before.older.take();
            } else {
                kept += 1;
                link = &mut link.insert(before).older;
            }
        }
        self.measured_before = Some(Box::new(MeasuredBefore {
            proposal: last,
            size,
            older: self.measured_before.take(),
        }));
    }

    /// A size that moves over time is not one the constraints decide.
    fn note_measured_size(&mut self, pass: std::num::NonZeroU32) {
        let (width, height) = self.measured_size();
        self.measured = (!self.has_width_layout_transition()
            && !self.has_height_layout_transition()
            && !self.active_layout_transition_runtime_state())
        .then_some(MeasuredSize {
            width,
            height,
            pass,
        });
        if self.measured.is_none() {
            self.measured_before = None;
        }
    }

    pub(crate) fn place_is_noop(&self, placement: LayoutPlacement, arena: &NodeArena) -> bool {
        let mask = DirtyPassMask::PLACEMENT;
        !self.dirty_flags.intersects(mask)
            && !arena.any_dirty(&self.children, mask)
            && !self.inline_ifc_layout_call_site_dirty_gate(arena, placement)
            && self.last_layout_placement == Some(placement)
            && self.parent_clip_matches_current_placement(placement)
            && self.paint_cull_matches_current_scope()
            && (self.children.is_empty()
                || (self.child_clip_matches_last_place()
                    && self.child_paint_cull_matches_last_place()))
    }

    /// Whether that is a new size, which the children have to be measured in.
    fn adopt_inset_size(&mut self, size: [Option<f32>; 2]) -> bool {
        if self.features.inset_size == size {
            return false;
        }
        self.features.make_mut().inset_size = size;
        self.layout_dirty = true;
        true
    }

    /// Takes the size between opposite insets while measuring, where the
    /// anchor is the parent and its size is known. Otherwise placing finds
    /// it, see [`Self::settle_inset_size`].
    fn expect_inset_size(&mut self, proposal: LayoutProposal) {
        let anchor = if self.computed_style.position.anchor_ref().is_none() {
            [proposal.percent_base_width, proposal.percent_base_height]
        } else {
            [None; 2]
        };
        self.adopt_inset_size(self.inset_size(anchor, proposal));
    }

    /// Takes the size between opposite insets now that the anchor is placed,
    /// and measures again if it was measured in another.
    fn settle_inset_size(
        &mut self,
        proposal: LayoutProposal,
        parent_origin: [f32; 2],
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        if !self.has_inset_size() && self.features.inset_size == [None; 2] {
            return;
        }
        // Only its size counts here, not what it clips to.
        let clip = Rect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        let anchor = self.positioning_anchor(proposal, parent_origin, clip);
        let size = self.inset_size([Some(anchor.width), Some(anchor.height)], proposal);
        if self.adopt_inset_size(size)
            && let Some(measured) = self.last_layout_proposal
        {
            self.measure_in(measured, arena);
        }
    }

    pub(crate) fn measure_as(
        &mut self,
        proposal: LayoutProposal,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        self.expect_inset_size(proposal);
        self.measure_in(proposal, arena);
    }

    /// The proposal with the width the content may take under `max_width`. An
    /// absolutely positioned element takes no room in its parent, so there
    /// `max_width` alone limits it, and nothing does without one.
    fn within_max_width(&self, mut proposal: LayoutProposal) -> LayoutProposal {
        if self.layout_width(&proposal) != SizeValue::Auto {
            return proposal;
        }
        let limit = self.max_width_limit(&proposal);
        proposal.width = match self.computed_style.position.mode() {
            PositionMode::Absolute => limit.unwrap_or(crate::view::layout::SCROLL_EXPANDED_LIMIT),
            PositionMode::Static => limit.unwrap_or(f32::INFINITY).min(proposal.width),
        };
        proposal
    }

    /// Measures this at `proposal`, in the size its insets are known to leave.
    fn measure_in(
        &mut self,
        proposal: LayoutProposal,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        let _profile = layout_profile_scope(LayoutPlaceTiming::MeasureBody);
        crate::ui::work_profile::count(|p| p.measure_calls += 1);
        self.clear_measure_assignment();

        // Read the pre-computed per-frame cache instead of walking the
        // entire subtree per child. The cache is refreshed by
        // `NodeArena::refresh_subtree_dirty_cache` at the top of each
        // layout pass (see `viewport/render.rs::run_layout_pass`).
        let child_layout_dirty = record_refreshed_layout_gate_child_candidates(
            &self.children,
            arena,
            DirtyPassMask::LAYOUT,
            LayoutGateCandidatePhase::Measure,
        );
        if !self.measure_unsettled
            && self.last_layout_proposal == Some(proposal)
            && self.subtree_is_measured(arena)
        {
            return;
        }
        self.retire_measured_size(proposal, arena);

        with_layout_place_profile(|p| {
            if self.layout_dirty {
                p.measure_ran_self_dirty += 1;
            } else if child_layout_dirty {
                p.measure_ran_child_dirty += 1;
            } else {
                p.measure_ran_proposal_changed += 1;
                if let Some(old) = self.last_layout_proposal {
                    if old.width != proposal.width || old.height != proposal.height {
                        p.proposal_changed_size += 1;
                    }
                    if old.viewport_width != proposal.viewport_width
                        || old.viewport_height != proposal.viewport_height
                    {
                        p.proposal_changed_viewport += 1;
                    }
                    if old.percent_base_width != proposal.percent_base_width
                        || old.percent_base_height != proposal.percent_base_height
                    {
                        p.proposal_changed_percent_base += 1;
                    }
                } else {
                    p.proposal_changed_first += 1;
                }
            }
        });

        let outer_run = arena.measure_run;
        // A policy may read more of a child than its size, a baseline for
        // one, and that takes settled geometry.
        arena.measure_run.trying &= self.features.custom_layout.is_none();
        arena.measure_run.unsettled = false;

        // From here on, the room the style leaves of what was proposed.
        let proposed = proposal;
        let proposal = self.within_max_width(proposed);
        self.measure_self(proposal);
        self.apply_size_constraints(proposal, false);

        // We should always measure children because they might be Auto or use Percent units
        // that depend on our inner size.
        let is_axis_layout = matches!(
            self.computed_style.layout,
            Layout::Flex { .. } | Layout::Flow { .. }
        );
        if self.features.custom_layout.is_some() {
            self.measure_custom_children(proposal, arena);
        } else if is_axis_layout {
            self.measure_flex_children(proposal, arena);
        } else {
            let insets = resolve_layout_insets(
                self.box_lengths().border_widths,
                self.box_lengths().padding,
                proposal.viewport_width,
                proposal.viewport_height,
            );

            let sizes = self.resolve_layout_sizes(proposal);
            let layout_w = sizes.target.width;
            let layout_h = sizes.target.height;
            let measure_w = if self.layout_width(&proposal) == SizeValue::Auto {
                proposal.width.max(0.0)
            } else {
                layout_w
            };
            let measure_h = if self.layout_height(&proposal) == SizeValue::Auto
                && self.height_is_known(proposal)
            {
                proposal.height.max(0.0)
            } else {
                layout_h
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

            let child_constraints = LayoutConstraints {
                max_width: child_available_width,
                max_height: child_available_height,
                viewport_width: proposal.viewport_width,
                viewport_height: proposal.viewport_height,
                percent_base_width: child_percent_base_width,
                percent_base_height: child_percent_base_height,
            };
            if !self.inline_ifc_owned_by_root {
                let absolute_mask = self.compute_children_absolute_mask(arena);
                measure_inline_ifc_root_children(
                    &self.children,
                    &absolute_mask,
                    child_constraints,
                    arena,
                );
            } else {
                let child_keys: Vec<crate::view::node_arena::NodeKey> = self.children.clone();
                for child_key in child_keys {
                    crate::view::layout::measure::measure_child_if_needed(
                        arena,
                        child_key,
                        child_constraints,
                    );
                }
            }

            if self.layout_width(&proposal) == SizeValue::Auto
                || self.layout_height(&proposal) == SizeValue::Auto
            {
                let mask = self.compute_children_absolute_mask(arena);
                self.update_size_from_measured_children(arena, &mask, proposal);
            }

            // Inline IFC root: the shaped line stack, not the per-child
            // union, is the auto size of this box. An empty stack too: the
            // union holds Text children the IFC never measures, which still
            // carry their constructed size.
            if !self.inline_ifc_owned_by_root {
                if let Some((content_w, content_h)) = self.measure_inline_ifc_root_content_size(
                    arena,
                    inner_w,
                    proposal.viewport_width,
                    proposal.viewport_height,
                ) {
                    self.layout_state.content_size = Size {
                        width: content_w,
                        height: content_h,
                    };
                    if self.layout_width(&proposal) == SizeValue::Auto {
                        self.core.set_width(content_w + insets.horizontal());
                    }
                    if self.layout_height(&proposal) == SizeValue::Auto {
                        self.core.set_height(content_h + insets.vertical());
                    }
                }
            }
        }
        self.apply_size_constraints(proposal, true);

        self.last_layout_proposal = Some(proposed);
        self.layout_dirty = false;
        self.dirty_flags = self.dirty_flags.without(DirtyPassMask::LAYOUT);
        self.measure_unsettled = arena.measure_run.unsettled;
        self.note_measured_size(arena.measure_run.number());
        arena.measure_run = outer_run;
        arena.measure_run.unsettled |= self.measure_unsettled;
    }
}

impl Layoutable for Element {
    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        self.measure_as(constraints.into(), arena);
    }

    fn place(
        &mut self,
        placement: LayoutPlacement,
        arena: &mut crate::view::node_arena::NodeArena,
    ) {
        let _profile = layout_profile_scope(LayoutPlaceTiming::PlaceBody);
        self.reusable_measure_assignment = None;
        self.place_change = Some(NodeChange::Mutation);
        crate::ui::work_profile::count(|p| p.place_calls += 1);
        // O(1) cache read per child; see refresh_subtree_dirty_cache.
        let placement_dirty_mask = DirtyPassMask::PLACEMENT;
        let child_placement_dirty = record_refreshed_layout_gate_child_candidates(
            &self.children,
            arena,
            placement_dirty_mask,
            LayoutGateCandidatePhase::Placement,
        );
        let inline_ifc_layout_call_site_dirty =
            self.inline_ifc_layout_call_site_dirty_gate(arena, placement);
        // Scrolling above, or a clip above changing, leaves the placement as
        // it was; only a subtree that places anchors or positioned boxes
        // against that context has to place again.
        let scroll_chain = self.current_scroll_chain();
        let scroll_chain_moved =
            std::mem::replace(&mut self.last_scroll_chain, scroll_chain) != scroll_chain;
        let is_in_moved_context = self.is_in_moved_context();
        let context_moved = (scroll_chain_moved
            || is_in_moved_context
            || !self.inherited_clip_matches_current_placement(placement)
            || (!self.children.is_empty() && !self.child_clip_matches_last_place()))
            && self.subtree_reads_placement_context(arena)
            || self.hangs_from_a_moved_anchor(arena);
        // A new scroll offset of its own moves none of the children, which
        // sit at their scroll-zero positions. Only the interest handed to
        // them and boxes placed against the scroll can change.
        let scrolled_only = std::mem::take(&mut self.place_dirty_by_scroll_only)
            && self.dirty_flags.intersects(placement_dirty_mask);
        if scrolled_only && !child_placement_dirty && !inline_ifc_layout_call_site_dirty {
            // The content extent is the last place's.
            self.clamp_scroll_offset(arena.device_scale());
        }
        if (!self.dirty_flags.intersects(placement_dirty_mask)
            || (scrolled_only && !self.children_read_placement_context(arena)))
            && !child_placement_dirty
            && !inline_ifc_layout_call_site_dirty
            && !context_moved
            && self.last_layout_placement == Some(placement)
            && self.adopt_paint_cull_scope(arena)
            && (self.children.is_empty()
                || self.child_paint_cull_matches_last_place()
                || (scrolled_only && self.cull_scrolled_children(placement, arena)))
        {
            self.register_subtree_anchors(arena);
            if scrolled_only {
                self.sync_overflow(arena);
                // The offset changed, so this is not a clean place.
                with_layout_place_profile(|p| p.place_scrolled_only += 1);
                self.dirty_flags = self.dirty_flags.without(placement_dirty_mask);
                return;
            }
            with_layout_place_profile(|p| p.place_returned_clean += 1);
            self.place_change = None;
            return;
        }
        // Read before anything below writes. A new scroll offset of its own
        // was clamped above, so that place stays a mutation, as does the
        // place of a node already mutated since the last layout. Only a new
        // placement or offset moves the node, and only a dirty descendant
        // moves its children: any other place is a mutation without reading
        // the witness.
        let may_move = self.dirty_flags.intersects(placement_dirty_mask)
            || child_placement_dirty
            || self.last_layout_placement != Some(placement);
        let before = (may_move && !scrolled_only && !self.mutated_since_layout(arena))
            .then(|| self.place_witness(arena));
        with_layout_place_profile(|p| {
            p.place_self_dirty += usize::from(self.dirty_flags.intersects(placement_dirty_mask));
            p.place_descendant_dirty += usize::from(child_placement_dirty);
            p.place_ifc_dirty += usize::from(inline_ifc_layout_call_site_dirty);
            p.place_input_changed += usize::from(self.last_layout_placement != Some(placement));
            p.place_clip_changed += usize::from(
                !self.parent_clip_matches_current_placement(placement)
                    || !self.paint_cull_matches_current_scope()
                    || (!self.children.is_empty()
                        && (!self.child_clip_matches_last_place()
                            || !self.child_paint_cull_matches_last_place())),
            );
        });

        self.begin_place_scope(placement);
        // What moves this element can leave some below it where they are, and
        // still move or clip what is in those.
        let has_moved_context =
            is_in_moved_context || context_moved || self.last_layout_placement != Some(placement);
        with_layout_place_profile(|profile| {
            profile.node_count += 1;
        });
        let context = placement.context();
        let proposal = LayoutProposal {
            width: context.width,
            height: context.height,
            viewport_width: context.viewport_width,
            viewport_height: context.viewport_height,
            percent_base_width: context.percent_base_width,
            percent_base_height: context.percent_base_height,
            given: GivenAxes::default(),
        };
        self.settle_inset_size(proposal, [placement.parent_x, placement.parent_y], arena);
        self.resolve_lengths_from_parent_inner(proposal);
        profile_layout_place_time(LayoutPlaceTiming::PlaceSelf, || {
            self.place_self(
                proposal,
                placement.parent_x,
                placement.parent_y,
                placement.visual_offset_x,
                placement.visual_offset_y,
            );
        });
        self.update_anchor_snapshot();
        self.resolve_corner_radii_from_self_box(proposal);
        let size = self.layout_state.layout_size;
        let [border_left, border_right, border_top, border_bottom] =
            self.border_widths_within([size.width, size.height]);
        let inset_left = border_left + self.padding.left.max(0.0);
        let inset_right = border_right + self.padding.right.max(0.0);
        let inset_top = border_top + self.padding.top.max(0.0);
        let inset_bottom = border_bottom + self.padding.bottom.max(0.0);
        self.spatial_placement_snapshot = self.spatial_placement_snapshot.map(|snapshot| {
            snapshot.with_child_reference_offset_at_scroll_zero([inset_left, inset_top])
        });
        self.layout_state.layout_flow_inner_position = Position {
            x: self.layout_state.layout_flow_position.x + inset_left,
            y: self.layout_state.layout_flow_position.y + inset_top,
        };
        self.layout_state.layout_inner_position = Position {
            x: self.layout_state.layout_position.x + inset_left,
            y: self.layout_state.layout_position.y + inset_top,
        };
        self.layout_state.layout_inner_size = Size {
            width: (self.layout_state.layout_size.width - inset_left - inset_right).max(0.0),
            height: (self.layout_state.layout_size.height - inset_top - inset_bottom).max(0.0),
        };

        if self.has_no_children_to_place() {
            self.finish_place_without_children(arena);
            // Clears what a root that had children installed.
            self.run_inline_ifc_root_after_place(arena, placement, 0.0, None);
            self.sync_moved_descendants(arena);
        } else {
            let sizes = self.resolve_layout_sizes(proposal);
            let child_layout_inner_size = Size {
                width: (sizes.axis_place_constraint.width - inset_left - inset_right).max(0.0),
                height: (sizes.axis_place_constraint.height - inset_top - inset_bottom).max(0.0),
            };

            let child_percent_base_width = if self.width_is_known(proposal) {
                Some(child_layout_inner_size.width.max(0.0))
            } else {
                None
            };
            let child_percent_base_height = if self.height_is_known(proposal) {
                Some(child_layout_inner_size.height.max(0.0))
            } else {
                None
            };
            let (child_available_width, child_available_height) = self
                .child_layout_limits_for_inner_size(
                    child_layout_inner_size.width,
                    child_layout_inner_size.height,
                );
            self.push_ancestor_anchor_scope();
            Self::set_moved_context(has_moved_context);
            let moved_cull = self.current_child_moved_cull();
            let place_children = |element: &mut Self, arena: &mut NodeArena| {
                element.place_children(
                    proposal.viewport_width,
                    proposal.viewport_height,
                    child_percent_base_width,
                    child_percent_base_height,
                    child_available_width,
                    child_available_height,
                    child_layout_inner_size.width,
                    child_layout_inner_size.height,
                    arena,
                );
            };
            profile_layout_place_time(LayoutPlaceTiming::PlaceChildren, || {
                place_children(self, arena);
            });
            let positioned = self.has_children_in_lines().then(|| {
                self.positioned_placement_of_lines(
                    Size {
                        width: child_available_width,
                        height: child_available_height,
                    },
                    [child_percent_base_width, child_percent_base_height],
                    [proposal.viewport_width, proposal.viewport_height],
                )
            });
            let has_placed_positioned =
                profile_layout_place_time(LayoutPlaceTiming::InlineIfcRootInstall, || {
                    self.run_inline_ifc_root_after_place(
                        arena,
                        placement,
                        child_layout_inner_size.width,
                        positioned,
                    )
                });
            let place_positioned = |element: &mut Self, arena: &mut NodeArena, is_placed: bool| {
                if let Some(positioned) = positioned {
                    if !is_placed {
                        element.place_positioned_children_of_lines(positioned, arena);
                    }
                    element.note_placed_children(arena);
                }
            };
            place_positioned(self, arena, has_placed_positioned);
            if self.has_children_in_lines() {
                let placed_offset = self.scroll.offset;
                profile_layout_place_time(LayoutPlaceTiming::ClampScroll, || {
                    self.clamp_scroll_offset(arena.device_scale());
                });
                if placed_offset.x != self.scroll.offset.x
                    || placed_offset.y != self.scroll.offset.y
                {
                    // As in `place_children`: the interest moved with the
                    // offset, and the children were culled against the last.
                    place_children(self, arena);
                    let is_placed = self.replace_inline_ifc_install(arena, placement, positioned);
                    place_positioned(self, arena, is_placed);
                }
            }
            self.sync_moved_descendants(arena);
            if self.has_moved_descendant
                && !rect_approx_eq(moved_cull, self.current_child_moved_cull())
            {
                // The extent of the content, and with it whether this element
                // scrolls, is certain only now. The rest is clean.
                place_children(self, arena);
                place_positioned(self, arena, false);
                self.sync_moved_descendants(arena);
            }
            self.sync_overflow(arena);
            self.pop_ancestor_anchor_scope();
            Self::set_moved_context(is_in_moved_context);
        }
        self.end_place_scope();
        self.last_layout_placement = Some(placement);
        self.dirty_flags = self.dirty_flags.without(DirtyPassMask::PLACEMENT);
        self.place_change = Some(match before {
            Some(before) => self.place_change_since(&before, arena),
            None => NodeChange::Mutation,
        });
    }

    fn measured_size(&self) -> (f32, f32) {
        let size = self.current_parent_measure_size();
        (size.width, size.height)
    }

    fn layout_target_size(&self) -> (f32, f32) {
        self.current_layout_target_size()
    }

    fn set_layout_width(&mut self, width: f32) {
        let width = width.max(0.0);
        if self.layout_assigned_width != Some(width) {
            with_layout_place_profile(|p| {
                p.assignment_dirty_calls += 1;
                // Observation only: equal placed size is not a reuse proof
                // for transitions, percentage constraints, or inline packages.
                p.assignment_dirty_same_placed_size +=
                    usize::from(self.layout_state.layout_size.width.to_bits() == width.to_bits());
                p.assignment_dirty_previously_clean += usize::from(
                    !self
                        .dirty_flags
                        .intersects(DirtyPassMask::PLACEMENT.union(DirtyPassMask::PAINT)),
                );
            });
            self.layout_assigned_width = Some(width);
            self.mark_place_dirty();
        }
    }

    fn set_layout_height(&mut self, height: f32) {
        let height = height.max(0.0);
        if self.layout_assigned_height != Some(height) {
            with_layout_place_profile(|p| {
                p.assignment_dirty_calls += 1;
                // Observation only: equal placed size is not a reuse proof
                // for transitions, percentage constraints, or inline packages.
                p.assignment_dirty_same_placed_size +=
                    usize::from(self.layout_state.layout_size.height.to_bits() == height.to_bits());
                p.assignment_dirty_previously_clean += usize::from(
                    !self
                        .dirty_flags
                        .intersects(DirtyPassMask::PLACEMENT.union(DirtyPassMask::PAINT)),
                );
            });
            self.layout_assigned_height = Some(height);
            self.mark_place_dirty();
        }
    }

    fn cross_alignment_size(
        &self,
        is_row: bool,
        stretched_cross: Option<f32>,
        _arena: &crate::view::node_arena::NodeArena,
    ) -> f32 {
        let rendered_cross = if is_row {
            self.layout_state.layout_size.height.max(0.0)
        } else {
            self.layout_state.layout_size.width.max(0.0)
        };
        let (measured_w, measured_h) = self.measured_size();
        let measured_cross = if is_row { measured_h } else { measured_w }.max(0.0);
        let target_cross = if is_row {
            self.layout_assigned_height
        } else {
            self.layout_assigned_width
        };
        let has_cross_transition = self.computed_style.transition.as_slice().iter().any(|t| {
            if is_row {
                matches!(
                    t.property,
                    TransitionProperty::All | TransitionProperty::Height
                )
            } else {
                matches!(
                    t.property,
                    TransitionProperty::All | TransitionProperty::Width
                )
            }
        });
        let transition_active = if is_row {
            self.layout_transition.override_height.is_some()
        } else {
            self.layout_transition.override_width.is_some()
        };
        let transition_will_start = has_cross_transition
            && target_cross.is_some_and(|target| !approx_eq(target.max(0.0), rendered_cross));
        if transition_active || transition_will_start {
            rendered_cross
        } else {
            stretched_cross.unwrap_or(target_cross.unwrap_or(measured_cross))
        }
    }

    fn flex_props(&self) -> crate::view::base_component::FlexProps {
        let (measured_w, measured_h) = self.measured_size();
        crate::view::base_component::FlexProps {
            grow: self.computed_style.flex_grow,
            shrink: self.computed_style.flex_shrink,
            basis: self.computed_style.flex_basis,
            width: self.computed_style.width,
            height: self.computed_style.height,
            min_width: self.computed_style.min_width,
            min_height: self.computed_style.min_height,
            max_width: self.computed_style.max_width,
            max_height: self.computed_style.max_height,
            has_explicit_min_width: self
                .authored_style
                .get(crate::style::PropertyId::MinWidth)
                .is_some(),
            has_explicit_min_height: self
                .authored_style
                .get(crate::style::PropertyId::MinHeight)
                .is_some(),
            allows_cross_stretch_when_row: self.computed_style.height == SizeValue::Auto,
            allows_cross_stretch_when_col: self.computed_style.width == SizeValue::Auto,
            intrinsic_width: Some(measured_w),
            intrinsic_height: Some(measured_h),
            intrinsic_feeds_auto_min: true,
            intrinsic_feeds_auto_base: false,
        }
    }

    fn inline_relative_position(&self) -> (f32, f32) {
        (self.core.position.x, self.core.position.y)
    }

    fn rebase_inline_atomic_spatial_reference(&mut self, offset: [f32; 2]) {
        self.spatial_placement_snapshot = self
            .spatial_placement_snapshot
            .map(|snapshot| snapshot.with_reference_offset(offset));
    }

    fn set_layout_offset(&mut self, x: f32, y: f32) {
        if (self.core.position.x - x).abs() > f32::EPSILON
            || (self.core.position.y - y).abs() > f32::EPSILON
        {
            self.core.set_position(x, y);
            self.mark_place_dirty();
        }
    }
}
