//! Draws the scene's commands into the frame graph's command lists.

use crate::view::frame_graph::FrameGraph;
use crate::view::frame_graph::render_command::DrawText;
use crate::view::frame_graph::scene::targets::Targets;
use crate::view::frame_graph::scene::targets::draw::{self, Brush, SceneCommand};
use crate::view::frame_graph::scene::targets::retain::TargetUse;
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{MaskEdge, OrderItem, Scene};
use crate::view::frame_graph::schedule::input::TargetId;
use crate::view::gpu_paint::GpuPaintPlan;
use crate::view::paint::PaintOp;
use crate::view::render_pass::draw_rect_pass::{
    DrawRectInput, DrawRectOutput, DrawRectPass, RectPassParams, RectRenderMode,
};
use crate::view::render_pass::shadow_module::{
    ShadowModuleSpec, ShadowParams, ShadowShape, draw_shadow,
};
use crate::view::render_pass::texture_composite_pass::{
    TextureCompositeInput, TextureCompositeOutput, TextureCompositeParams, TextureCompositePass,
};
use crate::view::sampled_texture::SampledTextureUpload;
use crate::view::viewport::Viewport;

/// Fills `root`, whose texture has the format `format`, with the planned
/// frame, and draws it after every pass added so far. Returns what it does
/// with each target. The outputs of GPU sources and the targets are kept
/// between frames as long as they fit into `budget` bytes, in that order.
/// They are about this scene, so a viewport always draws the same one.
///
/// Returns `None`, and draws nothing, if `root` `is_kept` from the last
/// submitted frame and shows the planned one already.
pub(crate) fn draw_scene(
    graph: &mut FrameGraph,
    viewport: &mut Viewport,
    scene: &Scene<PaintOp>,
    targets: &Targets,
    view: &View,
    (root, format, is_kept): (TargetId, wgpu::TextureFormat, bool),
    budget: u64,
) -> Option<Vec<TargetUse>> {
    let mut left = budget;
    let mut claim = |bytes: u64| {
        let rest = left.checked_sub(bytes);
        left = rest.unwrap_or(left);
        rest.is_some()
    };
    let used = scene.paint_order().filter_map(|item| match item {
        OrderItem::Command(id) => match &scene.command(id)?.params {
            PaintOp::PreparedGpu(op) => Some(&op.source),
            _ => None,
        },
        OrderItem::Segment(_) => None,
    });
    let plan = GpuPaintPlan::new(used, view.max_texture_dimension, &mut claim);
    let input = |op: &PaintOp| match op {
        PaintOp::PreparedGpu(op) => Some(plan.sources.get(&op.source.id.get()).cloned()),
        _ => None,
    };
    let root_target = (format, is_kept);
    let uses = viewport.plan_scene_targets(scene, targets, view, root_target, &mut claim, input)?;
    graph.set_reusable_gpu_paint_sources(viewport.reusable_gpu_paint_sources(&plan));
    graph.set_gpu_paint_source_plan(plan.sources, plan.transient);
    draw::draw(graph, scene, (targets, &uses), view, root, format);
    graph.place_target(root);
    Some(uses)
}

impl SceneCommand for PaintOp {
    fn draw(&self, graph: &mut FrameGraph, brush: &Brush) {
        match self {
            Self::DrawRect(op) => brush.rect(graph, &op.params, op.mode),
            Self::PreparedInlineIfcDecoration(op) => {
                brush.rect(graph, &op.fill, RectRenderMode::FillOnly);
                if let Some(border) = &op.border {
                    brush.rect(graph, border, RectRenderMode::BorderOnly);
                }
            }
            Self::PreparedShadow(op) => brush.shadow(graph, op.shape, op.params),
            Self::PreparedScrollbarOverlay(op) => {
                let first = (&op.track_shadow, &op.track, &op.thumb_shadow, &op.thumb);
                for (track_shadow, track, thumb_shadow, thumb) in
                    std::iter::once(first).chain(op.secondary_axis())
                {
                    brush.shadow(graph, track_shadow.shape, track_shadow.params);
                    brush.rect(graph, &track.params, track.mode);
                    brush.shadow(graph, thumb_shadow.shape, thumb_shadow.params);
                    brush.rect(graph, &thumb.params, thumb.mode);
                }
            }
            // Text absorbs no opacity, so a group's never gets here.
            Self::PreparedText(op) => graph.draw_text(
                brush.target,
                DrawText {
                    params: op.params.clone(),
                    origin_translation: brush.translation(),
                    pass_context: brush.pass_context(),
                },
            ),
            Self::PreparedImage(op) => brush.image(graph, op.params, &op.upload),
            Self::PreparedSvg(op) => brush.image(graph, op.params, &op.upload),
            Self::PreparedGpu(op) => op.source.draw(
                graph,
                brush.target,
                brush.placed(op.params),
                brush.pass_context(),
            ),
        }
    }

    /// Masks are recorded as rectangles; anything else masks nothing.
    fn draw_mask(&self, graph: &mut FrameGraph, brush: &Brush, edge: MaskEdge) {
        let Self::DrawRect(op) = self else {
            return;
        };
        let mut rect = brush.rect_pass(&op.params, op.mode);
        match edge {
            MaskEdge::Push => rect.set_stencil_increment(brush.state.stencil),
            MaskEdge::Pop => rect.set_stencil_decrement(brush.state.stencil),
        }
        rect.set_color_write_enabled(false);
        graph.draw_rect(brush.target, rect);
    }
}

impl Brush {
    fn rect_pass(&self, params: &RectPassParams, mode: RectRenderMode) -> DrawRectPass {
        let mut params = params.clone();
        params.position = self.translation().apply(params.position);
        params.opacity *= self.state.opacity;
        let input = DrawRectInput {
            pass_context: self.pass_context(),
            ..Default::default()
        };
        let mut rect = DrawRectPass::new(params, input, DrawRectOutput::default());
        rect.set_render_mode(mode);
        rect
    }

    fn rect(&self, graph: &mut FrameGraph, params: &RectPassParams, mode: RectRenderMode) {
        graph.draw_rect(self.target, self.rect_pass(params, mode));
    }

    fn shadow(&self, graph: &mut FrameGraph, shape: ShadowShape, mut params: ShadowParams) {
        let [x, y] = self.translation().apply([shape.x, shape.y]);
        params.opacity *= self.state.opacity;
        let spec = ShadowModuleSpec {
            shape: ShadowShape { x, y, ..shape },
            params,
            scale_factor: self.scale,
            pass_context: self.pass_context(),
            output: Default::default(),
        };
        // One without a size draws nothing.
        draw_shadow(graph, self.target, &spec);
    }

    fn image(
        &self,
        graph: &mut FrameGraph,
        params: TextureCompositeParams,
        upload: &SampledTextureUpload,
    ) {
        let input = TextureCompositeInput::from_sampled_texture(
            upload.clone(),
            Default::default(),
            self.pass_context(),
        );
        let output = TextureCompositeOutput::default();
        graph.draw_texture(
            self.target,
            TextureCompositePass::new(self.placed(params), input, output),
        );
    }

    fn placed(&self, mut params: TextureCompositeParams) -> TextureCompositeParams {
        let translation = self.translation();
        let [x, y, width, height] = params.bounds;
        let [x, y] = translation.apply([x, y]);
        params.bounds = [x, y, width, height];
        for corner in params.quad_positions.iter_mut().flatten() {
            *corner = translation.apply(*corner);
        }
        params.opacity *= self.state.opacity;
        params
    }
}
