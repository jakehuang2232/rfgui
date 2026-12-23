//! Command lists on a GPU.
use super::rect_instancing_tests::{TextGpuCleanup, blue_text_params, rect_in};
use super::*;
use crate::ui::UiWorkProfile;
use crate::view::frame_graph::render_command::DrawText;
use crate::view::frame_graph::slot::InSlot;
use crate::view::frame_graph::texture_resource::TextureHandle;
use crate::view::frame_graph::{GraphicsColorAttachmentOps, GraphicsPassBuilder};
use crate::view::render_pass::render_target::GraphicsPassScissor;
use crate::view::render_pass::shadow_module::{
    ShadowModuleSpec, ShadowParams, ShadowShape, draw_shadow,
};
use crate::view::render_pass::texture_composite_pass::{
    TextureCompositeInput, TextureCompositeOutput, TextureCompositeParams,
};
use crate::view::render_pass::{GraphicsCtx, GraphicsPass, TextureCompositePass};
use crate::view::viewport::allocation_errors::creation_failure_test_support::fail;

const SIZE: [u32; 2] = [64, 64];
const BACKGROUND: [f32; 4] = [0.2, 0.4, 0.6, 1.0];

fn rect(position: [f32; 2], size: [f32; 2], fill_color: [f32; 4]) -> DrawRectPass {
    rect_in(pass_context(), position, size, fill_color)
}

pub(super) struct Lists(pub(super) FrameGraph);

impl Lists {
    /// A new target of the frame's size.
    pub(super) fn target(&mut self, clear: [f32; 4]) -> (TargetId, TextureHandle) {
        let desc = TextureDesc::new(SIZE[0], SIZE[1], FORMAT, wgpu::TextureDimension::D2);
        let color = self.0.declare_texture::<()>(desc).handle().unwrap();
        (self.0.add_target(color, clear.map(f64::from)), color)
    }

