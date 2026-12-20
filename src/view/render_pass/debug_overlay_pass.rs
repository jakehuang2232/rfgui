use crate::view::frame_graph::texture_resource::TextureHandle;
use crate::view::frame_graph::{
    ColorAlphaEffect, GraphicsColorAttachmentOps, GraphicsPassBuilder, GraphicsPassMergePolicy,
};
use crate::view::render_pass::draw_rect_pass::RenderTargetOut;
use crate::view::render_pass::render_target::{
    render_target_format, render_target_ref, render_target_sample_count,
};
use crate::view::render_pass::{GraphicsCtx, GraphicsPass};

const DEBUG_OVERLAY_RESOURCES: u64 = 402;

#[derive(Default, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct DebugOverlayVertex {
    pub position: [f32; 2],
    pub color: [f32; 4],
}

/// Draws the frame's debug overlay geometry over everything already drawn
/// into the root target.
///
/// The overlay's straight-alpha colors are composited source-over into the
/// premultiplied root target (`rgb = c * a + dst * (1 - a)`,
/// `alpha = a + dst_alpha * (1 - a)`), and the presented pixel is that result
/// unpremultiplied. On an opaque target the presented pixel is the overlay
/// blended onto the presented content. This assumes the root target holds
/// premultiplied color, which the viewport's clear guarantees for
/// `PostMultiplied` and `PreMultiplied` surfaces.
pub(crate) struct DebugOverlayPass {
    target: RenderTargetOut,
    uses_depth_stencil: bool,
}

impl DebugOverlayPass {
    /// `uses_depth_stencil` must match whether `target` has a paired
    /// depth/stencil texture, as for the other passes drawing into it.
    pub(crate) fn new(target: RenderTargetOut, uses_depth_stencil: bool) -> Self {
        Self {
            target,
            uses_depth_stencil,
        }
    }
}

impl GraphicsPass for DebugOverlayPass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        builder.set_graphics_merge_policy(GraphicsPassMergePolicy::Mergeable);
        // Straight-alpha source-over keeps alpha at 1.0 on an opaque target.
        builder.set_color_alpha_effect(ColorAlphaEffect::PreservesOpaque);
        if builder.texture_target(&self.target).is_none() {
            return;
        }
        builder.write_color(&self.target, GraphicsColorAttachmentOps::load());
        if self.uses_depth_stencil {
            builder.read_output_depth();
            builder.read_output_stencil();
        }
    }

    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        let Some(handle) = self.target.handle() else {
            return;
        };
        draw_debug_overlay(ctx, handle, self.uses_depth_stencil);
    }

    fn name(&self) -> &'static str {
        "DebugOverlayPass"
    }
}

/// Maps overlay positions, given in clip space over the surface, into clip
/// space over a target whose content covers the surface from its top-left
/// corner but may be allocated larger.
fn remap_to_target(
    vertices: &mut [DebugOverlayVertex],
    surface_size: (u32, u32),
    target_size: (u32, u32),
) {
    if surface_size == target_size {
        return;
    }
    let scale_x = surface_size.0.max(1) as f32 / target_size.0.max(1) as f32;
    let scale_y = surface_size.1.max(1) as f32 / target_size.1.max(1) as f32;
    for vertex in vertices {
        let [x, y] = vertex.position;
        vertex.position = [(x + 1.0) * scale_x - 1.0, 1.0 - (1.0 - y) * scale_y];
    }
}

pub(crate) fn draw_debug_overlay(
    ctx: &mut GraphicsCtx<'_, '_, '_, '_>,
    target_handle: TextureHandle,
    uses_depth_stencil: bool,
) {
    let (mut vertices, indices) = ctx.viewport().take_debug_overlay_geometry();
    if !ctx.viewport().debug_overlay_enabled() || vertices.is_empty() || indices.is_empty() {
        return;
    }

    let Some(device) = ctx.viewport().device().cloned() else {
        return;
    };
    let format = render_target_format(ctx.frame_resources(), target_handle)
        .unwrap_or_else(|| ctx.viewport().offscreen_format());
    let sample_count =
        render_target_sample_count(ctx.frame_resources(), target_handle).unwrap_or(1);
    let surface_size = ctx.viewport().surface_size();
    let target_size = render_target_ref(ctx.frame_resources(), target_handle)
        .map(|texture_ref| texture_ref.physical_size())
        .unwrap_or(surface_size);
    remap_to_target(&mut vertices, surface_size, target_size);
    with_debug_overlay_resources_cache(|cache| {
        let resources = cache.get_or_insert_scoped_with(
            ctx.viewport().render_resource_scope_id(),
            DEBUG_OVERLAY_RESOURCES,
            || DebugOverlayResources::new(&device, format, sample_count, uses_depth_stencil),
        );
        if resources.pipeline_format != format
            || resources.pipeline_sample_count != sample_count
            || resources.uses_depth_stencil != uses_depth_stencil
        {
            *resources =
                DebugOverlayResources::new(&device, format, sample_count, uses_depth_stencil);
        }

        let vertex_buffer = super::create_transient_buffer(
            &device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("Frame Debug Overlay Vertex Buffer"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            },
        );
        let index_buffer = super::create_transient_buffer(
            &device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("Frame Debug Overlay Index Buffer"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            },
        );

        ctx.set_pipeline(&resources.pipeline);
        ctx.set_scissor_rect(0, 0, target_size.0, target_size.1);
        ctx.set_vertex_buffer(0, vertex_buffer.slice(..));
        ctx.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        ctx.draw_indexed(0..indices.len() as u32, 0, 0..1);
    });
}

struct DebugOverlayResources {
    pipeline: wgpu::RenderPipeline,
    pipeline_format: wgpu::TextureFormat,
    pipeline_sample_count: u32,
    uses_depth_stencil: bool,
}

impl DebugOverlayResources {
    fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
        uses_depth_stencil: bool,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Debug Overlay Shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../../shader/debug_overlay.wgsl").into(),
            ),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Debug Overlay Pipeline Layout"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Debug Overlay Pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<DebugOverlayVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: std::mem::size_of::<[f32; 2]>() as u64,
                            shader_location: 1,
                        },
                    ],
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: uses_depth_stencil.then_some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24PlusStencil8,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            pipeline_format: format,
            pipeline_sample_count: sample_count,
            uses_depth_stencil,
        }
    }
}

crate::static_resource_cache! {
    fn with_debug_overlay_resources_cache -> ResourceCache<DebugOverlayResources>
        = stats("debug_overlay_pipeline")
}

pub(super) fn release_scope(scope: u64) {
    with_debug_overlay_resources_cache(|cache| cache.clear_scope(scope));
}
