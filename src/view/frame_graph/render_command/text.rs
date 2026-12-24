use std::sync::Arc;

use super::*;
use crate::view::frame_graph::schedule::command::EffectSet;
use crate::view::render_pass::render_target::GraphicsPassContext;
use crate::view::render_pass::text_pass::{
    PreparedTexts, TextOriginTranslation, TextPassPreparedFragment, TextPassPreparedParams,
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
    type Prepared = PreparedTexts;

    fn defect(text: &DrawText, _textures: &[TextureDesc]) -> Option<&'static str> {
        geometry_defect(text.params.fragments.iter().flat_map(|fragment| {
            let TextPassPreparedFragment {
                origin,
                size,
                overhang,
                ..
            } = fragment;
            origin.iter().chain(size).chain(overhang)
        }))
    }

    fn bounds(text: &DrawText) -> Option<Rect> {
        enclosing(text.params.fragments.iter().map(|fragment| {
            let [x, y] = text.origin_translation.apply(fragment.origin);
            let [[dx, dy], [width, height]] = fragment.glyph_area();
            let [left, top] = [x + dx, y + dy];
            [[left, top], [left + width, top + height]]
        }))
    }

    fn needs_depth_stencil(text: &DrawText) -> bool {
        text.params
            .stencil_clip_id
            .or(text.pass_context.stencil_clip_id)
            .is_some()
    }

    fn describe(text: &DrawText, depth_stencil: bool) -> RenderCommandDesc {
        let mut desc = describe_drawing(None, depth_stencil.then(|| Self::access(text)));
        desc.absorbs = EffectSet::TRANSLATE | EffectSet::RECT_CLIP;
        desc.bounds = Self::bounds(text);
        desc
    }

    fn prepare(
        run: &[DrawText],
        target: &DrawTarget,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> Self::Prepared {
        let mut texts = PreparedTexts::new(target);
        for text in run {
            let prepared = texts.push(
                &text.params,
                text.origin_translation,
                text.pass_context,
                ctx.viewport,
            );
            if !prepared {
                report_left_out(ctx.viewport, Self::NAME, "it could not be prepared");
            }
        }
        texts
    }

    fn execute(
        _run: &[DrawText],
        prepared: &Self::Prepared,
        _target: &DrawTarget,
        ctx: &mut GraphicsCtx<'_, '_, '_, '_>,
    ) -> bool {
        prepared.draw(ctx)
    }
}
