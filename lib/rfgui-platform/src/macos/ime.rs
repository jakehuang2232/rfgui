//! Decide what one key press means after the input method has seen it.
use super::keys::is_typed_text;
use smol_str::SmolStr;

/// Calls the input method made while interpreting one key.
#[derive(Debug, Default)]
pub(super) struct KeyTurn {
    pub(super) was_composing: bool,
    /// Text went to the host as a commit.
    pub(super) committed: bool,
    /// Text inserted without a composition, such as an ordinary letter.
    pub(super) inserted: Option<String>,
    /// The key is a command, for example an arrow, instead of text.
    pub(super) command: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum KeyOutcome {
    /// The input method used the key.
    Consumed,
    /// The input method replaced the key's own text, such as full-width marks.
    Commit(String),
    /// The application gets the key, and types `text` if nothing handles it.
    Forward(Option<SmolStr>),
}

impl KeyTurn {
    pub(super) fn finish(self, raw: Option<&str>, composing: bool) -> KeyOutcome {
        if self.committed {
            // The same key confirmed the composition. Do not also run it.
            return KeyOutcome::Consumed;
        }
        if let Some(text) = self.inserted {
            return if raw == Some(text.as_str()) && is_typed_text(&text) {
                KeyOutcome::Forward(Some(text.into()))
            } else {
                KeyOutcome::Commit(text)
            };
        }
        if !self.command && (self.was_composing || composing) {
            return KeyOutcome::Consumed;
        }
        KeyOutcome::Forward(None)
    }
}

#[cfg(test)]
mod tests;
