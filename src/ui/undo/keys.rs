use super::UndoDirection;
use crate::platform::{Key, Modifiers};
use crate::ui::Shortcut;

/// The keys that undo and redo in a viewport. Set them with
/// [`ViewportControl::set_undo_keys`](crate::view::ViewportControl::set_undo_keys);
/// an empty list turns the keys off.
///
/// They start as [`DefaultShortcut::undo`](crate::ui::DefaultShortcut::undo) of the
/// platform. Unlike other shortcuts, a letter here is the one the keyboard
/// layout types: a German Z is where an American Y is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoKeys {
    pub undo: Vec<Shortcut>,
    pub redo: Vec<Shortcut>,
}

/// Primary+Z and primary+Shift+Z, which every system has.
impl Default for UndoKeys {
    fn default() -> Self {
        Self {
            undo: vec![Shortcut::primary(Key::KeyZ).repeatable()],
            redo: vec![Shortcut::primary(Key::KeyZ).with_shift().repeatable()],
        }
    }
}

impl UndoKeys {
    /// What a chord does, and whether holding it goes on. `characters` is
    /// empty when only the physical key is known.
    pub(crate) fn resolve(
        &self,
        key: Key,
        modifiers: Modifiers,
        characters: Option<&str>,
        primary: Modifiers,
    ) -> Option<(UndoDirection, bool)> {
        let key = characters.and_then(typed_letter).unwrap_or(key);
        let find = |shortcuts: &[Shortcut], direction| {
            let mut matching = shortcuts
                .iter()
                .filter(|s| s.matches(key, modifiers, primary));
            matching.next().map(|s| (direction, s.repeats()))
        };
        find(&self.undo, UndoDirection::Undo).or_else(|| find(&self.redo, UndoDirection::Redo))
    }
}

fn typed_letter(characters: &str) -> Option<Key> {
    use Key::*;
    const LETTERS: [Key; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    let &[letter] = characters.as_bytes() else {
        return None;
    };
    let index = letter.to_ascii_lowercase().checked_sub(b'a')?;
    LETTERS.get(usize::from(index)).copied()
}
