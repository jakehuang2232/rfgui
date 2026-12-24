use super::*;
use crate::view::frame_graph::schedule::command::EffectSet;
use crate::view::render_pass::texture_composite_pass::{
    PreparedComposite, TextureCompositePass, draw_prepared_composites,
};

pub(super) struct TextureComposites;

/// The textures of the graph a composite samples.
pub(super) fn samples(composite: &TextureCompositePass) -> [Option<TextureHandle>; 2] {
    [
        composite.input.source.handle(),
        composite.input.mask.handle(),
    ]
}

impl RenderCommandKind for TextureComposites {
    const NAME: &'static str = "texture composite";
    type Params = TextureCompositePass;
    type Prepared = Vec<Option<PreparedComposite>>;

    fn defect(composite: &TextureCompositePass, textures: &[TextureDesc]) -> Option<&'static str> {
        let [source, mask] = samples(composite);
        if source.is_none() && composite.input.sampled_source.is_none() {
            return Some("it has no source");
        }
        if mask.is_none() && composite.params.use_mask {
            return Some("it has no mask");
        }
        let quad = composite.params.quad_positions.iter().flatten().flatten();
        [source, mask]
            .into_iter()
            .flatten()
            .find_map(|handle| sampling_defect(handle, textures))
            .or_else(|| geometry_defect(composite.params.bounds.iter().chain(quad)))
    }

    fn bounds(composite: &TextureCompositePass) -> Option<Rect> {
        let [x, y, width, height] = composite.params.bounds;
        match composite.params.quad_positions {
            Some(quad) => enclosing(quad.map(|corner| [corner, corner])),
            None if width > 0.0 && height > 0.0 => Some(Rect::new(x, y, width, height)),
            // Without a size it covers the whole target.
            None => None,
        }
    }

    fn needs_depth_stencil(composite: &TextureCompositePass) -> bool {
        composite.input.pass_context.stencil_clip_id.is_some()
    }

    fn describe(composite: &TextureCompositePass, depth_stencil: bool) -> RenderCommandDesc {
        let params = &composite.params;
        let mut desc = describe_drawing(
            samples(composite).into_iter().flatten(),
            depth_stencil.then(|| Self::access(composite)),
        );
        desc.absorbs = EffectSet::TRANSLATE | EffectSet::RECT_CLIP | EffectSet::OPACITY;
        if params.nine_patch.is_none() {
            desc.absorbs |= EffectSet::AFFINE | EffectSet::PROJECTIVE;
        }
        desc.bounds = Self::bounds(composite);
        desc
    }

    fn prepare(
        run: &[TextureCompositePass],
        target: &DrawTarget,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> Self::Prepared {
        let mut prepared = Vec::with_capacity(run.len());
        for composite in run {
            let mut draw = composite.prepare(ctx, target);
            if let Some(PreparedComposite::Draw(draw)) = &mut draw
                && let Some(image) = &composite.input.sampled_source
            {
                draw.source_view = ctx.viewport.settle_sampled_texture(image);
            }
            let drawable = match &draw {
                Some(PreparedComposite::Draw(draw)) => {
                    draw.source_view.is_some()
                        && (draw.mask_view.is_some() || !composite.params.use_mask)
                }
                Some(PreparedComposite::Empty) => true,
                None => false,
            };
            if !drawable {
                report_left_out(ctx.viewport, Self::NAME, "it could not be prepared");
                draw = Some(PreparedComposite::Empty);
            }
            prepared.push(draw);
        }
        prepared
    }

    fn execute(
        run: &[TextureCompositePass],
        prepared: &Self::Prepared,
        target: &DrawTarget,
        ctx: &mut GraphicsCtx<'_, '_, '_, '_>,
    ) -> bool {
        draw_prepared_composites(ctx, target, run, prepared)
    }
}
