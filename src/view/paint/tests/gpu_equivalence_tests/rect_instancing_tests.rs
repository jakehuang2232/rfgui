use super::*;
use crate::view::frame_graph::render_command::DrawText;
use crate::view::inline_formatting_context::{
    InlineFormattingContext, InlineIfcInput, InlineIfcItem, InlineIfcLayoutOptions,
    InlineIfcSourceId, InlineIfcStyle,
};
use crate::view::render_pass::draw_rect_pass::{GradientPaint, GradientStopGpu};
use crate::view::render_pass::render_target::GraphicsPassScissor;
use crate::view::render_pass::text_pass::{TextPassPreparedFragment, TextPassPreparedParams};

const SIZE: [u32; 2] = [64, 32];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

fn rect(position: [f32; 2], size: [f32; 2], fill_color: [f32; 4]) -> DrawRectPass {
    rect_in(pass_context(), position, size, fill_color)
}

pub(super) fn rect_in(
    pass_context: GraphicsPassContext,
    position: [f32; 2],
    size: [f32; 2],
    fill_color: [f32; 4],
) -> DrawRectPass {
    DrawRectPass::new(
        RectPassParams {
            position,
            size,
            fill_color,
            opacity: 1.0,
            ..Default::default()
        },
        rect_input(pass_context),
        DrawRectOutput::default(),
    )
}

fn gradient_rect(position: [f32; 2], size: [f32; 2], gradient: &GradientPaint) -> DrawRectPass {
    DrawRectPass::new(
        RectPassParams {
            position,
            size,
            fill_color: [0.0, 1.0, 0.0, 1.0],
            opacity: 1.0,
            gradient: Some(gradient.clone()),
            ..Default::default()
        },
        rect_input(pass_context()),
        DrawRectOutput::default(),
    )
}

fn pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * width + x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
}

fn assert_near(actual: [u8; 4], expected: [u8; 4], case: &str) {
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| actual.abs_diff(expected) <= 3),
        "{case}: actual={actual:?}, expected={expected:?}"
    );
}

