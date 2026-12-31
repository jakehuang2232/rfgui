use std::hash::{Hash, Hasher};

use super::*;
use crate::view::frame_graph::schedule::command::{BatchKey, EffectSet};
use crate::view::frame_graph::schedule::input::MaskChange;
use crate::view::render_pass::RectRenderMode;
use crate::view::render_pass::draw_rect_pass::{
    PreparedRect, PreparedRectDraw, PreparedRectPipeline, RectStencilMode, RunRect,
};
use crate::view::render_pass::render_target::GraphicsPassScissor;

pub(super) struct Rects;

pub(crate) struct PreparedRects {
    pipelines: Vec<PreparedRectPipeline>,
    /// Of all rectangles that are not left out.
    draws: Vec<PreparedRectDraw>,
}

impl RenderCommandKind for Rects {
    const NAME: &'static str = "rectangle";
    type Params = RunRect;
    type Prepared = PreparedRects;

    fn defect(rect: &RunRect, _textures: &[TextureDesc]) -> Option<&'static str> {
        geometry_defect(rect.params.position.iter().chain(&rect.params.size))
    }

    fn bounds(rect: &RunRect) -> Option<Rect> {
        let ([x, y], [width, height]) = (rect.params.position, rect.params.size);
        Some(Rect::new(x, y, width.max(0.0), height.max(0.0)))
    }

    fn needs_depth_stencil(_rect: &RunRect) -> bool {
        true
    }

    fn access(rect: &RunRect) -> (TextureAspectState, TextureAspectState) {
        let changes_stencil = mask_change(rect).is_some();
        // Only an opaque rectangle writes depth, and none while it changes
        // stencil.
        let writes_depth = rect.opaque_depth_order.is_some() && !changes_stencil;
        let access = |writes| {
            if writes {
                TextureAspectState::Write
            } else {
                TextureAspectState::Read
            }
        };
        (access(writes_depth), access(changes_stencil))
    }

    fn describe(rect: &RunRect, depth_stencil: bool) -> RenderCommandDesc {
        let mut desc = describe_drawing(None, depth_stencil.then(|| Self::access(rect)));
        desc.absorbs = EffectSet::TRANSLATE | EffectSet::RECT_CLIP | EffectSet::OPACITY;
        desc.bounds = Self::bounds(rect);
        desc.opaque_region = opaque_region(rect);
        desc.batch = Some(batch_key(rect));
        desc
    }

    fn prepare(
        run: &[RunRect],
        target: &DrawTarget,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> PreparedRects {
        let device = ctx.viewport.device().cloned();
        let geometry_overlay = ctx.viewport.debug_options().geometry_overlay;
        let mut pipelines = Vec::new();
        let mut draws = Vec::<PreparedRectDraw>::new();
        let target_id = ctx.viewport.rect_target_id(target);
        for rect in run {
            // The overlay needs the geometry of every rectangle.
            let kept = (!geometry_overlay)
                .then(|| {
                    let target = (target, target_id);
                    rect.prepare_again(ctx, target, device.as_ref(), &mut pipelines)
                })
                .flatten();
            let draw = kept.or_else(|| {
                let draw = rect.prepare(
                    ctx,
                    target,
                    geometry_overlay,
                    device.as_ref(),
                    &mut pipelines,
                )?;
                rect.note_staged(ctx, target_id, &draw);
                Some(draw)
            });
            match draw {
                Some(PreparedRect::Draw(draw)) => {
                    if !draws.last_mut().is_some_and(|last| last.try_extend(&draw)) {
                        draws.push(draw);
                    }
                }
                Some(PreparedRect::Empty) => {}
                None => report_left_out(ctx.viewport, Self::NAME, "it could not be prepared"),
            }
        }
        PreparedRects { pipelines, draws }
    }

    fn execute(
        _run: &[RunRect],
        prepared: &PreparedRects,
        _target: &DrawTarget,
        ctx: &mut GraphicsCtx<'_, '_, '_, '_>,
    ) -> bool {
        let mut complete = true;
        for draw in &prepared.draws {
            complete &= ctx.try_draw_rect_instances(&prepared.pipelines[draw.pipeline], draw);
        }
        complete
    }
}

