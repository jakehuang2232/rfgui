//! What the frame graph may do with each recorded command.

use super::super::{PaintChunk, PaintNodePhase, PaintOp, RETAINED_CHILD_MASK_SLOT};
use crate::view::frame_graph::scene::isolate::LoneCommand;
use crate::view::frame_graph::scene::targets::raster::Raster;
use crate::view::frame_graph::scene::{CommandTraits, MaskEdge};
use crate::view::frame_graph::schedule::command::{EffectSet, Permits};
use crate::view::render_pass::draw_rect_pass::RectRenderMode;

pub(super) fn command_traits(chunk: &PaintChunk, op: &PaintOp) -> CommandTraits {
    let is_mask = chunk.id.slot == RETAINED_CHILD_MASK_SLOT;
    let mut permits = Permits::CULL | Permits::MERGE | Permits::ORDER_BY_RESOURCES;
    // One mask command raises the stencil and a later one lowers it again:
    // skipping only one of them would clip everything after it. The bounds of
    // text are its layout box, and glyphs can reach out of that.
    if is_mask || matches!(op, PaintOp::PreparedText(_)) {
        permits -= Permits::CULL;
    }
    let bounds = chunk.bounds;
    CommandTraits {
        bounds: Some(crate::ui::Rect::new(
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
        )),
        permits,
        absorbs: absorbed_effects(op, is_mask),
        retargetable: true,
        mask: is_mask.then_some(match chunk.id.phase {
            PaintNodePhase::BeforeChildren => MaskEdge::Push,
            PaintNodePhase::AfterChildren => MaskEdge::Pop,
        }),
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
fn absorbed_effects(op: &PaintOp, is_mask: bool) -> EffectSet {
    let moved_and_clipped = EffectSet::TRANSLATE | EffectSet::RECT_CLIP;
    let textured =
        moved_and_clipped | EffectSet::AFFINE | EffectSet::PROJECTIVE | EffectSet::OPACITY;
    // A clip inside the command does not move with it.
    let unless_clipped = |clipped: bool, effects| {
        if clipped { EffectSet::empty() } else { effects }
    };
    match op {
        // A mask writes no color for an opacity to change.
        PaintOp::DrawRect(_) if is_mask => moved_and_clipped,
        PaintOp::DrawRect(_) | PaintOp::PreparedShadow(_) => moved_and_clipped | EffectSet::OPACITY,
        // The border is drawn over the edge of the fill.
        PaintOp::PreparedInlineIfcDecoration(op) if op.border.is_some() => moved_and_clipped,
        PaintOp::PreparedInlineIfcDecoration(_) => moved_and_clipped | EffectSet::OPACITY,
        // The thumb lies on the track, and each lies on its own shadow.
        PaintOp::PreparedScrollbarOverlay(_) => moved_and_clipped,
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
