//! GPU resource management methods for [`Viewport`].
//!
//! This module contains methods that manage offscreen render targets, sampled texture
//! caches, and frame buffer pools. Draw-rect instance storage lives in
//! `rect_instances`.

use super::allocation_errors::CreationErrors;
use super::*;

impl Viewport {
    #[cfg(test)]
    pub(crate) fn offscreen_pool_texture_creation_count_for_test(&self) -> u64 {
        self.frame
            .offscreen_render_target_pool
            .created_texture_count()
    }

    pub(crate) fn reclaim_idle_frame_gpu_pools(&mut self) {
        self.reclaim_idle_rect_instance_buffers();
        self.reclaim_idle_composite_layer_geometry_buffers();
        self.reclaim_idle_text_globals_buffers();
        self.reclaim_idle_texture_composite_draw_buffers();
    }

    pub(crate) fn touch_persistent_render_targets(
        &mut self,
        stable_keys: impl IntoIterator<Item = crate::view::frame_graph::PersistentTextureKey>,
    ) {
        for stable_key in stable_keys {
            self.frame
                .offscreen_render_target_pool
                .touch_persistent(stable_key);
        }
    }

    pub(crate) fn acquire_offscreen_render_target(
        &mut self,
        allocation_id: AllocationId,
        desc: TextureDesc,
    ) -> Option<RenderTargetBundle> {
        let device = self.gpu.device.as_ref()?;
        let sample_count = desc.sample_count().max(1);
        self.frame
            .offscreen_render_target_pool
            .acquire(device, allocation_id, desc, sample_count)
    }

    pub(crate) fn acquire_persistent_render_target(
        &mut self,
        stable_key: crate::view::frame_graph::PersistentTextureKey,
        desc: TextureDesc,
    ) -> Option<RenderTargetBundle> {
        let device = self.gpu.device.as_ref()?;
        let sample_count = desc.sample_count().max(1);
        self.frame.offscreen_render_target_pool.acquire_persistent(
            device,
            stable_key,
            desc,
            sample_count,
        )
    }

    pub(crate) fn has_compatible_persistent_render_target(
        &self,
        stable_key: crate::view::frame_graph::PersistentTextureKey,
        desc: &TextureDesc,
    ) -> bool {
        self.frame
            .offscreen_render_target_pool
            .has_compatible_persistent(stable_key, desc, desc.sample_count().max(1))
    }

    pub(crate) fn release_persistent_render_target(
        &mut self,
        stable_key: crate::view::frame_graph::PersistentTextureKey,
    ) -> bool {
        self.frame
            .offscreen_render_target_pool
            .release_persistent(stable_key)
    }

