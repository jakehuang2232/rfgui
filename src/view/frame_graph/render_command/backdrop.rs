use glam::Mat3;

use super::*;
use crate::style::{ColorMatrix, GlassLook};
use crate::view::frame_graph::scene::targets::behind::Fade;
use crate::view::frame_graph::schedule::command::EffectSet;
use crate::view::render_pass::backdrop::{PreparedBackdrops, execute_backdrops, prepare_backdrops};
use crate::view::render_pass::render_target::GraphicsPassContext;

/// A changed copy of what the target held, in place of what it holds in a
/// rounded rectangle.
pub(crate) struct DrawBackdrop {
    /// The copy. Its first texel starts at `origin`, in physical pixels of
    /// the target, and each is as wide as `texel` of them.
    pub(crate) source: TextureHandle,
    pub(crate) origin: [f32; 2],
    pub(crate) texel: f32,
    /// Position and size of all it touches, in physical pixels.
    pub(crate) bounds: [f32; 4],
    /// Position and size, where `to_local` takes physical pixels.
    pub(crate) rect: [f32; 4],
    /// Top left, top right, bottom right, bottom left.
    pub(crate) radii: [f32; 4],
    pub(crate) to_local: Mat3,
    pub(crate) colors: Option<ColorMatrix>,
    /// Its `depth` and `refraction` are lengths where `rect` is.
    pub(crate) glass: Option<GlassLook>,
    pub(crate) fade: Option<Fade>,
    pub(crate) pass_context: GraphicsPassContext,
}

impl DrawBackdrop {
    pub(super) fn samples(&self) -> [Option<TextureHandle>; 2] {
        [Some(self.source), self.fade.map(|fade| fade.texture)]
    }
}

pub(super) struct Backdrops;

impl RenderCommandKind for Backdrops {
    const NAME: &'static str = "backdrop";
    type Params = DrawBackdrop;
    type Prepared = PreparedBackdrops;

    fn defect(backdrop: &DrawBackdrop, textures: &[TextureDesc]) -> Option<&'static str> {
        let mut samples = backdrop.samples().into_iter().flatten();
        let defect = samples.find_map(|sample| sampling_defect(sample, textures));
        defect.or_else(|| {
            let matrices = [
                backdrop.to_local,
                backdrop
                    .fade
                    .map_or(Mat3::IDENTITY, |fade| fade.to_texels.as_mat3()),
            ];
            let matrices = matrices.map(|matrix| matrix.to_cols_array());
            let geometry = backdrop.rect.iter().chain(&backdrop.radii);
            geometry_defect(
                geometry
                    .chain(&backdrop.origin)
                    .chain(matrices.as_flattened()),
            )
        })
    }

    /// Only its scissor limits it for sure.
    fn bounds(_backdrop: &DrawBackdrop) -> Option<Rect> {
        None
    }

    fn needs_depth_stencil(_backdrop: &DrawBackdrop) -> bool {
        true
    }

    fn describe(backdrop: &DrawBackdrop, depth_stencil: bool) -> RenderCommandDesc {
        let access = depth_stencil.then(|| Self::access(backdrop));
        let mut desc = describe_drawing(backdrop.samples().into_iter().flatten(), access);
        desc.absorbs = EffectSet::RECT_CLIP;
        desc
    }

    fn prepare(
        run: &[DrawBackdrop],
        target: &DrawTarget,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> PreparedBackdrops {
        let prepared = prepare_backdrops(run, target, ctx);
        for _ in 0..prepared.missing(run.len()) {
            report_left_out(ctx.viewport, Self::NAME, "it could not be prepared");
        }
        prepared
    }

    fn execute(
        run: &[DrawBackdrop],
        prepared: &PreparedBackdrops,
        target: &DrawTarget,
        ctx: &mut GraphicsCtx<'_, '_, '_, '_>,
    ) -> bool {
        execute_backdrops(run, prepared, target, ctx)
    }
}
