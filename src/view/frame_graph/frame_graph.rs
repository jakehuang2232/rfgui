mod depth_stencil_store;
mod rewrite;
#[allow(dead_code, reason = "frames still compile and execute the graph above")]
pub(crate) mod scheduled;
mod texture_slots;
use depth_stencil_store::DepthStencilStores;
use texture_slots::{SlotDesc, TextureSharing};
pub use rewrite::ExternalTextureBinding;
use rewrite::TextureBindings;

#[cfg(test)]
pub(crate) mod execution_failure_test_support;

use crate::time::Instant;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use super::buffer_resource::{BufferDesc, BufferHandle};
use super::builder::{PassBuilderState, PassDeclarations};
use super::render_command::CommandList;
use super::texture_resource::{TextureDesc, TextureHandle};
use crate::view::render_pass::draw_rect_pass::{DrawRectPass, RectRunPass};
use crate::view::render_pass::render_target::{
    TextureRef, render_target_attachment_view, render_target_msaa_view, render_target_ref,
    render_target_view,
};
use crate::view::render_pass::texture_composite_pass::{
    TextureCompositePass, TextureCompositeRunPass,
};
use crate::view::render_pass::{
    ComputeCtx, ComputePass, ComputePassWrapper, GraphicsCtx, GraphicsPass, GraphicsPassWrapper,
    PassNodeDyn, TransferCtx, TransferPass, TransferPassWrapper,
};
use crate::view::viewport::{BufferPoolSlot, Viewport};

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
pub enum AllocationClass {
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
pub enum RetainedTextureRole {
    GpuSourceColor,
    TransformedColor,
    TransformedDepthStencil,
    IsolationColor,
    IsolationDepthStencil,
    ScrollContentColor,
    ScrollContentDepthStencil,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PersistentTextureKey {
    Generic(u64),
    /// A cached shadow coverage template, shared by every shadow it fits.
    ShadowTemplate(crate::view::render_pass::shadow_module::ShadowTemplateKey),
    /// What a target of the scene shows. Its depth and stencil are not kept.
    SceneTarget(u64),
    Retained {
        role: RetainedTextureRole,
        stable_id: u64,
    },
    /// One persistent tile of an offset-zero scroll-content raster.
    /// The coordinate stays structural instead of being hashed into the
    /// content stable ID.
    RetainedScrollContentTile {
        role: RetainedTextureRole,
        stable_id: u64,
        column: u32,
        row: u32,
    },
}

impl PersistentTextureKey {
    pub const fn retained(role: RetainedTextureRole, stable_id: u64) -> Self {
        Self::Retained { role, stable_id }
    }

    pub const fn retained_scroll_content_tile(
        role: RetainedTextureRole,
        stable_id: u64,
        column: u32,
        row: u32,
    ) -> Option<Self> {
        match role {
            RetainedTextureRole::ScrollContentColor
            | RetainedTextureRole::ScrollContentDepthStencil => {
                Some(Self::RetainedScrollContentTile {
                    role,
                    stable_id,
                    column,
                    row,
                })
            }
            _ => None,
        }
    }

