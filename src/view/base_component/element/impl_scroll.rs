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
