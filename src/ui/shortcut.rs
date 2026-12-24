//! Physical key bindings. A map belongs to an Element or to one App.
use super::{KeyDownEvent, KeyDownHandlerProp, UndoKeys};
use crate::platform::{Key, Modifiers};

/// A physical key with exact non-lock modifiers. Repeats are consumed by
/// the winning binding, but only invoke it when explicitly enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    key: Key,
    modifiers: Modifiers,
    repeat: bool,
    primary: bool,
}

impl Shortcut {
    pub fn new(key: Key, modifiers: Modifiers) -> Self {
        Self {
            key,
            modifiers: modifiers.keys_only(),
            repeat: false,
            primary: false,
        }
    }

    pub fn plain(key: Key) -> Self {
        Self::new(key, Modifiers::empty())
    }

    /// A command of the system the viewport runs on: Ctrl, or Cmd where its
    /// platform gives [`DefaultShortcut::apple`].
    pub fn primary(key: Key) -> Self {
        Self {
            primary: true,
            ..Self::plain(key)
        }
    }

    /// The same chord with Shift held as well.
    pub fn with_shift(mut self) -> Self {
        self.modifiers |= Modifiers::SHIFT;
        self
    }

    pub fn repeatable(mut self) -> Self {
        self.repeat = true;
        self
    }

    pub(crate) fn repeats(self) -> bool {
        self.repeat
    }

    /// `primary` is [`DefaultShortcut::primary`] of the viewport.
    pub fn matches(self, key: Key, modifiers: Modifiers, primary: Modifiers) -> bool {
        let command = if self.primary {
            primary
        } else {
            Modifiers::empty()
        };
        self.key == key && (self.modifiers | command).exactly(modifiers)
    }
}

/// The keys built-in behavior uses in a viewport. Its platform picks them,
/// because the same program can meet either keyboard: a browser runs on both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefaultShortcut {
    /// The modifier [`Shortcut::primary`] stands for.
    pub primary: Modifiers,
    pub copy: Vec<Shortcut>,
    pub cut: Vec<Shortcut>,
    pub paste: Vec<Shortcut>,
    pub select_all: Vec<Shortcut>,
    pub undo: UndoKeys,
    /// Holding any of these moves and deletes by words.
    pub word_modifiers: Modifiers,
    /// Holding any of these moves to the ends of lines and of the text.
    pub line_modifiers: Modifiers,
}

impl Default for DefaultShortcut {
    fn default() -> Self {
        Self::standard()
    }
}

impl DefaultShortcut {
    /// Windows, Linux and most others.
    pub fn standard() -> Self {
        let mut undo = UndoKeys::default();
        undo.redo
            .push(Shortcut::new(Key::KeyY, Modifiers::CTRL).repeatable());
        Self {
            primary: Modifiers::CTRL,
            copy: vec![Shortcut::primary(Key::KeyC)],
            cut: vec![Shortcut::primary(Key::KeyX)],
            paste: vec![Shortcut::primary(Key::KeyV)],
            select_all: vec![Shortcut::primary(Key::KeyA)],
            undo,
            word_modifiers: Modifiers::ALT | Modifiers::CTRL,
            line_modifiers: Modifiers::empty(),
        }
    }

    /// macOS and iOS.
    pub fn apple() -> Self {
        Self {
            primary: Modifiers::META,
            undo: UndoKeys::default(),
            word_modifiers: Modifiers::ALT,
            line_modifiers: Modifiers::META,
            ..Self::standard()
        }
    }

    pub(crate) fn has(&self, list: &[Shortcut], key: Key, modifiers: Modifiers) -> bool {
        list.iter()
            .any(|shortcut| shortcut.matches(key, modifiers, self.primary))
    }
}

/// The last binding for a chord wins within this scope. A matched binding
/// automatically consumes the key, including a non-repeating held press.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct ShortcutMap(Vec<(Shortcut, KeyDownHandlerProp)>);

// Handler equality is identity of its Rc.
impl Eq for ShortcutMap {}

impl ShortcutMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind(
        mut self,
        shortcut: Shortcut,
        handler: impl FnMut(&mut KeyDownEvent) + 'static,
    ) -> Self {
        self.0.push((shortcut, KeyDownHandlerProp::new(handler)));
        self
    }

    pub(crate) fn resolve(
        &self,
        key: Key,
        modifiers: Modifiers,
        primary: Modifiers,
    ) -> Option<(bool, KeyDownHandlerProp)> {
        self.0
            .iter()
            .rev()
            .find(|(s, _)| s.matches(key, modifiers, primary))
            .map(|(s, h)| (s.repeat, h.clone()))
    }
}
