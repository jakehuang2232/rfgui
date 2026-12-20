//! Per-frame vertex and index storage for layer composites on [`Viewport`].
//!
//! Each composite appends its tessellated quad to CPU arrays that restart
//! every frame and draws its own range of them. After every pass has
//! prepared, one flush uploads the new tail of each array, so a frame with
//! many layers still uploads two buffers. Recording asks for the current
//! buffers, so a buffer replaced by a later flush in the same frame is picked
//! up by every draw recorded after it.

use super::frame_streams::{FrameStream, FrameStreamUploader};
use super::*;
use crate::view::render_pass::composite_layer_pass::{CompositeLayerDraw, CompositeVertex};

const VERTEX_BUFFER_INITIAL_CAPACITY: u64 = 1024 * FrameStream::<CompositeVertex>::STRIDE;
const INDEX_BUFFER_INITIAL_CAPACITY: u64 = 4096 * FrameStream::<u32>::STRIDE;

pub(super) struct CompositeLayerGeometryFrame {
    vertices: FrameStream<CompositeVertex>,
    indices: FrameStream<u32>,
}

impl Default for CompositeLayerGeometryFrame {
    fn default() -> Self {
        Self {
            vertices: FrameStream::new(
                "CompositeLayer Vertex Buffer",
                VERTEX_BUFFER_INITIAL_CAPACITY,
                wgpu::BufferUsages::VERTEX,
            ),
            indices: FrameStream::new(
                "CompositeLayer Index Buffer",
                INDEX_BUFFER_INITIAL_CAPACITY,
                wgpu::BufferUsages::INDEX,
            ),
        }
    }
}

impl Viewport {
    /// Stages one composite's geometry for this frame and returns the range
    /// that draws it. `indices` count from the first of `vertices`.
    pub(crate) fn push_composite_layer_geometry(
        &mut self,
        vertices: &[CompositeVertex],
        indices: &[u32],
    ) -> Option<CompositeLayerDraw> {
        let geometry = &mut self.frame.composite_layer_geometry;
        let base_vertex = i32::try_from(geometry.vertices.staged.len()).ok()?;
        let first_index = u32::try_from(geometry.indices.staged.len()).ok()?;
        let end_index = first_index.checked_add(u32::try_from(indices.len()).ok()?)?;
        geometry.vertices.staged.extend_from_slice(vertices);
        geometry.indices.staged.extend_from_slice(indices);
        Some(CompositeLayerDraw {
            base_vertex,
            indices: first_index..end_index,
        })
    }

    /// Uploads the geometry staged since the previous flush in this frame,
    /// one copy per buffer, before any graphics pass records.
    pub(crate) fn flush_composite_layer_geometry_uploads(&mut self) -> bool {
        let frame_number = self.frame.frame_number;
        let geometry = &mut self.frame.composite_layer_geometry;
        if geometry.vertices.uploaded == geometry.vertices.staged.len()
            && geometry.indices.uploaded == geometry.indices.staged.len()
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
        geometry
            .vertices
            .flush(&device, &mut uploader, frame_number)
            .is_some()
            && geometry
                .indices
                .flush(&device, &mut uploader, frame_number)
                .is_some()
    }

    /// The vertex and index buffers holding this frame's composites, once
    /// both were uploaded.
    pub(crate) fn composite_layer_geometry_buffers(&self) -> Option<(wgpu::Buffer, wgpu::Buffer)> {
        let geometry = &self.frame.composite_layer_geometry;
        Some((
            geometry.vertices.buffer.as_ref()?.buffer.clone(),
            geometry.indices.buffer.as_ref()?.buffer.clone(),
        ))
    }

    /// Restarts vertex and index positions for a new frame. Buffers persist.
    pub(super) fn reset_composite_layer_geometry_frame(&mut self) {
        let geometry = &mut self.frame.composite_layer_geometry;
        geometry.vertices.restart();
        geometry.indices.restart();
    }

    pub(super) fn reclaim_idle_composite_layer_geometry_buffers(&mut self) {
        let frame_number = self.frame.frame_number;
        let device = self.gpu.device.as_ref();
        let geometry = &mut self.frame.composite_layer_geometry;
        geometry.vertices.reclaim(device, frame_number);
        geometry.indices.reclaim(device, frame_number);
    }

    pub(super) fn release_composite_layer_geometry_buffers(&mut self) {
        let geometry = &mut self.frame.composite_layer_geometry;
        geometry.vertices.release();
        geometry.indices.release();
    }
}
