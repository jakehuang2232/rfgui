pub(crate) mod scheduled;

#[cfg(test)]
pub(crate) mod execution_failure_test_support;

use crate::time::Instant;
use rustc_hash::{FxHashMap, FxHashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use super::buffer_resource::{BufferDesc, BufferHandle};
use super::builder::{PassBuilderState, PassDeclarations};
use super::render_command::CommandList;
use super::texture_resource::{TextureDesc, TextureHandle};
use crate::view::render_pass::draw_rect_pass::{DrawRectPass, RectRunPass};
use crate::view::render_pass::render_target::{
    TextureRef, render_target_attachment_view, render_target_ref, render_target_view,
};
use crate::view::render_pass::texture_composite_pass::{
    TextureCompositePass, TextureCompositeRunPass,
};
use crate::view::render_pass::{
    ComputeCtx, ComputePass, ComputePassWrapper, GraphicsCtx, GraphicsPass, GraphicsPassWrapper,
    PassNodeDyn, TransferCtx, TransferPass, TransferPassWrapper,
};
use crate::view::viewport::{BufferPoolSlot, Viewport};

/// An external target a texture is drawn into instead of its own allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExternalTextureBinding {
    /// The frame's surface color image.
    SurfaceColor,
    /// The frame's surface-sized depth/stencil attachment.
    SurfaceDepthStencil,
}

type TextureBindings = FxHashMap<TextureHandle, ExternalTextureBinding>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceHandle {
    Texture(TextureHandle),
    Buffer(BufferHandle),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AllocationId(pub u32);

/// Graph identity is global across resource kinds. Pool slots count live
/// buffers of one usage only, independently of texture and other usage counts.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BufferAllocation {
    id: AllocationId,
    slot: u32,
}

