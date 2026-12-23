//! What the last frame scheduled and allocated, kept for the next one.

use super::texture_slots::{SlotDesc, TextureSlots};
use super::*;
use crate::view::frame_graph::schedule::cache::ScheduleCache;
use std::cmp::Reverse;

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
                        .textures
                        .get(handle.0 as usize)
                        .map(|desc| AllocationDesc::Texture(SlotDesc::new(desc, span.is_scratch))),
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

fn plan_allocations(input: &AllocationInput<'_>) -> CompiledGraph {
    let mut textures: Vec<_> = input
        .resources
        .iter()
        .filter_map(|resource| match (resource.handle, &resource.desc) {
            (ResourceHandle::Texture(handle), AllocationDesc::Texture(desc))
                if !input.texture_bindings.contains_key(&handle) =>
            {
                Some((handle, desc, resource))
            }
            _ => None,
        })
        .collect();
    textures.sort_by_key(|(TextureHandle(handle), desc, resource)| {
        let size = Reverse((desc.area(), desc.width, desc.height));
        (resource.first_step, size, resource.last_step, *handle)
    });
    let mut texture_slots = TextureSlots::default();
    let mut texture_allocations: Vec<TextureAllocation> = Vec::new();
    let mut texture_allocation_ids = FxHashMap::default();
    for (handle, desc, resource) in textures {
        let index = texture_slots.assign(
            desc,
            resource.first_step,
            resource.last_step,
            texture_allocations.len(),
        );
        let allocation_id = AllocationId(index as u32);
        if index == texture_allocations.len() {
            texture_allocations.push(TextureAllocation {
                allocation_id,
                textures: Vec::new(),
                is_scratch: desc.is_scratch,
            });
        }
        texture_allocations[index].textures.push(handle);
        texture_allocation_ids.insert(handle, allocation_id);
    }

    let mut ordered: Vec<_> = input.resources.iter().collect();
    ordered.sort_by_key(|resource| resource_sort_key(resource.handle));
    // Every transient buffer has its own slot among those of its usage.
    let mut next_slot = FxHashMap::<wgpu::BufferUsages, u32>::default();
    let mut buffer_bindings = BufferAllocations::default();
    let mut texture_stable_keys = FxHashMap::default();
    let resources = ordered
        .into_iter()
        .map(|resource| {
            let allocation_id = match (resource.handle, &resource.desc) {
                (ResourceHandle::Buffer(handle), AllocationDesc::Buffer(usage)) => {
                    let next_id = texture_allocations.len() + buffer_bindings.len();
                    let id = AllocationId(next_id as u32);
                    let slot = next_slot.entry(*usage).or_default();
                    buffer_bindings.insert(handle, BufferAllocation { id, slot: *slot });
                    *slot += 1;
                    Some(id)
                }
                (ResourceHandle::Buffer(_), _) => None,
                (ResourceHandle::Texture(handle), _) => {
                    if let Some(key) = resource.metadata.stable_key {
                        texture_stable_keys.insert(handle, key);
                    }
                    texture_allocation_ids.get(&handle).copied()
                }
            };
            CompiledResource {
                handle: resource.handle,
                stable_key: resource.metadata.stable_key,
                lifetime: resource.metadata.lifetime,
                allocation_id,
            }
        })
        .collect();
    CompiledGraph {
        resources,
        texture_allocations,
        texture_allocation_ids,
        buffer_bindings,
        texture_stable_keys,
        texture_bindings: input.texture_bindings.clone(),
    }
}
