//! Errors raised by creating pooled textures and buffers.
//!
//! Native backends report them before the creating call returns. WebGPU
//! reports them after the browser's event loop has run, by which time the
//! pool may have put something else in the same place, so each creation is
//! remembered together with the allocation it made.

use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use super::{BufferPoolSlot, Viewport};
use crate::view::frame_graph::{AllocationId, BufferDesc, PersistentTextureKey, TextureDesc};
use crate::view::render_pass::render_target::CreatedRenderTarget;

#[cfg(test)]
pub(crate) mod creation_failure_test_support;
#[cfg(test)]
mod tests;

/// Why the device did not create a resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CreationError {
    OutOfMemory,
    Rejected(String),
    /// Not known yet. Only said while creations are confirmed before use.
    Unconfirmed,
}

impl CreationError {
    /// Whether asking again can succeed although nothing about the resource
    /// changed.
    pub(crate) fn may_pass(&self) -> bool {
        !matches!(self, Self::Rejected(_))
    }
}

impl From<wgpu::Error> for CreationError {
    fn from(error: wgpu::Error) -> Self {
        match error {
            wgpu::Error::OutOfMemory { .. } => Self::OutOfMemory,
            other => Self::Rejected(other.to_string()),
        }
    }
}

type ScopeResult = Pin<Box<dyn Future<Output = Option<wgpu::Error>>>>;

/// The error scopes around one creation, until all of them have reported.
pub(crate) struct CreationErrors {
    unreported: Vec<ScopeResult>,
}

impl CreationErrors {
    /// Runs `create` inside its own error scopes. They are pushed and popped
    /// here because wgpu keeps a stack per thread and panics when it is
    /// popped out of order.
    pub(crate) fn catch<T>(device: &wgpu::Device, create: impl FnOnce() -> T) -> (T, Self) {
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let out_of_memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let created = create();
        let out_of_memory: ScopeResult = Box::pin(out_of_memory.pop());
        let validation: ScopeResult = Box::pin(validation.pop());
        // Using a texture that ran out of memory is a validation error as
        // well, so the cause comes first.
        let unreported = vec![out_of_memory, validation];
        (created, Self { unreported })
    }

    /// Asks each scope once, without waiting.
    fn poll(&mut self) -> Poll<Option<CreationError>> {
        let mut context = Context::from_waker(Waker::noop());
        let mut error = None;
        self.unreported.retain_mut(|scope| {
            if error.is_some() {
                return false;
            }
            match scope.as_mut().poll(&mut context) {
                Poll::Pending => true,
                Poll::Ready(reported) => {
                    error = reported;
                    false
                }
            }
        });
        match error {
            Some(error) => Poll::Ready(Some(error.into())),
            None if self.unreported.is_empty() => Poll::Ready(None),
            None => Poll::Pending,
        }
    }
}

/// Where a pool keeps an allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AllocationSlot {
    /// An entry of the offscreen render target pool.
    RenderTarget(u32),
    FrameBuffer(BufferPoolSlot, wgpu::BufferUsages),
}

/// Tells one allocation from every other one made in the same place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AllocationIdentity {
    pub(crate) device_generation: u64,
    pub(crate) slot: AllocationSlot,
    pub(crate) generation: u64,
}

/// Creations whose errors have not been reported yet.
#[derive(Default)]
pub(super) struct PendingCreations(Vec<(AllocationIdentity, CreationErrors)>);

impl PendingCreations {
    fn contains(&self, identity: &AllocationIdentity) -> bool {
        self.0.iter().any(|(pending, _)| pending == identity)
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// Asks each creation once. Returns the failed ones whose allocation is
    /// still in place; errors of replaced allocations are dropped. `current`
    /// tells what a slot holds now.
    fn take_failures(
        &mut self,
        current: impl Fn(AllocationSlot) -> Option<AllocationIdentity>,
    ) -> Vec<(AllocationIdentity, CreationError)> {
        let mut failures = Vec::new();
        self.0.retain_mut(|(identity, errors)| match errors.poll() {
            Poll::Pending => true,
            Poll::Ready(error) => {
                if let Some(error) = error
                    && current(identity.slot) == Some(*identity)
                {
                    failures.push((*identity, error));
                }
                false
            }
        });
        failures
    }
}

impl Viewport {
    /// Makes sure the pool holds a texture for a transient allocation, and
    /// reports it if creating one failed. A later error is picked up at the
    /// start of a frame. Does nothing without a device.
    ///
    /// One that `is_scratch` holds nothing outside of a render pass.
    pub(crate) fn create_offscreen_render_target(
        &mut self,
        allocation_id: AllocationId,
        desc: TextureDesc,
        is_scratch: bool,
    ) -> Result<(), CreationError> {
        let Some(device) = self.gpu.device.as_ref() else {
            return Ok(());
        };
        #[cfg(test)]
        creation_failure_test_support::check(desc.label())?;
        let sample_count = desc.sample_count().max(1);
        let is_memoryless = is_scratch && self.gpu.scratch_depth_view.is_some();
        let pool = &mut self.frame.offscreen_render_target_pool;
        let created =
            pool.acquire_checked(device, allocation_id, desc, sample_count, is_memoryless);
        let entry = pool.transient_entry(allocation_id);
        self.check_render_target(entry, created)
    }

