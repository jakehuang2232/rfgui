//! `EventTarget` impls for `TextArea`.
//!
//! Decision A6: TextArea returns `true` from all 5 `block_*_child_event`
//! methods so keyboard / IME / focus events never reach descendants —
//! editor-level state is the single source of truth. Pointer events are
//! *not* blocked: projection-internal widgets remain interactive.
//!
//! Vertical cursor movement (Up / Down with sticky-x) is deferred — it
//! needs a wrap-aware glyph query and currently returns `false` so the
//! event bubbles per usual EventTarget contract. P3 follow-up.

#![allow(unused_variables)]

use crate::platform::ImeCommand;
use crate::ui::{
    BlurEvent, CopyEvent, CutEvent, EventMeta, FocusEvent, ImeCommitEvent, ImeDisabledEvent,
    ImeEnabledEvent, ImePreeditEvent, InputType, KeyDownEvent, PasteEvent, PointerButton,
    PointerDownEvent, PointerMoveEvent, PointerUpEvent, TextAreaFocusEvent, TextInputEvent,
};
use crate::view::base_component::{ElementTrait, EventTarget, approx_eq};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::viewport::ViewportControl;

use super::TextArea;
use super::caret_map::{CaretAffinity, CaretNavigationMap, VerticalDirection};
use super::undo::EditKind;

impl TextArea {
    fn caret_position_for(
        &mut self,
        arena: &NodeArena,
        char_index: usize,
        affinity: CaretAffinity,
    ) -> Option<(f32, f32, f32)> {
        let saved_char = self.cursor_char;
        let saved_affinity = self.cursor_affinity;
        self.cursor_char = self.clamp_char(char_index);
        self.cursor_affinity = affinity;
        let position = self.caret_screen_position(arena);
        self.cursor_char = saved_char;
        self.cursor_affinity = saved_affinity;
        position
    }

    fn caret_y_for(
        &mut self,
        arena: &NodeArena,
        char_index: usize,
        affinity: CaretAffinity,
    ) -> Option<f32> {
        self.caret_position_for(arena, char_index, affinity)
            .map(|(_, y, _)| y)
    }

    fn affinity_nearest_y(
        &mut self,
        arena: &NodeArena,
        char_index: usize,
        reference_y: f32,
    ) -> CaretAffinity {
        let up = self.caret_y_for(arena, char_index, CaretAffinity::Upstream);
        let down = self.caret_y_for(arena, char_index, CaretAffinity::Downstream);
        match (up, down) {
            (Some(up), Some(down)) if (up - down).abs() > 0.5 => {
                if (up - reference_y).abs() <= (down - reference_y).abs() {
                    CaretAffinity::Upstream
                } else {
                    CaretAffinity::Downstream
                }
            }
            _ => CaretAffinity::Downstream,
        }
    }

    fn affinity_matching_y(
        &mut self,
        arena: &NodeArena,
        char_index: usize,
        reference_y: f32,
    ) -> Option<CaretAffinity> {
        let up = self.caret_y_for(arena, char_index, CaretAffinity::Upstream);
        let down = self.caret_y_for(arena, char_index, CaretAffinity::Downstream);
        match (up, down) {
            (Some(up), Some(down)) => {
                let up_matches = (up - reference_y).abs() <= 0.5;
                let down_matches = (down - reference_y).abs() <= 0.5;
                match (up_matches, down_matches) {
                    (true, false) => Some(CaretAffinity::Upstream),
                    (false, true) | (true, true) => Some(CaretAffinity::Downstream),
                    (false, false) => None,
                }
            }
            _ => None,
        }
    }

    fn flip_horizontal_affinity_if_needed(&mut self, arena: &NodeArena, right: bool) -> bool {
        let up = self.caret_y_for(arena, self.cursor_char, CaretAffinity::Upstream);
        let down = self.caret_y_for(arena, self.cursor_char, CaretAffinity::Downstream);
        let Some((up, down)) = up.zip(down) else {
            return false;
        };
        if (up - down).abs() <= 0.5 {
            return false;
        }

        let next_affinity = match (right, self.cursor_affinity) {
            (true, CaretAffinity::Upstream) => Some(CaretAffinity::Downstream),
            (false, CaretAffinity::Downstream) => Some(CaretAffinity::Upstream),
            _ => None,
        };
        let Some(next_affinity) = next_affinity else {
            return false;
        };

        self.cursor_affinity = next_affinity;
        self.vertical_cursor_x = None;
        self.clear_selection();
        self.reset_caret_blink();
        self.mark_caret_scroll_pending();
        true
    }

