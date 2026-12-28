use super::input::PointerSample;
use super::*;
use crate::view::base_component::{
    BoxModelSnapshot, DirtyPassMask, Element, ElementTrait, hit_test,
};

impl Viewport {
    pub(super) fn hit_test_pointer_target(
        arena: &crate::view::node_arena::NodeArena,
        popup_stack: &crate::view::popup_stack::PopupStack,
        root_keys: &[crate::view::node_arena::NodeKey],
        x: f32,
        y: f32,
    ) -> Option<(
        crate::view::node_arena::NodeKey,
        crate::view::node_arena::NodeKey,
    )> {
        crate::view::base_component::hit_test_pointer_target(arena, popup_stack, root_keys, x, y)
            .and_then(|target| {
                let mut key = target.target_key;
                loop {
                    let state = arena.interaction_state(key);
                    if state.interactive() {
                        return Some((target.root_key, key));
                    }
                    if !state.disabled || state.inert || !state.visible || key == target.root_key {
                        return None;
                    }
                    key = arena.input_parent(key)?;
                }
            })
    }

    #[doc(hidden)]
    pub fn dispatch_pointer_down_event(&mut self, button: PointerButton) -> bool {
        self.pointer_down(
            button,
            PointerSample {
                pressure: 0.5,
                ..Default::default()
            },
        )
    }

