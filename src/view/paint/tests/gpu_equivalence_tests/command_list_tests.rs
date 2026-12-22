//! Command lists draw what the graphics passes draw.
use super::rect_instancing_tests::{TextGpuCleanup, blue_text_params};
use super::*;
use crate::ui::UiWorkProfile;
use crate::view::frame_graph::render_command::DrawText;
use crate::view::frame_graph::schedule::input::TargetId;
use crate::view::frame_graph::slot::InSlot;
use crate::view::frame_graph::texture_resource::TextureHandle;
use crate::view::frame_graph::{
    ClearPass, GraphicsColorAttachmentOps, GraphicsPassBuilder, TextureDesc,
};
use crate::view::render_pass::clear_pass::{ClearInput, ClearOutput, ClearParams};
use crate::view::render_pass::render_target::{GraphicsPassContext, GraphicsPassScissor};
use crate::view::render_pass::shadow_module::{
    ShadowModuleSpec, ShadowParams, ShadowShape, build_shadow_module, draw_shadow,
};
use crate::view::render_pass::text_pass::{TextInput, TextOutput, TextPreparedInputPass};
use crate::view::render_pass::texture_composite_pass::{
    TextureCompositeInput, TextureCompositeOutput, TextureCompositeParams,
};
use crate::view::render_pass::{GraphicsCtx, GraphicsPass, TextureCompositePass};
use crate::view::viewport::allocation_errors::creation_failure_test_support::fail;

const SIZE: [u32; 2] = [64, 64];
const BACKGROUND: [f32; 4] = [0.2, 0.4, 0.6, 1.0];

fn rect(position: [f32; 2], size: [f32; 2], fill_color: [f32; 4]) -> DrawRectPass {
    DrawRectPass::new(
        RectPassParams {
            position,
            size,
            fill_color,
            opacity: 1.0,
            ..Default::default()
        },
        DrawRectInput::default(),
        DrawRectOutput::default(),
    )
}

/// Where the scene is drawn, one item at a time.
trait Canvas {
    type Target: Copy;

    /// A new target of the frame's size.
    fn target(&mut self, clear: [f32; 4]) -> (Self::Target, TextureHandle);
    fn rect(&mut self, target: Self::Target, rect: DrawRectPass, clip: GraphicsPassContext);
    fn text(&mut self, target: Self::Target);
    fn texture(
        &mut self,
        target: Self::Target,
        params: TextureCompositeParams,
        input: TextureCompositeInput,
    );
    fn shadow(&mut self, target: Self::Target, spec: ShadowModuleSpec);
}

struct Passes {
    graph: FrameGraph,
    ctx: UiBuildContext,
}

/// Every target of the scene has a depth and stencil attachment.
fn context() -> GraphicsPassContext {
    GraphicsPassContext {
        uses_depth_stencil: true,
        ..Default::default()
    }
}

impl Canvas for Passes {
    type Target = RenderTargetOut;

    fn target(&mut self, clear: [f32; 4]) -> (RenderTargetOut, TextureHandle) {
        let target = self.ctx.allocate_target(&mut self.graph);
        self.graph.add_graphics_pass(ClearPass::new(
            ClearParams::new(clear),
            ClearInput {
                pass_context: context(),
                clear_depth_stencil: true,
            },
            ClearOutput {
                render_target: target,
            },
        ));
        (target, target.handle().unwrap())
    }

    fn rect(&mut self, target: RenderTargetOut, mut rect: DrawRectPass, clip: GraphicsPassContext) {
        if rect.is_opaque_candidate() {
            rect.set_opaque_depth_order(self.ctx.next_opaque_rect_order());
        }
        let input = rect.draw_rect_input_mut();
        input.render_target = RenderTargetIn::with_handle(target.handle().unwrap());
        input.pass_context = clip;
        rect.set_output(target);
        self.graph.add_draw_rect_pass(rect);
    }

    fn text(&mut self, target: RenderTargetOut) {
        self.graph.add_graphics_pass(TextPreparedInputPass::new(
            blue_text_params(),
            TextInput {
                pass_context: context(),
            },
            TextOutput {
                render_target: target,
            },
        ));
    }

