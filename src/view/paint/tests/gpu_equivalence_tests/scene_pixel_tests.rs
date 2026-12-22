//! Frames drawn from a scene against the renderer frames still use, from the
//! same recordings.
//!
//! Elements that paint nothing count towards the size of the old renderer's
//! surfaces, and not of a scene's targets. That moves the edges a transform
//! resamples, so whatever is transformed here paints something itself.

use super::rect_instancing_tests::TextGpuCleanup;
use super::*;
use crate::ui::RsxNode;
use crate::view::frame_graph::TextureDesc;
use crate::view::frame_graph::scene::isolate::isolate;
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::frame_graph::scene::targets::plan;
use crate::view::frame_graph::scene::targets::retain::TargetUse;
use crate::view::frame_graph::scene::view::View;
use crate::view::paint::planning_tests::exact_self_clip_shadow_artifact;
use crate::view::paint::scene_adapter::SceneAdapter;
use crate::view::paint::scene_adapter::artifact_properties::ArtifactProperties;
use crate::view::paint::scene_adapter::draw::draw_scene;
use crate::view::paint::scene_adapter::traits::fades_exactly;
use crate::view::paint::tests::scene_tests::Random;
use crate::view::paint::tests::scene_tests::planner::view;
use crate::view::paint::tests::scene_tests::resolve_tests::{HOST_OFFSETS, INCOMING, recordings};
use crate::view::paint::tests::scene_tests::targets_tests::{
    paints_late_in_a_group, random_tree, with_something_everywhere,
};
use crate::view::paint::{
    ArtifactSurfaceRasterContext, emit_prepared_artifact_surface_frame_from_pool,
    prepare_artifact_surface_raster_plan, seal_prepared_artifact_surface_frame,
};
use crate::view::viewport::{record_rendered_frame_for_test, set_scroll_offset_by_id};

mod kept_tests;
mod trees;

const EXTENT: [u32; 2] = [420, 360];
const BACKGROUND: [f32; 4] = [0.2, 0.4, 0.6, 1.0];
/// What rounding a blend can change.
const BLENDED_ONCE: u8 = 1;
/// The renderer in use draws scrolled content into a texture first.
const BLENDED_TWICE: u8 = 2;
const BUDGET: u64 = 256 * 1024 * 1024;

/// Both renderers, each with what it keeps between frames.
pub(super) struct Renderers<'a> {
    gpu: &'a NativeGpu,
    old: Viewport,
    new: SceneRenderer,
}

/// A viewport and its scene. What the one keeps is about the other.
struct SceneRenderer {
    viewport: Viewport,
    adapter: SceneAdapter,
    /// Whether frames may leave something out.
    may_miss: bool,
}

impl SceneRenderer {
    fn new() -> Self {
        Self {
            viewport: Viewport::new(),
            adapter: SceneAdapter::default(),
            may_miss: false,
        }
    }

    fn draw(
        &mut self,
        gpu: &NativeGpu,
        artifact: &PaintArtifact,
        view: &View,
        budget: u64,
    ) -> Result<(Vec<u8>, Vec<TargetUse>), String> {
        assert_eq!(self.adapter.update(artifact).problems, []);
        let scene = self.adapter.scene();
        let properties = ArtifactProperties::new(artifact);
        let mut resolver = Resolver::new(&properties, scene.snap_chain(), view.scale);
        let isolation = isolate(scene, &mut resolver, view, fades_exactly);
        let targets = plan(scene, &mut resolver, view, &isolation);

        let [width, height] = view.target_size;
        let mut uses = Vec::new();
        let may_miss = self.may_miss;
        let draw = |viewport: &mut Viewport| {
            let mut graph = FrameGraph::new();
            graph.set_max_texture_dimension_2d(view.max_texture_dimension);
            graph.set_resident_shadow_templates(viewport.resident_shadow_templates());
            graph.set_surface_desc(viewport.frame_surface_desc());
            let desc = TextureDesc::new(width, height, FORMAT, wgpu::TextureDimension::D2);
            let color = graph.declare_texture::<()>(desc).handle().unwrap();
            let root = graph.add_target(color, BACKGROUND.map(f64::from));
            let root = (root, FORMAT, false);
            uses = draw_scene(&mut graph, viewport, scene, &targets, view, root, budget).unwrap();
            add_present(&mut graph, &RenderTargetOut::with_handle(color))?;
            let mut scheduled = graph
                .compile_scheduled(viewport)
                .map_err(|error| format!("{error:?}"))?;
            graph
                .execute_scheduled(viewport, &mut scheduled)
                .map_err(|error| format!("{error:?}"))?;
            assert!(may_miss || viewport.skipped_render_passes_for_test() == 0);
            Ok(())
        };
        let size = view.target_size;
        let pixels = read_back_frame(draw, gpu, &mut self.viewport, view.scale, FORMAT, size)?;
        Ok((pixels, uses))
    }
}