    pub(super) fn handle_horizontal_arrow(&mut self, arena: &NodeArena, right: bool) -> bool {
        if right && self.flip_horizontal_affinity_if_needed(arena, true) {
            return true;
        }

        let len = self.content_char_len();
        let Some((reference_x, reference_y, _)) = self.caret_screen_position(arena) else {
            return false;
        };

        if !right && self.flip_horizontal_affinity_if_needed(arena, false) {
            return true;
        }

        let mut target = self.cursor_char;
        loop {
            target = if right {
                if target >= len {
                    return false;
                }
                self.next_character_at(target)
            } else {
                if target == 0 {
                    return false;
                }
                self.prev_character_at(target)
            };

            let target_affinity = self
                .affinity_matching_y(arena, target, reference_y)
                .unwrap_or_else(|| self.affinity_nearest_y(arena, target, reference_y));
            let Some((target_x, target_y, _)) =
                self.caret_position_for(arena, target, target_affinity)
            else {
                continue;
            };

            if (target_x - reference_x).abs() <= 0.5 && (target_y - reference_y).abs() <= 0.5 {
                let alternate_affinity = match (right, target_affinity) {
                    (true, CaretAffinity::Upstream) => Some(CaretAffinity::Downstream),
                    (false, CaretAffinity::Downstream) => Some(CaretAffinity::Upstream),
                    _ => None,
                };
                if let Some(alternate_affinity) = alternate_affinity
                    && let Some((alternate_x, alternate_y, _)) =
                        self.caret_position_for(arena, target, alternate_affinity)
                    && ((alternate_x - reference_x).abs() > 0.5
                        || (alternate_y - reference_y).abs() > 0.5)
                {
                    self.move_cursor_to(target);
                    self.cursor_affinity = alternate_affinity;
                    self.mark_caret_scroll_pending();
                    return true;
                }
                continue;
            }

            self.move_cursor_to(target);
            self.cursor_affinity = target_affinity;
            self.mark_caret_scroll_pending();
            return true;
        }
    }

    /// Resolve Up / Down vertical caret movement against the live caret
    /// navigation map. Returns `Some((target_char, target_affinity,
    /// sticky_x))` when a target visual line exists, `None` when caret
    /// is already on the edge line.
    fn vertical_arrow_target(
        &self,
        arena: &NodeArena,
        direction: VerticalDirection,
    ) -> Option<(usize, CaretAffinity, f32)> {
        let map = CaretNavigationMap::build(self, arena);
        if map.is_empty() {
            return None;
        }
        let affinity = self.cursor_affinity;
        let sticky_content_x = self.vertical_cursor_x.or_else(|| {
            map.caret_stop_for_char(self.cursor_char, affinity)
                .map(|s| s.x + self.scroll_x)
        })?;
        let sticky_screen_x = sticky_content_x - self.scroll_x;
        let target = map.vertical_target_with_affinity(
            self.cursor_char,
            affinity,
            sticky_screen_x,
            direction,
        )?;
        Some((target.char_index, target.affinity, sticky_content_x))
    }

