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

    pub fn key(self) -> Key {
        self.key
    }

    /// What has to be held, where commands use `primary`.
    pub fn modifiers(self, primary: Modifiers) -> Modifiers {
        if self.primary {
            self.modifiers | primary
        } else {
            self.modifiers
        }
    }

    /// The keys as this system writes them, such as `Ctrl+Shift+S` or `⇧⌘S`.
    pub fn label(self, keys: &DefaultShortcut) -> String {
        let held = self.modifiers(keys.primary);
        let apple = keys.primary == Modifiers::META;
        let names = if apple {
            ["⌃", "⌥", "⇧", "⌘"]
        } else {
            ["Ctrl+", "Alt+", "Shift+", "Win+"]
        };
        let held = [held.ctrl(), held.alt(), held.shift(), held.meta()];
        let mut label: String = (names.into_iter().zip(held))
            .filter_map(|(name, held)| held.then_some(name))
            .collect();
        label.push_str(&key_label(self.key, apple));
        label
    }

    /// `primary` is [`DefaultShortcut::primary`] of the viewport.
    pub fn matches(self, key: Key, modifiers: Modifiers, primary: Modifiers) -> bool {
        self.key == key && self.modifiers(primary).exactly(modifiers)
    }
}

/// What is written on the key of an American keyboard.
fn key_label(key: Key, apple: bool) -> String {
    let label = match key {
        Key::Enter | Key::NumberPadEnter if apple => "↩",
        Key::Tab if apple => "⇥",
        Key::Backspace if apple => "⌫",
        Key::Delete if apple => "⌦",
        Key::Escape if apple => "⎋",
        Key::Escape => "Esc",
        Key::Delete => "Del",
        Key::NumberPadEnter => "Enter",
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::PageUp => "Page Up",
        Key::PageDown => "Page Down",
        Key::Backquote => "`",
        Key::Minus | Key::NumberPadSubtract => "-",
        Key::Equal | Key::NumberPadEqual => "=",
        Key::NumberPadAdd => "+",
        Key::NumberPadMultiply => "*",
        Key::NumberPadDivide => "/",
        Key::NumberPadDecimal => ".",
        Key::BracketLeft => "[",
        Key::BracketRight => "]",
        Key::Backslash => "\\",
        Key::Semicolon => ";",
        Key::Quote => "'",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Slash => "/",
        _ => {
            let name = format!("{key:?}");
            let short = ["Key", "Digit", "NumberPad"]
                .iter()
                .find_map(|prefix| name.strip_prefix(prefix));
            return short.unwrap_or(&name).to_owned();
        }
    };
    label.to_owned()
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
    /// These and the next three only work where the menu bar has the
    /// [`StandardItem`](super::StandardItem).
    pub close: Vec<Shortcut>,
    pub minimize: Vec<Shortcut>,
    pub fullscreen: Vec<Shortcut>,
    pub quit: Vec<Shortcut>,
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
            // The system itself closes a window with Alt+F4.
            close: Vec::new(),
            minimize: Vec::new(),
            fullscreen: vec![Shortcut::plain(Key::F11)],
            quit: Vec::new(),
            word_modifiers: Modifiers::ALT | Modifiers::CTRL,
            line_modifiers: Modifiers::empty(),
        }
    }

    /// macOS and iOS.
    pub fn apple() -> Self {
        Self {
            primary: Modifiers::META,
            undo: UndoKeys::default(),
            close: vec![Shortcut::primary(Key::KeyW)],
            minimize: vec![Shortcut::primary(Key::KeyM)],
            fullscreen: vec![Shortcut::new(Key::KeyF, Modifiers::CTRL | Modifiers::META)],
            quit: vec![Shortcut::primary(Key::KeyQ)],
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
