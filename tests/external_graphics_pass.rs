//! A graphics pass written outside rfgui, using only its public API, reads a
//! texture and a uniform buffer and draws into another texture.
#![cfg(feature = "renderer-test-support")]
use rfgui::view::Viewport;
use rfgui::view::frame_graph::slot::{InSlot, OutSlot};
use rfgui::view::frame_graph::texture_resource::TextureResource;
use rfgui::view::frame_graph::{
    BufferDesc, BufferReadUsage, BufferResource, ExternalSinkKind, FrameGraph,
    FrameResourceContext, GraphicsColorAttachmentOps, GraphicsPassBuilder, PrepareContext,
    TextureDesc,
};
use rfgui::view::render_pass::render_target::TextureRef;
use rfgui::view::render_pass::{GraphicsCtx, GraphicsPass};
use std::cell::Cell;
use std::rc::Rc;
#[path = "frame_pipeline_bench/gpu.rs"]
mod gpu;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Not a power of two in either dimension, so the transient source is
/// allocated larger than its content.
const CONTENT: [u32; 2] = [6, 3];
const UNIFORM_SIZE: u64 = 32;

type Texture = OutSlot<TextureResource, ()>;

/// Clears its output to blue, then fills the content area: red on the left
/// half, green on the right. Clip space covers the whole allocation, so the
/// quad is scaled down to the content.
struct FillPass {
    output: Texture,
}

impl GraphicsPass for FillPass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        builder.write_color(
            &self.output,
            GraphicsColorAttachmentOps::clear([0.0, 0.0, 1.0, 1.0]),
        );
    }

    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        let handle = self.output.handle().unwrap();
        let (Some(extent), Some(desc)) = (
            ctx.frame_resources().texture_ref(handle),
            ctx.frame_resources().texture_desc(handle),
        ) else {
            ctx.mark_execution_failed();
            return;
        };
        let Some(device) = ctx.viewport().device().cloned() else {
            ctx.mark_execution_failed();
            return;
        };
        let shader = format!(
            r#"
            const EXTENT: vec2<f32> = vec2<f32>({:?}, {:?});
            struct VsOut {{ @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }};
            @vertex fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {{
                var corners = array<vec2<f32>, 6>(
                    vec2(0., 0.), vec2(1., 0.), vec2(0., 1.),
                    vec2(0., 1.), vec2(1., 0.), vec2(1., 1.));
                let c = corners[i];
                var out: VsOut;
                out.position = vec4(-1. + 2. * c.x * EXTENT.x, 1. - 2. * c.y * EXTENT.y, 0., 1.);
                out.uv = c;
                return out;
            }}
            @fragment fn fs_main(in: VsOut) -> @location(0) vec4<f32> {{
                if in.uv.x < 0.5 {{ return vec4(1., 0., 0., 1.); }}
                return vec4(0., 1., 0., 1.);
            }}
            "#,
            extent.uv_scale_x(),
            extent.uv_scale_y(),
        );
        let pipeline = pipeline(&device, &shader, None, desc.format(), desc.sample_count());
        ctx.set_pipeline(&pipeline);
        ctx.draw(0..6, 0..1);
    }
}

/// Samples `source` across its content, multiplies by `tint` from a uniform
/// buffer, and covers its output, or the surface when it has none.
struct TintPass {
    tint: [f32; 4],
    source: Texture,
    input: InSlot<TextureResource, ()>,
    output: Option<Texture>,
    uniform: OutSlot<BufferResource, ()>,
    uploaded: bool,
    observed_source: Rc<Cell<Option<TextureRef>>>,
}

impl TintPass {
    fn new(tint: [f32; 4], source: Texture, output: Option<Texture>) -> Self {
        Self {
            tint,
            source,
            input: InSlot::default(),
            output,
            uniform: OutSlot::default(),
            uploaded: false,
            observed_source: Rc::default(),
        }
    }
}

