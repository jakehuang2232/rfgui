//! What the frame graph may do with each recorded command.

use crate::style::color;
use crate::view::base_component::Rect;
use crate::view::frame_graph::scene::bounds::{Bounds, union};
use crate::view::frame_graph::scene::isolate::LoneCommand;
use crate::view::frame_graph::scene::targets::raster::Raster;
use crate::view::frame_graph::scene::{Command, CommandTraits};
use crate::view::frame_graph::schedule::command::{EffectSet, Permits};
use crate::view::node_arena::NodeKey;
use crate::view::paint::PaintOp;
use crate::view::render_pass::draw_rect_pass::{RectPassParams, RectRenderMode};

/// `owner` and `bounds` are those of the chunk the command is in.
pub(crate) fn command_traits(owner: NodeKey, bounds: Rect, op: &PaintOp) -> CommandTraits {
    let mut permits = Permits::CULL | Permits::MERGE | Permits::ORDER_BY_RESOURCES;
    // The bounds of text are its layout box, and glyphs can reach out of that.
    if matches!(op, PaintOp::PreparedText(_)) {
        permits -= Permits::CULL;
    }
    CommandTraits {
        bounds: Some(crate::ui::Rect::new(
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
        )),
        permits,
        absorbs: absorbed_effects(op),
        retargetable: true,
        draws_gpu_source: matches!(op, PaintOp::PreparedGpu(_)),
        exceeds_srgb: exceeds_srgb(op),
        backdrop_of: matches!(op, PaintOp::Backdrop(_)).then_some(owner),
    }
}

/// Where the command draws at most.
pub(crate) fn extent(command: &Command<PaintOp>) -> Option<Bounds> {
    let bounds = command.traits.bounds?;
    let bounds = [bounds.x, bounds.y, bounds.width, bounds.height];
    let PaintOp::PreparedText(op) = &command.params else {
        return Some(bounds);
    };
    let glyphs = op.params.fragments.iter().map(|fragment| {
        let [x, y] = fragment.origin;
        let [[dx, dy], [width, height]] = fragment.glyph_area();
        [x + dx, y + dy, width, height]
    });
    glyphs
        .map(Some)
        .try_fold(bounds, |all, glyphs| union(all, glyphs?))
}

/// Whether the command can draw colors that sRGB does not have.
fn exceeds_srgb(op: &PaintOp) -> bool {
    match op {
        // It shows only what the target has anyway.
        PaintOp::Backdrop(_) => false,
        PaintOp::DrawRect(op) => op.params.exceeds_srgb(),
        PaintOp::PreparedInlineIfcDecoration(op) => {
            op.fill.exceeds_srgb() || (op.border.as_ref()).is_some_and(RectPassParams::exceeds_srgb)
        }
        PaintOp::PreparedShadow(op) => color::exceeds_srgb(op.params.color),
        PaintOp::PreparedText(op) => op.params.exceeds_srgb(),
        PaintOp::PreparedImage(op) => op.upload.exceeds_srgb(),
        // An SVG is drawn into 8-bit pixels.
        PaintOp::PreparedSvg(_) => false,
        PaintOp::PreparedGpu(op) => op.source.exceeds_srgb(),
    }
}

/// Whether the command, drawn with an opacity of its own, gives the pixels
/// it gives when it is drawn into a target first: one plain fill that covers
/// whole pixels, neither resampled nor blended on the way.
pub(crate) fn fades_exactly(lone: LoneCommand<'_, PaintOp>) -> bool {
    let PaintOp::DrawRect(op) = &lone.command.params else {
        return false;
    };
    let rect = &op.params;
    let is_plain = op.mode == RectRenderMode::FillOnly
        && rect.fill_color[3] == 1.0
        && rect.gradient.is_none()
        && rect.border_gradient.is_none()
        && rect.border_widths == [0.0; 4]
        && rect.border_radii == [[0.0; 2]; 4];
    let [x, y] = rect.position;
    let [width, height] = rect.size;
    let fills_bounds = lone.placement.apply([x, y, width, height]) == Some(lone.bounds);
    // The raster has only the rounded start.
    let starts_on_pixel = lone.bounds[..2]
        .iter()
        .all(|at| (at * lone.view.scale).fract() == 0.0);
    is_plain
        && fills_bounds
        && starts_on_pixel
        && Raster::new(lone.bounds, lone.view.scale)
            .is_some_and(|raster| raster.is_whole() && !raster.needs_window(&lone.view))
}

/// The group effects one command can apply by itself.
fn absorbed_effects(op: &PaintOp) -> EffectSet {
    let moved_and_clipped = EffectSet::TRANSLATE | EffectSet::RECT_CLIP;
    let textured =
        moved_and_clipped | EffectSet::AFFINE | EffectSet::PROJECTIVE | EffectSet::OPACITY;
    // A clip inside the command does not move with it.
    let unless_clipped = |clipped: bool, effects| {
        if clipped { EffectSet::empty() } else { effects }
    };
    match op {
        // It sees what is around it only up to a group of another element
        // that moves or fades, so such a group has a target of its own.
        PaintOp::Backdrop(_) => EffectSet::RECT_CLIP,
        PaintOp::DrawRect(_) | PaintOp::PreparedShadow(_) => moved_and_clipped | EffectSet::OPACITY,
        // The border is drawn over the edge of the fill.
        PaintOp::PreparedInlineIfcDecoration(op) if op.border.is_some() => moved_and_clipped,
        PaintOp::PreparedInlineIfcDecoration(_) => moved_and_clipped | EffectSet::OPACITY,
        // Glyphs can overlap.
        PaintOp::PreparedText(op) => unless_clipped(
            op.params.scissor_rect.is_some() || op.params.stencil_clip_id.is_some(),
            moved_and_clipped,
        ),
        PaintOp::PreparedImage(op) => unless_clipped(op.params.scissor_rect.is_some(), textured),
        PaintOp::PreparedSvg(op) => unless_clipped(op.params.scissor_rect.is_some(), textured),
        PaintOp::PreparedGpu(op) => unless_clipped(op.params.scissor_rect.is_some(), textured),
    }
}
