//! Per-frame vertex and uniform storage for texture composites on
//! [`Viewport`].
//!
//! Each composite appends its quad and its uniform, padded to a dynamic
//! offset, to CPU arrays that restart every frame. After every pass has
//! prepared, one flush uploads the new tail of each array, so a frame with
//! many composites still uploads two buffers. Recording asks for the current
//! buffers, so a buffer replaced by a later flush in the same frame is picked
//! up by every draw recorded after it.

use super::frame_streams::{FrameStream, FrameStreamUploader};
use super::*;
use crate::view::render_pass::texture_composite_pass::{
    CompositeVertex, TextureCompositeDraw, TextureCompositeDrawUniform,
};

const VERTEX_BUFFER_INITIAL_CAPACITY: u64 = 256 * FrameStream::<CompositeVertex>::STRIDE;
const UNIFORM_BUFFER_INITIAL_CAPACITY: u64 =
    64 * FrameStream::<TextureCompositeDrawUniform>::STRIDE;

pub(super) struct TextureCompositeDrawFrame {
    vertices: FrameStream<CompositeVertex>,
    uniforms: FrameStream<TextureCompositeDrawUniform>,
}

impl Default for TextureCompositeDrawFrame {
    fn default() -> Self {
        Self {
            vertices: FrameStream::new(
                "TextureComposite Vertex Buffer",
                VERTEX_BUFFER_INITIAL_CAPACITY,
                wgpu::BufferUsages::VERTEX,
            ),
            uniforms: FrameStream::new(
                "TextureComposite Uniform Buffer",
                UNIFORM_BUFFER_INITIAL_CAPACITY,
                wgpu::BufferUsages::UNIFORM,
            ),
        }
    }
}

impl Viewport {
    /// Stages one composite's quad and uniform for this frame and returns
    /// where it draws from, or `None` past the range a draw can name.
    pub(crate) fn push_texture_composite_draw(
        &mut self,
        vertices: &[CompositeVertex; 4],
        uniform: TextureCompositeDrawUniform,
    ) -> Option<TextureCompositeDraw> {
        let draws = &mut self.frame.texture_composite_draws;
        let base_vertex = i32::try_from(draws.vertices.staged.len()).ok()?;
        let uniform_offset = u32::try_from(
            draws.uniforms.staged.len() as u64 * FrameStream::<TextureCompositeDrawUniform>::STRIDE,
        )
        .ok()?;
        draws.vertices.staged.extend_from_slice(vertices);
        draws.uniforms.staged.push(uniform);
        Some(TextureCompositeDraw {
            base_vertex,
            uniform_offset,
        })
    }

    /// Uploads the composites staged since the previous flush in this frame,
    /// one copy per buffer, before any graphics pass records.
    pub(crate) fn flush_texture_composite_uploads(&mut self) -> bool {
        let frame_number = self.frame.frame_number;
        let draws = &mut self.frame.texture_composite_draws;
        if draws.vertices.uploaded == draws.vertices.staged.len()
            && draws.uniforms.uploaded == draws.uniforms.staged.len()
        {
            return true;
        }
        let Some(device) = self.gpu.device.clone() else {
            return false;
        };
        #[cfg(target_arch = "wasm32")]
        let mut uploader = {
            let Some(queue) = self.gpu.queue.as_ref() else {
                return false;
            };
            FrameStreamUploader { queue }
        };
        #[cfg(not(target_arch = "wasm32"))]
        let mut uploader = {
            let Some(frame) = self.frame.frame_state.as_mut() else {
                return false;
            };
            let staging_belt = self
                .gpu
                .upload_staging_belt
                .get_or_insert_with(|| StagingBelt::new(device.clone(), 1024 * 1024));
            FrameStreamUploader {
                staging_belt,
                encoder: &mut frame.encoder,
            }
        };
        draws
            .vertices
            .flush(&device, &mut uploader, frame_number)
            .is_some()
            && draws
                .uniforms
                .flush(&device, &mut uploader, frame_number)
                .is_some()
    }

    /// The vertex and uniform buffers holding this frame's composites, once
    /// both were uploaded.
    pub(crate) fn texture_composite_buffers(&self) -> Option<(wgpu::Buffer, wgpu::Buffer)> {
        let draws = &self.frame.texture_composite_draws;
        Some((
            draws.vertices.buffer.as_ref()?.buffer.clone(),
            draws.uniforms.buffer.as_ref()?.buffer.clone(),
        ))
    }

    /// Restarts vertex and uniform positions for a new frame. Buffers persist.
    pub(super) fn reset_texture_composite_draw_frame(&mut self) {
        let draws = &mut self.frame.texture_composite_draws;
        draws.vertices.restart();
        draws.uniforms.restart();
    }

    pub(super) fn reclaim_idle_texture_composite_draw_buffers(&mut self) {
        let frame_number = self.frame.frame_number;
        let device = self.gpu.device.as_ref();
        let draws = &mut self.frame.texture_composite_draws;
        draws.vertices.reclaim(device, frame_number);
        draws.uniforms.reclaim(device, frame_number);
    }

    pub(super) fn release_texture_composite_draw_buffers(&mut self) {
        let draws = &mut self.frame.texture_composite_draws;
        draws.vertices.release();
        draws.uniforms.release();
    }
}