    pub(crate) fn ensure_sampled_texture(
        &mut self,
        upload: &crate::view::sampled_texture::SampledTextureUpload,
    ) -> bool {
        let Some(validated) = upload.validate() else {
            return false;
        };
        let Some(device) = self.gpu.device.as_ref() else {
            return false;
        };
        let Some(queue) = self.gpu.queue.as_ref() else {
            return false;
        };
        let width = validated.width;
        let height = validated.height;
        let frame_number = self.frame.frame_number;
        let recreate = self
            .frame
            .sampled_texture_cache
            .get(&upload.id)
            .is_none_or(|entry| {
                entry.width != width
                    || entry.height != height
                    || entry.format != upload.format
                    || entry.alpha_mode != upload.alpha_mode
            });
        if recreate {
            // Destroy the old texture explicitly before replacing it, so GPU
            // memory is freed immediately rather than waiting for JS GC.
            if let Some(old) = self.frame.sampled_texture_cache.remove(&upload.id) {
                old.texture.destroy();
            }
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Sampled Image Texture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: upload.format.texture_format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.frame.sampled_texture_cache.insert(
                upload.id,
                SampledTextureEntry {
                    texture,
                    view,
                    width,
                    height,
                    format: upload.format,
                    alpha_mode: upload.alpha_mode,
                    generation: upload.generation,
                    byte_size: u64::from(validated.bytes_per_row) * u64::from(height),
                    last_used_frame: frame_number,
                },
            );
        }
        let Some(entry) = self.frame.sampled_texture_cache.get_mut(&upload.id) else {
            return false;
        };
        entry.last_used_frame = frame_number;
        let requires_upload = recreate || entry.generation != upload.generation;
        if requires_upload {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &entry.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                upload.pixels.as_ref(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(validated.bytes_per_row),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            entry.generation = upload.generation;
            self.frame.sampled_texture_upload_count =
                self.frame.sampled_texture_upload_count.saturating_add(1);
        }
        self.evict_sampled_textures_under_pressure();
        true
    }

    /// Uploads an image if needed and returns a view of it that stays as it
    /// is for the rest of the frame. Another image with the same id then gets
    /// a texture of its own instead of replacing what is already in use.
    pub(crate) fn settle_sampled_texture(
        &mut self,
        upload: &crate::view::sampled_texture::SampledTextureUpload,
    ) -> Option<wgpu::TextureView> {
        let validated = upload.validate()?;
        let frame_number = self.frame.frame_number;
        let replaces_one_in_use = self
            .frame
            .sampled_texture_cache
            .get(&upload.id)
            .is_some_and(|entry| {
                entry.last_used_frame == frame_number
                    && (entry.width != validated.width
                        || entry.height != validated.height
                        || entry.format != upload.format
                        || entry.alpha_mode != upload.alpha_mode
                        || entry.generation != upload.generation)
            });
        if replaces_one_in_use {
            // Not destroyed: the views handed out keep it alive.
            self.frame.sampled_texture_cache.remove(&upload.id);
        }
        self.ensure_sampled_texture(upload)
            .then(|| self.sampled_texture_view(upload.id))
            .flatten()
    }

    pub(crate) fn sampled_texture_view(
        &self,
        id: crate::view::sampled_texture::SampledTextureId,
    ) -> Option<wgpu::TextureView> {
        self.frame
            .sampled_texture_cache
            .get(&id)
            .map(|entry| entry.view.clone())
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn evict_sampled_texture_for_test(
        &mut self,
        id: crate::view::sampled_texture::SampledTextureId,
    ) {
        if let Some(entry) = self.frame.sampled_texture_cache.remove(&id) {
            entry.texture.destroy();
        }
    }

    fn total_sampled_texture_bytes(&self) -> u64 {
        self.frame
            .sampled_texture_cache
            .values()
            .map(|entry| entry.byte_size)
            .sum()
    }

    fn evict_sampled_textures_under_pressure(&mut self) {
        let mut total_bytes = self.total_sampled_texture_bytes();

        // Entries touched by an actual draw in this frame are pinned until the
        // next frame, including the entry uploaded immediately before this
        // pressure pass.
        let frame_number = self.frame.frame_number;
        let mut candidates = self
            .frame
            .sampled_texture_cache
            .iter()
            .filter_map(|(key, entry)| {
                (entry.last_used_frame != frame_number).then_some((*key, entry.last_used_frame))
            })
            .collect::<Vec<_>>();

        // --- Time-based eviction (Chromium TileManager-style) ---
        // Evict stale entries even when under the pressure threshold.
        if !candidates.is_empty() {
            let stale_keys = candidates
                .iter()
                .filter(|(_, last_used_frame)| {
                    frame_number.saturating_sub(*last_used_frame)
                        > Self::SAMPLED_TEXTURE_STALE_FRAMES
                })
                .map(|(key, _)| *key)
                .collect::<Vec<_>>();
            for key in &stale_keys {
                if let Some(entry) = self.frame.sampled_texture_cache.remove(key) {
                    entry.texture.destroy();
                    total_bytes = total_bytes.saturating_sub(entry.byte_size);
                }
            }
            candidates.retain(|(key, _)| !stale_keys.contains(key));
        }

        // --- Pressure-based eviction (Skia GrResourceCache-style) ---
        if total_bytes <= Self::SAMPLED_TEXTURE_PRESSURE_BYTES {
            return;
        }

        candidates.sort_by_key(|(_, last_used_frame)| *last_used_frame);

        for (key, _) in candidates {
            if total_bytes <= Self::SAMPLED_TEXTURE_EVICT_TO_BYTES {
                break;
            }
            if let Some(entry) = self.frame.sampled_texture_cache.remove(&key) {
                entry.texture.destroy();
                total_bytes = total_bytes.saturating_sub(entry.byte_size);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn labeled_frame_buffers_for_test(&self, label: &str) -> Vec<wgpu::Buffer> {
        self.frame
            .frame_buffer_pool
            .values()
            .filter(|entry| {
                entry.label == Some(label) && entry.last_used_frame == self.frame.frame_number
            })
            .map(|entry| entry.buffer.clone())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn frame_buffers_for_test(&self) -> Vec<(u32, wgpu::Buffer)> {
        let mut buffers = self
            .frame
            .frame_buffer_pool
            .iter()
            .map(|(&(slot, _), entry)| {
                let index = match slot {
                    BufferPoolSlot::Compiled(index)
                    | BufferPoolSlot::External(AllocationId(index)) => index,
                };
                (index, entry.buffer.clone())
            })
            .collect::<Vec<_>>();
        buffers.sort_by_key(|(slot, _)| *slot);
        buffers
    }

    /// The size a frame buffer declared with `size` bytes is created with.
    pub(crate) fn frame_buffer_capacity(size: u64) -> u64 {
        size.max(1).next_power_of_two()
    }

    pub(crate) fn acquire_frame_buffer(
        &mut self,
        slot: BufferPoolSlot,
        desc: BufferDesc,
    ) -> Option<wgpu::Buffer> {
        self.acquire_frame_buffer_with(slot, desc, |device, desc| device.create_buffer(desc))
    }

    /// Does what `acquire_frame_buffer` does, but catches the errors of
    /// creating a buffer. Returns the new buffer's generation with them, or
    /// `None` when an existing one is reused.
    pub(super) fn acquire_frame_buffer_checked(
        &mut self,
        slot: BufferPoolSlot,
        desc: BufferDesc,
    ) -> Option<(u64, CreationErrors)> {
        let mut errors = None;
        self.acquire_frame_buffer_with(slot, desc, |device, desc| {
            let (buffer, raised) = CreationErrors::catch(device, || device.create_buffer(desc));
            errors = Some(raised);
            buffer
        })?;
        let entry = self.frame.frame_buffer_pool.get(&(slot, desc.usage))?;
        Some((entry.generation, errors?))
    }

    fn acquire_frame_buffer_with(
        &mut self,
        slot: BufferPoolSlot,
        desc: BufferDesc,
        create: impl FnOnce(&wgpu::Device, &wgpu::BufferDescriptor<'_>) -> wgpu::Buffer,
    ) -> Option<wgpu::Buffer> {
        let device = self.gpu.device.as_ref()?;
        // Reuse capacity across size changes within a usage, but avoid
        // pinning a large spike. Uploads remain bounded by the declared size.
        let key = (slot, desc.usage);
        let capacity = Self::frame_buffer_capacity(desc.size);
        let frame_number = self.frame.frame_number;
        if let Some(entry) = self.frame.frame_buffer_pool.get_mut(&key)
            && entry.size >= desc.size.max(1)
            && entry.size <= capacity.saturating_mul(4)
        {
            entry.last_used_frame = frame_number;
            #[cfg(test)]
            {
                entry.label = desc.label;
            }
            return Some(entry.buffer.clone());
        }
        let buffer = create(
            device,
            &wgpu::BufferDescriptor {
                label: desc.label,
                size: capacity,
                usage: desc.usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );
        let generation = self.frame.next_buffer_generation;
        self.frame.next_buffer_generation += 1;
        if let Some(old) = self.frame.frame_buffer_pool.insert(
            key,
            FrameBufferEntry {
                buffer: buffer.clone(),
                size: capacity,
                last_used_frame: frame_number,
                generation,
                #[cfg(test)]
                label: desc.label,
            },
        ) {
            old.buffer.destroy();
        }
        Some(buffer)
    }

    /// Releases pooled frame buffers no frame has used for a while.
    pub(super) fn retire_stale_frame_buffers(&mut self) {
        let frame_number = self.frame.frame_number;
        self.frame.frame_buffer_pool.retain(|_, entry| {
            let fresh = frame_number.saturating_sub(entry.last_used_frame)
                <= Self::FRAME_BUFFER_STALE_FRAMES;
            if !fresh {
                entry.buffer.destroy();
            }
            fresh
        });
    }

    pub(crate) fn upload_frame_buffer(
        &mut self,
        slot: BufferPoolSlot,
        desc: BufferDesc,
        offset: u64,
        data: &[u8],
    ) -> bool {
        if data.is_empty() {
            return true;
        }
        if offset % wgpu::COPY_BUFFER_ALIGNMENT != 0 {
            return false;
        }
        let Some(buffer) = self.acquire_frame_buffer(slot, desc) else {
            return false;
        };
        let align = wgpu::COPY_BUFFER_ALIGNMENT as usize;
        let rem = data.len() % align;
        let padded_len = if rem == 0 {
            data.len()
        } else {
            data.len() + (align - rem)
        };
        let end = offset.saturating_add(padded_len as u64);
        if end > desc.size.max(1) {
            return false;
        }
        // On WebGPU (wasm32), StagingBelt's async buffer mapping (map_async → JS
        // Promise) can fail to resolve before the next frame, causing
        // "Buffer is not mapped" panics and unbounded memory growth.  Use the
        // simpler queue.write_buffer path which has no mapping dependency.
        #[cfg(target_arch = "wasm32")]
        {
            let Some(queue) = self.gpu.queue.as_ref() else {
                return false;
            };
            let mut padded = vec![0u8; padded_len];
            padded[..data.len()].copy_from_slice(data);
            queue.write_buffer(&buffer, offset, &padded);
            return true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.gpu.upload_staging_belt.is_none() {
                let Some(device) = self.gpu.device.as_ref().cloned() else {
                    return false;
                };
                self.gpu.upload_staging_belt = Some(StagingBelt::new(device, 1024 * 1024));
            }
            let Some(frame) = self.frame.frame_state.as_mut() else {
                return false;
            };
            let Some(staging_belt) = self.gpu.upload_staging_belt.as_mut() else {
                return false;
            };
            let Some(size) = wgpu::BufferSize::new(padded_len as u64) else {
                return false;
            };
            let mut mapped = staging_belt.write_buffer(&mut frame.encoder, &buffer, offset, size);
            mapped.slice(..).fill(0);
            mapped.slice(..data.len()).copy_from_slice(data);
            drop(mapped);
            true
        }
    }

    pub fn release_render_resource_caches(&mut self) {
        self.frame.gpu_paint_sources.clear();
        self.frame.gpu_paint_pass_resources.clear();
        self.frame.scene_targets = Default::default();
        self.frame.backdrops = Default::default();
        self.frame.shown_background = None;
        crate::view::render_pass::release_scoped_resources(self.render_resource_scope_id());
        crate::view::render_pass::texture_composite_pass::clear_texture_composite_resources_cache(
            self.render_resource_scope_id(),
        );
        self.frame.offscreen_render_target_pool.clear();
        for entry in self.frame.sampled_texture_cache.values() {
            entry.texture.destroy();
        }
        self.frame.sampled_texture_cache.clear();
        for entry in self.frame.frame_buffer_pool.values() {
            entry.buffer.destroy();
        }
        self.frame.frame_buffer_pool.clear();
        self.release_rect_instance_buffers();
        self.release_composite_layer_geometry_buffers();
        self.release_text_globals_buffers();
        self.release_texture_composite_draw_buffers();
        self.gpu.upload_staging_belt = None;
        #[cfg(not(target_arch = "wasm32"))]
        self.gpu.in_flight_submissions.clear();
    }
}

#[cfg(test)]
mod persistent_pair_witness_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod sampled_texture_tests;

#[cfg(test)]
mod pair_test_support;
#[cfg(test)]
use pair_test_support::complete_persistent_pair_witness;
