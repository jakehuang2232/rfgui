/// Runs the handlers of one kind in the order they were registered, until one
/// of them stops the event.
macro_rules! run_handlers {
    ($element:expr, $kind:ident, $event:ident $(, $control:ident)?) => {
        for handler in $element.event_handlers.iter_mut().flat_map(|h| h.iter_mut()) {
            let ElementHandler::$kind(handler) = handler else {
                continue;
            };
            crate::ui::run_callback("an event handler", || handler($event $(, $control)?));
            if $event.meta.immediate_propagation_stopped() {
                break;
            }
        }
    };
}

impl EventTarget for Element {
    fn dispatch_pointer_down(
        &mut self,
        event: &mut PointerDownEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        self_key: crate::view::node_arena::NodeKey,
    ) {
        if self.handle_scrollbar_pointer_down(event, control, self_key) {
            event.meta.suppress_focus_change();
            event.meta.stop_propagation();
            return;
        }
        run_handlers!(self, PointerDown, event, control);
    }

    fn dispatch_pointer_up(
        &mut self,
        event: &mut PointerUpEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        self_key: crate::view::node_arena::NodeKey,
    ) {
        if self.handle_scrollbar_pointer_up(event, control, self_key) {
            event.meta.stop_propagation();
            return;
        }
        run_handlers!(self, PointerUp, event, control);
    }

    fn dispatch_pointer_move(
        &mut self,
        event: &mut PointerMoveEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        if self.handle_scrollbar_pointer_move(event, control) {
            event.meta.stop_propagation();
            return;
        }
        run_handlers!(self, PointerMove, event, control);
    }

    fn dispatch_click(
        &mut self,
        event: &mut ClickEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        if !event.is_activation()
            && self.is_on_scrollbar(event.pointer.local_x, event.pointer.local_y)
        {
            event.meta.stop_propagation();
            return;
        }
        run_handlers!(self, Click, event, control);
    }

