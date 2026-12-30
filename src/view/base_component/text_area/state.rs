//! Cursor / selection setters. Decision A9: char index lives at the root
//! TextArea; children carry no cursor or selection state. Decision (v2):
//! `selection_anchor_char` / `selection_focus_char` preserve direction —
//! callers that need the sorted range use `selection_range_chars`.
//!
//! Vertical cursor movement (Up/Down with sticky-x) and visual-line Home/End
//! need glyph metrics and live in `events.rs` where
//! arena access is in scope. State.rs stays glyph-free.

use std::ops::Range;

use crate::platform::word_segmenter::{next_word_boundary, prev_word_boundary, word_segmenter};
use crate::view::base_component::DirtyFlags;

use super::TextArea;
use super::caret_map::CaretAffinity;
use super::edit::{byte_index_at_char, normalize_multiline};
use super::undo::EditKind;

impl TextArea {
    pub(super) fn content_char_len(&self) -> usize {
        self.content.chars().count()
    }

    pub(super) fn clamp_char(&self, char_index: usize) -> usize {
        char_index.min(self.content_char_len())
    }

    /// Move cursor to `char_index`, clearing any selection.
    pub(super) fn move_cursor_to(&mut self, char_index: usize) {
        self.cursor_char = self.clamp_char(char_index);
        self.clear_selection();
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.mark_caret_scroll_pending();
    }

    /// Where the line starts that `at` is on. The line breaks in an atom are
    /// not seen, so they end no line.
    pub(super) fn line_start_at(&self, at: usize) -> usize {
        let before = &self.content[..byte_index_at_char(&self.content, at)];
        let chars = std::iter::zip(before.chars().rev(), (0..at).rev());
        chars
            .filter(|&(ch, _)| ch == '\n')
            .find(|&(_, at)| !self.holds_atom(&(at..at + 1)))
            .map_or(0, |(_, at)| at + 1)
    }

    /// The same of where it ends, ahead of the line break.
    pub(super) fn line_end_at(&self, at: usize) -> usize {
        let after = &self.content[byte_index_at_char(&self.content, at)..];
        std::iter::zip(after.chars(), at..)
            .filter(|&(ch, _)| ch == '\n')
            .find(|&(_, at)| !self.holds_atom(&(at..at + 1)))
            .map_or_else(|| self.content_char_len(), |(_, at)| at)
    }

    /// Move cursor to start of current paragraph (preceding `\n` boundary
    /// or 0). Visual-line aware Home is a P3.3 concern (needs glyph info).
    pub(super) fn move_cursor_line_home(&mut self) {
        self.cursor_char = self.line_start_at(self.clamp_char(self.cursor_char));
        self.clear_selection();
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.mark_caret_scroll_pending();
    }

    pub(super) fn move_cursor_line_end(&mut self) {
        self.cursor_char = self.line_end_at(self.clamp_char(self.cursor_char));
        self.clear_selection();
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.mark_caret_scroll_pending();
    }

    pub(super) fn move_cursor_text_home(&mut self) {
        self.cursor_char = 0;
        self.clear_selection();
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.mark_caret_scroll_pending();
    }

    pub(super) fn move_cursor_text_end(&mut self) {
        self.cursor_char = self.content_char_len();
        self.clear_selection();
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.mark_caret_scroll_pending();
    }

    /// Shift+arrow / drag-extend semantics. Anchor is set once (at the
    /// cursor position before the first extend), focus tracks subsequent
    /// updates. Cursor follows focus. **Direction preserved.**
    pub(super) fn extend_selection_to(&mut self, focus_char: usize) {
        let focus = self.clamp_char(focus_char);
        if self.selection_anchor_char.is_none() {
            self.selection_anchor_char = Some(self.cursor_char);
        }
        self.selection_focus_char = Some(focus);
        self.cursor_char = focus;
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.mark_caret_scroll_pending();
    }

    pub(super) fn extend_selection_left(&mut self) -> bool {
        if self.cursor_char == 0 {
            return false;
        }
        self.extend_selection_to(self.prev_character_at(self.cursor_char));
        true
    }

    pub(super) fn extend_selection_right(&mut self) -> bool {
        if self.cursor_char >= self.content_char_len() {
            return false;
        }
        self.extend_selection_to(self.next_character_at(self.cursor_char));
        true
    }

    /// Where what is seen as one character starts, ahead of `from`. An emoji or
    /// a letter with an accent may be several chars.
    pub(super) fn prev_character_at(&self, from: usize) -> usize {
        let end = byte_index_at_char(&self.content, from);
        let before = &self.content[..end];
        let paragraph = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
        if paragraph.is_ascii() {
            return self.before_atom(from.saturating_sub(1));
        }
        // What follows may belong to the last character here, but not start it.
        let start = word_segmenter()
            .grapheme_boundaries_byte_indices(paragraph)
            .into_iter()
            .rfind(|&boundary| boundary < paragraph.len())
            .unwrap_or(0);
        self.before_atom(from - paragraph[start..].chars().count())
    }

