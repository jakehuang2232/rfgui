use crate::view::ImageSampling;
use crate::view::frame_graph::PrepareContext;
use crate::view::frame_graph::slot::{InSlot, OutSlot};
use crate::view::frame_graph::texture_resource::TextureResource;
use crate::view::frame_graph::{
    GraphicsColorAttachmentOps, GraphicsPassBuilder, GraphicsPassMergePolicy, GraphicsRecordContext,
};
use crate::view::render_pass::draw_rect_pass::RenderTargetOut;
use crate::view::render_pass::render_target::{
    GraphicsPassContext as RenderPassContext, ResolvedTextureRef, render_target_raster_scale,
    render_target_sample_count, render_target_view,
    resolve_graphics_pass_scissor_to_target_physical, resolve_texture_ref,
    resolve_texture_ref_with_view,
};
use crate::view::render_pass::{GraphicsCtx, GraphicsPass};
use crate::view::sampled_texture::SampledTextureUpload;
use std::borrow::Borrow;
use std::hash::{Hash, Hasher};
use wgpu::util::DeviceExt;

/// One texture composite as an emitter describes it. It reaches the frame
/// graph through [`FrameGraph::add_texture_composite_pass`], which appends it
/// to a [`TextureCompositeRunPass`].
///
/// [`FrameGraph::add_texture_composite_pass`]: crate::view::frame_graph::FrameGraph::add_texture_composite_pass
pub struct TextureCompositePass {
    params: TextureCompositeParams,
    input: TextureCompositeInput,
    output: TextureCompositeOutput,
}

/// Consecutive texture composites drawn into one target, as one logical
/// pass.
///
/// A run declares its target once, still declaring every source and mask it
/// samples, and resolves the target once per frame. Each composite keeps its
/// own geometry, uniform, sampling, pipeline, scissor and stencil reference,
/// recorded in order exactly as separate passes would be. Geometry and
/// uniforms go to per-frame viewport streams uploaded once for the frame; a
/// composite records a bind group and one draw. A run only grows while
/// nothing else was added to the graph, so the composites it holds were
/// adjacent in the same render pass anyway.
pub struct TextureCompositeRunPass {
    composites: Vec<TextureCompositePass>,
    uses_depth_stencil: bool,
    output: RenderTargetOut,
    /// The target as `prepare` resolved it this frame.
    target: Option<PreparedCompositeTarget>,
    /// One entry per composite, resolved by `prepare`; `None` when it could
    /// not be prepared.
    prepared: Vec<Option<PreparedComposite>>,
}

#[derive(Clone, Copy, Debug)]
pub struct TextureCompositeParams {
    pub bounds: [f32; 4],
    pub quad_positions: Option<[[f32; 2]; 4]>,
    pub uv_bounds: Option<[f32; 4]>,
    pub mask_uv_bounds: Option<[f32; 4]>,
    pub use_mask: bool,
    pub source_is_premultiplied: bool,
    pub opacity: f32,
    pub scissor_rect: Option<[u32; 4]>,
    /// Reads the source (and mask) as stretched nine-patch templates
    /// instead of sampling them over `uv_bounds`.
    pub nine_patch: Option<NinePatchComposite>,
}

/// Texel lookup for a nine-patch template covering `bounds`. Along each axis
/// a destination layer pixel `p` reads template texel `p` below `split`, the
/// constant texel `split` for `stretch` pixels, and `p - stretch` after that.
/// The source alpha is coverage; the output is `tint * coverage`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NinePatchComposite {
    pub split: [u32; 2],
    pub stretch: [u32; 2],
    pub mask_split: [u32; 2],
    pub mask_stretch: [u32; 2],
    /// Mask layer origin relative to the source layer origin, in pixels.
    pub mask_offset: [i32; 2],
    /// Premultiplied color applied to the coverage.
    pub tint: [f32; 4],
    /// A rounded rect the coverage is removed from.
    pub knockout: Option<NinePatchKnockout>,
}

/// A rounded rect relative to the layer origin, in pixels: x, y, width and
/// height, then the top-left, top-right, bottom-right and bottom-left radii.
/// Its edge is antialiased as a box's own edge is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NinePatchKnockout {
    pub rect: [f32; 4],
    pub radii: [f32; 4],
}

impl Default for TextureCompositeParams {
    fn default() -> Self {
        Self {
            bounds: [0.0, 0.0, 0.0, 0.0],
            quad_positions: None,
            uv_bounds: None,
            mask_uv_bounds: None,
            use_mask: false,
            source_is_premultiplied: false,
            opacity: 1.0,
            scissor_rect: None,
            nine_patch: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct TextureCompositeSourceTag;
pub type TextureCompositeSourceIn = InSlot<TextureResource, TextureCompositeSourceTag>;
#[derive(Clone, Copy)]
pub struct TextureCompositeMaskTag;
pub type TextureCompositeMaskIn = InSlot<TextureResource, TextureCompositeMaskTag>;

#[derive(Default)]
pub struct TextureCompositeInput {
    pub source: TextureCompositeSourceIn,
    pub(crate) sampled_source: Option<SampledTextureUpload>,
    pub mask: TextureCompositeMaskIn,
    pub pass_context: RenderPassContext,
}

impl TextureCompositeInput {
    /// Creates an input that composites an existing frame-graph texture.
    pub fn from_render_target(
        source: TextureCompositeSourceIn,
        mask: TextureCompositeMaskIn,
        pass_context: RenderPassContext,
    ) -> Self {
        Self {
            source,
            sampled_source: None,
            mask,
            pass_context,
        }
    }

    pub(crate) fn from_sampled_texture(
        sampled_source: SampledTextureUpload,
        mask: TextureCompositeMaskIn,
        pass_context: RenderPassContext,
    ) -> Self {
        Self {
            source: Default::default(),
            sampled_source: Some(sampled_source),
            mask,
            pass_context,
        }
    }
}

#[derive(Default)]
pub struct TextureCompositeOutput {
    pub render_target: RenderTargetOut,
}

#[derive(Default, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct TextureCompositeUniform {
    use_mask: f32,
    source_is_premultiplied: f32,
    opacity: f32,
    nine_patch: f32,
    /// Layer origin in target pixels, then split.
    nine_patch_origin_split: [f32; 4],
    /// Stretch, then mask split.
    nine_patch_stretch_mask_split: [f32; 4],
    /// Mask stretch, then mask offset.
    nine_patch_mask_stretch_offset: [f32; 4],
    tint: [f32; 4],
    /// Knockout corners from the layer origin, in pixels: left, top, right,
    /// bottom. Empty without a knockout.
    nine_patch_knockout_rect: [f32; 4],
    nine_patch_knockout_radii: [f32; 4],
}

/// One composite's uniform in the frame's uniform stream, padded to 256
/// bytes: the largest dynamic-offset alignment a device may require.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct TextureCompositeDrawUniform {
    params: TextureCompositeUniform,
    _pad: [f32; 36],
}

const _: () = assert!(std::mem::size_of::<TextureCompositeDrawUniform>() == 256);

/// The bytes of one composite's uniform the shader reads at its offset.
pub(crate) const TEXTURE_COMPOSITE_UNIFORM_BINDING_SIZE: u64 =
    std::mem::size_of::<TextureCompositeUniform>() as u64;

impl TextureCompositeUniform {
    fn new(params: &TextureCompositeParams, layer_origin: [f32; 2]) -> Self {
        let flag = |value: bool| if value { 1.0 } else { 0.0 };
        let nine_patch = params.nine_patch.unwrap_or_default();
        let pair = |value: [u32; 2]| value.map(|v| v as f32);
        let [split, stretch, mask_split, mask_stretch] = [
            nine_patch.split,
            nine_patch.stretch,
            nine_patch.mask_split,
            nine_patch.mask_stretch,
        ]
        .map(pair);
        let mask_offset = nine_patch.mask_offset.map(|v| v as f32);
        let knockout = nine_patch.knockout.unwrap_or_default();
        let [x, y, width, height] = knockout.rect;
        Self {
            use_mask: flag(params.use_mask),
            source_is_premultiplied: flag(params.source_is_premultiplied),
            opacity: params.opacity.clamp(0.0, 1.0),
            nine_patch: flag(params.nine_patch.is_some()),
            nine_patch_origin_split: [layer_origin[0], layer_origin[1], split[0], split[1]],
            nine_patch_stretch_mask_split: [stretch[0], stretch[1], mask_split[0], mask_split[1]],
            nine_patch_mask_stretch_offset: [
                mask_stretch[0],
                mask_stretch[1],
                mask_offset[0],
                mask_offset[1],
            ],
            tint: nine_patch.tint,
            nine_patch_knockout_rect: [x, y, x + width, y + height],
            nine_patch_knockout_radii: knockout.radii,
        }
    }

