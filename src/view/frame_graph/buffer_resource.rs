use super::slot::ResourceType;

/// A frame buffer a pass declares with `create_buffer`.
#[derive(Clone, Copy)]
pub struct BufferDesc {
    pub size: u64,
    pub usage: wgpu::BufferUsages,
    pub label: Option<&'static str>,
}

/// Names a declared buffer within one frame graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BufferHandle(pub(crate) u32);

/// The resource type of buffer slots: `OutSlot<BufferResource, Tag>`.
pub struct BufferResource;

impl ResourceType for BufferResource {
    type Handle = BufferHandle;
}