    /// Where what is seen as one character ends, after `from`.
    pub(super) fn next_character_at(&self, from: usize) -> usize {
        let rest = &self.content[byte_index_at_char(&self.content, from)..];
        let paragraph = &rest[..rest.find('\n').unwrap_or(rest.len())];
        if paragraph.is_ascii() {
            return self.after_atom((from + 1).min(self.content_char_len()));
        }
        let end = word_segmenter()
            .grapheme_boundaries_byte_indices(paragraph)
            .into_iter()
            .find(|&boundary| boundary > 0)
            .unwrap_or(paragraph.len());
        self.after_atom(from + paragraph[..end].chars().count())
    }

    /// macOS Option+Left target: nearest word START strictly before
    /// `cursor_char`. Routes through the process-wide
    /// `rfgui-segmenter` system segmenter; when no OS-native segmenter
    /// is available for the target, `rfgui-segmenter` falls back to its
    /// Unicode rule based implementation.
    pub(super) fn prev_word_boundary_at(&self, from: usize) -> usize {
        self.before_atom(prev_word_boundary(&self.content, word_segmenter(), from))
    }

    pub(super) fn next_word_boundary_at(&self, from: usize) -> usize {
        self.after_atom(next_word_boundary(&self.content, word_segmenter(), from))
    }

    /// The word that holds the char at `at`, or the blanks between two words.
    /// It never goes past the end of the line of text. An atom is a word.
    pub(super) fn word_range_at(&self, at: usize) -> Range<usize> {
        let at = self.clamp_char(at);
        let next_atom = self.atoms.partition_point(|atom| atom.end <= at);
        if let Some(atom) = self.atoms.get(next_atom).filter(|atom| atom.contains(&at)) {
            return atom.clone();
        }
        let byte = byte_index_at_char(&self.content, at);
        let (before, after) = self.content.split_at(byte);
        let start = before.rfind('\n').map_or(0, |newline| newline + 1);
        let end = byte + after.find('\n').unwrap_or(after.len());
        let paragraph = &self.content[start..end];
        let bounds = word_segmenter().word_boundaries_byte_indices(paragraph);
        let mut to = bounds.partition_point(|&bound| bound <= byte - start);
        if to == 0 || to == bounds.len() {
            return at..at;
        }
        let mut from = to - 1;
        let is_blank = |from: usize, to: usize| {
            paragraph[bounds[from]..bounds[to]]
                .chars()
                .all(char::is_whitespace)
        };
        if is_blank(from, to) {
            while from > 0 && is_blank(from - 1, from) {
                from -= 1;
            }
            while to + 1 < bounds.len() && is_blank(to, to + 1) {
                to += 1;
            }
        }
        let first = at - paragraph[bounds[from]..byte - start].chars().count();
        let last = first + paragraph[bounds[from]..bounds[to]].chars().count();
        // The word ends where an atom next to it starts.
        let from = next_atom
            .checked_sub(1)
            .map_or(first, |index| self.atoms[index].end);
        let to = self.atoms.get(next_atom).map_or(last, |atom| atom.start);
        first.max(from)..last.min(to)
    }

    pub(super) fn move_cursor_word_left(&mut self) -> bool {
        let target = self.prev_word_boundary_at(self.cursor_char);
        if target == self.cursor_char {
            return false;
        }
        self.move_cursor_to(target);
        true
    }

    pub(super) fn move_cursor_word_right(&mut self) -> bool {
        let target = self.next_word_boundary_at(self.cursor_char);
        if target == self.cursor_char {
            return false;
        }
        self.move_cursor_to(target);
        true
    }

    pub(super) fn extend_selection_word_left(&mut self) -> bool {
        let target = self.prev_word_boundary_at(self.cursor_char);
        if target == self.cursor_char {
            return false;
        }
        self.extend_selection_to(target);
        true
    }

    pub(super) fn extend_selection_word_right(&mut self) -> bool {
        let target = self.next_word_boundary_at(self.cursor_char);
        if target == self.cursor_char {
            return false;
        }
        self.extend_selection_to(target);
        true
    }

    pub(super) fn extend_selection_line_home(&mut self) {
        self.extend_selection_to(self.line_start_at(self.clamp_char(self.cursor_char)));
    }

    pub(super) fn extend_selection_line_end(&mut self) {
        self.extend_selection_to(self.line_end_at(self.clamp_char(self.cursor_char)));
    }