    fn padded(self) -> TextureCompositeDrawUniform {
        TextureCompositeDrawUniform {
            params: self,
            _pad: [0.0; 36],
        }
    }
}

#[derive(Default, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct CompositeVertex {
    position: [f32; 2],
    source_uv: [f32; 2],
    mask_uv: [f32; 2],
    /// Clip-space w the position is lifted by, so a quad seen in perspective
    /// interpolates its texture coordinates perspective-correctly.
    clip_w: f32,
}

/// Where one composite's geometry and uniform sit in this frame's streams.
pub(crate) struct TextureCompositeDraw {
    pub(crate) base_vertex: i32,
    pub(crate) uniform_offset: u32,
}

/// Two triangles over a composite's four vertices, shared by every draw.
const QUAD_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];

struct TextureCompositeResources {
    resource_scope_id: u64,
    pipeline_no_depth: wgpu::RenderPipeline,
    pipeline_depth_no_stencil: wgpu::RenderPipeline,
    pipeline_stencil_test: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    linear_sampler: wgpu::Sampler,
    nearest_sampler: wgpu::Sampler,
    index_buffer: wgpu::Buffer,
    pipeline_format: wgpu::TextureFormat,
    pipeline_sample_count: u32,
    bind_groups: rustc_hash::FxHashMap<CompositeBindingKey, CachedCompositeBinding>,
    /// The uniform buffer every cached bind group binds. Replacing it drops
    /// them all.
    bound_uniform: Option<wgpu::Buffer>,
    frame_epoch: u64,
}

#[derive(Clone, PartialEq, Eq)]
struct CompositeBindingKey {
    source: wgpu::TextureView,
    mask: wgpu::TextureView,
    nearest: bool,
}

/// Looks a binding up by borrowed views, so a hit clones nothing.
trait CompositeBindingLookup {
    fn parts(&self) -> (&wgpu::TextureView, &wgpu::TextureView, bool);
}

impl CompositeBindingLookup for CompositeBindingKey {
    fn parts(&self) -> (&wgpu::TextureView, &wgpu::TextureView, bool) {
        (&self.source, &self.mask, self.nearest)
    }
}

impl CompositeBindingLookup for (&wgpu::TextureView, &wgpu::TextureView, bool) {
    fn parts(&self) -> (&wgpu::TextureView, &wgpu::TextureView, bool) {
        (self.0, self.1, self.2)
    }
}

impl Hash for CompositeBindingKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.parts().hash(state);
    }
}

impl Hash for dyn CompositeBindingLookup + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.parts().hash(state);
    }
}

impl PartialEq for dyn CompositeBindingLookup + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for dyn CompositeBindingLookup + '_ {}

impl<'a> Borrow<dyn CompositeBindingLookup + 'a> for CompositeBindingKey {
    fn borrow(&self) -> &(dyn CompositeBindingLookup + 'a) {
        self
    }
}

struct CachedCompositeBinding {
    group: wgpu::BindGroup,
    last_used_frame: u64,
}

const MAX_COMPOSITE_BIND_GROUP_UNUSED_FRAMES: u64 = 2;

impl TextureCompositeResources {
    /// The bind group sampling `source` and `mask` with this frame's uniform
    /// stream bound at a dynamic offset. Every composite seen in the last few
    /// frames keeps its bind group, however many there are.
    fn bind_group(
        &mut self,
        device: &wgpu::Device,
        source: &wgpu::TextureView,
        mask: &wgpu::TextureView,
        uniform: &wgpu::Buffer,
        nearest: bool,
    ) -> &wgpu::BindGroup {
        if self.bound_uniform.as_ref() != Some(uniform) {
            self.bind_groups.clear();
            self.bound_uniform = Some(uniform.clone());
        }
        let lookup = (source, mask, nearest);
        let frame_epoch = self.frame_epoch;
        if self
            .bind_groups
            .contains_key(&lookup as &dyn CompositeBindingLookup)
        {
            let entry = self
                .bind_groups
                .get_mut(&lookup as &dyn CompositeBindingLookup)
                .expect("binding was just found");
            entry.last_used_frame = frame_epoch;
            return &entry.group;
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("TextureComposite Bind Group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(mask),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(if nearest {
                        &self.nearest_sampler
                    } else {
                        &self.linear_sampler
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: uniform,
                        offset: 0,
                        size: wgpu::BufferSize::new(TEXTURE_COMPOSITE_UNIFORM_BINDING_SIZE),
                    }),
                },
            ],
        });
        crate::ui::work_profile::count(|p| p.composite_bind_group_creations += 1);
        &self
            .bind_groups
            .entry(CompositeBindingKey {
                source: source.clone(),
                mask: mask.clone(),
                nearest,
            })
            .or_insert(CachedCompositeBinding {
                group,
                last_used_frame: frame_epoch,
            })
            .group
    }

    fn begin_frame(&mut self) {
        self.frame_epoch = self.frame_epoch.wrapping_add(1);
        self.bind_groups.retain(|_, entry| {
            self.frame_epoch.wrapping_sub(entry.last_used_frame)
                <= MAX_COMPOSITE_BIND_GROUP_UNUSED_FRAMES
        });
    }
}

