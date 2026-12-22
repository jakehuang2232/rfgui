use crate::view::frame_graph::texture_resource::{TextureDesc, TextureHandle};
use crate::view::frame_graph::{
    AllocationId, ExternalTextureBinding, FrameResourceContext, PersistentTextureKey, SurfaceDesc,
};
use crate::view::viewport::Viewport;
use crate::view::viewport::allocation_errors::CreationErrors;
use rustc_hash::FxHashMap;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphicsPassContext {
    pub scissor_rect: Option<GraphicsPassScissor>,
    pub stencil_clip_id: Option<u8>,
    pub uses_depth_stencil: bool,
}

/// A graphics-pass scissor with its coordinate space carried in the value.
///
/// Logical scissors still require viewport scaling and target-origin
/// subtraction. Target-physical scissors have already been projected into the
/// destination texture and must not be transformed a second time. This is a
/// value-space distinction, not a derivation proof; the C3b raster planner owns
/// the future production construction of `TargetPhysical` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsPassScissor {
    Logical([u32; 4]),
    TargetPhysical([u32; 4]),
}

impl GraphicsPassContext {
    pub fn logical_scissor_rect(self) -> Option<[u32; 4]> {
        match self.scissor_rect {
            None => None,
            Some(GraphicsPassScissor::Logical(scissor_rect)) => Some(scissor_rect),
            Some(GraphicsPassScissor::TargetPhysical(_)) => {
                panic!("target-physical scissor cannot be consumed as a logical scissor")
            }
        }
    }
}

/// How every pooled texture may be used, whatever its description asks for.
pub(crate) const RENDER_TARGET_USAGES: wgpu::TextureUsages = wgpu::TextureUsages::RENDER_ATTACHMENT
    .union(wgpu::TextureUsages::TEXTURE_BINDING)
    .union(wgpu::TextureUsages::COPY_SRC)
    .union(wgpu::TextureUsages::COPY_DST);

struct RenderTargetEntry {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    msaa_texture: Option<wgpu::Texture>,
    msaa_view: Option<wgpu::TextureView>,
    compatibility: RenderTargetCompatibility,
    // Persistent touches extend residency without acquiring an attachment.
    last_acquired_epoch: u64,
    /// Unlike the entry's id, never used for another texture.
    generation: u64,
}

/// A texture the pool had to create, with the errors its creation raised.
pub(crate) struct CreatedRenderTarget {
    pub(crate) entry_id: u32,
    pub(crate) generation: u64,
    pub(crate) errors: CreationErrors,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RenderTargetCompatibility {
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    dimension: wgpu::TextureDimension,
    sample_count: u32,
    label: String,
}

impl RenderTargetCompatibility {
    fn from_desc(desc: &TextureDesc, sample_count: u32) -> Self {
        Self {
            width: desc.width().max(1),
            height: desc.height().max(1),
            format: desc.format(),
            dimension: desc.dimension(),
            sample_count,
            label: color_texture_label(desc),
        }
    }

    /// Whether `from_desc(desc, sample_count)` would equal `self`, without
    /// allocating its label.
    fn matches_desc(&self, desc: &TextureDesc, sample_count: u32) -> bool {
        self.width == desc.width().max(1)
            && self.height == desc.height().max(1)
            && self.format == desc.format()
            && self.dimension == desc.dimension()
            && self.sample_count == sample_count
            && self.label == color_texture_label_str(desc)
    }

    fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

fn color_texture_label(desc: &TextureDesc) -> String {
    color_texture_label_str(desc).to_string()
}

fn color_texture_label_str(desc: &TextureDesc) -> &str {
    desc.label().unwrap_or("Render Target Texture")
}

fn msaa_texture_label(desc: &TextureDesc) -> String {
    match desc.label() {
        Some(label) => format!("{label} / MSAA"),
        None => "Render Target MSAA Texture".to_string(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureRef {
    pub texture: TextureHandle,
    pub logical_origin_x: u32,
    pub logical_origin_y: u32,
    pub logical_width: u32,
    pub logical_height: u32,
    pub physical_width: u32,
    pub physical_height: u32,
}

impl TextureRef {
    #[allow(dead_code)]
    pub fn uv_offset_x(&self) -> f32 {
        self.logical_origin_x as f32 / self.physical_width.max(1) as f32
    }

    #[allow(dead_code)]
    pub fn uv_offset_y(&self) -> f32 {
        self.logical_origin_y as f32 / self.physical_height.max(1) as f32
    }

    #[allow(dead_code)]
    pub fn uv_scale_x(&self) -> f32 {
        self.logical_width as f32 / self.physical_width.max(1) as f32
    }

    #[allow(dead_code)]
    pub fn uv_scale_y(&self) -> f32 {
        self.logical_height as f32 / self.physical_height.max(1) as f32
    }

    #[allow(dead_code)]
    pub fn logical_size(&self) -> (u32, u32) {
        (self.logical_width, self.logical_height)
    }

    #[allow(dead_code)]
    pub fn physical_size(&self) -> (u32, u32) {
        (self.physical_width, self.physical_height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedTextureRef {
    pub global_origin: (u32, u32),
    pub logical_origin: (u32, u32),
    pub logical_size: (u32, u32),
    pub physical_size: (u32, u32),
}

impl ResolvedTextureRef {
    pub fn global_origin_f32(self) -> [f32; 2] {
        [self.global_origin.0 as f32, self.global_origin.1 as f32]
    }

    pub fn logical_origin_f32(self) -> [f32; 2] {
        [self.logical_origin.0 as f32, self.logical_origin.1 as f32]
    }

    pub fn with_fallback_origin(mut self, origin: (u32, u32)) -> Self {
        if self.global_origin == (0, 0) {
            self.global_origin = origin;
        }
        self
    }

    pub fn with_fallback_logical_origin(mut self, logical_origin: (u32, u32)) -> Self {
        if self.logical_origin == (0, 0) {
            self.logical_origin = logical_origin;
        }
        self
    }
}

/// The target a pass draws into, as preparing its draws needs it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DrawTarget {
    pub(crate) meta: ResolvedTextureRef,
    /// Physical pixels per logical pixel.
    pub(crate) scale: f32,
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) sample_count: u32,
    /// Whether depth and stencil are attached, which pipelines must match.
    pub(crate) depth_stencil: bool,
}

impl DrawTarget {
    /// Resolves the output of a pass that draws in the viewport's format;
    /// without a handle that is the surface.
    pub(crate) fn of_output(
        handle: Option<TextureHandle>,
        depth_stencil: bool,
        ctx: &mut impl FrameResourceContext,
    ) -> Self {
        let surface_size = ctx.viewport().surface_size();
        let meta = resolve_texture_ref(handle, ctx, surface_size, None);
        Self {
            meta,
            scale: render_target_raster_scale(ctx, handle)
                .unwrap_or_else(|| ctx.viewport().scale_factor()),
            format: ctx.viewport().offscreen_format(),
            sample_count: handle
                .and_then(|handle| render_target_sample_count(ctx, handle))
                .unwrap_or_else(|| ctx.viewport().msaa_sample_count()),
            depth_stencil,
        }
    }

    /// The surface the frame presents to.
    pub(crate) fn of_surface(
        surface: &SurfaceDesc,
        depth_stencil: bool,
        viewport: &Viewport,
    ) -> Self {
        let size = (surface.width, surface.height);
        Self {
            meta: ResolvedTextureRef {
                global_origin: (0, 0),
                logical_origin: (0, 0),
                logical_size: size,
                physical_size: size,
            },
            scale: viewport.scale_factor(),
            format: surface.format,
            sample_count: surface.sample_count,
            depth_stencil,
        }
    }

    /// A texture, as it was declared and allocated.
    pub(crate) fn of_texture(
        handle: TextureHandle,
        depth_stencil: bool,
        ctx: &mut impl FrameResourceContext,
    ) -> Option<Self> {
        Some(Self {
            format: render_target_format(ctx, handle)?,
            sample_count: render_target_sample_count(ctx, handle)?,
            ..Self::of_output(Some(handle), depth_stencil, ctx)
        })
    }
}

pub(crate) struct RenderTargetBundle {
    pub texture_ref: TextureRef,
    pub view: wgpu::TextureView,
    pub msaa_view: Option<wgpu::TextureView>,
}

pub(crate) struct OffscreenRenderTargetPool {
    entries: FxHashMap<u32, RenderTargetEntry>,
    retired_frame_entries: Vec<RenderTargetEntry>,
    // Each resident belongs to exactly one of these three indexes. Only
    // transient allocations move between frame_bindings and available.
    frame_bindings: FxHashMap<u32, u32>,
    available: FxHashMap<RenderTargetCompatibility, Vec<u32>>,
    persistent_bindings: FxHashMap<PersistentTextureKey, PersistentRenderTargetBinding>,
    resident_pixels: u64,
    frame_epoch: u64,
    next_entry_id: u32,
    next_generation: u64,
    #[cfg(any(test, feature = "renderer-test-support"))]
    created_textures: u64,
}

#[derive(Clone, Copy)]
struct PersistentRenderTargetBinding {
    entry_id: u32,
    last_used_epoch: u64,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PersistentRenderTargetObservation {
    pub(crate) stable_key: PersistentTextureKey,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) dimension: wgpu::TextureDimension,
    pub(crate) sample_count: u32,
    pub(crate) last_used_epoch: u64,
}

impl OffscreenRenderTargetPool {
    const MAX_ENTRIES: usize = 64;
    const MAX_TOTAL_PIXELS: u64 = 16_000_000;
    /// ~1 s @60 fps (Chromium tile manager evicts after 1 s idle).
    const EVICT_UNUSED_AFTER_FRAMES: u64 = 60;

    pub fn new() -> Self {
        Self {
            entries: FxHashMap::default(),
            retired_frame_entries: Vec::new(),
            frame_bindings: FxHashMap::default(),
            available: FxHashMap::default(),
            persistent_bindings: FxHashMap::default(),
            resident_pixels: 0,
            frame_epoch: 0,
            next_entry_id: 0,
            next_generation: 0,
            #[cfg(any(test, feature = "renderer-test-support"))]
            created_textures: 0,
        }
    }

    pub fn begin_frame(&mut self) {
        // The previous encoder has been submitted or discarded. Retired
        // attachments may now be explicitly destroyed, including on WebGPU.
        for entry in self.retired_frame_entries.drain(..) {
            entry.texture.destroy();
            if let Some(msaa) = entry.msaa_texture {
                msaa.destroy();
            }
        }
        self.frame_epoch = self.frame_epoch.saturating_add(1);
        // Only allocations from the previous frame become available here.
        // Older idle entries are already indexed by physical compatibility.
        self.unbind_transients();
        self.evict_stale();
    }

    /// Forgets which transient allocation has which texture. The textures
    /// stay for whoever asks next, so nothing recorded may still need them.
    pub(crate) fn unbind_transients(&mut self) {
        for (_, id) in self.frame_bindings.drain() {
            let key = &self.entries[&id].compatibility;
            if let Some(bucket) = self.available.get_mut(key) {
                bucket.push(id);
            } else {
                self.available.insert(key.clone(), vec![id]);
            }
        }
    }

    /// Apply cache pressure only after this frame's working set is known.
    /// Evicting at begin/acquire deletes last frame's targets before they can
    /// be requested again, causing allocation churn for an unchanged scene.
    /// The limits remain soft: current-frame and persistent entries were already
    /// protected. Unused entries are trimmed here; idle expiry still runs at begin.
    /// Call after the frame encoder has been submitted or discarded.
    pub fn finish_frame(&mut self) {
        if !self.over_budget() {
            return;
        }

        // Build once under pressure. Evict oldest first, larger first on ties.
        let candidates: Vec<_> = self
            .available
            .values()
            .flatten()
            .map(|&id| {
                let entry = &self.entries[&id];
                (
                    Reverse(entry.last_acquired_epoch),
                    entry.compatibility.pixels(),
                    id,
                )
            })
            .collect();
        if candidates.is_empty() {
            return;
        }
        let mut candidates = BinaryHeap::from(candidates);
        while self.over_budget() {
            let Some((_, _, id)) = candidates.pop() else {
                break;
            };
            self.remove_entry(id);
        }
        // Keep empty buckets for the allocations returned at begin_frame.
        // Idle expiry prunes any buckets that remain empty after that.
        for ids in self.available.values_mut() {
            ids.retain(|id| self.entries.contains_key(id));
        }
    }

    fn over_budget(&self) -> bool {
        self.entries.len() > Self::MAX_ENTRIES || self.total_pixels() > Self::MAX_TOTAL_PIXELS
    }

    pub fn touch_persistent(&mut self, stable_key: PersistentTextureKey) {
        if let Some(binding) = self.persistent_bindings.get_mut(&stable_key) {
            binding.last_used_epoch = self.frame_epoch;
        }
    }

    #[allow(dead_code)] // C2b build-time reuse decision consumes this read-only query.
    pub fn has_compatible_persistent(
        &self,
        stable_key: PersistentTextureKey,
        desc: &TextureDesc,
        sample_count: u32,
    ) -> bool {
        self.persistent_bindings
            .get(&stable_key)
            .and_then(|binding| self.entries.get(&binding.entry_id))
            .is_some_and(|entry| entry.compatibility.matches_desc(desc, sample_count))
    }

    pub fn release_persistent_pair(&mut self, color_key: PersistentTextureKey) -> bool {
        let mut released = self.release_persistent(color_key);
        if let Some(depth_key) = color_key.depth_stencil() {
            released |= self.release_persistent(depth_key);
        }
        released
    }

    #[cfg(test)]
    pub(crate) fn persistent_resident_observations(
        &self,
    ) -> Vec<PersistentRenderTargetObservation> {
        self.persistent_bindings
            .iter()
            .filter_map(|(&stable_key, binding)| {
                let entry = self.entries.get(&binding.entry_id)?;
                Some(PersistentRenderTargetObservation {
                    stable_key,
                    width: entry.compatibility.width,
                    height: entry.compatibility.height,
                    format: entry.compatibility.format,
                    dimension: entry.compatibility.dimension,
                    sample_count: entry.compatibility.sample_count,
                    last_used_epoch: binding.last_used_epoch,
                })
            })
            .collect()
    }

    pub fn clear(&mut self) {
        for entry in self
            .entries
            .values()
            .chain(self.retired_frame_entries.iter())
        {
            entry.texture.destroy();
            if let Some(msaa) = entry.msaa_texture.as_ref() {
                msaa.destroy();
            }
        }
        self.entries.clear();
        self.available.clear();
        self.resident_pixels = 0;
        self.retired_frame_entries.clear();
        self.frame_bindings.clear();
        self.persistent_bindings.clear();
        self.frame_epoch = 0;
        self.next_entry_id = 0;
    }

    pub fn acquire(
        &mut self,
        device: &wgpu::Device,
        allocation_id: AllocationId,
        desc: TextureDesc,
        msaa_sample_count: u32,
    ) -> Option<RenderTargetBundle> {
        self.acquire_with(allocation_id, desc, msaa_sample_count, |pool, desc, key| {
            pool.insert_entry(device, desc, key)
        })
    }

    /// Does what `acquire` does, but catches the errors of creating a
    /// texture. `None` when an existing one is reused.
    pub(crate) fn acquire_checked(
        &mut self,
        device: &wgpu::Device,
        allocation_id: AllocationId,
        desc: TextureDesc,
        msaa_sample_count: u32,
    ) -> Option<CreatedRenderTarget> {
        let mut created = None;
        self.acquire_with(allocation_id, desc, msaa_sample_count, |pool, desc, key| {
            let target = pool.insert_checked(device, desc, key);
            created.insert(target).entry_id
        });
        created
    }

    fn acquire_with(
        &mut self,
        allocation_id: AllocationId,
        desc: TextureDesc,
        msaa_sample_count: u32,
        insert: impl FnOnce(&mut Self, &TextureDesc, RenderTargetCompatibility) -> u32,
    ) -> Option<RenderTargetBundle> {
        if let Some(entry_id) = self.frame_bindings.get(&allocation_id.0).copied() {
            return self.bundle_for_entry(entry_id, &desc);
        }

        let mut key = RenderTargetCompatibility::from_desc(&desc, msaa_sample_count);
        (key.width, key.height) = transient_extent(&desc);
        let entry_id = match self.available.get_mut(&key).and_then(Vec::pop) {
            Some(id) => {
                self.entries.get_mut(&id)?.last_acquired_epoch = self.frame_epoch;
                id
            }
            None => insert(self, &desc, key),
        };
        self.frame_bindings.insert(allocation_id.0, entry_id);
        self.bundle_for_entry(entry_id, &desc)
    }

    pub fn acquire_persistent(
        &mut self,
        device: &wgpu::Device,
        stable_key: PersistentTextureKey,
        desc: TextureDesc,
        msaa_sample_count: u32,
    ) -> Option<RenderTargetBundle> {
        self.acquire_persistent_with(stable_key, desc, msaa_sample_count, |pool, desc, key| {
            pool.insert_entry(device, desc, key)
        })
    }

    /// Does what `acquire_persistent` does, but catches the errors of creating
    /// a texture. `None` when the existing one is kept.
    pub(crate) fn acquire_persistent_checked(
        &mut self,
        device: &wgpu::Device,
        stable_key: PersistentTextureKey,
        desc: TextureDesc,
        msaa_sample_count: u32,
    ) -> Option<CreatedRenderTarget> {
        let mut created = None;
        self.acquire_persistent_with(stable_key, desc, msaa_sample_count, |pool, desc, key| {
            let target = pool.insert_checked(device, desc, key);
            created.insert(target).entry_id
        });
        created
    }

    fn acquire_persistent_with(
        &mut self,
        stable_key: PersistentTextureKey,
        desc: TextureDesc,
        msaa_sample_count: u32,
        insert: impl FnOnce(&mut Self, &TextureDesc, RenderTargetCompatibility) -> u32,
    ) -> Option<RenderTargetBundle> {
        if let Some(binding) = self.persistent_bindings.get_mut(&stable_key) {
            let id = binding.entry_id;
            if let Some(entry) = self.entries.get_mut(&id)
                && entry.compatibility.matches_desc(&desc, msaa_sample_count)
            {
                binding.last_used_epoch = self.frame_epoch;
                entry.last_acquired_epoch = self.frame_epoch;
                return self.bundle_for_entry(id, &desc);
            }
            self.release_persistent(stable_key);
        }
        let expected = RenderTargetCompatibility::from_desc(&desc, msaa_sample_count);
        let entry_id = insert(self, &desc, expected);
        self.persistent_bindings.insert(
            stable_key,
            PersistentRenderTargetBinding {
                entry_id,
                last_used_epoch: self.frame_epoch,
            },
        );
        self.bundle_for_entry(entry_id, &desc)
    }

    fn bundle_for_entry(
        &self,
        entry_id: u32,
        logical_desc: &TextureDesc,
    ) -> Option<RenderTargetBundle> {
        let entry = self.entries.get(&entry_id)?;
        Some(RenderTargetBundle {
            texture_ref: TextureRef {
                texture: TextureHandle(0),
                logical_origin_x: 0,
                logical_origin_y: 0,
                logical_width: logical_desc.width().max(1),
                logical_height: logical_desc.height().max(1),
                physical_width: entry.compatibility.width,
                physical_height: entry.compatibility.height,
            },
            view: entry.view.clone(),
            msaa_view: entry.msaa_view.clone(),
        })
    }

    fn note_texture_creation(&mut self, _samples: u32) {
        #[cfg(any(test, feature = "renderer-test-support"))]
        {
            self.created_textures += 1 + u64::from(_samples > 1);
        }
    }

    #[cfg(any(test, feature = "renderer-test-support"))]
    pub(crate) fn created_texture_count(&self) -> u64 {
        self.created_textures
    }

    fn insert_checked(
        &mut self,
        device: &wgpu::Device,
        desc: &TextureDesc,
        compatibility: RenderTargetCompatibility,
    ) -> CreatedRenderTarget {
        let generation = self.next_generation;
        let (entry_id, errors) =
            CreationErrors::catch(device, || self.insert_entry(device, desc, compatibility));
        CreatedRenderTarget {
            entry_id,
            generation,
            errors,
        }
    }

    /// The generation of the texture an entry holds now.
    pub(crate) fn generation(&self, entry_id: u32) -> Option<u64> {
        Some(self.entries.get(&entry_id)?.generation)
    }

    pub(crate) fn transient_entry(&self, allocation_id: AllocationId) -> Option<u32> {
        self.frame_bindings.get(&allocation_id.0).copied()
    }

    pub(crate) fn persistent_entry(&self, stable_key: PersistentTextureKey) -> Option<u32> {
        let binding = self.persistent_bindings.get(&stable_key)?;
        Some(binding.entry_id)
    }

    /// Drops every texture this frame neither acquired nor touched. Returns
    /// whether there was any.
    pub(crate) fn release_unused(&mut self) -> bool {
        let epoch = self.frame_epoch;
        let mut unused = Vec::new();
        self.persistent_bindings.retain(|_, binding| {
            let is_used = binding.last_used_epoch == epoch;
            if !is_used {
                unused.push(binding.entry_id);
            }
            is_used
        });
        self.available.retain(|_, ids| {
            ids.retain(|id| {
                let is_used = self.entries[id].last_acquired_epoch == epoch;
                if !is_used {
                    unused.push(*id);
                }
                is_used
            });
            !ids.is_empty()
        });
        for &id in &unused {
            self.remove_entry(id);
        }
        !unused.is_empty()
    }

    /// Drops an entry whose texture was never created.
    pub(crate) fn discard(&mut self, entry_id: u32) {
        self.frame_bindings.retain(|_, id| *id != entry_id);
        self.persistent_bindings
            .retain(|_, binding| binding.entry_id != entry_id);
        for ids in self.available.values_mut() {
            ids.retain(|id| *id != entry_id);
        }
        self.remove_entry(entry_id);
    }

    fn insert_entry(
        &mut self,
        device: &wgpu::Device,
        desc: &TextureDesc,
        compatibility: RenderTargetCompatibility,
    ) -> u32 {
        let width = compatibility.width;
        let height = compatibility.height;
        let format = compatibility.format;
        let dimension = compatibility.dimension;
        let msaa_sample_count = compatibility.sample_count;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(&compatibility.label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension,
            format,
            usage: RENDER_TARGET_USAGES,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (msaa_texture, msaa_view) = if msaa_sample_count > 1 {
            let msaa_label = msaa_texture_label(desc);
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(&msaa_label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: msaa_sample_count,
                dimension,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (Some(texture), Some(view))
        } else {
            (None, None)
        };
        // A long-lived viewport may wrap the counter. Never replace a live ID.
        while self.entries.contains_key(&self.next_entry_id) {
            self.next_entry_id = self.next_entry_id.wrapping_add(1);
        }
        let id = self.next_entry_id;
        self.next_entry_id = id.wrapping_add(1);
        let generation = self.next_generation;
        self.next_generation += 1;
        self.note_texture_creation(msaa_sample_count);
        self.resident_pixels += compatibility.pixels();
        self.entries.insert(
            id,
            RenderTargetEntry {
                texture,
                view,
                msaa_texture,
                msaa_view,
                compatibility,
                last_acquired_epoch: self.frame_epoch,
                generation,
            },
        );
        id
    }

    fn evict_stale(&mut self) {
        let Some(cutoff) = self
            .frame_epoch
            .checked_sub(Self::EVICT_UNUSED_AFTER_FRAMES)
        else {
            return;
        };
        let mut expired = Vec::new();
        self.persistent_bindings.retain(|_, binding| {
            if binding.last_used_epoch <= cutoff {
                expired.push(binding.entry_id);
                return false;
            }
            true
        });
        self.available.retain(|_, ids| {
            ids.retain(|id| {
                if self.entries[id].last_acquired_epoch <= cutoff {
                    expired.push(*id);
                    return false;
                }
                true
            });
            !ids.is_empty()
        });
        for id in expired {
            self.remove_entry(id);
        }
    }

    fn total_pixels(&self) -> u64 {
        self.resident_pixels
    }

    // Callers unlink the owning binding or batch-prune the idle buckets.
    fn remove_entry(&mut self, entry_id: u32) {
        if let Some(entry) = self.entries.remove(&entry_id) {
            self.resident_pixels -= entry.compatibility.pixels();
            // Removing residency must be immediate, but an attachment used
            // this frame may still be referenced by an unsubmitted encoder.
            if entry.last_acquired_epoch == self.frame_epoch {
                self.retired_frame_entries.push(entry);
            } else {
                entry.texture.destroy();
                if let Some(msaa) = entry.msaa_texture.as_ref() {
                    msaa.destroy();
                }
            }
        }
    }

    fn release_persistent(&mut self, stable_key: PersistentTextureKey) -> bool {
        let Some(binding) = self.persistent_bindings.remove(&stable_key) else {
            return false;
        };
        self.remove_entry(binding.entry_id);
        true
    }
}

fn round_up_to_power_of_two(value: u32) -> u32 {
    value.max(1).next_power_of_two()
}

/// The size a transient texture is allocated with. Rounded up, so that
/// textures of similar sizes can share one.
pub(crate) fn transient_extent(desc: &TextureDesc) -> (u32, u32) {
    let (width, height) = (desc.width().max(1), desc.height().max(1));
    if desc.requires_exact_extent() {
        (width, height)
    } else {
        (
            round_up_to_power_of_two(width),
            round_up_to_power_of_two(height),
        )
    }
}

fn texture_desc_for_handle(
    ctx: &impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<&TextureDesc> {
    ctx.textures().get(handle.0 as usize)
}

pub(crate) fn render_target_view(
    ctx: &mut impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<wgpu::TextureView> {
    Some(render_target_bundle(ctx, handle)?.view)
}

pub(crate) fn render_target_msaa_view(
    ctx: &mut impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<wgpu::TextureView> {
    Some(render_target_bundle(ctx, handle)?.msaa_view?)
}

pub(crate) fn render_target_attachment_view(
    ctx: &mut impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<wgpu::TextureView> {
    render_target_msaa_view(ctx, handle).or_else(|| render_target_view(ctx, handle))
}

pub(crate) fn resolve_texture_ref(
    handle: Option<TextureHandle>,
    ctx: &mut impl FrameResourceContext,
    fallback_size: (u32, u32),
    sampled_size: Option<(u32, u32)>,
) -> ResolvedTextureRef {
    let texture_ref = handle.and_then(|texture_handle| render_target_ref(ctx, texture_handle));
    let global_origin = handle
        .and_then(|texture_handle| render_target_origin(ctx, texture_handle))
        .unwrap_or((0, 0));
    let logical_size = texture_ref
        .map(|resolved| resolved.logical_size())
        .or(sampled_size)
        .unwrap_or(fallback_size);
    let physical_size = texture_ref
        .map(|resolved| resolved.physical_size())
        .or(sampled_size)
        .or_else(|| {
            handle.and_then(|texture_handle| render_target_physical_size(ctx, texture_handle))
        })
        .unwrap_or(fallback_size);
    let logical_origin = texture_ref
        .map(|resolved| (resolved.logical_origin_x, resolved.logical_origin_y))
        .unwrap_or((0, 0));
    ResolvedTextureRef {
        global_origin,
        logical_origin,
        logical_size,
        physical_size,
    }
}

/// [`resolve_texture_ref`] for a texture of the frame's own, together with
/// the view it was resolved from, so a caller sampling it later need not
/// acquire it again. A texture bound to an external target has no view yet
/// at preparation and yields `None`, as does one that cannot be acquired.
pub(crate) fn resolve_texture_ref_with_view(
    handle: TextureHandle,
    ctx: &mut impl FrameResourceContext,
    fallback_size: (u32, u32),
) -> (ResolvedTextureRef, Option<wgpu::TextureView>) {
    if ctx.texture_binding(handle).is_some() {
        return (
            resolve_texture_ref(Some(handle), ctx, fallback_size, None),
            None,
        );
    }
    let Some(bundle) = render_target_bundle(ctx, handle) else {
        return (
            resolve_texture_ref(Some(handle), ctx, fallback_size, None),
            None,
        );
    };
    let texture_ref = bundle.texture_ref;
    let resolved = ResolvedTextureRef {
        global_origin: render_target_origin(ctx, handle).unwrap_or((0, 0)),
        logical_origin: (texture_ref.logical_origin_x, texture_ref.logical_origin_y),
        logical_size: texture_ref.logical_size(),
        physical_size: texture_ref.physical_size(),
    };
    (resolved, Some(bundle.view))
}

/// The size of a texture the compiler bound to an external target. The target
/// is exactly the declared size, so content and allocation sizes agree. Needs
/// no view, so it also answers before the target is acquired.
fn bound_texture_ref(ctx: &impl FrameResourceContext, handle: TextureHandle) -> Option<TextureRef> {
    ctx.texture_binding(handle)?;
    let desc = texture_desc_for_handle(ctx, handle)?;
    let (width, height) = (desc.width().max(1), desc.height().max(1));
    Some(TextureRef {
        texture: handle,
        logical_origin_x: 0,
        logical_origin_y: 0,
        logical_width: width,
        logical_height: height,
        physical_width: width,
        physical_height: height,
    })
}

pub(crate) fn render_target_bundle(
    ctx: &mut impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<RenderTargetBundle> {
    if let Some(binding) = ctx.texture_binding(handle) {
        let texture_ref = bound_texture_ref(ctx, handle)?;
        let parts = ctx.viewport().frame_parts()?;
        let view = match binding {
            ExternalTextureBinding::SurfaceColor => parts.view?.clone(),
            ExternalTextureBinding::SurfaceDepthStencil => parts.depth_view?.clone(),
        };
        return Some(RenderTargetBundle {
            texture_ref,
            view,
            msaa_view: None,
        });
    }
    let desc = texture_desc_for_handle(ctx, handle)?.clone();
    if let Some(allocation_id) = ctx.texture_allocation_id(handle) {
        let mut bundle = ctx
            .viewport()
            .acquire_offscreen_render_target(allocation_id, desc)?;
        bundle.texture_ref.texture = handle;
        bundle.texture_ref.logical_origin_x = 0;
        bundle.texture_ref.logical_origin_y = 0;
        return Some(bundle);
    }
    let stable_key = ctx.texture_stable_key(handle)?;
    let mut bundle = ctx
        .viewport()
        .acquire_persistent_render_target(stable_key, desc)?;
    bundle.texture_ref.texture = handle;
    bundle.texture_ref.logical_origin_x = 0;
    bundle.texture_ref.logical_origin_y = 0;
    Some(bundle)
}

#[allow(dead_code)]
pub(crate) fn render_target_ref(
    ctx: &mut impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<TextureRef> {
    if ctx.texture_binding(handle).is_some() {
        return bound_texture_ref(ctx, handle);
    }
    Some(render_target_bundle(ctx, handle)?.texture_ref)
}

#[allow(dead_code)]
pub(crate) fn render_target_logical_size(
    ctx: &mut impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<(u32, u32)> {
    Some(render_target_ref(ctx, handle)?.logical_size())
}

#[allow(dead_code)]
pub(crate) fn render_target_physical_size(
    ctx: &mut impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<(u32, u32)> {
    Some(render_target_ref(ctx, handle)?.physical_size())
}

pub(crate) fn render_target_origin(
    ctx: &impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<(u32, u32)> {
    Some(texture_desc_for_handle(ctx, handle)?.origin())
}

/// The scale drawing into `handle` uses: its own raster scale, else `None`
/// for the viewport's.
pub(crate) fn render_target_raster_scale(
    ctx: &impl FrameResourceContext,
    handle: Option<TextureHandle>,
) -> Option<f32> {
    texture_desc_for_handle(ctx, handle?)?.raster_scale()
}

pub(crate) fn render_target_format(
    ctx: &impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<wgpu::TextureFormat> {
    Some(texture_desc_for_handle(ctx, handle)?.format())
}

pub(crate) fn render_target_sample_count(
    ctx: &impl FrameResourceContext,
    handle: TextureHandle,
) -> Option<u32> {
    Some(texture_desc_for_handle(ctx, handle)?.sample_count().max(1))
}

pub(crate) fn logical_scissor_to_target_physical(
    scale: f32,
    scissor_rect: [u32; 4],
    target_origin: (u32, u32),
    target_size: (u32, u32),
) -> Option<[u32; 4]> {
    let scale = scale.max(0.0001);
    let [x, y, width, height] = scissor_rect;
    let left = (x as f32 * scale).floor().max(0.0) as i64 - target_origin.0 as i64;
    let top = (y as f32 * scale).floor().max(0.0) as i64 - target_origin.1 as i64;
    let right = ((x as f32 + width as f32) * scale).ceil().max(0.0) as i64 - target_origin.0 as i64;
    let bottom =
        ((y as f32 + height as f32) * scale).ceil().max(0.0) as i64 - target_origin.1 as i64;
    let max_w = target_size.0 as i64;
    let max_h = target_size.1 as i64;

    let clamped_left = left.clamp(0, max_w);
    let clamped_top = top.clamp(0, max_h);
    let clamped_right = right.clamp(0, max_w);
    let clamped_bottom = bottom.clamp(0, max_h);
    if clamped_right <= clamped_left || clamped_bottom <= clamped_top {
        return None;
    }

    Some([
        clamped_left as u32,
        clamped_top as u32,
        (clamped_right - clamped_left) as u32,
        (clamped_bottom - clamped_top) as u32,
    ])
}

pub(crate) fn resolve_graphics_pass_scissor_to_target_physical(
    scale: f32,
    pass_scissor: Option<GraphicsPassScissor>,
    explicit_logical_scissor: Option<[u32; 4]>,
    target_origin: (u32, u32),
    target_size: (u32, u32),
) -> Option<[u32; 4]> {
    let pass_scissor = match pass_scissor {
        None => None,
        Some(GraphicsPassScissor::Logical(scissor_rect)) => {
            logical_scissor_to_target_physical(scale, scissor_rect, target_origin, target_size)
        }
        Some(GraphicsPassScissor::TargetPhysical(scissor_rect)) => {
            clamp_target_physical_scissor(scissor_rect, target_size)
        }
    };
    let explicit_scissor = explicit_logical_scissor.and_then(|scissor_rect| {
        logical_scissor_to_target_physical(scale, scissor_rect, target_origin, target_size)
    });
    intersect_target_physical_scissors(pass_scissor, explicit_scissor)
}

fn clamp_target_physical_scissor(
    [x, y, width, height]: [u32; 4],
    target_size: (u32, u32),
) -> Option<[u32; 4]> {
    let right = x.saturating_add(width).min(target_size.0);
    let bottom = y.saturating_add(height).min(target_size.1);
    let left = x.min(target_size.0);
    let top = y.min(target_size.1);
    (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
}

fn intersect_target_physical_scissors(
    a: Option<[u32; 4]>,
    b: Option<[u32; 4]>,
) -> Option<[u32; 4]> {
    match (a, b) {
        (None, None) => None,
        (Some(rect), None) | (None, Some(rect)) => Some(rect),
        (Some([ax, ay, aw, ah]), Some([bx, by, bw, bh])) => {
            let left = ax.max(bx);
            let top = ay.max(by);
            let right = ax.saturating_add(aw).min(bx.saturating_add(bw));
            let bottom = ay.saturating_add(ah).min(by.saturating_add(bh));
            (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pending_submission_tests;

#[cfg(test)]
mod working_set_tests;
