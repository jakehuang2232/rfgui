//! Checks and creates every resource a schedule uses, before any pass can
//! depend on one that does not exist.

use super::*;
use crate::view::frame_graph::schedule::cut::ResourceUse;
use crate::view::render_pass::render_target::{RENDER_TARGET_USAGES, transient_extent};
use crate::view::viewport::allocation_errors::CreationError;

/// A resource the device cannot provide, and who is affected.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AllocationFailure {
    pub(crate) resource: ResourceHandle,
    pub(crate) label: Option<String>,
    pub(crate) readers: Vec<AffectedPass>,
    pub(crate) writers: Vec<AffectedPass>,
    pub(crate) reason: AllocationFailureReason,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AffectedPass {
    pub(crate) unit: Unit,
    pub(crate) name: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AllocationFailureReason {
    /// The texture's longest side, as allocated, exceeds the device's limit.
    TextureTooLarge {
        side: u32,
        limit: u32,
    },
    BufferTooLarge {
        size: u64,
        limit: u64,
    },
    UnsupportedFormat(wgpu::TextureFormat),
    UnsupportedSampleCount {
        format: wgpu::TextureFormat,
        sample_count: u32,
    },
    /// The device was asked and refused.
    Creation(CreationError),
}

/// What a device says it can create.
pub(super) struct DeviceSupport {
    pub(super) limits: wgpu::Limits,
    pub(super) features: wgpu::Features,
}

impl DeviceSupport {
    /// Transient textures are allocated larger than declared.
    pub(super) fn check_texture(
        &self,
        desc: &TextureDesc,
        lifetime: ResourceLifetime,
    ) -> Result<(), AllocationFailureReason> {
        let limit = match desc.dimension() {
            wgpu::TextureDimension::D1 => self.limits.max_texture_dimension_1d,
            wgpu::TextureDimension::D2 => self.limits.max_texture_dimension_2d,
            wgpu::TextureDimension::D3 => self.limits.max_texture_dimension_3d,
        };
        let mut side = desc.width().max(desc.height());
        if side <= limit && lifetime == ResourceLifetime::Transient {
            let (width, height) = transient_extent(desc);
            side = width.max(height);
        }
        if side > limit {
            return Err(AllocationFailureReason::TextureTooLarge { side, limit });
        }

        let format = desc.format();
        if !self.features.contains(format.required_features()) {
            return Err(AllocationFailureReason::UnsupportedFormat(format));
        }
        // With this feature the adapter may support more than every device
        // does, which only creating the texture can tell.
        if self
            .features
            .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES)
        {
            return Ok(());
        }
        let guaranteed = format.guaranteed_format_features(self.features);
        if !guaranteed.allowed_usages.contains(RENDER_TARGET_USAGES) {
            return Err(AllocationFailureReason::UnsupportedFormat(format));
        }
        let sample_count = desc.sample_count().max(1);
        if !guaranteed.flags.sample_count_supported(sample_count) {
            return Err(AllocationFailureReason::UnsupportedSampleCount {
                format,
                sample_count,
            });
        }
        Ok(())
    }

    pub(super) fn check_buffer(&self, desc: &BufferDesc) -> Result<(), AllocationFailureReason> {
        let limit = self.limits.max_buffer_size;
        let mut size = desc.size;
        if size <= limit {
            size = Viewport::frame_buffer_capacity(size);
        }
        if size > limit {
            return Err(AllocationFailureReason::BufferTooLarge { size, limit });
        }
        Ok(())
    }
}

impl FrameGraph {
    /// Creates nothing if the device is known not to support something.
    /// Without a device there is nothing to do, and the passes find none
    /// either.
    pub(super) fn create_resources(
        &self,
        viewport: &mut Viewport,
        schedule: &Schedule,
        compiled: &CompiledGraph,
    ) -> Result<(), Vec<AllocationFailure>> {
        let Some(support) = viewport.device().map(|device| DeviceSupport {
            limits: device.limits(),
            features: device.features(),
        }) else {
            return Ok(());
        };
        let failures = self.check_resources(&support, schedule, compiled);
        if !failures.is_empty() {
            return Err(failures);
        }
        self.create_checked(viewport, compiled)
            .map_err(|(resources, error)| {
                // Nothing has been recorded, so the next attempt can assign
                // the textures anew.
                viewport.unbind_offscreen_render_targets();
                let reason = AllocationFailureReason::Creation(error);
                resources
                    .into_iter()
                    .map(|resource| self.allocation_failure(schedule, resource, reason.clone()))
                    .collect()
            })
    }