/// The run's target as every composite's prepare needs it.
struct PreparedCompositeTarget {
    meta: ResolvedTextureRef,
    scale: f32,
    format: wgpu::TextureFormat,
    sample_count: u32,
}

/// Outcome of preparing one composite for the current frame.
enum PreparedComposite {
    /// The target has no pixels: nothing is drawn.
    Empty,
    Draw(PreparedCompositeDraw),
}

/// What recording one composite needs: its views as `prepare` acquired
/// them, its dynamic state and its place in the frame's streams.
struct PreparedCompositeDraw {
    /// `None` when the source is sampled, or was not acquired at preparation.
    source_view: Option<wgpu::TextureView>,
    mask_view: Option<wgpu::TextureView>,
    pixel_preserving: bool,
    pipeline: CompositePipeline,
    /// Target-physical scissor `[x, y, width, height]`.
    scissor: [u32; 4],
    stencil_reference: u32,
    draw: TextureCompositeDraw,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompositePipeline {
    NoDepth,
    DepthNoStencil,
    StencilTest,
}

impl CompositePipeline {
    fn select(resources: &TextureCompositeResources, pipeline: Self) -> &wgpu::RenderPipeline {
        match pipeline {
            Self::NoDepth => &resources.pipeline_no_depth,
            Self::DepthNoStencil => &resources.pipeline_depth_no_stencil,
            Self::StencilTest => &resources.pipeline_stencil_test,
        }
    }
}

impl TextureCompositePass {
    pub fn new(
        params: TextureCompositeParams,
        input: TextureCompositeInput,
        output: TextureCompositeOutput,
    ) -> Self {
        Self {
            params,
            input,
            output,
        }
    }

    #[cfg(test)]
    pub(crate) fn test_snapshot(&self) -> TextureCompositePassTestSnapshot {
        TextureCompositePassTestSnapshot {
            bounds_bits: self.params.bounds.map(f32::to_bits),
            quad_position_bits: self
                .params
                .quad_positions
                .map(|quad| quad.map(|point| point.map(f32::to_bits))),
            uv_bounds_bits: self.params.uv_bounds.map(|bounds| bounds.map(f32::to_bits)),
            mask_uv_bounds_bits: self
                .params
                .mask_uv_bounds
                .map(|bounds| bounds.map(f32::to_bits)),
            use_mask: self.params.use_mask,
            source_is_premultiplied: self.params.source_is_premultiplied,
            opacity_bits: self.params.opacity.to_bits(),
            nine_patch_tint_bits: self
                .params
                .nine_patch
                .map(|nine_patch| nine_patch.tint.map(f32::to_bits)),
            explicit_scissor_rect: self.params.scissor_rect,
            effective_scissor_rect: intersect_scissor_rects(
                self.input.pass_context.logical_scissor_rect(),
                self.params.scissor_rect,
            ),
            source_handle: self.input.source.handle(),
            sampled_source: self.input.sampled_source.as_ref().map(|upload| {
                SampledTextureUploadTestSnapshot {
                    id: upload.id,
                    generation: upload.generation,
                    width: upload.width,
                    height: upload.height,
                    format: upload.format,
                    alpha_mode: upload.alpha_mode,
                    pixels: upload.pixels.clone(),
                    sampling: upload.sampling,
                }
            }),
            mask_handle: self.input.mask.handle(),
            pass_context: self.input.pass_context,
            output_target: self.output.render_target.handle(),
        }
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SampledTextureUploadTestSnapshot {
    pub(crate) id: crate::view::sampled_texture::SampledTextureId,
    pub(crate) generation: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) alpha_mode: crate::view::sampled_texture::SampledTextureAlphaMode,
    pub(crate) pixels: std::sync::Arc<[u8]>,
    pub(crate) sampling: ImageSampling,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextureCompositePassTestSnapshot {
    pub(crate) bounds_bits: [u32; 4],
    pub(crate) quad_position_bits: Option<[[u32; 2]; 4]>,
    pub(crate) uv_bounds_bits: Option<[u32; 4]>,
    pub(crate) mask_uv_bounds_bits: Option<[u32; 4]>,
    pub(crate) use_mask: bool,
    pub(crate) source_is_premultiplied: bool,
    pub(crate) opacity_bits: u32,
    pub(crate) nine_patch_tint_bits: Option<[u32; 4]>,
    pub(crate) explicit_scissor_rect: Option<[u32; 4]>,
    pub(crate) effective_scissor_rect: Option<[u32; 4]>,
    pub(crate) source_handle: Option<crate::view::frame_graph::texture_resource::TextureHandle>,
    pub(crate) sampled_source: Option<SampledTextureUploadTestSnapshot>,
    pub(crate) mask_handle: Option<crate::view::frame_graph::texture_resource::TextureHandle>,
    pub(crate) pass_context: RenderPassContext,
    pub(crate) output_target: Option<crate::view::frame_graph::texture_resource::TextureHandle>,
}

#[cfg(test)]
impl TextureCompositeRunPass {
    pub(crate) fn test_snapshots(
        &self,
    ) -> impl Iterator<Item = TextureCompositePassTestSnapshot> + '_ {
        self.composites
            .iter()
            .map(TextureCompositePass::test_snapshot)
    }
}

impl TextureCompositeRunPass {
    /// A run that starts with `composite`.
    pub fn new(composite: TextureCompositePass) -> Self {
        Self {
            uses_depth_stencil: composite.input.pass_context.uses_depth_stencil,
            output: composite.output.render_target,
            composites: vec![composite],
            target: None,
            prepared: Vec::new(),
        }
    }