    pub const fn depth_stencil(self) -> Option<Self> {
        let (role, stable_id, tile) = match self {
            Self::Retained { role, stable_id } => (role, stable_id, None),
            Self::RetainedScrollContentTile {
                role,
                stable_id,
                column,
                row,
            } => (role, stable_id, Some((column, row))),
            Self::Generic(_) | Self::ShadowTemplate(_) | Self::SceneTarget(_) => return None,
        };
        let role = match role {
            RetainedTextureRole::TransformedColor => RetainedTextureRole::TransformedDepthStencil,
            RetainedTextureRole::IsolationColor => RetainedTextureRole::IsolationDepthStencil,
            RetainedTextureRole::ScrollContentColor => {
                RetainedTextureRole::ScrollContentDepthStencil
            }
            _ => return None,
        };
        match tile {
            Some((column, row)) => Self::retained_scroll_content_tile(role, stable_id, column, row),
            None => Some(Self::Retained { role, stable_id }),
        }
    }
}

fn is_failed_execution_retained_color_key(key: PersistentTextureKey) -> bool {
    matches!(
        key,
        PersistentTextureKey::Retained {
            role: RetainedTextureRole::GpuSourceColor
                | RetainedTextureRole::TransformedColor
                | RetainedTextureRole::ScrollContentColor,
            ..
        } | PersistentTextureKey::RetainedScrollContentTile {
            role: RetainedTextureRole::ScrollContentColor,
            ..
        }
    )
}

#[cfg(test)]
mod scroll_content_retained_key_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AllocationOwner {
    AllocatorManaged,
    ExternalOwned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExternalResource {
    Surface,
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
    pub kind: ResourceKind,
    pub allocation_class: AllocationClass,
    pub lifetime: ResourceLifetime,
}

impl ResourceMetadata {
    fn transient(kind: ResourceKind, allocation_class: AllocationClass) -> Self {
        Self {
            stable_key: None,
            kind,
            allocation_class,
            lifetime: ResourceLifetime::Transient,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceAccess {
    Read,
    Write,
    Modify,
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

impl ResourceUsage {
    pub fn effective_access(self) -> ResourceAccess {
        match self {
            ResourceUsage::Produced
            | ResourceUsage::BufferWrite
            | ResourceUsage::ColorAttachmentWrite
            | ResourceUsage::DepthWrite
            | ResourceUsage::StencilWrite
            | ResourceUsage::CopyDst
            | ResourceUsage::StorageWrite => ResourceAccess::Write,
            ResourceUsage::SampledRead
            | ResourceUsage::DepthRead
            | ResourceUsage::StencilRead
            | ResourceUsage::CopySrc
            | ResourceUsage::UniformRead
            | ResourceUsage::VertexRead
            | ResourceUsage::IndexRead
            | ResourceUsage::StorageRead => ResourceAccess::Read,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextureAspectState {
    Read,
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextureResourceState {
    Undefined,
    Sampled,
    ColorAttachment,
    DepthStencilAttachment {
        depth: Option<TextureAspectState>,
        stencil: Option<TextureAspectState>,
    },
    StorageRead,
    StorageWrite,
    CopySrc,
    CopyDst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BufferResourceState {
    Undefined,
    Written,
    UniformRead,
    VertexRead,
    IndexRead,
    StorageRead,
    StorageWrite,
    CopySrc,
    CopyDst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceState {
    Texture(TextureResourceState),
    Buffer(BufferResourceState),
}

impl ResourceState {
    fn undefined(kind: ResourceKind) -> Self {
        match kind {
            ResourceKind::Texture => Self::Texture(TextureResourceState::Undefined),
            ResourceKind::Buffer => Self::Buffer(BufferResourceState::Undefined),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PassResourceUsage {
    pub resource: ResourceHandle,
    pub usage: ResourceUsage,
    pub read_version: Option<ResourceVersionId>,
    pub write_version: Option<ResourceVersionId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureVersionId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BufferVersionId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceVersionId {
    Texture(TextureVersionId),
    Buffer(BufferVersionId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProducedVersion {
    pub resource: ResourceHandle,
    pub version: ResourceVersionId,
    pub producer_pass_index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConsumedVersion {
    pub resource: ResourceHandle,
    pub version: ResourceVersionId,
    pub consumer_pass_index: usize,
    pub usage: ResourceUsage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledPassResourceTransition {
    pub resource: ResourceHandle,
    pub before: ResourceState,
    pub after: ResourceState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledResourceTransition {
    pub resource: ResourceHandle,
    pub pass_index: usize,
    pub execution_index: usize,
    pub before: ResourceState,
    pub after: ResourceState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledResourceTimeline {
    pub resource: ResourceHandle,
    pub initial_state: ResourceState,
    pub transitions: Vec<CompiledResourceTransition>,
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
pub enum ViewportPolicy {
    FixedToTarget,
    #[default]
    Dynamic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ScissorPolicy {
    Disabled,
    #[default]
    Dynamic,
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
    pub viewport_policy: ViewportPolicy,
    pub scissor_policy: ScissorPolicy,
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
            viewport_policy: ViewportPolicy::Dynamic,
            scissor_policy: ScissorPolicy::Dynamic,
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
    /// Nothing is known; the compiler assumes any alpha may be written.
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

/// The window surface the frame presents to, as the compiler needs it to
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct TopologyGraphicsColorAttachment {
    target: AttachmentTarget,
    /// The clear color as bits.
    load_op: AttachmentLoadOp<[u64; 4]>,
    store_op: AttachmentStoreOp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TopologyDepthAspect {
    /// The clear depth as bits.
    load_op: AttachmentLoadOp<u32>,
    store_op: AttachmentStoreOp,
    usage: ResourceUsage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TopologyStencilAspect {
    load_op: AttachmentLoadOp<u32>,
    store_op: AttachmentStoreOp,
    usage: ResourceUsage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TopologyDepthStencilAttachment {
    target: AttachmentTarget,
    depth: Option<TopologyDepthAspect>,
    stencil: Option<TopologyStencilAspect>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TopologyPassDetails {
    Graphics {
        color_attachments: Vec<TopologyGraphicsColorAttachment>,
        depth_stencil_attachment: Option<TopologyDepthStencilAttachment>,
        sample_count: SampleCountPolicy,
        viewport_policy: ViewportPolicy,
        scissor_policy: ScissorPolicy,
        merge_policy: GraphicsPassMergePolicy,
        requirements: GraphicsPipelineRequirements,
        color_alpha_effect: ColorAlphaEffect,
        full_target_copy: Option<FullTargetCopy>,
    },
    Compute,
    Transfer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TopologyPassSignature {
    name: &'static str,
    kind: PassKind,
    details: TopologyPassDetails,
    usages: Vec<(ResourceHandle, ResourceUsage)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TopologyBufferDescriptor {
    size: u64,
    usage: wgpu::BufferUsages,
    label: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TopologySignature {
    passes: Vec<TopologyPassSignature>,
    external_sinks: Vec<ExternalSink>,
    textures: Vec<TextureDesc>,
    texture_metadata: Vec<ResourceMetadata>,
    buffers: Vec<TopologyBufferDescriptor>,
    buffer_metadata: Vec<ResourceMetadata>,
    texture_attachment_pairs: Vec<(TextureHandle, AttachmentTarget)>,
    surface_desc: Option<SurfaceDesc>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TopologyCacheKey {
    pub(crate) hash: u64,
    signature: TopologySignature,
}

mod topology_diagnostics;

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FramePassTestPayload {
    Clear(crate::view::render_pass::clear_pass::ClearPassTestSnapshot),
    DrawRect(crate::view::render_pass::draw_rect_pass::RectPassTestSnapshot),
    PreparedText(crate::view::render_pass::text_pass::TextPreparedPassTestSnapshot),
    TextureComposite(
        crate::view::render_pass::texture_composite_pass::TextureCompositePassTestSnapshot,
    ),
    CompositeLayer(crate::view::render_pass::composite_layer_pass::CompositeLayerPassTestSnapshot),
    ShadowFill(crate::view::render_pass::shadow_module::ShadowFillPassTestSnapshot),
    PresentSurface(crate::view::render_pass::present_surface_pass::PresentSurfacePassTestSnapshot),
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrameGraphTestSnapshot {
    topology: TopologySignature,
    execution_order: Vec<usize>,
    culled_passes: Vec<usize>,
    pass_payloads: Vec<FramePassTestPayload>,
}

#[cfg(test)]
impl FrameGraphTestSnapshot {
    pub(crate) fn pass_payloads(&self) -> &[FramePassTestPayload] {
        &self.pass_payloads
    }
}

fn topology_color_attachment(
    attachment: &GraphicsColorAttachmentDescriptor,
) -> TopologyGraphicsColorAttachment {
    TopologyGraphicsColorAttachment {
        target: attachment.target,
        load_op: attachment.load_op.map(|color| color.map(f64::to_bits)),
        store_op: attachment.store_op,
    }
}

fn topology_depth_stencil_attachment(
    attachment: GraphicsDepthStencilAttachmentDescriptor,
) -> TopologyDepthStencilAttachment {
    TopologyDepthStencilAttachment {
        target: attachment.target,
        depth: attachment.depth.map(|depth| TopologyDepthAspect {
            load_op: depth.load_op.map(f32::to_bits),
            store_op: depth.store_op,
            usage: depth.usage,
        }),
        stencil: attachment.stencil.map(|stencil| TopologyStencilAspect {
            load_op: stencil.load_op,
            store_op: stencil.store_op,
            usage: stencil.usage,
        }),
    }
}

fn topology_pass_details(details: &PassDetails) -> TopologyPassDetails {
    match details {
        PassDetails::Graphics(graphics) => TopologyPassDetails::Graphics {
            color_attachments: graphics
                .color_attachments
                .iter()
                .map(topology_color_attachment)
                .collect(),
            depth_stencil_attachment: graphics
                .depth_stencil_attachment
                .map(topology_depth_stencil_attachment),
            sample_count: graphics.sample_count,
            viewport_policy: graphics.viewport_policy,
            scissor_policy: graphics.scissor_policy,
            merge_policy: graphics.merge_policy,
            requirements: graphics.requirements,
            color_alpha_effect: graphics.color_alpha_effect,
            full_target_copy: graphics.full_target_copy,
        },
        PassDetails::Compute(_) => TopologyPassDetails::Compute,
        PassDetails::Transfer(_) => TopologyPassDetails::Transfer,
    }
}

impl TopologyPassDetails {
    fn matches_live(&self, details: &PassDetails) -> bool {
        match (self, details) {
            (
                Self::Graphics {
                    color_attachments,
                    depth_stencil_attachment,
                    sample_count,
                    viewport_policy,
                    scissor_policy,
                    merge_policy,
                    requirements,
                    color_alpha_effect,
                    full_target_copy,
                },
                PassDetails::Graphics(GraphicsPassDescriptor {
                    color_attachments: live_colors,
                    depth_stencil_attachment: live_depth_stencil,
                    sample_count: live_samples,
                    viewport_policy: live_viewport,
                    scissor_policy: live_scissor,
                    merge_policy: live_merge,
                    requirements: live_requirements,
                    color_alpha_effect: live_alpha_effect,
                    full_target_copy: live_full_target_copy,
                }),
            ) => {
                color_attachments.len() == live_colors.len()
                    && color_attachments
                        .iter()
                        .zip(live_colors)
                        .all(|(cached, live)| *cached == topology_color_attachment(live))
                    && *depth_stencil_attachment
                        == live_depth_stencil.map(topology_depth_stencil_attachment)
                    && sample_count == live_samples
                    && viewport_policy == live_viewport
                    && scissor_policy == live_scissor
                    && merge_policy == live_merge
                    && requirements == live_requirements
                    && color_alpha_effect == live_alpha_effect
                    && full_target_copy == live_full_target_copy
            }
            (Self::Compute, PassDetails::Compute(_))
            | (Self::Transfer, PassDetails::Transfer(_)) => true,
            _ => false,
        }
    }
}

impl TopologySignature {
    /// Compare the same canonical inputs as `topology_signature`, without
    /// allocating a second signature just to discard it on a warm hit.
    fn matches_live(&self, graph: &FrameGraph) -> bool {
        // A new signature field must participate in this comparison too.
        let Self {
            passes,
            external_sinks,
            textures,
            texture_metadata,
            buffers,
            buffer_metadata,
            texture_attachment_pairs,
            surface_desc,
        } = self;
        *surface_desc == graph.surface_desc
            && passes.len() == graph.passes.len()
            && passes.iter().zip(&graph.passes).all(|(cached, live)| {
                let TopologyPassSignature {
                    name,
                    kind,
                    details,
                    usages,
                } = cached;
                *name == live.descriptor.name
                    && *kind == live.descriptor.kind
                    && details.matches_live(&live.descriptor.details)
                    && usages.iter().copied().eq(live
                        .usages
                        .iter()
                        .map(|usage| (usage.resource, usage.usage)))
            })
            && *external_sinks == graph.external_sinks
            && *textures == graph.textures
            && *texture_metadata == graph.texture_metadata
            && buffers.iter().copied().eq(graph.buffers.iter().map(|desc| {
                TopologyBufferDescriptor {
                    size: desc.size,
                    usage: desc.usage,
                    label: desc.label,
                }
            }))
            && *buffer_metadata == graph.buffer_metadata
            && texture_attachment_pairs.len() == graph.texture_attachment_pairs.len()
            && texture_attachment_pairs
                .iter()
                .all(|(color, depth)| graph.texture_attachment_pairs.get(color) == Some(depth))
    }
}

#[derive(Clone, Debug)]
pub struct CompiledPass {
    pub original_index: usize,
    pub name: &'static str,
    pub descriptor: PassDescriptor,
    pub dependencies: Vec<usize>,
    pub resource_usages: Vec<PassResourceUsage>,
    pub input_versions: Vec<ConsumedVersion>,
    pub output_versions: Vec<ProducedVersion>,
    pub resource_transitions: Vec<CompiledPassResourceTransition>,
    pub is_root: bool,
}

#[derive(Clone, Debug)]
pub struct CompiledResource {
    pub handle: ResourceHandle,
    pub stable_key: Option<PersistentTextureKey>,
    pub kind: ResourceKind,
    pub allocation_class: AllocationClass,
    pub lifetime: ResourceLifetime,
    pub first_use_pass_index: usize,
    pub last_use_pass_index: usize,
    pub producer_passes: Vec<usize>,
    pub consumer_passes: Vec<usize>,
    pub allocation_id: Option<AllocationId>,
    pub allocation_owner: AllocationOwner,
    /// The external target this texture is rendered into instead of an
    /// allocation of its own.
    pub external_binding: Option<ExternalTextureBinding>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureAllocationPlanEntry {
    pub allocation_id: AllocationId,
    pub owner: AllocationOwner,
    pub resources: Vec<TextureHandle>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferAllocationPlanEntry {
    pub allocation_id: AllocationId,
    pub owner: AllocationOwner,
    pub resources: Vec<BufferHandle>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalAllocationPlanEntry {
    pub resource: ExternalResource,
    pub owner: AllocationOwner,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllocationPlan {
    pub texture_allocations: Vec<TextureAllocationPlanEntry>,
    pub buffer_allocations: Vec<BufferAllocationPlanEntry>,
    pub external_resources: Vec<ExternalAllocationPlanEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RenderPassCompatibleColorAttachment {
    pub target: AttachmentTarget,
    pub resolve_target: Option<AttachmentTarget>,
    /// The clear color as bits.
    pub load_op: AttachmentLoadOp<[u64; 4]>,
    pub store_op: AttachmentStoreOp,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RenderPassCompatibleDepthAspect {
    /// The clear depth as bits.
    pub load_op: AttachmentLoadOp<u32>,
    pub store_op: AttachmentStoreOp,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RenderPassCompatibleStencilAspect {
    pub load_op: AttachmentLoadOp<u32>,
    pub store_op: AttachmentStoreOp,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RenderPassCompatibilityKey {
    pub color_attachments: Vec<RenderPassCompatibleColorAttachment>,
    pub depth_stencil_attachment: Option<(
        AttachmentTarget,
        Option<RenderPassCompatibleDepthAspect>,
        Option<RenderPassCompatibleStencilAspect>,
    )>,
    pub sample_count: SampleCountPolicy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RenderPassGroup {
    pub pass_indices: Vec<usize>,
    pub compatibility: RenderPassCompatibilityKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CompiledExecuteStep {
    GraphicsPass {
        pass_index: usize,
        /// The pass's own render-pass shape, from its compiled descriptor.
        compatibility: RenderPassCompatibilityKey,
    },
    GraphicsPassGroup(RenderPassGroup),
    ComputePass { pass_index: usize },
    TransferPass { pass_index: usize },
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ExecutionPlan {
    pub ordered_passes: Vec<usize>,
    pub steps: Vec<CompiledExecuteStep>,
}

#[derive(Clone, Debug, Default)]
pub struct CompiledGraph {
    pub passes: Vec<CompiledPass>,
    pub resources: Vec<CompiledResource>,
    /// The declared sinks as they apply after graph rewrites: a sink on an
    /// eliminated pass targets the pass promoted in its place.
    pub external_sinks: Vec<ExternalSink>,
    pub allocation_plan: AllocationPlan,
    pub culled_passes: Vec<usize>,
    pub(crate) execution_plan: ExecutionPlan,
    pub resource_transitions: Vec<CompiledResourceTransition>,
    pub resource_timelines: Vec<CompiledResourceTimeline>,
    texture_allocation_ids: FxHashMap<TextureHandle, AllocationId>,
    buffer_bindings: BufferAllocations,
    texture_stable_keys: FxHashMap<TextureHandle, PersistentTextureKey>,
    /// Textures the compiler rendered into an external target instead of
    /// allocating them.
    texture_bindings: TextureBindings,
    depth_stencil_stores: DepthStencilStores,
}

#[derive(Clone)]
enum ExecuteStep {
    GraphicsPass {
        index: usize,
        compatibility: RenderPassCompatibilityKey,
    },
    GraphicsPassGroup(RenderPassGroup),
    ComputePass { index: usize },
    TransferPass { index: usize },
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
    compiled_graph: Option<CompiledGraph>,
    order: Vec<usize>,
    compiled: bool,
    build_errors: Vec<FrameGraphError>,
    execute_steps: Vec<ExecuteStep>,
    /// The last pass while it is a rectangle run that later rectangles may
    /// still join.
    open_rect_run: Option<usize>,
    /// The last pass while it is a texture composite run that later
    /// composites may still join.
    open_texture_composite_run: Option<usize>,
    command_lists: scheduled::lists::CommandLists,
}

/// What one logical pass records into a render pass.
#[derive(Clone, Copy)]
enum RecordedPass<'a> {
    /// The index of a pass added to the graph.
    Graph(usize),
    List(&'a CommandList, &'a scheduled::PreparedListPass),
}

#[derive(Clone, Debug, Default)]
pub struct ExecuteProfile {
    pub total_ms: f64,
    pub pass_count: usize,
    pub ordered_passes: Vec<(String, f64, usize)>,
    pub detail_ordered: Vec<(String, f64, usize)>,
}

#[derive(Clone, Debug, Default)]
pub struct CompileCountStat {
    pub label: String,
    pub count: usize,
}

#[derive(Clone, Debug, Default)]
pub struct CompileDegreeStat {
    pub pass_index: usize,
    pub pass_name: String,
    pub degree: usize,
}

#[derive(Clone, Debug, Default)]
pub struct CompileGraphProfile {
    pub total_ms: f64,
    pub build_version_producers_ms: f64,
    pub latest_resource_versions_ms: f64,
    pub discover_sink_passes_ms: f64,
    pub discover_live_passes_ms: f64,
    pub build_live_dependency_graph_ms: f64,
    pub toposort_live_passes_ms: f64,
    pub build_execution_plan_ms: f64,
    pub build_resource_state_timelines_ms: f64,
    pub build_compiled_resources_ms: f64,
    pub assemble_compiled_passes_ms: f64,
    pub sink_pass_count: usize,
    pub live_pass_count: usize,
    pub ordered_pass_count: usize,
    pub execution_step_count: usize,
    pub compiled_resource_count: usize,
    pub culled_pass_count: usize,
    pub live_dependency_edge_count: usize,
    pub graphics_pass_count: usize,
    pub compute_pass_count: usize,
    pub transfer_pass_count: usize,
    pub graphics_step_count: usize,
    pub graphics_group_count: usize,
    pub max_graphics_group_size: usize,
    pub pass_name_counts: Vec<CompileCountStat>,
    pub versioned_resource_counts: Vec<CompileCountStat>,
    pub top_indegree_passes: Vec<CompileDegreeStat>,
    pub top_outdegree_passes: Vec<CompileDegreeStat>,
}

#[derive(Clone, Debug, Default)]
pub struct CompileProfile {
    pub total_ms: f64,
    pub setup_passes_ms: f64,
    /// Hash filtering, full canonical comparison, and signature creation on a miss.
    pub topology_cache_lookup_ms: f64,
    pub annotate_resource_versions_ms: f64,
    pub build_compiled_graph_ms: f64,
    pub prepare_upload_ms: f64,
    pub setup_pass_count: usize,
    pub prepare_pass_count: usize,
    /// Per pass-name (count, total ms) of the prepare phase, sorted by
    /// time descending. Only collected when compile detail tracing is on.
    pub prepare_by_pass_name: Vec<(&'static str, usize, f64)>,
    /// True when `annotate_resource_versions` + `build_compiled_graph` were skipped
    /// because both the hash and full canonical topology matched the prior frame.
    pub topology_cache_hit: bool,
    pub graph: CompileGraphProfile,
}

impl CompiledGraph {
    #[cfg(feature = "renderer-test-support")]
    pub(crate) fn used_persistent_textures(&self) -> FxHashSet<PersistentTextureKey> {
        self.texture_stable_keys.values().copied().collect()
    }
}

impl FrameGraph {
    #[allow(dead_code)] // C4A prepared-surface validation; production dispatch lands in C4B.
    pub(crate) fn contains_texture_handle(&self, handle: TextureHandle) -> bool {
        usize::try_from(handle.0).is_ok_and(|index| index < self.textures.len())
    }

    #[allow(dead_code)] // C4A prepared-surface validation; production dispatch lands in C4B.
    pub(crate) fn texture_desc_for_handle(&self, handle: TextureHandle) -> Option<&TextureDesc> {
        usize::try_from(handle.0)
            .ok()
            .and_then(|index| self.textures.get(index))
    }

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
            compiled_graph: None,
            order: Vec::new(),
            compiled: false,
            build_errors: Vec::new(),
            execute_steps: Vec::new(),
            open_rect_run: None,
            open_texture_composite_run: None,
            command_lists: Default::default(),
        }
    }

    /// Describe the surface the frame presents to. The compiler may then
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
        self.compiled_graph = None;
        self.compiled = false;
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
                            self.compiled_graph = None;
                            self.compiled = false;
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
                            self.compiled_graph = None;
                            self.compiled = false;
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
        self.compiled_graph = None;
        self.compiled = false;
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
        self.compiled_graph = None;
        self.compiled = false;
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
        self.compiled_graph = None;
        self.compiled = false;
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
            kind: ResourceKind::Texture,
            allocation_class: AllocationClass::Texture,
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
            kind: ResourceKind::Texture,
            allocation_class: AllocationClass::Texture,
            lifetime: ResourceLifetime::Persistent,
        });
        super::slot::OutSlot::with_handle(handle)
    }

    #[allow(dead_code)]
    pub(crate) fn declare_buffer_internal<Tag>(
        &mut self,
        desc: BufferDesc,
        lifetime: ResourceLifetime,
        stable_key: Option<u64>,
    ) -> super::slot::OutSlot<super::buffer_resource::BufferResource, Tag> {
        let handle = BufferHandle(self.buffers.len() as u32);
        self.buffers.push(desc);
        self.buffer_metadata.push(ResourceMetadata {
            stable_key: stable_key.map(PersistentTextureKey::Generic),
            kind: ResourceKind::Buffer,
            allocation_class: AllocationClass::Buffer,
            lifetime,
        });
        super::slot::OutSlot::with_handle(handle)
    }

    /// Runs every pass's setup, which declares its resources and usages.
    /// Returns the milliseconds that took.
    fn set_up_passes(&mut self) -> Result<f64, FrameGraphError> {
        self.order.clear();
        self.compiled_graph = None;
        self.compiled = false;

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

    fn compile_profiled_internal(&mut self) -> Result<CompileProfile, FrameGraphError> {
        let compile_started_at = Instant::now();
        let setup_passes_ms = self.set_up_passes()?;

        let annotate_started_at = Instant::now();
        self.annotate_resource_versions();
        let annotate_resource_versions_ms = annotate_started_at.elapsed().as_secs_f64() * 1000.0;

        let build_compiled_graph_started_at = Instant::now();
        let (compiled_graph, graph_profile) = self.build_compiled_graph_profiled(true)?;
        let build_compiled_graph_ms =
            build_compiled_graph_started_at.elapsed().as_secs_f64() * 1000.0;
        self.order = compiled_graph.execution_plan.ordered_passes.clone();
        self.execute_steps = execute_steps_for(&compiled_graph);

        if batch_trace_enabled() {
            self.trace_rect_batches();
        }

        self.compiled_graph = Some(compiled_graph);
        self.compiled = true;
        Ok(CompileProfile {
            total_ms: compile_started_at.elapsed().as_secs_f64() * 1000.0,
            setup_passes_ms,
            topology_cache_lookup_ms: 0.0,
            annotate_resource_versions_ms,
            build_compiled_graph_ms,
            prepare_upload_ms: 0.0,
            setup_pass_count: self.passes.len(),
            prepare_pass_count: 0,
            prepare_by_pass_name: Vec::new(),
            topology_cache_hit: false,
            graph: graph_profile,
        })
    }

    pub fn compile(&mut self) -> Result<(), FrameGraphError> {
        self.compile_profiled_internal().map(|_| ())
    }

    /// Compute a hash of the graph topology after setup() has populated usages.
    /// Covers pass names, kinds, resource usages (excluding annotated versions),
    /// external sinks, and resource counts.
    fn compute_topology_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = rustc_hash::FxHasher::default();
        self.passes.len().hash(&mut hasher);
        for node in &self.passes {
            node.descriptor.name.hash(&mut hasher);
            node.descriptor.kind.hash(&mut hasher);
            node.usages.len().hash(&mut hasher);
            for usage in &node.usages {
                // Hash only the resource+usage pair; read_version/write_version come
                // from annotate_resource_versions() and are not yet populated here.
                usage.resource.hash(&mut hasher);
                usage.usage.hash(&mut hasher);
            }
        }
        self.external_sinks.hash(&mut hasher);
        self.surface_desc.hash(&mut hasher);
        // Hash the (handle index → stable_key) mapping for persistent
        // resources. Pass-internal handle references compile down to a
        // `texture_stable_keys[handle]` lookup; if the mapping reshuffles
        // between frames (e.g. window-order swap changes declaration order
        // so two persistent stable_keys exchange handle indices), a stale
        // cache would resolve a pass's handle to the OLD frame's
        // stable_key — connecting the pass to the wrong physical texture.
        // Folding the mapping into the topology hash forces a recompile
        // exactly when the resolution would otherwise drift.
        self.textures.len().hash(&mut hasher);
        for (idx, metadata) in self.texture_metadata.iter().enumerate() {
            if let Some(stable_key) = metadata.stable_key {
                idx.hash(&mut hasher);
                stable_key.hash(&mut hasher);
            }
        }
        self.buffers.len().hash(&mut hasher);
        for (idx, metadata) in self.buffer_metadata.iter().enumerate() {
            if let Some(stable_key) = metadata.stable_key {
                idx.hash(&mut hasher);
                stable_key.hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    fn topology_signature(&self) -> TopologySignature {
        let passes = self
            .passes
            .iter()
            .map(|node| TopologyPassSignature {
                name: node.descriptor.name,
                kind: node.descriptor.kind,
                details: topology_pass_details(&node.descriptor.details),
                usages: node
                    .usages
                    .iter()
                    .map(|usage| (usage.resource, usage.usage))
                    .collect(),
            })
            .collect();
        let buffers = self
            .buffers
            .iter()
            .map(|desc| TopologyBufferDescriptor {
                size: desc.size,
                usage: desc.usage,
                label: desc.label,
            })
            .collect();
        let mut texture_attachment_pairs = self
            .texture_attachment_pairs
            .iter()
            .map(|(&color, &depth)| (color, depth))
            .collect::<Vec<_>>();
        texture_attachment_pairs.sort_by_key(|(color, _)| color.0);
        TopologySignature {
            passes,
            external_sinks: self.external_sinks.clone(),
            textures: self.textures.clone(),
            texture_metadata: self.texture_metadata.clone(),
            buffers,
            buffer_metadata: self.buffer_metadata.clone(),
            texture_attachment_pairs,
            surface_desc: self.surface_desc,
        }
    }

    fn resolve_topology_cache_key(
        &self,
        cached: Option<TopologyCacheKey>,
    ) -> (TopologyCacheKey, bool) {
        let hash = self.compute_topology_hash();
        if let Some(cached) = cached {
            if cached.hash == hash && cached.signature.matches_live(self) {
                return (cached, true);
            }
        }
        (
            TopologyCacheKey {
                hash,
                signature: self.topology_signature(),
            },
            false,
        )
    }

    /// Run annotate + build_compiled_graph phases; returns the compiled graph and timings.
    fn compile_annotate_and_build(
        &mut self,
        detail: bool,
    ) -> Result<(CompiledGraph, f64, f64, CompileGraphProfile), FrameGraphError> {
        let annotate_started_at = Instant::now();
        self.annotate_resource_versions();
        let annotate_resource_versions_ms = annotate_started_at.elapsed().as_secs_f64() * 1000.0;

        let build_started_at = Instant::now();
        let (compiled_graph, graph_profile) = self.build_compiled_graph_profiled(detail)?;
        let build_compiled_graph_ms = build_started_at.elapsed().as_secs_f64() * 1000.0;

        Ok((
            compiled_graph,
            annotate_resource_versions_ms,
            build_compiled_graph_ms,
            graph_profile,
        ))
    }

    /// Like [`compile_with_upload`] but accepts an optional cached topology key and graph.
    /// The hash is only a fast rejection filter; reuse requires full canonical topology
    /// equality before the expensive annotation and graph-build phases may be skipped.
    /// Leaves the compiled graph installed in `self`; callers can move it
    /// into a cross-frame cache with [`FrameGraph::take_compiled_graph`]
    /// after execution completes.
    pub(crate) fn compile_with_upload_cached(
        &mut self,
        viewport: &mut Viewport,
        cache: Option<(TopologyCacheKey, CompiledGraph)>,
    ) -> Result<(CompileProfile, TopologyCacheKey), FrameGraphError> {
        let compile_started_at = Instant::now();
        let setup_passes_ms = self.set_up_passes()?;

        // Persistent resources remain semantically live while they are
        // declared, even when pass culling removes every current-frame use.
        // Keep every declared persistent pool binding alive even when the
        // current compiled pass chain culls its users.
        viewport.touch_persistent_render_targets(self.declared_persistent_texture_keys());

        // Capture every canonical input that affects CompiledGraph reuse after
        // setup has populated pass descriptors and usages. The hash is not a
        // correctness boundary; full equality below is mandatory.
        let topology_lookup_started_at = Instant::now();
        let (cached_key, cached_graph) = cache.unzip();
        if viewport.debug_options().trace_compile_detail {
            if let Some(previous) = cached_key.as_ref() {
                if !previous.signature.matches_live(self) {
                    eprintln!(
                        "topology-miss {:?}",
                        previous.signature.differences(&self.topology_signature())
                    );
                }
            } else {
                eprintln!("topology-miss cold");
            }
        }
        let (topology_key, topology_cache_hit) = self.resolve_topology_cache_key(cached_key);
        let topology_cache_lookup_ms = topology_lookup_started_at.elapsed().as_secs_f64() * 1000.0;

        // Try to reuse cached CompiledGraph; fall back to full compile on miss.
        let (compiled_graph, annotate_resource_versions_ms, build_compiled_graph_ms, graph_profile) =
            if topology_cache_hit {
                (
                    cached_graph.expect("a reused topology key owns its compiled graph"),
                    0.0_f64,
                    0.0_f64,
                    CompileGraphProfile::default(),
                )
            } else {
                drop(cached_graph);
                self.compile_annotate_and_build(viewport.debug_options().trace_compile_detail)?
            };

        self.order = compiled_graph.execution_plan.ordered_passes.clone();
        self.execute_steps = execute_steps_for(&compiled_graph);

        if batch_trace_enabled() {
            self.trace_rect_batches();
        }

        self.compiled_graph = Some(compiled_graph);
        self.compiled = true;

        // Prepare phase
        #[cfg(feature = "frame-profiling")]
        viewport.profile_frame_phase("prepare");
        let textures = std::mem::take(&mut self.textures);
        let buffers = std::mem::take(&mut self.buffers);
        let compiled_graph = self
            .compiled_graph
            .take()
            .expect("compiled graph should exist");
        let prepare_started_at = Instant::now();
        let mut ctx = PrepareContext::new(viewport, &textures, &buffers, &compiled_graph);
        let prepare_by_pass_name = self.run_prepare_passes(&mut ctx);
        #[cfg(feature = "frame-profiling")]
        ctx.viewport.profile_frame_phase("upload");
        let uploads = flush_frame_uploads(ctx.viewport);
        #[cfg(feature = "frame-profiling")]
        ctx.viewport.profile_frame_phase("compile");
        let prepare_upload_ms = prepare_started_at.elapsed().as_secs_f64() * 1000.0;
        self.textures = textures;
        self.buffers = buffers;
        self.compiled_graph = Some(compiled_graph);

        uploads?;

        let profile = CompileProfile {
            total_ms: compile_started_at.elapsed().as_secs_f64() * 1000.0,
            setup_passes_ms,
            topology_cache_lookup_ms,
            annotate_resource_versions_ms,
            build_compiled_graph_ms,
            prepare_upload_ms,
            setup_pass_count: self.passes.len(),
            prepare_pass_count: self.order.len(),
            prepare_by_pass_name,
            topology_cache_hit,
            graph: graph_profile,
        };

        Ok((profile, topology_key))
    }

    /// Run every pass's prepare; when compile detail tracing is enabled,
    /// aggregate wall time per pass name so hot prepare stages (e.g. text
    /// glyph staging during scrolls) are attributable from the trace.
    fn run_prepare_passes(
        &mut self,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> Vec<(&'static str, usize, f64)> {
        if !ctx.viewport().debug_options().trace_compile_detail {
            for &index in &self.order {
                self.passes[index].pass.prepare(ctx);
            }
            return Vec::new();
        }
        let mut by_name: FxHashMap<&'static str, (usize, f64)> = FxHashMap::default();
        for &index in &self.order {
            let pass = &mut self.passes[index].pass;
            let name = pass.name();
            let started_at = Instant::now();
            pass.prepare(ctx);
            let elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0;
            let entry = by_name.entry(name).or_insert((0, 0.0));
            entry.0 += 1;
            entry.1 += elapsed_ms;
        }
        let mut rows: Vec<(&'static str, usize, f64)> = by_name
            .into_iter()
            .map(|(name, (count, ms))| (name, count, ms))
            .collect();
        rows.sort_by(|a, b| b.2.total_cmp(&a.2));
        rows
    }

    pub fn compile_with_upload(
        &mut self,
        viewport: &mut Viewport,
    ) -> Result<CompileProfile, FrameGraphError> {
        let mut profile = self.compile_profiled_internal()?;
        viewport.touch_persistent_render_targets(self.declared_persistent_texture_keys());
        let textures = std::mem::take(&mut self.textures);
        let buffers = std::mem::take(&mut self.buffers);
        let compiled_graph = self
            .compiled_graph
            .take()
            .expect("compiled graph should exist");
        let prepare_started_at = Instant::now();
        let mut ctx = PrepareContext::new(viewport, &textures, &buffers, &compiled_graph);
        profile.prepare_by_pass_name = self.run_prepare_passes(&mut ctx);
        let uploads = flush_frame_uploads(ctx.viewport);
        profile.prepare_upload_ms = prepare_started_at.elapsed().as_secs_f64() * 1000.0;
        profile.prepare_pass_count = self.order.len();
        profile.total_ms += profile.prepare_upload_ms;
        self.textures = textures;
        self.buffers = buffers;
        self.compiled_graph = Some(compiled_graph);
        uploads?;
        Ok(profile)
    }

    pub fn pass_descriptors(&self) -> Vec<&PassDescriptor> {
        self.passes.iter().map(|node| &node.descriptor).collect()
    }

    /// Prints each rectangle in execution order with its run's render pass
    /// key.
    fn trace_rect_batches(&self) {
        for (pos, &pass_index) in self.order.iter().enumerate() {
            let Some(wrapper) = self.passes[pass_index]
                .pass
                .as_any()
                .downcast_ref::<GraphicsPassWrapper<RectRunPass>>()
            else {
                continue;
            };
            let key = render_pass_compatibility_key(&self.passes[pass_index].descriptor);
            for (rect, name) in wrapper.pass.rect_trace_names().enumerate() {
                eprintln!("[batch][compile] pos={pos} rect={rect} pass={name} key={key:?}");
            }
        }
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

    /// Compile and capture every render-affecting input used by the current
    /// artifact parity corpus. Unknown live pass types fail closed so adding a
    /// new pass can never make a structural comparison silently incomplete.
    #[cfg(test)]
    pub(crate) fn test_compile_snapshot(
        &mut self,
    ) -> Result<FrameGraphTestSnapshot, FrameGraphError> {
        self.compile()?;
        let compiled = self
            .compiled_graph
            .as_ref()
            .expect("successful compile must install a compiled graph");
        let execution_order = compiled
            .passes
            .iter()
            .map(|pass| pass.original_index)
            .collect::<Vec<_>>();
        let culled_passes = compiled.culled_passes.clone();
        let mut pass_payloads = Vec::with_capacity(execution_order.len());
        for &index in &execution_order {
            let node = &self.passes[index];
            if let Some(wrapper) =
                node.pass
                    .as_any()
                    .downcast_ref::<crate::view::render_pass::GraphicsPassWrapper<
                        crate::view::render_pass::ClearPass,
                    >>()
            {
                pass_payloads.push(FramePassTestPayload::Clear(wrapper.pass.test_snapshot()));
                continue;
            }
            if let Some(wrapper) = node
                .pass
                .as_any()
                .downcast_ref::<GraphicsPassWrapper<RectRunPass>>()
            {
                pass_payloads.extend(
                    wrapper
                        .pass
                        .test_snapshots()
                        .map(FramePassTestPayload::DrawRect),
                );
                continue;
            }
            if let Some(wrapper) = node
                .pass
                .as_any()
                .downcast_ref::<crate::view::render_pass::GraphicsPassWrapper<
                    crate::view::render_pass::text_pass::TextPreparedInputPass,
                >>()
            {
                pass_payloads.push(FramePassTestPayload::PreparedText(
                    wrapper.pass.test_snapshot(),
                ));
                continue;
            }
            if let Some(wrapper) = node
                .pass
                .as_any()
                .downcast_ref::<GraphicsPassWrapper<TextureCompositeRunPass>>()
            {
                pass_payloads.extend(
                    wrapper
                        .pass
                        .test_snapshots()
                        .map(FramePassTestPayload::TextureComposite),
                );
                continue;
            }
            if let Some(wrapper) = node
                .pass
                .as_any()
                .downcast_ref::<crate::view::render_pass::GraphicsPassWrapper<
                    crate::view::render_pass::composite_layer_pass::CompositeLayerPass,
                >>()
            {
                pass_payloads.push(FramePassTestPayload::CompositeLayer(
                    wrapper.pass.test_snapshot(),
                ));
                continue;
            }
            if let Some(wrapper) = node
                .pass
                .as_any()
                .downcast_ref::<crate::view::render_pass::GraphicsPassWrapper<
                    crate::view::render_pass::shadow_module::ShadowFillPass,
                >>()
            {
                pass_payloads.push(FramePassTestPayload::ShadowFill(
                    wrapper.pass.test_snapshot(),
                ));
                continue;
            }
            if let Some(wrapper) = node
                .pass
                .as_any()
                .downcast_ref::<crate::view::render_pass::GraphicsPassWrapper<
                    crate::view::render_pass::present_surface_pass::PresentSurfacePass,
                >>()
            {
                pass_payloads.push(FramePassTestPayload::PresentSurface(
                    wrapper.pass.test_snapshot(),
                ));
                continue;
            }
            return Err(FrameGraphError::Validation(format!(
                "strict test snapshot has no payload adapter for live pass {}",
                node.descriptor.name
            )));
        }

        Ok(FrameGraphTestSnapshot {
            topology: self.topology_signature(),
            execution_order,
            culled_passes,
            pass_payloads,
        })
    }

    pub fn compiled_graph(&self) -> Option<&CompiledGraph> {
        self.compiled_graph.as_ref()
    }

    pub(crate) fn take_compiled_graph(&mut self) -> Option<CompiledGraph> {
        self.compiled_graph.take()
    }

    pub fn debug_graphics_split_reasons(&self) -> Vec<String> {
        fn step_label(step: &ExecuteStep, passes: &[PassNode]) -> Option<String> {
            match step {
                ExecuteStep::GraphicsPass { index, .. } => {
                    Some(format!("{}#{}", passes[*index].pass.name(), index))
                }
                ExecuteStep::GraphicsPassGroup(group) => {
                    let first = group.pass_indices.first().copied()?;
                    let last = group.pass_indices.last().copied()?;
                    let first_name = passes[first].pass.name();
                    let last_name = passes[last].pass.name();
                    Some(format!(
                        "{}#{} .. {}#{} ({} passes)",
                        first_name,
                        first,
                        last_name,
                        last,
                        group.pass_indices.len()
                    ))
                }
                _ => None,
            }
        }

        fn step_key(step: &ExecuteStep) -> Option<RenderPassCompatibilityKey> {
            match step {
                ExecuteStep::GraphicsPass { compatibility, .. } => Some(compatibility.clone()),
                ExecuteStep::GraphicsPassGroup(group) => Some(group.compatibility.clone()),
                _ => None,
            }
        }

        fn summarize_attachment_target(
            key: &RenderPassCompatibilityKey,
        ) -> Option<AttachmentTarget> {
            key.color_attachments
                .first()
                .map(|attachment| attachment.target)
        }

        fn split_reasons(
            left: &RenderPassCompatibilityKey,
            right: &RenderPassCompatibilityKey,
        ) -> Vec<String> {
            let mut reasons = Vec::new();
            if left.sample_count != right.sample_count {
                reasons.push(format!(
                    "sample_count {:?} -> {:?}",
                    left.sample_count, right.sample_count
                ));
            }
            if left.color_attachments != right.color_attachments {
                if left.color_attachments.len() != right.color_attachments.len() {
                    reasons.push(format!(
                        "color_attachment_count {} -> {}",
                        left.color_attachments.len(),
                        right.color_attachments.len()
                    ));
                } else {
                    for (idx, (a, b)) in left
                        .color_attachments
                        .iter()
                        .zip(right.color_attachments.iter())
                        .enumerate()
                    {
                        if a.target != b.target {
                            reasons.push(format!(
                                "color[{idx}].target {:?} -> {:?}",
                                a.target, b.target
                            ));
                        }
                        if a.resolve_target != b.resolve_target {
                            reasons.push(format!(
                                "color[{idx}].resolve {:?} -> {:?}",
                                a.resolve_target, b.resolve_target
                            ));
                        }
                        if a.load_op != b.load_op {
                            reasons.push(format!(
                                "color[{idx}].load {:?} -> {:?}",
                                a.load_op, b.load_op
                            ));
                        }
                        if a.store_op != b.store_op {
                            reasons.push(format!(
                                "color[{idx}].store {:?} -> {:?}",
                                a.store_op, b.store_op
                            ));
                        }
                    }
                }
            }
            if left.depth_stencil_attachment != right.depth_stencil_attachment {
                match (
                    left.depth_stencil_attachment.as_ref(),
                    right.depth_stencil_attachment.as_ref(),
                ) {
                    (Some((lt, ld, ls)), Some((rt, rd, rs))) => {
                        if lt != rt {
                            reasons.push(format!("depth_stencil.target {:?} -> {:?}", lt, rt));
                        }
                        if ld != rd {
                            reasons.push(format!("depth {:?} -> {:?}", ld, rd));
                        }
                        if ls != rs {
                            reasons.push(format!("stencil {:?} -> {:?}", ls, rs));
                        }
                    }
                    (None, Some(_)) => reasons.push("depth_stencil none -> some".to_string()),
                    (Some(_), None) => reasons.push("depth_stencil some -> none".to_string()),
                    (None, None) => {}
                }
            }
            reasons
        }

        let mut out = Vec::new();
        let mut previous: Option<(&ExecuteStep, RenderPassCompatibilityKey, String)> = None;
        for step in &self.execute_steps {
            let Some(label) = step_label(step, &self.passes) else {
                previous = None;
                continue;
            };
            let Some(key) = step_key(step) else {
                previous = None;
                continue;
            };
            if let Some((_, prev_key, prev_label)) = &previous
                && prev_key != &key
            {
                let same_target =
                    summarize_attachment_target(prev_key) == summarize_attachment_target(&key);
                let reasons = split_reasons(prev_key, &key);
                let target_note = if same_target {
                    "same_target"
                } else {
                    "different_target"
                };
                out.push(format!(
                    "{target_note}: {}  ->  {} | {}",
                    prev_label,
                    label,
                    reasons.join(", ")
                ));
            }
            previous = Some((step, key, label));
        }
        out
    }

    fn annotate_resource_versions(&mut self) {
        let mut latest_texture_version: FxHashMap<TextureHandle, TextureVersionId> =
            FxHashMap::default();
        let mut latest_buffer_version: FxHashMap<BufferHandle, BufferVersionId> =
            FxHashMap::default();
        let mut version_producers: FxHashMap<ResourceVersionId, usize> = FxHashMap::default();
        let mut consumed_versions: Vec<ConsumedVersion> = Vec::new();
        let mut produced_versions: Vec<ProducedVersion> = Vec::new();
        let mut next_texture_version = 0_u32;
        let mut next_buffer_version = 0_u32;

        for (pass_index, node) in self.passes.iter_mut().enumerate() {
            // Borrow descriptor and usages as separate fields so no clone is needed.
            let descriptor = &node.descriptor;
            for usage in &mut node.usages {
                let (read_version, write_version) = annotate_usage_version(
                    usage.resource,
                    usage.usage,
                    descriptor,
                    &self.texture_metadata,
                    &mut latest_texture_version,
                    &mut latest_buffer_version,
                    &mut next_texture_version,
                    &mut next_buffer_version,
                );
                usage.read_version = read_version;
                usage.write_version = write_version;

                if let Some(version) = read_version {
                    consumed_versions.push(ConsumedVersion {
                        resource: usage.resource,
                        version,
                        consumer_pass_index: pass_index,
                        usage: usage.usage,
                    });
                }
                if let Some(version) = write_version {
                    version_producers.insert(version, pass_index);
                    produced_versions.push(ProducedVersion {
                        resource: usage.resource,
                        version,
                        producer_pass_index: pass_index,
                    });
                }
            }
        }

        let _ = (version_producers, consumed_versions, produced_versions);
    }

    /// `detail` also summarizes the live passes by name, resource and
    /// degree. Only a compile trace reads those, and they cost a string per
    /// pass.
    fn build_compiled_graph_profiled(
        &self,
        detail: bool,
    ) -> Result<(CompiledGraph, CompileGraphProfile), FrameGraphError> {
        let total_started_at = Instant::now();

        let build_version_producers_started_at = Instant::now();
        let version_producers = self.build_version_producers();
        let build_version_producers_ms =
            build_version_producers_started_at.elapsed().as_secs_f64() * 1000.0;

        let latest_resource_versions_started_at = Instant::now();
        let latest_resource_versions = self.latest_resource_versions();
        let latest_resource_versions_ms =
            latest_resource_versions_started_at.elapsed().as_secs_f64() * 1000.0;

        let discover_sink_passes_started_at = Instant::now();
        let sink_passes =
            self.discover_sink_passes(&version_producers, &latest_resource_versions)?;
        let discover_sink_passes_ms =
            discover_sink_passes_started_at.elapsed().as_secs_f64() * 1000.0;

        let discover_live_passes_started_at = Instant::now();
        let mut live_passes = self.discover_live_passes(&sink_passes, &version_producers)?;
        let discover_live_passes_ms =
            discover_live_passes_started_at.elapsed().as_secs_f64() * 1000.0;

        let rewrite_plan =
            self.plan_graph_rewrites(&live_passes, &version_producers, &latest_resource_versions);
        for pass in &rewrite_plan.eliminated_passes {
            live_passes.remove(pass);
        }
        let rewritten_descriptors = self
            .passes
            .iter()
            .map(|node| {
                let mut descriptor = node.descriptor.clone();
                rewrite_plan.apply_to_descriptor(&mut descriptor);
                descriptor
            })
            .collect::<Vec<_>>();

        let build_live_dependency_graph_started_at = Instant::now();
        let (graph_edges, indegree) =
            self.build_live_dependency_graph(&live_passes, &version_producers)?;
        let build_live_dependency_graph_ms = build_live_dependency_graph_started_at
            .elapsed()
            .as_secs_f64()
            * 1000.0;

        let toposort_live_passes_started_at = Instant::now();
        let ordered_passes = self.toposort_live_passes(
            &live_passes,
            &graph_edges,
            &indegree,
            &rewritten_descriptors,
        )?;
        let toposort_live_passes_ms =
            toposort_live_passes_started_at.elapsed().as_secs_f64() * 1000.0;

        let resolve_compiler_managed_attachments_started_at = Instant::now();
        let compiled_descriptors =
            self.resolve_compiler_managed_descriptors(rewritten_descriptors, &ordered_passes);
        let _resolve_compiler_managed_attachments_ms =
            resolve_compiler_managed_attachments_started_at
                .elapsed()
                .as_secs_f64()
                * 1000.0;

        let build_execution_plan_started_at = Instant::now();
        let execution_steps = self.build_execution_plan(&ordered_passes, &compiled_descriptors);
        let build_execution_plan_ms =
            build_execution_plan_started_at.elapsed().as_secs_f64() * 1000.0;

        let build_resource_state_timelines_started_at = Instant::now();
        let (pass_state_transitions, resource_transitions, resource_timelines) =
            self.build_resource_state_timelines(&ordered_passes)?;
        let build_resource_state_timelines_ms = build_resource_state_timelines_started_at
            .elapsed()
            .as_secs_f64()
            * 1000.0;

        let build_compiled_resources_started_at = Instant::now();
        let (resources, allocation_plan, texture_allocation_ids, buffer_bindings) =
            self.build_compiled_resources(
                &live_passes,
                &ordered_passes,
                &compiled_descriptors,
                &rewrite_plan.texture_bindings,
            );
        let build_compiled_resources_ms =
            build_compiled_resources_started_at.elapsed().as_secs_f64() * 1000.0;

        let texture_stable_keys = resources
            .iter()
            .filter_map(|resource| match resource.handle {
                ResourceHandle::Texture(handle) => resource.stable_key.map(|key| (handle, key)),
                _ => None,
            })
            .collect::<FxHashMap<_, _>>();
        let culled_passes = (0..self.passes.len())
            .filter(|index| !live_passes.contains(index))
            .collect::<Vec<_>>();
        let assemble_compiled_passes_started_at = Instant::now();
        let compiled_passes = ordered_passes
            .iter()
            .map(|&index| {
                let mut dependencies = graph_edges[index].iter().copied().collect::<Vec<_>>();
                dependencies.sort_unstable();
                CompiledPass {
                    original_index: index,
                    name: self.passes[index].descriptor.name,
                    descriptor: compiled_descriptors[index].clone(),
                    dependencies,
                    resource_usages: self.passes[index].usages.clone(),
                    input_versions: self.pass_consumed_versions(index),
                    output_versions: self.pass_produced_versions(index),
                    resource_transitions: pass_state_transitions
                        .get(&index)
                        .cloned()
                        .unwrap_or_default(),
                    is_root: sink_passes.contains(&index)
                        || rewrite_plan.promoted_roots.contains_key(&index),
                }
            })
            .collect::<Vec<_>>();
        let assemble_compiled_passes_ms =
            assemble_compiled_passes_started_at.elapsed().as_secs_f64() * 1000.0;

        let external_sinks = rewrite_plan.retarget_sinks(&self.external_sinks);
        let depth_stencil_stores =
            DepthStencilStores::compile(&resources, &compiled_passes, &external_sinks);
        let compiled_graph = CompiledGraph {
            depth_stencil_stores,
            passes: compiled_passes,
            resources,
            external_sinks,
            allocation_plan,
            culled_passes,
            execution_plan: ExecutionPlan {
                ordered_passes,
                steps: execution_steps,
            },
            resource_transitions,
            resource_timelines,
            texture_allocation_ids,
            buffer_bindings,
            texture_stable_keys,
            texture_bindings: rewrite_plan.texture_bindings,
        };
        let profile = CompileGraphProfile {
            total_ms: total_started_at.elapsed().as_secs_f64() * 1000.0,
            build_version_producers_ms,
            latest_resource_versions_ms,
            discover_sink_passes_ms,
            discover_live_passes_ms,
            build_live_dependency_graph_ms,
            toposort_live_passes_ms,
            build_execution_plan_ms,
            build_resource_state_timelines_ms,
            build_compiled_resources_ms,
            assemble_compiled_passes_ms,
            sink_pass_count: sink_passes
                .iter()
                .filter(|pass| !rewrite_plan.eliminated_passes.contains(pass))
                .count()
                + rewrite_plan.promoted_roots.len(),
            live_pass_count: live_passes.len(),
            ordered_pass_count: compiled_graph.execution_plan.ordered_passes.len(),
            execution_step_count: compiled_graph.execution_plan.steps.len(),
            compiled_resource_count: compiled_graph.resources.len(),
            culled_pass_count: compiled_graph.culled_passes.len(),
            live_dependency_edge_count: count_graph_edges(&graph_edges, &live_passes),
            graphics_pass_count: count_live_passes_by_kind(self, &live_passes, PassKind::Graphics),
            compute_pass_count: count_live_passes_by_kind(self, &live_passes, PassKind::Compute),
            transfer_pass_count: count_live_passes_by_kind(self, &live_passes, PassKind::Transfer),
            graphics_step_count: count_graphics_steps(&compiled_graph.execution_plan.steps),
            graphics_group_count: count_graphics_groups(&compiled_graph.execution_plan.steps),
            max_graphics_group_size: max_graphics_group_size(&compiled_graph.execution_plan.steps),
            ..CompileGraphProfile::default()
        };
        let profile = if detail {
            CompileGraphProfile {
                pass_name_counts: summarize_pass_name_counts(self, &live_passes, 8),
                versioned_resource_counts: summarize_versioned_resource_counts(
                    self,
                    &live_passes,
                    8,
                ),
                top_indegree_passes: summarize_degree_counts(self, &live_passes, &indegree, 5),
                top_outdegree_passes: summarize_outdegree_counts(
                    self,
                    &live_passes,
                    &graph_edges,
                    5,
                ),
                ..profile
            }
        } else {
            profile
        };

        Ok((compiled_graph, profile))
    }

    fn discover_sink_passes(
        &self,
        version_producers: &FxHashMap<ResourceVersionId, usize>,
        latest_resource_versions: &FxHashMap<ResourceHandle, ResourceVersionId>,
    ) -> Result<Vec<usize>, FrameGraphError> {
        if self.external_sinks.is_empty() {
            return Ok((0..self.passes.len()).collect());
        }

        let mut sink_passes = Vec::new();
        let mut seen = FxHashSet::default();
        for sink in &self.external_sinks {
            match sink.target {
                ExternalSinkTarget::Pass(pass) => {
                    let index = pass.0;
                    if index >= self.passes.len() {
                        return Err(FrameGraphError::MissingOutput(
                            "external sink references an unknown pass",
                        ));
                    }
                    if seen.insert(index) {
                        sink_passes.push(index);
                    }
                }
                ExternalSinkTarget::Resource(source) => {
                    let Some(version) = latest_resource_versions.get(&source).copied() else {
                        return Err(FrameGraphError::MissingInput(
                            "external sink source has no produced version",
                        ));
                    };
                    let Some(&producer) = version_producers.get(&version) else {
                        return Err(FrameGraphError::MissingInput(
                            "external sink source has no producer",
                        ));
                    };
                    if seen.insert(producer) {
                        sink_passes.push(producer);
                    }
                }
            }
        }

        Ok(sink_passes)
    }

    fn discover_live_passes(
        &self,
        sink_passes: &[usize],
        version_producers: &FxHashMap<ResourceVersionId, usize>,
    ) -> Result<FxHashSet<usize>, FrameGraphError> {
        let mut live = FxHashSet::default();
        let mut stack = sink_passes.to_vec();
        while let Some(pass_index) = stack.pop() {
            if !live.insert(pass_index) {
                continue;
            }
            for usage in &self.passes[pass_index].usages {
                let Some(version) = usage.read_version else {
                    continue;
                };
                if let Some(&producer) = version_producers.get(&version) {
                    if producer != pass_index {
                        stack.push(producer);
                    }
                } else if !self.resource_has_external_input(usage.resource) {
                    return Err(FrameGraphError::MissingInput(
                        "live pass requires a resource version without a producer",
                    ));
                }
            }
        }
        Ok(live)
    }

    fn build_live_dependency_graph(
        &self,
        live_passes: &FxHashSet<usize>,
        version_producers: &FxHashMap<ResourceVersionId, usize>,
    ) -> Result<(Vec<FxHashSet<usize>>, Vec<usize>), FrameGraphError> {
        let mut indegree = vec![0usize; self.passes.len()];
        let mut graph_edges: Vec<FxHashSet<usize>> = vec![FxHashSet::default(); self.passes.len()];

        self.validate_live_passes(live_passes, version_producers)?;

        for &index in live_passes {
            for usage in &self.passes[index].usages {
                let Some(version) = usage.read_version else {
                    continue;
                };
                if let Some(&producer) = version_producers.get(&version)
                    && producer != index
                    && graph_edges[producer].insert(index)
                {
                    indegree[index] += 1;
                }
            }
        }

        Ok((graph_edges, indegree))
    }

    fn validate_live_passes(
        &self,
        live_passes: &FxHashSet<usize>,
        version_producers: &FxHashMap<ResourceVersionId, usize>,
    ) -> Result<(), FrameGraphError> {
        for &index in live_passes {
            validate_pass_descriptor(&self.passes[index].descriptor, &self.textures)?;

            for usage in &self.passes[index].usages {
                let Some(version) = usage.read_version else {
                    continue;
                };
                if version_producers.contains_key(&version) {
                    continue;
                }
                if self.resource_has_external_input(usage.resource) {
                    continue;
                }

                return Err(FrameGraphError::MissingInput(
                    "resource version is consumed before any valid producer",
                ));
            }
        }

        Ok(())
    }

    fn build_version_producers(&self) -> FxHashMap<ResourceVersionId, usize> {
        let mut producers = FxHashMap::default();
        for (pass_index, node) in self.passes.iter().enumerate() {
            for usage in &node.usages {
                if let Some(version) = usage.write_version {
                    producers.insert(version, pass_index);
                }
            }
        }
        producers
    }

    fn latest_resource_versions(&self) -> FxHashMap<ResourceHandle, ResourceVersionId> {
        let mut latest = FxHashMap::default();
        for node in &self.passes {
            for usage in &node.usages {
                if let Some(version) = usage.write_version {
                    latest.insert(usage.resource, version);
                }
            }
        }
        latest
    }

    fn pass_consumed_versions(&self, pass_index: usize) -> Vec<ConsumedVersion> {
        let mut seen = FxHashSet::default();
        let mut versions = Vec::new();
        for usage in &self.passes[pass_index].usages {
            let Some(version) = usage.read_version else {
                continue;
            };
            if seen.insert((usage.resource, version, usage.usage)) {
                versions.push(ConsumedVersion {
                    resource: usage.resource,
                    version,
                    consumer_pass_index: pass_index,
                    usage: usage.usage,
                });
            }
        }
        versions
    }

    fn pass_produced_versions(&self, pass_index: usize) -> Vec<ProducedVersion> {
        let mut seen = FxHashSet::default();
        let mut versions = Vec::new();
        for usage in &self.passes[pass_index].usages {
            let Some(version) = usage.write_version else {
                continue;
            };
            if seen.insert((usage.resource, version)) {
                versions.push(ProducedVersion {
                    resource: usage.resource,
                    version,
                    producer_pass_index: pass_index,
                });
            }
        }
        versions
    }

    fn resource_has_external_input(&self, resource: ResourceHandle) -> bool {
        matches!(
            self.resource_metadata(resource).lifetime,
            ResourceLifetime::Imported | ResourceLifetime::Persistent
        )
    }

    fn compute_batch_anchor_info(
        &self,
        live_passes: &FxHashSet<usize>,
        graph_edges: &[FxHashSet<usize>],
        indegree: &[usize],
        compatibility_keys: &[Option<RenderPassCompatibilityKey>],
    ) -> Vec<BatchAnchorInfo> {
        let analysis_order = topological_order_for_analysis(live_passes, graph_edges, indegree);
        let mut info = vec![BatchAnchorInfo::default(); self.passes.len()];

        for &pass_index in analysis_order.iter().rev() {
            // Find the closest downstream anchor (minimum distance), by index only.
            let mut best_downstream_consumer: Option<usize> = None;
            for &consumer in &graph_edges[pass_index] {
                if !live_passes.contains(&consumer) || info[consumer].anchor_pass_index.is_none() {
                    continue;
                }
                if best_downstream_consumer.is_none_or(|best| {
                    info[consumer].distance_to_anchor < info[best].distance_to_anchor
                }) {
                    best_downstream_consumer = Some(consumer);
                }
            }

            info[pass_index] = if let Some(consumer) = best_downstream_consumer {
                // Propagate the anchor from the downstream consumer (no clone needed).
                BatchAnchorInfo {
                    anchor_pass_index: info[consumer].anchor_pass_index,
                    distance_to_anchor: info[consumer].distance_to_anchor.saturating_add(1),
                }
            } else if is_mergeable_graphics_pass(&self.passes[pass_index].descriptor)
                && compatibility_keys[pass_index].is_some()
            {
                // This pass is itself a mergeable anchor.
                BatchAnchorInfo {
                    anchor_pass_index: Some(pass_index),
                    distance_to_anchor: 0,
                }
            } else {
                BatchAnchorInfo::default()
            };
        }

        info
    }

    fn toposort_live_passes(
        &self,
        live_passes: &FxHashSet<usize>,
        graph_edges: &[FxHashSet<usize>],
        indegree: &[usize],
        descriptors: &[PassDescriptor],
    ) -> Result<Vec<usize>, FrameGraphError> {
        let mut indegree = indegree.to_vec();
        let mut order = Vec::new();
        let mut queue: FxHashSet<usize> = indegree
            .iter()
            .enumerate()
            .filter_map(|(idx, &deg)| {
                if deg == 0 && live_passes.contains(&idx) {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect();

        let compatibility_keys: Vec<Option<RenderPassCompatibilityKey>> = descriptors
            .iter()
            .enumerate()
            .map(|(index, descriptor)| {
                if !live_passes.contains(&index) {
                    return None;
                }
                render_pass_compatibility_key(descriptor)
            })
            .collect();
        let batch_anchor_info = self.compute_batch_anchor_info(
            live_passes,
            graph_edges,
            &indegree,
            &compatibility_keys,
        );
        let mut last_signature: Option<&RenderPassCompatibilityKey> = None;

        while !queue.is_empty() {
            let n = select_next_ready_node(
                &queue,
                &compatibility_keys,
                &batch_anchor_info,
                last_signature,
                graph_edges,
                &indegree,
                live_passes,
            );
            queue.remove(&n);
            order.push(n);
            last_signature = compatibility_keys[n].as_ref();
            for &m in &graph_edges[n] {
                indegree[m] -= 1;
                if indegree[m] == 0 && live_passes.contains(&m) {
                    queue.insert(m);
                }
            }
        }

        if order.len() != live_passes.len() {
            return Err(FrameGraphError::CyclicDependency);
        }

        Ok(order)
    }

    fn build_execution_plan(
        &self,
        order: &[usize],
        descriptors: &[PassDescriptor],
    ) -> Vec<CompiledExecuteStep> {
        let mut steps = Vec::new();
        let mut cursor = 0usize;
        while cursor < order.len() {
            let index = order[cursor];
            match descriptors[index].kind {
                PassKind::Graphics => {
                    let single = |index: usize| CompiledExecuteStep::GraphicsPass {
                        pass_index: index,
                        compatibility: render_pass_descriptor_compatibility(&descriptors[index])
                            .expect("a graphics pass has a render-pass shape"),
                    };
                    let Some(current_key) = render_pass_compatibility_key(&descriptors[index])
                    else {
                        steps.push(single(index));
                        cursor += 1;
                        continue;
                    };
                    let mut pass_indices = vec![index];
                    let mut end = cursor + 1;
                    let mut absorbed_load_variant: Option<RenderPassCompatibilityKey> = None;
                    while end < order.len() {
                        let next_index = order[end];
                        if descriptors[next_index].kind != PassKind::Graphics {
                            break;
                        }
                        let Some(next_key) =
                            render_pass_compatibility_key(&descriptors[next_index])
                        else {
                            break;
                        };
                        let matches_current = current_key == next_key;
                        let matches_absorbed = absorbed_load_variant
                            .as_ref()
                            .is_some_and(|key| key == &next_key);
                        if !matches_current && !matches_absorbed {
                            if absorbed_load_variant.is_none()
                                && can_absorb_leading_clear_pass(&current_key, &next_key)
                            {
                                absorbed_load_variant = Some(next_key);
                            } else {
                                break;
                            }
                        }
                        pass_indices.push(next_index);
                        end += 1;
                    }
                    if pass_indices.len() > 1 {
                        steps.push(CompiledExecuteStep::GraphicsPassGroup(RenderPassGroup {
                            pass_indices,
                            compatibility: current_key,
                        }));
                        cursor = end;
                    } else {
                        steps.push(single(index));
                        cursor += 1;
                    }
                }
                PassKind::Compute => {
                    steps.push(CompiledExecuteStep::ComputePass { pass_index: index });
                    cursor += 1;
                }
                PassKind::Transfer => {
                    steps.push(CompiledExecuteStep::TransferPass { pass_index: index });
                    cursor += 1;
                }
            }
        }
        steps
    }

    fn resolve_compiler_managed_descriptors(
        &self,
        mut descriptors: Vec<PassDescriptor>,
        ordered_passes: &[usize],
    ) -> Vec<PassDescriptor> {
        let mut seen_transient_color_targets = FxHashSet::<TextureHandle>::default();

        for &pass_index in ordered_passes {
            // A copy or storage write gives a transient contents that a later
            // attachment must load.
            let mark_written = |seen: &mut FxHashSet<TextureHandle>| {
                for usage in &self.passes[pass_index].usages {
                    if let (
                        ResourceHandle::Texture(handle),
                        ResourceUsage::CopyDst | ResourceUsage::StorageWrite,
                    ) = (usage.resource, usage.usage)
                    {
                        seen.insert(handle);
                    }
                }
            };
            let PassDetails::Graphics(graphics) = &mut descriptors[pass_index].details else {
                mark_written(&mut seen_transient_color_targets);
                continue;
            };

            // Only the first attachment use of a transient target has no
            // contents to load; a pass clearing it counts as that use.
            for attachment in &mut graphics.color_attachments {
                let AttachmentTarget::Texture(handle) = attachment.target else {
                    continue;
                };
                if self
                    .resource_metadata(ResourceHandle::Texture(handle))
                    .lifetime
                    != ResourceLifetime::Transient
                {
                    continue;
                }
                if seen_transient_color_targets.insert(handle)
                    && attachment.load_op == AttachmentLoadOp::Load
                {
                    attachment.load_op = AttachmentLoadOp::Clear([0.0, 0.0, 0.0, 0.0]);
                }
            }
            mark_written(&mut seen_transient_color_targets);
        }

        descriptors
    }

    fn build_compiled_resources(
        &self,
        live_passes: &FxHashSet<usize>,
        ordered_passes: &[usize],
        descriptors: &[PassDescriptor],
        texture_bindings: &TextureBindings,
    ) -> (
        Vec<CompiledResource>,
        AllocationPlan,
        FxHashMap<TextureHandle, AllocationId>,
        BufferAllocations,
    ) {
        let ordered_positions = ordered_passes
            .iter()
            .enumerate()
            .map(|(order, &pass_index)| (pass_index, order))
            .collect::<FxHashMap<_, _>>();
        let mut resources = FxHashMap::<ResourceHandle, CompiledResource>::default();

        for (pass_index, node) in self.passes.iter().enumerate() {
            if !live_passes.contains(&pass_index) {
                continue;
            }
            let Some(order_index) = ordered_positions.get(&pass_index).copied() else {
                continue;
            };
            let mut producers = FxHashSet::default();
            let mut consumers = FxHashSet::default();
            for usage in &node.usages {
                let resource = usage.resource;
                let metadata = self.resource_metadata(resource);
                let compiled = resources.entry(resource).or_insert(CompiledResource {
                    handle: resource,
                    stable_key: metadata.stable_key,
                    kind: metadata.kind,
                    allocation_class: metadata.allocation_class,
                    lifetime: metadata.lifetime,
                    first_use_pass_index: order_index,
                    last_use_pass_index: order_index,
                    producer_passes: Vec::new(),
                    consumer_passes: Vec::new(),
                    allocation_id: None,
                    allocation_owner: AllocationOwner::AllocatorManaged,
                    external_binding: None,
                });
                compiled.first_use_pass_index = compiled.first_use_pass_index.min(order_index);
                compiled.last_use_pass_index = compiled.last_use_pass_index.max(order_index);
                if usage.write_version.is_some() && producers.insert(resource) {
                    compiled.producer_passes.push(pass_index);
                }
                if usage.read_version.is_some() && consumers.insert(resource) {
                    compiled.consumer_passes.push(pass_index);
                }
            }
        }

        let mut ordered = resources.into_values().collect::<Vec<_>>();
        ordered.sort_by_key(|resource| match resource.handle {
            ResourceHandle::Texture(handle) => (0, handle.0),
            ResourceHandle::Buffer(handle) => (1, handle.0),
        });
        Self::allocate_compiled_resources(
            ordered,
            ordered_passes,
            descriptors,
            texture_bindings,
            |handle| self.slot_desc(handle, TextureSharing::Fitting),
            |handle| Some(self.buffers.get(handle.0 as usize)?.usage),
        )
    }

    /// Plans allocations for `ordered`, which is in handle order, and records
    /// in each resource where it ended up.
    fn allocate_compiled_resources<'a>(
        mut ordered: Vec<CompiledResource>,
        ordered_passes: &[usize],
        descriptors: &[PassDescriptor],
        texture_bindings: &TextureBindings,
        slot_desc: impl Fn(TextureHandle) -> Option<SlotDesc<'a>>,
        buffer_usage: impl Fn(BufferHandle) -> Option<wgpu::BufferUsages>,
    ) -> (
        Vec<CompiledResource>,
        AllocationPlan,
        FxHashMap<TextureHandle, AllocationId>,
        BufferAllocations,
    ) {
        let (allocation_plan, texture_allocation_ids, buffer_bindings) = build_allocation_plan(
            &ordered,
            ordered_passes,
            descriptors,
            texture_bindings,
            slot_desc,
            buffer_usage,
        );

        for resource in &mut ordered {
            match resource.handle {
                ResourceHandle::Texture(handle) => {
                    resource.allocation_id = texture_allocation_ids.get(&handle).copied();
                }
                ResourceHandle::Buffer(handle) => {
                    resource.allocation_id = buffer_bindings.get(&handle).map(|binding| binding.id);
                }
            }
            if let ResourceHandle::Texture(handle) = resource.handle
                && let Some(binding) = texture_bindings.get(&handle)
            {
                resource.external_binding = Some(*binding);
            }
            if resource.lifetime == ResourceLifetime::Imported
                || resource.external_binding.is_some()
            {
                resource.allocation_owner = AllocationOwner::ExternalOwned;
            }
        }

        (
            ordered,
            allocation_plan,
            texture_allocation_ids,
            buffer_bindings,
        )
    }

    fn slot_desc(&self, handle: TextureHandle, sharing: TextureSharing) -> Option<SlotDesc<'_>> {
        let desc = self.textures.get(handle.0 as usize)?;
        Some(SlotDesc::new(desc, sharing))
    }

    fn build_resource_state_timelines(
        &self,
        ordered_passes: &[usize],
    ) -> Result<
        (
            FxHashMap<usize, Vec<CompiledPassResourceTransition>>,
            Vec<CompiledResourceTransition>,
            Vec<CompiledResourceTimeline>,
        ),
        FrameGraphError,
    > {
        let mut current_states = FxHashMap::<ResourceHandle, ResourceState>::default();
        let mut pass_transitions =
            FxHashMap::<usize, Vec<CompiledPassResourceTransition>>::default();
        let mut resource_transitions = Vec::<CompiledResourceTransition>::new();
        let mut timeline_map =
            FxHashMap::<ResourceHandle, Vec<CompiledResourceTransition>>::default();

        for (execution_index, &pass_index) in ordered_passes.iter().enumerate() {
            let per_resource = group_pass_usages_by_resource(&self.passes[pass_index].usages);
            let mut pass_entries = Vec::with_capacity(per_resource.len());

            for (resource, usages) in per_resource {
                let before = current_states.get(&resource).copied().unwrap_or_else(|| {
                    ResourceState::undefined(self.resource_metadata(resource).kind)
                });
                let after = derive_resource_state(
                    self.passes[pass_index].descriptor.name,
                    resource,
                    &usages,
                )?;
                let pass_transition = CompiledPassResourceTransition {
                    resource,
                    before,
                    after,
                };
                let resource_transition = CompiledResourceTransition {
                    resource,
                    pass_index,
                    execution_index,
                    before,
                    after,
                };
                pass_entries.push(pass_transition);
                resource_transitions.push(resource_transition);
                timeline_map
                    .entry(resource)
                    .or_default()
                    .push(resource_transition);
                current_states.insert(resource, after);
            }

            pass_transitions.insert(pass_index, pass_entries);
        }

        let mut resource_timelines = timeline_map
            .into_iter()
            .map(|(resource, transitions)| CompiledResourceTimeline {
                resource,
                initial_state: ResourceState::undefined(self.resource_metadata(resource).kind),
                transitions,
            })
            .collect::<Vec<_>>();
        resource_timelines.sort_by_key(|timeline| resource_sort_key(timeline.resource));

        Ok((pass_transitions, resource_transitions, resource_timelines))
    }

    fn resource_metadata(&self, handle: ResourceHandle) -> ResourceMetadata {
        match handle {
            ResourceHandle::Texture(handle) => self
                .texture_metadata
                .get(handle.0 as usize)
                .copied()
                .unwrap_or_else(|| {
                    ResourceMetadata::transient(ResourceKind::Texture, AllocationClass::Texture)
                }),
            ResourceHandle::Buffer(handle) => self
                .buffer_metadata
                .get(handle.0 as usize)
                .copied()
                .unwrap_or_else(|| {
                    ResourceMetadata::transient(ResourceKind::Buffer, AllocationClass::Buffer)
                }),
        }
    }

    fn describe_resource_handle(&self, handle: ResourceHandle) -> String {
        match handle {
            ResourceHandle::Texture(texture) => format!("tex#{}", texture.0),
            ResourceHandle::Buffer(buffer) => format!("buf#{}", buffer.0),
        }
    }

    pub fn to_dot(&self) -> String {
        fn escape_dot_label(text: &str) -> String {
            text.replace('\\', "\\\\")
                .replace('\"', "\\\"")
                .replace('\n', "\\n")
        }

        fn resource_label(handle: ResourceHandle) -> String {
            match handle {
                ResourceHandle::Texture(h) => format!("tex#{}", h.0),
                ResourceHandle::Buffer(h) => format!("buf#{}", h.0),
            }
        }

        fn resource_node_id(handle: ResourceHandle) -> String {
            match handle {
                ResourceHandle::Texture(h) => format!("r_tex_{}", h.0),
                ResourceHandle::Buffer(h) => format!("r_buf_{}", h.0),
            }
        }

        fn resource_sort_key(handle: ResourceHandle) -> (u8, u32) {
            match handle {
                ResourceHandle::Texture(h) => (0, h.0),
                ResourceHandle::Buffer(h) => (1, h.0),
            }
        }

        let mut resources: FxHashSet<ResourceHandle> = FxHashSet::default();
        let mut write_edges: FxHashSet<(usize, ResourceHandle)> = FxHashSet::default();
        let mut read_edges: FxHashSet<(ResourceHandle, usize)> = FxHashSet::default();
        let mut modify_edges: FxHashSet<(usize, ResourceHandle)> = FxHashSet::default();

        for (index, node) in self.passes.iter().enumerate() {
            for usage in &node.usages {
                resources.insert(usage.resource);
                match usage.usage.effective_access() {
                    ResourceAccess::Read => {
                        read_edges.insert((usage.resource, index));
                    }
                    ResourceAccess::Write => {
                        write_edges.insert((index, usage.resource));
                    }
                    ResourceAccess::Modify => {
                        modify_edges.insert((index, usage.resource));
                    }
                }
            }
        }

        let mut resource_nodes = resources.into_iter().collect::<Vec<_>>();
        resource_nodes.sort_by_key(|handle| resource_sort_key(*handle));
        let mut write_edges = write_edges.into_iter().collect::<Vec<_>>();
        write_edges.sort_by_key(|(from, handle)| (*from, resource_sort_key(*handle)));
        let mut read_edges = read_edges.into_iter().collect::<Vec<_>>();
        read_edges.sort_by_key(|(handle, to)| (resource_sort_key(*handle), *to));
        let mut modify_edges = modify_edges.into_iter().collect::<Vec<_>>();
        modify_edges.sort_by_key(|(from, handle)| (*from, resource_sort_key(*handle)));

        let mut dot = String::new();
        dot.push_str("digraph FrameGraph {\n");
        dot.push_str("  rankdir=LR;\n");
        dot.push_str("  graph [splines=true, ranksep=1.0, nodesep=0.35];\n");
        dot.push_str("  node [fontname=\"Helvetica\"];\n");
        dot.push_str("  edge [fontname=\"Helvetica\"];\n");
        dot.push_str("  node [shape=box, style=rounded];\n");
        // After compiling, show what the compiled plan does with the
        // declared graph: passes that do not run and textures rendered into
        // an external target.
        let culled_passes = self
            .compiled_graph
            .as_ref()
            .map(|compiled| compiled.culled_passes.iter().copied().collect::<FxHashSet<_>>())
            .unwrap_or_default();
        let texture_bindings = self
            .compiled_graph
            .as_ref()
            .map(|compiled| &compiled.texture_bindings);
        for (index, node) in self.passes.iter().enumerate() {
            let label = escape_dot_label(&format!(
                "{}\\n{:?}",
                node.descriptor.name, node.descriptor.kind
            ));
            let style = if culled_passes.contains(&index) {
                ", style=\"rounded,dashed\", fontcolor=\"gray\""
            } else {
                ""
            };
            dot.push_str(&format!("  p{index} [label=\"{index}: {label}\"{style}];\n"));
        }
        dot.push_str("  node [shape=ellipse, style=solid];\n");
        for handle in &resource_nodes {
            let node_id = resource_node_id(*handle);
            let binding = match handle {
                ResourceHandle::Texture(texture) => {
                    texture_bindings.and_then(|bindings| bindings.get(texture))
                }
                ResourceHandle::Buffer(_) => None,
            };
            let label = match binding {
                Some(binding) => escape_dot_label(&format!(
                    "{}\\nbound to {binding:?}",
                    resource_label(*handle)
                )),
                None => escape_dot_label(&resource_label(*handle)),
            };
            dot.push_str(&format!("  {node_id} [label=\"{label}\"];\n"));
        }
        if !self.passes.is_empty() {
            dot.push_str("  { rank=same; ");
            for index in 0..self.passes.len() {
                dot.push_str(&format!("p{index}; "));
            }
            dot.push_str("}\n");
        }
        for (from, handle) in write_edges {
            let node_id = resource_node_id(handle);
            let label = escape_dot_label(&resource_label(handle));
            dot.push_str(&format!(
                "  p{from} -> {node_id} [color=\"red\", fontcolor=\"red\", label=\"{label}\", constraint=false];\n"
            ));
        }
        for (handle, to) in read_edges {
            let node_id = resource_node_id(handle);
            let label = escape_dot_label(&resource_label(handle));
            dot.push_str(&format!(
                "  {node_id} -> p{to} [color=\"blue\", fontcolor=\"blue\", label=\"{label}\", constraint=false];\n"
            ));
        }
        for (from, handle) in modify_edges {
            let node_id = resource_node_id(handle);
            let label = escape_dot_label(&resource_label(handle));
            dot.push_str(&format!(
                "  {node_id} -> p{from} [color=\"purple\", fontcolor=\"purple\", label=\"{label} (modify)\", constraint=false];\n"
            ));
            dot.push_str(&format!(
                "  p{from} -> {node_id} [color=\"purple\", fontcolor=\"purple\", label=\"{label} (modify)\", constraint=false];\n"
            ));
        }
        dot.push_str("}\n");
        dot
    }

    pub(crate) fn execute_profiled(
        &mut self,
        viewport: &mut Viewport,
        collect_timings: bool,
    ) -> Result<ExecuteProfile, FrameGraphError> {
        if !self.compiled {
            return Err(FrameGraphError::NotCompiled);
        }
        let execute_started_at = Instant::now();
        let mut timings = PassTimingCollector::new(collect_timings);
        let textures = std::mem::take(&mut self.textures);
        let buffers = std::mem::take(&mut self.buffers);
        let compiled_graph = self
            .compiled_graph
            .take()
            .expect("compiled graph should exist");
        let mut ctx = RecordContext::new(viewport, &textures, &buffers, &compiled_graph);
        // Take execute_steps out of self so we can call &mut self methods while iterating,
        // then restore it afterward — zero clones, no heap allocations.
        let execute_steps = std::mem::take(&mut self.execute_steps);
        let mut execution_error = None;
        for step in &execute_steps {
            let result = match step {
                ExecuteStep::GraphicsPass {
                    index,
                    compatibility,
                } => self.execute_graphics_pass(*index, compatibility, &mut ctx, &mut timings),
                ExecuteStep::ComputePass { index } => {
                    self.execute_compute_pass(*index, &mut ctx, &mut timings)
                }
                ExecuteStep::TransferPass { index } => {
                    self.execute_transfer_pass(*index, &mut ctx, &mut timings)
                }
                ExecuteStep::GraphicsPassGroup(group) => {
                    self.execute_graphics_group(group, &mut ctx, &mut timings)
                }
            };
            // Inject only after a real execution step succeeded; the normal
            // error cleanup and viewport abort path below remain authoritative.
            #[cfg(test)]
            let result = result.and_then(|()| execution_failure_test_support::after_step());
            if let Err(error) = result {
                execution_error = Some(error);
                break;
            }
        }
        if execution_error.is_some() {
            abandon_execution(ctx.viewport, &compiled_graph);
        }
        self.execute_steps = execute_steps;
        let detail_ordered = ctx.take_detail_timings();
        self.textures = textures;
        self.buffers = buffers;
        self.compiled_graph = Some(compiled_graph);
        if let Some(error) = execution_error {
            return Err(error);
        }
        Ok(ExecuteProfile {
            total_ms: execute_started_at.elapsed().as_secs_f64() * 1000.0,
            pass_count: self.order.len(),
            ordered_passes: timings.finish(),
            detail_ordered,
        })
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

/// Gives up what an execution that stopped partway was to leave behind.
fn abandon_execution(viewport: &mut Viewport, compiled_graph: &CompiledGraph) {
    viewport.finish_gpu_paint_frame(false);
    viewport.finish_shadow_template_frame(false);
    viewport.finish_scene_targets(false);
    let failed_retained_color_keys = compiled_graph
        .texture_stable_keys
        .values()
        .copied()
        .filter(|key| is_failed_execution_retained_color_key(*key));
    for key in failed_retained_color_keys {
        viewport.release_persistent_render_target_pair(key);
    }
}

/// Execution steps for a compiled plan. A lone graphics pass records with
/// its compiled attachments, as a group does.
fn execute_steps_for(compiled_graph: &CompiledGraph) -> Vec<ExecuteStep> {
    compiled_graph
        .execution_plan
        .steps
        .iter()
        .map(|step| match step {
            CompiledExecuteStep::GraphicsPass {
                pass_index,
                compatibility,
            } => ExecuteStep::GraphicsPass {
                index: *pass_index,
                compatibility: compatibility.clone(),
            },
            CompiledExecuteStep::GraphicsPassGroup(group) => {
                ExecuteStep::GraphicsPassGroup(group.clone())
            }
            CompiledExecuteStep::ComputePass { pass_index } => {
                ExecuteStep::ComputePass { index: *pass_index }
            }
            CompiledExecuteStep::TransferPass { pass_index } => {
                ExecuteStep::TransferPass { index: *pass_index }
            }
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
struct BatchAnchorInfo {
    /// Index into the `compatibility_keys` slice of the downstream anchor pass, if any.
    anchor_pass_index: Option<usize>,
    distance_to_anchor: usize,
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

fn execution_panic_error(
    pass_kind: &str,
    pass_name: &str,
    payload: Box<dyn std::any::Any + Send>,
) -> FrameGraphError {
    let detail = if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic payload".to_string()
    };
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

fn graphics_group_can_continue(execution_failed: bool) -> bool {
    !execution_failed
}

impl FrameGraph {
    fn execute_graphics_pass(
        &mut self,
        index: usize,
        compatibility: &RenderPassCompatibilityKey,
        ctx: &mut RecordContext<'_, '_>,
        timings: &mut PassTimingCollector,
    ) -> Result<(), FrameGraphError> {
        acquire_surface_for_pass(ctx, compatibility)?;
        let encoder_ptr = {
            let Some(parts) = ctx.viewport.frame_parts() else {
                return Err(FrameGraphError::Execution(
                    "graphics pass requires an active frame encoder".to_string(),
                ));
            };
            parts.encoder as *mut wgpu::CommandEncoder
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            let encoder = unsafe { &mut *encoder_ptr };
            self.execute_graphics_passes(&[index], compatibility, ctx, encoder, timings);
        }));
        result.map_err(|payload| {
            execution_panic_error("graphics", self.passes[index].pass.name(), payload)
        })?;
        execution_witness_result(
            ctx.execution_failed,
            "graphics pass",
            self.passes[index].pass.name(),
        )
    }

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

    fn execute_graphics_group(
        &mut self,
        group: &RenderPassGroup,
        ctx: &mut RecordContext<'_, '_>,
        timings: &mut PassTimingCollector,
    ) -> Result<(), FrameGraphError> {
        acquire_surface_for_pass(ctx, &group.compatibility)?;
        self.record_graphics_group(
            |graph| pass_names_for_error(&group.pass_indices, &graph.passes),
            ctx,
            |graph, ctx, encoder| {
                graph.execute_graphics_passes(
                    &group.pass_indices,
                    &group.compatibility,
                    ctx,
                    encoder,
                    timings,
                );
            },
        )
    }

    /// Runs `record` with the frame's encoder, turning a panic or a missing
    /// resource in one of the passes into an error with their `names`.
    fn record_graphics_group(
        &mut self,
        names: impl Fn(&Self) -> String,
        ctx: &mut RecordContext<'_, '_>,
        record: impl FnOnce(&mut Self, &mut RecordContext<'_, '_>, &mut wgpu::CommandEncoder),
    ) -> Result<(), FrameGraphError> {
        let encoder_ptr = {
            let Some(parts) = ctx.viewport.frame_parts() else {
                return Err(FrameGraphError::Execution(
                    "graphics group requires an active frame encoder".to_string(),
                ));
            };
            parts.encoder as *mut wgpu::CommandEncoder
        };
        catch_unwind(AssertUnwindSafe(|| {
            let encoder = unsafe { &mut *encoder_ptr };
            record(self, ctx, encoder);
        }))
        .map_err(|payload| execution_panic_error("graphics group", &names(self), payload))?;
        if ctx.execution_failed {
            execution_witness_result(true, "graphics group", &names(self))
        } else {
            Ok(())
        }
    }

    fn execute_graphics_passes(
        &mut self,
        pass_indices: &[usize],
        compatibility: &RenderPassCompatibilityKey,
        ctx: &mut RecordContext<'_, '_>,
        encoder: &mut wgpu::CommandEncoder,
        timings: &mut PassTimingCollector,
    ) {
        let (surface_view, surface_resolve_view, depth_view) = {
            let Some(parts) = ctx.viewport.frame_parts() else {
                return;
            };
            (
                parts.view.cloned(),
                parts.resolve_view.cloned(),
                parts.depth_view.cloned(),
            )
        };
        let mut owned_color_views: Vec<(wgpu::TextureView, Option<wgpu::TextureView>)> = Vec::new();
        let mut color_attachments = Vec::with_capacity(compatibility.color_attachments.len());
        for attachment in &compatibility.color_attachments {
            let (view, resolve_target) = match resolve_color_attachment_views(
                ctx,
                attachment.target,
                attachment.resolve_target,
                surface_view.as_ref(),
                surface_resolve_view.as_ref(),
            ) {
                Ok(views) => views,
                Err(reason) => return self.skip_graphics_passes(pass_indices, ctx, reason),
            };
            let Some(view) = view else {
                ctx.execution_failed = true;
                return;
            };
            owned_color_views.push((view, resolve_target));
        }
        let expected_sample_count = resolve_pass_sample_count(compatibility.sample_count);
        for attachment in &compatibility.color_attachments {
            let actual_sample_count =
                color_attachment_sample_count(ctx, attachment.target, attachment.resolve_target);
            if expected_sample_count != actual_sample_count {
                let reason = format!(
                    "a color attachment has sample count {actual_sample_count}, the pass {expected_sample_count}"
                );
                return self.skip_graphics_passes(pass_indices, ctx, reason);
            }
        }
        if let Some((target, _, _)) = compatibility.depth_stencil_attachment.as_ref() {
            let depth_sample_count = depth_attachment_sample_count(ctx, *target);
            if expected_sample_count != depth_sample_count {
                let reason = format!(
                    "the depth attachment has sample count {depth_sample_count}, the pass {expected_sample_count}"
                );
                return self.skip_graphics_passes(pass_indices, ctx, reason);
            }
        }
        for (index, attachment) in compatibility.color_attachments.iter().enumerate() {
            let (view, resolve_target) = &owned_color_views[index];
            color_attachments.push(Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: resolve_target.as_ref(),
                ops: wgpu::Operations {
                    load: to_wgpu_load_op(attachment.load_op),
                    store: to_wgpu_store_op(attachment.store_op),
                },
                depth_slice: None,
            }));
        }
        let owned_depth_attachment =
            compatibility
                .depth_stencil_attachment
                .as_ref()
                .and_then(|(target, depth, stencil)| {
                    let view = match target {
                        AttachmentTarget::Surface => depth_view.clone(),
                        AttachmentTarget::Texture(handle) => {
                            render_target_attachment_view(ctx, *handle)
                        }
                    }?;
                    let mut depth = depth.clone();
                    let mut stencil = stencil.clone();
                    if ctx.depth_stencil_stores.discard_after(*target, pass_indices) {
                        if let Some(aspect) = depth.as_mut() {
                            aspect.store_op = AttachmentStoreOp::Discard;
                        }
                        if let Some(aspect) = stencil.as_mut() {
                            aspect.store_op = AttachmentStoreOp::Discard;
                        }
                    }
                    Some((view, depth, stencil))
                });
        let depth_attachment = owned_depth_attachment
            .as_ref()
            .map(
                |(view, depth, stencil)| wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: depth.as_ref().map(|aspect| wgpu::Operations {
                        load: to_wgpu_depth_load_op(aspect.load_op),
                        store: to_wgpu_store_op(aspect.store_op),
                    }),
                    stencil_ops: stencil.as_ref().map(|aspect| wgpu::Operations {
                        load: to_wgpu_stencil_load_op(aspect.load_op),
                        store: to_wgpu_store_op(aspect.store_op),
                    }),
                },
            );
        if compatibility.depth_stencil_attachment.is_some() && depth_attachment.is_none() {
            ctx.execution_failed = true;
            return;
        }
        self.record_render_pass(
            pass_indices.iter().map(|&index| RecordedPass::Graph(index)),
            &color_attachments,
            depth_attachment,
            ctx,
            encoder,
            timings,
        );
    }

    /// Records the passes into one render pass with these attachments.
    fn record_render_pass<'p>(
        &mut self,
        passes: impl Iterator<Item = RecordedPass<'p>>,
        color_attachments: &[Option<wgpu::RenderPassColorAttachment<'_>>],
        depth_stencil_attachment: Option<wgpu::RenderPassDepthStencilAttachment<'_>>,
        ctx: &mut RecordContext<'_, '_>,
        encoder: &mut wgpu::CommandEncoder,
        timings: &mut PassTimingCollector,
    ) {
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("FrameGraph GraphicsGroup"),
            color_attachments,
            depth_stencil_attachment,
            ..Default::default()
        });
        crate::ui::work_profile::count(|p| p.render_passes_begun += 1);

        // Buffer bindings and the pending instanced rect draw persist across
        // logical passes in this one encoder render pass. Never carry this
        // state into another GraphicsGroup.
        let mut buffer_bindings =
            crate::view::render_pass::buffer_bindings::GraphicsBufferBindings::default();
        let mut rect_batch = crate::view::render_pass::rect_batch::RectDrawBatch::default();
        for pass in passes {
            let pass_name = match pass {
                RecordedPass::Graph(index) => self.passes[index].pass.name(),
                RecordedPass::List(..) => scheduled::LIST_PASS_NAME,
            };
            let pass_started_at = timings.start();
            let mut graphics_ctx = GraphicsRecordContext::new(ctx);
            let mut pass_ctx = GraphicsCtx::new(
                &mut graphics_ctx,
                &mut render_pass,
                &mut buffer_bindings,
                &mut rect_batch,
            );
            match pass {
                RecordedPass::Graph(index) => {
                    self.passes[index].pass.execute_graphics(&mut pass_ctx);
                }
                RecordedPass::List(list, prepared) => {
                    list.execute(&prepared.runs, &prepared.target, &mut pass_ctx);
                }
            }
            crate::ui::work_profile::count(|p| p.graphics_passes_recorded += 1);
            timings.record(pass_name, pass_started_at);
            if !graphics_group_can_continue(graphics_ctx.execution_failed()) {
                break;
            }
        }
        // The last run belongs to this render pass, including after a pass
        // stopped the group early.
        rect_batch.flush(&mut render_pass);
    }
}

impl FrameGraph {
    /// Leaves out a render pass whose attachments do not fit together, as a
    /// graphics API ignores a draw into an incomplete framebuffer: the rest of
    /// the frame still draws, and what this pass would have drawn is missing.
    fn skip_graphics_passes(
        &self,
        pass_indices: &[usize],
        ctx: &mut RecordContext<'_, '_>,
        reason: String,
    ) {
        let pass_names = pass_names_for_error(pass_indices, &self.passes);
        report_skipped_passes(ctx, &pass_names, &reason);
    }
}

fn report_skipped_passes(ctx: &mut RecordContext<'_, '_>, pass_names: &str, reason: &str) {
    ctx.viewport
        .report_skipped_render_pass(format!("frame graph skipped [{pass_names}]: {reason}"));
}

fn pass_names_for_error(pass_indices: &[usize], passes: &[PassNode]) -> String {
    pass_indices
        .iter()
        .map(|&index| passes[index].descriptor.name)
        .collect::<Vec<_>>()
        .join(", ")
}

fn acquire_surface_for_pass(
    ctx: &mut RecordContext<'_, '_>,
    compatibility: &RenderPassCompatibilityKey,
) -> Result<(), FrameGraphError> {
    let writes_surface = compatibility.color_attachments.iter().any(|attachment| {
        attachment.target == AttachmentTarget::Surface
            || attachment.resolve_target == Some(AttachmentTarget::Surface)
    });
    if writes_surface && !ctx.viewport.acquire_frame_surface() {
        return Err(FrameGraphError::SurfaceUnavailable);
    }
    Ok(())
}

/// The attachment view and its resolve target. The error says why the pass
/// cannot use them.
fn resolve_color_attachment_views(
    ctx: &mut RecordContext<'_, '_>,
    target: AttachmentTarget,
    resolve_target: Option<AttachmentTarget>,
    surface_view: Option<&wgpu::TextureView>,
    surface_resolve_view: Option<&wgpu::TextureView>,
) -> Result<(Option<wgpu::TextureView>, Option<wgpu::TextureView>), String> {
    match target {
        AttachmentTarget::Surface => {
            let Some(surface_view) = surface_view else {
                return Ok((None, None));
            };
            if resolve_target.is_some() {
                Ok((
                    Some(surface_view.clone()),
                    resolve_target.and_then(|_| surface_resolve_view.cloned()),
                ))
            } else {
                let attachment_view = surface_resolve_view
                    .cloned()
                    .unwrap_or_else(|| surface_view.clone());
                Ok((Some(attachment_view), None))
            }
        }
        AttachmentTarget::Texture(handle) => {
            let resolve_view = render_target_view(ctx, handle);
            if resolve_target.is_none() {
                return Ok((resolve_view, None));
            }
            let Some(msaa_view) = render_target_msaa_view(ctx, handle) else {
                return Err(
                    "a color attachment resolves, but its texture has no multisampled view"
                        .to_string(),
                );
            };
            Ok((Some(msaa_view), resolve_view))
        }
    }
}

fn resolve_pass_sample_count(policy: SampleCountPolicy) -> u32 {
    match policy {
        SampleCountPolicy::Fixed(count) => count.max(1),
        SampleCountPolicy::SurfaceDefault => 1,
    }
}

fn color_attachment_sample_count(
    ctx: &mut RecordContext<'_, '_>,
    target: AttachmentTarget,
    resolve_target: Option<AttachmentTarget>,
) -> u32 {
    match target {
        AttachmentTarget::Surface => 1,
        AttachmentTarget::Texture(handle) => {
            if resolve_target.is_some() && render_target_msaa_view(ctx, handle).is_some() {
                ctx.viewport.msaa_sample_count()
            } else {
                1
            }
        }
    }
}

fn depth_attachment_sample_count(ctx: &mut RecordContext<'_, '_>, target: AttachmentTarget) -> u32 {
    match target {
        AttachmentTarget::Surface => 1,
        AttachmentTarget::Texture(handle) => {
            let Some(desc) = ctx.textures().get(handle.0 as usize) else {
                return 1;
            };
            desc.sample_count().max(1)
        }
    }
}

fn to_wgpu_store_op(store_op: AttachmentStoreOp) -> wgpu::StoreOp {
    match store_op {
        AttachmentStoreOp::Store => wgpu::StoreOp::Store,
        AttachmentStoreOp::Discard => wgpu::StoreOp::Discard,
    }
}

fn to_wgpu_load_op(load_op: AttachmentLoadOp<[u64; 4]>) -> wgpu::LoadOp<wgpu::Color> {
    match load_op {
        AttachmentLoadOp::Load => wgpu::LoadOp::Load,
        AttachmentLoadOp::Clear(bits) => {
            let [r, g, b, a] = bits.map(f64::from_bits);
            wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a })
        }
    }
}

fn to_wgpu_depth_load_op(load_op: AttachmentLoadOp<u32>) -> wgpu::LoadOp<f32> {
    match load_op {
        AttachmentLoadOp::Load => wgpu::LoadOp::Load,
        AttachmentLoadOp::Clear(bits) => wgpu::LoadOp::Clear(f32::from_bits(bits)),
    }
}

fn to_wgpu_stencil_load_op(load_op: AttachmentLoadOp<u32>) -> wgpu::LoadOp<u32> {
    match load_op {
        AttachmentLoadOp::Load => wgpu::LoadOp::Load,
        AttachmentLoadOp::Clear(stencil) => wgpu::LoadOp::Clear(stencil),
    }
}

#[allow(clippy::too_many_arguments)]
fn annotate_usage_version(
    resource: ResourceHandle,
    usage: ResourceUsage,
    descriptor: &PassDescriptor,
    texture_metadata: &[ResourceMetadata],
    latest_texture_version: &mut FxHashMap<TextureHandle, TextureVersionId>,
    latest_buffer_version: &mut FxHashMap<BufferHandle, BufferVersionId>,
    next_texture_version: &mut u32,
    next_buffer_version: &mut u32,
) -> (Option<ResourceVersionId>, Option<ResourceVersionId>) {
    match resource {
        ResourceHandle::Texture(handle) => annotate_texture_usage_version(
            handle,
            usage,
            descriptor,
            texture_metadata,
            latest_texture_version,
            next_texture_version,
        ),
        ResourceHandle::Buffer(handle) => {
            annotate_buffer_usage_version(handle, usage, latest_buffer_version, next_buffer_version)
        }
    }
}

fn annotate_texture_usage_version(
    handle: TextureHandle,
    usage: ResourceUsage,
    descriptor: &PassDescriptor,
    texture_metadata: &[ResourceMetadata],
    latest_versions: &mut FxHashMap<TextureHandle, TextureVersionId>,
    next_version: &mut u32,
) -> (Option<ResourceVersionId>, Option<ResourceVersionId>) {
    let current = latest_versions
        .get(&handle)
        .copied()
        .map(ResourceVersionId::Texture);
    let lifetime = texture_metadata
        .get(handle.0 as usize)
        .map(|metadata| metadata.lifetime)
        .unwrap_or(ResourceLifetime::Transient);
    match usage {
        ResourceUsage::Produced => {
            let write = ResourceVersionId::Texture(allocate_texture_version(
                handle,
                latest_versions,
                next_version,
            ));
            (None, Some(write))
        }
        ResourceUsage::SampledRead
        | ResourceUsage::DepthRead
        | ResourceUsage::StencilRead
        | ResourceUsage::CopySrc
        | ResourceUsage::UniformRead
        | ResourceUsage::VertexRead
        | ResourceUsage::IndexRead
        | ResourceUsage::StorageRead => (
            current.or_else(|| {
                Some(ResourceVersionId::Texture(allocate_texture_version(
                    handle,
                    latest_versions,
                    next_version,
                )))
            }),
            None,
        ),
        ResourceUsage::ColorAttachmentWrite => {
            let should_preserve_existing =
                color_attachment_requires_input(descriptor, ResourceHandle::Texture(handle))
                    && !(current.is_none() && lifetime == ResourceLifetime::Transient);
            let read = if should_preserve_existing {
                current.or_else(|| {
                    Some(ResourceVersionId::Texture(allocate_texture_version(
                        handle,
                        latest_versions,
                        next_version,
                    )))
                })
            } else {
                None
            };
            let write = ResourceVersionId::Texture(allocate_texture_version(
                handle,
                latest_versions,
                next_version,
            ));
            (read, Some(write))
        }
        ResourceUsage::DepthWrite => {
            let read = if depth_stencil_aspect_requires_input(
                descriptor,
                ResourceHandle::Texture(handle),
                true,
            ) {
                current.or_else(|| {
                    Some(ResourceVersionId::Texture(allocate_texture_version(
                        handle,
                        latest_versions,
                        next_version,
                    )))
                })
            } else {
                None
            };
            let write = ResourceVersionId::Texture(allocate_texture_version(
                handle,
                latest_versions,
                next_version,
            ));
            (read, Some(write))
        }
        ResourceUsage::StencilWrite => {
            let read = if depth_stencil_aspect_requires_input(
                descriptor,
                ResourceHandle::Texture(handle),
                false,
            ) {
                current.or_else(|| {
                    Some(ResourceVersionId::Texture(allocate_texture_version(
                        handle,
                        latest_versions,
                        next_version,
                    )))
                })
            } else {
                None
            };
            let write = ResourceVersionId::Texture(allocate_texture_version(
                handle,
                latest_versions,
                next_version,
            ));
            (read, Some(write))
        }
        ResourceUsage::CopyDst | ResourceUsage::StorageWrite => {
            let write = ResourceVersionId::Texture(allocate_texture_version(
                handle,
                latest_versions,
                next_version,
            ));
            (None, Some(write))
        }
        ResourceUsage::BufferWrite => (None, None),
    }
}

fn annotate_buffer_usage_version(
    handle: BufferHandle,
    usage: ResourceUsage,
    latest_versions: &mut FxHashMap<BufferHandle, BufferVersionId>,
    next_version: &mut u32,
) -> (Option<ResourceVersionId>, Option<ResourceVersionId>) {
    let current = latest_versions
        .get(&handle)
        .copied()
        .map(ResourceVersionId::Buffer);
    match usage {
        ResourceUsage::Produced => {
            let write = ResourceVersionId::Buffer(allocate_buffer_version(
                handle,
                latest_versions,
                next_version,
            ));
            (None, Some(write))
        }
        ResourceUsage::BufferWrite | ResourceUsage::CopyDst | ResourceUsage::StorageWrite => {
            let write = ResourceVersionId::Buffer(allocate_buffer_version(
                handle,
                latest_versions,
                next_version,
            ));
            (None, Some(write))
        }
        ResourceUsage::UniformRead
        | ResourceUsage::VertexRead
        | ResourceUsage::IndexRead
        | ResourceUsage::CopySrc
        | ResourceUsage::StorageRead => (
            current.or_else(|| {
                Some(ResourceVersionId::Buffer(allocate_buffer_version(
                    handle,
                    latest_versions,
                    next_version,
                )))
            }),
            None,
        ),
        ResourceUsage::SampledRead
        | ResourceUsage::ColorAttachmentWrite
        | ResourceUsage::DepthRead
        | ResourceUsage::DepthWrite
        | ResourceUsage::StencilRead
        | ResourceUsage::StencilWrite => (None, None),
    }
}

fn allocate_texture_version(
    handle: TextureHandle,
    latest_versions: &mut FxHashMap<TextureHandle, TextureVersionId>,
    next_version: &mut u32,
) -> TextureVersionId {
    let version = TextureVersionId(*next_version);
    *next_version = next_version.saturating_add(1);
    latest_versions.insert(handle, version);
    version
}

fn allocate_buffer_version(
    handle: BufferHandle,
    latest_versions: &mut FxHashMap<BufferHandle, BufferVersionId>,
    next_version: &mut u32,
) -> BufferVersionId {
    let version = BufferVersionId(*next_version);
    *next_version = next_version.saturating_add(1);
    latest_versions.insert(handle, version);
    version
}

fn color_attachment_requires_input(descriptor: &PassDescriptor, resource: ResourceHandle) -> bool {
    let PassDetails::Graphics(graphics) = &descriptor.details else {
        return false;
    };
    graphics.color_attachments.iter().any(|attachment| {
        attachment.load_op == AttachmentLoadOp::Load
            && matches_resource_target(resource, attachment.target)
    })
}

fn depth_stencil_aspect_requires_input(
    descriptor: &PassDescriptor,
    resource: ResourceHandle,
    depth: bool,
) -> bool {
    let PassDetails::Graphics(graphics) = &descriptor.details else {
        return false;
    };
    let Some(attachment) = graphics.depth_stencil_attachment else {
        return false;
    };
    if !matches_resource_target(resource, attachment.target) {
        return false;
    }
    if depth {
        attachment
            .depth
            .is_some_and(|aspect| aspect.load_op == AttachmentLoadOp::Load)
    } else {
        attachment
            .stencil
            .is_some_and(|aspect| aspect.load_op == AttachmentLoadOp::Load)
    }
}

fn matches_resource_target(resource: ResourceHandle, target: AttachmentTarget) -> bool {
    match (resource, target) {
        (ResourceHandle::Texture(handle), AttachmentTarget::Texture(target_handle)) => {
            handle == target_handle
        }
        _ => false,
    }
}

fn resource_sort_key(handle: ResourceHandle) -> (u8, u32) {
    match handle {
        ResourceHandle::Texture(h) => (0, h.0),
        ResourceHandle::Buffer(h) => (1, h.0),
    }
}

fn group_pass_usages_by_resource(
    usages: &[PassResourceUsage],
) -> Vec<(ResourceHandle, Vec<ResourceUsage>)> {
    let mut grouped = FxHashMap::<ResourceHandle, Vec<ResourceUsage>>::default();
    for usage in usages {
        grouped.entry(usage.resource).or_default().push(usage.usage);
    }
    let mut grouped = grouped.into_iter().collect::<Vec<_>>();
    grouped.sort_by_key(|(resource, _)| resource_sort_key(*resource));
    grouped
}

fn derive_resource_state(
    pass_name: &str,
    resource: ResourceHandle,
    usages: &[ResourceUsage],
) -> Result<ResourceState, FrameGraphError> {
    match resource {
        ResourceHandle::Texture(_) => {
            derive_texture_resource_state(pass_name, usages).map(ResourceState::Texture)
        }
        ResourceHandle::Buffer(_) => {
            derive_buffer_resource_state(pass_name, usages).map(ResourceState::Buffer)
        }
    }
}

fn derive_texture_resource_state(
    pass_name: &str,
    usages: &[ResourceUsage],
) -> Result<TextureResourceState, FrameGraphError> {
    let mut state: Option<TextureResourceState> = None;
    let mut depth = None;
    let mut stencil = None;

    for usage in usages {
        match usage {
            ResourceUsage::Produced => {}
            ResourceUsage::ColorAttachmentWrite => {
                merge_texture_state_candidate(
                    pass_name,
                    &mut state,
                    TextureResourceState::ColorAttachment,
                )?;
            }
            ResourceUsage::DepthRead => {
                depth = Some(TextureAspectState::Read);
            }
            ResourceUsage::DepthWrite => {
                depth = Some(TextureAspectState::Write);
            }
            ResourceUsage::StencilRead => {
                stencil = Some(TextureAspectState::Read);
            }
            ResourceUsage::StencilWrite => {
                stencil = Some(TextureAspectState::Write);
            }
            ResourceUsage::SampledRead => {
                merge_texture_state_candidate(
                    pass_name,
                    &mut state,
                    TextureResourceState::Sampled,
                )?;
            }
            ResourceUsage::CopySrc => {
                merge_texture_state_candidate(
                    pass_name,
                    &mut state,
                    TextureResourceState::CopySrc,
                )?;
            }
            ResourceUsage::CopyDst => {
                merge_texture_state_candidate(
                    pass_name,
                    &mut state,
                    TextureResourceState::CopyDst,
                )?;
            }
            ResourceUsage::StorageRead => {
                merge_texture_state_candidate(
                    pass_name,
                    &mut state,
                    TextureResourceState::StorageRead,
                )?;
            }
            ResourceUsage::StorageWrite => {
                merge_texture_state_candidate(
                    pass_name,
                    &mut state,
                    TextureResourceState::StorageWrite,
                )?;
            }
            ResourceUsage::BufferWrite
            | ResourceUsage::UniformRead
            | ResourceUsage::VertexRead
            | ResourceUsage::IndexRead => {
                return Err(FrameGraphError::Validation(format!(
                    "{pass_name} declares buffer usage on a texture resource"
                )));
            }
        }
    }

    if depth.is_some() || stencil.is_some() {
        merge_texture_state_candidate(
            pass_name,
            &mut state,
            TextureResourceState::DepthStencilAttachment { depth, stencil },
        )?;
    }

    Ok(state.unwrap_or(TextureResourceState::Undefined))
}

fn merge_texture_state_candidate(
    pass_name: &str,
    current: &mut Option<TextureResourceState>,
    next: TextureResourceState,
) -> Result<(), FrameGraphError> {
    match current {
        None => {
            *current = Some(next);
            Ok(())
        }
        Some(existing) if *existing == next => Ok(()),
        Some(existing) => Err(FrameGraphError::Validation(format!(
            "{pass_name} declares incompatible texture states in one pass: {existing:?} vs {next:?}"
        ))),
    }
}

fn derive_buffer_resource_state(
    pass_name: &str,
    usages: &[ResourceUsage],
) -> Result<BufferResourceState, FrameGraphError> {
    let mut state: Option<BufferResourceState> = None;

    for usage in usages {
        let candidate = match usage {
            ResourceUsage::Produced => continue,
            ResourceUsage::BufferWrite => BufferResourceState::Written,
            ResourceUsage::UniformRead => BufferResourceState::UniformRead,
            ResourceUsage::VertexRead => BufferResourceState::VertexRead,
            ResourceUsage::IndexRead => BufferResourceState::IndexRead,
            ResourceUsage::StorageRead => BufferResourceState::StorageRead,
            ResourceUsage::StorageWrite => BufferResourceState::StorageWrite,
            ResourceUsage::CopySrc => BufferResourceState::CopySrc,
            ResourceUsage::CopyDst => BufferResourceState::CopyDst,
            ResourceUsage::SampledRead
            | ResourceUsage::ColorAttachmentWrite
            | ResourceUsage::DepthRead
            | ResourceUsage::DepthWrite
            | ResourceUsage::StencilRead
            | ResourceUsage::StencilWrite => {
                return Err(FrameGraphError::Validation(format!(
                    "{pass_name} declares texture usage on a buffer resource"
                )));
            }
        };
        match state {
            None => state = Some(candidate),
            Some(existing) if existing == candidate => {}
            Some(existing) => {
                return Err(FrameGraphError::Validation(format!(
                    "{pass_name} declares incompatible buffer states in one pass: {existing:?} vs {candidate:?}"
                )));
            }
        }
    }

    Ok(state.unwrap_or(BufferResourceState::Undefined))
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

fn select_next_ready_node(
    queue: &FxHashSet<usize>,
    signatures: &[Option<RenderPassCompatibilityKey>],
    batch_anchor_info: &[BatchAnchorInfo],
    last_signature: Option<&RenderPassCompatibilityKey>,
    graph_edges: &[FxHashSet<usize>],
    indegree: &[usize],
    live_passes: &FxHashSet<usize>,
) -> usize {
    if let Some(last_signature) = last_signature {
        let mut best: Option<usize> = None;
        for &idx in queue {
            if signatures[idx]
                .as_ref()
                .is_some_and(|signature| signature == last_signature)
            {
                if best.is_none_or(|current| idx < current) {
                    best = Some(idx);
                }
            }
        }
        if let Some(best) = best {
            return best;
        }
    }

    // Single pass: group by anchor_signature, tracking (count, best_distance, best_idx).
    // This replaces the two separate scans that previously built anchor_counts then searched it,
    // and eliminates the per-element clone of RenderPassCompatibilityKey.
    struct AnchorGroupBest {
        count: usize,
        best_distance: usize,
        best_idx: usize,
    }
    let mut anchor_groups: FxHashMap<&RenderPassCompatibilityKey, AnchorGroupBest> =
        FxHashMap::default();
    for &idx in queue {
        // Resolve the anchor's signature through the index stored in BatchAnchorInfo —
        // no clone required; we borrow directly from the signatures slice.
        let Some(anchor_pass_idx) = batch_anchor_info[idx].anchor_pass_index else {
            continue;
        };
        let Some(anchor_signature) = signatures[anchor_pass_idx].as_ref() else {
            continue;
        };
        let distance = batch_anchor_info[idx].distance_to_anchor;
        let entry = anchor_groups
            .entry(anchor_signature)
            .or_insert(AnchorGroupBest {
                count: 0,
                best_distance: 0,
                best_idx: usize::MAX,
            });
        entry.count += 1;
        if distance > entry.best_distance
            || (distance == entry.best_distance && idx < entry.best_idx)
        {
            entry.best_distance = distance;
            entry.best_idx = idx;
        }
    }
    // Iterate over groups (O(unique anchor signatures), not O(queue)).
    let best_anchor_choice = anchor_groups
        .values()
        .max_by(|a, b| {
            a.count
                .cmp(&b.count)
                .then(a.best_distance.cmp(&b.best_distance))
                .then(b.best_idx.cmp(&a.best_idx))
        })
        .map(|g| (g.best_idx, g.count, g.best_distance));
    if let Some((idx, ready_count, distance)) = best_anchor_choice
        && (ready_count > 1 || distance > 0)
    {
        return idx;
    }

    // Allocate simulation state once; estimate_compatible_run_length uses an undo log
    // to restore both after each candidate evaluation, avoiding per-call clones.
    let mut sim_ready = queue.clone();
    let mut sim_indegree = indegree.to_vec();
    let mut best_graphics_choice: Option<(usize, usize)> = None;
    for &idx in queue {
        let Some(signature) = signatures[idx].as_ref() else {
            continue;
        };
        let run_len = estimate_compatible_run_length(
            idx,
            signature,
            &mut sim_ready,
            &mut sim_indegree,
            signatures,
            graph_edges,
            live_passes,
        );
        if best_graphics_choice
            .as_ref()
            .is_none_or(|(best_idx, best_len)| {
                run_len > *best_len || (run_len == *best_len && idx < *best_idx)
            })
        {
            best_graphics_choice = Some((idx, run_len));
        }
    }

    if let Some((idx, run_len)) = best_graphics_choice
        && run_len > 1
    {
        return idx;
    }

    queue.iter().copied().min().unwrap_or(0)
}

fn topological_order_for_analysis(
    live_passes: &FxHashSet<usize>,
    graph_edges: &[FxHashSet<usize>],
    indegree: &[usize],
) -> Vec<usize> {
    let mut indegree = indegree.to_vec();
    let mut queue: VecDeque<usize> = indegree
        .iter()
        .enumerate()
        .filter_map(|(idx, &deg)| {
            if deg == 0 && live_passes.contains(&idx) {
                Some(idx)
            } else {
                None
            }
        })
        .collect();
    let mut order = Vec::with_capacity(live_passes.len());
    while let Some(node) = queue.pop_front() {
        order.push(node);
        for &next in &graph_edges[node] {
            indegree[next] = indegree[next].saturating_sub(1);
            if indegree[next] == 0 && live_passes.contains(&next) {
                queue.push_back(next);
            }
        }
    }
    order
}

fn estimate_compatible_run_length(
    start_idx: usize,
    target_signature: &RenderPassCompatibilityKey,
    ready: &mut FxHashSet<usize>,
    sim_indegree: &mut Vec<usize>,
    signatures: &[Option<RenderPassCompatibilityKey>],
    graph_edges: &[FxHashSet<usize>],
    live_passes: &FxHashSet<usize>,
) -> usize {
    // Undo logs so we can restore `ready` and `sim_indegree` after the simulation
    // instead of cloning them fresh on every call.
    let mut removed_from_ready: Vec<usize> = Vec::new();
    let mut added_to_ready: Vec<usize> = Vec::new();
    // (index, value_before_decrement) — must be restored in reverse order.
    let mut decremented: Vec<(usize, usize)> = Vec::new();

    let mut run_len = 0usize;
    let mut current = Some(start_idx);

    while let Some(node) = current.take() {
        if !ready.remove(&node) {
            break;
        }
        removed_from_ready.push(node);
        run_len += 1;
        for &next in &graph_edges[node] {
            let old = sim_indegree[next];
            let new_val = old.saturating_sub(1);
            if new_val != old {
                sim_indegree[next] = new_val;
                decremented.push((next, old));
            }
            if sim_indegree[next] == 0 && live_passes.contains(&next) {
                if ready.insert(next) {
                    added_to_ready.push(next);
                }
            }
        }
        current = ready
            .iter()
            .copied()
            .filter(|&idx| {
                signatures[idx]
                    .as_ref()
                    .is_some_and(|signature| signature == target_signature)
            })
            .min();
    }

    // Restore state. Decrements are replayed in reverse to handle the case where
    // the same index was decremented multiple times within a single simulation run.
    for idx in added_to_ready {
        ready.remove(&idx);
    }
    for idx in removed_from_ready {
        ready.insert(idx);
    }
    for (idx, old_val) in decremented.into_iter().rev() {
        sim_indegree[idx] = old_val;
    }

    run_len
}

fn is_mergeable_graphics_pass(descriptor: &PassDescriptor) -> bool {
    matches!(
        &descriptor.details,
        PassDetails::Graphics(graphics)
            if graphics.merge_policy == GraphicsPassMergePolicy::Mergeable
    )
}

fn render_pass_compatibility_key(
    descriptor: &PassDescriptor,
) -> Option<RenderPassCompatibilityKey> {
    let PassDetails::Graphics(graphics) = &descriptor.details else {
        return None;
    };
    if graphics.merge_policy != GraphicsPassMergePolicy::Mergeable {
        return None;
    }

    Some(render_pass_compatibility_for_graphics(graphics))
}

fn render_pass_descriptor_compatibility(
    descriptor: &PassDescriptor,
) -> Option<RenderPassCompatibilityKey> {
    let PassDetails::Graphics(graphics) = &descriptor.details else {
        return None;
    };
    Some(render_pass_compatibility_for_graphics(graphics))
}

fn can_absorb_leading_clear_pass(
    clear_key: &RenderPassCompatibilityKey,
    load_key: &RenderPassCompatibilityKey,
) -> bool {
    if clear_key.sample_count != load_key.sample_count {
        return false;
    }
    if clear_key.color_attachments.len() != load_key.color_attachments.len() {
        return false;
    }
    for (clear, load) in clear_key
        .color_attachments
        .iter()
        .zip(load_key.color_attachments.iter())
    {
        if clear.target != load.target
            || clear.resolve_target != load.resolve_target
            || clear.store_op != load.store_op
        {
            return false;
        }
        if !matches!(clear.load_op, AttachmentLoadOp::Clear(_))
            || load.load_op != AttachmentLoadOp::Load
        {
            return false;
        }
    }

    match (
        clear_key.depth_stencil_attachment.as_ref(),
        load_key.depth_stencil_attachment.as_ref(),
    ) {
        (None, None) => {}
        (
            Some((clear_target, clear_depth, clear_stencil)),
            Some((load_target, load_depth, load_stencil)),
        ) => {
            if clear_target != load_target {
                return false;
            }
            match (clear_depth, load_depth) {
                (None, None) => {}
                (Some(clear_depth), Some(load_depth)) => {
                    if clear_depth.store_op != load_depth.store_op
                        || !matches!(clear_depth.load_op, AttachmentLoadOp::Clear(_))
                        || load_depth.load_op != AttachmentLoadOp::Load
                    {
                        return false;
                    }
                }
                _ => return false,
            }
            match (clear_stencil, load_stencil) {
                (None, None) => {}
                (Some(clear_stencil), Some(load_stencil)) => {
                    if clear_stencil.store_op != load_stencil.store_op
                        || !matches!(clear_stencil.load_op, AttachmentLoadOp::Clear(_))
                        || load_stencil.load_op != AttachmentLoadOp::Load
                    {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        _ => return false,
    }

    true
}

fn render_pass_compatibility_for_graphics(
    graphics: &GraphicsPassDescriptor,
) -> RenderPassCompatibilityKey {
    RenderPassCompatibilityKey {
        color_attachments: graphics
            .color_attachments
            .iter()
            .map(|attachment| RenderPassCompatibleColorAttachment {
                target: attachment.target,
                resolve_target: resolve_target_for_attachment(
                    attachment.target,
                    graphics.sample_count,
                ),
                load_op: attachment.load_op.map(|color| color.map(f64::to_bits)),
                store_op: attachment.store_op,
            })
            .collect(),
        depth_stencil_attachment: graphics.depth_stencil_attachment.map(|attachment| {
            (
                attachment.target,
                attachment
                    .depth
                    .map(|depth| RenderPassCompatibleDepthAspect {
                        load_op: depth.load_op.map(f32::to_bits),
                        store_op: depth.store_op,
                    }),
                attachment
                    .stencil
                    .map(|stencil| RenderPassCompatibleStencilAspect {
                        load_op: stencil.load_op,
                        store_op: stencil.store_op,
                    }),
            )
        }),
        sample_count: graphics.sample_count,
    }
}

fn resolve_target_for_attachment(
    target: AttachmentTarget,
    sample_count: SampleCountPolicy,
) -> Option<AttachmentTarget> {
    if matches!(target, AttachmentTarget::Surface) {
        return None;
    }
    match sample_count {
        SampleCountPolicy::Fixed(count) if count <= 1 => None,
        _ => Some(target),
    }
}

fn batch_trace_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("RFGUI_TRACE_BATCH")
            .ok()
            .is_some_and(|value| value == "1")
    })
}

fn build_allocation_plan<'a>(
    resources: &[CompiledResource],
    ordered_passes: &[usize],
    descriptors: &[PassDescriptor],
    texture_bindings: &TextureBindings,
    slot_desc: impl Fn(TextureHandle) -> Option<SlotDesc<'a>>,
    buffer_usage: impl Fn(BufferHandle) -> Option<wgpu::BufferUsages>,
) -> (
    AllocationPlan,
    FxHashMap<TextureHandle, AllocationId>,
    BufferAllocations,
) {
    struct TextureCandidate<'a> {
        handle: TextureHandle,
        desc: SlotDesc<'a>,
        first_use_pass_index: usize,
        last_use_pass_index: usize,
    }

    let mut texture_slots = texture_slots::TextureSlots::default();
    let mut texture_allocations: Vec<TextureAllocationPlanEntry> = Vec::new();
    let mut buffer_allocations = Vec::new();
    let mut texture_allocation_ids = FxHashMap::default();
    let mut buffer_bindings = BufferAllocations::default();

    let mut texture_candidates = resources
        .iter()
        .filter_map(|resource| {
            if resource.lifetime != ResourceLifetime::Transient {
                return None;
            }
            let ResourceHandle::Texture(handle) = resource.handle else {
                return None;
            };
            if texture_bindings.contains_key(&handle) {
                return None;
            }
            Some(TextureCandidate {
                handle,
                desc: slot_desc(handle)?,
                first_use_pass_index: resource.first_use_pass_index,
                last_use_pass_index: resource.last_use_pass_index,
            })
        })
        .collect::<Vec<_>>();
    texture_candidates.sort_by(|a, b| {
        a.first_use_pass_index
            .cmp(&b.first_use_pass_index)
            .then_with(|| b.desc.area().cmp(&a.desc.area()))
            .then_with(|| b.desc.width.cmp(&a.desc.width))
            .then_with(|| b.desc.height.cmp(&a.desc.height))
            .then_with(|| a.last_use_pass_index.cmp(&b.last_use_pass_index))
            .then_with(|| a.handle.0.cmp(&b.handle.0))
    });

    for candidate in texture_candidates {
        let index = texture_slots.assign(
            candidate.desc,
            candidate.first_use_pass_index,
            candidate.last_use_pass_index,
            texture_allocations.len(),
        );
        if index == texture_allocations.len() {
            texture_allocations.push(TextureAllocationPlanEntry {
                allocation_id: AllocationId(index as u32),
                owner: AllocationOwner::AllocatorManaged,
                resources: Vec::new(),
            });
        }
        let allocation = &mut texture_allocations[index];
        allocation.resources.push(candidate.handle);
        texture_allocation_ids.insert(candidate.handle, allocation.allocation_id);
    }

    // Resources are in handle order. Compute slots once so prepare uploads
    // and all record paths agree even if they visit buffers in different orders.
    let mut next_slot = FxHashMap::<wgpu::BufferUsages, u32>::default();
    for resource in resources {
        let ResourceHandle::Buffer(handle) = resource.handle else {
            continue;
        };
        if resource.lifetime != ResourceLifetime::Transient {
            continue;
        }
        let Some(usage) = buffer_usage(handle) else {
            continue;
        };
        let id = AllocationId((texture_allocations.len() + buffer_allocations.len()) as u32);
        let slot = next_slot.entry(usage).or_default();
        buffer_bindings.insert(handle, BufferAllocation { id, slot: *slot });
        *slot += 1;
        buffer_allocations.push(BufferAllocationPlanEntry {
            allocation_id: id,
            owner: AllocationOwner::AllocatorManaged,
            resources: vec![handle],
        });
    }

    let uses_surface = ordered_passes.iter().any(|&pass_index| {
        let PassDetails::Graphics(graphics) = &descriptors[pass_index].details else {
            return false;
        };
        graphics
            .color_attachments
            .iter()
            .any(|attachment| attachment.target == AttachmentTarget::Surface)
            || graphics
                .depth_stencil_attachment
                .is_some_and(|attachment| attachment.target == AttachmentTarget::Surface)
    });

    let mut external_resources = Vec::new();
    if uses_surface {
        external_resources.push(ExternalAllocationPlanEntry {
            resource: ExternalResource::Surface,
            owner: AllocationOwner::ExternalOwned,
        });
    }

    (
        AllocationPlan {
            texture_allocations,
            buffer_allocations,
            external_resources,
        },
        texture_allocation_ids,
        buffer_bindings,
    )
}

fn count_graph_edges(graph_edges: &[FxHashSet<usize>], live_passes: &FxHashSet<usize>) -> usize {
    live_passes
        .iter()
        .map(|&index| graph_edges[index].len())
        .sum()
}

fn count_live_passes_by_kind(
    graph: &FrameGraph,
    live_passes: &FxHashSet<usize>,
    kind: PassKind,
) -> usize {
    live_passes
        .iter()
        .filter(|&&index| graph.passes[index].descriptor.kind == kind)
        .count()
}

fn count_graphics_steps(steps: &[CompiledExecuteStep]) -> usize {
    steps
        .iter()
        .filter(|step| {
            matches!(
                step,
                CompiledExecuteStep::GraphicsPass { .. }
                    | CompiledExecuteStep::GraphicsPassGroup(_)
            )
        })
        .count()
}

fn count_graphics_groups(steps: &[CompiledExecuteStep]) -> usize {
    steps
        .iter()
        .filter(|step| matches!(step, CompiledExecuteStep::GraphicsPassGroup(_)))
        .count()
}

fn max_graphics_group_size(steps: &[CompiledExecuteStep]) -> usize {
    steps
        .iter()
        .filter_map(|step| match step {
            CompiledExecuteStep::GraphicsPassGroup(group) => Some(group.pass_indices.len()),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

fn summarize_pass_name_counts(
    graph: &FrameGraph,
    live_passes: &FxHashSet<usize>,
    limit: usize,
) -> Vec<CompileCountStat> {
    let mut counts = FxHashMap::<String, usize>::default();
    for &index in live_passes {
        *counts
            .entry(graph.passes[index].descriptor.name.to_string())
            .or_default() += 1;
    }
    sort_count_stats(counts, limit)
}

fn summarize_versioned_resource_counts(
    graph: &FrameGraph,
    live_passes: &FxHashSet<usize>,
    limit: usize,
) -> Vec<CompileCountStat> {
    let mut counts = FxHashMap::<ResourceHandle, usize>::default();
    for &index in live_passes {
        for usage in &graph.passes[index].usages {
            if usage.read_version.is_some() {
                *counts.entry(usage.resource).or_default() += 1;
            }
            if usage.write_version.is_some() {
                *counts.entry(usage.resource).or_default() += 1;
            }
        }
    }

    let mut items = counts
        .into_iter()
        .map(|(resource, count)| CompileCountStat {
            label: graph.describe_resource_handle(resource),
            count,
        })
        .collect::<Vec<_>>();
    items.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.label.cmp(&right.label))
    });
    items.truncate(limit);
    items
}

fn summarize_degree_counts(
    graph: &FrameGraph,
    live_passes: &FxHashSet<usize>,
    indegree: &[usize],
    limit: usize,
) -> Vec<CompileDegreeStat> {
    let mut items = live_passes
        .iter()
        .map(|&index| CompileDegreeStat {
            pass_index: index,
            pass_name: graph.passes[index].descriptor.name.to_string(),
            degree: indegree[index],
        })
        .collect::<Vec<_>>();
    sort_degree_stats(&mut items, limit);
    items
}

fn summarize_outdegree_counts(
    graph: &FrameGraph,
    live_passes: &FxHashSet<usize>,
    graph_edges: &[FxHashSet<usize>],
    limit: usize,
) -> Vec<CompileDegreeStat> {
    let mut items = live_passes
        .iter()
        .map(|&index| CompileDegreeStat {
            pass_index: index,
            pass_name: graph.passes[index].descriptor.name.to_string(),
            degree: graph_edges[index].len(),
        })
        .collect::<Vec<_>>();
    sort_degree_stats(&mut items, limit);
    items
}

fn sort_count_stats(counts: FxHashMap<String, usize>, limit: usize) -> Vec<CompileCountStat> {
    let mut items = counts
        .into_iter()
        .map(|(label, count)| CompileCountStat { label, count })
        .collect::<Vec<_>>();
    items.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.label.cmp(&right.label))
    });
    items.truncate(limit);
    items
}

fn sort_degree_stats(items: &mut Vec<CompileDegreeStat>, limit: usize) {
    items.sort_by(|left, right| {
        right
            .degree
            .cmp(&left.degree)
            .then_with(|| left.pass_name.cmp(&right.pass_name))
            .then_with(|| left.pass_index.cmp(&right.pass_index))
    });
    items.truncate(limit);
}

pub trait FrameResourceContext {
    fn viewport(&mut self) -> &mut Viewport;
    fn textures(&self) -> &[TextureDesc];
    fn buffers(&self) -> &[BufferDesc];
    fn texture_allocation_id(&self, handle: TextureHandle) -> Option<AllocationId>;
    fn texture_stable_key(&self, handle: TextureHandle) -> Option<PersistentTextureKey>;
    fn buffer_allocation_id(&self, handle: BufferHandle) -> Option<AllocationId>;

    /// The external target the compiler bound `handle` to in place of a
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
    depth_stencil_stores: &'b DepthStencilStores,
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
            depth_stencil_stores: &compiled_graph.depth_stencil_stores,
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
            depth_stencil_stores: _,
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
            depth_stencil_stores: _,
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
            depth_stencil_stores: _,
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

#[cfg(test)]
mod exact_attachment_tests;
