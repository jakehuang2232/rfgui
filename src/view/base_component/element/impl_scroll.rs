impl Element {
    pub(crate) fn post_layout_animation_is_noop(&self) -> bool {
        self.scroll.scrollbars == [ScrollbarVisibility::HIDDEN; 2]
            && self.scroll.scrollbar_drag.is_none()
    }

    /// The axis of the scrollbar that was being dragged.
    fn end_scrollbar_drag(&mut self) -> Option<ScrollbarAxis> {
        let axis = self.scroll.scrollbar_drag.map(|drag| drag.axis);
        set_rare!(self.scroll, scrollbar_drag, None);
        axis
    }

    fn note_scrollbar_use(&mut self, axis: ScrollbarAxis) {
        self.scroll.make_mut().scrollbars[axis as usize].note_use();
    }

    /// Whether the scrollbar of `axis` stays up without being used again.
    fn holds_scrollbar(&self, axis: ScrollbarAxis) -> bool {
        self.scroll
            .scrollbar_drag
            .is_some_and(|drag| drag.axis == axis)
            || self.scroll.pointed_scrollbar == Some(axis)
    }

    fn max_scroll(&self) -> (f32, f32) {
        let overflow = |content: f32, inner: f32| {
            let overflow = content - inner;
            if overflow > LAYOUT_FIT_TOLERANCE {
                overflow
            } else {
                0.0
            }
        };
        let content = self.layout_state.content_size;
        let inner = self.layout_state.layout_inner_size;
        (
            overflow(content.width, inner.width),
            overflow(content.height, inner.height),
        )
    }

    /// The largest scroll offset on each axis.
    fn scroll_limits(&self) -> (f32, f32) {
        (
            (self.layout_state.content_size.width - self.layout_state.layout_inner_size.width)
                .max(0.0),
            (self.layout_state.content_size.height - self.layout_state.layout_inner_size.height)
                .max(0.0),
        )
    }

    /// Asks to scroll to `requested`. What is drawn and hit tested moves by
    /// whole device pixels, so the scrolled content keeps the raster phase
    /// it was drawn at and its raster is reused. Returns whether that drawn
    /// offset changed.
    fn scroll_to(&mut self, requested: Position) -> bool {
        set_rare!(self.scroll, requested_offset, requested);
        let (max_x, max_y) = self.scroll_limits();
        let mut aligned = Position {
            x: align_to_device_pixel(requested.x, self.device_scale).clamp(0.0, max_x),
            y: align_to_device_pixel(requested.y, self.device_scale).clamp(0.0, max_y),
        };
        if let Some(window) = &self.scroll.window {
            // A cold mount restores the requested offset before it has a size.
            if self.layout_state.layout_inner_size.height > 0. {
                aligned.y = window.resolve(aligned.y, max_y);
            }
        }
        let moved = !approx_eq(aligned.x, self.scroll.offset.x)
            || !approx_eq(aligned.y, self.scroll.offset.y);
        set_rare!(self.scroll, offset, aligned);
        moved
    }

    /// Scrolls on behalf of the user or the app, which brings up the
    /// scrollbars of the axes it moves along.
    fn scroll_visibly_to(&mut self, requested: Position) {
        let before = self.scroll.requested_offset;
        if !approx_eq(before.x, requested.x) {
            self.note_scrollbar_use(ScrollbarAxis::Horizontal);
        }
        if !approx_eq(before.y, requested.y) {
            self.note_scrollbar_use(ScrollbarAxis::Vertical);
        }
        if self.scroll_to(requested) {
            self.mark_scroll_dirty();
        }
    }

    /// Whether there is more content along `axis` than fits, and scrolling
    /// that way is on.
    fn has_scrollbar(&self, axis: ScrollbarAxis) -> bool {
        let (max_x, max_y) = self.max_scroll();
        match (axis, self.scroll_direction) {
            (ScrollbarAxis::Horizontal, ScrollDirection::Horizontal | ScrollDirection::Both) => {
                max_x > 0.0
            }
            (ScrollbarAxis::Vertical, ScrollDirection::Vertical | ScrollDirection::Both) => {
                max_y > 0.0
            }
            _ => false,
        }
    }

    fn local_inner_origin(&self) -> (f32, f32) {
        (
            self.layout_state.layout_inner_position.x - self.layout_state.layout_position.x,
            self.layout_state.layout_inner_position.y - self.layout_state.layout_position.y,
        )
    }

    /// Whether the scrollbars are drawn light, for a dark interface.
    pub(crate) fn has_light_scrollbar(&self) -> bool {
        match self.computed_style.scrollbar_theme {
            ScrollbarTheme::Light => false,
            ScrollbarTheme::Dark => true,
            ScrollbarTheme::Auto => {
                if self.sets_text_cascade_property(crate::style::PropertyId::Color) {
                    crate::view::renderer_adapter::is_light(self.computed_style.color)
                } else {
                    self.inherited_style.has_light_text
                }
            }
        }
    }

    fn scrollbar_look(&self, axis: ScrollbarAxis) -> ScrollbarLook {
        self.scroll.scrollbars[axis as usize].look()
    }

    /// Returns whether a scrollbar looks different at `now`.
    fn tick_scrollbar_visibility(&mut self, now: Instant) -> bool {
        let pointed = self.scroll.pointed_scrollbar;
        if pointed.is_some_and(|axis| !self.has_scrollbar(axis)) {
            set_rare!(self.scroll, pointed_scrollbar, None);
        }
        let before = self.scroll.scrollbars;
        let after = ScrollbarAxis::BOTH.map(|axis| {
            if self.has_scrollbar(axis) {
                before[axis as usize].at(now, self.holds_scrollbar(axis))
            } else {
                ScrollbarVisibility::HIDDEN
            }
        });
        set_rare!(self.scroll, scrollbars, after);
        std::iter::zip(before, after).any(|(before, after)| !before.looks_like(&after))
    }

    fn scrollbar_geometry(&self, inner_x: f32, inner_y: f32) -> ScrollbarGeometry {
        let mut geometry = ScrollbarGeometry::default();
        let can_scroll_x = self.has_scrollbar(ScrollbarAxis::Horizontal);
        let can_scroll_y = self.has_scrollbar(ScrollbarAxis::Vertical);

        if can_scroll_y {
            if let Some((track, thumb)) = canonical_vertical_scrollbar_geometry(
                Rect {
                    x: inner_x,
                    y: inner_y,
                    width: self.layout_state.layout_inner_size.width,
                    height: self.layout_state.layout_inner_size.height,
                },
                self.layout_state.content_size.height,
                self.scroll.offset.y,
                can_scroll_x,
                self.scrollbar_look(ScrollbarAxis::Vertical),
                self.device_scale,
            ) {
                geometry.vertical_track = Some(track);
                geometry.vertical_thumb = Some(thumb);
            }
        }

        if can_scroll_x {
            if let Some((track, thumb)) = canonical_horizontal_scrollbar_geometry(
                Rect {
                    x: inner_x,
                    y: inner_y,
                    width: self.layout_state.layout_inner_size.width,
                    height: self.layout_state.layout_inner_size.height,
                },
                self.layout_state.content_size.width,
                self.scroll.offset.x,
                can_scroll_y,
                self.scrollbar_look(ScrollbarAxis::Horizontal),
                self.device_scale,
            ) {
                geometry.horizontal_track = Some(track);
                geometry.horizontal_thumb = Some(thumb);
            }
        }

        geometry
    }

    fn update_scroll_from_drag(
        &mut self,
        axis: ScrollbarAxis,
        mouse_local_x: f32,
        mouse_local_y: f32,
        grab_offset: f32,
    ) -> bool {
        let Some(next_scroll) =
            self.scroll_value_from_drag(axis, mouse_local_x, mouse_local_y, grab_offset)
        else {
            return false;
        };
        let mut requested = self.scroll.requested_offset;
        let current_scroll = match axis {
            ScrollbarAxis::Vertical => &mut requested.y,
            ScrollbarAxis::Horizontal => &mut requested.x,
        };
        let changed = !approx_eq(next_scroll, *current_scroll);
        *current_scroll = next_scroll;
        self.scroll_visibly_to(requested);
        changed
    }

    fn scroll_value_from_drag(
        &self,
        axis: ScrollbarAxis,
        mouse_local_x: f32,
        mouse_local_y: f32,
        grab_offset: f32,
    ) -> Option<f32> {
        let (inner_x, inner_y) = self.local_inner_origin();
        let geometry = self.scrollbar_geometry(inner_x, inner_y);
        let (track, thumb) = match axis {
            ScrollbarAxis::Vertical => (geometry.vertical_track, geometry.vertical_thumb),
            ScrollbarAxis::Horizontal => (geometry.horizontal_track, geometry.horizontal_thumb),
        };
        let (Some(track), Some(thumb)) = (track, thumb) else {
            return None;
        };
        let (mouse_axis, track_axis, track_len, thumb_len, max_scroll) = match axis {
            ScrollbarAxis::Vertical => (
                mouse_local_y,
                track.y,
                track.height,
                thumb.height,
                self.max_scroll().1,
            ),
            ScrollbarAxis::Horizontal => (
                mouse_local_x,
                track.x,
                track.width,
                thumb.width,
                self.max_scroll().0,
            ),
        };
        if track_len <= 0.0 || max_scroll <= 0.0 {
            return None;
        }
        let travel = (track_len - thumb_len).max(0.0);
        if travel <= 0.0 {
            return None;
        }
        let thumb_start = (mouse_axis - grab_offset).clamp(track_axis, track_axis + travel);
        let ratio = ((thumb_start - track_axis) / travel).clamp(0.0, 1.0);
        Some(ratio * max_scroll)
    }

    /// The axis of the scrollbar at a point. One that does not show is not
    /// there: what is behind it gets the pointer.
    fn scrollbar_at(&self, local_x: f32, local_y: f32) -> Option<ScrollbarAxis> {
        let (inner_x, inner_y) = self.local_inner_origin();
        let Size { width, height } = self.layout_state.layout_inner_size;
        let (x, y) = (local_x - inner_x, local_y - inner_y);
        if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
            return None;
        }
        [
            (ScrollbarAxis::Vertical, width - x),
            (ScrollbarAxis::Horizontal, height - y),
        ]
        .into_iter()
        .find(|&(axis, from_edge)| {
            from_edge <= SCROLLBAR_HIT_THICKNESS
                && self.scrollbar_look(axis).opacity > 0.0
                && self.has_scrollbar(axis)
        })
        .map(|(axis, _)| axis)
    }

    fn handle_scrollbar_pointer_down(
        &mut self,
        event: &PointerDownEvent,
        control: &mut ViewportControl<'_>,
        self_key: crate::view::node_arena::NodeKey,
    ) -> bool {
        if event.pointer.button != Some(UiPointerButton::Left) {
            return false;
        }
        let (local_x, local_y) = (event.pointer.local_x, event.pointer.local_y);
        let Some(axis) = self.scrollbar_at(local_x, local_y) else {
            return false;
        };
        let (inner_x, inner_y) = self.local_inner_origin();
        let geometry = self.scrollbar_geometry(inner_x, inner_y);
        let offset = self.scroll.requested_offset;
        let (thumb, scroll_axis, from) = match axis {
            ScrollbarAxis::Vertical => (geometry.vertical_thumb, ScrollAxis::Y, offset.y),
            ScrollbarAxis::Horizontal => (geometry.horizontal_thumb, ScrollAxis::X, offset.x),
        };
        let Some(thumb) = thumb else {
            return false;
        };
        let (at, thumb_start, thumb_length) = match axis {
            ScrollbarAxis::Vertical => (local_y, thumb.y, thumb.height),
            ScrollbarAxis::Horizontal => (local_x, thumb.x, thumb.width),
        };
        let is_on_thumb = (thumb_start..thumb_start + thumb_length).contains(&at);
        let grab_offset = if is_on_thumb {
            at - thumb_start
        } else {
            // The thumb comes to the pointer, middle first.
            thumb_length * 0.5
        };
        if is_on_thumb {
            control.cancel_scroll_track(self.core.id, scroll_axis);
        } else if let Some(to) = self.scroll_value_from_drag(axis, local_x, local_y, grab_offset) {
            let _ = control.start_scroll_track(self.core.id, scroll_axis, from, to);
        }
        set_rare!(
            self.scroll,
            scrollbar_drag,
            Some(ScrollbarDragState {
                axis,
                grab_offset,
                reanchor_on_first_move: !is_on_thumb,
            })
        );
        control.set_pointer_capture(self_key);
        self.note_scrollbar_use(axis);
        true
    }

    fn handle_scrollbar_pointer_move(
        &mut self,
        event: &PointerMoveEvent,
        control: &mut ViewportControl<'_>,
    ) -> bool {
        if let Some(drag) = self.scroll.scrollbar_drag {
            let mut drag = drag;
            match drag.axis {
                ScrollbarAxis::Vertical => control.cancel_scroll_track(self.core.id, ScrollAxis::Y),
                ScrollbarAxis::Horizontal => {
                    control.cancel_scroll_track(self.core.id, ScrollAxis::X)
                }
            }
            if drag.reanchor_on_first_move {
                let (inner_x, inner_y) = self.local_inner_origin();
                let geometry = self.scrollbar_geometry(inner_x, inner_y);
                drag.grab_offset = match drag.axis {
                    ScrollbarAxis::Vertical => geometry
                        .vertical_thumb
                        .map(|thumb| (event.pointer.local_y - thumb.y).clamp(0.0, thumb.height))
                        .unwrap_or(drag.grab_offset),
                    ScrollbarAxis::Horizontal => geometry
                        .horizontal_thumb
                        .map(|thumb| (event.pointer.local_x - thumb.x).clamp(0.0, thumb.width))
                        .unwrap_or(drag.grab_offset),
                };
                drag.reanchor_on_first_move = false;
                set_rare!(self.scroll, scrollbar_drag, Some(drag));
            }
            let changed = self.update_scroll_from_drag(
                drag.axis,
                event.pointer.local_x,
                event.pointer.local_y,
                drag.grab_offset,
            );
            if changed {
                control.request_redraw();
            }
            return true;
        }
        if self.point_at_scrollbar(self.scrollbar_at(event.pointer.local_x, event.pointer.local_y))
        {
            control.request_redraw();
        }
        false
    }

    pub(crate) fn is_scrollbar_pointed_at(&self) -> bool {
        self.scroll.pointed_scrollbar.is_some()
    }

    /// The pointer is on the scrollbar of `axis`, which holds it up, or on
    /// none. Returns whether that is news.
    fn point_at_scrollbar(&mut self, axis: Option<ScrollbarAxis>) -> bool {
        let before = self.scroll.pointed_scrollbar;
        if before == axis {
            return false;
        }
        for axis in before.into_iter().chain(axis) {
            self.note_scrollbar_use(axis);
        }
        set_rare!(self.scroll, pointed_scrollbar, axis);
        true
    }

    fn handle_scrollbar_pointer_up(
        &mut self,
        event: &PointerUpEvent,
        control: &mut ViewportControl<'_>,
        self_key: crate::view::node_arena::NodeKey,
    ) -> bool {
        if event.pointer.button != Some(UiPointerButton::Left) {
            return false;
        }
        let hit = self.scrollbar_at(event.pointer.local_x, event.pointer.local_y);
        if let Some(axis) = self.end_scrollbar_drag() {
            control.release_pointer_capture(self_key);
            self.note_scrollbar_use(axis);
            self.point_at_scrollbar(hit);
            return true;
        }
        hit.is_some()
    }

    pub fn on_pointer_down<F>(&mut self, handler: F)
    where
        F: FnMut(&mut PointerDownEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .pointer_down
            .push(Box::new(handler));
    }

    pub fn on_pointer_up<F>(&mut self, handler: F)
    where
        F: FnMut(&mut PointerUpEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .pointer_up
            .push(Box::new(handler));
    }

    pub fn on_pointer_move<F>(&mut self, handler: F)
    where
        F: FnMut(&mut PointerMoveEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .pointer_move
            .push(Box::new(handler));
    }

    pub fn on_pointer_enter<F>(&mut self, handler: F)
    where
        F: FnMut(&mut PointerEnterEvent) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .pointer_enter
            .push(Box::new(handler));
    }

    pub fn on_pointer_leave<F>(&mut self, handler: F)
    where
        F: FnMut(&mut PointerLeaveEvent) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .pointer_leave
            .push(Box::new(handler));
    }

    pub fn on_click<F>(&mut self, handler: F)
    where
        F: FnMut(&mut ClickEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .click
            .push(Box::new(handler));
    }

    pub fn on_context_menu<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::ContextMenuEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .context_menu
            .push(Box::new(handler));
    }

    pub fn on_wheel<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::WheelEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .wheel
            .push(Box::new(handler));
    }

    pub fn on_key_down<F>(&mut self, handler: F)
    where
        F: FnMut(&mut KeyDownEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .key_down
            .push(Box::new(handler));
    }

    pub fn on_key_up<F>(&mut self, handler: F)
    where
        F: FnMut(&mut KeyUpEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .key_up
            .push(Box::new(handler));
    }

    pub fn on_focus<F>(&mut self, handler: F)
    where
        F: FnMut(&mut FocusEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .focus
            .push(Box::new(handler));
    }

    pub fn on_blur<F>(&mut self, handler: F)
    where
        F: FnMut(&mut BlurEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .blur
            .push(Box::new(handler));
    }

    pub fn on_ime_commit<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::ImeCommitEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .ime_commit
            .push(Box::new(handler));
    }

    pub fn on_ime_enabled<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::ImeEnabledEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .ime_enabled
            .push(Box::new(handler));
    }

    pub fn on_ime_disabled<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::ImeDisabledEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .ime_disabled
            .push(Box::new(handler));
    }

    pub fn on_drag_start<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::DragStartEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .drag_start
            .push(Box::new(handler));
    }

    pub fn on_drag_over<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::DragOverEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .drag_over
            .push(Box::new(handler));
    }

    pub fn on_drag_leave<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::DragLeaveEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .drag_leave
            .push(Box::new(handler));
    }

    pub fn on_drop<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::DropEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .drop
            .push(Box::new(handler));
    }

    pub fn on_drag_end<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::DragEndEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .drag_end
            .push(Box::new(handler));
    }

    pub fn on_copy<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::CopyEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .copy
            .push(Box::new(handler));
    }

    pub fn on_cut<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::CutEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .cut
            .push(Box::new(handler));
    }

    pub fn on_paste<F>(&mut self, handler: F)
    where
        F: FnMut(&mut crate::ui::PasteEvent, &mut ViewportControl<'_>) + 'static,
    {
        self.event_handlers
            .get_or_insert_with(Default::default)
            .paste
            .push(Box::new(handler));
    }

    /// Clear the per-event handler list matching a canonical RSX prop
    /// name (`on_pointer_down`, `on_click`, …). Returns `true` if the
    /// prop name maps to a known event bucket (even if that bucket was
    /// already empty); `false` if the prop name isn't an event handler
    /// prop.
    ///
    /// M4 #4 uses this to make `fiber_work` incremental updates safe:
    /// the cold convert path calls `on_*` setters which *push* into the
    /// Vec, so an incremental re-convert without a prior clear would
    /// duplicate handlers. Now the fiber_work dispatch path calls
    /// `clear_rsx_event_handler` then re-assigns, yielding replace
    /// semantics (RSX authors one handler per event per element).
    pub fn clear_rsx_event_handler(&mut self, prop: &str) -> bool {
        let Some(handlers) = self.event_handlers.as_deref_mut() else {
            // No handlers allocated yet — still return true for
            // recognised prop names so the caller can treat "cleared"
            // and "never installed" uniformly.
            return matches!(
                prop,
                "on_pointer_down"
                    | "on_pointer_up"
                    | "on_pointer_move"
                    | "on_pointer_enter"
                    | "on_pointer_leave"
                    | "on_click"
                    | "on_context_menu"
                    | "on_wheel"
                    | "on_key_down"
                    | "on_key_up"
                    | "on_focus"
                    | "on_blur"
                    | "on_ime_commit"
                    | "on_ime_enabled"
                    | "on_ime_disabled"
                    | "on_drag_start"
                    | "on_drag_over"
                    | "on_drag_leave"
                    | "on_drop"
                    | "on_drag_end"
                    | "on_copy"
                    | "on_cut"
                    | "on_paste"
            );
        };
        match prop {
            "on_pointer_down" => handlers.pointer_down.clear(),
            "on_pointer_up" => handlers.pointer_up.clear(),
            "on_pointer_move" => handlers.pointer_move.clear(),
            "on_pointer_enter" => handlers.pointer_enter.clear(),
            "on_pointer_leave" => handlers.pointer_leave.clear(),
            "on_click" => handlers.click.clear(),
            "on_context_menu" => handlers.context_menu.clear(),
            "on_wheel" => handlers.wheel.clear(),
            "on_key_down" => handlers.key_down.clear(),
            "on_key_up" => handlers.key_up.clear(),
            "on_focus" => handlers.focus.clear(),
            "on_blur" => handlers.blur.clear(),
            "on_ime_commit" => handlers.ime_commit.clear(),
            "on_ime_enabled" => handlers.ime_enabled.clear(),
            "on_ime_disabled" => handlers.ime_disabled.clear(),
            "on_drag_start" => handlers.drag_start.clear(),
            "on_drag_over" => handlers.drag_over.clear(),
            "on_drag_leave" => handlers.drag_leave.clear(),
            "on_drop" => handlers.drop.clear(),
            "on_drag_end" => handlers.drag_end.clear(),
            "on_copy" => handlers.copy.clear(),
            "on_cut" => handlers.cut.clear(),
            "on_paste" => handlers.paste.clear(),
            _ => return false,
        }
        true
    }

    /// Test helper: count handlers registered for a given RSX event
    /// prop. Returns `0` for unknown names and when no handlers have
    /// been allocated. Used by M4 #4 tests to assert the incremental
    /// replace semantics (len stays 1, not N) across re-renders.
    #[cfg(test)]
    pub(crate) fn rsx_event_handler_count(&self, prop: &str) -> usize {
        let Some(handlers) = self.event_handlers.as_deref() else {
            return 0;
        };
        match prop {
            "on_pointer_down" => handlers.pointer_down.len(),
            "on_pointer_up" => handlers.pointer_up.len(),
            "on_pointer_move" => handlers.pointer_move.len(),
            "on_pointer_enter" => handlers.pointer_enter.len(),
            "on_pointer_leave" => handlers.pointer_leave.len(),
            "on_click" => handlers.click.len(),
            "on_context_menu" => handlers.context_menu.len(),
            "on_wheel" => handlers.wheel.len(),
            "on_key_down" => handlers.key_down.len(),
            "on_key_up" => handlers.key_up.len(),
            "on_focus" => handlers.focus.len(),
            "on_blur" => handlers.blur.len(),
            "on_ime_commit" => handlers.ime_commit.len(),
            "on_ime_enabled" => handlers.ime_enabled.len(),
            "on_ime_disabled" => handlers.ime_disabled.len(),
            "on_drag_start" => handlers.drag_start.len(),
            "on_drag_over" => handlers.drag_over.len(),
            "on_drag_leave" => handlers.drag_leave.len(),
            "on_drop" => handlers.drop.len(),
            "on_drag_end" => handlers.drag_end.len(),
            "on_copy" => handlers.copy.len(),
            "on_cut" => handlers.cut.len(),
            "on_paste" => handlers.paste.len(),
            _ => 0,
        }
    }

    pub fn stable_id(&self) -> u64 {
        self.core.id
    }

    /// Where children are laid out from, at their scroll-zero positions.
    pub(crate) fn child_layout_origin(&self) -> (f32, f32) {
        (
            self.layout_state.layout_flow_inner_position.x,
            self.layout_state.layout_flow_inner_position.y,
        )
    }

    pub(crate) fn layout_flow_origin(&self) -> (f32, f32) {
        (
            self.layout_state.layout_flow_position.x,
            self.layout_state.layout_flow_position.y,
        )
    }

    /// Replace the child-key list wholesale. Returns the previous keys so
    /// the caller can remove the corresponding nodes from the arena.
    pub(crate) fn replace_children(
        &mut self,
        arena: &crate::view::node_arena::NodeArena,
        children: Vec<crate::view::node_arena::NodeKey>,
    ) -> Vec<crate::view::node_arena::NodeKey> {
        self.has_absolute_descendant_for_hit_test = false;
        for child in &children {
            if let Some(child_node) = arena.get(*child) {
                if let Some(element) = child_node.element.as_any().downcast_ref::<Element>() {
                    self.has_absolute_descendant_for_hit_test |= element
                        .is_absolute_positioned_for_hit_test()
                        || element.has_absolute_descendant_for_hit_test;
                }
            }
        }
        set_rare!(self.features, hit_test_children, None);
        self.mark_layout_dirty();
        std::mem::replace(&mut self.children, children)
    }

    pub(crate) fn has_absolute_descendant_for_hit_test(&self) -> bool {
        self.has_absolute_descendant_for_hit_test
    }

    /// Whether something below this element may show outside of it for its
    /// transform.
    pub(crate) fn shows_moved_descendant(&self) -> bool {
        self.shows_moved_descendant
    }

    pub(crate) fn is_absolute_positioned_for_hit_test(&self) -> bool {
        self.computed_style.position.mode() == PositionMode::Absolute
    }

    pub(crate) fn clip_mode_for_hit_test(&self) -> ClipMode {
        self.computed_style.position.clip_mode()
    }

    pub(crate) fn should_append_to_root_viewport_render(&self) -> bool {
        self.computed_style.position.mode() == PositionMode::Absolute
            && self.computed_style.position.clip_mode() == ClipMode::Viewport
    }
}