    fn texture(
        &mut self,
        target: RenderTargetOut,
        params: TextureCompositeParams,
        input: TextureCompositeInput,
    ) {
        let output = TextureCompositeOutput {
            render_target: target,
        };
        self.graph
            .add_texture_composite_pass(TextureCompositePass::new(params, input, output));
    }

    fn shadow(&mut self, target: RenderTargetOut, spec: ShadowModuleSpec) {
        assert!(build_shadow_module(
            &mut self.graph,
            ShadowModuleSpec {
                output: target,
                ..spec
            }
        ));
    }
}

struct Lists(FrameGraph);

impl Canvas for Lists {
    type Target = TargetId;

    fn target(&mut self, clear: [f32; 4]) -> (TargetId, TextureHandle) {
        let desc = TextureDesc::new(SIZE[0], SIZE[1], FORMAT, wgpu::TextureDimension::D2);
        let color = self.0.declare_texture::<()>(desc).handle().unwrap();
        (self.0.add_target(color, clear.map(f64::from)), color)
    }

    fn rect(&mut self, target: TargetId, mut rect: DrawRectPass, clip: GraphicsPassContext) {
        rect.draw_rect_input_mut().pass_context = clip;
        self.0.draw_rect(target, rect);
    }

    fn text(&mut self, target: TargetId) {
        let text = DrawText {
            params: Arc::new(blue_text_params()),
            origin_translation: Default::default(),
            pass_context: context(),
        };
        self.0.draw_text(target, text);
    }

    fn texture(
        &mut self,
        target: TargetId,
        params: TextureCompositeParams,
        input: TextureCompositeInput,
    ) {
        let output = TextureCompositeOutput::default();
        self.0
            .draw_texture(target, TextureCompositePass::new(params, input, output));
    }

    fn shadow(&mut self, target: TargetId, spec: ShadowModuleSpec) {
        assert!(draw_shadow(&mut self.0, target, &spec));
    }
}

/// Returns the root target.
fn draw_scene<C: Canvas>(canvas: &mut C) -> (C::Target, TextureHandle) {
    let clip = |stencil_clip_id, scissor: Option<[u32; 4]>| GraphicsPassContext {
        scissor_rect: scissor.map(GraphicsPassScissor::Logical),
        stencil_clip_id,
        uses_depth_stencil: true,
    };
    let (child, child_color) = canvas.target([0.0; 4]);
    canvas.rect(
        child,
        rect([30.0, 34.0], [20.0, 20.0], [1.0, 1.0, 0.0, 1.0]),
        context(),
    );
    canvas.rect(
        child,
        rect([40.0, 40.0], [18.0, 18.0], [0.0, 1.0, 1.0, 0.5]),
        context(),
    );

    let (root, root_color) = canvas.target(BACKGROUND);
    canvas.shadow(
        root,
        ShadowModuleSpec {
            shape: ShadowShape::rounded_rect(6.0, 34.0, 16.0, 16.0, 4.0),
            params: ShadowParams {
                blur_radius: 4.0,
                ..Default::default()
            },
            scale_factor: 1.0,
            pass_context: context(),
            output: Default::default(),
        },
    );
    let mut rounded = rect([4.0, 32.0], [16.0, 16.0], [1.0, 0.0, 0.0, 1.0]);
    rounded.set_border_radius(4.0);
    canvas.rect(root, rounded, context());
    canvas.rect(
        root,
        rect([12.0, 40.0], [16.0, 16.0], [0.0, 1.0, 0.0, 0.5]),
        clip(None, Some([0, 0, 26, 64])),
    );
    canvas.text(root);

    // Only the lower half of the clipped rectangle is inside the clip.
    let mut mask = rect([44.0, 12.0], [16.0, 8.0], [1.0; 4]);
    mask.set_color_write_enabled(false);
    mask.set_stencil_increment(0);
    canvas.rect(root, mask, context());
    canvas.rect(
        root,
        rect([44.0, 4.0], [16.0, 16.0], [1.0, 0.0, 1.0, 1.0]),
        clip(Some(1), None),
    );

    let image = solid_upload(
        crate::view::sampled_texture::SampledTextureId::Image(
            crate::view::sampled_texture::ImageAssetId::for_test(1),
        ),
        1,
        [255, 128, 0, 192],
    );
    canvas.texture(
        root,
        direct_sampled_params([46.0, 24.0, 8.0, 8.0]),
        TextureCompositeInput::from_sampled_texture(image, Default::default(), context()),
    );
    canvas.texture(
        root,
        TextureCompositeParams {
            bounds: [0.0, 0.0, SIZE[0] as f32, SIZE[1] as f32],
            source_is_premultiplied: true,
            opacity: 0.5,
            ..Default::default()
        },
        TextureCompositeInput::from_render_target(
            InSlot::with_handle(child_color),
            Default::default(),
            context(),
        ),
    );
    (root, root_color)
}