    /// Apply Up / Down (and Shift+Up / Shift+Down) using the caret
    /// navigation map. Sticky-x is preserved across consecutive vertical
    /// presses; horizontal arrows / clicks / edits clear it via the
    /// existing `clear_vertical_goal` calls in cursor mutators.
    fn handle_vertical_arrow(
        &mut self,
        arena: &NodeArena,
        direction: VerticalDirection,
        shift: bool,
    ) -> bool {
        let Some((target, target_affinity, sticky_x)) =
            self.vertical_arrow_target(arena, direction)
        else {
            // No target: collapse selection at the current edge so plain
            // Up at the start (or Down at the end) still feels responsive.
            if !shift && self.selection_range_chars().is_some() {
                self.clear_selection();
                self.reset_caret_blink();
            }
            return true;
        };
        if shift {
            self.extend_selection_to(target);
        } else {
            self.move_cursor_to(target);
        }
        self.cursor_affinity = target_affinity;
        // Restore sticky_x — both `move_cursor_to` and `extend_selection_to`
        // clear it via `clear_vertical_goal`, but consecutive vertical
        // presses must keep walking the same column.
        self.vertical_cursor_x = Some(sticky_x);
        self.mark_caret_scroll_pending();
        true
    }

    /// macOS Cmd+Left / Cmd+Right target: head / tail of the **visual**
    /// line owning the caret (wrap-aware). Falls back to the
    /// paragraph-based mutators on `state.rs` when the navigation map
    /// can't resolve a line for the cursor (e.g. during an empty-content
    /// build).
    fn handle_visual_line_jump(&mut self, arena: &NodeArena, end: bool, shift: bool) -> bool {
        let map = CaretNavigationMap::build(self, arena);
        let affinity = self.cursor_affinity;
        let target = if end {
            map.visual_line_end_for_char(self.cursor_char, affinity)
        } else {
            map.visual_line_home_for_char(self.cursor_char, affinity)
        };
        match target {
            Some(idx) => {
                if shift {
                    self.extend_selection_to(idx);
                } else {
                    self.move_cursor_to(idx);
                }
                // Cmd+Right at a wrap boundary should *stick* to the
                // upper line's tail; without Upstream the very next
                // render snaps the caret to the lower line's head and
                // visually swallows the jump. Cmd+Left needs no flip
                // (line head sits at x=0 on its own line).
                if end {
                    self.cursor_affinity = CaretAffinity::Upstream;
                    self.mark_caret_scroll_pending();
                }
            }
            None => match (end, shift) {
                (true, true) => self.extend_selection_line_end(),
                (true, false) => self.move_cursor_line_end(),
                (false, true) => self.extend_selection_line_home(),
                (false, false) => self.move_cursor_line_home(),
            },
        }
        true
    }
}

#[cfg(test)]
mod tests;

/// Tell the platform whether this widget wants OS-level IME composition.
/// Mirrors egui/Firefox pattern: toggle enable on focus/blur transitions,
/// don't try to "cancel" composition mid-flight (winit 0.30 has no
/// reliable cancel API; toggling Disable+Enable in the same tick can
/// coalesce on some backends). Composition naturally ends when the IME
/// target loses focus.
fn set_platform_ime(meta: &EventMeta, enabled: bool) {
    let mut vp = meta.viewport();
    vp.ime_command(if enabled {
        ImeCommand::Enable
    } else {
        ImeCommand::Disable
    });
}

fn set_platform_ime_cursor_rect(text_area: &TextArea, meta: &EventMeta, arena: &NodeArena) {
    if text_area.read_only {
        return;
    }
    let Some((x, y, width, height)) = text_area.ime_cursor_rect_in(arena) else {
        return;
    };
    let [dx, dy] = text_area
        .self_node_key
        .map_or([0.0, 0.0], |key| arena.viewport_offset(key));
    let mut vp = meta.viewport();
    vp.ime_command(ImeCommand::SetCursorRect(x + dx, y + dy, width, height));
}

impl EventTarget for TextArea {
    fn get_scroll_offset(&self) -> (f32, f32) {
        let (rest_x, rest_y) = self.scroll_rest;
        (self.scroll_x + rest_x, self.scroll_y + rest_y)
    }

    fn scroll_destination(&self, from: (f32, f32), delta: (f32, f32)) -> Option<(f32, f32)> {
        let (max_x, max_y) = self.max_scroll();
        let y = if self.scrolls_over_lines() {
            (from.1 + delta.1).clamp(0.0, max_y)
        } else {
            from.1
        };
        Some(((from.0 + delta.0).clamp(0.0, max_x), y))
    }

