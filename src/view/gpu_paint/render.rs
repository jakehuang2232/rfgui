use super::*;
use crate::view::frame_graph::schedule::input::TargetId;
use crate::view::frame_graph::slot::{InSlot, OutSlot};
use crate::view::frame_graph::{
    BufferDesc, BufferReadUsage, BufferResource, FrameGraph, FrameResourceContext,
    GraphicsColorAttachmentOps, GraphicsPassBuilder, GraphicsPassMergePolicy, PrepareContext,
};
use crate::view::render_pass::draw_rect_pass::RenderTargetOut;
use crate::view::render_pass::render_target::GraphicsPassContext;
use crate::view::render_pass::texture_composite_pass::{
    TextureCompositeInput, TextureCompositeOutput, TextureCompositeParams, TextureCompositePass,
};
use crate::view::render_pass::{GraphicsCtx, GraphicsPass};

use passes::add_passes;

impl GpuPaintSource {
    /// Draws the source into `target`'s command list. Its texture is
    /// generated before the list needs it, unless an earlier frame's is still
    /// good.
    pub(crate) fn draw(
        &self,
        graph: &mut FrameGraph,
        target: TargetId,
        params: TextureCompositeParams,
        pass_context: GraphicsPassContext,
    ) {
        let output = self.declare_output(graph);
        let source = output.handle().map(InSlot::with_handle).unwrap_or_default();
        graph.draw_texture(
            target,
            TextureCompositePass::new(
                params,
                TextureCompositeInput {
                    cuts_highlights: self.exceeds_srgb(),
                    ..TextureCompositeInput::from_render_target(
                        source,
                        Default::default(),
                        pass_context,
                    )
                },
                TextureCompositeOutput::default(),
            ),
        );
    }

    /// The texture every consumer of this id shows. The first of them adds
    /// what draws it, unless an earlier frame did.
    fn declare_output(&self, graph: &mut FrameGraph) -> RenderTargetOut {
        let id = self.id.get();
        if let Some(handle) = graph.gpu_paint_sources.get(&id) {
            return OutSlot::with_handle(*handle);
        }
        // Every consumer of an id shows the source the plan chose for it.
        // Without a plan, the first source emitted for the id stands.
        let source = graph.planned_gpu_paint_source(id).unwrap_or(self).clone();
        let descriptor = source.descriptor(graph.max_texture_dimension_2d());
        let transient = graph.gpu_paint_source_is_transient(id);
        let mut output: RenderTargetOut = if transient {
            graph.declare_texture(descriptor.clone().with_exact_extent())
        } else {
            graph.declare_persistent_texture_internal(descriptor.clone(), source.key())
        };
        if !graph.reuses_gpu_paint_source(id) {
            match &source.content {
                Content::Draw(draw) => {
                    graph.add_generator(SourcePass {
                        draw: draw.clone(),
                        source,
                        output,
                        transient,
                        uniform: Default::default(),
                        vertices: Default::default(),
                        uploaded: false,
                        resources: None,
                    });
                }
                Content::Passes(passes) => {
                    let shared = output.handle().map(OutSlot::with_handle);
                    match add_passes(passes, graph, shared.unwrap_or_default()) {
                        Ok(()) => graph.note_gpu_paint_passes(source, !transient),
                        Err(reason) => {
                            graph.refuse_gpu_paint_passes(reason);
                            // Nothing draws this one, so what shows it is
                            // left out. The kept texture may hold an earlier
                            // picture.
                            output = graph.declare_texture(descriptor.with_exact_extent());
                        }
                    }
                }
            }
        }
        graph.gpu_paint_sources.insert(id, output.handle().unwrap());
        output
    }
}
struct SourcePass {
    source: GpuPaintSource,
    /// The source's.
    draw: DrawCall,
    output: RenderTargetOut,
    /// Produced into a frame-local texture the cache does not keep.
    transient: bool,
    uniform: OutSlot<BufferResource, ()>,
    vertices: OutSlot<BufferResource, ()>,
    uploaded: bool,
    resources: Option<Arc<SourceResources>>,
}

