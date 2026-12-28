//! Without the `svg-text` feature the text in SVGs is not drawn.

use resvg::usvg::Options;

pub(super) struct TextFonts;

impl TextFonts {
    pub(super) fn current() -> Self {
        Self
    }

    pub(super) fn options(&self) -> Options<'_> {
        Options::default()
    }
}