    fn pointer_down(&mut self, button: PointerButton, sample: PointerSample) -> bool {
        // A press while the system carries a drag means that it lost count.
        self.system_drag(crate::platform::PlatformDrag::Ended { effect: None });
        self.input_state.pointer = sample;
        let _batch = self.runtime.begin_batch();
        let Some((x, y)) = self.pointer_position_viewport() else {
            return false;
        };
        self.close_initial_focus();
        self.input_state.click_moved = false;
        self.input_state.pending_click = None;
        let buttons = self.current_ui_pointer_buttons();
        let meta = EventMeta::new(NodeId::default());
        let root_keys = self.scene.ui_root_keys.clone();
        // A blocked hit must neither click through nor act like a background
        // click that would blur the current editor.
        let hit_target = crate::view::base_component::hit_test_pointer_target(
            &self.scene.node_arena,
            &self.scene.popup_stack,
            &root_keys,
            x,
            y,
        );
        if (hit_target.is_none() && self.active_modal_node_id().is_some())
            || hit_target
                .is_some_and(|target| !self.scene.node_arena.interactive(target.target_key))
        {
            return false;
        }
        self.input_state.keyboard_press = None;
        self.input_state.menu_key = false;
        self.set_input_modality(crate::ui::InputModality::Pointer);
        let hit_target = hit_target.map(|target| (target.root_key, target.target_key));
        // `click_count` only tracks the left-button primary click stream.
        // Right-button becomes `contextmenu`, which carries no count; other
        // buttons (middle/back/forward) each count independently.
        let click_count = hit_target.map_or(1, |(_, target_key)| {
            crate::view::viewport::input::compute_click_count(
                self.input_state.last_click.filter(|prev| {
                    prev.pointer_id == sample.id && prev.pointer_type == sample.kind
                }),
                button,
                target_key,
                x,
                y,
                sample.timestamp.unwrap_or_else(crate::time::Instant::now),
            )
        });
        let event = PointerDownEvent {
            meta: meta.clone(),
            pointer: PointerEventData {
                button: Some(button),
                ..pointer_data_for_sample(sample, (x, y), self.current_key_modifiers(), buttons)
            },
            viewport: meta.viewport(),
            click_count,
        };
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        let dispatched_pointer = self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            scene.set_pressed(hit_target.map(|(_, key)| key));
            let mut event = PointerDownEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            if let Some((root_key, target_key)) = hit_target {
                if crate::view::viewport::dispatch::dispatch_pointer_down_to_target(
                    arena, root_key, target_key, &mut event, control,
                ) {
                    handled = true;
                }
            }
            event.pointer
        });
        if handled {
            // Promote the popup that absorbed the click to the top of the
            // stack so subsequent renders + hit-tests treat it as topmost.
            let target_id = event_meta.target_id();
            if let Some(sid) = crate::view::viewport::dispatch::nearest_viewport_clip_ancestor_id(
                &self.scene.node_arena,
                target_id,
            ) {
                self.scene.popup_stack.promote(sid);
            }
            self.input_state.pending_click = Some(PendingClick {
                pointer_id: sample.id,
                pointer_type: sample.kind,
                button,
                target_id,
                viewport_x: x,
                viewport_y: y,
                count: click_count,
            });
        }
        if let Some(capture_target_id) = event_meta.pointer_capture_target_id() {
            self.set_pointer_capture_node_id(Some(capture_target_id));
        }
        self.queue_listener_actions(
            event_meta.take_viewport_listener_actions(),
            crate::ui::FocusReason::Programmatic,
        );
        crate::ui::dispatch_viewport_pointer_down_hook(crate::ui::ViewportPointerDownEvent {
            meta: event_meta.snapshot(),
            pointer: dispatched_pointer,
        });
        self.run_node_commands(crate::ui::FocusReason::Programmatic);
        if !self.has_focus_request()
            && !event_meta.focus_change_suppressed()
            && !event_meta.default_prevented()
        {
            let target = hit_target.and_then(|(_, key)| self.scene.node_arena.focus_target(key));
            self.queue_focus(target, crate::ui::FocusReason::Pointer);
        }
        self.sync_focus_dispatch();
        if handled {
            self.request_redraw();
        }
        if button == PointerButton::Right
            && self.platform.context_menu_on_press()
            && let Some((_, target)) = hit_target
            && self.scene.node_arena.contains_key(target)
        {
            self.send_context_menu(target, dispatched_pointer);
        }
        if button == PointerButton::Middle
            && sample.kind != PointerType::Touch
            && !event_meta.default_prevented()
            && self.pointer_capture_node_id().is_none()
            && self.input_state.drag_state.is_none()
            && let Some((_, target)) = hit_target
        {
            self.start_autoscroll(target, (x, y));
        }
        handled
    }

    #[doc(hidden)]
    pub fn dispatch_pointer_up_event(&mut self, button: PointerButton) -> bool {
        self.pointer_up(
            button,
            PointerSample {
                pressure: 0.5,
                ..Default::default()
            },
        )
    }

    fn pointer_up(&mut self, button: PointerButton, sample: PointerSample) -> bool {
        self.input_state.pointer = sample;
        let _batch = self.runtime.begin_batch();
        let Some((x, y)) = self.pointer_position_viewport() else {
            self.input_state.pointer_capture_node_id = None;
            let root_keys = self.scene.ui_root_keys.clone();
            let changed = Self::cancel_pointer_interactions(&self.scene.node_arena, &root_keys);
            if changed {
                self.request_redraw();
            }
            return false;
        };
        // Drag-active: close the drag gesture instead of running the
        // normal pointer_up path.
        if self.input_state.drag_state.is_some() {
            let _ = button;
            self.input_state.pending_click = None;
            return self.handle_drag_up(x, y);
        }
        let buttons = self.current_ui_pointer_buttons();
        let meta = EventMeta::new(NodeId::default());
        let event = PointerUpEvent {
            meta: meta.clone(),
            pointer: PointerEventData {
                button: Some(button),
                ..pointer_data_for_sample(sample, (x, y), self.current_key_modifiers(), buttons)
            },
            viewport: meta.viewport(),
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let hit_target = Self::hit_test_pointer_target(
            &self.scene.node_arena,
            &self.scene.popup_stack,
            &root_keys,
            x,
            y,
        );
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        let dispatched_pointer = self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            scene.set_pressed(None);
            let mut event = PointerUpEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            if let Some(target_id) = control.viewport.pointer_capture_node_id() {
                for &root_key in root_keys.iter().rev() {
                    if crate::view::viewport::dispatch::dispatch_pointer_up_to_target(
                        arena, root_key, target_id, &mut event, control,
                    ) {
                        handled = true;
                        break;
                    }
                }
                control.viewport.set_pointer_capture_node_id(None);
            } else {
                if let Some((root_key, target_key)) = hit_target {
                    if crate::view::viewport::dispatch::dispatch_pointer_up_to_target(
                        arena, root_key, target_key, &mut event, control,
                    ) {
                        handled = true;
                    }
                }
            }
            event.pointer
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.queue_listener_actions(pending_actions, crate::ui::FocusReason::Programmatic);
        crate::ui::dispatch_viewport_pointer_up_hook(crate::ui::ViewportPointerUpEvent {
            meta: event_meta.snapshot(),
            pointer: dispatched_pointer,
        });
        self.sync_focus_dispatch();
        if handled {
            self.request_redraw();
        }
        handled
    }

    #[doc(hidden)]
    pub fn dispatch_pointer_move_event(&mut self) -> bool {
        self.pointer_move(PointerSample::default())
    }

    fn pointer_move(&mut self, sample: PointerSample) -> bool {
        self.input_state.pointer = sample;
        let _batch = self.runtime.begin_batch();
        let Some((x, y)) = self.pointer_position_viewport() else {
            return false;
        };
        if sample.kind == PointerType::Touch
            && let Some(press) = self.input_state.pending_click
            && (x - press.viewport_x).hypot(y - press.viewport_y) >= self.gesture_config.touch_slop
        {
            self.input_state.click_moved = true;
        }
        // Drag-active: route the move through DragOver / DragLeave
        // instead of the normal hover+move path.
        if self.input_state.drag_state.is_some() {
            return self.handle_drag_move(x, y);
        }
        let redraw_requested_before = self.redraw_requested;
        let root_keys = self.scene.ui_root_keys.clone();
        let hit_target = Self::hit_test_pointer_target(
            &self.scene.node_arena,
            &self.scene.popup_stack,
            &root_keys,
            x,
            y,
        );
        let hover_target = hit_target.map(|(_, t)| t);
        let buttons = self.current_ui_pointer_buttons();
        let pointer_data =
            pointer_data_for_sample(sample, (x, y), self.current_key_modifiers(), buttons);
        let (hover_changed, hover_event_dispatched) = Self::sync_hover_target(
            &self.scene.node_arena,
            &root_keys,
            &mut self.input_state.hovered_node_id,
            hover_target,
            pointer_data,
            &mut self.input_state.hover_text_recascade,
        );
        self.recascade_hover_text();
        let meta = EventMeta::new(NodeId::default());
        let event = PointerMoveEvent {
            meta: meta.clone(),
            pointer: pointer_data,
            viewport: meta.viewport(),
        };
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        let dispatched_pointer = self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = PointerMoveEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            if let Some(target_id) = control.viewport.pointer_capture_node_id() {
                for &root_key in root_keys.iter().rev() {
                    if crate::view::viewport::dispatch::dispatch_pointer_move_to_target(
                        arena, root_key, target_id, &mut event, control,
                    ) {
                        handled = true;
                        break;
                    }
                }
                if !handled {
                    control.viewport.set_pointer_capture_node_id(None);
                }
            } else {
                if let Some((root_key, target_key)) = hit_target {
                    if crate::view::viewport::dispatch::dispatch_pointer_move_to_target(
                        arena, root_key, target_key, &mut event, control,
                    ) {
                        handled = true;
                    }
                }
            }
            event.pointer
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.queue_listener_actions(pending_actions, crate::ui::FocusReason::Programmatic);
        crate::ui::dispatch_viewport_pointer_move_hook(crate::ui::ViewportPointerMoveEvent {
            meta: event_meta.snapshot(),
            pointer: dispatched_pointer,
        });
        self.sync_focus_dispatch();
        let redraw_requested_during_event = !redraw_requested_before && self.redraw_requested;
        if hover_changed || hover_event_dispatched || redraw_requested_during_event {
            self.request_redraw();
        }
        handled || hover_changed || hover_event_dispatched
    }

    #[doc(hidden)]
    pub fn dispatch_click_event(&mut self, button: PointerButton) -> bool {
        self.pointer_click(button, PointerSample::default())
    }

    fn pointer_click(&mut self, button: PointerButton, sample: PointerSample) -> bool {
        let _batch = self.runtime.begin_batch();
        let Some((x, y)) = self.pointer_position_viewport() else {
            return false;
        };
        let Some(pending_click) = self.input_state.pending_click else {
            return false;
        };
        if pending_click.pointer_id != sample.id || pending_click.pointer_type != sample.kind {
            return false;
        }
        self.input_state.pointer = sample;
        self.input_state.pending_click = None;
        if self.input_state.click_moved || pending_click.button != button {
            return false;
        }
        let buttons = self.current_ui_pointer_buttons();
        let root_keys = self.scene.ui_root_keys.clone();
        let hit_target = Self::hit_test_pointer_target(
            &self.scene.node_arena,
            &self.scene.popup_stack,
            &root_keys,
            x,
            y,
        )
        .map(|(_, t)| t);
        let is_valid_click = is_valid_click_candidate(pending_click, button, hit_target, x, y);
        if !is_valid_click {
            return false;
        }
        let now = sample.timestamp.unwrap_or_else(crate::time::Instant::now);
        let click_count = pending_click.count;
        if !matches!(button, PointerButton::Right) {
            self.input_state.last_click = Some(crate::view::viewport::input::LastClick {
                pointer_id: sample.id,
                pointer_type: sample.kind,
                button,
                target_id: pending_click.target_id,
                viewport_x: x,
                viewport_y: y,
                timestamp: now,
                count: click_count,
            });
        }
        let pointer = PointerEventData {
            button: Some(button),
            timestamp: now,
            ..pointer_data_for_sample(sample, (x, y), self.current_key_modifiers(), buttons)
        };
        if button == PointerButton::Right && self.platform.context_menu_on_press() {
            return false;
        }
        // Right-button clicks surface as `ContextMenuEvent` (matching DOM
        // `contextmenu`) rather than a plain click. Left/middle/back/forward
        // keep firing `ClickEvent`.
        if button == PointerButton::Right {
            let target = pending_click.target_id;
            if !self.scene.node_arena.contains_key(target) {
                return false;
            }
            self.send_context_menu(target, pointer);
            return true;
        }
        let event = ClickEvent {
            meta: EventMeta::new(NodeId::default()),
            pointer,
            click_count,
        };
        self.dispatch_target_click(
            pending_click.target_id,
            event,
            crate::ui::FocusReason::Programmatic,
        )
    }

    pub(super) fn dispatch_target_click(
        &mut self,
        target: NodeId,
        event: ClickEvent,
        reason: crate::ui::FocusReason,
    ) -> bool {
        let arena = &self.scene.node_arena;
        if !arena.interactive(target) || !self.scene.ui_root_keys.contains(&arena.root_for(target))
        {
            return false;
        }
        let mut meta = event.meta.clone();
        let dispatched = self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = ClickEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            dispatch_click_to_target(arena, arena.root_for(target), target, &mut event, control)
        });
        self.queue_listener_actions(meta.take_viewport_listener_actions(), reason);
        self.sync_focus_dispatch();
        if dispatched {
            self.request_redraw();
        }
        dispatched
    }

    #[doc(hidden)]
    pub fn dispatch_pointer_wheel_event(&mut self, delta_x: f32, delta_y: f32) -> bool {
        let _batch = self.runtime.begin_batch();
        self.dispatch_pointer_wheel_event_full(
            delta_x,
            delta_y,
            crate::platform::input::WheelDeltaMode::Pixel,
            crate::platform::input::WheelPhase::Changed,
        )
    }

    pub fn dispatch_pointer_wheel_event_full(
        &mut self,
        delta_x: f32,
        delta_y: f32,
        delta_mode: crate::platform::input::WheelDeltaMode,
        phase: crate::platform::input::WheelPhase,
    ) -> bool {
        let _batch = self.runtime.begin_batch();
        let Some((x, y)) = self.pointer_position_viewport() else {
            return false;
        };
        self.dispatch_platform_wheel_event(&PlatformWheelEvent {
            position: (x, y),
            modifiers: self.current_key_modifiers(),
            delta_x,
            delta_y,
            delta_mode,
            phase,
            timestamp: Instant::now(),
        })
    }

    /// Line-mode input is converted here. Hosts sending logical pixels
    /// have already applied their own scale and line distance.
    pub fn set_wheel_config(&mut self, config: crate::app::WheelConfig) {
        self.wheel_config = config;
    }

    pub fn dispatch_platform_wheel_event(&mut self, event: &PlatformWheelEvent) -> bool {
        use crate::platform::{WheelDeltaMode, WheelPhase};
        let _batch = self.runtime.begin_batch();
        let PlatformWheelEvent {
            position: (x, y),
            modifiers,
            timestamp: now,
            delta_x,
            delta_y,
            delta_mode,
            phase,
        } = *event;
        if !self.has_host_focus() || ![x, y, delta_x, delta_y].iter().all(|n| n.is_finite()) {
            return false;
        }
        self.input_state.gestures.fling = None;
        // Momentum goes on without the user, and a finger that rests on the
        // wheel does not turn it.
        if phase != WheelPhase::Momentum && (delta_x, delta_y) != (0., 0.) {
            self.end_autoscroll();
        }
        // Surface the event to user handlers first. A handler that calls
        // `meta.prevent_default()` suppresses the built-in scroll routing
        // — lets apps trap ctrl+wheel as zoom, implement custom scroll
        // containers, etc.
        let wheel_root_keys = self.scene.ui_root_keys.clone();
        let wheel_event = crate::ui::WheelEvent {
            meta: EventMeta::new(NodeId::default()),
            viewport_x: x,
            viewport_y: y,
            local_x: 0.0,
            local_y: 0.0,
            delta_x,
            delta_y,
            delta_mode,
            phase,
            modifiers,
            timestamp: now,
        };
        if phase == WheelPhase::Began {
            self.input_state.wheel = Default::default();
        }
        // What momentum moves under the pointer must not take it over.
        let wheel_hit = self
            .input_state
            .wheel
            .target
            .filter(|(_, target)| {
                phase == WheelPhase::Momentum && self.scene.node_arena.interactive(*target)
            })
            .or_else(|| {
                Self::hit_test_pointer_target(
                    &self.scene.node_arena,
                    &self.scene.popup_stack,
                    &wheel_root_keys,
                    x,
                    y,
                )
            });
        self.input_state.wheel.target = wheel_hit;
        let mut wheel_user_handled = false;
        let mut wheel_event_meta = wheel_event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut wheel_event = crate::ui::WheelEvent {
                meta: wheel_event.meta.in_scene(scene),
                ..wheel_event
            };
            if let Some((root_key, target_key)) = wheel_hit {
                if crate::view::viewport::dispatch::dispatch_wheel_to_target(
                    arena,
                    root_key,
                    target_key,
                    &mut wheel_event,
                    control,
                ) {
                    wheel_user_handled = true;
                }
            }
        });
        let wheel_actions = wheel_event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(wheel_actions);
        if wheel_event_meta.default_prevented() {
            if wheel_user_handled {
                self.request_redraw();
            }
            return wheel_user_handled;
        }
        let target = wheel_hit.map(|(_, target)| target);
        let delta = match delta_mode {
            WheelDeltaMode::Pixel => (delta_x, delta_y),
            WheelDeltaMode::Line => {
                let line = self.wheel_config.mouse_line_step;
                (delta_x * line, delta_y * line)
            }
            WheelDeltaMode::Page => (delta_x * self.logical_width, delta_y * self.logical_height),
        };
        if !delta.0.is_finite() || !delta.1.is_finite() {
            return false;
        }
        // System momentum is already sampled. Do not add another animation.
        if phase == WheelPhase::Momentum {
            return self.scroll_momentum(target, delta);
        }
        let Some(target) = target else {
            return false;
        };
        let animate = matches!(phase, WheelPhase::Began | WheelPhase::Changed)
            && self.gesture_config.smooth_wheel;
        self.scroll_chain(target, delta, animate)
    }

    #[doc(hidden)]
    pub fn dispatch_text_input_event(&mut self, text: String) -> bool {
        let _batch = self.runtime.begin_batch();
        self.dispatch_text_input_event_full(text, crate::ui::InputType::Typing, false)
    }

    pub fn dispatch_text_input_event_full(
        &mut self,
        text: String,
        input_type: crate::ui::InputType,
        is_composing: bool,
    ) -> bool {
        let _batch = self.runtime.begin_batch();
        if text.is_empty() {
            return false;
        }
        let Some(target_id) = self.text_target(input_type) else {
            return false;
        };
        let event = TextInputEvent {
            meta: EventMeta::new(target_id),
            text,
            input_type,
            is_composing,
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = TextInputEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_text_input_bubble(
                    arena, root_key, target_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        if handled {
            self.request_redraw();
        }
        handled
    }

    #[doc(hidden)]
    pub fn dispatch_ime_preedit_event(
        &mut self,
        text: String,
        cursor: Option<(usize, usize)>,
    ) -> bool {
        let _batch = self.runtime.begin_batch();
        self.dispatch_ime_preedit_event_full(text, cursor, None, Vec::new())
    }

    pub fn dispatch_ime_preedit_event_full(
        &mut self,
        text: String,
        cursor: Option<(usize, usize)>,
        selection: Option<(usize, usize)>,
        attributes: Vec<crate::ui::PreeditAttribute>,
    ) -> bool {
        let _batch = self.runtime.begin_batch();
        let Some(target_id) = self.preedit_target(text.is_empty()) else {
            return false;
        };
        let event = ImePreeditEvent {
            meta: EventMeta::new(target_id),
            text,
            cursor,
            selection,
            attributes,
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = ImePreeditEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_ime_preedit_bubble(
                    arena, root_key, target_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        if handled {
            self.request_redraw();
        }
        handled
    }

    /// Fire an [`ImeCommitEvent`] at the focused node. The IME composition
    /// has already closed by the time this fires; `text` is the committed
    /// final string. Observers can react independently of the regular
    /// [`TextInputEvent`] path (which carries the same text with
    /// `input_type = ImeCommit`).
    pub fn dispatch_ime_commit_event(&mut self, text: String) -> bool {
        let _batch = self.runtime.begin_batch();
        let Some(target_id) = self.commit_target() else {
            return false;
        };
        self.send_ime_commit(target_id, text)
    }

    pub(super) fn send_ime_commit(&mut self, target_id: NodeId, text: String) -> bool {
        let event = crate::ui::ImeCommitEvent {
            meta: EventMeta::new(target_id),
            text,
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = crate::ui::ImeCommitEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_ime_commit_bubble(
                    arena, root_key, target_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        if handled {
            self.request_redraw();
        }
        handled
    }

    /// Fire an [`ImeEnabledEvent`] at the focused node. Runners call this
    /// when a composition window opens.
    pub fn dispatch_ime_enabled_event(&mut self) -> bool {
        let _batch = self.runtime.begin_batch();
        let Some(target_id) = self.active_input_target() else {
            return false;
        };
        let event = crate::ui::ImeEnabledEvent {
            meta: EventMeta::new(target_id),
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = crate::ui::ImeEnabledEvent {
                meta: event.meta.in_scene(scene),
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_ime_enabled_bubble(
                    arena, root_key, target_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        if handled {
            self.request_redraw();
        }
        handled
    }

    /// Fire an [`ImeDisabledEvent`] at the focused node. Runners call
    /// this when a composition window closes (either committed or
    /// cancelled).
    pub fn dispatch_ime_disabled_event(&mut self) -> bool {
        self.cancel_composition();
        let _batch = self.runtime.begin_batch();
        let Some(target_id) = self.active_input_target() else {
            return false;
        };
        let event = crate::ui::ImeDisabledEvent {
            meta: EventMeta::new(target_id),
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = crate::ui::ImeDisabledEvent {
                meta: event.meta.in_scene(scene),
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_ime_disabled_bubble(
                    arena, root_key, target_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        if handled {
            self.request_redraw();
        }
        handled
    }

    /// Fire a [`CopyEvent`] at the focused node. Handlers fill `data`
    /// with what they want on the clipboard. If nothing gets filled, it stays
    /// as it is.
    pub fn dispatch_copy_event(&mut self) -> bool {
        let _batch = self.runtime.begin_batch();
        let Some(target_id) = self.active_input_target() else {
            return false;
        };
        let data = crate::ui::DataTransfer::new();
        let event = crate::ui::CopyEvent {
            meta: EventMeta::new(target_id),
            data: data.clone(),
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = crate::ui::CopyEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_copy_bubble(
                    arena, root_key, target_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        if handled && !event_meta.default_prevented() {
            self.copy_event_data(&data);
        }
        if handled {
            self.request_redraw();
        }
        handled
    }

    fn copy_event_data(&mut self, data: &crate::ui::DataTransfer) {
        let items = data.items();
        if !items.is_empty() {
            self.set_clipboard_items(items);
        }
    }

    /// Fire a [`CutEvent`] at the focused node. Handlers are expected to
    /// fill `data` *and* delete the selected region. The viewport queues the
    /// data to the clipboard just like copy.
    pub fn dispatch_cut_event(&mut self) -> bool {
        let _batch = self.runtime.begin_batch();
        let Some(target_id) = self.active_input_target() else {
            return false;
        };
        let data = crate::ui::DataTransfer::new();
        let event = crate::ui::CutEvent {
            meta: EventMeta::new(target_id),
            data: data.clone(),
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = crate::ui::CutEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_cut_bubble(
                    arena, root_key, target_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        if handled && !event_meta.default_prevented() {
            self.copy_event_data(&data);
        }
        if handled {
            self.request_redraw();
        }
        handled
    }

    /// Fire a [`PasteEvent`] at the focused node, with what a host read from
    /// the clipboard of the system.
    pub fn dispatch_paste_event(&mut self, data: impl Into<crate::ui::DataTransfer>) -> bool {
        let _batch = self.runtime.begin_batch();
        let Some(target_id) = self.active_input_target() else {
            return false;
        };
        let event = crate::ui::PasteEvent {
            meta: EventMeta::new(target_id),
            data: data.into(),
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = crate::ui::PasteEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_paste_bubble(
                    arena, root_key, target_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        if handled {
            self.request_redraw();
        }
        handled
    }

    // ---------------------------------------------------------------
    // Drag & drop dispatch entry points
    // ---------------------------------------------------------------

    /// Fire [`crate::ui::DragStartEvent`] at `source_id`. Called by the
    /// engine immediately after a `StartDrag` command is applied.
    fn dispatch_drag_start_event(
        &mut self,
        source_id: NodeId,
        pointer: PointerEventData,
        data: crate::ui::DataTransfer,
    ) -> bool {
        let event = crate::ui::DragStartEvent {
            meta: EventMeta::new(source_id),
            pointer,
            data,
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = crate::ui::DragStartEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_drag_start_bubble(
                    arena, root_key, source_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        handled
    }

    /// Fire [`crate::ui::DragOverEvent`] at `target_id`. Returns the
    /// `drop_effect` the handler chose (or `None` if refused).
    fn dispatch_drag_over_event(
        &mut self,
        target_id: NodeId,
        pointer: PointerEventData,
        data: crate::ui::DataTransfer,
    ) -> Option<crate::ui::DragEffect> {
        let event = crate::ui::DragOverEvent {
            meta: EventMeta::new(target_id),
            pointer,
            data,
            drop_effect: None,
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut event_meta = event.meta.clone();
        let dispatched_drop_effect = self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = crate::ui::DragOverEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_drag_over_bubble(
                    arena, root_key, target_id, &mut event, control,
                ) {
                    break;
                }
            }
            event.drop_effect
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        dispatched_drop_effect
    }

    /// Fire [`crate::ui::DragLeaveEvent`] at `target_id`. Non-bubbling.
    pub(super) fn dispatch_drag_leave_event(&mut self, target_id: NodeId) -> bool {
        let _batch = self.runtime.begin_batch();
        let actions = self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            arena.mutate_element_ref_with_invalidation(target_id, |element, cx| {
                let snapshot = element.box_model_snapshot();
                let target = crate::ui::EventTarget::snapshot(
                    target_id,
                    event_bounds(cx.arena(), target_id, &snapshot),
                    crate::ui::Rect::new(0.0, 0.0, snapshot.width, snapshot.height),
                );
                let mut meta = EventMeta::with_target(target).in_scene(scene);
                meta.set_bubbles(false);
                meta.set_source(crate::ui::EventSource::Synthetic);
                let mut event = crate::ui::DragLeaveEvent { meta };
                element.dispatch_drag_leave(&mut event, control, cx.arena(), target_id);
                cx.invalidate(element.local_dirty_flags());
                event.meta.take_viewport_listener_actions()
            })
        });
        let Some(actions) = actions else { return false };
        self.apply_viewport_listener_actions(actions);
        true
    }

    /// Fire [`crate::ui::DropEvent`] at `target_id` with the resolved
    /// `effect` from the prior DragOver.
    pub(super) fn dispatch_drop_event(
        &mut self,
        target_id: NodeId,
        pointer: PointerEventData,
        data: crate::ui::DataTransfer,
        effect: crate::ui::DragEffect,
    ) -> bool {
        let event = crate::ui::DropEvent {
            meta: EventMeta::new(target_id),
            pointer,
            data,
            effect,
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = crate::ui::DropEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_drop_bubble(
                    arena, root_key, target_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        handled
    }

    /// Fire [`crate::ui::DragEndEvent`] at `source_id`.
    pub(super) fn dispatch_drag_end_event(
        &mut self,
        source_id: NodeId,
        pointer: PointerEventData,
        effect: Option<crate::ui::DragEffect>,
    ) -> bool {
        let event = crate::ui::DragEndEvent {
            meta: EventMeta::new(source_id),
            pointer,
            effect,
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let mut handled = false;
        let mut event_meta = event.meta.clone();
        self.dispatch_scope(|scene, control| {
            let arena = scene.arena();
            let mut event = crate::ui::DragEndEvent {
                meta: event.meta.in_scene(scene),
                ..event
            };
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::dispatch::dispatch_drag_end_bubble(
                    arena, root_key, source_id, &mut event, control,
                ) {
                    handled = true;
                    break;
                }
            }
        });
        let pending_actions = event_meta.take_viewport_listener_actions();
        self.apply_viewport_listener_actions(pending_actions);
        handled
    }

    /// True while a drag gesture is active.
    pub fn is_dragging(&self) -> bool {
        self.input_state.drag_state.is_some()
    }

    /// Handle a pointer_move while a drag gesture is active. Replaces
    /// the regular hover + move dispatch: hit-tests for a drop target,
    /// fires `DragLeave` on the previous target if it changed, then
    /// `DragOver` on the new one. Caches the handler's `drop_effect`
    /// back into the [`DragState`] so the eventual `Drop` knows which
    /// effect to carry.
    fn handle_drag_move(&mut self, x: f32, y: f32) -> bool {
        if self.system_carries_drag() {
            return false;
        }
        self.offer_drag((x, y));
        let target = self.drag_target_at(x, y);
        let prev_target = self
            .input_state
            .drag_state
            .as_ref()
            .and_then(|s| s.last_over_target);
        let data = self.input_state.drag_state.as_ref().map(|s| s.data.clone());
        let Some(data) = data else {
            return false;
        };
        let pointer = pointer_data_for_sample(
            self.input_state.pointer,
            (x, y),
            self.current_key_modifiers(),
            self.current_ui_pointer_buttons(),
        );

        let drop_effect = self.drag_over(prev_target, target, pointer, data);
        if let Some(state) = self.input_state.drag_state.as_mut() {
            state.last_over_target = target;
            state.last_drop_effect = drop_effect;
        }
        self.request_redraw();
        true
    }

    pub(super) fn drag_target_at(&self, x: f32, y: f32) -> Option<NodeId> {
        Self::hit_test_pointer_target(
            &self.scene.node_arena,
            &self.scene.popup_stack,
            &self.scene.ui_root_keys,
            x,
            y,
        )
        .map(|(_, target)| target)
    }

    /// Fires `DragLeave` on the previous target if it changed, then
    /// `DragOver` on the new one, and returns the effect that chose.
    pub(super) fn drag_over(
        &mut self,
        previous: Option<NodeId>,
        target: Option<NodeId>,
        pointer: PointerEventData,
        data: crate::ui::DataTransfer,
    ) -> Option<crate::ui::DragEffect> {
        if let Some(previous) = previous.filter(|_| previous != target) {
            self.dispatch_drag_leave_event(previous);
        }
        self.dispatch_drag_over_event(target?, pointer, data)
    }

    /// Something from another app is over the window at this point, or let go
    /// there. The system tracks it apart from the pointer.
    pub(super) fn incoming_drag(
        &mut self,
        (x, y): (f32, f32),
        data: crate::ui::DataTransfer,
        drop: bool,
    ) -> Option<crate::ui::DragEffect> {
        let pointer = pointer_data_for_sample(
            PointerSample::default(),
            (x, y),
            self.current_key_modifiers(),
            UiPointerButtons::default(),
        );
        let target = self.drag_target_at(x, y);
        let previous = (self.input_state.incoming_drag)
            .replace((data.clone(), target))
            .and_then(|(_, target)| target);
        let effect = self
            .drag_over(previous, target, pointer, data.clone())
            .and_then(|effect| allowed_effect(effect, data.effect_allowed()));
        if drop {
            if let (Some(target), Some(effect)) = (target, effect) {
                self.input_state.incoming_drag = None;
                self.dispatch_drop_event(target, pointer, data.clone(), effect);
                data.withdraw_offer();
            } else {
                self.leave_incoming_drag();
            }
        }
        self.request_redraw();
        effect
    }

    pub(super) fn leave_incoming_drag(&mut self) {
        let Some((data, target)) = self.input_state.incoming_drag.take() else {
            return;
        };
        data.withdraw_offer();
        if let Some(target) = target {
            self.dispatch_drag_leave_event(target);
            self.request_redraw();
        }
    }

    /// Handle pointer_up while a drag gesture is active. Fires `Drop`
    /// on the last DragOver target (if it accepted the drop), then
    /// `DragEnd` on the source, then clears the drag state.
    fn handle_drag_up(&mut self, x: f32, y: f32) -> bool {
        if self.system_carries_drag() {
            return false;
        }
        let Some(state) = self.input_state.drag_state.take() else {
            return false;
        };
        let pointer = pointer_data_for_sample(
            self.input_state.pointer,
            (x, y),
            self.current_key_modifiers(),
            self.current_ui_pointer_buttons(),
        );
        let current_target = self.drag_target_at(x, y);
        let drop_target = current_target.or(state.last_over_target);
        let effect = if let Some(target) = current_target {
            self.dispatch_drag_over_event(target, pointer, state.data.clone())
        } else {
            state.last_drop_effect
        };
        if let (Some(target), Some(effect)) = (drop_target, effect) {
            let _ = self.dispatch_drop_event(target, pointer, state.data.clone(), effect);
        }
        let _ = self.dispatch_drag_end_event(state.source_id, pointer, effect);
        self.request_redraw();
        true
    }

    /// Dispatch a platform-neutral pointer event.
    ///
    /// Preserves the originating device through hit testing, capture and clicks.
    pub fn dispatch_platform_pointer_event(&mut self, event: &PlatformPointerEvent) -> bool {
        if !self.input_state.contacts.is_empty() {
            return false;
        }
        self.dispatch_pointer_at(event, None)
    }

    pub(super) fn dispatch_pointer_at(
        &mut self,
        event: &PlatformPointerEvent,
        timestamp: Option<Instant>,
    ) -> bool {
        let _batch = self.runtime.begin_batch();
        let sample = PointerSample {
            id: event.pointer_id,
            kind: event.pointer_type,
            timestamp,
            pressure: if event.pressure.is_finite() {
                event.pressure.clamp(0., 1.)
            } else {
                0.
            },
        };
        let id = (sample.kind, sample.id);
        if !self.has_host_focus()
            || self
                .input_state
                .pointer_owner
                .is_some_and(|owner| owner != id)
        {
            return false;
        }
        match event.kind {
            PlatformPointerEventKind::Cancel => {
                if self.input_state.pointer_owner != Some(id) {
                    return false;
                }
                self.input_state.pointer = sample;
                self.cancel_pointer_input();
                true
            }
            PlatformPointerEventKind::Down(button) => {
                if sample.kind == PointerType::Mouse {
                    self.input_state
                        .cancelled_mouse_buttons
                        .remove(&(sample.id, button));
                }
                if self.pointer_position_viewport().is_none() {
                    return false;
                }
                self.input_state.gestures.fling = None;
                if self.end_autoscroll() {
                    // The press is for that, and not for what is under it.
                    self.input_state.pending_click = None;
                    if sample.kind == PointerType::Mouse {
                        (self.input_state.cancelled_mouse_buttons).insert((sample.id, button));
                    }
                    return true;
                }
                self.input_state.pointer_owner = Some(id);
                self.pointer_down(button, sample)
            }
            PlatformPointerEventKind::Up(button) => {
                // A modal transition already cancelled the tree's press.
                // Observers still need the physical release, but the newly
                // opened modal must not receive another target's Up.
                if sample.kind == PointerType::Mouse
                    && self
                        .input_state
                        .cancelled_mouse_buttons
                        .remove(&(sample.id, button))
                {
                    let mut pointer = pointer_data_for_sample(
                        sample,
                        self.pointer_position_viewport().unwrap_or_default(),
                        self.current_key_modifiers(),
                        self.current_ui_pointer_buttons(),
                    );
                    pointer.button = Some(button);
                    crate::ui::dispatch_viewport_pointer_up_hook(
                        crate::ui::ViewportPointerUpEvent {
                            meta: EventMeta::new(NodeId::default()).snapshot(),
                            pointer,
                        },
                    );
                    return true;
                }
                if self.input_state.pointer_owner != Some(id) {
                    return false;
                }
                if !self
                    .input_state
                    .pressed_pointer_buttons
                    .iter()
                    .any(|b| *b != button)
                {
                    self.input_state.pointer_owner = None;
                }
                if button == PointerButton::Middle {
                    self.release_autoscroll();
                }
                self.pointer_up(button, sample)
            }
            PlatformPointerEventKind::Move { x, y } => {
                self.set_pointer_position_viewport(x, y);
                self.move_autoscroll(x, y);
                self.pointer_move(sample)
            }
            PlatformPointerEventKind::Click(button) => self.pointer_click(button, sample),
        }
    }

    pub fn dispatch_platform_text_input(&mut self, event: &PlatformTextInput) -> bool {
        let _batch = self.runtime.begin_batch();
        self.dispatch_text_input_event_full(
            event.text.clone(),
            ui_input_type_from_platform(event.input_type),
            event.is_composing,
        )
    }

    pub fn dispatch_platform_ime_preedit(&mut self, event: &PlatformImePreedit) -> bool {
        let _batch = self.runtime.begin_batch();
        let cursor = match (event.cursor_start, event.cursor_end) {
            (Some(start), Some(end)) => Some((start, end)),
            _ => None,
        };
        let selection = match (event.selection_start, event.selection_end) {
            (Some(start), Some(end)) => Some((start, end)),
            _ => None,
        };
        let attributes = event
            .attributes
            .iter()
            .map(|a| crate::ui::PreeditAttribute {
                start: a.start,
                end: a.end,
                style: match a.style {
                    crate::platform::input::PlatformPreeditStyle::Underline => {
                        crate::ui::PreeditStyle::Underline
                    }
                    crate::platform::input::PlatformPreeditStyle::DottedUnderline => {
                        crate::ui::PreeditStyle::DottedUnderline
                    }
                    crate::platform::input::PlatformPreeditStyle::Highlight => {
                        crate::ui::PreeditStyle::Highlight
                    }
                },
            })
            .collect();
        self.dispatch_ime_preedit_event_full(event.text.clone(), cursor, selection, attributes)
    }

    fn current_ui_pointer_buttons(&self) -> UiPointerButtons {
        UiPointerButtons {
            left: self.is_pointer_button_pressed(PointerButton::Left),
            right: self.is_pointer_button_pressed(PointerButton::Right),
            middle: self.is_pointer_button_pressed(PointerButton::Middle),
            back: self.is_pointer_button_pressed(PointerButton::Back),
            forward: self.is_pointer_button_pressed(PointerButton::Forward),
        }
    }

    pub(super) fn current_key_modifiers(&self) -> Modifiers {
        self.input_state.modifiers
    }

    /// Update the live modifier state. Backends call this on
    /// `WindowEvent::ModifiersChanged` (winit) or `keydown`/`keyup` (web)
    /// so pointer and key events can be tagged with the current set.
    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        // A move that is waiting happened with the keys held until now.
        if self.deliver_pointer_move() {
            self.flush_platform();
        }
        if !self.has_host_focus() {
            return;
        }
        self.input_state.modifiers = modifiers;
    }

    pub fn modifiers(&self) -> Modifiers {
        self.input_state.modifiers
    }

    pub(super) fn resolve_cursor(&self) -> Cursor {
        if self.is_autoscrolling() {
            return Cursor::AllScroll;
        }
        if let Some(cursor) = self.cursor_override {
            return cursor;
        }
        let Some(target_key) = self.input_state.hovered_node_id else {
            return Cursor::Default;
        };
        self.scene
            .node_arena
            .get(target_key)
            .map(|node| node.element.cursor())
            .unwrap_or(Cursor::Default)
    }

    /// Record the currently-desired cursor for the platform. Deduped against
    /// the last value recorded, so it only sees changes.
    pub(super) fn notify_cursor_handler(&mut self) {
        let cursor = self.resolve_cursor();
        if self.last_recorded_cursor == Some(cursor) {
            return;
        }
        self.last_recorded_cursor = Some(cursor);
        self.pending_platform_requests.cursor = Some(cursor);
    }
}

impl Viewport {
    pub fn has_viewport_pointer_listeners(&self) -> bool {
        self.with_ui_runtime(crate::ui::has_viewport_pointer_hooks)
            && !self.input_state.pressed_pointer_buttons.is_empty()
    }

    pub(super) fn apply_viewport_listener_actions(&mut self, actions: Vec<EventCommand>) {
        self.queue_listener_actions(actions, crate::ui::FocusReason::Programmatic);
        self.sync_focus_dispatch();
    }

    pub(super) fn queue_listener_actions(
        &mut self,
        actions: Vec<EventCommand>,
        reason: crate::ui::FocusReason,
    ) {
        let mut picks = Vec::new();
        for action in actions {
            match action {
                EventCommand::SetCursor(cursor) => {
                    self.set_cursor(cursor);
                }
                EventCommand::RequestRedraw => {
                    self.request_redraw();
                }
                EventCommand::WriteClipboard(items) => self.set_clipboard_items(items),
                EventCommand::KeyboardCapture(node_id) => {
                    self.set_keyboard_capture(node_id);
                }
                EventCommand::Window(command) => {
                    self.pending_platform_requests.window_commands.push(command);
                }
                EventCommand::Open(target) => self.open(target),
                EventCommand::OpenWindow(window) => {
                    self.pending_platform_requests.windows.push(window);
                }
                EventCommand::Platform(call) => self.pending_platform_requests.calls.push(call),
                EventCommand::FileDialog(request) => {
                    self.pending_platform_requests.file_dialogs.push(request);
                }
                EventCommand::Menu(pick) => picks.push(pick),
                EventCommand::ContextMenu(request) => self.request_context_menu(request),
                EventCommand::Ime(command) => self.queue_ime_command(command),
                EventCommand::StartDrag {
                    source_id,
                    payload,
                    effect_allowed,
                } => {
                    if !self.scene.node_arena.interactive(source_id) {
                        continue;
                    }
                    // Fill a shared DataTransfer the DragStart handler can
                    // still mutate, then latch it into `drag_state` so
                    // subsequent DragOver / Drop see the same object.
                    let mut data = crate::ui::DataTransfer::with_items(payload);
                    data.set_effect_allowed(effect_allowed);
                    self.input_state.drag_state = Some(crate::view::viewport::DragState {
                        source_id,
                        data: data.clone(),
                        carrier: Default::default(),
                        last_over_target: None,
                        last_drop_effect: None,
                    });
                    // Fire DragStart synchronously so the handler can
                    // veto (future: prevent_default clears drag_state).
                    let pointer = pointer_data_for_sample(
                        self.input_state.pointer,
                        self.input_state
                            .pointer_position_viewport
                            .unwrap_or((0.0, 0.0)),
                        self.current_key_modifiers(),
                        self.current_ui_pointer_buttons(),
                    );
                    let _ = self.dispatch_drag_start_event(source_id, pointer, data);
                }
                EventCommand::RequestPaste => {
                    self.pending_platform_requests.request_paste = true;
                }
            }
        }
        self.run_node_commands(reason);
        // An item acts on what has focus once the event is over.
        if !picks.is_empty() {
            self.sync_focus_dispatch();
        }
        for pick in picks {
            self.pick_menu_item(pick);
        }
    }

    pub fn set_selects(&mut self, selects: Vec<u64>) {
        self.input_state.selects = selects;
    }

    pub fn selects(&self) -> &[u64] {
        &self.input_state.selects
    }

    pub fn set_pointer_position_viewport(&mut self, x: f32, y: f32) {
        if !self.has_host_focus() {
            return;
        }
        self.input_state.pointer_position_viewport = Some((x, y));
    }

    /// Discard any not-yet-delivered OS request and end a live drag
    /// without synthesizing a Drop or a pointer release. Nothing takes one
    /// back from the system, which tells when that is over.
    pub(super) fn cancel_active_drag(&mut self) {
        self.pending_platform_requests.pending_drag = None;
        if self.system_carries_drag() {
            return;
        }
        let Some(drag) = self.input_state.drag_state.take() else {
            return;
        };
        let pointer = pointer_data_for_sample(
            PointerSample {
                pressure: 0.,
                ..self.input_state.pointer
            },
            self.pointer_position_viewport().unwrap_or_default(),
            self.current_key_modifiers(),
            UiPointerButtons::default(),
        );
        if let Some(target) = drag.last_over_target
            && self.scene.node_arena.interactive(target)
        {
            self.dispatch_drag_leave_event(target);
        }
        if self.scene.node_arena.interactive(drag.source_id) {
            self.dispatch_drag_end_event(drag.source_id, pointer, None);
        }
        self.request_redraw();
    }

    /// Abandon a cancelled contact without firing a click or disturbing text input.
    pub(super) fn notify_pointer_cancel(&mut self) {
        if self.input_state.pointer_owner.is_none()
            && self.input_state.pressed_pointer_buttons.is_empty()
        {
            return;
        }
        let Some(target) = self
            .pointer_capture_node_id()
            .or_else(|| self.input_state.pending_click.map(|p| p.target_id))
        else {
            return;
        };
        let arena = &self.scene.node_arena;
        if !arena.interactive(target) {
            return;
        }
        let path: Vec<_> =
            std::iter::successors(Some(target), |k| arena.input_parent(*k)).collect();
        let mut pointer = pointer_data_for_sample(
            self.input_state.pointer,
            self.pointer_position_viewport().unwrap_or_default(),
            self.current_key_modifiers(),
            UiPointerButtons::default(),
        );
        pointer.pressure = 0.;
        let meta = EventMeta::new(target);
        self.dispatch_scope(|scene, _| {
            let mut event = crate::ui::PointerCancelEvent {
                meta: meta.in_scene(scene),
                pointer,
            };
            event.meta.set_path(path.clone());
            for key in path {
                let arena = scene.arena();
                let Some(node) = arena.get(key) else { break };
                if let Some(handler) = node.interaction.on_pointer_cancel.as_ref() {
                    event.meta.set_current_target_id(key);
                    event.meta.set_phase(if key == target {
                        crate::ui::EventPhase::AtTarget
                    } else {
                        crate::ui::EventPhase::Bubbling
                    });
                    let bounds = node.element.box_model_snapshot();
                    (event.pointer.local_x, event.pointer.local_y) = local_point_for_node(
                        arena,
                        key,
                        node.element.as_ref(),
                        &bounds,
                        event.pointer.viewport_x,
                        event.pointer.viewport_y,
                    );
                    handler.call(&mut event);
                    if event.meta.propagation_stopped() {
                        break;
                    }
                }
            }
        });
    }

    pub(super) fn cancel_pointer_input(&mut self) {
        self.end_autoscroll();
        self.notify_pointer_cancel();
        self.input_state.pointer_owner = None;
        self.input_state.pending_click = None;
        self.input_state.last_click = None;
        self.input_state.pressed_pointer_buttons.clear();
        self.input_state.pointer.pressure = 0.;
        self.cancel_active_drag();
        self.clear_pointer_position_viewport();
    }

    /// A cursor can cross the surface edge during an active selection.
    /// Clear hover, but keep the capture and last coordinates until Up/Cancel.
    pub fn pointer_left_viewport(&mut self) {
        self.begin_host_call();
        if self.input_state.contacts.is_empty() {
            self.leave_pointer();
        }
        self.flush_platform();
    }

    fn leave_pointer(&mut self) {
        if self.input_state.pressed_pointer_buttons.is_empty() {
            self.clear_pointer_position_viewport();
            return;
        }
        let _batch = self.runtime.begin_batch();
        self.input_state.click_moved = true;
        let data = pointer_data_for_sample(
            self.input_state.pointer,
            self.pointer_position_viewport().unwrap_or_default(),
            self.current_key_modifiers(),
            self.current_ui_pointer_buttons(),
        );
        let (changed, dispatched) = Self::sync_hover_target(
            &self.scene.node_arena,
            &self.scene.ui_root_keys,
            &mut self.input_state.hovered_node_id,
            None,
            data,
            &mut self.input_state.hover_text_recascade,
        );
        self.recascade_hover_text();
        if changed || dispatched {
            self.request_redraw();
        }
    }

    pub fn clear_pointer_position_viewport(&mut self) {
        let _batch = self.runtime.begin_batch();
        let last_pos = self
            .input_state
            .pointer_position_viewport
            .unwrap_or((0.0, 0.0));
        self.input_state.pointer_position_viewport = None;
        self.input_state.pointer_capture_node_id = None;
        let root_keys = self.scene.ui_root_keys.clone();
        let pointer_data = pointer_data_for_sample(
            self.input_state.pointer,
            last_pos,
            self.current_key_modifiers(),
            self.current_ui_pointer_buttons(),
        );
        let (hover_changed, hover_event_dispatched) = Self::sync_hover_target(
            &self.scene.node_arena,
            &root_keys,
            &mut self.input_state.hovered_node_id,
            None,
            pointer_data,
            &mut self.input_state.hover_text_recascade,
        );
        self.recascade_hover_text();
        let pointer_changed = Self::cancel_pointer_interactions(&self.scene.node_arena, &root_keys);
        if hover_changed || hover_event_dispatched || pointer_changed {
            self.request_redraw();
        }
    }

    pub fn pointer_position_viewport(&self) -> Option<(f32, f32)> {
        self.input_state.pointer_position_viewport
    }

    pub fn set_pointer_button_pressed(&mut self, button: PointerButton, pressed: bool) {
        if !self.has_host_focus() {
            return;
        }
        if pressed {
            self.input_state.keyboard_press = None;
            self.input_state.pressed_pointer_buttons.insert(button);
        } else {
            self.input_state.pressed_pointer_buttons.remove(&button);
        }
    }

    pub fn is_pointer_button_pressed(&self, button: PointerButton) -> bool {
        self.input_state.pressed_pointer_buttons.contains(&button)
    }

    pub fn pressed_pointer_buttons(&self) -> impl Iterator<Item = PointerButton> + '_ {
        self.input_state.pressed_pointer_buttons.iter().copied()
    }

    pub fn set_key_pressed(&mut self, key: impl Into<String>, pressed: bool) {
        if !self.has_host_focus() {
            return;
        }
        let key = key.into();
        if pressed {
            self.input_state.pressed_keys.insert(key);
        } else {
            self.input_state.pressed_keys.remove(&key);
        }
    }

    pub fn is_key_pressed(&self, key: &str) -> bool {
        self.input_state.pressed_keys.contains(key)
    }

    pub fn pressed_keys(&self) -> impl Iterator<Item = &str> {
        self.input_state.pressed_keys.iter().map(String::as_str)
    }

    pub fn clear_input_state(&mut self) {
        let _batch = self.runtime.begin_batch();
        self.reset_focus();
        self.release_transient_input();
    }

    pub(super) fn release_transient_input(&mut self) {
        self.input_state.menu_key = false;
        self.notify_pointer_cancel();
        self.cancel_all_contacts();
        self.cancel_active_drag();
        self.end_text_input();
        let previous_hovered_node_id = self.input_state.hovered_node_id;
        let previous_pos = self
            .input_state
            .pointer_position_viewport
            .unwrap_or_default();
        let previous_pointer = PointerSample {
            pressure: 0.,
            ..self.input_state.pointer
        };
        // What is left of a drag then is in the hands of the system.
        self.input_state = InputState {
            drag_state: self.input_state.drag_state.take(),
            ..Default::default()
        };
        self.input_state.hovered_node_id = previous_hovered_node_id;
        let root_keys = self.scene.ui_root_keys.clone();
        let pointer_data = pointer_data_for_sample(
            previous_pointer,
            previous_pos,
            self.current_key_modifiers(),
            self.current_ui_pointer_buttons(),
        );
        let (hover_changed, hover_event_dispatched) = Self::sync_hover_target(
            &self.scene.node_arena,
            &root_keys,
            &mut self.input_state.hovered_node_id,
            None,
            pointer_data,
            &mut self.input_state.hover_text_recascade,
        );
        self.recascade_hover_text();
        let pointer_changed = Self::cancel_pointer_interactions(&self.scene.node_arena, &root_keys);
        if hover_changed || hover_event_dispatched || pointer_changed {
            self.request_redraw();
        }
    }

    /// Re-run hover hit-test at current pointer position without a real
    /// PointerMove. Used after layout-affecting changes (scroll, layout
    /// transitions) move elements under a stationary pointer so that
    /// PointerEnter/PointerLeave still fire.
    pub(super) fn resync_pointer_hover(&mut self) -> bool {
        if self.input_state.drag_state.is_some() {
            return false;
        }
        if self.input_state.pointer_capture_node_id.is_some() {
            return false;
        }
        let Some((x, y)) = self.pointer_position_viewport() else {
            return false;
        };
        let root_keys = self.scene.ui_root_keys.clone();
        let hover_target = Self::hit_test_pointer_target(
            &self.scene.node_arena,
            &self.scene.popup_stack,
            &root_keys,
            x,
            y,
        )
        .map(|(_, t)| t);
        if hover_target == self.input_state.hovered_node_id {
            return false;
        }
        let pointer_data = pointer_data_for_sample(
            self.input_state.pointer,
            (x, y),
            self.current_key_modifiers(),
            self.current_ui_pointer_buttons(),
        );
        let (hover_changed, hover_event_dispatched) = Self::sync_hover_target(
            &self.scene.node_arena,
            &root_keys,
            &mut self.input_state.hovered_node_id,
            hover_target,
            pointer_data,
            &mut self.input_state.hover_text_recascade,
        );
        self.recascade_hover_text();
        if hover_changed || hover_event_dispatched {
            self.request_redraw();
            true
        } else {
            false
        }
    }
}

/// What to do with something from another app, if its source agrees.
fn allowed_effect(
    chosen: crate::ui::DragEffect,
    allowed: crate::ui::DragEffect,
) -> Option<crate::ui::DragEffect> {
    use crate::ui::DragEffect;
    match (chosen, allowed) {
        (DragEffect::None, _) | (_, DragEffect::None) => None,
        (chosen, DragEffect::All) => Some(chosen),
        (DragEffect::All, allowed) => Some(allowed),
        (chosen, allowed) => (chosen == allowed).then_some(chosen),
    }
}

fn ui_input_type_from_platform(
    input_type: crate::platform::input::PlatformInputType,
) -> crate::ui::InputType {
    match input_type {
        crate::platform::input::PlatformInputType::Typing => crate::ui::InputType::Typing,
        crate::platform::input::PlatformInputType::Paste => crate::ui::InputType::Paste,
        crate::platform::input::PlatformInputType::Drop => crate::ui::InputType::Drop,
        crate::platform::input::PlatformInputType::ImeCommit => crate::ui::InputType::ImeCommit,
        crate::platform::input::PlatformInputType::Programmatic => {
            crate::ui::InputType::Programmatic
        }
    }
}

pub(super) fn pointer_data_for_sample(
    sample: PointerSample,
    pos: (f32, f32),
    modifiers: crate::platform::input::Modifiers,
    buttons: crate::ui::PointerButtons,
) -> crate::ui::PointerEventData {
    crate::ui::PointerEventData {
        viewport_x: pos.0,
        viewport_y: pos.1,
        local_x: 0.0,
        local_y: 0.0,
        button: None,
        buttons,
        modifiers,
        pointer_id: sample.id,
        pointer_type: sample.kind,
        pressure: sample.pressure,
        timestamp: sample.timestamp.unwrap_or_else(crate::time::Instant::now),
    }
}

/// Build the `target → root` path (DOM `composedPath` order) for the given
/// target key, by walking the arena parent chain from `target_key` upward.
///
/// Stops at the root (parent=None) or when `root_key` is reached (inclusive).
/// Ordering matches DOM `composedPath()`: target first, root last. Elements
/// are emitted as `NodeId` (alias for `NodeKey`) — the event layer uses
/// NodeKey end-to-end now.
fn composed_path_for_target(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
) -> Vec<crate::ui::NodeId> {
    let mut path = Vec::new();
    let mut current = Some(target_key);
    while let Some(k) = current {
        path.push(k);
        if Some(k) == arena.active_modal() || (arena.active_modal().is_none() && k == root_key) {
            return path;
        }
        current = arena.input_parent(k);
    }
    // target_key not reachable from root_key — return empty per contract.
    Vec::new()
}

pub fn dispatch_pointer_down_from_hit_test(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    event: &mut PointerDownEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    let Some(target_key) = hit_test(
        arena,
        root_key,
        event.pointer.viewport_x,
        event.pointer.viewport_y,
    ) else {
        return false;
    };
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_pointer_down_bubble(arena, target_key, event, control)
}

pub(crate) fn dispatch_pointer_down_to_target(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut PointerDownEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_pointer_down_bubble(arena, target_key, event, control)
}

/// Walk the parent chain from `target` upward and return the `stable_id`
/// of the nearest viewport-clip absolute ancestor (or `target` itself if
/// it qualifies). Used by dispatch to promote the popup that absorbed
/// the pointer event to the top of the popup stack.
pub fn nearest_viewport_clip_ancestor_id(
    arena: &crate::view::node_arena::NodeArena,
    target: crate::view::node_arena::NodeKey,
) -> Option<u64> {
    let mut current = Some(target);
    while let Some(k) = current {
        let (sid_opt, parent) = {
            let node = arena.get(k)?;
            let parent = node.parent;
            let sid = node
                .element
                .as_any()
                .downcast_ref::<Element>()
                .filter(|el| el.should_append_to_root_viewport_render())
                .map(|el| el.stable_id())
                .filter(|s| *s != 0);
            (sid, parent)
        };
        if let Some(sid) = sid_opt {
            return Some(sid);
        }
        current = parent;
    }
    None
}

pub fn dispatch_pointer_up_from_hit_test(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    event: &mut PointerUpEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    let Some(target_key) = hit_test(
        arena,
        root_key,
        event.pointer.viewport_x,
        event.pointer.viewport_y,
    ) else {
        return false;
    };
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_pointer_up_bubble(arena, target_key, event, control)
}

pub(crate) fn dispatch_pointer_up_to_target(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut PointerUpEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_pointer_up_bubble(arena, target_key, event, control)
}

pub fn dispatch_pointer_move_from_hit_test(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    event: &mut PointerMoveEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    let Some(target_key) = hit_test(
        arena,
        root_key,
        event.pointer.viewport_x,
        event.pointer.viewport_y,
    ) else {
        return false;
    };
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_pointer_move_bubble(arena, target_key, event, control)
}

pub(crate) fn dispatch_pointer_move_to_target(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut PointerMoveEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_pointer_move_bubble(arena, target_key, event, control)
}

pub fn dispatch_click_from_hit_test(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    event: &mut ClickEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    let Some(target_key) = hit_test(
        arena,
        root_key,
        event.pointer.viewport_x,
        event.pointer.viewport_y,
    ) else {
        return false;
    };
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_click_bubble(arena, target_key, event, control)
}

pub(crate) fn dispatch_click_to_target(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut ClickEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_click_bubble(arena, target_key, event, control)
}

pub(crate) fn dispatch_context_menu_to_target(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::ContextMenuEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_context_menu_bubble(arena, target_key, event, control)
}

pub fn dispatch_scroll_from_hit_test(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    viewport_x: f32,
    viewport_y: f32,
    delta_x: f32,
    delta_y: f32,
) -> bool {
    let _batch = crate::ui::begin_state_batch();
    let Some(target_key) = hit_test(arena, root_key, viewport_x, viewport_y) else {
        return false;
    };
    arena.interactive(target_key)
        && delta_x.is_finite()
        && delta_y.is_finite()
        && super::scroll_chain::apply_direct(arena, target_key, (delta_x, delta_y))
}

/// Scroll `target_key` into view inside its nearest scrollable ancestor.
/// Returns `true` when a scrollable ancestor was found and a non-zero
/// delta applied. Scrolls as little as it takes.
pub(crate) fn scroll_into_view_impl(
    arena: &crate::view::node_arena::NodeArena,
    _root_keys: &[crate::view::node_arena::NodeKey],
    target_key: crate::view::node_arena::NodeKey,
) -> bool {
    let state = arena.interaction_state(target_key);
    if !state.visible || state.inert {
        return false;
    }
    let Some(target_rect) = arena
        .get(target_key)
        .map(|n| event_bounds(arena, target_key, &n.element.box_model_snapshot()))
    else {
        return false;
    };
    scroll_rect_into_view_from(arena, target_key, target_rect, true, false)
}

/// Scrolls `target_key`'s scroll containers until `target_rect`, in the
/// viewport, is in view.
pub(crate) fn scroll_rect_into_view_from(
    arena: &crate::view::node_arena::NodeArena,
    target_key: crate::view::node_arena::NodeKey,
    target_rect: crate::ui::Rect,
    include_target: bool,
    reveal_all_ancestors: bool,
) -> bool {
    if !arena.contains_key(target_key) {
        return false;
    }

    let mut current = if include_target {
        Some(target_key)
    } else {
        arena.scroll_parent(target_key)
    };
    let mut rect = target_rect;
    let mut scrolled = false;

    while let Some(scroller_key) = current {
        current = arena.scroll_parent(scroller_key);
        let Some(scroller_rect) = arena
            .get(scroller_key)
            .map(|n| event_bounds(arena, scroller_key, &n.element.box_model_snapshot()))
        else {
            continue;
        };

        let (dx, dy) = nearest_scroll_delta(rect, scroller_rect);
        if dx.abs() < f32::EPSILON && dy.abs() < f32::EPSILON {
            continue;
        }

        let changed = arena
            .mutate_element_ref_with_invalidation(scroller_key, |element, cx| {
                let before = element.get_scroll_offset();
                let handled = element.scroll_by(dx, dy);
                let after = element.get_scroll_offset();
                let actual_dx = after.0 - before.0;
                let actual_dy = after.1 - before.1;
                if handled {
                    rect.x -= actual_dx;
                    rect.y -= actual_dy;
                }
                if handled && before != after {
                    cx.invalidate(DirtyPassMask::RUNTIME);
                }
                handled
            })
            .unwrap_or(false);
        scrolled |= changed;
        if changed && !reveal_all_ancestors {
            break;
        }
    }

    scrolled
}

pub(super) fn nearest_scroll_delta(
    target_rect: crate::ui::Rect,
    scroller_rect: crate::ui::Rect,
) -> (f32, f32) {
    // A target spanning both edges is already as visible as possible.
    // Otherwise align the closest pair of edges, including oversized hosts.
    fn axis(start: f32, length: f32, origin: f32, extent: f32) -> f32 {
        let leading = start - origin;
        let trailing = start + length - (origin + extent);
        if leading < 0. && trailing < 0. {
            leading.max(trailing)
        } else if leading > 0. && trailing > 0. {
            leading.min(trailing)
        } else {
            0.
        }
    }
    (
        axis(
            target_rect.x,
            target_rect.width,
            scroller_rect.x,
            scroller_rect.width,
        ),
        axis(
            target_rect.y,
            target_rect.height,
            scroller_rect.y,
            scroller_rect.height,
        ),
    )
}

pub fn get_scroll_offset_by_id(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    stable_id: u64,
) -> Option<(f32, f32)> {
    let node = arena.get(root_key)?;
    if node.element.stable_id() == stable_id {
        return Some(node.element.get_scroll_offset());
    }
    let children: Vec<_> = node.children.clone();
    drop(node);
    for child_key in children {
        if let Some(offset) = get_scroll_offset_by_id(arena, child_key, stable_id) {
            return Some(offset);
        }
    }
    None
}

pub fn set_scroll_offset_by_id(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    stable_id: u64,
    offset: (f32, f32),
) -> bool {
    fn walk(
        arena: &crate::view::node_arena::NodeArena,
        key: crate::view::node_arena::NodeKey,
        stable_id: u64,
        offset: (f32, f32),
    ) -> bool {
        let Some(node) = arena.get(key) else {
            return false;
        };
        if node.element.stable_id() == stable_id {
            drop(node);
            return arena
                .mutate_element_ref_with_invalidation(key, |element, cx| {
                    let before = element.get_scroll_offset();
                    element.set_scroll_offset(offset);
                    if before != offset {
                        cx.invalidate(DirtyPassMask::RUNTIME);
                    }
                    true
                })
                .unwrap_or(false);
        }
        let children = node.children.clone();
        drop(node);
        for child_key in children {
            if walk(arena, child_key, stable_id, offset) {
                return true;
            }
        }
        false
    }

    walk(arena, root_key, stable_id, offset)
}

pub(crate) fn dispatch_text_input_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut TextInputEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_text_input_impl(arena, target_key, event, control)
}

pub(crate) fn dispatch_ime_preedit_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut ImePreeditEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_ime_preedit_impl(arena, target_key, event, control)
}

/// A viewport point relative to `key`'s box, `snapshot`.
pub(super) fn local_point_for_node(
    arena: &crate::view::node_arena::NodeArena,
    key: crate::view::node_arena::NodeKey,
    node: &dyn ElementTrait,
    snapshot: &BoxModelSnapshot,
    viewport_x: f32,
    viewport_y: f32,
) -> (f32, f32) {
    let (x, y) = arena.point_in_layout_space(key, viewport_x, viewport_y);
    let (paint_x, paint_y) =
        crate::view::base_component::host_point_before_transform(node, x, y).unwrap_or((x, y));
    (paint_x - snapshot.x, paint_y - snapshot.y)
}

/// `key`'s box, `snapshot`, as events report it: in the viewport.
pub(super) fn event_bounds(
    arena: &crate::view::node_arena::NodeArena,
    key: crate::view::node_arena::NodeKey,
    snapshot: &BoxModelSnapshot,
) -> crate::ui::Rect {
    let bounds = arena.box_model_in_viewport(key, *snapshot);
    crate::ui::Rect::new(bounds.x, bounds.y, bounds.width, bounds.height)
}

/// Bubble a pointer-down event from `target_key` up the arena parent chain.
/// Dispatches to target first, then each ancestor (via `arena.parent_of`)
/// until the root is reached or `stop_propagation` is called.
fn dispatch_pointer_down_bubble(
    arena: &crate::view::node_arena::NodeArena,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut PointerDownEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let mut current = Some(target_key);
    let mut dispatched = false;
    let mut at_target = true;
    while let Some(key) = current {
        if event.meta.propagation_stopped() {
            break;
        }
        event.meta.set_phase(if at_target {
            crate::ui::EventPhase::AtTarget
        } else {
            crate::ui::EventPhase::Bubbling
        });
        let next = arena.input_parent(key);
        let did = arena
            .mutate_element_ref_with_invalidation(key, |element, cx| {
                let node_id = element.stable_id();
                let snapshot = element.box_model_snapshot();
                let (local_x, local_y) = local_point_for_node(
                    cx.arena(),
                    key,
                    element.as_ref(),
                    &snapshot,
                    event.pointer.viewport_x,
                    event.pointer.viewport_y,
                );
                event.pointer.local_x = local_x;
                event.pointer.local_y = local_y;
                let ct = crate::ui::EventTarget::snapshot(
                    key,
                    event_bounds(cx.arena(), key, &snapshot),
                    crate::ui::Rect::new(0.0, 0.0, snapshot.width, snapshot.height),
                );
                event.meta.set_current_target(ct);
                let _ = node_id;
                element.dispatch_pointer_down(event, control, cx.arena(), key);
                cx.invalidate(element.local_dirty_flags());
                true
            })
            .unwrap_or(false);
        dispatched |= did;
        if at_target && !event.meta.bubbles() {
            break;
        }
        at_target = false;
        current = next;
    }
    event.meta.set_phase(crate::ui::EventPhase::None);
    dispatched
}

fn dispatch_pointer_up_bubble(
    arena: &crate::view::node_arena::NodeArena,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut PointerUpEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let mut current = Some(target_key);
    let mut dispatched = false;
    let mut at_target = true;
    while let Some(key) = current {
        if event.meta.propagation_stopped() {
            break;
        }
        event.meta.set_phase(if at_target {
            crate::ui::EventPhase::AtTarget
        } else {
            crate::ui::EventPhase::Bubbling
        });
        let next = arena.input_parent(key);
        let did = arena
            .mutate_element_ref_with_invalidation(key, |element, cx| {
                let snapshot = element.box_model_snapshot();
                let (local_x, local_y) = local_point_for_node(
                    cx.arena(),
                    key,
                    element.as_ref(),
                    &snapshot,
                    event.pointer.viewport_x,
                    event.pointer.viewport_y,
                );
                event.pointer.local_x = local_x;
                event.pointer.local_y = local_y;
                let ct = crate::ui::EventTarget::snapshot(
                    key,
                    event_bounds(cx.arena(), key, &snapshot),
                    crate::ui::Rect::new(0.0, 0.0, snapshot.width, snapshot.height),
                );
                event.meta.set_current_target(ct);
                element.dispatch_pointer_up(event, control, cx.arena(), key);
                cx.invalidate(element.local_dirty_flags());
                true
            })
            .unwrap_or(false);
        dispatched |= did;
        if at_target && !event.meta.bubbles() {
            break;
        }
        at_target = false;
        current = next;
    }
    event.meta.set_phase(crate::ui::EventPhase::None);
    dispatched
}

fn dispatch_pointer_move_bubble(
    arena: &crate::view::node_arena::NodeArena,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut PointerMoveEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let mut current = Some(target_key);
    let mut dispatched = false;
    let mut at_target = true;
    while let Some(key) = current {
        if event.meta.propagation_stopped() {
            break;
        }
        event.meta.set_phase(if at_target {
            crate::ui::EventPhase::AtTarget
        } else {
            crate::ui::EventPhase::Bubbling
        });
        let next = arena.input_parent(key);
        let did = arena
            .mutate_element_ref_with_invalidation(key, |element, cx| {
                let snapshot = element.box_model_snapshot();
                let (local_x, local_y) = local_point_for_node(
                    cx.arena(),
                    key,
                    element.as_ref(),
                    &snapshot,
                    event.pointer.viewport_x,
                    event.pointer.viewport_y,
                );
                event.pointer.local_x = local_x;
                event.pointer.local_y = local_y;
                let ct = crate::ui::EventTarget::snapshot(
                    key,
                    event_bounds(cx.arena(), key, &snapshot),
                    crate::ui::Rect::new(0.0, 0.0, snapshot.width, snapshot.height),
                );
                event.meta.set_current_target(ct);
                element.dispatch_pointer_move(event, control, cx.arena(), key);
                cx.invalidate(element.local_dirty_flags());
                true
            })
            .unwrap_or(false);
        dispatched |= did;
        if at_target && !event.meta.bubbles() {
            break;
        }
        at_target = false;
        current = next;
    }
    event.meta.set_phase(crate::ui::EventPhase::None);
    dispatched
}

fn dispatch_wheel_bubble(
    arena: &crate::view::node_arena::NodeArena,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::WheelEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let mut current = Some(target_key);
    let mut dispatched = false;
    let mut at_target = true;
    while let Some(key) = current {
        if event.meta.propagation_stopped() {
            break;
        }
        event.meta.set_phase(if at_target {
            crate::ui::EventPhase::AtTarget
        } else {
            crate::ui::EventPhase::Bubbling
        });
        let next = arena.input_parent(key);
        let did = arena
            .mutate_element_ref_with_invalidation(key, |element, cx| {
                let snapshot = element.box_model_snapshot();
                let (local_x, local_y) = local_point_for_node(
                    cx.arena(),
                    key,
                    element.as_ref(),
                    &snapshot,
                    event.viewport_x,
                    event.viewport_y,
                );
                event.local_x = local_x;
                event.local_y = local_y;
                let ct = crate::ui::EventTarget::snapshot(
                    key,
                    event_bounds(cx.arena(), key, &snapshot),
                    crate::ui::Rect::new(0.0, 0.0, snapshot.width, snapshot.height),
                );
                event.meta.set_current_target(ct);
                element.dispatch_wheel(event, control, cx.arena(), key);
                cx.invalidate(element.local_dirty_flags());
                true
            })
            .unwrap_or(false);
        dispatched |= did;
        if at_target && !event.meta.bubbles() {
            break;
        }
        at_target = false;
        current = next;
    }
    event.meta.set_phase(crate::ui::EventPhase::None);
    dispatched
}

#[allow(dead_code)]
pub(crate) fn dispatch_wheel_from_hit_test(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::WheelEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    let Some(target_key) = hit_test(arena, root_key, event.viewport_x, event.viewport_y) else {
        return false;
    };
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_wheel_bubble(arena, target_key, event, control)
}

pub(crate) fn dispatch_wheel_to_target(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::WheelEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    event.meta.set_target_id(target_key);
    event
        .meta
        .set_path(composed_path_for_target(arena, root_key, target_key));
    dispatch_wheel_bubble(arena, target_key, event, control)
}

fn dispatch_context_menu_bubble(
    arena: &crate::view::node_arena::NodeArena,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::ContextMenuEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let mut current = Some(target_key);
    let mut dispatched = false;
    let mut at_target = true;
    while let Some(key) = current {
        if event.meta.propagation_stopped() {
            break;
        }
        event.meta.set_phase(if at_target {
            crate::ui::EventPhase::AtTarget
        } else {
            crate::ui::EventPhase::Bubbling
        });
        let next = arena.input_parent(key);
        let did = arena
            .mutate_element_ref_with_invalidation(key, |element, cx| {
                let snapshot = element.box_model_snapshot();
                let (local_x, local_y) = local_point_for_node(
                    cx.arena(),
                    key,
                    element.as_ref(),
                    &snapshot,
                    event.pointer.viewport_x,
                    event.pointer.viewport_y,
                );
                event.pointer.local_x = local_x;
                event.pointer.local_y = local_y;
                let ct = crate::ui::EventTarget::snapshot(
                    key,
                    event_bounds(cx.arena(), key, &snapshot),
                    crate::ui::Rect::new(0.0, 0.0, snapshot.width, snapshot.height),
                );
                event.meta.set_current_target(ct);
                element.dispatch_context_menu(event, control, cx.arena(), key);
                cx.invalidate(element.local_dirty_flags());
                true
            })
            .unwrap_or(false);
        dispatched |= did;
        if at_target && !event.meta.bubbles() {
            break;
        }
        at_target = false;
        current = next;
    }
    event.meta.set_phase(crate::ui::EventPhase::None);
    dispatched
}

fn dispatch_click_bubble(
    arena: &crate::view::node_arena::NodeArena,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut ClickEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let mut current = Some(target_key);
    let mut dispatched = false;
    let mut at_target = true;
    while let Some(key) = current {
        if event.meta.propagation_stopped() {
            break;
        }
        event.meta.set_phase(if at_target {
            crate::ui::EventPhase::AtTarget
        } else {
            crate::ui::EventPhase::Bubbling
        });
        let next = arena.input_parent(key);
        let did = arena
            .mutate_element_ref_with_invalidation(key, |element, cx| {
                let snapshot = element.box_model_snapshot();
                let (local_x, local_y) = local_point_for_node(
                    cx.arena(),
                    key,
                    element.as_ref(),
                    &snapshot,
                    event.pointer.viewport_x,
                    event.pointer.viewport_y,
                );
                event.pointer.local_x = local_x;
                event.pointer.local_y = local_y;
                let ct = crate::ui::EventTarget::snapshot(
                    key,
                    event_bounds(cx.arena(), key, &snapshot),
                    crate::ui::Rect::new(0.0, 0.0, snapshot.width, snapshot.height),
                );
                event.meta.set_current_target(ct);
                element.dispatch_click(event, control, cx.arena(), key);
                cx.invalidate(element.local_dirty_flags());
                true
            })
            .unwrap_or(false);
        dispatched |= did;
        if at_target && !event.meta.bubbles() {
            break;
        }
        at_target = false;
        current = next;
    }
    event.meta.set_phase(crate::ui::EventPhase::None);
    dispatched
}

/// Route focused events through logical input parents up to the modal boundary.
macro_rules! define_focused_target_bubble {
    ($vis:vis $impl_fn:ident, $event_ty:ty, $dispatch_method:ident) => {
        $vis fn $impl_fn(
            arena: &crate::view::node_arena::NodeArena,
            target_key: crate::view::node_arena::NodeKey,
            event: &mut $event_ty,
            control: &mut ViewportControl<'_>,
        ) -> bool {
            let mut current = Some(target_key);
            let mut dispatched = false;
            let mut at_target = true;
            while let Some(key) = current {
                if event.meta.propagation_stopped() {
                    break;
                }
                event.meta.set_phase(if at_target {
                    crate::ui::EventPhase::AtTarget
                } else {
                    crate::ui::EventPhase::Bubbling
                });
                let next = arena.input_parent(key);
                dispatched |= arena.dispatch_to_element(key, |element| {
                    event.meta.set_current_target_id(key);
                    element.$dispatch_method(event, control, arena, key);
                });
                if at_target && !event.meta.bubbles() {
                    break;
                }
                at_target = false;
                current = next;
            }
            event.meta.set_phase(crate::ui::EventPhase::None);
            dispatched
        }
    };
}

define_focused_target_bubble!(pub(super) dispatch_key_down_bubble, KeyDownEvent, dispatch_key_down);
define_focused_target_bubble!(pub(super) dispatch_key_up_bubble, KeyUpEvent, dispatch_key_up);
define_focused_target_bubble!(pub(super) dispatch_focus_bubble, FocusEvent, dispatch_focus);
define_focused_target_bubble!(
    dispatch_text_input_impl,
    TextInputEvent,
    dispatch_text_input
);
define_focused_target_bubble!(
    dispatch_ime_preedit_impl,
    ImePreeditEvent,
    dispatch_ime_preedit
);
define_focused_target_bubble!(pub(super) dispatch_blur_bubble, BlurEvent, dispatch_blur);
define_focused_target_bubble!(
    dispatch_ime_commit_impl,
    crate::ui::ImeCommitEvent,
    dispatch_ime_commit
);
define_focused_target_bubble!(
    dispatch_ime_enabled_impl,
    crate::ui::ImeEnabledEvent,
    dispatch_ime_enabled
);
define_focused_target_bubble!(
    dispatch_ime_disabled_impl,
    crate::ui::ImeDisabledEvent,
    dispatch_ime_disabled
);
define_focused_target_bubble!(dispatch_copy_impl, crate::ui::CopyEvent, dispatch_copy);
define_focused_target_bubble!(dispatch_cut_impl, crate::ui::CutEvent, dispatch_cut);
define_focused_target_bubble!(dispatch_paste_impl, crate::ui::PasteEvent, dispatch_paste);

macro_rules! define_pointer_target_bubble {
    ($impl_fn:ident, $event_ty:ty, $dispatch_method:ident) => {
        fn $impl_fn(
            arena: &crate::view::node_arena::NodeArena,
            target_key: crate::view::node_arena::NodeKey,
            event: &mut $event_ty,
            control: &mut ViewportControl<'_>,
        ) -> bool {
            let mut current = Some(target_key);
            let mut dispatched = false;
            let mut at_target = true;
            while let Some(key) = current {
                if event.meta.propagation_stopped() {
                    break;
                }
                event.meta.set_phase(if at_target {
                    crate::ui::EventPhase::AtTarget
                } else {
                    crate::ui::EventPhase::Bubbling
                });
                let next = arena.input_parent(key);
                let did = arena
                    .mutate_element_ref_with_invalidation(key, |element, cx| {
                        let snapshot = element.box_model_snapshot();
                        let (local_x, local_y) = local_point_for_node(
                            cx.arena(),
                            key,
                            element.as_ref(),
                            &snapshot,
                            event.pointer.viewport_x,
                            event.pointer.viewport_y,
                        );
                        event.pointer.local_x = local_x;
                        event.pointer.local_y = local_y;
                        let ct = crate::ui::EventTarget::snapshot(
                            key,
                            event_bounds(cx.arena(), key, &snapshot),
                            crate::ui::Rect::new(0.0, 0.0, snapshot.width, snapshot.height),
                        );
                        event.meta.set_current_target(ct);
                        element.$dispatch_method(event, control, cx.arena(), key);
                        cx.invalidate(element.local_dirty_flags());
                        true
                    })
                    .unwrap_or(false);
                dispatched |= did;
                if at_target && !event.meta.bubbles() {
                    break;
                }
                at_target = false;
                current = next;
            }
            event.meta.set_phase(crate::ui::EventPhase::None);
            dispatched
        }
    };
}

pub(crate) fn dispatch_ime_commit_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::ImeCommitEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_ime_commit_impl(arena, target_key, event, control)
}

pub(crate) fn dispatch_ime_enabled_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::ImeEnabledEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_ime_enabled_impl(arena, target_key, event, control)
}

pub(crate) fn dispatch_ime_disabled_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::ImeDisabledEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_ime_disabled_impl(arena, target_key, event, control)
}

pub(crate) fn dispatch_copy_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::CopyEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_copy_impl(arena, target_key, event, control)
}

pub(crate) fn dispatch_cut_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::CutEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_cut_impl(arena, target_key, event, control)
}

pub(crate) fn dispatch_paste_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::PasteEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_paste_impl(arena, target_key, event, control)
}

// ---------------------------------------------------------------------
// Drag & drop bubble dispatchers
// ---------------------------------------------------------------------

define_pointer_target_bubble!(
    dispatch_drag_start_impl,
    crate::ui::DragStartEvent,
    dispatch_drag_start
);
define_pointer_target_bubble!(
    dispatch_drag_over_impl,
    crate::ui::DragOverEvent,
    dispatch_drag_over
);
define_pointer_target_bubble!(dispatch_drop_impl, crate::ui::DropEvent, dispatch_drop);
define_pointer_target_bubble!(
    dispatch_drag_end_impl,
    crate::ui::DragEndEvent,
    dispatch_drag_end
);

pub(crate) fn dispatch_drag_start_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::DragStartEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_drag_start_impl(arena, target_key, event, control)
}

pub(crate) fn dispatch_drag_over_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::DragOverEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_drag_over_impl(arena, target_key, event, control)
}

pub(crate) fn dispatch_drop_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::DropEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_drop_impl(arena, target_key, event, control)
}

pub(crate) fn dispatch_drag_end_bubble(
    arena: &crate::view::node_arena::NodeArena,
    _root_key: crate::view::node_arena::NodeKey,
    target_key: crate::view::node_arena::NodeKey,
    event: &mut crate::ui::DragEndEvent,
    control: &mut ViewportControl<'_>,
) -> bool {
    let _batch = control.viewport.runtime.begin_batch();
    if !arena.contains_key(target_key) {
        return false;
    }
    dispatch_drag_end_impl(arena, target_key, event, control)
}

#[cfg(test)]
mod tests;
