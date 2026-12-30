//! Edit primitives — insert / delete / normalize / max_length / binding sync.
//!
//! All ops mutate `content` + `cursor_char` + selection at the **root** char
//! index level (decision A9), through `replace_chars` in `undo.rs`. They mark
//! `children_dirty` so the next frame makes what is shown again, and
//! `dirty_flags |= ALL` so layout reshapes.
//! Direction-preserving selection (decision: v2 fixes v1's anchor/focus
//! min/max bug) is honored — none of the ops collapse the anchor/focus pair
//! before clearing.

use std::ops::Range;

use crate::platform::word_segmenter::word_segmenter;
use crate::ui::{EventMeta, TextChangeCause, TextChangeEvent};
use crate::view::base_component::DirtyFlags;
use crate::view::node_arena::NodeKey;

use super::TextArea;
use super::undo::EditKind;

impl TextArea {
    /// Snapshot the currently-selected range as `(start, end)` *sorted*.
    /// Direction is preserved on the underlying `selection_anchor_char` /
    /// `selection_focus_char` fields — callers that need direction read
    /// those directly. Returns `None` when no selection or zero-length.
    pub(super) fn selection_range_chars(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor_char?;
        let focus = self.selection_focus_char?;
        if anchor == focus {
            return None;
        }
        Some((anchor.min(focus), anchor.max(focus)))
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection_range_chars()?;
        let start_byte = byte_index_at_char(&self.content, start);
        let end_byte = byte_index_at_char(&self.content, end);
        Some(self.content[start_byte..end_byte].to_string())
    }

    /// Delete the active selection range. Returns true if anything was
    /// deleted. Cursor lands at `start`; selection cleared.
    pub(super) fn delete_selected_text(&mut self) -> bool {
        let Some((start, end)) = self.selection_range_chars() else {
            return false;
        };
        self.replace_chars(start..end, "", EditKind::Single);
        true
    }

    /// Puts `text` in place of the selection, or at the cursor. Honors
    /// `multiline` (collapses `\n`s to space when single-line) and
    /// `max_length`.
    pub(super) fn insert_text(&mut self, text: &str, kind: EditKind) -> bool {
        let (start, end) = self
            .selection_range_chars()
            .unwrap_or((self.cursor_char, self.cursor_char));
        let mut incoming = normalize_multiline(text, self.multiline);
        if let Some(limit) = self.max_length {
            let kept = self.content.chars().count() - (end - start);
            incoming = truncate_to_chars(&incoming, limit.saturating_sub(kept));
        }
        if start == end && incoming.is_empty() {
            return false;
        }
        let kind = match incoming.contains('\n') {
            true => EditKind::Single,
            false => kind,
        };
        self.replace_chars(start..end, &incoming, kind);
        true
    }

    /// Remove at most one indentation level per selected line. Keep selection
    /// direction and cursor offsets in characters, including after non-ASCII text.
    pub(super) fn outdent_lines(&mut self) {
        let (start, end) = self
            .selection_range_chars()
            .unwrap_or((self.cursor_char, self.cursor_char));
        let first_char = self.line_start_at(start);
        let line_start = byte_index_at_char(&self.content, first_char);
        let mut line_char = first_char;
        let mut removed = 0;
        let mut updated = String::new();
        let mut caret = self.caret();
        for line in self.content[line_start..].split_inclusive('\n') {
            if line_char >= end && line_char != start {
                break;
            }
            let indent = if line.starts_with('\t') {
                1
            } else {
                line.bytes().take(4).take_while(|&b| b == b' ').count()
            };
            // What is in an atom is not seen, nor is a line that starts there.
            let starts = line_char == first_char || !self.holds_atom(&(line_char - 1..line_char));
            let trim = (line_char..line_char + indent)
                .take_while(|&at| starts && !self.holds_atom(&(at..at + 1)))
                .count();
            if trim > 0 {
                let adjust = |n: usize| n - n.saturating_sub(line_char - removed).min(trim);
                caret.cursor = adjust(caret.cursor);
                caret.selection = caret
                    .selection
                    .map(|(anchor, focus)| (adjust(anchor), adjust(focus)));
                removed += trim;
            }
            updated.push_str(&line[trim..]);
            line_char += line.chars().count();
        }
        if removed != 0 {
            self.replace_chars_to(first_char..line_char, &updated, EditKind::Single, caret);
        }
    }