type BufferAllocations = FxHashMap<BufferHandle, BufferAllocation>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    Texture,
    Buffer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceLifetime {
    Imported,
    Transient,
    Persistent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PersistentTextureKey {
    Generic(u64),
    /// A cached shadow coverage template, shared by every shadow it fits.
    ShadowTemplate(crate::view::render_pass::shadow_module::ShadowTemplateKey),
    /// What a target of the scene shows. Its depth and stencil are not kept.
    SceneTarget(u64),
    /// What a GPU paint source produces, by the source's id.
    GpuSource(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExternalSinkId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExternalSinkKind {
    SurfacePresent,
    Readback,
    DebugCapture,
    PersistentMaterialization,
    ExportTexture,
    ExportBuffer,
}

impl ExternalSinkKind {
    fn supports_pass_target(self) -> bool {
        matches!(self, ExternalSinkKind::SurfacePresent)
    }

    fn supports_texture_target(self) -> bool {
        matches!(
            self,
            ExternalSinkKind::DebugCapture
                | ExternalSinkKind::PersistentMaterialization
                | ExternalSinkKind::ExportTexture
                | ExternalSinkKind::Readback
        )
    }

    fn supports_buffer_target(self) -> bool {
        matches!(
            self,
            ExternalSinkKind::DebugCapture
                | ExternalSinkKind::ExportBuffer
                | ExternalSinkKind::Readback
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExternalSinkTarget {
    Pass(PassHandle),
    Resource(ResourceHandle),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExternalSink {
    pub id: ExternalSinkId,
    pub kind: ExternalSinkKind,
    pub target: ExternalSinkTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResourceMetadata {
    pub stable_key: Option<PersistentTextureKey>,
    pub lifetime: ResourceLifetime,
}

impl ResourceMetadata {
    fn transient() -> Self {
        Self {
            stable_key: None,
            lifetime: ResourceLifetime::Transient,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceUsage {
    Produced,
    BufferWrite,
    SampledRead,
    ColorAttachmentWrite,
    DepthRead,
    DepthWrite,
    StencilRead,
    StencilWrite,
    CopySrc,
    CopyDst,
    UniformRead,
    VertexRead,
    IndexRead,
    StorageRead,
    StorageWrite,
}

impl ResourceUsage {}

/// How a depth or stencil aspect is attached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextureAspectState {
    Read,
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PassResourceUsage {
    pub resource: ResourceHandle,
    pub usage: ResourceUsage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PassHandle(usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PassKind {
    Graphics,
    Compute,
    Transfer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttachmentTarget {
    Surface,
    Texture(TextureHandle),
}

/// What a pass does with an attachment's contents before it draws: keep
/// them, or clear them to the value. A clear always names its value, as in
/// wgpu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttachmentLoadOp<V> {
    Load,
    Clear(V),
}

impl<V> AttachmentLoadOp<V> {
    /// The same operation with `f` applied to the clear value.
    pub fn map<W>(self, f: impl FnOnce(V) -> W) -> AttachmentLoadOp<W> {
        match self {
            Self::Load => AttachmentLoadOp::Load,
            Self::Clear(value) => AttachmentLoadOp::Clear(f(value)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttachmentStoreOp {
    Store,
    Discard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SampleCountPolicy {
    SurfaceDefault,
    Fixed(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum GraphicsPassMergePolicy {
    #[default]
    RequiresOwnPass,
    Mergeable,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphicsColorAttachmentOps {
    pub load_op: AttachmentLoadOp<[f64; 4]>,
    pub store_op: AttachmentStoreOp,
}

impl GraphicsColorAttachmentOps {
    pub fn load() -> Self {
        Self {
            load_op: AttachmentLoadOp::Load,
            store_op: AttachmentStoreOp::Store,
        }
    }

    pub fn clear(clear_color: [f64; 4]) -> Self {
        Self {
            load_op: AttachmentLoadOp::Clear(clear_color),
            store_op: AttachmentStoreOp::Store,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphicsColorAttachmentDescriptor {
    pub target: AttachmentTarget,
    pub load_op: AttachmentLoadOp<[f64; 4]>,
    pub store_op: AttachmentStoreOp,
}

impl GraphicsColorAttachmentDescriptor {
    pub fn from_ops(target: AttachmentTarget, ops: GraphicsColorAttachmentOps) -> Self {
        Self {
            target,
            load_op: ops.load_op,
            store_op: ops.store_op,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphicsDepthAspectDescriptor {
    pub load_op: AttachmentLoadOp<f32>,
    pub store_op: AttachmentStoreOp,
    pub usage: ResourceUsage,
}

impl GraphicsDepthAspectDescriptor {
    pub fn read() -> Self {
        Self {
            load_op: AttachmentLoadOp::Load,
            store_op: AttachmentStoreOp::Store,
            usage: ResourceUsage::DepthRead,
        }
    }

    pub fn write(load_op: AttachmentLoadOp<f32>) -> Self {
        Self {
            load_op,
            store_op: AttachmentStoreOp::Store,
            usage: ResourceUsage::DepthWrite,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphicsStencilAspectDescriptor {
    pub load_op: AttachmentLoadOp<u32>,
    pub store_op: AttachmentStoreOp,
    pub usage: ResourceUsage,
}

impl GraphicsStencilAspectDescriptor {
    pub fn read() -> Self {
        Self {
            load_op: AttachmentLoadOp::Load,
            store_op: AttachmentStoreOp::Store,
            usage: ResourceUsage::StencilRead,
        }
    }

    pub fn write(load_op: AttachmentLoadOp<u32>) -> Self {
        Self {
            load_op,
            store_op: AttachmentStoreOp::Store,
            usage: ResourceUsage::StencilWrite,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphicsDepthStencilAttachmentDescriptor {
    pub target: AttachmentTarget,
    pub depth: Option<GraphicsDepthAspectDescriptor>,
    pub stencil: Option<GraphicsStencilAspectDescriptor>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraphicsPassDescriptor {
    pub color_attachments: Vec<GraphicsColorAttachmentDescriptor>,
    pub depth_stencil_attachment: Option<GraphicsDepthStencilAttachmentDescriptor>,
    pub sample_count: SampleCountPolicy,
    pub merge_policy: GraphicsPassMergePolicy,
    pub requirements: GraphicsPipelineRequirements,
    /// What the pass's draws do to the alpha of an opaque color target.
    pub color_alpha_effect: ColorAlphaEffect,
    /// Set when the pass's only effect is copying one sampled texture over
    /// its whole color target.
    pub full_target_copy: Option<FullTargetCopy>,
}

impl Default for GraphicsPassDescriptor {
    fn default() -> Self {
        Self {
            color_attachments: Vec::new(),
            depth_stencil_attachment: None,
            sample_count: SampleCountPolicy::SurfaceDefault,
            merge_policy: GraphicsPassMergePolicy::RequiresOwnPass,
            requirements: GraphicsPipelineRequirements::default(),
            color_alpha_effect: ColorAlphaEffect::Unknown,
            full_target_copy: None,
        }
    }
}

/// How a graphics pass's draws affect the alpha channel of its color
/// attachments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColorAlphaEffect {
    /// Nothing is known; the scheduler assumes any alpha may be written.
    #[default]
    Unknown,
    /// Every draw leaves alpha at 1.0 where it was 1.0 before (for example
    /// premultiplied source-over blending), so an opaque target stays opaque.
    PreservesOpaque,
}

/// The per-texel conversion a full-target copy applies to its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CopyConversion {
    /// The destination receives the source texel unchanged.
    Identity,
    /// The destination receives `rgb / a, a`; identity where alpha is 1.0.
    Unpremultiply,
}

/// Declares that a graphics pass copies `source` over its entire color
/// target, sampling one source texel per target texel, and does nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FullTargetCopy {
    pub source: TextureHandle,
    pub conversion: CopyConversion,
}

/// The window surface the frame presents to, as the scheduler needs it to
/// decide whether a texture can be rendered into the surface directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceDesc {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    pub sample_count: u32,
    /// Format of the frame's surface-sized depth/stencil attachment, if the
    /// frame has one.
    pub depth_stencil_format: Option<wgpu::TextureFormat>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GraphicsPipelineRequirements {
    pub requires_color_attachment: bool,
    pub uses_depth: bool,
    pub uses_stencil: bool,
    pub writes_depth: bool,
    pub writes_stencil: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComputePassDescriptor;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TransferPassDescriptor;

#[derive(Clone, Debug, PartialEq)]
pub enum PassDetails {
    Graphics(GraphicsPassDescriptor),
    Compute(ComputePassDescriptor),
    Transfer(TransferPassDescriptor),
}

impl Default for PassDetails {
    fn default() -> Self {
        Self::Graphics(GraphicsPassDescriptor::default())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassDescriptor {
    pub name: &'static str,
    pub kind: PassKind,
    pub details: PassDetails,
}

impl PassDescriptor {
    pub fn graphics(name: &'static str) -> Self {
        Self {
            name,
            kind: PassKind::Graphics,
            details: PassDetails::Graphics(GraphicsPassDescriptor::default()),
        }
    }

    pub fn compute(name: &'static str) -> Self {
        Self {
            name,
            kind: PassKind::Compute,
            details: PassDetails::Compute(ComputePassDescriptor),
        }
    }

    pub fn transfer(name: &'static str) -> Self {
        Self {
            name,
            kind: PassKind::Transfer,
            details: PassDetails::Transfer(TransferPassDescriptor),
        }
    }

    pub fn graphics_mut(&mut self) -> &mut GraphicsPassDescriptor {
        self.kind = PassKind::Graphics;
        if !matches!(self.details, PassDetails::Graphics(_)) {
            self.details = PassDetails::Graphics(GraphicsPassDescriptor::default());
        }
        match &mut self.details {
            PassDetails::Graphics(descriptor) => descriptor,
            PassDetails::Compute(_) | PassDetails::Transfer(_) => unreachable!(),
        }
    }
}

struct PassNode {
    pass: Box<dyn PassNodeDyn>,
    descriptor: PassDescriptor,
    declarations: PassDeclarations,
    usages: Vec<PassResourceUsage>,
}

/// A resource the schedule uses.
#[derive(Clone, Debug)]
pub(crate) struct CompiledResource {
    pub(crate) handle: ResourceHandle,
    pub(crate) stable_key: Option<PersistentTextureKey>,
    pub(crate) lifetime: ResourceLifetime,
    pub(crate) allocation_id: Option<AllocationId>,
}

#[derive(Clone, Debug)]
pub(crate) struct TextureAllocation {
    pub(crate) allocation_id: AllocationId,
    /// Those that take turns in it.
    pub(crate) textures: Vec<TextureHandle>,
    /// None of them holds anything outside of a render pass.
    pub(crate) is_scratch: bool,
}

/// Where everything a schedule uses is allocated.
#[derive(Clone, Debug, Default)]
pub(crate) struct CompiledGraph {
    pub(crate) resources: Vec<CompiledResource>,
    pub(crate) texture_allocations: Vec<TextureAllocation>,
    texture_allocation_ids: FxHashMap<TextureHandle, AllocationId>,
    buffer_bindings: BufferAllocations,
    texture_stable_keys: FxHashMap<TextureHandle, PersistentTextureKey>,
    /// Textures drawn into an external target instead.
    texture_bindings: TextureBindings,
}

pub struct FrameGraph {
    /// The output texture declared for each GPU source id this frame.
    pub(crate) gpu_paint_sources: FxHashMap<u64, TextureHandle>,
    /// The source the plan chose for each id, which every consumer of the id
    /// shows.
    planned_gpu_paint_sources: FxHashMap<u64, crate::view::gpu_paint::GpuPaintSource>,
    /// GPU sources the cache does not keep this frame: their output lives in
    /// a frame-local texture and is produced again next frame.
    transient_gpu_paint_sources: FxHashSet<u64>,
    pub(crate) shadow_templates: crate::view::render_pass::shadow_module::ShadowTemplateFrame,
    /// The device's longest texture side, which every texture sized from
    /// content rather than a fixed target must fit.
    max_texture_dimension_2d: u32,
    passes: Vec<PassNode>,
    textures: Vec<TextureDesc>,
    texture_attachment_pairs: FxHashMap<TextureHandle, AttachmentTarget>,
    buffers: Vec<BufferDesc>,
    texture_metadata: Vec<ResourceMetadata>,
    buffer_metadata: Vec<ResourceMetadata>,
    external_sinks: Vec<ExternalSink>,
    /// The surface this frame presents to; without it nothing is rendered
    /// into the surface in place of a texture.
    surface_desc: Option<SurfaceDesc>,
    order: Vec<usize>,
    build_errors: Vec<FrameGraphError>,
    /// The last pass while it is a rectangle run that later rectangles may
    /// still join.
    open_rect_run: Option<usize>,
    /// The last pass while it is a texture composite run that later
    /// composites may still join.
    open_texture_composite_run: Option<usize>,
    command_lists: scheduled::lists::CommandLists,
}

#[derive(Clone, Debug, Default)]
pub struct ExecuteProfile {
    pub total_ms: f64,
    pub pass_count: usize,
    pub ordered_passes: Vec<(String, f64, usize)>,
    pub detail_ordered: Vec<(String, f64, usize)>,
}

impl FrameGraph {
    pub(crate) fn declared_persistent_texture_keys(
        &self,
    ) -> impl Iterator<Item = PersistentTextureKey> + '_ {
        self.texture_metadata
            .iter()
            .filter_map(|metadata| metadata.stable_key)
    }

    #[cfg(any(test, feature = "renderer-test-support"))]
    pub(crate) fn declared_persistent_textures(
        &self,
    ) -> impl Iterator<Item = (PersistentTextureKey, &TextureDesc)> + '_ {
        self.texture_metadata
            .iter()
            .zip(&self.textures)
            .filter_map(|(metadata, desc)| {
                (metadata.lifetime == ResourceLifetime::Persistent)
                    .then_some(metadata.stable_key)
                    .flatten()
                    .map(|stable_key| (stable_key, desc))
            })
    }

    fn validate_unique_persistent_texture_keys(&self) -> Result<(), FrameGraphError> {
        let mut seen = FxHashSet::default();
        for stable_key in self.declared_persistent_texture_keys() {
            if !seen.insert(stable_key) {
                return Err(FrameGraphError::Validation(format!(
                    "duplicate persistent texture key {stable_key:?}"
                )));
            }
        }
        Ok(())
    }

    pub fn new() -> Self {
        Self {
            gpu_paint_sources: FxHashMap::default(),
            planned_gpu_paint_sources: FxHashMap::default(),
            transient_gpu_paint_sources: FxHashSet::default(),
            shadow_templates: Default::default(),
            max_texture_dimension_2d: wgpu::Limits::default().max_texture_dimension_2d,
            passes: Vec::new(),
            textures: Vec::new(),
            texture_attachment_pairs: FxHashMap::default(),
            buffers: Vec::new(),
            texture_metadata: Vec::new(),
            buffer_metadata: Vec::new(),
            external_sinks: Vec::new(),
            surface_desc: None,
            order: Vec::new(),
            build_errors: Vec::new(),
            open_rect_run: None,
            open_texture_composite_run: None,
            command_lists: Default::default(),
        }
    }

    /// Describe the surface the frame presents to. The scheduler may then
    /// render a texture that only feeds a full-surface copy directly into
    /// the surface.
    pub(crate) fn set_surface_desc(&mut self, surface_desc: Option<SurfaceDesc>) {
        self.surface_desc = surface_desc;
    }

    pub(crate) fn max_texture_dimension_2d(&self) -> u32 {
        self.max_texture_dimension_2d
    }

    pub(crate) fn set_max_texture_dimension_2d(&mut self, max_texture_dimension_2d: u32) {
        self.max_texture_dimension_2d = max_texture_dimension_2d;
    }

    pub(crate) fn gpu_paint_source_is_transient(&self, id: u64) -> bool {
        self.transient_gpu_paint_sources.contains(&id)
    }

    pub(crate) fn planned_gpu_paint_source(
        &self,
        id: u64,
    ) -> Option<&crate::view::gpu_paint::GpuPaintSource> {
        self.planned_gpu_paint_sources.get(&id)
    }

    pub(crate) fn set_gpu_paint_source_plan(
        &mut self,
        sources: FxHashMap<u64, crate::view::gpu_paint::GpuPaintSource>,
        transient: FxHashSet<u64>,
    ) {
        self.planned_gpu_paint_sources = sources;
        self.transient_gpu_paint_sources = transient;
    }

    /// Shadow templates this frame may read without producing them: written
    /// by an earlier submitted frame and still resident.
    pub(crate) fn set_resident_shadow_templates(
        &mut self,
        resident: rustc_hash::FxHashSet<crate::view::render_pass::shadow_module::ShadowTemplateKey>,
    ) {
        self.shadow_templates.resident = resident;
    }

    pub fn add_graphics_pass<P: GraphicsPass + 'static>(&mut self, pass: P) -> PassHandle {
        let name = std::any::type_name::<P>();
        let node = PassNode {
            pass: Box::new(GraphicsPassWrapper { pass }),
            descriptor: PassDescriptor::graphics(name),
            declarations: PassDeclarations::default(),
            usages: Vec::new(),
        };
        let handle = PassHandle(self.passes.len());
        self.passes.push(node);
        handle
    }

    /// Draws `rect` after everything added so far. It joins the rectangle
    /// run that is the last pass when it declares the same target, depth and
    /// stencil use and load; otherwise it starts a new run.
    pub fn add_draw_rect_pass(&mut self, rect: DrawRectPass) -> PassHandle {
        let rect = match self.open_rect_run {
            Some(index) if index + 1 == self.passes.len() => {
                match self.passes[index]
                    .pass
                    .as_any_mut()
                    .downcast_mut::<GraphicsPassWrapper<RectRunPass>>()
                {
                    Some(wrapper) => match wrapper.pass.try_push(rect) {
                        Ok(()) => {
                            return PassHandle(index);
                        }
                        Err(rect) => rect,
                    },
                    None => rect,
                }
            }
            _ => rect,
        };
        let handle = self.add_graphics_pass(RectRunPass::new(rect));
        self.open_rect_run = Some(handle.0);
        handle
    }

    /// Composites a texture after everything added so far. It joins the
    /// composite run that is the last pass when it declares the same target
    /// and depth/stencil use; otherwise it starts a new run.
    pub fn add_texture_composite_pass(&mut self, composite: TextureCompositePass) -> PassHandle {
        let composite = match self.open_texture_composite_run {
            Some(index) if index + 1 == self.passes.len() => {
                match self.passes[index]
                    .pass
                    .as_any_mut()
                    .downcast_mut::<GraphicsPassWrapper<TextureCompositeRunPass>>()
                {
                    Some(wrapper) => match wrapper.pass.try_push(composite) {
                        Ok(()) => {
                            return PassHandle(index);
                        }
                        Err(composite) => composite,
                    },
                    None => composite,
                }
            }
            _ => composite,
        };
        let handle = self.add_graphics_pass(TextureCompositeRunPass::new(composite));
        self.open_texture_composite_run = Some(handle.0);
        handle
    }

    pub fn add_compute_pass<P: ComputePass + 'static>(&mut self, pass: P) -> PassHandle {
        let name = std::any::type_name::<P>();
        let node = PassNode {
            pass: Box::new(ComputePassWrapper { pass }),
            descriptor: PassDescriptor::compute(name),
            declarations: PassDeclarations::default(),
            usages: Vec::new(),
        };
        let handle = PassHandle(self.passes.len());
        self.passes.push(node);
        handle
    }

    pub fn add_transfer_pass<P: TransferPass + 'static>(&mut self, pass: P) -> PassHandle {
        let name = std::any::type_name::<P>();
        let node = PassNode {
            pass: Box::new(TransferPassWrapper { pass }),
            descriptor: PassDescriptor::transfer(name),
            declarations: PassDeclarations::default(),
            usages: Vec::new(),
        };
        let handle = PassHandle(self.passes.len());
        self.passes.push(node);
        handle
    }

    pub(crate) fn pair_texture_attachment(
        &mut self,
        color: TextureHandle,
        depth_stencil: AttachmentTarget,
    ) {
        self.texture_attachment_pairs.insert(color, depth_stencil);
    }

    pub fn add_pass_sink(
        &mut self,
        pass: PassHandle,
        kind: ExternalSinkKind,
    ) -> Result<ExternalSinkId, FrameGraphError> {
        if !kind.supports_pass_target() {
            return Err(FrameGraphError::Validation(format!(
                "sink kind {:?} does not support pass targets",
                kind
            )));
        }
        // The sink names the pass as it is now: later rectangles start a run
        // of their own.
        if self.open_rect_run == Some(pass.0) {
            self.open_rect_run = None;
        }
        if self.open_texture_composite_run == Some(pass.0) {
            self.open_texture_composite_run = None;
        }
        Ok(self.add_external_sink(kind, ExternalSinkTarget::Pass(pass)))
    }

    pub fn add_texture_sink<Tag>(
        &mut self,
        source: &super::slot::OutSlot<super::texture_resource::TextureResource, Tag>,
        kind: ExternalSinkKind,
    ) -> Result<ExternalSinkId, FrameGraphError> {
        if !kind.supports_texture_target() {
            return Err(FrameGraphError::Validation(format!(
                "sink kind {:?} does not support texture targets",
                kind
            )));
        }
        let Some(handle) = source.handle() else {
            return Err(FrameGraphError::MissingOutput(
                "texture sink source has no handle",
            ));
        };
        Ok(self.add_external_sink(
            kind,
            ExternalSinkTarget::Resource(ResourceHandle::Texture(handle)),
        ))
    }

    pub fn add_buffer_sink<Tag>(
        &mut self,
        source: &super::slot::OutSlot<super::buffer_resource::BufferResource, Tag>,
        kind: ExternalSinkKind,
    ) -> Result<ExternalSinkId, FrameGraphError> {
        if !kind.supports_buffer_target() {
            return Err(FrameGraphError::Validation(format!(
                "sink kind {:?} does not support buffer targets",
                kind
            )));
        }
        let Some(handle) = source.handle() else {
            return Err(FrameGraphError::MissingOutput(
                "buffer sink source has no handle",
            ));
        };
        Ok(self.add_external_sink(
            kind,
            ExternalSinkTarget::Resource(ResourceHandle::Buffer(handle)),
        ))
    }

    fn add_external_sink(
        &mut self,
        kind: ExternalSinkKind,
        target: ExternalSinkTarget,
    ) -> ExternalSinkId {
        let id = ExternalSinkId(self.external_sinks.len() as u32);
        self.external_sinks.push(ExternalSink { id, kind, target });
        id
    }

    pub fn declare_texture<Tag>(
        &mut self,
        desc: TextureDesc,
    ) -> super::slot::OutSlot<super::texture_resource::TextureResource, Tag> {
        self.declare_texture_internal(desc, ResourceLifetime::Transient, None)
    }

    pub fn texture_desc(&self, handle: TextureHandle) -> Option<TextureDesc> {
        self.textures.get(handle.0 as usize).cloned()
    }

    pub(crate) fn declare_texture_internal<Tag>(
        &mut self,
        desc: TextureDesc,
        lifetime: ResourceLifetime,
        stable_key: Option<u64>,
    ) -> super::slot::OutSlot<super::texture_resource::TextureResource, Tag> {
        let handle = TextureHandle(self.textures.len() as u32);
        self.textures.push(desc);
        self.texture_metadata.push(ResourceMetadata {
            stable_key: stable_key.map(PersistentTextureKey::Generic),
            lifetime,
        });
        super::slot::OutSlot::with_handle(handle)
    }

    pub(crate) fn declare_persistent_texture_internal<Tag>(
        &mut self,
        desc: TextureDesc,
        stable_key: PersistentTextureKey,
    ) -> super::slot::OutSlot<super::texture_resource::TextureResource, Tag> {
        let handle = TextureHandle(self.textures.len() as u32);
        self.textures.push(desc);
        self.texture_metadata.push(ResourceMetadata {
            stable_key: Some(stable_key),
            lifetime: ResourceLifetime::Persistent,
        });
        super::slot::OutSlot::with_handle(handle)
    }

    /// Runs every pass's setup, which declares its resources and usages.
    /// Returns the milliseconds that took.
    fn set_up_passes(&mut self) -> Result<f64, FrameGraphError> {
        self.order.clear();

        for node in &mut self.passes {
            node.declarations = PassDeclarations::default();
            node.usages.clear();
        }

        let mut textures = std::mem::take(&mut self.textures);
        let mut buffers = std::mem::take(&mut self.buffers);
        let mut texture_metadata = std::mem::take(&mut self.texture_metadata);
        let mut buffer_metadata = std::mem::take(&mut self.buffer_metadata);
        let mut build_errors: Vec<FrameGraphError> = Vec::new();

        let setup_started_at = Instant::now();
        for node in &mut self.passes {
            let mut builder = PassBuilderState {
                descriptor: &mut node.descriptor,
                declarations: &mut node.declarations,
                textures: &mut textures,
                texture_attachment_pairs: &self.texture_attachment_pairs,
                buffers: &mut buffers,
                texture_metadata: &mut texture_metadata,
                buffer_metadata: &mut buffer_metadata,
                usages: &mut node.usages,
                build_errors: &mut build_errors,
            };
            node.pass.setup(&mut builder);
        }
        let setup_passes_ms = setup_started_at.elapsed().as_secs_f64() * 1000.0;

        self.textures = textures;
        self.buffers = buffers;
        self.texture_metadata = texture_metadata;
        self.buffer_metadata = buffer_metadata;
        self.build_errors = build_errors;

        if let Some(err) = self.build_errors.pop() {
            return Err(err);
        }
        self.validate_unique_persistent_texture_keys()?;
        Ok(setup_passes_ms)
    }

    pub fn pass_descriptors(&self) -> Vec<&PassDescriptor> {
        self.passes.iter().map(|node| &node.descriptor).collect()
    }

    #[cfg(test)]
    pub(crate) fn test_graphics_passes<P: crate::view::render_pass::GraphicsPass + 'static>(
        &self,
    ) -> Vec<&P> {
        self.passes
            .iter()
            .filter_map(|node| {
                node.pass
                    .as_any()
                    .downcast_ref::<crate::view::render_pass::GraphicsPassWrapper<P>>()
                    .map(|wrapper| &wrapper.pass)
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn test_rect_pass_snapshots(
        &self,
    ) -> Vec<crate::view::render_pass::draw_rect_pass::RectPassTestSnapshot> {
        self.passes
            .iter()
            .filter_map(|node| {
                node.pass
                    .as_any()
                    .downcast_ref::<GraphicsPassWrapper<RectRunPass>>()
            })
            .flat_map(|wrapper| wrapper.pass.test_snapshots())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn test_texture_composite_snapshots(
        &self,
    ) -> Vec<crate::view::render_pass::texture_composite_pass::TextureCompositePassTestSnapshot>
    {
        self.passes
            .iter()
            .filter_map(|node| {
                node.pass
                    .as_any()
                    .downcast_ref::<GraphicsPassWrapper<TextureCompositeRunPass>>()
            })
            .flat_map(|wrapper| wrapper.pass.test_snapshots())
            .collect()
    }

    fn resource_metadata(&self, handle: ResourceHandle) -> ResourceMetadata {
        match handle {
            ResourceHandle::Texture(handle) => self
                .texture_metadata
                .get(handle.0 as usize)
                .copied()
                .unwrap_or_else(ResourceMetadata::transient),
            ResourceHandle::Buffer(handle) => self
                .buffer_metadata
                .get(handle.0 as usize)
                .copied()
                .unwrap_or_else(ResourceMetadata::transient),
        }
    }
}

/// Copies what the passes prepared for the frame's shared buffers.
fn flush_frame_uploads(viewport: &mut Viewport) -> Result<(), FrameGraphError> {
    let rects = viewport.flush_rect_instance_uploads();
    let layers = viewport.flush_composite_layer_geometry_uploads();
    let text = viewport.flush_text_globals_uploads();
    let composites = viewport.flush_texture_composite_uploads();
    if rects && layers && text && composites {
        Ok(())
    } else {
        Err(FrameGraphError::Execution(
            "per-frame storage upload requires an active frame".into(),
        ))
    }
}

struct PassTimingCollector {
    enabled: bool,
    timings: FxHashMap<&'static str, f64>,
    counts: FxHashMap<&'static str, usize>,
    first_seen_order: Vec<&'static str>,
}

impl PassTimingCollector {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            timings: FxHashMap::default(),
            counts: FxHashMap::default(),
            first_seen_order: Vec::new(),
        }
    }

    fn start(&self) -> Option<Instant> {
        self.enabled.then(Instant::now)
    }

    fn record(&mut self, name: &'static str, started_at: Option<Instant>) {
        let Some(started_at) = started_at else {
            return;
        };
        if !self.timings.contains_key(name) {
            self.first_seen_order.push(name);
        }
        *self.timings.entry(name).or_insert(0.0) += started_at.elapsed().as_secs_f64() * 1000.0;
        *self.counts.entry(name).or_insert(0) += 1;
    }

    fn finish(mut self) -> Vec<(String, f64, usize)> {
        if !self.enabled {
            return Vec::new();
        }
        self.first_seen_order
            .into_iter()
            .filter_map(|name| {
                let elapsed_ms = self.timings.remove(name)?;
                let count = self.counts.remove(name).unwrap_or(0);
                Some((name.to_string(), elapsed_ms, count))
            })
            .collect()
    }
}

pub(super) fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
    if let Some(message) = payload.downcast_ref::<&str>() {
        message
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message
    } else {
        "unknown panic payload"
    }
}

fn execution_panic_error(
    pass_kind: &str,
    pass_name: &str,
    payload: Box<dyn std::any::Any + Send>,
) -> FrameGraphError {
    let detail = panic_message(&*payload);
    FrameGraphError::Execution(format!("{pass_kind} pass panicked: {pass_name} ({detail})"))
}

fn execution_witness_result(
    execution_failed: bool,
    pass_kind: &str,
    pass_name: &str,
) -> Result<(), FrameGraphError> {
    if execution_failed {
        Err(FrameGraphError::Execution(format!(
            "{pass_kind} reported a missing required resource: {pass_name}"
        )))
    } else {
        Ok(())
    }
}

impl FrameGraph {
    fn execute_compute_pass(
        &mut self,
        index: usize,
        ctx: &mut RecordContext<'_, '_>,
        timings: &mut PassTimingCollector,
    ) -> Result<(), FrameGraphError> {
        let pass_name = self.passes[index].pass.name();
        let pass_started_at = timings.start();
        let encoder_ptr = {
            let Some(parts) = ctx.viewport.frame_parts() else {
                return Err(FrameGraphError::Execution(
                    "compute pass requires an active frame encoder".to_string(),
                ));
            };
            parts.encoder as *mut wgpu::CommandEncoder
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            let encoder = unsafe { &mut *encoder_ptr };
            let mut compute_pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("FrameGraph ComputePass"),
                ..Default::default()
            });
            let mut compute_ctx = ComputeRecordContext::new(ctx);
            let mut compute_ctx =
                ComputeCtx::from_compute_pass(&mut compute_ctx, &mut compute_pass);
            self.passes[index].pass.execute_compute(&mut compute_ctx);
        }));
        timings.record(pass_name, pass_started_at);
        result.map_err(|payload| execution_panic_error("compute", pass_name, payload))?;
        execution_witness_result(ctx.execution_failed, "compute pass", pass_name)
    }

    fn execute_transfer_pass(
        &mut self,
        index: usize,
        ctx: &mut RecordContext<'_, '_>,
        timings: &mut PassTimingCollector,
    ) -> Result<(), FrameGraphError> {
        let pass_name = self.passes[index].pass.name();
        let pass_started_at = timings.start();
        let encoder_ptr = {
            let Some(parts) = ctx.viewport.frame_parts() else {
                return Err(FrameGraphError::Execution(
                    "transfer pass requires an active frame encoder".to_string(),
                ));
            };
            parts.encoder as *mut wgpu::CommandEncoder
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            let encoder = unsafe { &mut *encoder_ptr };
            let mut transfer_ctx = TransferRecordContext::new(ctx);
            let mut transfer_ctx = TransferCtx::new(&mut transfer_ctx, encoder);
            self.passes[index].pass.execute_transfer(&mut transfer_ctx);
        }));
        timings.record(pass_name, pass_started_at);
        result.map_err(|payload| execution_panic_error("transfer", pass_name, payload))?;
        execution_witness_result(ctx.execution_failed, "transfer pass", pass_name)
    }
}

impl FrameGraph {}

fn report_skipped_passes(ctx: &mut RecordContext<'_, '_>, pass_names: &str, reason: &str) {
    ctx.viewport
        .report_skipped_render_pass(format!("frame graph skipped [{pass_names}]: {reason}"));
}

fn to_wgpu_store_op(store_op: AttachmentStoreOp) -> wgpu::StoreOp {
    match store_op {
        AttachmentStoreOp::Store => wgpu::StoreOp::Store,
        AttachmentStoreOp::Discard => wgpu::StoreOp::Discard,
    }
}

fn resource_sort_key(handle: ResourceHandle) -> (u8, u32) {
    match handle {
        ResourceHandle::Texture(h) => (0, h.0),
        ResourceHandle::Buffer(h) => (1, h.0),
    }
}

fn validate_pass_descriptor(
    descriptor: &PassDescriptor,
    textures: &[TextureDesc],
) -> Result<(), FrameGraphError> {
    let PassDetails::Graphics(graphics) = &descriptor.details else {
        return Ok(());
    };

    if graphics.requirements.requires_color_attachment && graphics.color_attachments.is_empty() {
        return Err(FrameGraphError::Validation(format!(
            "{} requires a color attachment",
            descriptor.name
        )));
    }

    if graphics.requirements.uses_depth
        && graphics
            .depth_stencil_attachment
            .is_none_or(|attachment| attachment.depth.is_none())
    {
        return Err(FrameGraphError::Validation(format!(
            "{} requires depth but no depth attachment was declared",
            descriptor.name
        )));
    }

    if graphics.requirements.uses_stencil
        && graphics
            .depth_stencil_attachment
            .is_none_or(|attachment| attachment.stencil.is_none())
    {
        return Err(FrameGraphError::Validation(format!(
            "{} requires stencil but no stencil attachment was declared",
            descriptor.name
        )));
    }

    if let Some(attachment) = graphics.depth_stencil_attachment {
        if let AttachmentTarget::Texture(handle) = attachment.target {
            let Some(desc) = textures.get(handle.0 as usize) else {
                return Err(FrameGraphError::Validation(format!(
                    "{} references missing depth/stencil texture",
                    descriptor.name
                )));
            };
            let format = desc.format();
            if attachment.depth.is_some() && !format.has_depth_aspect() {
                return Err(FrameGraphError::Validation(format!(
                    "{} uses depth on non-depth texture {:?}",
                    descriptor.name, format
                )));
            }
            if attachment.stencil.is_some() && !format.has_stencil_aspect() {
                return Err(FrameGraphError::Validation(format!(
                    "{} uses stencil on non-stencil texture {:?}",
                    descriptor.name, format
                )));
            }
        }
    }

    for attachment in &graphics.color_attachments {
        if let AttachmentTarget::Texture(handle) = attachment.target {
            let Some(desc) = textures.get(handle.0 as usize) else {
                return Err(FrameGraphError::Validation(format!(
                    "{} references missing color attachment texture",
                    descriptor.name
                )));
            };
            if desc.format().has_depth_aspect() || desc.format().has_stencil_aspect() {
                return Err(FrameGraphError::Validation(format!(
                    "{} declares color attachment with depth/stencil format {:?}",
                    descriptor.name,
                    desc.format()
                )));
            }
        }
    }

    if let SampleCountPolicy::Fixed(0) = graphics.sample_count {
        return Err(FrameGraphError::Validation(format!(
            "{} declares invalid sample count 0",
            descriptor.name
        )));
    }

    Ok(())
}

pub trait FrameResourceContext {
    fn viewport(&mut self) -> &mut Viewport;
    fn textures(&self) -> &[TextureDesc];
    fn buffers(&self) -> &[BufferDesc];
    fn texture_allocation_id(&self, handle: TextureHandle) -> Option<AllocationId>;
    fn texture_stable_key(&self, handle: TextureHandle) -> Option<PersistentTextureKey>;
    fn buffer_allocation_id(&self, handle: BufferHandle) -> Option<AllocationId>;

    /// The external target the schedule bound `handle` to in place of a
    /// texture of its own, if any.
    fn texture_binding(&self, _handle: TextureHandle) -> Option<ExternalTextureBinding> {
        None
    }

    fn buffer_desc(&self, handle: BufferHandle) -> Option<BufferDesc> {
        self.buffers().get(handle.0 as usize).copied()
    }

    fn acquire_buffer(&mut self, handle: BufferHandle) -> Option<wgpu::Buffer> {
        let desc = self.buffer_desc(handle)?;
        // Custom contexts without a compiled plan retain allocation-based lookup.
        let slot = BufferPoolSlot::External(self.buffer_allocation_id(handle)?);
        self.viewport().acquire_frame_buffer(slot, desc)
    }

    /// The description `handle` was declared with: its format, sample count
    /// and content size.
    fn texture_desc(&self, handle: TextureHandle) -> Option<TextureDesc> {
        self.textures().get(handle.0 as usize).cloned()
    }

    /// A view of the texture this frame allocated for `handle`, for binding a
    /// declared input to a shader. For a multisampled texture this is the
    /// resolved, single-sample view.
    fn texture_view(&mut self, handle: TextureHandle) -> Option<wgpu::TextureView>
    where
        Self: Sized,
    {
        render_target_view(self, handle)
    }

    /// The content and allocated sizes of the texture this frame allocated
    /// for `handle`.
    ///
    /// A transient texture may be allocated larger than its content: the
    /// content fills the top-left corner. Sample it at
    /// `uv * (uv_scale_x(), uv_scale_y())`, `uv` running 0..1 over the content.
    fn texture_ref(&mut self, handle: TextureHandle) -> Option<TextureRef>
    where
        Self: Sized,
    {
        render_target_ref(self, handle)
    }
}

pub struct PrepareContext<'a, 'b> {
    pub(crate) viewport: &'a mut Viewport,
    pub(crate) textures: &'b [TextureDesc],
    pub(crate) buffers: &'b [BufferDesc],
    texture_allocation_ids: &'b FxHashMap<TextureHandle, AllocationId>,
    texture_stable_keys: &'b FxHashMap<TextureHandle, PersistentTextureKey>,
    texture_bindings: &'b TextureBindings,
    buffer_bindings: &'b BufferAllocations,
}

impl<'a, 'b> PrepareContext<'a, 'b> {
    pub(crate) fn new(
        viewport: &'a mut Viewport,
        textures: &'b [TextureDesc],
        buffers: &'b [BufferDesc],
        compiled_graph: &'b CompiledGraph,
    ) -> Self {
        Self {
            viewport,
            textures,
            buffers,
            texture_allocation_ids: &compiled_graph.texture_allocation_ids,
            texture_stable_keys: &compiled_graph.texture_stable_keys,
            texture_bindings: &compiled_graph.texture_bindings,
            buffer_bindings: &compiled_graph.buffer_bindings,
        }
    }

    pub fn upload_buffer(&mut self, handle: BufferHandle, offset: u64, data: &[u8]) -> bool {
        let Some(desc) = self.buffer_desc(handle) else {
            return false;
        };
        let Some(binding) = self.buffer_bindings.get(&handle) else {
            return false;
        };
        self.viewport.upload_frame_buffer(
            BufferPoolSlot::Compiled(binding.slot),
            desc,
            offset,
            data,
        )
    }
}

// Every built-in context resolves the same compiled bindings. Keep the
// public allocation query separate from the usage-local slot used on the GPU.
macro_rules! impl_frame_resource_context {
    ($context:ident) => {
        impl FrameResourceContext for $context<'_, '_> {
            fn viewport(&mut self) -> &mut Viewport {
                self.viewport
            }

            fn textures(&self) -> &[TextureDesc] {
                self.textures
            }

            fn buffers(&self) -> &[BufferDesc] {
                self.buffers
            }

            fn texture_allocation_id(&self, handle: TextureHandle) -> Option<AllocationId> {
                self.texture_allocation_ids.get(&handle).copied()
            }

            fn texture_stable_key(&self, handle: TextureHandle) -> Option<PersistentTextureKey> {
                self.texture_stable_keys.get(&handle).copied()
            }

            fn texture_binding(&self, handle: TextureHandle) -> Option<ExternalTextureBinding> {
                self.texture_bindings.get(&handle).copied()
            }

            fn buffer_allocation_id(&self, handle: BufferHandle) -> Option<AllocationId> {
                self.buffer_bindings.get(&handle).map(|binding| binding.id)
            }

            fn acquire_buffer(&mut self, handle: BufferHandle) -> Option<wgpu::Buffer> {
                let desc = self.buffer_desc(handle)?;
                let slot = BufferPoolSlot::Compiled(self.buffer_bindings.get(&handle)?.slot);
                self.viewport.acquire_frame_buffer(slot, desc)
            }
        }
    };
}

impl_frame_resource_context!(PrepareContext);

pub struct RecordContext<'a, 'b> {
    pub(crate) viewport: &'a mut Viewport,
    pub(crate) textures: &'b [TextureDesc],
    pub(crate) buffers: &'b [BufferDesc],
    texture_allocation_ids: &'b FxHashMap<TextureHandle, AllocationId>,
    texture_stable_keys: &'b FxHashMap<TextureHandle, PersistentTextureKey>,
    texture_bindings: &'b TextureBindings,
    buffer_bindings: &'b BufferAllocations,
    detail_timings: FxHashMap<&'static str, f64>,
    detail_counts: FxHashMap<&'static str, usize>,
    detail_order: Vec<&'static str>,
    execution_failed: bool,
}

impl<'a, 'b> RecordContext<'a, 'b> {
    fn new(
        viewport: &'a mut Viewport,
        textures: &'b [TextureDesc],
        buffers: &'b [BufferDesc],
        compiled_graph: &'b CompiledGraph,
    ) -> Self {
        Self {
            viewport,
            textures,
            buffers,
            texture_allocation_ids: &compiled_graph.texture_allocation_ids,
            texture_stable_keys: &compiled_graph.texture_stable_keys,
            texture_bindings: &compiled_graph.texture_bindings,
            buffer_bindings: &compiled_graph.buffer_bindings,
            detail_timings: FxHashMap::default(),
            detail_counts: FxHashMap::default(),
            detail_order: Vec::new(),
            execution_failed: false,
        }
    }

    fn take_detail_timings(&mut self) -> Vec<(String, f64, usize)> {
        let mut ordered = Vec::with_capacity(self.detail_order.len());
        for name in self.detail_order.drain(..) {
            let Some(elapsed_ms) = self.detail_timings.remove(&name) else {
                continue;
            };
            let count = self.detail_counts.remove(&name).unwrap_or(0);
            ordered.push((name.to_string(), elapsed_ms, count));
        }
        ordered
    }
}

impl_frame_resource_context!(RecordContext);

pub struct GraphicsRecordContext<'ctx, 'res> {
    pub(crate) viewport: &'ctx mut Viewport,
    pub(crate) textures: &'res [TextureDesc],
    pub(crate) buffers: &'res [BufferDesc],
    texture_allocation_ids: &'res FxHashMap<TextureHandle, AllocationId>,
    texture_stable_keys: &'res FxHashMap<TextureHandle, PersistentTextureKey>,
    texture_bindings: &'res TextureBindings,
    buffer_bindings: &'res BufferAllocations,
    detail_timings: &'ctx mut FxHashMap<&'static str, f64>,
    detail_counts: &'ctx mut FxHashMap<&'static str, usize>,
    detail_order: &'ctx mut Vec<&'static str>,
    execution_failed: &'ctx mut bool,
}

impl<'ctx, 'res> GraphicsRecordContext<'ctx, 'res> {
    pub(crate) fn new(record: &'ctx mut RecordContext<'_, 'res>) -> Self {
        let RecordContext {
            viewport,
            textures,
            buffers,
            texture_allocation_ids,
            texture_stable_keys,
            texture_bindings,
            buffer_bindings,
            detail_timings,
            detail_counts,
            detail_order,
            execution_failed,
        } = record;
        Self {
            viewport,
            textures,
            buffers,
            texture_allocation_ids,
            texture_stable_keys,
            texture_bindings,
            buffer_bindings,
            detail_timings,
            detail_counts,
            detail_order,
            execution_failed,
        }
    }

    pub fn viewport(&mut self) -> &mut Viewport {
        self.viewport
    }

    pub fn mark_execution_failed(&mut self) {
        *self.execution_failed = true;
    }

    pub fn execution_failed(&self) -> bool {
        *self.execution_failed
    }

    pub fn record_detail_timing(&mut self, name: &'static str, elapsed_ms: f64) {
        if !self.viewport.debug_options().trace_render_time || elapsed_ms <= 0.0 {
            return;
        }
        if !self.detail_timings.contains_key(&name) {
            self.detail_order.push(name);
        }
        *self.detail_timings.entry(name).or_insert(0.0) += elapsed_ms;
        *self.detail_counts.entry(name).or_insert(0) += 1;
    }

    pub fn record_detail_count(&mut self, name: &'static str) {
        if !self.viewport.debug_options().trace_render_time {
            return;
        }
        if !self.detail_timings.contains_key(&name) {
            self.detail_order.push(name);
        }
        self.detail_timings.entry(name).or_insert(0.0);
        *self.detail_counts.entry(name).or_insert(0) += 1;
    }
}

impl_frame_resource_context!(GraphicsRecordContext);

pub struct ComputeRecordContext<'ctx, 'res> {
    pub(crate) viewport: &'ctx mut Viewport,
    pub(crate) textures: &'res [TextureDesc],
    pub(crate) buffers: &'res [BufferDesc],
    texture_allocation_ids: &'res FxHashMap<TextureHandle, AllocationId>,
    texture_stable_keys: &'res FxHashMap<TextureHandle, PersistentTextureKey>,
    texture_bindings: &'res TextureBindings,
    buffer_bindings: &'res BufferAllocations,
    detail_timings: &'ctx mut FxHashMap<&'static str, f64>,
    detail_counts: &'ctx mut FxHashMap<&'static str, usize>,
    detail_order: &'ctx mut Vec<&'static str>,
}

impl<'ctx, 'res> ComputeRecordContext<'ctx, 'res> {
    pub(crate) fn new(record: &'ctx mut RecordContext<'_, 'res>) -> Self {
        let RecordContext {
            viewport,
            textures,
            buffers,
            texture_allocation_ids,
            texture_stable_keys,
            texture_bindings,
            buffer_bindings,
            detail_timings,
            detail_counts,
            detail_order,
            execution_failed: _,
        } = record;
        Self {
            viewport,
            textures,
            buffers,
            texture_allocation_ids,
            texture_stable_keys,
            texture_bindings,
            buffer_bindings,
            detail_timings,
            detail_counts,
            detail_order,
        }
    }

    pub fn viewport(&mut self) -> &mut Viewport {
        self.viewport
    }

    pub fn record_detail_timing(&mut self, name: &'static str, elapsed_ms: f64) {
        if !self.viewport.debug_options().trace_render_time || elapsed_ms <= 0.0 {
            return;
        }
        if !self.detail_timings.contains_key(&name) {
            self.detail_order.push(name);
        }
        *self.detail_timings.entry(name).or_insert(0.0) += elapsed_ms;
        *self.detail_counts.entry(name).or_insert(0) += 1;
    }

    pub fn record_detail_count(&mut self, name: &'static str) {
        if !self.viewport.debug_options().trace_render_time {
            return;
        }
        if !self.detail_timings.contains_key(&name) {
            self.detail_order.push(name);
        }
        self.detail_timings.entry(name).or_insert(0.0);
        *self.detail_counts.entry(name).or_insert(0) += 1;
    }
}

impl_frame_resource_context!(ComputeRecordContext);

pub struct TransferRecordContext<'ctx, 'res> {
    pub(crate) viewport: &'ctx mut Viewport,
    pub(crate) textures: &'res [TextureDesc],
    pub(crate) buffers: &'res [BufferDesc],
    texture_allocation_ids: &'res FxHashMap<TextureHandle, AllocationId>,
    texture_stable_keys: &'res FxHashMap<TextureHandle, PersistentTextureKey>,
    texture_bindings: &'res TextureBindings,
    buffer_bindings: &'res BufferAllocations,
    detail_timings: &'ctx mut FxHashMap<&'static str, f64>,
    detail_counts: &'ctx mut FxHashMap<&'static str, usize>,
    detail_order: &'ctx mut Vec<&'static str>,
}

impl<'ctx, 'res> TransferRecordContext<'ctx, 'res> {
    pub(crate) fn new(record: &'ctx mut RecordContext<'_, 'res>) -> Self {
        let RecordContext {
            viewport,
            textures,
            buffers,
            texture_allocation_ids,
            texture_stable_keys,
            texture_bindings,
            buffer_bindings,
            detail_timings,
            detail_counts,
            detail_order,
            execution_failed: _,
        } = record;
        Self {
            viewport,
            textures,
            buffers,
            texture_allocation_ids,
            texture_stable_keys,
            texture_bindings,
            buffer_bindings,
            detail_timings,
            detail_counts,
            detail_order,
        }
    }

    pub fn viewport(&mut self) -> &mut Viewport {
        self.viewport
    }

    pub fn record_detail_timing(&mut self, name: &'static str, elapsed_ms: f64) {
        if !self.viewport.debug_options().trace_render_time || elapsed_ms <= 0.0 {
            return;
        }
        if !self.detail_timings.contains_key(&name) {
            self.detail_order.push(name);
        }
        *self.detail_timings.entry(name).or_insert(0.0) += elapsed_ms;
        *self.detail_counts.entry(name).or_insert(0) += 1;
    }

    pub fn record_detail_count(&mut self, name: &'static str) {
        if !self.viewport.debug_options().trace_render_time {
            return;
        }
        if !self.detail_timings.contains_key(&name) {
            self.detail_order.push(name);
        }
        self.detail_timings.entry(name).or_insert(0.0);
        *self.detail_counts.entry(name).or_insert(0) += 1;
    }
}

impl_frame_resource_context!(TransferRecordContext);

#[derive(Debug)]
pub enum FrameGraphError {
    MissingInput(&'static str),
    MissingOutput(&'static str),
    MultipleWriters,
    Validation(String),
    CyclicDependency,
    MissingRootPass,
    NotCompiled,
    Execution(String),
    /// A recoverable surface acquisition failure; no commands were submitted.
    SurfaceUnavailable,
}

/// Counters for a cache's lifetime. Incremented with `Relaxed` atomics so the
/// overhead is ~2ns per access; kept in every build so stats work in release.
pub struct CacheStats {
    pub name: &'static str,
    pub hits: AtomicU64,
    pub misses: AtomicU64,
    pub evictions: AtomicU64,
}

impl CacheStats {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            evictions: AtomicU64::new(0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CacheStatSnapshot {
    pub name: &'static str,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}

impl CacheStatSnapshot {
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 {
            0.0
        } else {
            self.hits as f64 / total as f64
        }
    }
}

fn cache_stats_registry() -> &'static Mutex<Vec<&'static CacheStats>> {
    static REGISTRY: OnceLock<Mutex<Vec<&'static CacheStats>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn register_cache_stats(stats: &'static CacheStats) {
    cache_stats_registry().lock().unwrap().push(stats);
}

pub fn dump_cache_stats() -> Vec<CacheStatSnapshot> {
    cache_stats_registry()
        .lock()
        .unwrap()
        .iter()
        .map(|s| CacheStatSnapshot {
            name: s.name,
            hits: s.hits.load(Ordering::Relaxed),
            misses: s.misses.load(Ordering::Relaxed),
            evictions: s.evictions.load(Ordering::Relaxed),
        })
        .collect()
}

pub struct ResourceCache<T> {
    store: FxHashMap<u64, T>,
    scopes: FxHashMap<u64, ResourceCache<T>>,
    stats: Option<&'static CacheStats>,
}

impl<T> ResourceCache<T> {
    pub fn new() -> Self {
        Self {
            store: FxHashMap::default(),
            scopes: FxHashMap::default(),
            stats: None,
        }
    }

    pub fn with_stats(stats: &'static CacheStats) -> Self {
        Self {
            store: FxHashMap::default(),
            scopes: FxHashMap::default(),
            stats: Some(stats),
        }
    }

    pub fn clear(&mut self) {
        for scope in self.scopes.values_mut() {
            scope.clear();
        }
        self.scopes.clear();
        if let Some(stats) = self.stats {
            stats
                .evictions
                .fetch_add(self.store.len() as u64, Ordering::Relaxed);
        }
        self.store.clear();
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&u64, &mut T) -> bool) {
        let before = self.store.len();
        self.store.retain(|key, value| keep(key, value));
        if let Some(stats) = self.stats {
            stats.evictions.fetch_add(
                before.saturating_sub(self.store.len()) as u64,
                Ordering::Relaxed,
            );
        }
    }

    pub fn get_or_insert_with<F: FnOnce() -> T>(&mut self, key: u64, create: F) -> &mut T {
        if let Some(stats) = self.stats {
            if self.store.contains_key(&key) {
                stats.hits.fetch_add(1, Ordering::Relaxed);
            } else {
                stats.misses.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.store.entry(key).or_insert_with(create)
    }

    /// The viewport owns a unique, non-recycled scope. Numeric backend object
    /// IDs can collide across Instances, so they cannot partition these resources.
    pub(crate) fn get_or_insert_scoped_with<F: FnOnce() -> T>(
        &mut self,
        scope: u64,
        key: u64,
        create: F,
    ) -> &mut T {
        let stats = self.stats;
        self.scopes
            .entry(scope)
            .or_insert_with(|| match stats {
                Some(stats) => Self::with_stats(stats),
                None => Self::new(),
            })
            .get_or_insert_with(key, create)
    }

    pub(crate) fn clear_scope(&mut self, scope: u64) {
        if let Some(mut resources) = self.scopes.remove(&scope) {
            resources.clear();
        }
    }

    pub fn len(&self) -> usize {
        self.store.len() + self.scopes.values().map(Self::len).sum::<usize>()
    }
}

impl<T> Default for ResourceCache<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Declares a process-wide `ResourceCache<T>` accessor fn.
///
/// Native: `static OnceLock<Mutex<...>>`, shared across threads.
/// wasm32: `thread_local! RefCell<Option<...>>`, because wgpu resource types
/// wrap `Rc<RefCell<..>>` on the Web backend and are therefore `!Send`/`!Sync`.
#[macro_export]
macro_rules! static_resource_cache {
    (
        fn $fn_name:ident -> ResourceCache<$cache_ty:ty> = stats($stats_name:literal)
    ) => {
        fn $fn_name<__R>(
            f: impl FnOnce(&mut $crate::view::frame_graph::ResourceCache<$cache_ty>) -> __R,
        ) -> __R {
            static STATS: $crate::view::frame_graph::CacheStats =
                $crate::view::frame_graph::CacheStats::new($stats_name);

            #[cfg(not(target_arch = "wasm32"))]
            {
                static CACHE: ::std::sync::OnceLock<
                    ::std::sync::Mutex<$crate::view::frame_graph::ResourceCache<$cache_ty>>,
                > = ::std::sync::OnceLock::new();
                let cache = CACHE.get_or_init(|| {
                    $crate::view::frame_graph::register_cache_stats(&STATS);
                    ::std::sync::Mutex::new($crate::view::frame_graph::ResourceCache::with_stats(
                        &STATS,
                    ))
                });
                f(&mut cache.lock().unwrap())
            }
            #[cfg(target_arch = "wasm32")]
            {
                ::std::thread_local! {
                    static CACHE: ::std::cell::RefCell<
                        ::std::option::Option<
                            $crate::view::frame_graph::ResourceCache<$cache_ty>,
                        >,
                    > = const { ::std::cell::RefCell::new(None) };
                }
                CACHE.with(|c| {
                    let mut borrowed = c.borrow_mut();
                    if borrowed.is_none() {
                        $crate::view::frame_graph::register_cache_stats(&STATS);
                        *borrowed =
                            Some($crate::view::frame_graph::ResourceCache::with_stats(&STATS));
                    }
                    f(borrowed.as_mut().unwrap())
                })
            }
        }
    };
}

#[cfg(test)]
mod tests;
