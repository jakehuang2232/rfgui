use std::sync::Arc;

use super::*;
use crate::view::frame_graph::schedule::command::EffectSet;
use crate::view::render_pass::render_target::GraphicsPassContext;
use crate::view::render_pass::text_pass::{
    TextOriginTranslation, TextPassPreparedFragment, TextPassPreparedParams, TextPreparedState,
    prepare_text_prepared_input_pass,
};

/// Shaped text, drawn where `origin_translation` moves it.
pub(crate) struct DrawText {
    pub(crate) params: Arc<TextPassPreparedParams>,
    pub(crate) origin_translation: TextOriginTranslation,
    pub(crate) pass_context: GraphicsPassContext,
}

pub(super) struct Texts;

impl RenderCommandKind for Texts {
    const NAME: &'static str = "text";
    type Params = DrawText;
    /// `None` when there is nothing to draw, or nothing can be.
    type Prepared = Vec<Option<TextPreparedState>>;

    fn defect(text: &DrawText, _textures: &[TextureDesc]) -> Option<&'static str> {
        geometry_defect(
            text.params
                .fragments
                .iter()
                .flat_map(|TextPassPreparedFragment { origin, size }| origin.iter().chain(size)),
        )
    }

    fn needs_depth_stencil(text: &DrawText) -> bool {
        text.params
            .stencil_clip_id
            .or(text.pass_context.stencil_clip_id)
            .is_some()
    }

    fn describe(text: &DrawText, depth_stencil: bool) -> RenderCommandDesc {
        let mut desc = describe_drawing(None, read_only(depth_stencil));
        desc.absorbs = EffectSet::TRANSLATE | EffectSet::RECT_CLIP;
        // Glyphs are cut off at the fragment they belong to, which is at
        // least one pixel in size.
        desc.bounds = enclosing(text.params.fragments.iter().map(|fragment| {
            let [x, y] = text.origin_translation.apply(fragment.origin);
            let [width, height] = fragment.size.map(|side| side.max(1.0));
            [[x, y], [x + width, y + height]]
        }));
        desc
    }

    fn prepare(
        run: &[DrawText],
        target: &DrawTarget,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> Self::Prepared {
        let mut prepared = Vec::with_capacity(run.len());
        for text in run {
            let mut empty = false;
            let state = prepare_text_prepared_input_pass(
                &text.params,
                text.origin_translation,
                text.pass_context,
                |_| *target,
                ctx,
                &mut empty,
            );
            if state.is_none() && !empty {
                report_left_out(ctx.viewport, Self::NAME, "it could not be prepared");
            }
            prepared.push(state);
        }
        prepared
    }

    fn execute(
        _run: &[DrawText],
        prepared: &Self::Prepared,
        _target: &DrawTarget,
        ctx: &mut GraphicsCtx<'_, '_, '_, '_>,
    ) -> bool {
        let mut complete = true;
        for text in prepared.iter().flatten() {
            complete &= text.draw(ctx);
        }
        complete
    }
}
