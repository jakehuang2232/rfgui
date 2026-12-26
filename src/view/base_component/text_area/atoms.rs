//! Parts of the text that count as one character: see
//! [`super::TextAreaRenderString::atom`]. The caret and the ends of the
//! selection are only ever next to them.

use std::ops::Range;

use super::TextArea;

impl TextArea {
    /// The atom `at` is inside of, with text of it on both sides.
    fn atom_around(&self, at: usize) -> Option<&Range<usize>> {
        let after = self.atoms.partition_point(|atom| atom.end <= at);
        self.atoms.get(after).filter(|atom| atom.start < at)
    }

    /// `at`, or the start of the atom it is inside of.
    pub(super) fn before_atom(&self, at: usize) -> usize {
        self.atom_around(at).map_or(at, |atom| atom.start)
    }

    /// `at`, or the end of the atom it is inside of.
    pub(super) fn after_atom(&self, at: usize) -> usize {
        self.atom_around(at).map_or(at, |atom| atom.end)
    }

    /// Whether some of `range` is an atom.
    pub(super) fn holds_atom(&self, range: &Range<usize>) -> bool {
        let first = self.atoms.partition_point(|atom| atom.end <= range.start);
        self.atoms
            .get(first)
            .is_some_and(|atom| atom.start < range.end)
    }

    /// The ends of a selection, with every atom in it as a whole.
    pub(super) fn selection_around_atoms(&self, anchor: usize, focus: usize) -> (usize, usize) {
        if focus < anchor {
            (self.after_atom(anchor), self.before_atom(focus))
        } else if anchor < focus {
            (self.before_atom(anchor), self.after_atom(focus))
        } else {
            (self.after_atom(anchor), self.after_atom(focus))
        }
    }

    /// Takes over the atoms of the text as it is now.
    pub(super) fn set_atoms(&mut self, atoms: Vec<Range<usize>>) {
        self.atoms = atoms;
        self.cursor_char = self.after_atom(self.cursor_char);
        if let Some((anchor, focus)) = self.selection_anchor_char.zip(self.selection_focus_char) {
            let (anchor, focus) = self.selection_around_atoms(anchor, focus);
            self.selection_anchor_char = Some(anchor);
            self.selection_focus_char = Some(focus);
            self.cursor_char = focus;
        }
    }

    /// Follows an edit until the text is rendered again.
    pub(super) fn move_atoms(&mut self, replaced: &Range<usize>, inserted: usize) {
        self.atoms.retain_mut(|atom| {
            if atom.end <= replaced.start {
                return true;
            }
            if atom.start < replaced.end {
                return false;
            }
            for end in [&mut atom.start, &mut atom.end] {
                *end = *end - replaced.len() + inserted;
            }
            true
        });
    }
}
