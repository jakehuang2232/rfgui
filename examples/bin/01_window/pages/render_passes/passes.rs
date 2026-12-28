//! The passes that draw the scene: a shadow map, what the floor mirrors, the
//! scene itself, its glow, and all of that together.

use super::scene::{Scene, Solid, Surroundings};
use crate::rfgui::view::frame_graph::slot::{InSlot, OutSlot};
use crate::rfgui::view::frame_graph::texture_resource::TextureResource;
use crate::rfgui::view::frame_graph::{
    AttachmentLoadOp, BufferDesc, BufferReadUsage, BufferResource, FrameResourceContext,
    GraphicsColorAttachmentOps, GraphicsPassBuilder, PrepareContext, TextureDesc,
};
use crate::rfgui::view::gpu_paint::{GpuPaintGraph, GpuPaintPasses, GpuPaintTexture};
use crate::rfgui::view::render_pass::{GraphicsCtx, GraphicsPass};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use wgpu::TextureFormat::{Depth32Float, Rgba16Float};
use wgpu::util::DeviceExt;

const SHADOW_MAP: [u32; 2] = [2048, 1536];
/// Smooths the edges of the scene.
const SAMPLES: u32 = 4;

/// What to show of the passes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Finished,
    ShadowMap,
    Reflection,
    Glow,
}

/// Everything one picture of the game depends on.
pub struct GamePasses {
    pub scene: Arc<Scene>,
    /// The size of the blurred textures.
    pub glow_size: [u32; 2],
    pub view: View,
}

/// What all pictures share.
pub struct Pipelines {
    shadow: wgpu::RenderPipeline,
    reflected: wgpu::RenderPipeline,
    solids: wgpu::RenderPipeline,
    floor: wgpu::RenderPipeline,
    shrink: wgpu::RenderPipeline,
    blur_across: wgpu::RenderPipeline,
    blur_down: wgpu::RenderPipeline,
    combine: wgpu::RenderPipeline,
    show_color: wgpu::RenderPipeline,
    show_depth: wgpu::RenderPipeline,
    linear: wgpu::Sampler,
    compare: wgpu::Sampler,
    /// The triangles of a box with round edges.
    corners: wgpu::Buffer,
    corner_count: u32,
}

impl GpuPaintPasses for GamePasses {
    type Resources = Pipelines;

