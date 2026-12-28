//! Reads and draws SVGs with resvg.

use super::{SvgRasterMode, SvgRasterRequest};
use resvg::tiny_skia::{Pixmap, Transform};
use std::sync::Arc;

pub(super) use super::text_fonts::TextFonts;
pub(super) use resvg::usvg::Tree;

pub(super) fn parse_svg_tree(svg_text: &str, fonts: &TextFonts) -> Result<Tree, Arc<str>> {
    Tree::from_str(svg_text, &fonts.options())
        .map_err(|err| Arc::<str>::from(format!("Failed to parse svg: {err}")))
}

pub(super) fn parse_svg_intrinsic_size(tree: &Tree) -> (f32, f32) {
    let size = tree.size();
    (size.width().max(1.0), size.height().max(1.0))
}

pub(super) fn rasterize_svg(tree: &Tree, request: SvgRasterRequest) -> Result<Arc<[u8]>, Arc<str>> {
    let width = request.physical_width;
    let height = request.physical_height;
    let mut pixmap = Pixmap::new(width.max(1), height.max(1))
        .ok_or_else(|| Arc::<str>::from("Failed to allocate svg pixmap"))?;
    let size = tree.size();
    let scale_x = width.max(1) as f32 / size.width().max(1.0);
    let scale_y = height.max(1) as f32 / size.height().max(1.0);
    let (scale_x, scale_y) = match request.mode {
        SvgRasterMode::Uniform => {
            let scale = scale_x.min(scale_y);
            (scale, scale)
        }
        SvgRasterMode::Fill => (scale_x, scale_y),
    };
    resvg::render(
        tree,
        Transform::from_scale(scale_x, scale_y),
        &mut pixmap.as_mut(),
    );
    // tiny-skia's Pixmap is explicitly an owning container of premultiplied
    // RGBA pixels in sRGB byte encoding. Rgba8UnormSrgb sampling expects
    // straight sRGB, so normalize once on the CPU; the composite shader then
    // premultiplies after the hardware sRGB decode, in linear space.
    let mut pixels = pixmap.take();
    unpremultiply_rgba8_in_place(&mut pixels);
    Ok(Arc::<[u8]>::from(pixels))
}

pub(super) fn unpremultiply_rgba8_in_place(pixels: &mut [u8]) {
    for rgba in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(rgba[3]);
        if alpha == 0 {
            rgba[0] = 0;
            rgba[1] = 0;
            rgba[2] = 0;
            continue;
        }
        for channel in &mut rgba[..3] {
            let premultiplied = u32::from(*channel).min(alpha);
            let straight = (premultiplied * 255 + alpha / 2) / alpha;
            *channel = straight.min(255) as u8;
        }
    }
}