    fn text(&mut self, target: TargetId) {
        let text = DrawText {
            params: Arc::new(blue_text_params()),
            origin_translation: Default::default(),
            pass_context: pass_context(),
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

/// Something of every kind, in two targets. Returns the root one.
fn draw_scene(lists: &mut Lists) -> (TargetId, TextureHandle) {
    let clip = |stencil_clip_id, scissor: Option<[u32; 4]>| GraphicsPassContext {
        scissor_rect: scissor.map(GraphicsPassScissor::Logical),
        stencil_clip_id,
        uses_depth_stencil: true,
    };
    let (child, child_color) = lists.target([0.0; 4]);
    lists.0.draw_rect(
        child,
        rect([30.0, 34.0], [20.0, 20.0], [1.0, 1.0, 0.0, 1.0]),
    );
    lists.0.draw_rect(
        child,
        rect([40.0, 40.0], [18.0, 18.0], [0.0, 1.0, 1.0, 0.5]),
    );

    let (root, root_color) = lists.target(BACKGROUND);
    lists.shadow(
        root,
        ShadowModuleSpec {
            shape: ShadowShape::rounded_rect(6.0, 34.0, 16.0, 16.0, 4.0),
            params: ShadowParams {
                blur_radius: 4.0,
                ..Default::default()
            },
            scale_factor: 1.0,
            pass_context: pass_context(),
            output: Default::default(),
        },
    );
    let mut rounded = rect([4.0, 32.0], [16.0, 16.0], [1.0, 0.0, 0.0, 1.0]);
    rounded.set_border_radius(4.0);
    lists.0.draw_rect(root, rounded);
    lists.0.draw_rect(
        root,
        rect_in(
            clip(None, Some([0, 0, 26, 64])),
            [12.0, 40.0],
            [16.0, 16.0],
            [0.0, 1.0, 0.0, 0.5],
        ),
    );
    lists.text(root);

    // Only the lower half of the clipped rectangle is inside the clip.
    let mut mask = rect([44.0, 12.0], [16.0, 8.0], [1.0; 4]);
    mask.set_color_write_enabled(false);
    mask.set_stencil_increment(0);
    lists.0.draw_rect(root, mask);
    lists.0.draw_rect(
        root,
        rect_in(
            clip(Some(1), None),
            [44.0, 4.0],
            [16.0, 16.0],
            [1.0, 0.0, 1.0, 1.0],
        ),
    );

    let image = solid_upload(
        crate::view::sampled_texture::SampledTextureId::Image(
            crate::view::sampled_texture::ImageAssetId::for_test(1),
        ),
        1,
        [255, 128, 0, 192],
    );
    lists.texture(
        root,
        direct_sampled_params([46.0, 24.0, 8.0, 8.0]),
        TextureCompositeInput::from_sampled_texture(image, Default::default(), pass_context()),
    );
    lists.texture(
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
            pass_context(),
        ),
    );
    (root, root_color)
}

/// Presents the list and returns the pixels with the work of the frame.
pub(super) fn render_lists(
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
fn native_command_lists_draw_every_kind_of_command() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let _cleanup = TextGpuCleanup;
    let mut lists = Lists(FrameGraph::new());
    let (root, root_color) = draw_scene(&mut lists);
    let (pixels, _) = render_lists(lists.0, root, root_color, gpu)?;

    let pixel = |x: usize, y: usize| -> [u8; 3] {
        let at = (y * SIZE[0] as usize + x) * 4;
        pixels[at..at + 3].try_into().unwrap()
    };
    let background = [0.2, 0.4, 0.6];
    let over = |color: [f32; 3], alpha: f32, below: [f32; 3]| {
        std::array::from_fn::<_, 3, _>(|at| color[at] * alpha + below[at] * (1.0 - alpha))
    };
    let (red, green, yellow, cyan) = (
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 1.0],
    );
    let orange = [
        1.0,
        f32::from(srgb_byte_to_linear_surface_byte(128)) / 255.0,
        0.0,
    ];
    for (name, [x, y], expected) in [
        ("nothing", [60, 60], background),
        ("a rectangle over its shadow", [8, 38], red),
        ("a translucent one over it", [16, 44], over(green, 0.5, red)),
        ("inside the stencil clip", [50, 16], [1.0, 0.0, 1.0]),
        ("outside the stencil clip", [50, 8], background),
        (
            "an image",
            [49, 28],
            over(orange, 192.0 / 255.0, background),
        ),
        (
            "a target at half opacity",
            [34, 38],
            over(yellow, 0.5, background),
        ),
        (
            "two rectangles in that target",
            [44, 44],
            over(over(cyan, 0.5, yellow), 0.5, background),
        ),
    ] {
        let expected = expected.map(|channel| (channel * 255.0).round() as u8);
        let drawn = pixel(x, y);
        assert!(
            std::iter::zip(drawn, expected).all(|(a, b)| a.abs_diff(b) <= 2),
            "{name} at ({x},{y}): {drawn:?} instead of {expected:?}"
        );
    }
    let [r, g, b] = pixel(9, 49);
    assert!(r < 51 && g < 102 && b < 153, "a shadow below the rectangle");
    assert!(pixel(27, 44)[1] <= 102, "outside the scissor");
    let is_ink = |[r, g, b]: [u8; 3]| r < 30 && g < 60 && b > 180;
    let ink = (4..40).flat_map(|x| (4..28).map(move |y| (x, y)));
    let ink = ink.filter(|&(x, y)| is_ink(pixel(x, y))).count();
    assert!(ink > 10, "text: {ink} pixels");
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
    lists.0.draw_rect(child, square(0.0));
    // Two rectangles in one draw, a composite, and a rectangle in a draw of
    // its own.
    lists.0.draw_rect(root, square(8.0));
    lists.0.draw_rect(root, square(16.0));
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
            pass_context(),
        ),
    );
    lists.0.draw_rect(root, square(24.0));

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
            lists.0.draw_rect(root, green);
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
                        pass_context(),
                    );
                    lists.texture(target, params, input);
                }
            }
            let red = rect([24.0; 2], [32.0; 2], [1.0, 0.0, 0.0, 0.5]);
            lists.0.draw_rect(root, red);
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