    fn dispatch_wheel(
        &mut self,
        event: &mut crate::ui::WheelEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, Wheel, event, control);
    }

    fn dispatch_context_menu(
        &mut self,
        event: &mut crate::ui::ContextMenuEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        if self.is_on_scrollbar(event.pointer.local_x, event.pointer.local_y) {
            event.meta.stop_propagation();
            return;
        }
        run_handlers!(self, ContextMenu, event, control);
    }

    fn dispatch_key_down(
        &mut self,
        event: &mut KeyDownEvent,
        _control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, KeyDown, event, _control);
    }

    fn dispatch_key_up(
        &mut self,
        event: &mut KeyUpEvent,
        _control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, KeyUp, event, _control);
    }

    fn dispatch_focus(
        &mut self,
        event: &mut FocusEvent,
        _control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, Focus, event, _control);
    }

    fn dispatch_blur(
        &mut self,
        event: &mut BlurEvent,
        _control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, Blur, event, _control);
    }

    fn dispatch_ime_commit(
        &mut self,
        event: &mut crate::ui::ImeCommitEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, ImeCommit, event, control);
    }

    fn dispatch_ime_enabled(
        &mut self,
        event: &mut crate::ui::ImeEnabledEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, ImeEnabled, event, control);
    }

    fn dispatch_ime_disabled(
        &mut self,
        event: &mut crate::ui::ImeDisabledEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, ImeDisabled, event, control);
    }

    fn dispatch_drag_start(
        &mut self,
        event: &mut crate::ui::DragStartEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, DragStart, event, control);
    }

    fn dispatch_drag_over(
        &mut self,
        event: &mut crate::ui::DragOverEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, DragOver, event, control);
    }

    fn dispatch_drag_leave(
        &mut self,
        event: &mut crate::ui::DragLeaveEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, DragLeave, event, control);
    }

    fn dispatch_drop(
        &mut self,
        event: &mut crate::ui::DropEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, Drop, event, control);
    }

    fn dispatch_drag_end(
        &mut self,
        event: &mut crate::ui::DragEndEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, DragEnd, event, control);
    }

    fn dispatch_copy(
        &mut self,
        event: &mut crate::ui::CopyEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, Copy, event, control);
    }

    fn dispatch_cut(
        &mut self,
        event: &mut crate::ui::CutEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, Cut, event, control);
    }

    fn dispatch_paste(
        &mut self,
        event: &mut crate::ui::PasteEvent,
        control: &mut ViewportControl<'_>,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, Paste, event, control);
    }

    fn cancel_pointer_interaction(&mut self) -> bool {
        let mut scrollbars = self.scroll.scrollbars;
        let canceled = scrollbars.end_drag();
        set_rare!(self.scroll, scrollbars, scrollbars);
        canceled
    }

    fn hover_update_needed(&self, hovered: bool) -> bool {
        self.is_hovered != hovered
    }

    fn set_hovered(&mut self, hovered: bool) -> bool {
        if self.is_hovered == hovered {
            return false;
        }
        self.is_hovered = hovered;
        self.recompute_style();
        true
    }

    fn dispatch_pointer_enter(
        &mut self,
        event: &mut PointerEnterEvent,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, PointerEnter, event);
    }

    fn dispatch_pointer_leave(
        &mut self,
        event: &mut PointerLeaveEvent,
        _arena: &crate::view::node_arena::NodeArena,
        _self_key: crate::view::node_arena::NodeKey,
    ) {
        run_handlers!(self, PointerLeave, event);
    }

    fn scroll_destination(&self, from: (f32, f32), delta: (f32, f32)) -> Option<(f32, f32)> {
        let (max_x, max_y) = self.scroll_limits();
        let x = (from.0 + delta.0).clamp(0., max_x);
        let y = (from.1 + delta.1).clamp(0., max_y);
        Some(match self.scroll_direction {
            ScrollDirection::Horizontal => (x, from.1),
            ScrollDirection::Vertical => (from.0, y),
            ScrollDirection::Both => (x, y),
            ScrollDirection::None => from,
        })
    }

    fn scroll_by(&mut self, dx: f32, dy: f32) -> bool {
        if matches!(self.scroll_direction, ScrollDirection::None) {
            return false;
        }
        let (next_x, next_y) = self
            .scroll_destination(self.get_scroll_offset(), (dx, dy))
            .unwrap();
        let changed = !approx_eq(next_x, self.scroll.requested_offset.x)
            || !approx_eq(next_y, self.scroll.requested_offset.y);
        self.scroll_visibly_to(Position {
            x: next_x,
            y: next_y,
        });
        changed
    }

    fn can_scroll_by(&self, dx: f32, dy: f32) -> bool {
        let from = self.get_scroll_offset();
        let to = self.scroll_destination(from, (dx, dy)).unwrap();
        !approx_eq(to.0, from.0) || !approx_eq(to.1, from.1)
    }

    fn get_scroll_offset(&self) -> (f32, f32) {
        (
            self.scroll.requested_offset.x,
            self.scroll.requested_offset.y,
        )
    }

    fn scroll_view_size(&self) -> (f32, f32) {
        let size = self.layout_state.layout_inner_size;
        (size.width.max(0.0), size.height.max(0.0))
    }

    fn set_scroll_offset(&mut self, offset: (f32, f32)) {
        self.scroll_visibly_to(Position {
            x: offset.0,
            y: offset.1,
        });
    }

    fn is_scrollbar_pointed_at(&self) -> bool {
        self.scroll.scrollbars.is_pointed_at()
    }

    fn leave_scrollbar(&mut self) {
        let mut scrollbars = self.scroll.scrollbars;
        scrollbars.leave();
        set_rare!(self.scroll, scrollbars, scrollbars);
    }

    fn restore_scroll_offset(&mut self, offset: (f32, f32)) {
        if self.scroll_to(Position {
            x: offset.0,
            y: offset.1,
        }) {
            self.mark_scroll_dirty();
        }
    }

    fn cursor(&self) -> Cursor {
        self.computed_style.cursor
    }

    fn animation_frame_request(
        &self,
        now: Instant,
    ) -> crate::view::base_component::AnimationFrameRequest {
        self.scroll.scrollbars.next_frame(now)
    }

    fn take_style_transition_requests(&mut self) -> Vec<StyleTrackRequest> {
        self.transition_requests
            .as_mut()
            .map_or_else(Vec::new, |r| std::mem::take(&mut r.style))
    }

    fn take_animation_requests(&mut self) -> Vec<crate::transition::AnimationRequest> {
        self.transition_requests
            .as_mut()
            .map_or_else(Vec::new, |r| std::mem::take(&mut r.animation))
    }

    fn take_layout_transition_requests(&mut self) -> Vec<LayoutTrackRequest> {
        self.transition_requests
            .as_mut()
            .map_or_else(Vec::new, |r| std::mem::take(&mut r.layout))
    }

    fn take_visual_transition_requests(&mut self) -> Vec<VisualTrackRequest> {
        self.transition_requests
            .as_mut()
            .map_or_else(Vec::new, |r| std::mem::take(&mut r.visual))
    }
}