    fn can_scroll_by(&self, dx: f32, dy: f32) -> bool {
        let from = self.get_scroll_offset();
        self.scroll_destination(from, (dx, dy))
            .is_some_and(|to| !approx_eq(to.0, from.0) || !approx_eq(to.1, from.1))
    }

    fn scroll_by(&mut self, dx: f32, dy: f32) -> bool {
        let changed = self.can_scroll_by(dx, dy);
        if let Some(to) = self.scroll_destination(self.get_scroll_offset(), (dx, dy)) {
            self.set_scroll_offset(to);
        }
        changed
    }

    fn set_scroll_offset(&mut self, offset: (f32, f32)) {
        self.scrollbars
            .note_scroll(self.get_scroll_offset(), offset);
        // This is where the text was asked to be, not where the caret is.
        self.pending_caret_scroll = false;
        self.scroll_text_to(offset);
    }

    /// A commit puts back what it saved. An edit that caused the commit still
    /// has to scroll to the caret.
    fn restore_scroll_offset(&mut self, offset: (f32, f32)) {
        self.scroll_text_to(offset);
    }

    fn is_scrollbar_pointed_at(&self) -> bool {
        self.scrollbars.is_pointed_at()
    }

    fn leave_scrollbar(&mut self) {
        self.scrollbars.leave();
    }

    fn scroll_view_size(&self) -> (f32, f32) {
        (self.viewport_size.width, self.viewport_size.height)
    }

    fn cancel_pointer_interaction(&mut self) -> bool {
        let was_dragging = self.scrollbars.end_drag();
        if !self.pointer_selecting {
            return was_dragging;
        }
        self.end_pointer_selection();
        true
    }

    fn ime_cursor_rect_in(&self, arena: &NodeArena) -> Option<(f32, f32, f32, f32)> {
        if !self.is_focused {
            return None;
        }
        let (x, y, height) = self.shown_caret_position(arena)?;
        Some((x, y, 1.0, height.max(1.0)))
    }

    fn hover_update_needed(&self, _hovered: bool) -> bool {
        false
    }

    fn cursor(&self) -> crate::style::Cursor {
        if self.scrollbars.is_pointed_at() || self.scrollbars.is_dragged() {
            return crate::style::Cursor::Default;
        }
        self.cursor
    }

    fn animation_frame_request(
        &self,
        now: crate::time::Instant,
    ) -> crate::view::base_component::AnimationFrameRequest {
        self.caret_animation_frame_request(now)
            .merge(self.scrollbars.next_frame(now))
    }

    fn block_key_down_child_event(&self) -> bool {
        true
    }
    fn block_key_up_child_event(&self) -> bool {
        true
    }
    fn block_text_input_child_event(&self) -> bool {
        true
    }
    fn block_ime_preedit_child_event(&self) -> bool {
        true
    }
    fn block_focus_child_event(&self) -> bool {
        true
    }

