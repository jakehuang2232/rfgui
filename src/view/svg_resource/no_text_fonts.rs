//! Without the `svg-text` feature the text in SVGs is not drawn.

use resvg::usvg::{self, Options, Resolvers, Tree};

pub(super) struct TextFonts;

impl TextFonts {
    pub(super) fn current() -> Self {
        Self
    }

    pub(super) fn parse(&self, svg_text: &str) -> Result<Tree, usvg::Error> {
        Tree::from_str(svg_text, &Options::default(), &Resolvers::default())
    }
}