// Payload validation and draw counts remain exact. The allocation reserves
// bounded growth room so a changing instance count need not change graph
// topology or recreate the GPU buffer on every frame.
fn vertex_buffer_capacity(payload_bytes: usize) -> u64 {
    (payload_bytes as u64).max(4).next_power_of_two()
}

#[cfg(test)]
mod tests;
impl GraphicsPass for SourcePass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        builder.set_graphics_merge_policy(GraphicsPassMergePolicy::RequiresOwnPass);
        builder.order_by_declared_resources();
        builder.write_color(&self.output, GraphicsColorAttachmentOps::load());
        self.uniform = builder.create_buffer(BufferDesc {
            size: self.draw.uniforms.len() as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::UNIFORM,
            label: Some("GPU Paint Uniform"),
        });
        self.vertices = builder.create_buffer(BufferDesc {
            size: vertex_buffer_capacity(self.draw.vertices.len()),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::VERTEX,
            label: Some("GPU Paint Vertices"),
        });
        builder.read_buffer(&self.uniform, BufferReadUsage::Uniform);
        builder.read_buffer(&self.vertices, BufferReadUsage::Vertex);
    }
    fn prepare(&mut self, ctx: &mut PrepareContext<'_, '_>) {
        let viewport = ctx.viewport();
        self.resources = Some(viewport.prepare_gpu_paint_source(&self.source, &self.draw.program));
        self.uploaded = ctx.upload_buffer(self.uniform.handle().unwrap(), 0, &self.draw.uniforms)
            && (self.draw.vertices.is_empty()
                || ctx.upload_buffer(self.vertices.handle().unwrap(), 0, &self.draw.vertices));
    }
    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        if !self.uploaded {
            ctx.mark_execution_failed();
            return;
        }
        let resources = self.resources.as_ref().expect("prepared resources");
        // Load preserves a warm source. A changed source is explicitly cleared
        // by a full-target overwrite before producer blending; no stale trails.
        ctx.set_pipeline(&resources.clear);
        ctx.draw(0..3, 0..1);
        if self.draw.instance_count == 0 || self.draw.vertex_count == 0 {
            ctx.viewport()
                .note_gpu_paint_source_written(self.source.id.get(), !self.transient);
            return;
        }
        let Some(uniform) = ctx
            .frame_resources()
            .acquire_buffer(self.uniform.handle().unwrap())
        else {
            ctx.mark_execution_failed();
            return;
        };
        let Some(vertices) = ctx
            .frame_resources()
            .acquire_buffer(self.vertices.handle().unwrap())
        else {
            ctx.mark_execution_failed();
            return;
        };
        let resources = self.resources.as_ref().expect("prepared resources");
        let device = ctx.viewport().device().expect("active GPU frame");
        let bgl = &resources.bgl;
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("GPU Paint Uniform"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        ctx.set_pipeline(&resources.pipeline);
        ctx.set_bind_group(0, &binding, &[]);
        ctx.set_vertex_buffer(0, vertices.slice(..));
        ctx.draw(0..self.draw.vertex_count, 0..self.draw.instance_count);
        ctx.viewport()
            .note_gpu_paint_source_written(self.source.id.get(), !self.transient);
    }
}

pub(crate) struct SourceResources {
    bgl: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    clear: wgpu::RenderPipeline,
}
impl SourceResources {
    pub(crate) fn new(
        device: &wgpu::Device,
        program: &GpuPaintProgram,
        format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("GPU Paint Shader"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(&program.shader)),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("GPU Paint Layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(program.uniform_size),
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("GPU Paint Pipeline Layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("GPU Paint Source"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: program.stride,
                    step_mode: program.step,
                    attributes: &program.attributes,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let clear_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("GPU Paint Clear"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(
                r#"
            @vertex fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
                var points = array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.));
                return vec4(points[i],0.,1.);
            }
            @fragment fn fs_main() -> @location(0) vec4<f32> { return vec4(0.); }
        "#,
            )),
        });
        let clear = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("GPU Paint Clear"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &clear_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &clear_shader,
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
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            bgl,
            pipeline,
            clear,
        }
    }
}