pub(super) fn mask_change(rect: &RunRect) -> Option<MaskChange> {
    match rect.stencil_mode {
        RectStencilMode::Increment { .. } => Some(MaskChange::Opens),
        RectStencilMode::Decrement { .. } => Some(MaskChange::Closes),
        _ => None,
    }
}

/// Equal for rectangles that may share an instanced draw.
fn batch_key(rect: &RunRect) -> BatchKey {
    let scissor = |scissor: GraphicsPassScissor| match scissor {
        GraphicsPassScissor::Logical(rect) => (false, rect),
        GraphicsPassScissor::TargetPhysical(rect) => (true, rect),
    };
    let mut hasher = rustc_hash::FxHasher::default();
    rect.batch_state().hash(&mut hasher);
    rect.pass_context
        .scissor_rect
        .map(scissor)
        .hash(&mut hasher);
    rect.scissor_rect.hash(&mut hasher);
    BatchKey(hasher.finish())
}

/// The largest rectangle that `rect` covers completely: a band across it that
/// keeps clear of the rounded corners.
fn opaque_region(rect: &RunRect) -> Option<Rect> {
    let params = &rect.params;
    let unclipped = matches!(rect.stencil_mode, RectStencilMode::Disabled);
    let fills = rect.color_write_enabled
        && rect.render_mode != RectRenderMode::BorderOnly
        && params.opacity >= 1.0
        && params.fill_color[3] >= 1.0
        && params.gradient.is_none();
    if !unclipped || !fills {
        return None;
    }
    let mut insets = [0.0_f32; 4];
    if rect.render_mode == RectRenderMode::FillOnly {
        insets = params.border_widths.map(|width| width.max(0.0));
    } else {
        let sides = if params.use_border_side_colors {
            params.border_side_colors
        } else {
            [params.border_color; 4]
        };
        let drawn = params.border_widths.map(|width| width > 0.0);
        let translucent =
            std::iter::zip(drawn, sides).any(|(drawn, color)| drawn && color[3] < 1.0);
        if translucent || (drawn.contains(&true) && params.border_gradient.is_some()) {
            return None;
        }
    }

    // Border widths are left, right, top, bottom; corners are top-left,
    // top-right, bottom-right, bottom-left.
    let [left, right, top, bottom] = insets;
    let [top_left, top_right, bottom_right, bottom_left] =
        params.border_radii.map(|radius| radius.map(|r| r.max(0.0)));
    let ([x, y], [width, height]) = (params.position, params.size);
    let inset = |left: f32, right: f32, top: f32, bottom: f32| {
        Rect::new(
            x + left,
            y + top,
            width - left - right,
            height - top - bottom,
        )
    };
    let full_width = inset(
        left,
        right,
        top.max(top_left[1]).max(top_right[1]),
        bottom.max(bottom_left[1]).max(bottom_right[1]),
    );
    let full_height = inset(
        left.max(top_left[0]).max(bottom_left[0]),
        right.max(top_right[0]).max(bottom_right[0]),
        top,
        bottom,
    );
    let area = |rect: &Rect| rect.width.max(0.0) * rect.height.max(0.0);
    let mut region = if area(&full_width) >= area(&full_height) {
        full_width
    } else {
        full_height
    };
    let scissor = match rect.pass_context.scissor_rect {
        // Not in the coordinates the region is given in.
        Some(GraphicsPassScissor::TargetPhysical(_)) => return None,
        Some(GraphicsPassScissor::Logical(scissor)) => Some(scissor),
        None => None,
    };
    for scissor in scissor.into_iter().chain(rect.scissor_rect) {
        region = intersect(region, scissor);
    }
    (region.width > 0.0 && region.height > 0.0).then_some(region)
}

fn intersect(rect: Rect, scissor: [u32; 4]) -> Rect {
    let [x, y, width, height] = scissor.map(|value| value as f32);
    let left = rect.x.max(x);
    let top = rect.y.max(y);
    Rect::new(
        left,
        top,
        (rect.x + rect.width).min(x + width) - left,
        (rect.y + rect.height).min(y + height) - top,
    )
}