    fn dispatch_pointer_down(
        &mut self,
        event: &mut PointerDownEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        self_key: NodeKey,
    ) {
        let (id, from) = (self.stable_id(), self.get_scroll_offset());
        if self.with_scrollbars(|scrollbars, port| {
            scrollbars.pointer_down(port, from, event, control, id, self_key)
        }) {
            event.meta.suppress_focus_change();
            event.meta.stop_propagation();
            return;
        }
        // The right button puts the caret where its menu will act.
        let secondary = event.pointer.button == Some(PointerButton::Right);
        if !secondary && event.pointer.button != Some(PointerButton::Left) {
            return;
        }
        if !arena.interaction_state(self_key).focusable || event.meta.focus_change_suppressed() {
            return;
        }
        self.navigate_next_tab = false;
        control.set_pointer_focus(self_key);
        // Every click commits any in-flight preedit first, then places
        // caret in the *post-commit* content. The hit-test runs against
        // the Run's still-shaped (effective_text) buffer — that buffer
        // already includes the preedit chars, so the resulting char
        // index matches the new content. Suppress drag-select on the
        // commit-tap (matches v1).
        let had_preedit = !self.ime_preedit.is_empty() || self.ime_preedit_cursor.is_some();
        let committed = had_preedit && self.commit_preedit();
        let target = self.cursor_target_at_screen(
            arena,
            self_key,
            event.pointer.viewport_x,
            event.pointer.viewport_y,
        );
        if secondary {
            let inside = (self.selection_range_chars())
                .is_some_and(|(start, end)| (start..=end).contains(&target.char_index));
            if !inside {
                self.start_pointer_selection_with_affinity(target.char_index, target.affinity);
                self.end_pointer_selection();
            }
        } else if event.pointer.modifiers.shift() {
            self.extend_selection_to(target.char_index);
            self.cursor_affinity = target.affinity;
            self.pointer_selecting = !had_preedit;
            self.pointer_word = None;
        } else {
            self.start_pointer_selection_with_affinity(target.char_index, target.affinity);
            if had_preedit {
                self.pointer_selecting = false;
            } else if event.click_count == 2
                && let Some(word) = self.word_at_screen(
                    arena,
                    self_key,
                    event.pointer.viewport_x,
                    event.pointer.viewport_y,
                )
                && !word.is_empty()
            {
                self.select_words_to(word);
            }
        }
        if self.pointer_selecting {
            control.set_pointer_capture(self_key);
        }
        if had_preedit {
            self.route_preedit_to_runs(arena);
            // Force OS IME engine to drop the in-flight composition
            // (focus stays here, so we re-enable immediately). Disable's
            // macOS path runs `discardMarkedText` against the input
            // context — without it the candidate / preedit reappears on
            // the next compose session even though our internal state is
            // clean. See `set_platform_ime` doc.
            set_platform_ime(&event.meta, false);
            set_platform_ime(&event.meta, true);
            if committed {
                self.finish_edit(control, self_key);
            }
        }
        self.mark_caret_scroll_pending();
        self.reveal_caret(control, arena);
        set_platform_ime_cursor_rect(self, &event.meta, arena);
        if !secondary {
            event.meta.stop_propagation();
        }
        control.request_redraw();
    }

    fn dispatch_pointer_move(
        &mut self,
        event: &mut PointerMoveEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        self_key: NodeKey,
    ) {
        if !self.pointer_selecting {
            let (id, from) = (self.stable_id(), self.get_scroll_offset());
            if let Some(to) = self.with_scrollbars(|scrollbars, port| {
                scrollbars.pointer_move(port, from, event, control, id)
            }) {
                self.set_scroll_offset(to);
                event.meta.stop_propagation();
            }
            return;
        }
        let (x, y) = (event.pointer.viewport_x, event.pointer.viewport_y);
        if self.pointer_word.is_some() {
            if let Some(word) = self.word_at_screen(arena, self_key, x, y) {
                self.select_words_to(word);
            }
        } else {
            let target = self.cursor_target_at_screen(arena, self_key, x, y);
            self.update_pointer_selection_with_affinity(target.char_index, target.affinity);
        }
        self.reveal_caret(control, arena);
        set_platform_ime_cursor_rect(self, &event.meta, arena);
        event.meta.stop_propagation();
        control.request_redraw();
    }

    fn dispatch_pointer_up(
        &mut self,
        event: &mut PointerUpEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        self_key: NodeKey,
    ) {
        if !self.pointer_selecting
            && self.with_scrollbars(|scrollbars, port| {
                scrollbars.pointer_up(port, event, control, self_key)
            })
        {
            event.meta.stop_propagation();
            return;
        }
        if event.pointer.button == Some(PointerButton::Left) {
            self.end_pointer_selection();
            control.release_pointer_capture(self_key);
            control.request_redraw();
        }
    }

    fn dispatch_click(
        &mut self,
        event: &mut crate::ui::ClickEvent,
        _control: &mut ViewportControl<'_>,
        _arena: &NodeArena,
        _self_key: NodeKey,
    ) {
        if !event.is_activation()
            && self.is_on_scrollbar(event.pointer.local_x, event.pointer.local_y)
        {
            event.meta.stop_propagation();
        }
    }