    fn create_resources(device: &wgpu::Device) -> Pipelines {
        let scene = device.create_shader_module(wgpu::include_wgsl!("scene.wgsl"));
        let screen = device.create_shader_module(wgpu::include_wgsl!("screen.wgsl"));
        let solid =
            |vertex, fragment, samples| solid_pipeline(device, &scene, vertex, fragment, samples);
        let screen = |fragment, format| screen_pipeline(device, &screen, fragment, format);
        let shown = GpuPaintGraph::OUTPUT_FORMAT;
        let corners = rounded_box();
        let linear = wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        };
        Pipelines {
            shadow: solid("vs_shadow", None, 1),
            reflected: solid("vs_solid", Some("fs_solid"), 1),
            solids: solid("vs_solid", Some("fs_solid"), SAMPLES),
            floor: solid("vs_solid", Some("fs_floor"), SAMPLES),
            shrink: screen("fs_shrink", Rgba16Float),
            blur_across: screen("fs_blur_across", Rgba16Float),
            blur_down: screen("fs_blur_down", Rgba16Float),
            combine: screen("fs_combine", shown),
            show_color: screen("fs_show_color", shown),
            show_depth: screen("fs_show_depth", shown),
            compare: device.create_sampler(&wgpu::SamplerDescriptor {
                compare: Some(wgpu::CompareFunction::LessEqual),
                ..linear.clone()
            }),
            linear: device.create_sampler(&linear),
            corner_count: corners.len() as u32,
            corners: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Rounded box"),
                contents: bytemuck::cast_slice(&corners),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        }
    }

    fn build(&self, pipelines: &Rc<Pipelines>, graph: &mut GpuPaintGraph<'_>) {
        let full = graph.output_desc();
        let [width, height] = [full.width(), full.height()];
        let texture = |[width, height]: [u32; 2], format, samples| {
            TextureDesc::new(width, height, format, wgpu::TextureDimension::D2)
                .with_sample_count(samples)
        };
        let half = [width.div_ceil(2), height.div_ceil(2)];
        let shadow_map = graph.declare_texture(texture(SHADOW_MAP, Depth32Float, 1));
        let reflection = graph.declare_texture(texture(half, Rgba16Float, 1));
        let reflection_depth = graph.declare_texture(texture(half, Depth32Float, 1));
        let scene = graph.declare_texture(texture([width, height], Rgba16Float, SAMPLES));
        let scene_depth = graph.declare_texture(texture([width, height], Depth32Float, SAMPLES));
        let [shrunk, blurred, glow] =
            [(); 3].map(|()| graph.declare_texture(texture(self.glow_size, Rgba16Float, 1)));

        let solids = 1..self.scene.solids.len() as u32;
        let shadow = Draw {
            pipeline: |all| &all.shadow,
            solids: solids.clone(),
            reads: &[],
        };
        let reflected = Draw {
            pipeline: |all| &all.reflected,
            solids: solids.clone(),
            reads: &[Read::Shadow],
        };
        let upright = Draw {
            pipeline: |all| &all.solids,
            solids,
            reads: &[Read::Shadow],
        };
        let floor = Draw {
            pipeline: |all| &all.floor,
            solids: 0..1,
            reads: &[Read::Shadow, Read::Reflection],
        };
        let mut solids = |name, draws, reads: &[(Read, GpuPaintTexture)], color, depth| {
            let mut surroundings = self.scene.surroundings;
            if name == "Reflection" {
                surroundings.height_sign = -1.0;
            }
            graph.add_graphics_pass(SolidsPass {
                name,
                scene: self.scene.clone(),
                surroundings,
                draws,
                sources: reads
                    .iter()
                    .map(|&(read, it)| (read, it, InSlot::default()))
                    .collect(),
                color,
                depth,
                solids: OutSlot::default(),
                uniforms: OutSlot::default(),
                is_uploaded: false,
                pipelines: pipelines.clone(),
            });
        };
        let shadowed = (Read::Shadow, shadow_map);
        solids("Shadow map", vec![shadow], &[], None, shadow_map);
        solids(
            "Reflection",
            vec![reflected],
            &[shadowed],
            Some(reflection),
            reflection_depth,
        );
        let reads = [shadowed, (Read::Reflection, reflection)];
        solids(
            "Scene",
            vec![upright, floor],
            &reads,
            Some(scene),
            scene_depth,
        );

        let output = graph.output();
        let mut screen = |name, pipeline: PickPipeline, sources: &[GpuPaintTexture], output| {
            graph.add_graphics_pass(ScreenPass {
                name,
                pipeline,
                is_filtered: name != "Show the shadow map",
                sources: sources.iter().map(|it| (*it, InSlot::default())).collect(),
                output,
                pipelines: pipelines.clone(),
            });
        };
        screen("Shrink", |all| &all.shrink, &[scene], shrunk);
        screen("Blur across", |all| &all.blur_across, &[shrunk], blurred);
        screen("Blur down", |all| &all.blur_down, &[blurred], glow);
        // Whatever the last pass does not need, directly or through another
        // one, has no reader, and the frame graph leaves it out.
        match self.view {
            View::Finished => screen("Combine", |all| &all.combine, &[scene, glow], output),
            View::ShadowMap => screen(
                "Show the shadow map",
                |all| &all.show_depth,
                &[shadow_map],
                output,
            ),
            View::Reflection => screen(
                "Show the reflection",
                |all| &all.show_color,
                &[reflection],
                output,
            ),
            View::Glow => screen("Show the glow", |all| &all.show_color, &[glow], output),
        }
    }
}