/// Presents the list and returns the pixels with the work of the frame.
fn render_lists(
    mut graph: FrameGraph,
    root: TargetId,
    root_color: TextureHandle,
    gpu: &NativeGpu,
) -> Result<(Vec<u8>, UiWorkProfile), String> {
    graph.place_target(root);
    add_present(&mut graph, &RenderTargetOut::with_handle(root_color))?;
    let draw = |viewport: &mut Viewport| -> Result<(), String> {
        graph.set_surface_desc(viewport.frame_surface_desc());
        let mut scheduled = graph
            .compile_scheduled(viewport)
            .map_err(|error| format!("list graph compile failed: {error:?}"))?;
        graph
            .execute_scheduled(viewport, &mut scheduled)
            .map_err(|error| format!("list graph execute failed: {error:?}"))?;
        assert_eq!(viewport.skipped_render_passes_for_test(), 0);
        Ok(())
    };
    let mut viewport = Viewport::new();
    let (pixels, work) =
        crate::ui::profile_ui_work(|| read_back_frame(draw, gpu, &mut viewport, 1.0, FORMAT, SIZE));
    Ok((pixels?, work))
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_command_lists_match_the_passes() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let _cleanup = TextGpuCleanup;

    let mut passes = Passes {
        graph: FrameGraph::new(),
        ctx: UiBuildContext::new(SIZE[0], SIZE[1], FORMAT, 1.0),
    };
    let (target, _) = draw_scene(&mut passes);
    add_present(&mut passes.graph, &target)?;
    let expected =
        render_on_viewport_with_size(passes.graph, gpu, &mut Viewport::new(), 1.0, FORMAT, SIZE)?;

    let mut lists = Lists(FrameGraph::new());
    let (root, root_color) = draw_scene(&mut lists);
    let (actual, _) = render_lists(lists.0, root, root_color, gpu)?;

    let pixel = |pixels: &[u8], x: usize, y: usize| -> [u8; 4] {
        let at = (y * SIZE[0] as usize + x) * 4;
        pixels[at..at + 4].try_into().unwrap()
    };
    let background = [51, 102, 153, 255];
    // One point in each item, to be sure the scene shows all of them.
    for (name, x, y) in [
        ("shadow", 9, 49),
        ("opaque rectangle", 8, 38),
        ("translucent rectangle", 22, 52),
        ("clipped rectangle", 50, 16),
        ("image", 49, 28),
        ("child target", 34, 38),
    ] {
        assert_ne!(pixel(&expected, x, y), background, "{name}");
    }
    assert_eq!(pixel(&expected, 50, 8), background, "outside the clip");
    for y in 0..SIZE[1] as usize {
        for x in 0..SIZE[0] as usize {
            let (expected, actual) = (pixel(&expected, x, y), pixel(&actual, x, y));
            assert!(
                std::iter::zip(expected, actual).all(|(a, b)| a.abs_diff(b) <= 1),
                "({x},{y}): passes={expected:?}, lists={actual:?}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_command_lists_count_passes_draws_and_state_changes() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let mut lists = Lists(FrameGraph::new());
    let (child, child_color) = lists.target([0.0; 4]);
    let (root, root_color) = lists.target(BACKGROUND);
    let square = |x| rect([x, 0.0], [8.0, 8.0], [1.0, 0.0, 0.0, 1.0]);
    lists.rect(child, square(0.0), context());
    // Two rectangles in one draw, a composite, and a rectangle in a draw of
    // its own.
    lists.rect(root, square(8.0), context());
    lists.rect(root, square(16.0), context());
    lists.texture(
        root,
        TextureCompositeParams {
            bounds: [0.0, 0.0, SIZE[0] as f32, SIZE[1] as f32],
            source_is_premultiplied: true,
            ..Default::default()
        },
        TextureCompositeInput::from_render_target(
            InSlot::with_handle(child_color),
            Default::default(),
            context(),
        ),
    );
    lists.rect(root, square(24.0), context());

    let (_, work) = render_lists(lists.0, root, root_color, gpu)?;
    // The root is drawn into the surface itself, so nothing is copied there.
    assert_eq!(work.render_passes_begun, 2);
    assert_eq!((work.rect_draw_calls, work.rect_instances), (3, 4));
    assert_eq!(work.draw_calls, 4);
    // Pipeline, bind group and scissor for each draw, and the composite's
    // stencil reference.
    assert_eq!(work.render_state_changes, 4 * 3 + 1);
    Ok(())
}

/// Fills nothing, whatever it was to fill.
struct Fails(TextureHandle);

impl GraphicsPass for Fails {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        let output = RenderTargetOut::with_handle(self.0);
        builder.write_color(&output, GraphicsColorAttachmentOps::clear([1.0; 4]));
    }

    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        ctx.mark_execution_failed();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Middle {
    Nothing,
    Undrawn,
    Uncreated,
}

/// Something in the middle of the frame is missing, for one reason or
/// another, and everything else is there.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_what_fails_is_missing_and_nothing_else() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let _failures = fail("Uncreated");
    let render = |middle: Middle| {
        let mut viewport = Viewport::new();
        let draw = |viewport: &mut Viewport| {
            let mut lists = Lists(FrameGraph::new());
            let (root, color) = lists.target(BACKGROUND);
            let green = rect([8.0; 2], [32.0; 2], [0.0, 1.0, 0.0, 0.5]);
            lists.rect(root, green, context());
            if middle != Middle::Nothing {
                let format = TextureDesc::new(64, 64, FORMAT, wgpu::TextureDimension::D2);
                let desc = match middle {
                    Middle::Uncreated => format.with_label("Uncreated"),
                    _ => format,
                };
                let missing = lists.0.declare_texture::<()>(desc).handle().unwrap();
                lists.0.add_generator(Fails(missing));
                let (between, between_color) = lists.target([0.0; 4]);
                for (target, source) in [(between, missing), (root, between_color)] {
                    let params = direct_sampled_params([0.0, 0.0, 64.0, 64.0]);
                    let source = InSlot::with_handle(source);
                    let input = TextureCompositeInput::from_render_target(
                        source,
                        Default::default(),
                        context(),
                    );
                    lists.texture(target, params, input);
                }
            }
            let red = rect([24.0; 2], [32.0; 2], [1.0, 0.0, 0.0, 0.5]);
            lists.rect(root, red, context());
            let mut graph = lists.0;
            graph.place_target(root);
            add_present(&mut graph, &RenderTargetOut::with_handle(color))?;
            graph.set_surface_desc(viewport.frame_surface_desc());
            let mut scheduled = graph
                .compile_scheduled(viewport)
                .map_err(|error| format!("{error:?}"))?;
            graph
                .execute_scheduled(viewport, &mut scheduled)
                .map_err(|error| format!("{error:?}"))
        };
        let pixels = read_back_frame(draw, gpu, &mut viewport, 1.0, FORMAT, SIZE)?;
        Ok::<_, String>((pixels, viewport.missing_work_retries_for_test()))
    };
    let (expected, retries) = render(Middle::Nothing)?;
    assert_eq!(retries, 0);
    for middle in [Middle::Undrawn, Middle::Uncreated] {
        assert!(render(middle)? == (expected.clone(), 1));
    }
    Ok(())
}