impl<'a> Renderers<'a> {
    pub(super) fn new(gpu: &'a NativeGpu) -> Self {
        let mut old = Viewport::new();
        // It would draw masks nested past the stencil's depth at the wrong
        // size.
        old.set_surface_forwarding_enabled(false);
        Self {
            gpu,
            old,
            new: SceneRenderer::new(),
        }
    }

    fn draw_old(&mut self, artifact: &PaintArtifact, view: &View) -> Result<Vec<u8>, String> {
        let [width, height] = view.target_size;
        let draw = |viewport: &mut Viewport| {
            let context = ArtifactSurfaceRasterContext::new(
                view.scale,
                FORMAT,
                view.host_offset,
                view.incoming_scissor,
                view.target_size,
                view.max_texture_dimension,
                BUDGET,
            );
            let plan = prepare_artifact_surface_raster_plan(artifact.clone(), context.unwrap())
                .map_err(|error| format!("{error:?}"))?;
            let frame =
                seal_prepared_artifact_surface_frame(plan).map_err(|error| format!("{error:?}"))?;
            let mut graph = FrameGraph::new();
            graph.set_max_texture_dimension_2d(view.max_texture_dimension);
            graph.set_resident_shadow_templates(viewport.resident_shadow_templates());
            graph.set_surface_desc(viewport.frame_surface_desc());
            let mut ctx = UiBuildContext::new(width, height, FORMAT, view.scale);
            let target = ctx.allocate_target(&mut graph);
            ctx.set_current_target(target);
            graph.add_graphics_pass(crate::view::frame_graph::ClearPass::new(
                crate::view::render_pass::clear_pass::ClearParams::new(BACKGROUND),
                crate::view::render_pass::clear_pass::ClearInput {
                    pass_context: ctx.graphics_pass_context(),
                    clear_depth_stencil: true,
                },
                crate::view::render_pass::clear_pass::ClearOutput {
                    render_target: target,
                },
            ));
            emit_prepared_artifact_surface_frame_from_pool(viewport, None, frame, &mut graph, ctx);
            add_present(&mut graph, &target)?;
            graph
                .compile_with_upload(viewport)
                .map_err(|error| format!("{error:?}"))?;
            graph
                .execute_profiled(viewport, false)
                .map_err(|error| format!("{error:?}"))?;
            Ok(())
        };
        let size = view.target_size;
        read_back_frame(draw, self.gpu, &mut self.old, view.scale, FORMAT, size)
    }

    fn draw_new(&mut self, artifact: &PaintArtifact, view: &View) -> Result<Vec<u8>, String> {
        Ok(self.new.draw(self.gpu, artifact, view, BUDGET)?.0)
    }

    /// The largest difference of a channel, or `None` when nothing is drawn.
    pub(super) fn difference(
        &mut self,
        label: &str,
        artifact: &PaintArtifact,
        view: &View,
    ) -> Option<u8> {
        let label = format!("{label} in {view:?}");
        let old = self.draw_old(artifact, view);
        let old = old.unwrap_or_else(|error| panic!("{label}: {error}"));
        let new = self.draw_new(artifact, view);
        let new = new.unwrap_or_else(|error| panic!("{label}: {error}"));
        let is_plain = |pixels: &[u8]| pixels.chunks_exact(4).all(|pixel| pixel == &pixels[..4]);
        let differences = std::iter::zip(&old, &new).map(|(old, new)| old.abs_diff(*new));
        let (index, largest) = (0_usize..).zip(differences).max_by_key(|&(_, by)| by)?;
        if largest > BLENDED_ONCE {
            let pixel = index / 4;
            let width = view.target_size[0] as usize;
            println!("{label}: {largest} at {:?}", [pixel % width, pixel / width]);
        }
        (!is_plain(&old) || !is_plain(&new)).then_some(largest)
    }