    /// Appends `composite` when it declares exactly what this run declares:
    /// the same target and depth/stencil use.
    pub(crate) fn try_push(
        &mut self,
        composite: TextureCompositePass,
    ) -> Result<(), TextureCompositePass> {
        if self.uses_depth_stencil != composite.input.pass_context.uses_depth_stencil
            || self.output.handle() != composite.output.render_target.handle()
        {
            return Err(composite);
        }
        self.composites.push(composite);
        Ok(())
    }
}

impl GraphicsPass for TextureCompositeRunPass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        builder.set_graphics_merge_policy(GraphicsPassMergePolicy::Mergeable);
        // Premultiplied source-over keeps alpha at 1.0 on an opaque target.
        builder.set_color_alpha_effect(crate::view::frame_graph::ColorAlphaEffect::PreservesOpaque);
        for composite in &mut self.composites {
            if let Some(handle) = composite.input.source.handle() {
                let source: OutSlot<TextureResource, TextureCompositeSourceTag> =
                    OutSlot::with_handle(handle);
                builder.read_texture(&mut composite.input.source, &source);
            }
            if let Some(handle) = composite.input.mask.handle() {
                let mask: OutSlot<TextureResource, TextureCompositeMaskTag> =
                    OutSlot::with_handle(handle);
                builder.read_texture(&mut composite.input.mask, &mask);
            }
        }
        if builder.texture_target(&self.output).is_some() {
            builder.write_color(&self.output, GraphicsColorAttachmentOps::load());
        } else {
            builder.write_surface_color(GraphicsColorAttachmentOps::load());
        }
        if self.uses_depth_stencil {
            builder.read_output_depth();
            builder.read_output_stencil();
        }
    }

    /// Resolves the target once for the whole run, then each composite in
    /// order, staging its geometry and uniform in the frame's streams.
    fn prepare(&mut self, ctx: &mut PrepareContext<'_, '_>) {
        self.prepared.clear();
        let handle = self.output.handle();
        let surface_size = ctx.viewport.surface_size();
        let target = PreparedCompositeTarget {
            meta: resolve_texture_ref(handle, ctx, surface_size, None),
            scale: render_target_raster_scale(ctx, handle)
                .unwrap_or_else(|| ctx.viewport.scale_factor()),
            format: ctx.viewport.offscreen_format(),
            sample_count: handle
                .and_then(|handle| render_target_sample_count(ctx, handle))
                .unwrap_or_else(|| ctx.viewport.msaa_sample_count()),
        };
        self.prepared.reserve(self.composites.len());
        for composite in &self.composites {
            let prepared = composite.prepare(ctx, &target, surface_size);
            self.prepared.push(prepared);
        }
        self.target = Some(target);
    }

    /// Records each prepared composite: a bind group and one draw, with the
    /// pipeline, scissor and stencil reference set only when they change. A
    /// composite that was never prepared, or whose textures cannot be bound,
    /// fails the frame and ends the run, as it ended the group when it was a
    /// pass of its own.
    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        let Some(target) = self.target.as_ref() else {
            ctx.mark_execution_failed();
            return;
        };
        if self.prepared.len() != self.composites.len() {
            ctx.mark_execution_failed();
            return;
        }
        if self
            .prepared
            .iter()
            .all(|prepared| matches!(prepared, Some(PreparedComposite::Empty)))
        {
            return;
        }
        let Some(device) = ctx.viewport().device().cloned() else {
            ctx.mark_execution_failed();
            return;
        };
        let Some((vertex_buffer, uniform_buffer)) = ctx.viewport().texture_composite_buffers()
        else {
            ctx.mark_execution_failed();
            return;
        };
        let resource_scope_id = ctx.viewport().render_resource_scope_id();
        let format = target.format;
        let sample_count = target.sample_count;
        with_texture_composite_resources_cache(|cache| {
            let cache_key =
                texture_composite_resources_key(resource_scope_id, format, sample_count);
            let resources = cache.get_or_insert_with(cache_key, || {
                create_resources(&device, resource_scope_id, format, sample_count)
            });
            if !texture_composite_resources_match(
                resources,
                resource_scope_id,
                format,
                sample_count,
            ) {
                *resources = create_resources(&device, resource_scope_id, format, sample_count);
            }
            ctx.set_vertex_buffer(0, vertex_buffer.slice(..));
            ctx.set_index_buffer(resources.index_buffer.slice(..), wgpu::IndexFormat::Uint16);
            let mut pipeline: Option<CompositePipeline> = None;
            let mut scissor: Option<[u32; 4]> = None;
            let mut stencil_reference: Option<u32> = None;
            for (composite, prepared) in self.composites.iter().zip(&self.prepared) {
                let prepared = match prepared {
                    Some(PreparedComposite::Draw(prepared)) => prepared,
                    Some(PreparedComposite::Empty) => continue,
                    None => {
                        ctx.mark_execution_failed();
                        return;
                    }
                };
                let owned_source;
                let source_view = match (
                    prepared.source_view.as_ref(),
                    composite.input.source.handle(),
                ) {
                    (Some(view), _) => view,
                    (None, Some(handle)) => {
                        let Some(view) = render_target_view(ctx.frame_resources(), handle) else {
                            ctx.mark_execution_failed();
                            return;
                        };
                        owned_source = view;
                        &owned_source
                    }
                    (None, None) => {
                        let Some(sampled_source) = composite.input.sampled_source.as_ref() else {
                            ctx.mark_execution_failed();
                            return;
                        };
                        if !ctx.viewport().ensure_sampled_texture(sampled_source) {
                            ctx.mark_execution_failed();
                            return;
                        }
                        let Some(view) = ctx.viewport().sampled_texture_view(sampled_source.id)
                        else {
                            ctx.mark_execution_failed();
                            return;
                        };
                        owned_source = view;
                        &owned_source
                    }
                };
                let owned_mask;
                let mask_view = match (composite.params.use_mask, composite.input.mask.handle()) {
                    (true, None) => {
                        ctx.mark_execution_failed();
                        return;
                    }
                    (use_mask, Some(handle)) => match prepared.mask_view.as_ref() {
                        Some(view) => Some(view),
                        None => match render_target_view(ctx.frame_resources(), handle) {
                            Some(view) => {
                                owned_mask = view;
                                Some(&owned_mask)
                            }
                            None if use_mask => {
                                ctx.mark_execution_failed();
                                return;
                            }
                            None => None,
                        },
                    },
                    (false, None) => None,
                };
                let nearest = match composite
                    .input
                    .sampled_source
                    .as_ref()
                    .map(|source| source.sampling)
                {
                    Some(ImageSampling::Nearest) => true,
                    None => prepared.pixel_preserving,
                    _ => false,
                };
                if pipeline != Some(prepared.pipeline) {
                    ctx.set_pipeline(CompositePipeline::select(resources, prepared.pipeline));
                    pipeline = Some(prepared.pipeline);
                }
                if scissor != Some(prepared.scissor) {
                    let [x, y, width, height] = prepared.scissor;
                    ctx.set_scissor_rect(x, y, width, height);
                    scissor = Some(prepared.scissor);
                }
                if stencil_reference != Some(prepared.stencil_reference) {
                    ctx.set_stencil_reference(prepared.stencil_reference);
                    stencil_reference = Some(prepared.stencil_reference);
                }
                let bind_group = resources.bind_group(
                    &device,
                    source_view,
                    mask_view.unwrap_or(source_view),
                    &uniform_buffer,
                    nearest,
                );
                ctx.set_bind_group(0, bind_group, &[prepared.draw.uniform_offset]);
                ctx.draw_indexed(
                    0..QUAD_INDICES.len() as u32,
                    prepared.draw.base_vertex,
                    0..1,
                );
            }
        });
    }

    fn name(&self) -> &'static str {
        "TextureCompositeRunPass"
    }
}

