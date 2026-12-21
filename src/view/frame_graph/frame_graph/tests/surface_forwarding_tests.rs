use super::*;
use crate::view::render_pass::ClearPass;
use crate::view::render_pass::clear_pass::{ClearInput, ClearOutput, ClearParams};
use crate::view::render_pass::render_target::GraphicsPassContext;

struct Fixture {
    graph: FrameGraph,
    color: OutSlot<TextureResource, ()>,
    depth: TextureHandle,
    clear: PassHandle,
    draws: Vec<PassHandle>,
    present: PassHandle,
}

struct Options {
    clear_alpha: f32,
    color_desc: TextureDesc,
    surface: Option<SurfaceDesc>,
}

fn surface_desc() -> SurfaceDesc {
    SurfaceDesc {
        width: 1,
        height: 1,
        format: wgpu::TextureFormat::Rgba8Unorm,
        sample_count: 1,
        depth_stencil_format: Some(wgpu::TextureFormat::Depth24PlusStencil8),
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            clear_alpha: 1.0,
            color_desc: test_texture_desc(),
            surface: Some(surface_desc()),
        }
    }
}

fn depth_context() -> GraphicsPassContext {
    GraphicsPassContext {
        uses_depth_stencil: true,
        ..Default::default()
    }
}

fn draw_rect(color: TextureHandle) -> DrawRectPass {
    DrawRectPass::new(
        RectPassParams::default(),
        DrawRectInput {
            render_target: RenderTargetIn::with_handle(color),
            pass_context: depth_context(),
        },
        DrawRectOutput {
            render_target: RenderTargetOut::with_handle(color),
        },
    )
}

/// A viewport-shaped frame: clear and draw into a root target with a paired
/// depth/stencil texture, then present it.
fn fixture_with(options: Options, extra: impl FnOnce(&mut FrameGraph, TextureHandle)) -> Fixture {
    let mut graph = FrameGraph::new();
    graph.set_surface_desc(options.surface);
    let depth_desc =
        test_depth_stencil_texture_desc().with_sample_count(options.color_desc.sample_count());
    let color = graph.declare_texture::<()>(options.color_desc);
    let color_handle = color.handle().unwrap();
    let depth = graph.declare_texture::<()>(depth_desc).handle().unwrap();
    graph.pair_texture_attachment(color_handle, AttachmentTarget::Texture(depth));
    let clear = graph.add_graphics_pass(ClearPass::new(
        ClearParams::new([0.1, 0.2, 0.3, options.clear_alpha]),
        ClearInput {
            pass_context: depth_context(),
            clear_depth_stencil: true,
        },
        ClearOutput {
            render_target: RenderTargetOut::with_handle(color_handle),
        },
    ));
    let draws = vec![
        graph.add_graphics_pass(RectRunPass::new(draw_rect(color_handle))),
        graph.add_graphics_pass(RectRunPass::new(draw_rect(color_handle))),
    ];
    extra(&mut graph, color_handle);
    let present = graph.add_graphics_pass(make_present_pass(&color));
    graph
        .add_pass_sink(present, ExternalSinkKind::SurfacePresent)
        .unwrap();
    Fixture {
        graph,
        color,
        depth,
        clear,
        draws,
        present,
    }
}

fn fixture(options: Options) -> Fixture {
    fixture_with(options, |_, _| {})
}

fn binding(compiled: &CompiledGraph, handle: TextureHandle) -> Option<ExternalTextureBinding> {
    compiled
        .resources
        .iter()
        .find(|resource| resource.handle == ResourceHandle::Texture(handle))
        .and_then(|resource| resource.external_binding)
}

fn assert_not_forwarded(mut fixture: Fixture, case: &str) {
    fixture.graph.compile().expect(case);
    let compiled = fixture.graph.compiled_graph().unwrap();
    assert!(
        !compiled.culled_passes.contains(&fixture.present.0),
        "{case}: the present pass must run"
    );
    assert_eq!(
        binding(compiled, fixture.color.handle().unwrap()),
        None,
        "{case}"
    );
    assert_eq!(binding(compiled, fixture.depth), None, "{case}");
}