/// The corners of the triangles of a box with round edges: which corner of the
/// box, and the way from there to the surface. With a radius of half its size,
/// the box is a ball.
fn rounded_box() -> Vec<[[f32; 3]; 2]> {
    /// Steps in half of each round edge.
    const STEPS: usize = 4;
    // Along each side of a face: the first half belongs to the corner at -1,
    // and the second to the one at 1. Flat parts lie between the two middles.
    let along = |index: usize| {
        let (side, step) = if index <= STEPS {
            (-1.0, STEPS - index)
        } else {
            (1.0, index - STEPS - 1)
        };
        let angle = step as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_4;
        (side, side * angle.tan())
    };
    let mut corners = Vec::new();
    for axis in 0..3 {
        for facing in [-1.0, 1.0] {
            let corner = |u: usize, v: usize| {
                let ((u_side, u), (v_side, v)) = (along(u), along(v));
                let mut corner = [facing; 3];
                let mut normal = [facing; 3];
                (corner[(axis + 1) % 3], normal[(axis + 1) % 3]) = (u_side, u);
                (corner[(axis + 2) % 3], normal[(axis + 2) % 3]) = (v_side, v);
                [corner, super::math::normalize(normal)]
            };
            for (u, v) in (0..=2 * STEPS).flat_map(|u| (0..=2 * STEPS).map(move |v| (u, v))) {
                let square = [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)];
                corners.extend(square.map(|(du, dv)| corner(u + du, v + dv)));
            }
        }
    }
    corners
}

fn solid_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    vertex: &str,
    fragment: Option<&str>,
    samples: u32,
) -> wgpu::RenderPipeline {
    let corner = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
    let solid = wgpu::vertex_attr_array![
        2 => Float32x3, 3 => Float32, 4 => Float32x3, 5 => Float32, 6 => Float32x4, 7 => Float32x3
    ];
    let targets = [Some(Rgba16Float.into())];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fragment.unwrap_or(vertex)),
        layout: None,
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vertex),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<[[f32; 3]; 2]>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &corner,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Solid>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &solid,
                }),
            ],
            compilation_options: Default::default(),
        },
        fragment: fragment.map(|fragment| wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
            targets: &targets,
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

fn screen_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    fragment: &str,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fragment),
        layout: None,
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_screen"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
            targets: &[Some(format.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

type PickPipeline = fn(&Pipelines) -> &wgpu::RenderPipeline;

/// Another texture that a draw of solids looks at.
#[derive(Clone, Copy, PartialEq)]
enum Read {
    Shadow,
    Reflection,
}

/// One draw call for some of the solids.
struct Draw {
    pipeline: PickPipeline,
    solids: Range<u32>,
    reads: &'static [Read],
}

/// Draws solids with a depth buffer.
struct SolidsPass {
    name: &'static str,
    scene: Arc<Scene>,
    surroundings: Surroundings,
    draws: Vec<Draw>,
    sources: Vec<(Read, GpuPaintTexture, InSlot<TextureResource, ()>)>,
    /// The shadow map has only depths.
    color: Option<GpuPaintTexture>,
    depth: GpuPaintTexture,
    solids: OutSlot<BufferResource, ()>,
    uniforms: OutSlot<BufferResource, ()>,
    is_uploaded: bool,
    pipelines: Rc<Pipelines>,
}

impl GraphicsPass for SolidsPass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        for (_, source, input) in &mut self.sources {
            builder.read_texture(input, source);
        }
        self.solids = builder.create_buffer(BufferDesc {
            size: size_of_val(&*self.scene.solids) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            label: Some("Solids"),
        });
        builder.read_buffer(&self.solids, BufferReadUsage::Vertex);
        self.uniforms = builder.create_buffer(BufferDesc {
            size: size_of::<Surroundings>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            label: Some("Surroundings"),
        });
        builder.read_buffer(&self.uniforms, BufferReadUsage::Uniform);
        if let Some(color) = &self.color {
            builder.write_color(color, GraphicsColorAttachmentOps::clear([0.0; 4]));
        }
        if let Some(depth) = builder.texture_target(&self.depth) {
            builder.write_depth(depth, AttachmentLoadOp::Clear(1.0));
        }
    }

    fn prepare(&mut self, ctx: &mut PrepareContext<'_, '_>) {
        if let (Some(solids), Some(uniforms)) = (self.solids.handle(), self.uniforms.handle()) {
            self.is_uploaded =
                ctx.upload_buffer(solids, 0, bytemuck::cast_slice(&self.scene.solids))
                    && ctx.upload_buffer(uniforms, 0, bytemuck::bytes_of(&self.surroundings));
        }
    }

    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        if self.record(ctx).is_none() {
            ctx.mark_execution_failed();
        }
    }

    fn name(&self) -> &'static str {
        self.name
    }
}

