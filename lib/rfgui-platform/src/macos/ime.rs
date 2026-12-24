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

/// AppKit counts UTF-16 units. The engine counts UTF-8 bytes. Input methods
/// have sent ranges past the end, and ranges inside a surrogate pair.
pub(super) fn utf8_range(text: &str, location: usize, length: usize) -> (usize, usize) {
    let end = location.saturating_add(length);
    let byte_at = |unit: usize| {
        let mut units = 0;
        for (byte, ch) in text.char_indices() {
            if units + ch.len_utf16() > unit {
                return byte;
            }
            units += ch.len_utf16();
        }
        text.len()
    };
    (byte_at(location), byte_at(end))
}

#[cfg(test)]
mod tests;
