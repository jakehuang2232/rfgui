//! What an edit replaced, so that it can be taken back.

use super::TextArea;
use super::edit::byte_index_at_char;
use crate::time::{Duration, Instant};
use crate::ui::{TextChangeCause, UndoCommand, UndoContext, UndoResult};
use crate::view::node_arena::NodeKey;
use crate::view::viewport::ViewportControl;
use std::any::Any;
use std::ops::Range;

/// Typing goes on in one step until it rests this long.
const TYPING_PAUSE: Duration = Duration::from_secs(1);

/// What an edit continues when it follows another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditKind {
    /// Characters that were typed or composed.
    Typing,
    DeleteBackward,
    DeleteForward,
    /// A step of its own.
    Single,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Caret {
    pub(super) cursor: usize,
    pub(super) selection: Option<(usize, usize)>,
}

impl Caret {
    pub(super) fn at(cursor: usize) -> Self {
        Self {
            cursor,
            selection: None,
        }
    }
}

/// One replaced stretch of text. Positions count characters.
#[derive(Debug)]
pub(super) struct TextEdit {
    start: usize,
    removed: String,
    inserted: String,
    before: Caret,
    after: Caret,
    kind: EditKind,
    made: Instant,
}

impl TextArea {
    pub(super) fn caret(&self) -> Caret {
        Caret {
            cursor: self.cursor_char,
            selection: self.selection_anchor_char.zip(self.selection_focus_char),
        }
    }

    /// Every edit of the user goes through here. The caret lands behind
    /// `text`.
    pub(super) fn replace_chars(&mut self, range: Range<usize>, text: &str, kind: EditKind) {
        let after = Caret::at(range.start + text.chars().count());
        self.replace_chars_to(range, text, kind, after);
    }

    /// Like [`Self::replace_chars`], with the caret going to `after`.
    pub(super) fn replace_chars_to(
        &mut self,
        range: Range<usize>,
        text: &str,
        kind: EditKind,
        after: Caret,
    ) {
        let before = self.caret();
        let removed = self.splice(range.clone(), text, after);
        self.unrecorded_edits.push(TextEdit {
            start: range.start,
            removed,
            inserted: text.to_string(),
            before,
            after,
            kind,
            made: crate::ui::now(),
        });
    }

    /// Returns what was at `range`.
    fn splice(&mut self, range: Range<usize>, text: &str, caret: Caret) -> String {
        let start = byte_index_at_char(&self.content, range.start);
        let end = start + byte_index_at_char(&self.content[start..], range.len());
        let removed = self.content[start..end].to_string();
        self.content.replace_range(start..end, text);
        self.move_atoms(&range, text.chars().count());
        self.cursor_char = caret.cursor;
        (self.selection_anchor_char, self.selection_focus_char) = caret.selection.unzip();
        self.mark_content_dirty();
        self.reset_caret_blink();
        self.clear_vertical_goal();
        self.mark_caret_scroll_pending();
        self.sync_bound_text();
        removed
    }

    /// Records the edits of this event, then tells the change handlers. A
    /// handler that records something of its own adds it to the same step.
    pub(super) fn finish_edit(&mut self, control: &mut ViewportControl<'_>, self_key: NodeKey) {
        for edit in std::mem::take(&mut self.unrecorded_edits) {
            control.push_undo(self_key, edit);
        }
        self.notify_change_handlers(TextChangeCause::Edit);
    }

    /// Whether `text` is at `start`, and `new` may take its place.
    fn can_replace(&self, start: usize, text: &str, new: &str) -> bool {
        let len = self.content.chars().count();
        let at = byte_index_at_char(&self.content, start);
        if start > len || !self.content[at..].starts_with(text) {
            return false;
        }
        let new_len = len - text.chars().count() + new.chars().count();
        self.max_length.is_none_or(|limit| new_len <= limit)
            && (self.multiline || !new.contains('\n'))
    }
}

impl TextEdit {
    /// Puts `new` where `old` is, as if the caret had never left.
    fn replay(
        &self,
        cx: &mut UndoContext<'_, '_>,
        (old, new, caret): (&str, &str, Caret),
        cause: TextChangeCause,
    ) -> UndoResult {
        let Some(node) = cx.node() else {
            return UndoResult::Stale;
        };
        cx.with_element(|area: &mut TextArea, control, arena| {
            if area.read_only || !area.ime_preedit.is_empty() || !arena.interactive(node) {
                return UndoResult::Blocked;
            }
            area.read_bound_text();
            // Something else has written to the text since.
            if !area.can_replace(self.start, old, new) {
                return UndoResult::Stale;
            }
            area.splice(self.start..self.start + old.chars().count(), new, caret);
            area.notify_change_handlers(cause);
            area.reveal_caret(control, arena);
            if !area.is_focused && arena.interaction_state(node).focusable {
                control.set_focus(Some(node));
            }
            control.request_redraw();
            UndoResult::Done
        })
        .unwrap_or(UndoResult::Stale)
    }
}

impl UndoCommand for TextEdit {
    fn undo(&mut self, cx: &mut UndoContext<'_, '_>) -> UndoResult {
        let change = (&*self.inserted, &*self.removed, self.before);
        self.replay(cx, change, TextChangeCause::Undo)
    }

    fn redo(&mut self, cx: &mut UndoContext<'_, '_>) -> UndoResult {
        let change = (&*self.removed, &*self.inserted, self.after);
        self.replay(cx, change, TextChangeCause::Redo)
    }

    fn can_merge(&self, next: &dyn UndoCommand) -> bool {
        let next: &dyn Any = next;
        next.downcast_ref::<Self>().is_some_and(|next| {
            self.kind == next.kind
                && self.kind != EditKind::Single
                && self.after == next.before
                && next.before.selection.is_none()
                && next.made.saturating_duration_since(self.made) <= TYPING_PAUSE
        })
    }

    fn merge(&mut self, next: Box<dyn UndoCommand>) {
        let next: Box<dyn Any> = next;
        let Ok(next) = next.downcast::<Self>() else {
            return;
        };
        // The caret did not move in between, so the two meet at it.
        match self.kind {
            EditKind::DeleteBackward => self.removed.insert_str(0, &next.removed),
            _ => self.removed.push_str(&next.removed),
        }
        self.inserted.push_str(&next.inserted);
        self.start = self.start.min(next.start);
        self.after = next.after;
        self.made = next.made;
    }
}

#[cfg(test)]
mod tests;
