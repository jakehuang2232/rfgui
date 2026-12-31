use super::allocate::{AllocationFailureReason, DeviceSupport};
use super::*;
use crate::view::frame_graph::schedule::command::{
    Permits, ResourceRead, ResourceWrite, SideEffects, WriteAccess,
};
use crate::view::frame_graph::schedule::input::{SequenceItem, Work};
use crate::view::frame_graph::schedule::schedule;
use crate::view::frame_graph::slot::OutSlot;
use crate::view::frame_graph::texture_resource::TextureResource;
use crate::view::frame_graph::{BufferReadUsage, BufferResource, GraphicsPassBuilder};
use crate::view::render_pass::ClearPass;
use crate::view::render_pass::clear_pass::{ClearInput, ClearOutput, ClearParams};
use crate::view::render_pass::draw_rect_pass::{RenderTargetIn, RenderTargetOut};
use crate::view::render_pass::present_surface_pass::{
    PresentSurfaceInput, PresentSurfaceOutput, PresentSurfaceParams, PresentSurfacePass,
};
use crate::view::render_pass::render_target::GraphicsPassContext;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

type Texture = OutSlot<TextureResource, ()>;

/// Declares whatever a test gives it, and draws nothing.
struct Declares<F>(F);

impl<F: FnMut(&mut GraphicsPassBuilder<'_, '_>)> GraphicsPass for Declares<F> {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        (self.0)(builder);
    }

    fn execute(&mut self, _ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {}
}

pub(super) fn add_pass(
    graph: &mut FrameGraph,
    setup: impl FnMut(&mut GraphicsPassBuilder<'_, '_>) + 'static,
) -> PassHandle {
    graph.add_graphics_pass(declares(setup))
}

pub(super) fn declares(
    setup: impl FnMut(&mut GraphicsPassBuilder<'_, '_>) + 'static,
) -> impl GraphicsPass + 'static {
    Declares(setup)
}

fn add_writer(graph: &mut FrameGraph, texture: Texture) -> PassHandle {
    add_pass(graph, move |builder| {
        builder.write_color(&texture, GraphicsColorAttachmentOps::load());
    })
}

pub(super) fn texture_desc(width: u32) -> TextureDesc {
    TextureDesc::new(width, 1, FORMAT, wgpu::TextureDimension::D2)
}

pub(super) fn surface_desc() -> SurfaceDesc {
    SurfaceDesc {
        width: 1,
        height: 1,
        format: FORMAT,
        sample_count: 1,
        depth_stencil_format: Some(wgpu::TextureFormat::Depth24PlusStencil8),
    }
}

fn works(graph: &mut FrameGraph) -> Vec<Work> {
    graph.set_up_passes().unwrap();
    let input = graph.schedule_input().unwrap();
    input
        .sequence
        .into_iter()
        .map(|item| match item {
            SequenceItem::Pass(work) => work,
            SequenceItem::Target(target) => panic!("unexpected {target:?}"),
        })
        .collect()
}

fn schedule_graph(graph: &mut FrameGraph) -> Schedule {
    graph.set_up_passes().unwrap();
    schedule(&graph.schedule_input().unwrap()).unwrap()
}

#[test]
fn a_pass_gets_only_the_permits_and_side_effects_it_declares() {
    let mut graph = FrameGraph::new();
    add_pass(&mut graph, |_| {});
    add_pass(&mut graph, |builder| {
        builder.set_graphics_merge_policy(GraphicsPassMergePolicy::Mergeable);
        builder.order_by_declared_resources();
    });
    add_pass(&mut graph, |builder| builder.always_run());

    let declared: Vec<_> = works(&mut graph)
        .iter()
        .map(|work| {
            (
                work.desc.permits,
                work.desc.side_effects,
                work.request_pending,
            )
        })
        .collect();
    assert_eq!(
        declared,
        [
            (Permits::empty(), SideEffects::empty(), false),
            (
                Permits::MERGE | Permits::ORDER_BY_RESOURCES,
                SideEffects::empty(),
                false
            ),
            (Permits::empty(), SideEffects::OPAQUE_TO_GRAPH, true),
        ]
    );
}

#[test]
fn a_texture_sink_keeps_what_the_last_writer_leaves() {
    let mut graph = FrameGraph::new();
    let texture = graph.declare_texture(texture_desc(1));
    add_writer(&mut graph, texture);
    add_writer(&mut graph, texture);
    graph
        .add_texture_sink(&texture, ExternalSinkKind::ExportTexture)
        .unwrap();

    let schedule = schedule_graph(&mut graph);
    assert_eq!(schedule.structure.roots, [1]);
    assert_eq!(schedule.plan.order, [0, 1]);
    let Some(ExecuteStep::Render(last)) = schedule.plan.steps.last() else {
        panic!("{:?}", schedule.plan.steps);
    };
    assert_eq!(last.ops.colors[0].store_op, AttachmentStoreOp::Store);
}

