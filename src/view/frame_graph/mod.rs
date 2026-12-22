mod buffer_resource;
pub mod builder;
mod frame_graph;
pub(crate) mod render_command;
mod render_node;
pub(crate) mod scene;
pub(crate) mod schedule;
pub mod slot;
pub mod texture_resource;

pub use buffer_resource::{BufferDesc, BufferHandle, BufferResource};
pub(crate) use builder::PassBuilderState;
pub use builder::{BufferReadUsage, ComputePassBuilder, GraphicsPassBuilder, TransferPassBuilder};
pub(crate) use frame_graph::FrameGraphError;
pub(crate) use frame_graph::scheduled::lists::PassPlacement;
pub(crate) use frame_graph::scheduled::{ScheduledCache, ScheduledProfile};
pub use frame_graph::{
    AllocationId, AttachmentLoadOp, AttachmentTarget, CacheStatSnapshot, CacheStats,
    ColorAlphaEffect, ComputeRecordContext, CopyConversion, ExternalSinkKind,
    ExternalTextureBinding, FrameGraph, FrameResourceContext, FullTargetCopy,
    GraphicsColorAttachmentOps, GraphicsPassMergePolicy, GraphicsRecordContext,
    PersistentTextureKey, PrepareContext, ResourceCache, ResourceLifetime, SampleCountPolicy,
    SurfaceDesc, TransferRecordContext, dump_cache_stats, register_cache_stats,
};
pub use texture_resource::TextureDesc;

#[cfg(test)]
pub(crate) use frame_graph::execution_failure_test_support;