    /// What `tree` records, its scroll containers from the outside in at
    /// `offsets`.
    fn record(
        &self,
        tree: &RsxNode,
        offsets: &[f32],
        scale: f32,
        is_ready: impl Fn(&PaintArtifact) -> bool,
    ) -> Result<PaintArtifact, String> {
        let [width, height] = EXTENT.map(|size| (size as f32 * scale) as u32);
        let mut viewport = Viewport::new();
        for frame in 0..400 {
            let (device, queue) = (self.gpu.device.clone(), self.gpu.queue.clone());
            viewport.begin_offscreen_test_frame(device, queue, width, height, FORMAT)?;
            viewport.set_scale_factor(scale);
            viewport.render_rsx(tree)?;
            let artifact = record_rendered_frame_for_test(&viewport);
            // The first frame only finds the containers.
            if frame > 0 && is_ready(&artifact) {
                return Ok(artifact);
            }
            let arena = viewport.node_arena();
            let mut containers = artifact.scroll_nodes.clone();
            containers.sort_by_key(|scroll| scroll.parent.is_some());
            for (scroll, offset) in containers.iter().zip(offsets) {
                let id = arena.get(scroll.owner).unwrap().element.stable_id();
                let root = artifact
                    .owner_nodes
                    .iter()
                    .find(|owner| owner.parent.is_none());
                assert!(set_scroll_offset_by_id(
                    arena,
                    root.unwrap().owner,
                    id,
                    (0.0, *offset)
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Err("the resources never got ready".to_owned())
    }

    fn compare_trees<const N: usize>(
        &mut self,
        trees: [(&str, RsxNode); N],
        tolerance: u8,
    ) -> Result<(), String> {
        for scale in [1.0, 1.5, 2.0] {
            // In order, so that later ones find what earlier ones kept.
            for (label, tree) in &trees {
                let artifact = self.record(tree, &[], scale, |_| true)?;
                let difference = self.difference(label, &artifact, &view(scale, [0.0; 2], None));
                assert!(difference.is_some_and(|by| by <= tolerance), "{label}");
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn recordings_draw_the_same_pixels() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let _cleanup = TextGpuCleanup;
    for (label, _, mut artifact) in recordings() {
        with_something_everywhere(&mut artifact);
        for scale in [1.0, 1.5, 2.0] {
            for (host, incoming) in [([0.0; 2], None), (HOST_OFFSETS[2], Some(INCOMING))] {
                let view = view(scale, host, incoming);
                // The incoming clip leaves nothing of some.
                let difference = renderers.difference(&label, &artifact, &view);
                assert!(difference.is_none_or(|by| by <= BLENDED_ONCE), "{label}");
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn random_trees_draw_the_same_pixels() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    for seed in 0..100 {
        let artifact = random_tree(&mut Random(seed));
        // The old renderer refuses some of these.
        if paints_late_in_a_group(&artifact) {
            continue;
        }
        for scale in [1.0, 1.5] {
            let view = view(scale, [0.0; 2], None);
            let difference = renderers.difference(&format!("seed {seed}"), &artifact, &view);
            assert!(
                difference.is_none_or(|by| by <= BLENDED_ONCE),
                "seed {seed}"
            );
        }
    }
    Ok(())
}

/// The scroll offsets put the content fully in view, partly, and out of it.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn scrolled_content_draws_the_same_pixels() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let _cleanup = TextGpuCleanup;
    let tree = trees::scrolled();
    let has_all = |artifact: &PaintArtifact| {
        let is_svg = |op: &PaintOp| matches!(op, PaintOp::PreparedSvg(_));
        artifact.ops.iter().any(is_svg)
    };
    for scale in [1.0, 1.5, 2.0] {
        for (outer, inner) in [(0.0, 0.0), (13.0, 7.0), (60.5, 31.25), (150.0, 60.0)] {
            let artifact = renderers.record(&tree, &[outer, inner], scale, has_all)?;
            let label = format!("scrolled by {outer} and {inner}");
            let difference = renderers.difference(&label, &artifact, &view(scale, [0.0; 2], None));
            assert!(difference.is_some_and(|by| by <= BLENDED_TWICE), "{label}");
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn groups_draw_the_same_pixels() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let _cleanup = TextGpuCleanup;
    renderers.compare_trees(trees::boxes_in_a_group(), BLENDED_ONCE)?;
    renderers.compare_trees(trees::text_in_a_group(), BLENDED_ONCE)?;
    renderers.compare_trees(
        [("an anchored box", trees::anchored_in_perspective())],
        BLENDED_TWICE,
    )
}

/// The renderer in use draws the popup with the rest of its group, below
/// what comes after the group.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_popup_shows_over_what_covers_its_group() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let tree = trees::popup_of_a_covered_group();
    let artifact = renderers.record(&tree, &[], 1.0, |_| true)?;
    let pixels = renderers.draw_new(&artifact, &view(1.0, [0.0; 2], None))?;
    let mix = |over: [u8; 3], under: [u8; 3]| {
        let channel = |axis: usize| {
            let [over, under] = [over, under]
                .map(|color: [u8; 3]| f32::from(srgb_byte_to_linear_surface_byte(color[axis])));
            (over + under) / 2.0
        };
        [channel(0), channel(1), channel(2)]
    };
    let [red, green, blue, paper] = [[200, 30, 30], [30, 160, 60], [30, 30, 200], [240, 236, 228]];
    for (at, expected) in [
        ([40, 40], mix(red, paper)),
        ([90, 65], mix(blue, blue)),
        ([120, 75], mix(green, blue)),
        ([120, 120], mix(green, paper)),
    ] {
        let start = ((at[1] * EXTENT[0] + at[0]) * 4) as usize;
        let drawn = &pixels[start..start + 3];
        let is_close =
            std::iter::zip(drawn, expected).all(|(a, b)| (f32::from(*a) - b).abs() < 2.0);
        assert!(is_close, "{drawn:?} at {at:?} instead of {expected:?}");
    }
    Ok(())
}

/// Its clip applies to the shadow it casts and to nothing after it.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_clipped_shadow_that_goes_and_returns_draws_the_same_pixels() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let with_shadow = exact_self_clip_shadow_artifact();
    let mut without = with_shadow.clone();
    let shadows = without
        .ops
        .iter()
        .take_while(|op| matches!(op, PaintOp::PreparedShadow(_)));
    let shadows = shadows.count();
    without.ops.drain(..shadows);
    without.chunks[0].op_range.end -= shadows;
    let identity = &mut without.chunks[0].payload_identity;
    let PaintPayloadIdentity::PreparedShadows(_, rects) = identity else {
        panic!("a decoration with shadows");
    };
    *identity = PaintPayloadIdentity::PreparedRects(Arc::clone(rects));
    let view = view(2.0, [0.0; 2], None);
    for (label, artifact) in [
        ("with a shadow", &with_shadow),
        ("without it", &without),
        ("with it again", &with_shadow),
    ] {
        let difference = renderers.difference(label, artifact, &view);
        assert!(difference.is_some_and(|by| by <= BLENDED_ONCE), "{label}");
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn masks_past_the_stencil_depth_draw_the_same_pixels() -> Result<(), String> {
    // Layout and recording recurse once for each level.
    let thread = std::thread::Builder::new().stack_size(256 * 1024 * 1024);
    let compared = thread.spawn(|| {
        let gpu = native_gpu_test_context()?;
        let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
        renderers.compare_trees([("deep masks", trees::deeply_masked())], BLENDED_ONCE)
    });
    compared.unwrap().join().unwrap()
}