    /// Leaves out every command that reads something the device cannot
    /// provide, also what only such a resource leads to. Returns whether
    /// there was any: otherwise something the frame cannot do without needs
    /// the resource.
    pub(super) fn leave_out_unavailable(
        &mut self,
        failures: &[AllocationFailure],
        schedule: &Schedule,
        viewport: &mut Viewport,
    ) -> bool {
        for failure in failures {
            let label = failure.label.as_deref().unwrap_or("a resource");
            viewport.report_skipped_render_pass(format!(
                "the device cannot provide {label:?}: {:?}",
                failure.reason
            ));
            if let AllocationFailureReason::Creation(error) = &failure.reason
                && error.may_pass()
            {
                viewport.note_missing_work();
            }
        }
        let failed = failures.iter();
        let mut missing: FxHashSet<_> = failed
            .map(|failure| self.resource_id(failure.resource))
            .collect();
        // Passes come before those that read what they write.
        for &pass in &schedule.plan.order {
            let LogicalPass { unit, uses, .. } = &schedule.plan.passes[pass];
            // A list draws without what it samples, but not without its target.
            let needs = |it: &&ResourceUse| it.attachment || matches!(unit, Unit::Work(_));
            if uses
                .iter()
                .filter(needs)
                .any(|it| missing.contains(&it.resource))
            {
                let written = uses.iter().filter(|it| it.writes);
                missing.extend(written.map(|it| it.resource));
            }
        }
        self.leave_out_samplers(&missing, viewport)
    }

    pub(super) fn check_resources(
        &self,
        support: &DeviceSupport,
        schedule: &Schedule,
        compiled: &CompiledGraph,
    ) -> Vec<AllocationFailure> {
        compiled
            .resources
            .iter()
            .filter_map(|resource| {
                let checked = match resource.handle {
                    ResourceHandle::Texture(handle)
                        if resource.allocation_id.is_some() || resource.stable_key.is_some() =>
                    {
                        support.check_texture(self.texture(handle)?, resource.lifetime)
                    }
                    ResourceHandle::Buffer(handle) if resource.allocation_id.is_some() => {
                        support.check_buffer(self.buffers.get(handle.0 as usize)?)
                    }
                    // Not allocated by the graph.
                    _ => return None,
                };
                let reason = checked.err()?;
                Some(self.allocation_failure(schedule, resource.handle, reason))
            })
            .collect()
    }

    /// Stops at the first failure, because what comes after it may only fail
    /// for the same lack of memory. Returns every resource sharing the
    /// allocation that failed.
    fn create_checked(
        &self,
        viewport: &mut Viewport,
        compiled: &CompiledGraph,
    ) -> Result<(), (Vec<ResourceHandle>, CreationError)> {
        for allocation in &compiled.texture_allocations {
            // The textures sharing an allocation all ask for the same size.
            let Some(desc) = allocation
                .textures
                .first()
                .and_then(|&handle| self.texture(handle))
            else {
                continue;
            };
            let (id, is_scratch) = (allocation.allocation_id, allocation.is_scratch);
            viewport
                .create_offscreen_render_target(id, desc.clone(), is_scratch)
                .map_err(|error| {
                    let textures = allocation.textures.iter().copied();
                    (textures.map(ResourceHandle::Texture).collect(), error)
                })?;
        }
        for resource in &compiled.resources {
            let created = match resource.handle {
                ResourceHandle::Texture(handle) => {
                    let (Some(key), Some(desc)) = (resource.stable_key, self.texture(handle))
                    else {
                        continue;
                    };
                    if resource.allocation_id.is_some() {
                        continue;
                    }
                    viewport.create_persistent_render_target(key, desc.clone())
                }
                ResourceHandle::Buffer(handle) => {
                    let (Some(binding), Some(&desc)) = (
                        compiled.buffer_bindings.get(&handle),
                        self.buffers.get(handle.0 as usize),
                    ) else {
                        continue;
                    };
                    viewport.create_frame_buffer(BufferPoolSlot::Compiled(binding.slot), desc)
                }
            };
            created.map_err(|error| (vec![resource.handle], error))?;
        }
        Ok(())
    }

    fn allocation_failure(
        &self,
        schedule: &Schedule,
        resource: ResourceHandle,
        reason: AllocationFailureReason,
    ) -> AllocationFailure {
        let id = self.resource_id(resource);
        let passes_where = |uses: fn(&ResourceUse) -> bool| {
            schedule
                .plan
                .order
                .iter()
                .filter(|&&pass| {
                    schedule.plan.passes[pass]
                        .resource_use(id)
                        .is_some_and(uses)
                })
                .map(|&pass| AffectedPass {
                    unit: schedule.plan.passes[pass].unit,
                    name: self.scheduled_pass_name(schedule, pass),
                })
                .collect()
        };
        AllocationFailure {
            resource,
            label: match resource {
                ResourceHandle::Texture(handle) => self
                    .texture(handle)
                    .and_then(|desc| desc.label().map(str::to_owned)),
                ResourceHandle::Buffer(handle) => self
                    .buffers
                    .get(handle.0 as usize)
                    .and_then(|desc| desc.label.map(str::to_owned)),
            },
            readers: passes_where(|resource_use| resource_use.reads),
            writers: passes_where(|resource_use| resource_use.writes),
            reason,
        }
    }

    pub(super) fn texture(&self, handle: TextureHandle) -> Option<&TextureDesc> {
        self.textures.get(handle.0 as usize)
    }
}