impl GraphicsPass for TintPass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        builder.read_texture(&mut self.input, &self.source);
        let clear = GraphicsColorAttachmentOps::clear([0.0; 4]);
        match &self.output {
            Some(output) => builder.write_color(output, clear),
            None => builder.write_surface_color(clear),
        }
        self.uniform = builder.create_buffer(BufferDesc {
            size: UNIFORM_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            label: Some("external tint params"),
        });
        builder.read_buffer(&self.uniform, BufferReadUsage::Uniform);
    }

    fn prepare(&mut self, ctx: &mut PrepareContext<'_, '_>) {
        let Some(source) = ctx.texture_ref(self.input.handle().unwrap()) else {
            return;
        };
        self.observed_source.set(Some(source));
        let params = [
            self.tint[0],
            self.tint[1],
            self.tint[2],
            self.tint[3],
            source.uv_scale_x(),
            source.uv_scale_y(),
            0.0,
            0.0,
        ];
        let bytes: Vec<u8> = params.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.uploaded = ctx.upload_buffer(self.uniform.handle().unwrap(), 0, &bytes);
    }

    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        let target = match &self.output {
            Some(output) => ctx
                .frame_resources()
                .texture_desc(output.handle().unwrap())
                .map(|desc| (desc.format(), desc.sample_count())),
            None => Some((
                ctx.viewport().surface_format(),
                ctx.viewport().msaa_sample_count(),
            )),
        };
        let resources = ctx.frame_resources();
        let (Some((format, sample_count)), Some(view), Some(uniform), true) = (
            target,
            resources.texture_view(self.input.handle().unwrap()),
            resources.acquire_buffer(self.uniform.handle().unwrap()),
            self.uploaded,
        ) else {
            ctx.mark_execution_failed();
            return;
        };
        let Some(device) = ctx.viewport().device().cloned() else {
            ctx.mark_execution_failed();
            return;
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("external tint"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(UNIFORM_SIZE),
                    },
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("external tint"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        let pipeline = pipeline(&device, TINT_SHADER, Some(&layout), format, sample_count);
        ctx.set_pipeline(&pipeline);
        ctx.set_bind_group(0, &bind_group, &[]);
        ctx.draw(0..3, 0..1);
    }
}

const TINT_SHADER: &str = r#"
struct Params { tint: vec4<f32>, uv_scale: vec4<f32> };
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> params: Params;
struct VsOut { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var points = array<vec2<f32>, 3>(vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.));
    let p = points[i];
    var out: VsOut;
    out.position = vec4(p, 0., 1.);
    out.uv = vec2((p.x + 1.) * 0.5, (1. - p.y) * 0.5);
    return out;
}
@fragment fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(source, source_sampler, in.uv * params.uv_scale.xy) * params.tint;
}
"#;

fn pipeline(
    device: &wgpu::Device,
    shader: &str,
    bind_group_layout: Option<&wgpu::BindGroupLayout>,
    format: wgpu::TextureFormat,
    sample_count: u32,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("external pass"),
        source: wgpu::ShaderSource::Wgsl(shader.into()),
    });
    let layouts: Vec<Option<&wgpu::BindGroupLayout>> =
        bind_group_layout.into_iter().map(Some).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("external pass"),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("external pass"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: sample_count,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn external_pass_samples_a_padded_transient_texture_through_a_uniform() -> Result<(), String> {
    check_tinted_fill(Viewport::execute_frame_graph_offscreen_for_test)
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn external_passes_draw_the_same_on_the_new_scheduler() -> Result<(), String> {
    check_tinted_fill(Viewport::execute_scheduled_graph_offscreen_for_test)
}

type ExecuteOffscreen = fn(
    &mut Viewport,
    &mut FrameGraph,
    wgpu::Device,
    wgpu::Queue,
    [u32; 2],
) -> Result<wgpu::Texture, String>;

fn check_tinted_fill(execute: ExecuteOffscreen) -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let [width, height] = CONTENT;
    let mut graph = FrameGraph::new();
    let source: Texture = graph.declare_texture(TextureDesc::new(
        width,
        height,
        FORMAT,
        wgpu::TextureDimension::D2,
    ));
    let tinted: Texture = graph.declare_texture(
        TextureDesc::new(width, height, FORMAT, wgpu::TextureDimension::D2).with_exact_extent(),
    );
    graph.add_graphics_pass(FillPass { output: source });
    let tint = TintPass::new([1.0, 0.5, 1.0, 1.0], source, Some(tinted));
    let observed_source = tint.observed_source.clone();
    graph.add_graphics_pass(tint);
    let present = graph.add_graphics_pass(TintPass::new([1.0; 4], tinted, None));
    graph
        .add_pass_sink(present, ExternalSinkKind::SurfacePresent)
        .map_err(|error| format!("{error:?}"))?;

    let mut viewport = Viewport::new();
    let texture = execute(
        &mut viewport,
        &mut graph,
        gpu.device.clone(),
        gpu.queue.clone(),
        CONTENT,
    )?;

    let source = observed_source.get().ok_or("source was never resolved")?;
    assert_eq!(source.logical_size(), (width, height));
    assert_eq!(source.physical_size(), (8, 4));
    let pixels = gpu.read(&texture, CONTENT)?;
    for y in 0..height {
        for x in 0..width {
            let at = ((y * width + x) * 4) as usize;
            let actual = &pixels[at..at + 4];
            let expected = if x < width / 2 {
                [255, 0, 0, 255]
            } else {
                [0, 128, 0, 255]
            };
            assert!(
                actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
                "pixel ({x}, {y}): actual={actual:?}, expected={expected:?}"
            );
        }
    }
    Ok(())
}