    /// An atom is a step of its own to undo.
    fn delete_chars(&mut self, range: Range<usize>, kind: EditKind) {
        let kind = match self.holds_atom(&range) {
            true => EditKind::Single,
            false => kind,
        };
        self.replace_chars(range, "", kind);
    }

    pub(super) fn delete_backspace(&mut self) -> bool {
        if self.delete_selected_text() {
            return true;
        }
        if self.cursor_char == 0 {
            return false;
        }
        let target = self.prev_character_at(self.cursor_char);
        self.delete_chars(target..self.cursor_char, EditKind::DeleteBackward);
        true
    }

    pub(super) fn delete_forward(&mut self) -> bool {
        if self.delete_selected_text() {
            return true;
        }
        let len = self.content.chars().count();
        if self.cursor_char >= len {
            return false;
        }
        let target = self.next_character_at(self.cursor_char);
        self.delete_chars(self.cursor_char..target, EditKind::DeleteForward);
        true
    }

    /// Word-granular backspace (Alt+Backspace on macOS, Ctrl+Backspace on
    /// Win/Linux). Falls through to selection-delete when a range is
    /// active, mirroring `delete_backspace`.
    pub(super) fn delete_prev_word(&mut self) -> bool {
        if self.delete_selected_text() {
            return true;
        }
        if self.cursor_char == 0 {
            return false;
        }
        let target = self.prev_word_boundary_at(self.cursor_char);
        if target >= self.cursor_char {
            return false;
        }
        self.delete_chars(target..self.cursor_char, EditKind::DeleteBackward);
        true
    }

    /// Word-granular forward delete (Alt+Delete on macOS, Ctrl+Delete on
    /// Win/Linux).
    pub(super) fn delete_next_word(&mut self) -> bool {
        if self.delete_selected_text() {
            return true;
        }
        let len = self.content.chars().count();
        if self.cursor_char >= len {
            return false;
        }
        let target = self.next_word_boundary_at(self.cursor_char);
        if target <= self.cursor_char {
            return false;
        }
        self.delete_chars(self.cursor_char..target, EditKind::DeleteForward);
        true
    }

    /// Apply an externally-set content (e.g. the bound `Binding<String>`
    /// changed elsewhere). Cursor / selection clamped, ime preedit cleared.
    /// Skips work if the value already matches to avoid spurious dirty.
    pub(super) fn set_content_from_external(&mut self, value: String) -> bool {
        if self.content == value {
            return false;
        }
        let normalized = normalize_multiline(&value, self.multiline);
        let normalized = match self.max_length {
            Some(limit) => truncate_to_chars(&normalized, limit),
            None => normalized,
        };
        if self.content == normalized {
            return false;
        }
        self.content = normalized;
        self.atoms.clear();
        let len = self.content.chars().count();
        self.cursor_char = self.cursor_char.min(len);
        self.clear_selection();
        self.ime_preedit.clear();
        self.ime_preedit_cursor = None;
        self.mark_content_dirty();
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.mark_caret_scroll_pending();
        true
    }

    /// Brings content that came with the first props into the form edits keep.
    pub(crate) fn normalize_content(&mut self) {
        if self.content.contains(['\r', '\n']) {
            self.content = normalize_multiline(&self.content, self.multiline);
        }
        if let Some(limit) = self.max_length {
            self.content = truncate_to_chars(&self.content, limit);
        }
    }

    /// Apply a new character limit to the live value. The cold conversion
    /// path truncates after ingesting all props, so the incremental path must
    /// perform the same normalization when the limit is lowered.
    pub(super) fn set_max_length(&mut self, max_length: Option<usize>) -> bool {
        self.max_length = max_length;
        let Some(limit) = max_length else {
            return false;
        };
        if self.content.chars().count() <= limit {
            return false;
        }

        self.content = truncate_to_chars(&self.content, limit);
        self.atoms.clear();
        self.cursor_char = self.cursor_char.min(limit);
        self.clear_selection();
        self.ime_preedit.clear();
        self.ime_preedit_cursor = None;
        self.mark_content_dirty();
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.mark_caret_scroll_pending();
        self.sync_bound_text();
        true
    }

