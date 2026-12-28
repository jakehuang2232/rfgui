//! What an input method has written so far, as the engine reads it.
use crate::utf16::utf8_range;
use rfgui::platform::{PlatformImePreedit, PlatformPreeditAttribute, PlatformPreeditStyle};

/// Windows counts everything in UTF-16 units.
#[derive(Default)]
pub(crate) struct Composition {
    pub text: Vec<u16>,
    pub caret: usize,
    /// One for each unit.
    pub attributes: Vec<u8>,
    /// Where each clause starts, and at last the end of the text.
    pub clauses: Vec<u32>,
}

// From `imm.h`. The input method works on a target clause.
const INPUT: u8 = 0;
const TARGET_CONVERTED: u8 = 1;
const TARGET_NOT_CONVERTED: u8 = 3;
const INPUT_ERROR: u8 = 4;

impl Composition {
    pub(crate) fn preedit(&self) -> PlatformImePreedit {
        let text = String::from_utf16_lossy(&self.text);
        let is_target = |&(_, _, kind): &(usize, usize, u8)| {
            [TARGET_CONVERTED, TARGET_NOT_CONVERTED].contains(&kind)
        };
        let spans = self.spans();
        let mut targets = spans.iter().filter(|span| is_target(span));
        // The engine shows the target clause as the selection.
        let (start, end) = match targets.next() {
            Some(&(start, end, _)) => (start, targets.next_back().map_or(end, |&(_, end, _)| end)),
            None => (self.caret, self.caret),
        };
        let cursor = (!text.is_empty()).then(|| utf8_range(&text, start, end - start));
        let attributes = spans.iter().map(|&(start, end, kind)| {
            let (start, end) = utf8_range(&text, start, end - start);
            let style = match kind {
                TARGET_CONVERTED | TARGET_NOT_CONVERTED => PlatformPreeditStyle::Highlight,
                INPUT | INPUT_ERROR => PlatformPreeditStyle::DottedUnderline,
                _ => PlatformPreeditStyle::Underline,
            };
            PlatformPreeditAttribute { start, end, style }
        });
        PlatformImePreedit {
            attributes: attributes.collect(),
            cursor_start: cursor.map(|(start, _)| start),
            cursor_end: cursor.map(|(_, end)| end),
            selection_start: None,
            selection_end: None,
            text,
        }
    }

    /// The clauses, each with the kind of its first unit. Not every input
    /// method tells them, but then the kinds do.
    fn spans(&self) -> Vec<(usize, usize, u8)> {
        let length = self.text.len();
        let kind = |unit: usize| self.attributes.get(unit).copied();
        let mut starts: Vec<usize> = self.clauses.iter().map(|&start| start as usize).collect();
        if starts.first() != Some(&0) || !starts.is_sorted() {
            starts = (0..length)
                .filter(|&unit| unit == 0 || kind(unit) != kind(unit - 1))
                .collect();
        }
        starts.retain(|&start| start < length);
        starts.dedup();
        let ends = starts.iter().skip(1).copied().chain([length]);
        (starts.iter().zip(ends))
            .filter_map(|(&start, end)| Some((start, end, kind(start)?)))
            .collect()
    }
}

#[cfg(test)]
mod tests;