/// Renders one frame on a fresh viewport and returns `(pixels, draw calls,
/// instances)` for its rect draws.
fn render_rect_frame(
    mut graph: FrameGraph,
    target: RenderTargetOut,
    gpu: &NativeGpu,
) -> Result<(Vec<u8>, usize, usize), String> {
    add_present(&mut graph, &target)?;
    let mut viewport = Viewport::new();
    let (pixels, work) = crate::ui::profile_ui_work(|| {
        render_on_viewport_with_size(graph, gpu, &mut viewport, 1.0, FORMAT, SIZE)
    });
    Ok((pixels?, work.rect_draw_calls, work.rect_instances))
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_rect_runs_break_at_scissor_changes() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let (mut graph, list, target) = target_graph(SIZE, FORMAT);
    graph.draw_rect(list, rect([0.0, 0.0], [8.0, 8.0], RED));
    graph.draw_rect(list, rect([8.0, 0.0], [8.0, 8.0], RED));
    let clip = GraphicsPassContext {
        scissor_rect: Some(GraphicsPassScissor::Logical([16, 0, 4, SIZE[1]])),
        ..pass_context()
    };
    let clipped = rect_in(clip, [16.0, 0.0], [8.0, 8.0], BLUE);
    graph.draw_rect(list, clipped);
    graph.draw_rect(list, rect([24.0, 0.0], [8.0, 8.0], RED));
    let (pixels, draws, instances) = render_rect_frame(graph, target, gpu)?;
    assert_eq!(
        (draws, instances),
        (3, 4),
        "a scissor change splits the run"
    );
    for (x, expected) in [
        (4, [255, 0, 0, 255]),
        (12, [255, 0, 0, 255]),
        (18, [0, 0, 255, 255]),
        (22, [0; 4]),
        (28, [255, 0, 0, 255]),
    ] {
        assert_eq!(pixel(&pixels, SIZE[0], x, 4), expected, "x={x}");
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_rect_runs_break_at_stencil_reference_changes() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let (mut graph, list, target) = target_graph(SIZE, FORMAT);
    // The stencil starts out 0 everywhere: reference 1 must reject its rect,
    // which a run merged with its reference-0 neighbours would draw.
    for (x, clip_id, color) in [
        (0.0, 0, RED),
        (8.0, 0, RED),
        (16.0, 1, BLUE),
        (24.0, 0, RED),
    ] {
        let mut pass = rect([x, 0.0], [8.0, 8.0], color);
        pass.set_stencil_test(clip_id);
        graph.draw_rect(list, pass);
    }
    let (pixels, draws, instances) = render_rect_frame(graph, target, gpu)?;
    assert_eq!(
        (draws, instances),
        (3, 4),
        "a stencil reference change splits the run"
    );
    for (x, expected) in [
        (4, [255, 0, 0, 255]),
        (12, [255, 0, 0, 255]),
        (20, [0; 4]),
        (28, [255, 0, 0, 255]),
    ] {
        assert_eq!(pixel(&pixels, SIZE[0], x, 4), expected, "x={x}");
    }
    Ok(())
}

// Release thread-local text GPU objects before wgpu's own thread-local
// teardown, including when a pixel assertion panics.
pub(super) struct TextGpuCleanup;
impl Drop for TextGpuCleanup {
    fn drop(&mut self) {
        crate::view::render_pass::text_pass::clear_text_resources_cache();
    }
}

pub(super) fn blue_text_params() -> TextPassPreparedParams {
    text_params("MMM", [0, 0, 255, 255], [4.0, 4.0], [36.0, 24.0])
}

pub(super) fn text_params(
    text: &str,
    color: [u8; 4],
    origin: [f32; 2],
    size: [f32; 2],
) -> TextPassPreparedParams {
    let ifc = InlineFormattingContext::build_with_options(
        InlineIfcInput::new(vec![InlineIfcItem::TextSpan {
            source: InlineIfcSourceId(1),
            text: text.into(),
            style: Some(InlineIfcStyle {
                font_size: 12.0,
                line_height: 1.2,
                font_weight: 400,
                font_variant: crate::style::FontVariant::NORMAL,
                brush: crate::style::Color::rgba(color[0], color[1], color[2], color[3]),
                font_families: vec!["sans-serif".into()].into(),
                vertical_align: crate::style::VerticalAlign::Baseline,
            }),
        }]),
        InlineIfcLayoutOptions::new(Some(size[0].max(40.0)), true),
    );
    let staging_input =
        crate::view::inline_text_pass_adapter::inline_ifc_paint_input_to_text_pass_staging_input(
            &ifc.text_pass_paint_input(),
            1.0,
            0,
            1.0,
        );
    assert!(!staging_input.glyphs.is_empty());
    TextPassPreparedParams {
        staging_input: staging_input.into(),
        fragments: vec![TextPassPreparedFragment {
            origin,
            size,
            overhang: [0.0; 3],
            color: crate::view::render_pass::text_pass::UNTINTED,
        }],
        scissor_rect: None,
        stencil_clip_id: None,
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_rect_runs_flush_before_foreign_commands() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let _cleanup = TextGpuCleanup;
    let (mut graph, list, target) = target_graph(SIZE, FORMAT);
    graph.draw_rect(list, rect([0.0, 0.0], [44.0, 32.0], RED));
    let text = DrawText {
        params: Arc::new(blue_text_params()),
        origin_translation: Default::default(),
        pass_context: pass_context(),
    };
    graph.draw_text(list, text);
    // Reaches into the text's box, below its glyphs.
    graph.draw_rect(list, rect([38.0, 20.0], [18.0, 8.0], RED));
    let (pixels, draws, instances) = render_rect_frame(graph, target, gpu)?;
    assert_eq!((draws, instances), (2, 2), "text splits the run");
    // The pending rect must reach the render pass before the text commands:
    // drawn afterwards it would cover every glyph. Skip the anti-aliased
    // outermost pixel ring.
    let mut glyph_pixels = 0;
    for y in 1..SIZE[1] - 1 {
        for x in 1..43 {
            let [r, g, b, a] = pixel(&pixels, SIZE[0], x, y);
            assert_eq!(a, 255, "the rect stays opaque under the text at ({x},{y})");
            assert_eq!(g, 0);
            if b > r {
                glyph_pixels += 1;
            }
        }
    }
    assert!(glyph_pixels > 10, "text must draw over the earlier rect");
    assert_eq!(pixel(&pixels, SIZE[0], 52, 24), [255, 0, 0, 255]);
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_rect_run_blends_instances_in_order() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let (mut graph, list, target) = target_graph(SIZE, FORMAT);
    graph.draw_rect(list, rect([0.0, 0.0], [16.0, 8.0], [1.0, 0.0, 0.0, 0.5]));
    graph.draw_rect(list, rect([8.0, 0.0], [16.0, 8.0], [0.0, 0.0, 1.0, 0.5]));
    let (pixels, draws, instances) = render_rect_frame(graph, target, gpu)?;
    assert_eq!(
        (draws, instances),
        (1, 2),
        "translucent rects share one draw"
    );
    let red = premultiply([1.0, 0.0, 0.0, 0.5]);
    let blue = premultiply([0.0, 0.0, 1.0, 0.5]);
    for (x, expected) in [(4, red), (12, source_over(blue, red)), (20, blue)] {
        assert_near(
            pixel(&pixels, SIZE[0], x, 4),
            premultiplied_to_readback_rgba8(expected),
            &format!("x={x}"),
        );
    }
    Ok(())
}

fn follower_origin(index: u32) -> [f32; 2] {
    [(index % 20 * 4) as f32, (32 + index / 20 * 8) as f32]
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_gradient_stops_survive_growth_within_a_frame() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let size = [96, 48];
    let split = GradientPaint {
        axis: [0.0, 0.0, 24.0, 0.0],
        stops: [(0.0, RED), (0.5, RED), (0.5, BLUE), (1.0, BLUE)]
            .map(|(position, color)| GradientStopGpu {
                color,
                pos: [position, 0.0, 0.0, 0.0],
            })
            .into(),
        ..Default::default()
    };
    let green = GradientPaint {
        axis: [0.0, 0.0, 2.0, 0.0],
        stops: (0..8)
            .map(|index| GradientStopGpu {
                color: [0.0, 1.0, 0.0, 1.0],
                pos: [index as f32 / 7.0, 0.0, 0.0, 0.0],
            })
            .collect::<Vec<_>>()
            .into(),
        ..Default::default()
    };
    let mut viewport = Viewport::new();
    let mut sizes = Vec::new();
    for followers in [0, 40] {
        let (mut graph, list, target) = target_graph(size, FORMAT);
        graph.draw_rect(list, gradient_rect([8.0, 8.0], [24.0, 16.0], &split));
        // 4 + 40 * 8 stops outgrow the 256-stop buffer the first frame left.
        for index in 0..followers {
            let follower = gradient_rect(follower_origin(index), [4.0, 4.0], &green);
            graph.draw_rect(list, follower);
        }
        add_present(&mut graph, &target)?;
        let pixels = render_on_viewport_with_size(graph, gpu, &mut viewport, 1.0, FORMAT, size)?;
        sizes.push(viewport.gradient_stops_buffer_size_for_test());
        for (x, y, expected) in [(14, 16, [255, 0, 0, 255]), (26, 16, [0, 0, 255, 255])] {
            assert_eq!(
                pixel(&pixels, size[0], x, y),
                expected,
                "first gradient ({x},{y}) with {followers} followers"
            );
        }
        for index in 0..followers {
            let [x, y] = follower_origin(index).map(|v| v as u32 + 2);
            assert_eq!(
                pixel(&pixels, size[0], x, y),
                [0, 255, 0, 255],
                "follower {index}"
            );
        }
    }
    assert_eq!(
        sizes,
        [
            Some(crate::view::render_pass::draw_rect_pass::GRADIENT_STOPS_BUFFER_INITIAL_CAPACITY),
            Some(
                crate::view::render_pass::draw_rect_pass::GRADIENT_STOPS_BUFFER_INITIAL_CAPACITY
                    * 2
            ),
        ],
        "the second frame must grow the gradient buffer"
    );
    Ok(())
}