    /// Push the current `content` into the bound `Binding<String>` if any.
    /// Skip if values already match to avoid Binding-set churn cycles.
    pub(super) fn sync_bound_text(&self) {
        let Some(binding) = self.text_binding.as_ref() else {
            return;
        };
        if binding.get_committed() != self.content {
            binding.set(self.content.clone());
            self.bound_text_written.set(crate::ui::current_event());
        }
    }

    /// Takes over what was written to the binding since the last frame.
    pub(super) fn read_bound_text(&mut self) {
        let event = crate::ui::current_event();
        if event.is_some() && self.bound_text_written.get() == event {
            return;
        }
        if let Some(text) = self.text_binding.as_ref().map(|b| b.get_committed()) {
            self.set_content_from_external(text);
        }
    }

    pub(super) fn notify_change_handlers(&self, cause: TextChangeCause) {
        if self.on_change_handlers.is_empty() {
            return;
        }
        let mut event = TextChangeEvent {
            meta: EventMeta::new(NodeKey::default()),
            value: self.content.clone(),
            cause,
        };
        for handler in &self.on_change_handlers {
            handler.call(&mut event);
        }
    }

    pub(super) fn clear_selection(&mut self) {
        self.selection_anchor_char = None;
        self.selection_focus_char = None;
    }

    pub(super) fn clear_vertical_goal(&mut self) {
        self.vertical_cursor_x = None;
        // Caret affinity is a sticky bit owned by the cursor position;
        // every horizontal / arbitrary cursor move that already clears
        // sticky-x should also reset affinity to Downstream. Cmd+Right
        // (and similar wrap-tail navigations) reapply Upstream *after*
        // the move so the override survives this reset.
        self.cursor_affinity =
            crate::view::base_component::text_area::caret_map::CaretAffinity::Downstream;
    }

    pub(super) fn mark_caret_scroll_pending(&mut self) {
        self.pending_caret_scroll = true;
        self.dirty_flags = self.dirty_flags.union(DirtyFlags::PLACE);
    }

    pub(super) fn reset_caret_blink(&mut self) {
        self.caret_visible = self.is_focused && self.layout_state.should_render;
        self.caret_blink_epoch = None;
        self.dirty_flags = self.dirty_flags.union(DirtyFlags::PAINT);
    }

    /// What is shown has to be made again. That is up to the next layout, and
    /// what was laid out stays until then.
    pub(super) fn mark_content_dirty(&mut self) {
        self.children_dirty = true;
        self.dirty_flags = self.dirty_flags.union(DirtyFlags::ALL);
    }
}

/// Gives every line break one form, or leaves none in a single line.
pub(super) fn normalize_multiline(text: &str, multiline: bool) -> String {
    let line_break = if multiline { "\n" } else { " " };
    let mut normalized = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['\r', '\n']) {
        normalized.push_str(&rest[..at]);
        normalized.push_str(line_break);
        rest = &rest[at..];
        rest = rest.strip_prefix("\r\n").unwrap_or(&rest[1..]);
    }
    normalized.push_str(rest);
    normalized
}

/// The start of `value`, up to `max_chars` and without part of a character
/// that is made of several.
pub(super) fn truncate_to_chars(value: &str, max_chars: usize) -> String {
    let end = byte_index_at_char(value, max_chars);
    if end == value.len() || value.is_ascii() {
        return value[..end].to_string();
    }
    let boundaries = word_segmenter().grapheme_boundaries_byte_indices(value);
    let kept = boundaries.partition_point(|&boundary| boundary <= end);
    value[..kept.checked_sub(1).map_or(0, |last| boundaries[last])].to_string()
}

pub(super) fn byte_index_at_char(value: &str, char_index: usize) -> usize {
    if char_index == 0 {
        return 0;
    }
    value
        .char_indices()
        .nth(char_index)
        .map(|(idx, _)| idx)
        .unwrap_or(value.len())
}

#[cfg(test)]
mod tests;