#[test]
fn opaque_root_renders_into_the_surface_without_a_present_pass() {
    let mut fixture = fixture(Options::default());
    fixture.graph.compile().unwrap();
    let color = fixture.color.handle().unwrap();
    let compiled = fixture.graph.compiled_graph().unwrap();

    assert_eq!(compiled.culled_passes, vec![fixture.present.0]);
    assert_eq!(
        binding(compiled, color),
        Some(ExternalTextureBinding::SurfaceColor)
    );
    assert_eq!(
        binding(compiled, fixture.depth),
        Some(ExternalTextureBinding::SurfaceDepthStencil)
    );
    assert!(
        compiled
            .allocation_plan
            .texture_allocations
            .iter()
            .all(|entry| !entry.resources.contains(&color)
                && !entry.resources.contains(&fixture.depth)),
        "bound textures must not be allocated"
    );
    for pass in &compiled.passes {
        let PassDetails::Graphics(graphics) = &pass.descriptor.details else {
            panic!("graphics only");
        };
        assert!(
            graphics
                .color_attachments
                .iter()
                .all(|attachment| attachment.target == AttachmentTarget::Surface)
        );
        assert_eq!(
            graphics
                .depth_stencil_attachment
                .as_ref()
                .map(|attachment| attachment.target),
            Some(AttachmentTarget::Surface)
        );
    }
    let mut group = vec![fixture.clear.0];
    group.extend(fixture.draws.iter().map(|pass| pass.0));
    assert!(matches!(
        &compiled.execution_plan.steps[..],
        [CompiledExecuteStep::GraphicsPassGroup(RenderPassGroup { pass_indices, .. })]
            if *pass_indices == group
    ));
    assert!(compiled.passes.last().unwrap().is_root);
    // The compiled sink follows the promoted pass; the declared one stays.
    let last_writer = *fixture.draws.last().unwrap();
    assert_eq!(
        compiled
            .external_sinks
            .iter()
            .map(|sink| sink.target)
            .collect::<Vec<_>>(),
        vec![ExternalSinkTarget::Pass(last_writer)]
    );
    assert_eq!(
        fixture
            .graph
            .external_sinks
            .iter()
            .map(|sink| sink.target)
            .collect::<Vec<_>>(),
        vec![ExternalSinkTarget::Pass(fixture.present)]
    );

    // The declared graph keeps the logical target.
    let PassDetails::Graphics(declared) =
        &fixture.graph.pass_descriptors()[fixture.clear.0].details
    else {
        panic!("graphics only");
    };
    assert_eq!(
        declared.color_attachments[0].target,
        AttachmentTarget::Texture(color)
    );
}

#[test]
fn non_opaque_clear_keeps_the_present_pass() {
    assert_not_forwarded(
        fixture(Options {
            clear_alpha: 0.5,
            ..Default::default()
        }),
        "non-opaque clear",
    );
}

#[derive(Default)]
struct UnknownAlphaWriter {
    target: OutSlot<TextureResource, ()>,
}

impl GraphicsPass for UnknownAlphaWriter {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        builder.set_graphics_merge_policy(GraphicsPassMergePolicy::Mergeable);
        builder.write_color(&self.target, GraphicsColorAttachmentOps::load());
        builder.read_output_depth();
        builder.read_output_stencil();
    }

    fn execute(&mut self, _ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {}
}

#[test]
fn writer_with_unknown_alpha_keeps_the_present_pass() {
    assert_not_forwarded(
        fixture_with(Options::default(), |graph, color| {
            graph.add_graphics_pass(UnknownAlphaWriter {
                target: OutSlot::with_handle(color),
            });
        }),
        "unknown alpha writer",
    );
}