impl TextureCompositePass {
    /// Resolves this composite against the run's target and stages its quad
    /// and uniform in the frame's streams. `None` when they cannot be staged.
    fn prepare(
        &self,
        ctx: &mut PrepareContext<'_, '_>,
        target: &PreparedCompositeTarget,
        surface_size: (u32, u32),
    ) -> Option<PreparedComposite> {
        let (target_w, target_h) = target.meta.physical_size;
        if target_w == 0 || target_h == 0 {
            return Some(PreparedComposite::Empty);
        }
        let sampled_extent = self
            .input
            .sampled_source
            .as_ref()
            .map(SampledTextureUpload::extent);
        let source_handle = self.input.source.handle();
        let (source_meta, source_view) = match source_handle {
            Some(handle) => resolve_texture_ref_with_view(handle, ctx, surface_size),
            None => (
                resolve_texture_ref(None, ctx, surface_size, sampled_extent),
                None,
            ),
        };
        let mask_handle = self.input.mask.handle();
        let (mask_meta, mask_view) = match mask_handle {
            Some(handle) => resolve_texture_ref_with_view(handle, ctx, source_meta.physical_size),
            None => (
                resolve_texture_ref(None, ctx, source_meta.physical_size, None),
                None,
            ),
        };
        let mask_meta = mask_meta
            .with_fallback_origin(source_meta.global_origin)
            .with_fallback_logical_origin(source_meta.logical_origin);
        // A source rastered at its own resolution maps its logical bounds to
        // texels at that scale; the target's scale is the destination's.
        let source_scale = render_target_raster_scale(ctx, source_handle).unwrap_or(target.scale);
        let mask_scale = render_target_raster_scale(ctx, mask_handle).unwrap_or(source_scale);
        let resolved = resolve_composite_geometry(
            &self.params,
            &target.meta,
            target.scale,
            source_meta,
            source_scale,
            sampled_extent.is_some(),
            mask_meta,
            mask_scale,
        );
        let uniform = TextureCompositeUniform::new(&self.params, resolved.layer_origin);
        let draw = ctx
            .viewport
            .push_texture_composite_draw(&resolved.vertices, uniform.padded())?;
        let scissor = resolve_graphics_pass_scissor_to_target_physical(
            target.scale,
            self.input.pass_context.scissor_rect,
            self.params.scissor_rect,
            target.meta.global_origin,
            (target_w, target_h),
        )
        .unwrap_or([0, 0, target_w, target_h]);
        let pipeline = match (
            self.input.pass_context.uses_depth_stencil,
            self.input.pass_context.stencil_clip_id.is_some(),
        ) {
            (true, true) => CompositePipeline::StencilTest,
            (true, false) => CompositePipeline::DepthNoStencil,
            (false, _) => CompositePipeline::NoDepth,
        };
        Some(PreparedComposite::Draw(PreparedCompositeDraw {
            source_view,
            mask_view,
            pixel_preserving: resolved.pixel_preserving,
            pipeline,
            scissor,
            stencil_reference: self.input.pass_context.stencil_clip_id.map_or(0, u32::from),
            draw,
        }))
    }
}

struct ResolvedCompositeGeometry {
    pixel_preserving: bool,
    /// Destination top-left of `bounds`, in target pixels.
    layer_origin: [f32; 2],
    vertices: [CompositeVertex; 4],
}

#[allow(clippy::too_many_arguments)]
fn resolve_composite_geometry(
    params: &TextureCompositeParams,
    target_meta: &ResolvedTextureRef,
    scale: f32,
    source_meta: ResolvedTextureRef,
    source_scale: f32,
    sampled: bool,
    mask_meta: ResolvedTextureRef,
    mask_scale: f32,
) -> ResolvedCompositeGeometry {
    let (target_w, target_h) = target_meta.physical_size;
    let bounds = resolve_bounds(
        params.bounds,
        scale,
        target_w as f32,
        target_h as f32,
        target_meta.global_origin_f32(),
        target_meta.logical_origin_f32(),
    );
    let source_uv_bounds = resolve_uv_bounds(
        params.uv_bounds,
        if sampled { 1.0 } else { source_scale },
        source_meta.physical_size.0 as f32,
        source_meta.physical_size.1 as f32,
        source_meta.global_origin_f32(),
        source_meta.logical_origin_f32(),
    );
    let mask_uv_bounds = resolve_uv_bounds(
        params.mask_uv_bounds.or(params.uv_bounds),
        mask_scale,
        mask_meta.physical_size.0 as f32,
        mask_meta.physical_size.1 as f32,
        mask_meta.global_origin_f32(),
        mask_meta.logical_origin_f32(),
    );
    let (vertices, _) = texture_composite_geometry(
        params.quad_positions,
        bounds,
        scale,
        target_w as f32,
        target_h as f32,
        target_meta.global_origin_f32(),
        target_meta.logical_origin_f32(),
        source_uv_bounds,
        mask_uv_bounds,
    );
    ResolvedCompositeGeometry {
        pixel_preserving: render_target_pixel_preserving(
            params,
            bounds,
            source_meta.physical_size,
            scale,
            source_scale,
        ),
        layer_origin: [bounds[0], bounds[1]],
        vertices,
    }
}

// A translated raster with one source texel per destination device pixel must
// retain its discrete paint coverage. Linear sampling would introduce a second
// antialiasing step at fractional placement (e.g. mixing a hard color boundary).
// Decide from geometry, independently of the property family that produced it.
// Scaling, skew, rotation, reflection and unproven mask mappings keep linear
// filtering. Exact equality is deliberate: no epsilon may silently classify an
// actual resampling operation as a pixel-preserving copy. Explicit image filters
// take precedence at the call site. The immediate API has no source extent and
// therefore cannot establish this proof; it retains its existing linear filter.
fn render_target_pixel_preserving(
    params: &TextureCompositeParams,
    physical_bounds: [f32; 4],
    source_size: (u32, u32),
    scale: f32,
    source_scale: f32,
) -> bool {
    if params.use_mask
        || !scale.is_finite()
        || scale <= 0.0
        || !source_scale.is_finite()
        || source_scale <= 0.0
        || !physical_bounds.iter().all(|v| v.is_finite())
        || params
            .uv_bounds
            .is_some_and(|uv| !uv.iter().all(|v| v.is_finite()))
    {
        return false;
    }
    let source_span = params
        .uv_bounds
        .map_or([source_size.0 as f32, source_size.1 as f32], |uv| {
            [uv[2] * source_scale, uv[3] * source_scale]
        });
    if !source_span.iter().all(|v| v.is_finite() && *v > 0.0) {
        return false;
    }
    if let Some(q) = params.quad_positions {
        // Quad order: bottom-left, bottom-right, top-right, top-left.
        q.iter().flatten().all(|v| v.is_finite())
            && q[0][0] == q[3][0]
            && q[1][0] == q[2][0]
            && q[0][1] == q[1][1]
            && q[2][1] == q[3][1]
            && (q[1][0] - q[0][0]) * scale == source_span[0]
            && (q[0][1] - q[3][1]) * scale == source_span[1]
    } else {
        [physical_bounds[2], physical_bounds[3]] == source_span
    }
}

