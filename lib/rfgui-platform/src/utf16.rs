//! AppKit and Windows count text in UTF-16 units, the engine in UTF-8 bytes.

/// Input methods have sent ranges past the end, and ranges inside a surrogate
/// pair.
pub(crate) fn utf8_range(text: &str, location: usize, length: usize) -> (usize, usize) {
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