    fn dispatch_context_menu(
        &mut self,
        event: &mut crate::ui::ContextMenuEvent,
        _control: &mut ViewportControl<'_>,
        _arena: &NodeArena,
        _self_key: NodeKey,
    ) {
        if self.is_on_scrollbar(event.pointer.local_x, event.pointer.local_y) {
            event.meta.stop_propagation();
        }
    }

    fn dispatch_focus(
        &mut self,
        event: &mut FocusEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        self_key: NodeKey,
    ) {
        self.set_focused(true);
        self.mark_caret_scroll_pending();
        self.reveal_caret(control, arena);
        if !self.read_only {
            set_platform_ime(&event.meta, true);
        }
        set_platform_ime_cursor_rect(self, &event.meta, arena);
        // Resuming the same field must not run select-all / initialization again.
        if event.reason != crate::ui::FocusReason::WindowActivation
            && !self.on_focus_handlers.is_empty()
        {
            let mut focus_event = TextAreaFocusEvent {
                meta: event.meta.clone(),
            };
            for handler in &self.on_focus_handlers {
                handler.call(&mut focus_event);
            }
        }
        control.request_redraw();
    }

    fn dispatch_blur(
        &mut self,
        event: &mut BlurEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        self_key: NodeKey,
    ) {
        // Blur commits any in-flight preedit (v2 divergence from v1,
        // which dropped it) so the user's composing text isn't lost when
        // focus leaves. Selection clears + drag-select ends as in v1;
        // `set_focused(false)` already resets `pointer_selecting`.
        self.navigate_next_tab = false;
        self.set_focused(false);
        if event.reason == crate::ui::FocusReason::WindowDeactivation {
            // Only a platform commit confirms marked text during suspension.
            if self.clear_preedit() {
                self.route_preedit_to_runs(arena);
            }
            set_platform_ime(&event.meta, false);
            control.request_redraw();
            return;
        }
        self.clear_selection();
        if self.commit_preedit() {
            self.finish_edit(control, self_key);
        }
        self.route_preedit_to_runs(arena);
        set_platform_ime(&event.meta, false);
        for handler in &self.on_blur_handlers {
            handler.call(event);
        }
        control.request_redraw();
    }