#[cfg(test)]
mod sampling_tests;

#[allow(clippy::too_many_arguments)]
#[allow(dead_code)]
pub(crate) fn composite_immediate(
    ctx: &mut GraphicsRecordContext<'_, '_>,
    source_view: &wgpu::TextureView,
    mask_view: Option<&wgpu::TextureView>,
    offscreen_view: Option<&wgpu::TextureView>,
    offscreen_msaa_view: Option<&wgpu::TextureView>,
    target_size: (u32, u32),
    bounds: [f32; 4],
    scissor_rect_physical: Option<[u32; 4]>,
    use_mask: bool,
    opacity: f32,
) {
    let Some(device) = ctx.viewport.device().cloned() else {
        return;
    };
    let format = ctx.viewport.offscreen_format();
    let resource_scope_id = ctx.viewport.render_resource_scope_id();
    let sample_count = if offscreen_msaa_view.is_some() {
        ctx.viewport.msaa_sample_count()
    } else {
        1
    };
    with_texture_composite_resources_cache(|cache| {
        let cache_key = texture_composite_resources_key(resource_scope_id, format, sample_count);
        let resources = cache.get_or_insert_with(cache_key, || {
            create_resources(&device, resource_scope_id, format, sample_count)
        });
        if !texture_composite_resources_match(resources, resource_scope_id, format, sample_count) {
            *resources = create_resources(&device, resource_scope_id, format, sample_count);
        }

        let uniform = TextureCompositeUniform::new(
            &TextureCompositeParams {
                use_mask,
                opacity,
                ..Default::default()
            },
            [0.0, 0.0],
        );
        let uniform_buffer = super::create_transient_buffer(
            &device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("TextureComposite Immediate Uniform"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let (vertices, indices) = quad_for_bounds(
            bounds,
            target_size.0 as f32,
            target_size.1 as f32,
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
        );
        let vertex_buffer = super::create_transient_buffer(
            &device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("TextureComposite Immediate Vertex"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            },
        );
        let index_buffer = super::create_transient_buffer(
            &device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("TextureComposite Immediate Index"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            },
        );
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("TextureComposite Immediate Bind Group"),
            layout: &resources.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(mask_view.unwrap_or(source_view)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&resources.linear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &uniform_buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(TEXTURE_COMPOSITE_UNIFORM_BINDING_SIZE),
                    }),
                },
            ],
        });

        let msaa_enabled = sample_count > 1;
        if offscreen_view.is_none() && !ctx.viewport.acquire_frame_surface() {
            return;
        }
        let Some(parts) = ctx.viewport.frame_parts() else {
            return;
        };
        let surface_resolve = if msaa_enabled {
            parts.resolve_view
        } else {
            None
        };
        let (color_view, resolve_target) = match (offscreen_view, offscreen_msaa_view) {
            (Some(resolve_view), Some(msaa_view)) => (msaa_view, Some(resolve_view)),
            (Some(resolve_view), None) => (resolve_view, None),
            (None, _) => {
                let Some(view) = parts.view else {
                    return;
                };
                (view, surface_resolve)
            }
        };
        let mut pass = parts
            .encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("TextureComposite Immediate"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                    resolve_target,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
        encode_raw_pass(
            &mut pass,
            &resources.pipeline_no_depth,
            &bind_group,
            &vertex_buffer,
            &index_buffer,
            target_size,
            scissor_rect_physical,
            None,
        );
    });
}

fn encode_raw_pass(
    pass: &mut wgpu::RenderPass<'_>,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
    vertex_buffer: &wgpu::Buffer,
    index_buffer: &wgpu::Buffer,
    target_size: (u32, u32),
    scissor_rect_physical: Option<[u32; 4]>,
    stencil_clip_id: Option<u8>,
) {
    if let Some([x, y, w, h]) = scissor_rect_physical {
        pass.set_scissor_rect(x, y, w, h);
    } else {
        pass.set_scissor_rect(0, 0, target_size.0, target_size.1);
    }
    if let Some(clip_id) = stencil_clip_id {
        pass.set_stencil_reference(clip_id as u32);
    } else {
        pass.set_stencil_reference(0);
    }
    pass.set_pipeline(pipeline);
    // The one uniform sits at the start of its buffer.
    pass.set_bind_group(0, bind_group, &[0]);
    pass.set_vertex_buffer(0, vertex_buffer.slice(..));
    pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint16);
    pass.draw_indexed(0..6, 0, 0..1);
}

fn create_resources(
    device: &wgpu::Device,
    resource_scope_id: u64,
    format: wgpu::TextureFormat,
    sample_count: u32,
) -> TextureCompositeResources {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("TextureComposite Shader"),
        source: wgpu::ShaderSource::Wgsl(
            include_str!("../../shader/texture_composite.wgsl").into(),
        ),
    });

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("TextureComposite Bind Group Layout"),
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
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(TEXTURE_COMPOSITE_UNIFORM_BINDING_SIZE),
                },
                count: None,
            },
        ],
    });

    let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("TextureComposite Linear Sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    });
    let nearest_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("TextureComposite Nearest Sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("TextureComposite Pipeline Layout"),
        bind_group_layouts: &[Some(&bind_group_layout)],
        immediate_size: 0,
    });

    let pipeline_no_depth = create_pipeline(
        device,
        &pipeline_layout,
        &shader,
        format,
        sample_count,
        TextureCompositeDepthMode::None,
    );
    let pipeline_depth_no_stencil = create_pipeline(
        device,
        &pipeline_layout,
        &shader,
        format,
        sample_count,
        TextureCompositeDepthMode::DepthNoStencil,
    );
    let pipeline_stencil_test = create_pipeline(
        device,
        &pipeline_layout,
        &shader,
        format,
        sample_count,
        TextureCompositeDepthMode::DepthStencilTest,
    );

    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("TextureComposite Quad Index Buffer"),
        contents: bytemuck::cast_slice(&QUAD_INDICES),
        usage: wgpu::BufferUsages::INDEX,
    });

    TextureCompositeResources {
        resource_scope_id,
        pipeline_no_depth,
        pipeline_depth_no_stencil,
        pipeline_stencil_test,
        bind_group_layout,
        linear_sampler,
        nearest_sampler,
        index_buffer,
        pipeline_format: format,
        pipeline_sample_count: sample_count,
        bind_groups: rustc_hash::FxHashMap::default(),
        bound_uniform: None,
        frame_epoch: 0,
    }
}