#[test]
fn a_sink_on_a_resource_nothing_writes_is_an_error() {
    let mut graph = FrameGraph::new();
    let texture: Texture = graph.declare_texture(texture_desc(1));
    graph
        .add_texture_sink(&texture, ExternalSinkKind::ExportTexture)
        .unwrap();
    graph.set_up_passes().unwrap();
    assert!(matches!(
        graph.schedule_input(),
        Err(FrameGraphError::MissingInput(_))
    ));
}

#[test]
fn without_sinks_only_the_surface_and_passes_that_always_run_are_drawn() {
    let mut graph = FrameGraph::new();
    graph.set_surface_desc(Some(surface_desc()));
    let unread = graph.declare_texture(texture_desc(1));
    let observed: Texture = graph.declare_texture(texture_desc(1));
    add_writer(&mut graph, unread);
    add_pass(&mut graph, move |builder| {
        builder.write_color(&observed, GraphicsColorAttachmentOps::load());
        builder.always_run();
    });
    add_pass(&mut graph, |builder| {
        builder.write_surface_color(GraphicsColorAttachmentOps::clear([0.0; 4]));
    });

    let schedule = schedule_graph(&mut graph);
    assert_eq!(schedule.structure.culled, [0]);
    assert_eq!(schedule.plan.order, [1, 2]);
}

#[test]
fn a_buffer_is_written_by_the_pass_that_creates_it() {
    let mut graph = FrameGraph::new();
    graph.declare_texture::<()>(texture_desc(1));
    add_pass(&mut graph, |builder| {
        let buffer: OutSlot<BufferResource, ()> = builder.create_buffer(BufferDesc {
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM,
            label: None,
        });
        builder.read_buffer(&buffer, BufferReadUsage::Uniform);
    });
    add_pass(&mut graph, |builder| {
        let buffer = OutSlot::<BufferResource, ()>::with_handle(BufferHandle(0));
        builder.read_buffer(&buffer, BufferReadUsage::Uniform);
    });

    let works = works(&mut graph);
    // Buffers are numbered after the graph's one texture.
    let resource = ResourceId::Declared(1);
    assert!(works[0].desc.resources.reads.is_empty());
    assert_eq!(
        works[0].desc.resources.writes,
        [ResourceWrite {
            resource,
            access: WriteAccess::Buffer {
                keeps_contents: false
            },
        }]
    );
    assert_eq!(
        works[1].desc.resources.reads,
        [ResourceRead {
            resource,
            usage: ResourceUsage::UniformRead,
        }]
    );
}

#[test]
fn a_root_drawn_into_the_surface_is_bound_and_not_allocated() {
    let mut graph = FrameGraph::new();
    graph.set_surface_desc(Some(surface_desc()));
    let color = graph
        .declare_texture::<()>(texture_desc(1))
        .handle()
        .unwrap();
    let depth = graph
        .declare_texture::<()>(TextureDesc::new(
            1,
            1,
            wgpu::TextureFormat::Depth24PlusStencil8,
            wgpu::TextureDimension::D2,
        ))
        .handle()
        .unwrap();
    graph.pair_texture_attachment(color, AttachmentTarget::Texture(depth));
    graph.add_graphics_pass(ClearPass::new(
        ClearParams::new([0.1, 0.2, 0.3, 1.0]),
        ClearInput {
            pass_context: GraphicsPassContext {
                uses_depth_stencil: true,
                ..Default::default()
            },
            clear_depth_stencil: true,
        },
        ClearOutput {
            render_target: RenderTargetOut::with_handle(color),
        },
    ));
    let present = graph.add_graphics_pass(PresentSurfacePass::new(
        PresentSurfaceParams {
            conversion: CopyConversion::Unpremultiply,
            white: 1.,
            table: None,
        },
        PresentSurfaceInput {
            source: RenderTargetIn::with_handle(color),
        },
        PresentSurfaceOutput,
    ));
    graph
        .add_pass_sink(present, ExternalSinkKind::SurfacePresent)
        .unwrap();

    let schedule = schedule_graph(&mut graph);
    assert_eq!(schedule.plan.order, [0]);
    let compiled = ScheduledCache::default().allocate(&graph, &schedule);
    assert_eq!(
        compiled.texture_bindings.get(&color),
        Some(&ExternalTextureBinding::SurfaceColor)
    );
    assert_eq!(
        compiled.texture_bindings.get(&depth),
        Some(&ExternalTextureBinding::SurfaceDepthStencil)
    );
    assert!(compiled.texture_allocations.is_empty());
}

