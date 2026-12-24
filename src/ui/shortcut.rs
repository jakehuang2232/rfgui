//! Physical key bindings. A map belongs to an Element or to one App.
use super::{KeyDownEvent, KeyDownHandlerProp};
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

    /// Cmd on Apple targets, Ctrl elsewhere. On the web either single
    /// accelerator is accepted, since the same WASM runs on both families.
    pub fn primary(key: Key) -> Self {
        Self {
            primary: true,
            ..Self::new(key, Modifiers::PRIMARY)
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

    pub fn matches(self, key: Key, modifiers: Modifiers) -> bool {
        self.key == key
            && if self.primary {
                self.modifiers.shift() == modifiers.shift()
                    && (modifiers & !Modifiers::SHIFT).primary_only()
            } else {
                self.modifiers.exactly(modifiers)
            }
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
    ) -> Option<(bool, KeyDownHandlerProp)> {
        self.0
            .iter()
            .rev()
            .find(|(s, _)| s.matches(key, modifiers))
            .map(|(s, h)| (s.repeat, h.clone()))
    }
}