    fn dispatch_key_down(
        &mut self,
        event: &mut KeyDownEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        self_key: NodeKey,
    ) {
        // Decision A7 / P4.1: keep keydown inert while the IME is composing.
        // Otherwise Enter / Backspace / arrows would mutate committed text
        // before the platform either commits or cancels the preedit.
        use crate::platform::input::Key;
        if event.key.is_composing || !self.ime_preedit.is_empty() {
            if event.key.key == Key::Tab {
                event.meta.mark_handled();
                event.meta.stop_propagation();
            }
            return;
        }
        if let Some(handler) = &self.on_key_down {
            handler.call(event);
            if event.meta.handled() || event.meta.default_prevented() {
                return;
            }
        }
        let key = event.key.key;
        let modifiers = event.key.modifiers;
        let shift = modifiers.shift();
        let indent = !self.read_only && self.indent_on_tab.unwrap_or(self.multiline);
        let escape_tab = self.navigate_next_tab;
        if !matches!(key, Key::ShiftLeft | Key::ShiftRight) {
            self.navigate_next_tab = false;
        }
        let shortcut = modifiers.ctrl() || modifiers.meta();
        let keys = control.default_shortcut();
        let word = modifiers.intersects(keys.word_modifiers);
        let line_jump = modifiers.intersects(keys.line_modifiers);
        let select_all = keys.has(&keys.select_all, key, modifiers);
        let mut handled = true;
        let content_revision = self.unified_ifc_source_revision.get();

        match key {
            _ if select_all => self.select_all(),
            Key::ArrowLeft => {
                if line_jump {
                    self.handle_visual_line_jump(arena, false, shift);
                } else if !shift && !word && self.selection_range_chars().is_some() {
                    let (start, _) = self.selection_range_chars().unwrap();
                    self.move_cursor_to(start);
                } else if shift && word {
                    self.extend_selection_word_left();
                } else if shift {
                    self.extend_selection_left();
                } else if word {
                    self.move_cursor_word_left();
                } else {
                    self.handle_horizontal_arrow(arena, false);
                }
            }
            Key::ArrowRight => {
                if line_jump {
                    self.handle_visual_line_jump(arena, true, shift);
                } else if !shift && !word && self.selection_range_chars().is_some() {
                    let (_, end) = self.selection_range_chars().unwrap();
                    self.move_cursor_to(end);
                } else if shift && word {
                    self.extend_selection_word_right();
                } else if shift {
                    self.extend_selection_right();
                } else if word {
                    self.move_cursor_word_right();
                } else {
                    self.handle_horizontal_arrow(arena, true);
                }
            }
            Key::ArrowUp => {
                if line_jump {
                    if shift {
                        self.extend_selection_to(0);
                    } else {
                        self.move_cursor_text_home();
                    }
                } else {
                    handled = self.handle_vertical_arrow(arena, VerticalDirection::Up, shift);
                }
            }
            Key::ArrowDown => {
                if line_jump {
                    let len = self.content_char_len();
                    if shift {
                        self.extend_selection_to(len);
                    } else {
                        self.move_cursor_text_end();
                    }
                } else {
                    handled = self.handle_vertical_arrow(arena, VerticalDirection::Down, shift);
                }
            }
            Key::Home => {
                if shortcut {
                    if shift {
                        self.extend_selection_to(0);
                    } else {
                        self.move_cursor_text_home();
                    }
                } else if shift {
                    self.extend_selection_line_home();
                } else {
                    self.move_cursor_line_home();
                }
            }
            Key::End => {
                if shortcut {
                    let len = self.content_char_len();
                    if shift {
                        self.extend_selection_to(len);
                    } else {
                        self.move_cursor_text_end();
                    }
                } else if shift {
                    self.extend_selection_line_end();
                } else {
                    self.move_cursor_line_end();
                }
            }
            Key::Backspace if !self.read_only => {
                if word {
                    self.delete_prev_word();
                } else {
                    self.delete_backspace();
                }
            }
            Key::Delete if !self.read_only => {
                if word {
                    self.delete_next_word();
                } else {
                    self.delete_forward();
                }
            }
            Key::Enter | Key::NumberPadEnter if !self.read_only && self.multiline => {
                self.insert_text("\n", EditKind::Single);
            }
            Key::Escape if indent && modifiers.none() => {
                self.navigate_next_tab = true;
                handled = false;
            }
            Key::Tab if indent && !escape_tab && !shortcut && !modifiers.alt() => {
                if shift {
                    self.outdent_lines();
                } else {
                    self.insert_text("    ", EditKind::Single);
                }
            }
            // Vertical motion + clipboard punted to a follow-up pass.
            _ => {
                handled = false;
            }
        }

        if self.unified_ifc_source_revision.get() != content_revision {
            self.finish_edit(control, self_key);
        }
        if handled {
            event.meta.mark_handled();
            self.mark_caret_scroll_pending();
            self.reveal_caret(control, arena);
            set_platform_ime_cursor_rect(self, &event.meta, arena);
            event.meta.stop_propagation();
            control.request_redraw();
        }
    }

    fn dispatch_text_input(
        &mut self,
        event: &mut TextInputEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        self_key: NodeKey,
    ) {
        if self.read_only {
            return;
        }
        if event.text.is_empty() {
            return;
        }
        // IME commits travel via both `ImeCommitEvent` *and* this event
        // (with `input_type=ImeCommit`). `dispatch_ime_commit` owns the
        // commit insert + preedit clear; skip this path so the text isn't
        // inserted twice.
        if matches!(event.input_type, InputType::ImeCommit) {
            event.meta.stop_propagation();
            return;
        }
        let had_preedit = self.clear_preedit();
        let kind = match event.input_type {
            InputType::Typing => EditKind::Typing,
            _ => EditKind::Single,
        };
        if self.insert_text(event.text.as_str(), kind) {
            self.finish_edit(control, self_key);
            if had_preedit {
                self.route_preedit_to_runs(arena);
            }
            self.reveal_caret(control, arena);
            set_platform_ime_cursor_rect(self, &event.meta, arena);
            event.meta.stop_propagation();
            control.request_redraw();
        }
    }

