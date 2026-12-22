mod buffer_resource;
pub mod builder;
mod frame_graph;
#[allow(dead_code, reason = "frames still draw with passes only")]
pub(crate) mod render_command;
mod render_node;
#[allow(dead_code, reason = "frames are still planned from the recording")]
pub(crate) mod scene;
#[allow(dead_code, reason = "the frame graph still schedules passes itself")]
pub(crate) mod schedule;
pub mod slot;
pub mod texture_resource;

pub(crate) use crate::view::render_pass::ClearPass;
pub use buffer_resource::{BufferDesc, BufferHandle, BufferResource};
pub(crate) use builder::PassBuilderState;
pub use builder::{BufferReadUsage, ComputePassBuilder, GraphicsPassBuilder, TransferPassBuilder};
pub(crate) use frame_graph::scheduled::ScheduledCache;
pub(crate) use frame_graph::scheduled::lists::PassPlacement;
pub(crate) use frame_graph::{TopologyCacheKey, FrameGraphError};
pub use frame_graph::{
    AllocationId, AttachmentLoadOp, AttachmentTarget, CacheStatSnapshot, CacheStats,
    ColorAlphaEffect, CompileProfile, CompiledGraph, CopyConversion, ExternalTextureBinding,
    FullTargetCopy, SurfaceDesc, ComputeRecordContext, ExternalSinkKind, FrameGraph,
    FrameResourceContext, GraphicsColorAttachmentOps, GraphicsPassMergePolicy,
    GraphicsRecordContext, PersistentTextureKey, PrepareContext, ResourceCache, ResourceLifetime,
    RetainedTextureRole, SampleCountPolicy, TransferRecordContext, dump_cache_stats,
    register_cache_stats,
};
#[cfg(test)]
pub(crate) use frame_graph::{FrameGraphTestSnapshot, FramePassTestPayload, PassDetails};
pub use texture_resource::TextureDesc;

#[cfg(test)]
pub(crate) use frame_graph::execution_failure_test_support;
