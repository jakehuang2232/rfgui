use super::*;
use crate::view::frame_graph::schedule::command::EffectSet;
use crate::view::render_pass::composite_layer_pass::{
    CompositeLayerInput, CompositeLayerParams, PreparedCompositeLayer, draw_composite_layer,
    prepare_composite_layer,
};
use crate::view::render_pass::render_target::render_target_view;

/// A layer composited at its own resolution, with corners that may be
/// rounded.
pub(crate) struct DrawCompositeLayer {
    pub(crate) params: CompositeLayerParams,
    pub(crate) input: CompositeLayerInput,
}

/// Tessellates its outline, which a texture composite cannot do.
pub(super) struct CompositeLayers;

impl RenderCommandKind for CompositeLayers {
    const NAME: &'static str = "layer composite";
    type Params = DrawCompositeLayer;
    /// `None` when the layer is left out.
    type Prepared = Vec<Option<(PreparedCompositeLayer, wgpu::TextureView)>>;

    fn defect(
        DrawCompositeLayer { params, input }: &DrawCompositeLayer,
        textures: &[TextureDesc],
    ) -> Option<&'static str> {
        let Some(layer) = input.layer.handle() else {
            return Some("it has no layer");
        };
        sampling_defect(layer, textures).or_else(|| {
            let origin = input.source_physical_origin.iter().flatten();
            let rect = params.rect_pos.iter().chain(&params.rect_size);
            geometry_defect(rect.chain(&params.corner_radii).chain(origin))
        })
    }

    fn bounds(DrawCompositeLayer { params, .. }: &DrawCompositeLayer) -> Option<Rect> {
        // A rounded outline has an antialiased edge outside the rectangle,
        // one physical pixel wide, whatever that is in logical pixels.
        if params.corner_radii.iter().any(|&radius| radius > 0.0) {
            return None;
        }
        let ([x, y], [width, height]) = (params.rect_pos, params.rect_size);
        Some(Rect::new(x, y, width.max(0.0), height.max(0.0)))
    }

    fn needs_depth_stencil(_layer: &DrawCompositeLayer) -> bool {
        true
    }

    fn describe(layer: &DrawCompositeLayer, depth_stencil: bool) -> RenderCommandDesc {
        let mut desc = describe_drawing(
            layer.input.layer.handle(),
            depth_stencil.then(|| Self::access(layer)),
        );
        desc.absorbs = EffectSet::TRANSLATE | EffectSet::RECT_CLIP | EffectSet::OPACITY;
        desc.bounds = Self::bounds(layer);
        desc
    }

    fn prepare(
        run: &[DrawCompositeLayer],
        target: &DrawTarget,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> Self::Prepared {
        let mut prepared = Vec::with_capacity(run.len());
        for DrawCompositeLayer { params, input } in run {
            let view = input
                .layer
                .handle()
                .and_then(|handle| render_target_view(ctx, handle));
            let layer = view.and_then(|view| {
                Some((prepare_composite_layer(params, input, target, ctx)?, view))
            });
            if layer.is_none() {
                report_left_out(ctx.viewport, Self::NAME, "it could not be prepared");
            }
            prepared.push(layer);
        }
        prepared
    }

    fn execute(
        run: &[DrawCompositeLayer],
        prepared: &Self::Prepared,
        target: &DrawTarget,
        ctx: &mut GraphicsCtx<'_, '_, '_, '_>,
    ) -> bool {
        let mut complete = true;
        for (layer, prepared) in run.iter().zip(prepared) {
            if let Some((prepared, view)) = prepared {
                complete &= draw_composite_layer(
                    &layer.params,
                    layer.input.pass_context,
                    prepared,
                    view,
                    target,
                    ctx,
                );
            }
        }
        complete
    }
}