#[test]
fn only_equal_transient_textures_take_turns_in_an_allocation() {
    let mut graph = FrameGraph::new();
    let [first, second, wider, overlapping]: [Texture; 4] =
        [1, 1, 600, 1].map(|width| graph.declare_texture(texture_desc(width)));
    let kept: Texture =
        graph.declare_texture_internal(texture_desc(1), ResourceLifetime::Persistent, Some(0xCAFE));
    for textures in [
        vec![first],
        vec![second, overlapping],
        vec![wider],
        vec![kept],
    ] {
        add_pass(&mut graph, move |builder| {
            for texture in &textures {
                builder.write_color(texture, GraphicsColorAttachmentOps::clear([0.0; 4]));
            }
            builder.always_run();
        });
    }

    let schedule = schedule_graph(&mut graph);
    let compiled = ScheduledCache::default().allocate(&graph, &schedule);
    let handle = |texture: Texture| texture.handle().unwrap();
    let mut allocated: Vec<_> = compiled
        .texture_allocations
        .iter()
        .map(|allocation| allocation.textures.clone())
        .collect();
    allocated.sort_by_key(|textures| textures[0].0);
    assert_eq!(
        allocated,
        [
            vec![handle(first), handle(second)],
            vec![handle(wider)],
            vec![handle(overlapping)],
        ]
    );
}

#[test]
fn a_persistent_key_can_only_be_declared_once() {
    let mut graph = FrameGraph::new();
    for _ in 0..2 {
        let _: Texture = graph.declare_texture_internal(
            texture_desc(1),
            ResourceLifetime::Persistent,
            Some(0xA11CE),
        );
    }
    assert!(matches!(
        graph.set_up_passes(),
        Err(FrameGraphError::Validation(message))
            if message.contains("duplicate persistent texture key")
    ));
}

fn device_support(max_texture_dimension_2d: u32) -> DeviceSupport {
    DeviceSupport {
        limits: wgpu::Limits {
            max_texture_dimension_2d,
            max_buffer_size: 64,
            ..Default::default()
        },
        features: wgpu::Features::empty(),
    }
}

#[test]
fn resources_are_checked_at_the_size_they_are_allocated_with() {
    let support = device_support(6);
    let transient = ResourceLifetime::Transient;
    let fits = texture_desc(5).with_exact_extent();
    assert_eq!(support.check_texture(&fits, transient), Ok(()));
    let padded = texture_desc(5);
    assert_eq!(
        support.check_texture(&padded, transient),
        Err(AllocationFailureReason::TextureTooLarge { side: 8, limit: 6 })
    );
    // Persistent textures are not padded.
    assert_eq!(
        support.check_texture(&padded, ResourceLifetime::Persistent),
        Ok(())
    );

    let buffer = |size| BufferDesc {
        size,
        usage: wgpu::BufferUsages::UNIFORM,
        label: None,
    };
    assert_eq!(support.check_buffer(&buffer(33)), Ok(()));
    assert_eq!(
        support.check_buffer(&buffer(65)),
        Err(AllocationFailureReason::BufferTooLarge {
            size: 65,
            limit: 64
        })
    );
}

#[test]
fn unsupported_formats_and_sample_counts_are_refused() {
    let support = device_support(8);
    let persistent = ResourceLifetime::Persistent;
    assert_eq!(
        support.check_texture(&texture_desc(1).with_sample_count(4), persistent),
        Ok(())
    );
    assert_eq!(
        support.check_texture(&texture_desc(1).with_sample_count(8), persistent),
        Err(AllocationFailureReason::UnsupportedSampleCount {
            format: FORMAT,
            sample_count: 8,
        })
    );
    let compressed = wgpu::TextureFormat::Bc1RgbaUnorm;
    assert_eq!(
        support.check_texture(
            &TextureDesc::new(4, 4, compressed, wgpu::TextureDimension::D2),
            persistent
        ),
        Err(AllocationFailureReason::UnsupportedFormat(compressed))
    );
}

#[test]
fn a_failure_names_the_resource_and_the_live_passes_using_it() {
    let mut graph = FrameGraph::new();
    graph.set_surface_desc(Some(surface_desc()));
    let texture: Texture = graph.declare_texture(texture_desc(9).with_label("wide"));
    add_writer(&mut graph, texture);
    let read = move |builder: &mut GraphicsPassBuilder<'_, '_>| {
        builder.read_texture(&mut Default::default(), &texture);
    };
    // Nothing needs this reader.
    let unread: Texture = graph.declare_texture(texture_desc(1));
    add_pass(&mut graph, move |builder| {
        read(builder);
        builder.write_color(&unread, GraphicsColorAttachmentOps::load());
    });
    add_pass(&mut graph, move |builder| {
        read(builder);
        builder.write_surface_color(GraphicsColorAttachmentOps::clear([0.0; 4]));
    });

    let schedule = schedule_graph(&mut graph);
    let compiled = ScheduledCache::default().allocate(&graph, &schedule);
    let failures = graph.check_resources(&device_support(8), &schedule, &compiled);
    let [failure] = failures.as_slice() else {
        panic!("{failures:?}");
    };
    let units = |passes: &[allocate::AffectedPass]| -> Vec<Unit> {
        passes.iter().map(|pass| pass.unit).collect()
    };
    assert_eq!(
        failure.resource,
        ResourceHandle::Texture(texture.handle().unwrap())
    );
    assert_eq!(failure.label.as_deref(), Some("wide"));
    assert_eq!(units(&failure.writers), [Unit::Work(WorkId(0))]);
    assert_eq!(units(&failure.readers), [Unit::Work(WorkId(2))]);
}
