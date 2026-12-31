//! Draws the scene's commands into the frame graph's command lists.

use glam::{DMat3, DVec2};

use super::traits::extent;
use crate::view::base_component::Rect;
use crate::view::frame_graph::FrameGraph;
use crate::view::frame_graph::render_command::{DrawText, report_left_out};
use crate::view::frame_graph::scene::Scene;
use crate::view::frame_graph::scene::targets::Targets;
use crate::view::frame_graph::scene::targets::backdrops::Backdrops;
use crate::view::frame_graph::scene::targets::behind::BehindBrush;
use crate::view::frame_graph::scene::targets::changes::Extent;
use crate::view::frame_graph::scene::targets::draw::{self, Brush, SceneCommand};
use crate::view::frame_graph::scene::targets::formats::TargetFormats;
use crate::view::frame_graph::scene::targets::retain::TargetUse;
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::schedule::input::TargetId;
use crate::view::gpu_paint::GpuPaintPlan;
use crate::view::paint::{PaintOp, PreparedBackdropOp};
use crate::view::render_pass::backdrop::{BackdropPlace, draw_backdrop};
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

/// Fills `root`, whose texture has the format of `formats`, with the planned
/// frame, and draws it after every pass added so far. Returns what it does
/// with each target. The outputs of GPU sources and the targets are kept
/// between frames as long as they fit into `budget` bytes, in that order, and
/// after them the pictures behind elements.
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
    (root, formats, is_kept): (TargetId, &TargetFormats, bool),
    budget: u64,
) -> Option<Vec<TargetUse>> {
    let mut left = budget;
    let mut claim = |bytes: u64| {
        let rest = left.checked_sub(bytes);
        left = rest.unwrap_or(left);
        rest.is_some()
    };
    let used = scene
        .gpu_source_commands()
        .filter_map(|command| match &command.params {
            PaintOp::PreparedGpu(op) => Some(&op.source),
            _ => None,
        });
    let plan = GpuPaintPlan::new(used, view.max_texture_dimension, &mut claim);
    let input = |op: &PaintOp| match op {
        PaintOp::PreparedGpu(op) => Some(plan.sources.get(&op.source.id.get()).cloned()),
        _ => None,
    };
    let root_target = (formats, is_kept);
    let reads = (input, &extent as Extent<'_, _>);
    let uses = viewport.plan_scene_targets(scene, targets, view, root_target, &mut claim, reads)?;
    let reusable = viewport.reusable_gpu_paint_sources(&plan);
    graph.set_gpu_paint_pass_resources(viewport.gpu_paint_pass_resources(&plan, &reusable));
    graph.set_reusable_gpu_paint_sources(reusable);
    graph.set_gpu_paint_source_plan(plan.sources, plan.transient);
    viewport.open_backdrops(left);
    let kept = viewport.drawn_lists();
    draw::draw(graph, scene, (targets, &uses), view, root, formats, kept);
    viewport.close_backdrops();
    graph.place_target(root);
    for reason in graph.take_refused_gpu_paint_passes() {
        report_left_out(viewport, "GPU paint", &reason);
    }
    Some(uses)
}

impl SceneCommand for PaintOp {
    fn is_self_contained(&self) -> bool {
        match self {
            Self::DrawRect(_)
            | Self::PreparedInlineIfcDecoration(_)
            | Self::PreparedText(_)
            | Self::PreparedImage(_)
            | Self::PreparedSvg(_) => true,
            // The passes that make their textures are in the graph.
            Self::Backdrop(_) | Self::PreparedShadow(_) | Self::PreparedGpu(_) => false,
        }
    }

    fn draw(&self, graph: &mut FrameGraph, brush: &Brush, backdrops: &mut Backdrops) {
        match self {
            Self::Backdrop(op) => brush.backdrop(graph, op, backdrops),
            Self::DrawRect(op) => brush.rect(graph, &op.params, op.mode),
            Self::PreparedInlineIfcDecoration(op) => {
                brush.rect(graph, &op.fill, RectRenderMode::FillOnly);
                if let Some(border) = &op.border {
                    brush.rect(graph, border, RectRenderMode::BorderOnly);
                }
            }
            Self::PreparedShadow(op) => brush.shadow(graph, op.shape, op.params),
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

    fn draw_behind(&self, graph: &mut FrameGraph, brush: &BehindBrush, backdrops: &mut Backdrops) {
        let Self::Backdrop(op) = self else {
            return;
        };
        let Rect {
            x,
            y,
            width,
            height,
        } = op.bounds;
        let [x, y] = brush.translation.apply([x, y]);
        let place = BackdropPlace {
            rect: [x, y, width, height],
            radii: op.radii,
            to_pixels: brush.to_pixels,
            pass_context: brush.pass_context,
            fade: brush.fade,
        };
        draw_backdrop(graph, brush.target, place, &op.look, backdrops);
    }
}

impl Brush {
    fn rect(&self, graph: &mut FrameGraph, params: &RectPassParams, mode: RectRenderMode) {
        let mut params = params.clone();
        params.position = self.translation().apply(params.position);
        params.opacity *= self.state.opacity;
        let input = DrawRectInput {
            pass_context: self.pass_context(),
            ..Default::default()
        };
        let mut rect = DrawRectPass::new(params, input, DrawRectOutput::default());
        rect.set_render_mode(mode);
        graph.draw_rect(self.target, rect);
    }

    fn backdrop(&self, graph: &mut FrameGraph, op: &PreparedBackdropOp, backdrops: &mut Backdrops) {
        let Rect {
            x,
            y,
            width,
            height,
        } = op.bounds;
        let [x, y] = self.translation().apply([x, y]);
        let place = BackdropPlace {
            rect: [x, y, width, height],
            radii: op.radii,
            to_pixels: DMat3::from_scale(DVec2::splat(self.scale.into())),
            pass_context: self.pass_context(),
            fade: None,
        };
        draw_backdrop(graph, self.target, place, &op.look, backdrops);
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
