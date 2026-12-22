//! What the last frame scheduled and allocated, kept for the next one.

use super::*;
use crate::view::frame_graph::schedule::cache::ScheduleCache;

#[cfg(test)]
mod tests;

/// Refers to resources by number and key only. Whether they still exist is
/// checked every frame, so the cache may outlive them and the device.
#[derive(Default)]
pub(crate) struct ScheduledCache {
    pub(super) schedules: ScheduleCache,
    allocation: Option<CachedAllocation>,
}

struct CachedAllocation {
    input: AllocationInput<'static>,
    compiled: Rc<CompiledGraph>,
}

/// Everything planning the allocations depends on.
#[derive(PartialEq, Eq)]
struct AllocationInput<'a> {
    /// By first use.
    resources: Vec<AllocatedResource<'a>>,
    /// Textures the surface takes the place of.
    texture_bindings: TextureBindings,
}

/// A resource the schedule uses. Uses are counted in steps, not passes,
/// because everything in one render pass is in use at once.
#[derive(PartialEq, Eq)]
struct AllocatedResource<'a> {
    handle: ResourceHandle,
    metadata: ResourceMetadata,
    first_step: usize,
    last_step: usize,
    desc: AllocationDesc<'a>,
}

#[derive(PartialEq, Eq)]
enum AllocationDesc<'a> {
    Texture(SlotDesc<'a>),
    Buffer(wgpu::BufferUsages),
    /// Not allocated by the plan, so nothing about the resource matters to it.
    Kept,
}

impl ScheduledCache {
    /// Plans allocations for the resources the schedule uses, unless the last
    /// plan was made from the same input.
    pub(super) fn allocate(
        &mut self,
        graph: &FrameGraph,
        schedule: &Schedule,
    ) -> Rc<CompiledGraph> {
        let input = graph.allocation_input(schedule);
        if let Some(cached) = &self.allocation
            && cached.input == input
        {
            self.schedules.reuse.allocation = true;
            return Rc::clone(&cached.compiled);
        }
        let compiled = Rc::new(plan_allocations(&input));
        self.allocation = Some(CachedAllocation {
            input: input.into_owned(),
            compiled: Rc::clone(&compiled),
        });
        compiled
    }
}

impl AllocationInput<'_> {
    fn into_owned(self) -> AllocationInput<'static> {
        let resources = self.resources.into_iter();
        AllocationInput {
            resources: resources
                .map(|resource| AllocatedResource {
                    handle: resource.handle,
                    metadata: resource.metadata,
                    first_step: resource.first_step,
                    last_step: resource.last_step,
                    desc: match resource.desc {
                        AllocationDesc::Texture(desc) => AllocationDesc::Texture(desc.into_owned()),
                        AllocationDesc::Buffer(usage) => AllocationDesc::Buffer(usage),
                        AllocationDesc::Kept => AllocationDesc::Kept,
                    },
                })
                .collect(),
            texture_bindings: self.texture_bindings,
        }
    }
}

impl FrameGraph {
    fn allocation_input(&self, schedule: &Schedule) -> AllocationInput<'_> {
        let mut texture_bindings = TextureBindings::default();
        if let Ok(forwarding) = &schedule.rewrite {
            let depth_stencil = forwarding
                .depth_stencil
                .map(|resource| (resource, ExternalTextureBinding::SurfaceDepthStencil));
            let color = (forwarding.color, ExternalTextureBinding::SurfaceColor);
            for (resource, binding) in std::iter::once(color).chain(depth_stencil) {
                if let Some(ResourceHandle::Texture(handle)) = self.resource_handle(resource) {
                    texture_bindings.insert(handle, binding);
                }
            }
        }
        let resources = schedule
            .plan
            .resource_spans
            .iter()
            .filter_map(|span| {
                let handle = self.resource_handle(span.resource)?;
                let metadata = self.resource_metadata(handle);
                let desc = match handle {
                    _ if metadata.lifetime != ResourceLifetime::Transient => None,
                    ResourceHandle::Texture(handle) => self
                        .slot_desc(handle, TextureSharing::SameExtent)
                        .map(AllocationDesc::Texture),
                    ResourceHandle::Buffer(BufferHandle(id)) => self
                        .buffers
                        .get(id as usize)
                        .map(|desc| AllocationDesc::Buffer(desc.usage)),
                };
                Some(AllocatedResource {
                    handle,
                    metadata,
                    first_step: span.first_step,
                    last_step: span.last_step,
                    desc: desc.unwrap_or(AllocationDesc::Kept),
                })
            })
            .collect();
        AllocationInput {
            resources,
            texture_bindings,
        }
    }
}

/// Who writes and reads a resource stays with the schedule.
fn plan_allocations(input: &AllocationInput<'_>) -> CompiledGraph {
    let descs: FxHashMap<_, _> = input
        .resources
        .iter()
        .map(|resource| (resource.handle, &resource.desc))
        .collect();
    let mut resources: Vec<_> = input
        .resources
        .iter()
        .map(|resource| CompiledResource {
            handle: resource.handle,
            stable_key: resource.metadata.stable_key,
            kind: resource.metadata.kind,
            allocation_class: resource.metadata.allocation_class,
            lifetime: resource.metadata.lifetime,
            first_use_pass_index: resource.first_step,
            last_use_pass_index: resource.last_step,
            producer_passes: Vec::new(),
            consumer_passes: Vec::new(),
            allocation_id: None,
            allocation_owner: AllocationOwner::AllocatorManaged,
            external_binding: None,
        })
        .collect();
    resources.sort_by_key(|resource| resource_sort_key(resource.handle));
    let (resources, allocation_plan, texture_allocation_ids, buffer_bindings) =
        FrameGraph::allocate_compiled_resources(
            resources,
            &[],
            &[],
            &input.texture_bindings,
            |handle| match descs.get(&ResourceHandle::Texture(handle)) {
                Some(AllocationDesc::Texture(desc)) => Some(desc.clone()),
                _ => None,
            },
            |handle| match descs.get(&ResourceHandle::Buffer(handle)) {
                Some(AllocationDesc::Buffer(usage)) => Some(*usage),
                _ => None,
            },
        );
    let texture_stable_keys = resources
        .iter()
        .filter_map(|resource| match resource.handle {
            ResourceHandle::Texture(handle) => Some((handle, resource.stable_key?)),
            ResourceHandle::Buffer(_) => None,
        })
        .collect();
    CompiledGraph {
        resources,
        allocation_plan,
        texture_allocation_ids,
        buffer_bindings,
        texture_stable_keys,
        texture_bindings: input.texture_bindings.clone(),
        ..CompiledGraph::default()
    }
}