#[derive(Clone, Copy)]
enum TextureCompositeDepthMode {
    None,
    DepthNoStencil,
    DepthStencilTest,
}

fn create_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    sample_count: u32,
    depth_mode: TextureCompositeDepthMode,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("TextureComposite Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<CompositeVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x2,
                        offset: 0,
                        shader_location: 0,
                    },
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x2,
                        offset: std::mem::size_of::<[f32; 2]>() as u64,
                        shader_location: 1,
                    },
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x2,
                        offset: (std::mem::size_of::<[f32; 2]>() * 2) as u64,
                        shader_location: 2,
                    },
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32,
                        offset: (std::mem::size_of::<[f32; 2]>() * 3) as u64,
                        shader_location: 3,
                    },
                ],
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: texture_composite_depth_stencil_state(depth_mode),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}

fn texture_composite_depth_stencil_state(
    mode: TextureCompositeDepthMode,
) -> Option<wgpu::DepthStencilState> {
    match mode {
        TextureCompositeDepthMode::None => None,
        TextureCompositeDepthMode::DepthNoStencil => Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24PlusStencil8,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        TextureCompositeDepthMode::DepthStencilTest => Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24PlusStencil8,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState {
                front: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::Keep,
                },
                back: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::Keep,
                },
                read_mask: 0xFF,
                write_mask: 0x00,
            },
            bias: wgpu::DepthBiasState::default(),
        }),
    }
}

fn quad_for_bounds(
    bounds: [f32; 4],
    target_w: f32,
    target_h: f32,
    source_uv_bounds: [f32; 4],
    mask_uv_bounds: [f32; 4],
) -> ([CompositeVertex; 4], [u16; 6]) {
    let x = bounds[0];
    let y = bounds[1];
    let w = bounds[2].max(0.0);
    let h = bounds[3].max(0.0);
    let source_uv_left = source_uv_bounds[0];
    let source_uv_top = source_uv_bounds[1];
    let source_uv_right = source_uv_bounds[0] + source_uv_bounds[2].max(0.0);
    let source_uv_bottom = source_uv_bounds[1] + source_uv_bounds[3].max(0.0);
    let mask_uv_left = mask_uv_bounds[0];
    let mask_uv_top = mask_uv_bounds[1];
    let mask_uv_right = mask_uv_bounds[0] + mask_uv_bounds[2].max(0.0);
    let mask_uv_bottom = mask_uv_bounds[1] + mask_uv_bounds[3].max(0.0);
    let left = (x / target_w) * 2.0 - 1.0;
    let right = ((x + w) / target_w) * 2.0 - 1.0;
    let top = 1.0 - (y / target_h) * 2.0;
    let bottom = 1.0 - ((y + h) / target_h) * 2.0;
    (
        [
            CompositeVertex {
                position: [left, bottom],
                source_uv: [source_uv_left, source_uv_bottom],
                mask_uv: [mask_uv_left, mask_uv_bottom],
                clip_w: 1.0,
            },
            CompositeVertex {
                position: [right, bottom],
                source_uv: [source_uv_right, source_uv_bottom],
                mask_uv: [mask_uv_right, mask_uv_bottom],
                clip_w: 1.0,
            },
            CompositeVertex {
                position: [right, top],
                source_uv: [source_uv_right, source_uv_top],
                mask_uv: [mask_uv_right, mask_uv_top],
                clip_w: 1.0,
            },
            CompositeVertex {
                position: [left, top],
                source_uv: [source_uv_left, source_uv_top],
                mask_uv: [mask_uv_left, mask_uv_top],
                clip_w: 1.0,
            },
        ],
        QUAD_INDICES,
    )
}

fn resolve_quad_positions(
    quad_positions: [[f32; 2]; 4],
    scale: f32,
    target_origin: [f32; 2],
    target_logical_origin: [f32; 2],
) -> [[f32; 2]; 4] {
    quad_positions.map(|point| {
        [
            point[0] * scale - target_origin[0] + target_logical_origin[0],
            point[1] * scale - target_origin[1] + target_logical_origin[1],
        ]
    })
}

fn quad_for_positions(
    positions: [[f32; 2]; 4],
    target_w: f32,
    target_h: f32,
    source_uv_bounds: [f32; 4],
    mask_uv_bounds: [f32; 4],
) -> ([CompositeVertex; 4], [u16; 6]) {
    let source_uv_left = source_uv_bounds[0];
    let source_uv_top = source_uv_bounds[1];
    let source_uv_right = source_uv_bounds[0] + source_uv_bounds[2].max(0.0);
    let source_uv_bottom = source_uv_bounds[1] + source_uv_bounds[3].max(0.0);
    let mask_uv_left = mask_uv_bounds[0];
    let mask_uv_top = mask_uv_bounds[1];
    let mask_uv_right = mask_uv_bounds[0] + mask_uv_bounds[2].max(0.0);
    let mask_uv_bottom = mask_uv_bounds[1] + mask_uv_bounds[3].max(0.0);
    let clip_w = perspective_clip_w(positions);
    (
        [
            CompositeVertex {
                position: [
                    (positions[0][0] / target_w) * 2.0 - 1.0,
                    1.0 - (positions[0][1] / target_h) * 2.0,
                ],
                source_uv: [source_uv_left, source_uv_bottom],
                mask_uv: [mask_uv_left, mask_uv_bottom],
                clip_w: clip_w[0],
            },
            CompositeVertex {
                position: [
                    (positions[1][0] / target_w) * 2.0 - 1.0,
                    1.0 - (positions[1][1] / target_h) * 2.0,
                ],
                source_uv: [source_uv_right, source_uv_bottom],
                mask_uv: [mask_uv_right, mask_uv_bottom],
                clip_w: clip_w[1],
            },
            CompositeVertex {
                position: [
                    (positions[2][0] / target_w) * 2.0 - 1.0,
                    1.0 - (positions[2][1] / target_h) * 2.0,
                ],
                source_uv: [source_uv_right, source_uv_top],
                mask_uv: [mask_uv_right, mask_uv_top],
                clip_w: clip_w[2],
            },
            CompositeVertex {
                position: [
                    (positions[3][0] / target_w) * 2.0 - 1.0,
                    1.0 - (positions[3][1] / target_h) * 2.0,
                ],
                source_uv: [source_uv_left, source_uv_top],
                mask_uv: [mask_uv_left, mask_uv_top],
                clip_w: clip_w[3],
            },
        ],
        QUAD_INDICES,
    )
}

