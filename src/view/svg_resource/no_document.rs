//! Without the `svg` feature every SVG reports an error.

use super::SvgRasterRequest;
use std::sync::Arc;

pub(super) struct TextFonts;

impl TextFonts {
    pub(super) fn current() -> Self {
        Self
    }
}

#[derive(Debug)]
pub(super) enum Tree {}

pub(super) fn parse_svg_tree(_: &str, _: &TextFonts) -> Result<Tree, Arc<str>> {
    Err("Failed to parse svg: rfgui was built without its `svg` feature".into())
}

pub(super) fn parse_svg_intrinsic_size(tree: &Tree) -> (f32, f32) {
    match *tree {}
}

pub(super) fn rasterize_svg(tree: &Tree, _: SvgRasterRequest) -> Result<Arc<[u8]>, Arc<str>> {
    match *tree {}
}