impl SolidsPass {
    fn record(&self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) -> Option<()> {
        let resources = ctx.frame_resources();
        let solids =
            resources.acquire_buffer(self.solids.handle().filter(|_| self.is_uploaded)?)?;
        let uniforms = resources.acquire_buffer(self.uniforms.handle()?)?;
        let views = (self.sources.iter())
            .map(|(read, _, input)| Some((*read, resources.texture_view(input.handle()?)?)))
            .collect::<Option<Vec<_>>>()?;
        let device = ctx.viewport().device()?.clone();
        for draw in &self.draws {
            let pipeline = (draw.pipeline)(&self.pipelines);
            let mut resources = vec![uniforms.as_entire_binding()];
            for wanted in draw.reads {
                let (_, view) = views.iter().find(|(read, _)| read == wanted)?;
                let sampler = match wanted {
                    Read::Shadow => &self.pipelines.compare,
                    Read::Reflection => &self.pipelines.linear,
                };
                resources.push(wgpu::BindingResource::TextureView(view));
                resources.push(wgpu::BindingResource::Sampler(sampler));
            }
            let bindings = bind(&device, self.name, pipeline, 0, resources);
            ctx.set_pipeline(pipeline);
            ctx.set_bind_group(0, &bindings, &[]);
            ctx.set_vertex_buffer(0, self.pipelines.corners.slice(..));
            ctx.set_vertex_buffer(1, solids.slice(..));
            ctx.draw(0..self.pipelines.corner_count, draw.solids.clone());
        }
        Some(())
    }
}

/// Fills its output from other textures.
struct ScreenPass {
    name: &'static str,
    pipeline: PickPipeline,
    /// Whether it reads between the pixels, which takes a sampler.
    is_filtered: bool,
    sources: Vec<(GpuPaintTexture, InSlot<TextureResource, ()>)>,
    output: GpuPaintTexture,
    pipelines: Rc<Pipelines>,
}

impl GraphicsPass for ScreenPass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        for (source, input) in &mut self.sources {
            builder.read_texture(input, source);
        }
        builder.write_color(&self.output, GraphicsColorAttachmentOps::clear([0.0; 4]));
    }

    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        let views = (self.sources.iter())
            .map(|(_, input)| ctx.frame_resources().texture_view(input.handle()?))
            .collect::<Option<Vec<_>>>();
        let device = ctx.viewport().device().cloned();
        let (Some(views), Some(device)) = (views, device) else {
            return ctx.mark_execution_failed();
        };
        let sampler = wgpu::BindingResource::Sampler(&self.pipelines.linear);
        let textures = views.iter().map(wgpu::BindingResource::TextureView);
        let resources = (self.is_filtered.then_some(sampler).into_iter()).chain(textures);
        let pipeline = (self.pipeline)(&self.pipelines);
        let first = u32::from(!self.is_filtered);
        let bindings = bind(&device, self.name, pipeline, first, resources);
        ctx.set_pipeline(pipeline);
        ctx.set_bind_group(0, &bindings, &[]);
        ctx.draw(0..3, 0..1);
    }

    fn name(&self) -> &'static str {
        self.name
    }
}

/// Binds `resources` one after the other, starting at binding `first`.
fn bind<'a>(
    device: &wgpu::Device,
    label: &str,
    pipeline: &wgpu::RenderPipeline,
    first: u32,
    resources: impl IntoIterator<Item = wgpu::BindingResource<'a>>,
) -> wgpu::BindGroup {
    let entries = (first..)
        .zip(resources)
        .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
        .collect::<Vec<_>>();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}