    /// Pointer-drag selection start: collapse selection at `at`, mark
    /// pointer_selecting. The pointer-move handler then calls
    /// `update_pointer_selection` to extend.
    pub(super) fn start_pointer_selection_with_affinity(
        &mut self,
        at: usize,
        affinity: CaretAffinity,
    ) {
        let at = self.clamp_char(at);
        self.cursor_char = at;
        self.selection_anchor_char = Some(at);
        self.selection_focus_char = Some(at);
        self.pointer_selecting = true;
        self.pointer_word = None;
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.cursor_affinity = affinity;
        self.mark_caret_scroll_pending();
    }

    /// Selects a word, or on from the one a double-click selected to `word`.
    pub(super) fn select_words_to(&mut self, word: Range<usize>) {
        let first = self
            .pointer_word
            .get_or_insert_with(|| word.clone())
            .clone();
        if word.start < first.start {
            self.select_range(first.end, word.start);
            self.cursor_affinity = CaretAffinity::Downstream;
        } else {
            self.select_range(first.start, word.end.max(first.end));
            // The end of a word stays on the line of the word.
            self.cursor_affinity = CaretAffinity::Upstream;
        }
    }

    pub(super) fn update_pointer_selection_with_affinity(
        &mut self,
        focus: usize,
        affinity: CaretAffinity,
    ) {
        if !self.pointer_selecting {
            return;
        }
        let focus = self.clamp_char(focus);
        self.selection_focus_char = Some(focus);
        self.cursor_char = focus;
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.cursor_affinity = affinity;
        self.mark_caret_scroll_pending();
    }

    pub(super) fn end_pointer_selection(&mut self) {
        self.pointer_selecting = false;
        // Collapse zero-length selection so subsequent caret-only edits
        // don't trip the delete-selection branch.
        if let (Some(anchor), Some(focus)) = (self.selection_anchor_char, self.selection_focus_char)
            && anchor == focus
        {
            self.clear_selection();
        }
    }

    pub fn select_all(&mut self) {
        let len = self.content_char_len();
        self.select_range(0, len);
    }

    pub fn select_range(&mut self, anchor: usize, focus: usize) {
        let len = self.content_char_len();
        let anchor = anchor.min(len);
        let focus = focus.min(len);
        let (anchor, focus) = self.selection_around_atoms(anchor, focus);
        self.selection_anchor_char = Some(anchor);
        self.selection_focus_char = Some(focus);
        self.cursor_char = focus;
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.mark_caret_scroll_pending();
    }

    /// Replace the active IME preedit text (decision A7). Returns `true`
    /// if anything actually changed. `\n` is collapsed to space when
    /// `multiline=false` to mirror v1 behaviour.
    pub(super) fn set_preedit(&mut self, text: String, cursor: Option<(usize, usize)>) -> bool {
        let normalized = normalize_multiline(&text, self.multiline);
        if self.ime_preedit == normalized && self.ime_preedit_cursor == cursor {
            return false;
        }
        self.children_dirty = true;
        self.ime_preedit = normalized;
        self.ime_preedit_cursor = cursor;
        self.update_shown_preedit();
        self.dirty_flags = self.dirty_flags.union(DirtyFlags::ALL);
        self.reset_caret_blink();
        self.mark_caret_scroll_pending();
        true
    }

    /// Commit the active preedit by inserting it into `content` and
    /// clearing preedit state. Mirrors v1's
    /// `commit_preedit_preserving_render_fragments`. Returns `true` if
    /// any text was actually inserted.
    pub(super) fn commit_preedit(&mut self) -> bool {
        if self.ime_preedit.is_empty() {
            self.clear_preedit();
            return false;
        }
        let text = std::mem::take(&mut self.ime_preedit);
        self.ime_preedit_cursor = None;
        self.update_shown_preedit();
        self.dirty_flags = self.dirty_flags.union(DirtyFlags::ALL);
        self.insert_text(&text, EditKind::Typing)
    }

    pub(super) fn clear_preedit(&mut self) -> bool {
        if self.ime_preedit.is_empty() && self.ime_preedit_cursor.is_none() {
            return false;
        }
        self.children_dirty = true;
        self.ime_preedit.clear();
        self.ime_preedit_cursor = None;
        self.update_shown_preedit();
        self.dirty_flags = self.dirty_flags.union(DirtyFlags::ALL);
        true
    }

    #[cfg(test)]
    pub(crate) fn commit_preedit_for_paint_test(&mut self) -> bool {
        self.commit_preedit()
    }

    #[cfg(test)]
    pub(crate) fn clear_preedit_for_paint_test(&mut self) -> bool {
        self.clear_preedit()
    }

    pub(super) fn set_focused(&mut self, focused: bool) -> bool {
        if self.is_focused == focused {
            return false;
        }
        self.is_focused = focused;
        self.reset_caret_blink();
        if !focused {
            self.pointer_selecting = false;
            // Editor blur: keep selection visible? v1 keeps it. Match v1.
        }
        true
    }
}

#[cfg(test)]
mod tests;
