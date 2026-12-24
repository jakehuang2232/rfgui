impl Element {
    pub(crate) fn post_layout_animation_is_noop(&self) -> bool {
        self.scroll.scrollbars.are_idle()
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
        let mut scrollbars = self.scroll.scrollbars;
        scrollbars.note_scroll((before.x, before.y), (requested.x, requested.y));
        set_rare!(self.scroll, scrollbars, scrollbars);
        if self.scroll_to(requested) {
            self.mark_scroll_dirty();
        }
    }

    /// The scrollport with its inner box at a point. There is a scrollbar
    /// where more content than fits lies along an axis that scrolls.
    fn scroll_port(&self, (inner_x, inner_y): (f32, f32)) -> ScrollPort {
        let Size { width, height } = self.layout_state.layout_inner_size;
        let (max_x, max_y) = self.max_scroll();
        ScrollPort {
            view: Rect {
                x: inner_x,
                y: inner_y,
                width,
                height,
            },
            content: self.layout_state.content_size,
            offset: self.scroll.offset,
            max: match self.scroll_direction {
                ScrollDirection::None => (0.0, 0.0),
                ScrollDirection::Horizontal => (max_x, 0.0),
                ScrollDirection::Vertical => (0.0, max_y),
                ScrollDirection::Both => (max_x, max_y),
            },
            device_scale: self.device_scale,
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

    /// Returns whether a scrollbar looks different at `now`.
    fn tick_scrollbar_visibility(&mut self, now: Instant) -> bool {
        let mut scrollbars = self.scroll.scrollbars;
        let changed = scrollbars.tick(&self.scroll_port((0.0, 0.0)), now);
        set_rare!(self.scroll, scrollbars, scrollbars);
        changed
    }

    /// Whether a scrollbar that shows is at a point.
    fn is_on_scrollbar(&self, local_x: f32, local_y: f32) -> bool {
        self.scroll
            .scrollbars
            .at(
                &self.scroll_port(self.local_inner_origin()),
                local_x,
                local_y,
            )
            .is_some()
    }

    fn handle_scrollbar_pointer_down(
        &mut self,
        event: &PointerDownEvent,
        control: &mut ViewportControl<'_>,
        self_key: crate::view::node_arena::NodeKey,
    ) -> bool {
        let mut scrollbars = self.scroll.scrollbars;
        let taken = scrollbars.pointer_down(
            &self.scroll_port(self.local_inner_origin()),
            self.get_scroll_offset(),
            event,
            control,
            self.core.id,
            self_key,
        );
        set_rare!(self.scroll, scrollbars, scrollbars);
        taken
    }

    fn handle_scrollbar_pointer_move(
        &mut self,
        event: &PointerMoveEvent,
        control: &mut ViewportControl<'_>,
    ) -> bool {
        let mut scrollbars = self.scroll.scrollbars;
        let to = scrollbars.pointer_move(
            &self.scroll_port(self.local_inner_origin()),
            self.get_scroll_offset(),
            event,
            control,
            self.core.id,
        );
        set_rare!(self.scroll, scrollbars, scrollbars);
        if let Some(to) = to {
            self.set_scroll_offset(to);
        }
        to.is_some()
    }

    fn handle_scrollbar_pointer_up(
        &mut self,
        event: &PointerUpEvent,
        control: &mut ViewportControl<'_>,
        self_key: crate::view::node_arena::NodeKey,
    ) -> bool {
        let mut scrollbars = self.scroll.scrollbars;
        let taken = scrollbars.pointer_up(
            &self.scroll_port(self.local_inner_origin()),
            event,
            control,
            self_key,
        );
        set_rare!(self.scroll, scrollbars, scrollbars);
        taken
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