struct SampleIntoPass {
    input: InSlot<TextureResource, ()>,
    output: OutSlot<TextureResource, ()>,
}

impl GraphicsPass for SampleIntoPass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        let source = OutSlot::with_handle(self.input.handle().unwrap());
        builder.read_texture(&mut self.input, &source);
        builder.write_color(
            &self.output,
            GraphicsColorAttachmentOps::clear([0.0, 0.0, 0.0, 0.0]),
        );
    }

    fn execute(&mut self, _ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {}
}

#[test]
fn root_target_used_elsewhere_keeps_the_present_pass() {
    assert_not_forwarded(
        fixture_with(Options::default(), |graph, color| {
            let output = graph.declare_texture::<()>(test_texture_desc());
            graph
                .add_texture_sink(&output, ExternalSinkKind::Readback)
                .unwrap();
            graph.add_graphics_pass(SampleIntoPass {
                input: InSlot::with_handle(color),
                output,
            });
        }),
        "root sampled by another live pass",
    );
    assert_not_forwarded(
        fixture_with(Options::default(), |graph, color| {
            graph
                .add_texture_sink(
                    &OutSlot::<TextureResource, ()>::with_handle(color),
                    ExternalSinkKind::Readback,
                )
                .unwrap();
        }),
        "root is a sink target",
    );
}

#[test]
fn root_target_shape_must_match_the_surface() {
    let cases = [
        (
            "size",
            SurfaceDesc {
                width: 2,
                ..surface_desc()
            },
            test_texture_desc(),
        ),
        (
            "format",
            SurfaceDesc {
                format: wgpu::TextureFormat::Bgra8Unorm,
                ..surface_desc()
            },
            test_texture_desc(),
        ),
        (
            "multisampled root",
            surface_desc(),
            test_texture_desc().with_sample_count(4),
        ),
        (
            "depth/stencil format",
            SurfaceDesc {
                depth_stencil_format: None,
                ..surface_desc()
            },
            test_texture_desc(),
        ),
    ];
    for (case, surface, color_desc) in cases {
        assert_not_forwarded(
            fixture(Options {
                surface: Some(surface),
                color_desc,
                ..Default::default()
            }),
            case,
        );
    }
}

#[test]
fn undescribed_surface_keeps_the_present_pass() {
    assert_not_forwarded(
        fixture(Options {
            surface: None,
            ..Default::default()
        }),
        "no surface",
    );
}

#[test]
fn topology_cache_keeps_forwarding_until_the_clear_alpha_changes() {
    let mut viewport = Viewport::new();
    let mut first = fixture(Options::default());
    let (cold, key) = first
        .graph
        .compile_with_upload_cached(&mut viewport, None)
        .unwrap();
    assert!(!cold.topology_cache_hit);
    let cached = first.graph.take_compiled_graph().unwrap();

    let mut second = fixture(Options::default());
    let (hit, key) = second
        .graph
        .compile_with_upload_cached(&mut viewport, Some((key, cached)))
        .unwrap();
    assert!(hit.topology_cache_hit);
    let compiled = second.graph.compiled_graph().unwrap();
    assert_eq!(compiled.culled_passes, vec![second.present.0]);
    assert_eq!(
        binding(compiled, second.color.handle().unwrap()),
        Some(ExternalTextureBinding::SurfaceColor)
    );
    let cached = second.graph.take_compiled_graph().unwrap();

    let mut translucent = fixture(Options {
        clear_alpha: 0.5,
        ..Default::default()
    });
    let (miss, _) = translucent
        .graph
        .compile_with_upload_cached(&mut viewport, Some((key, cached)))
        .unwrap();
    assert!(!miss.topology_cache_hit);
    let compiled = translucent.graph.compiled_graph().unwrap();
    assert!(!compiled.culled_passes.contains(&translucent.present.0));
    assert_eq!(binding(compiled, translucent.color.handle().unwrap()), None);
}
