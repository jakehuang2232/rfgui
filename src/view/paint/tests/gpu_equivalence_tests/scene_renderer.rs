//! Draws recordings the way a frame does.

use super::*;
use crate::view::frame_graph::scene::targets::formats::{TargetFormats, WideTargets};
use crate::view::frame_graph::scene::targets::retain::TargetUse;
use crate::view::paint::scene_recorder::draw::draw_scene;
use crate::view::paint::tests::scene_tests::frames::PlannedScene;

pub(super) const BUDGET: u64 = 256 * 1024 * 1024;

/// A viewport and its scene. What the one keeps is about the other.
pub(super) struct SceneRenderer {
    pub(super) viewport: Viewport,
    pub(super) scene: PlannedScene,
    pub(super) background: [f32; 4],
    /// Whether frames may leave something out.
    pub(super) may_miss: bool,
}

impl SceneRenderer {
    pub(super) fn new(background: [f32; 4]) -> Self {
        Self {
            viewport: Viewport::new(),
            scene: PlannedScene::default(),
            background,
            may_miss: false,
        }
    }

    pub(super) fn draw(
        &mut self,
        gpu: &NativeGpu,
        artifact: &RecordedFrame,
        view: &View,
        budget: u64,
    ) -> Result<(Vec<u8>, Vec<TargetUse>), String> {
        let (scene, targets) = self.scene.update(artifact, view);

        let mut uses = Vec::new();
        let (background, may_miss) = (self.background, self.may_miss);
        let draw = |viewport: &mut Viewport| {
            let mut graph = FrameGraph::new();
            graph.set_max_texture_dimension_2d(view.max_texture_dimension);
            graph.set_resident_shadow_templates(viewport.resident_shadow_templates());
            graph.set_surface_desc(viewport.frame_surface_desc());
            let [width, height] = view.target_size;
            let desc = TextureDesc::new(width, height, FORMAT, wgpu::TextureDimension::D2);
            let color = graph.declare_texture::<()>(desc).handle().unwrap();
            let root = graph.add_target(color, background.map(f64::from));
            let formats = TargetFormats::new(FORMAT, FORMAT, None, WideTargets::default());
            let root = (root, &formats, false);
            uses = draw_scene(&mut graph, viewport, scene, targets, view, root, budget).unwrap();
            add_present(&mut graph, &RenderTargetOut::with_handle(color))?;
            execute(&mut graph, viewport)?;
            assert!(may_miss || viewport.skipped_render_passes_for_test() == 0);
            Ok(())
        };
        let size = view.target_size;
        let pixels = read_back_frame(draw, gpu, &mut self.viewport, view.scale, FORMAT, size)?;
        Ok((pixels, uses))
    }
}

/// All of the small target the fixtures here are made for.
pub(super) fn small_view(host_offset: [f32; 2], incoming_scissor: Option<[u32; 4]>) -> View {
    View {
        scale: 1.0,
        host_offset,
        incoming_scissor,
        target_size: [WIDTH, HEIGHT],
        max_texture_dimension: 8192,
    }
}

/// Draws the recording twice. The second frame draws none of its targets
/// again, and shows the same. Returns the number of targets with the pixels.
pub(super) fn draw_and_reuse(
    gpu: &NativeGpu,
    artifact: &RecordedFrame,
    view: &View,
) -> Result<(usize, Vec<u8>), String> {
    let mut renderer = SceneRenderer::new([0.0; 4]);
    let (first, drawn) = renderer.draw(gpu, artifact, view, BUDGET)?;
    let is_kept = |it: &TargetUse| matches!(it, TargetUse::Draw(Some(_)));
    assert!(drawn.iter().all(is_kept), "{drawn:?}");
    let (second, reused) = renderer.draw(gpu, artifact, view, BUDGET)?;
    let is_reused = |it: &TargetUse| matches!(it, TargetUse::Reuse(_));
    assert!(reused.iter().all(is_reused), "{reused:?}");
    assert_eq!(drawn.len(), reused.len());
    assert!(first == second, "a reused target shows something else");
    Ok((drawn.len(), first))
}