    /// As `create_offscreen_render_target`, for a persistent texture.
    pub(crate) fn create_persistent_render_target(
        &mut self,
        stable_key: PersistentTextureKey,
        desc: TextureDesc,
    ) -> Result<(), CreationError> {
        let Some(device) = self.gpu.device.as_ref() else {
            return Ok(());
        };
        #[cfg(test)]
        creation_failure_test_support::check(desc.label())?;
        let sample_count = desc.sample_count().max(1);
        let pool = &mut self.frame.offscreen_render_target_pool;
        let created = pool.acquire_persistent_checked(device, stable_key, desc, sample_count);
        let entry = pool.persistent_entry(stable_key);
        self.check_render_target(entry, created)
    }

    /// As `create_offscreen_render_target`, for a frame buffer.
    pub(crate) fn create_frame_buffer(
        &mut self,
        slot: BufferPoolSlot,
        desc: BufferDesc,
    ) -> Result<(), CreationError> {
        let created = self.acquire_frame_buffer_checked(slot, desc);
        self.check_creation(AllocationSlot::FrameBuffer(slot, desc.usage), created)
    }

    /// Lets the transient textures bound this frame be assigned again, after
    /// a compile that failed before anything was recorded.
    pub(crate) fn unbind_offscreen_render_targets(&mut self) {
        self.frame.offscreen_render_target_pool.unbind_transients();
    }

    /// Drops what this frame does not need, if there is any. Its textures
    /// have to be bound already, or unbound again.
    pub(crate) fn release_unused_render_targets(&mut self) -> bool {
        self.release_unshown_scene_targets();
        self.frame.offscreen_render_target_pool.release_unused()
    }

    /// Everything a frame needs exists.
    pub(crate) fn creations_succeeded(&mut self) {
        self.gpu.errors.confirms_creations = false;
    }

    fn check_render_target(
        &mut self,
        entry: Option<u32>,
        created: Option<CreatedRenderTarget>,
    ) -> Result<(), CreationError> {
        let Some(entry) = entry else {
            return Ok(());
        };
        let created = created.map(|created| (created.generation, created.errors));
        self.check_creation(AllocationSlot::RenderTarget(entry), created)
    }

    fn check_creation(
        &mut self,
        slot: AllocationSlot,
        created: Option<(u64, CreationErrors)>,
    ) -> Result<(), CreationError> {
        if let Some((generation, mut errors)) = created {
            match errors.poll() {
                Poll::Ready(None) => {}
                Poll::Ready(Some(error)) => {
                    self.discard_allocation(slot);
                    return Err(error);
                }
                Poll::Pending => {
                    let identity = self.identify(slot, generation);
                    let pending = self.gpu.errors.pending_creations_mut();
                    pending.0.push((identity, errors));
                }
            }
        }
        let current = self.current_allocation(slot);
        let errors = &mut self.gpu.errors;
        if errors.confirms_creations
            && current.is_some_and(|current| errors.pending_creations_mut().contains(&current))
        {
            return Err(CreationError::Unconfirmed);
        }
        Ok(())
    }

    /// Drops allocations whose creation turned out to have failed, and
    /// returns why each did.
    pub(super) fn discard_late_failures(&mut self) -> Vec<(AllocationIdentity, CreationError)> {
        let mut pending = std::mem::take(self.gpu.errors.pending_creations_mut());
        let failures = pending.take_failures(|slot| self.current_allocation(slot));
        *self.gpu.errors.pending_creations_mut() = pending;
        for (identity, _) in &failures {
            self.discard_allocation(identity.slot);
        }
        // A frame that uses such a texture is rejected as a whole. So until
        // creating works again, nothing is used before it is known to exist.
        self.gpu.errors.confirms_creations |= !failures.is_empty();
        failures
    }

    fn current_allocation(&self, slot: AllocationSlot) -> Option<AllocationIdentity> {
        let generation = match slot {
            AllocationSlot::RenderTarget(entry_id) => self
                .frame
                .offscreen_render_target_pool
                .generation(entry_id)?,
            AllocationSlot::FrameBuffer(slot, usage) => {
                self.frame.frame_buffer_pool.get(&(slot, usage))?.generation
            }
        };
        Some(self.identify(slot, generation))
    }

    fn identify(&self, slot: AllocationSlot, generation: u64) -> AllocationIdentity {
        AllocationIdentity {
            device_generation: self.gpu.errors.device_generation(),
            slot,
            generation,
        }
    }

    fn discard_allocation(&mut self, slot: AllocationSlot) {
        match slot {
            AllocationSlot::RenderTarget(entry_id) => {
                self.frame.offscreen_render_target_pool.discard(entry_id);
            }
            AllocationSlot::FrameBuffer(slot, usage) => {
                self.frame.frame_buffer_pool.remove(&(slot, usage));
            }
        }
    }
}