/// Clip-space w for a quad's corners, in order around it, that makes the
/// rasterizer interpolate perspective-correctly. A rectangle seen in
/// perspective projects to a quad whose diagonals cross at the image of its
/// center, `t` of the way along p0-p2 and `s` along p1-p3; each corner's w is
/// proportional to its far share of its diagonal. A parallelogram's diagonals
/// bisect each other, so it keeps w = 1 and interpolates affinely as before.
fn perspective_clip_w(p: [[f32; 2]; 4]) -> [f32; 4] {
    let d02 = [p[2][0] - p[0][0], p[2][1] - p[0][1]];
    let d13 = [p[3][0] - p[1][0], p[3][1] - p[1][1]];
    let r = [p[1][0] - p[0][0], p[1][1] - p[0][1]];
    let denom = d02[0] * d13[1] - d02[1] * d13[0];
    let t = (r[0] * d13[1] - r[1] * d13[0]) / denom;
    let s = (r[0] * d02[1] - r[1] * d02[0]) / denom;
    // A degenerate or non-convex quad is no rectangle in perspective.
    if !(t > 0.0 && t < 1.0 && s > 0.0 && s < 1.0)
        || ((t - 0.5).abs() <= 1e-5 && (s - 0.5).abs() <= 1e-5)
    {
        return [1.0; 4];
    }
    [1.0 - t, 1.0 - s, t, s]
}

fn texture_composite_geometry(
    quad_positions: Option<[[f32; 2]; 4]>,
    bounds: [f32; 4],
    scale: f32,
    target_w: f32,
    target_h: f32,
    target_origin: [f32; 2],
    target_logical_origin: [f32; 2],
    source_uv_bounds: [f32; 4],
    mask_uv_bounds: [f32; 4],
) -> ([CompositeVertex; 4], [u16; 6]) {
    if let Some(quad_positions) = quad_positions {
        quad_for_positions(
            resolve_quad_positions(quad_positions, scale, target_origin, target_logical_origin),
            target_w,
            target_h,
            source_uv_bounds,
            mask_uv_bounds,
        )
    } else {
        quad_for_bounds(bounds, target_w, target_h, source_uv_bounds, mask_uv_bounds)
    }
}

fn resolve_bounds(
    bounds: [f32; 4],
    scale: f32,
    target_w: f32,
    target_h: f32,
    target_origin: [f32; 2],
    target_logical_origin: [f32; 2],
) -> [f32; 4] {
    let scaled = [
        bounds[0] * scale - target_origin[0] + target_logical_origin[0],
        bounds[1] * scale - target_origin[1] + target_logical_origin[1],
        bounds[2] * scale,
        bounds[3] * scale,
    ];
    if scaled[2] <= 0.0 || scaled[3] <= 0.0 {
        [0.0, 0.0, target_w, target_h]
    } else {
        scaled
    }
}

fn resolve_uv_bounds(
    uv_bounds: Option<[f32; 4]>,
    scale: f32,
    source_w: f32,
    source_h: f32,
    source_origin: [f32; 2],
    source_logical_origin: [f32; 2],
) -> [f32; 4] {
    let Some(bounds) = uv_bounds else {
        return [0.0, 0.0, 1.0, 1.0];
    };
    if source_w <= 0.0 || source_h <= 0.0 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    let scaled = [
        bounds[0] * scale - source_origin[0] + source_logical_origin[0],
        bounds[1] * scale - source_origin[1] + source_logical_origin[1],
        bounds[2] * scale,
        bounds[3] * scale,
    ];
    [
        scaled[0] / source_w,
        scaled[1] / source_h,
        scaled[2] / source_w,
        scaled[3] / source_h,
    ]
}

crate::static_resource_cache! {
    fn with_texture_composite_resources_cache -> ResourceCache<TextureCompositeResources>
        = stats("texture_composite_pipeline")
}

fn texture_composite_resources_key(
    resource_scope_id: u64,
    format: wgpu::TextureFormat,
    sample_count: u32,
) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    resource_scope_id.hash(&mut hasher);
    format.hash(&mut hasher);
    sample_count.hash(&mut hasher);
    hasher.finish()
}

fn texture_composite_resources_match(
    resources: &TextureCompositeResources,
    resource_scope_id: u64,
    format: wgpu::TextureFormat,
    sample_count: u32,
) -> bool {
    texture_composite_resource_descriptor_matches(
        resources.resource_scope_id,
        resources.pipeline_format,
        resources.pipeline_sample_count,
        resource_scope_id,
        format,
        sample_count,
    )
}

fn texture_composite_resource_descriptor_matches(
    stored_scope_id: u64,
    stored_format: wgpu::TextureFormat,
    stored_sample_count: u32,
    requested_scope_id: u64,
    requested_format: wgpu::TextureFormat,
    requested_sample_count: u32,
) -> bool {
    stored_scope_id == requested_scope_id
        && stored_format == requested_format
        && stored_sample_count == requested_sample_count
}

pub(crate) fn clear_texture_composite_resources_cache(resource_scope_id: u64) {
    with_texture_composite_resources_cache(|cache| {
        cache.retain(|_, resources| resources.resource_scope_id != resource_scope_id);
    });
}

pub(crate) fn begin_texture_composite_resources_frame(resource_scope_id: u64) {
    with_texture_composite_resources_cache(|cache| {
        cache.retain(|_, resources| {
            if resources.resource_scope_id == resource_scope_id {
                resources.begin_frame();
            }
            true
        });
    });
}

#[cfg(test)]
mod binding_cache_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn texture_composite_resources_cache_len() -> usize {
    with_texture_composite_resources_cache(|cache| cache.len())
}

#[cfg(test)]
mod resource_scope_tests;

#[cfg(test)]
fn intersect_scissor_rects(a: Option<[u32; 4]>, b: Option<[u32; 4]>) -> Option<[u32; 4]> {
    match (a, b) {
        (None, None) => None,
        (Some(rect), None) | (None, Some(rect)) => Some(rect),
        (Some([ax, ay, aw, ah]), Some([bx, by, bw, bh])) => {
            let a_right = ax.saturating_add(aw);
            let a_bottom = ay.saturating_add(ah);
            let b_right = bx.saturating_add(bw);
            let b_bottom = by.saturating_add(bh);
            let left = ax.max(bx);
            let top = ay.max(by);
            let right = a_right.min(b_right);
            let bottom = a_bottom.min(b_bottom);
            if right <= left || bottom <= top {
                return None;
            }
            Some([left, top, right - left, bottom - top])
        }
    }
}

#[cfg(test)]
mod tests;
