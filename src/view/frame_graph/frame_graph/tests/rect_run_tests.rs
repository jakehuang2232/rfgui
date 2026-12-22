use super::*;
use crate::view::render_pass::draw_rect_pass::{
    DrawRectInput, DrawRectOutput, RectPassParams, RenderTargetIn, RenderTargetOut,
};
use crate::view::render_pass::render_target::GraphicsPassContext;

/// Draws nothing, but takes a place between the rectangles.
struct EmptyPass;

impl GraphicsPass for EmptyPass {
    fn setup(&mut self, _builder: &mut crate::view::frame_graph::GraphicsPassBuilder<'_, '_>) {}

    fn execute(&mut self, _ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {}
}

fn test_texture_desc() -> TextureDesc {
    TextureDesc::new(
        1,
        1,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureDimension::D2,
    )
}

fn rect_into(target: TextureHandle, x: f32, uses_depth_stencil: bool) -> DrawRectPass {
    let mut params = RectPassParams::default();
    params.position = [x, 0.0];
    DrawRectPass::new(
        params,
        DrawRectInput {
            render_target: RenderTargetIn::with_handle(target),
            pass_context: GraphicsPassContext {
                uses_depth_stencil,
                ..Default::default()
            },
        },
        DrawRectOutput {
            render_target: RenderTargetOut::with_handle(target),
        },
    )
}

#[test]
fn rectangles_join_the_last_run_only_while_it_declares_the_same_target() {
    let mut graph = FrameGraph::new();
    let first = graph
        .declare_texture::<()>(test_texture_desc())
        .handle()
        .unwrap();
    let second = graph
        .declare_texture::<()>(test_texture_desc())
        .handle()
        .unwrap();

    let run = graph.add_draw_rect_pass(rect_into(first, 0.0, false));
    assert_eq!(graph.add_draw_rect_pass(rect_into(first, 1.0, false)), run);
    let other_target = graph.add_draw_rect_pass(rect_into(second, 2.0, false));
    let back = graph.add_draw_rect_pass(rect_into(first, 3.0, false));
    let depth = graph.add_draw_rect_pass(rect_into(first, 4.0, true));
    let mut clearing = rect_into(first, 5.0, true);
    clearing.set_clear_target(true);
    let cleared = graph.add_draw_rect_pass(clearing);
    let after_clear = graph.add_draw_rect_pass(rect_into(first, 6.0, true));
    graph.add_graphics_pass(EmptyPass);
    let after_other_pass = graph.add_draw_rect_pass(rect_into(first, 7.0, true));
    graph
        .add_pass_sink(after_other_pass, ExternalSinkKind::SurfacePresent)
        .unwrap();
    let after_sink = graph.add_draw_rect_pass(rect_into(first, 8.0, true));

    let handles = [
        run,
        other_target,
        back,
        depth,
        cleared,
        after_clear,
        after_other_pass,
        after_sink,
    ];
    for pair in handles.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }
    assert_eq!(
        graph
            .test_graphics_passes::<RectRunPass>()
            .iter()
            .map(|run| run.test_rect_count())
            .collect::<Vec<_>>(),
        vec![2, 1, 1, 1, 1, 1, 1, 1]
    );
    // Every rectangle keeps its place in drawing order.
    assert_eq!(
        graph
            .test_rect_pass_snapshots()
            .iter()
            .map(|rect| f32::from_bits(rect.position_bits[0]))
            .collect::<Vec<_>>(),
        vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]
    );
}