    fn dispatch_ime_preedit(
        &mut self,
        event: &mut ImePreeditEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        _self_key: NodeKey,
    ) {
        if self.read_only {
            return;
        }
        if event.text.is_empty() {
            self.clear_preedit();
        } else {
            self.set_preedit(event.text.clone(), event.cursor);
        }
        self.route_preedit_to_runs(arena);
        self.reveal_caret(control, arena);
        set_platform_ime_cursor_rect(self, &event.meta, arena);
        event.meta.stop_propagation();
        control.request_redraw();
    }

    fn dispatch_ime_commit(
        &mut self,
        event: &mut ImeCommitEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        self_key: NodeKey,
    ) {
        // Owns the commit pipeline: clear preedit state, insert committed
        // text, push preedit clearance to the target Run. The sibling
        // `TextInputEvent` (input_type=ImeCommit) is short-circuited in
        // `dispatch_text_input` so the text doesn't insert twice. Doing
        // the work here (rather than only in TextInputEvent) keeps the
        // commit atomic for callers that observe via this lifecycle event.
        if self.read_only {
            event.meta.stop_propagation();
            return;
        }
        self.clear_preedit();
        let inserted =
            !event.text.is_empty() && self.insert_text(event.text.as_str(), EditKind::Typing);
        if inserted {
            self.finish_edit(control, self_key);
        }
        self.route_preedit_to_runs(arena);
        self.reveal_caret(control, arena);
        set_platform_ime_cursor_rect(self, &event.meta, arena);
        event.meta.stop_propagation();
        control.request_redraw();
    }

    fn dispatch_ime_enabled(
        &mut self,
        event: &mut ImeEnabledEvent,
        _control: &mut ViewportControl<'_>,
        _arena: &NodeArena,
        _self_key: NodeKey,
    ) {
        // Lifecycle observability hook: nothing to mutate at start of
        // composition. Stop propagation so ancestors can't double-handle
        // the IME session belonging to this TextArea.
        set_platform_ime_cursor_rect(self, &event.meta, _arena);
        event.meta.stop_propagation();
    }

    fn dispatch_ime_disabled(
        &mut self,
        event: &mut ImeDisabledEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        _self_key: NodeKey,
    ) {
        // Composition ended without a separate commit (cancel / focus
        // change / disable). Drop any half-built preedit so the next
        // session starts clean.
        if self.clear_preedit() {
            self.route_preedit_to_runs(arena);
            control.request_redraw();
        }
        event.meta.stop_propagation();
    }

    fn dispatch_copy(
        &mut self,
        event: &mut CopyEvent,
        _control: &mut ViewportControl<'_>,
        _arena: &NodeArena,
        _self_key: NodeKey,
    ) {
        if let Some(text) = self.selected_text() {
            event.data.set_text(text);
        }
        event.meta.stop_propagation();
    }

    fn dispatch_cut(
        &mut self,
        event: &mut CutEvent,
        control: &mut ViewportControl<'_>,
        _arena: &NodeArena,
        self_key: NodeKey,
    ) {
        let Some(text) = self.selected_text() else {
            event.meta.stop_propagation();
            return;
        };
        event.data.set_text(text);
        if !self.read_only {
            if self.delete_selected_text() {
                self.finish_edit(control, self_key);
            }
            control.request_redraw();
        }
        event.meta.stop_propagation();
    }

    fn dispatch_paste(
        &mut self,
        event: &mut PasteEvent,
        control: &mut ViewportControl<'_>,
        arena: &NodeArena,
        self_key: NodeKey,
    ) {
        if self.read_only {
            event.meta.stop_propagation();
            return;
        }
        let Some(text) = event.data.text() else {
            event.meta.stop_propagation();
            return;
        };
        if text.is_empty() {
            event.meta.stop_propagation();
            return;
        }
        if self.insert_text(&text, EditKind::Single) {
            self.finish_edit(control, self_key);
            self.reveal_caret(control, arena);
            set_platform_ime_cursor_rect(self, &event.meta, arena);
            control.request_redraw();
        }
        event.meta.stop_propagation();
    }
}
