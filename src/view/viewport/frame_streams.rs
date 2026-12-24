//! Per-frame GPU buffers fed from CPU arrays that restart every frame.
//!
//! Preparation appends elements; after every pass has prepared, one flush
//! copies what is new in each array into its buffer, so a frame uploads
//! each stream with one copy however many passes fed it.
//!
//! An element that is the same as in the last frame, at the same index, can
//! be kept instead of appended. Then neither the array nor the buffer is
//! written for it.

use std::ops::Range;

#[cfg(not(target_arch = "wasm32"))]
use wgpu::util::StagingBelt;

/// Buffers unused for this many frames are released; an oversized buffer
/// that stayed below a quarter of its capacity this long is shrunk.
const MAX_IDLE_FRAMES: u64 = 120;

pub(super) struct FrameBufferEntry {
    pub(super) buffer: wgpu::Buffer,
    pub(super) size: u64,
    last_used_frame: u64,
    last_high_usage_frame: u64,
}

/// One growable buffer fed from a CPU array that restarts per frame.
pub(super) struct FrameStream<T> {
    /// This frame's elements, and behind them what the last frame had there.
    staged: Vec<T>,
    /// How many of `staged` are this frame's.
    len: usize,
    /// Leading elements already in `buffer` this frame.
    uploaded: usize,
    /// Encloses the elements appended since the previous flush.
    appended: Range<usize>,
    /// Counts the frames that had elements, and whenever they are lost.
    epoch: u32,
    pub(super) buffer: Option<FrameBufferEntry>,
    label: &'static str,
    initial_capacity: u64,
    /// How the buffer is bound; `COPY_DST` is added for the uploads.
    usage: wgpu::BufferUsages,
}

impl<T: bytemuck::Pod> FrameStream<T> {
    pub(super) const STRIDE: u64 = std::mem::size_of::<T>() as u64;

    pub(super) fn new(
        label: &'static str,
        initial_capacity: u64,
        usage: wgpu::BufferUsages,
    ) -> Self {
        Self {
            staged: Vec::new(),
            len: 0,
            uploaded: 0,
            appended: 0..0,
            epoch: 0,
            buffer: None,
            label,
            initial_capacity,
            usage,
        }
    }

    pub(super) fn restart(&mut self) {
        if self.len > 0 {
            self.epoch = self.epoch.wrapping_add(1);
        }
        self.len = 0;
        self.uploaded = 0;
        self.appended = 0..0;
    }

    /// The last frame's elements cannot be kept: they are not in the buffer.
    pub(super) fn forget(&mut self) {
        self.restart();
        self.staged.clear();
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// Changes from one frame to the next.
    pub(super) fn epoch(&self) -> u32 {
        self.epoch
    }

    pub(super) fn last(&self) -> Option<&T> {
        self.staged[..self.len].last()
    }

    pub(super) fn push(&mut self, element: T) {
        match self.staged.get_mut(self.len) {
            Some(place) => *place = element,
            None => self.staged.push(element),
        }
        if self.appended.is_empty() {
            self.appended.start = self.len;
        }
        self.len += 1;
        self.appended.end = self.len;
    }

    pub(super) fn extend(&mut self, elements: impl IntoIterator<Item = T>) {
        elements.into_iter().for_each(|element| self.push(element));
    }

    /// Goes on with the element that had this index in the frame `epoch`, if
    /// that was the last one and the index is next. Returns whether it is.
    pub(super) fn keep(&mut self, epoch: u32, index: usize) -> bool {
        let is_next =
            index == self.len && index < self.staged.len() && epoch.wrapping_add(1) == self.epoch;
        self.len += usize::from(is_next);
        is_next
    }

    pub(super) fn is_flushed(&self) -> bool {
        self.uploaded == self.len
    }

    /// Whether the next flush writes to the buffer.
    pub(super) fn has_appended(&self) -> bool {
        !self.appended.is_empty()
    }

    fn staged_bytes(&self) -> u64 {
        self.len as u64 * Self::STRIDE
    }

    fn create_buffer(&self, device: &wgpu::Device, size: u64, frame: u64) -> FrameBufferEntry {
        FrameBufferEntry {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size,
                usage: self.usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            size,
            last_used_frame: frame,
            last_high_usage_frame: frame,
        }
    }

    /// Uploads the elements staged since the previous flush. Returns whether
    /// the buffer was replaced, or `None` when it cannot hold the frame.
    pub(super) fn flush(
        &mut self,
        device: &wgpu::Device,
        uploader: &mut FrameStreamUploader<'_>,
        frame: u64,
    ) -> Option<bool> {
        if self.is_flushed() {
            return Some(false);
        }
        let needed = self.staged_bytes();
        let current = self.buffer.as_ref().map_or(0, |entry| entry.size);
        let mut replaced = false;
        if needed > current {
            let limits = device.limits();
            // A storage stream binds the whole buffer; a uniform stream binds
            // one element at a time, at a dynamic offset.
            let max_size = if self.usage.contains(wgpu::BufferUsages::STORAGE) {
                limits
                    .max_storage_buffer_binding_size
                    .min(limits.max_buffer_size)
            } else {
                limits.max_buffer_size
            };
            if needed > max_size {
                return None;
            }
            let mut size = current.max(self.initial_capacity).max(Self::STRIDE);
            while size < needed {
                size = size.saturating_mul(2);
            }
            // Commands already recorded in this frame keep the old buffer
            // alive; destroying it here would invalidate them. Drop the handle
            // and re-upload the whole frame into the new buffer.
            self.buffer = Some(self.create_buffer(device, size.min(max_size), frame));
            self.appended = 0..self.len;
            replaced = true;
        }
        let entry = self.buffer.as_mut()?;
        let appended = std::mem::replace(&mut self.appended, 0..0);
        if !appended.is_empty() {
            uploader.write(
                &entry.buffer,
                appended.start as u64 * Self::STRIDE,
                bytemuck::cast_slice(&self.staged[appended]),
            );
        }
        entry.last_used_frame = frame;
        if needed.saturating_mul(2) > entry.size {
            entry.last_high_usage_frame = frame;
        }
        self.uploaded = self.len;
        Some(replaced)
    }

    /// The buffer for binding, created empty when nothing was uploaded yet.
    pub(super) fn ensure_buffer(&mut self, device: &wgpu::Device, frame: u64) -> wgpu::Buffer {
        if self.buffer.is_none() {
            self.buffer = Some(self.create_buffer(device, self.initial_capacity, frame));
        }
        self.buffer
            .as_ref()
            .map(|entry| entry.buffer.clone())
            .expect("frame buffer was just ensured")
    }

    /// Runs before the frame restarts, so `staged` still describes the
    /// previous frame's usage. Returns whether the buffer changed.
    pub(super) fn reclaim(&mut self, device: Option<&wgpu::Device>, frame: u64) -> bool {
        let Some(entry) = self.buffer.as_ref() else {
            return false;
        };
        if frame.saturating_sub(entry.last_used_frame) > MAX_IDLE_FRAMES {
            if let Some(entry) = self.buffer.take() {
                entry.buffer.destroy();
            }
            self.forget();
            self.staged = Vec::new();
            return true;
        }
        let previous_usage = self.staged_bytes();
        let should_shrink = entry.size > self.initial_capacity
            && previous_usage.saturating_mul(4) <= entry.size
            && frame.saturating_sub(entry.last_high_usage_frame) > MAX_IDLE_FRAMES;
        let Some(device) = device.filter(|_| should_shrink) else {
            return false;
        };
        let new_size = previous_usage
            .max(1)
            .checked_next_power_of_two()
            .unwrap_or(u64::MAX)
            .max(self.initial_capacity);
        let replacement = self.create_buffer(device, new_size, frame);
        if let Some(old) = self.buffer.replace(replacement) {
            old.buffer.destroy();
        }
        self.forget();
        self.staged
            .shrink_to((new_size / Self::STRIDE).try_into().unwrap_or(usize::MAX));
        true
    }

    pub(super) fn release(&mut self) {
        if let Some(entry) = self.buffer.take() {
            entry.buffer.destroy();
        }
        self.forget();
        self.staged = Vec::new();
    }
}

/// Copies staged bytes into frame buffers at the current frame position.
pub(super) struct FrameStreamUploader<'a> {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) staging_belt: &'a mut StagingBelt,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) encoder: &'a mut wgpu::CommandEncoder,
    #[cfg(target_arch = "wasm32")]
    pub(super) queue: &'a wgpu::Queue,
}

impl FrameStreamUploader<'_> {
    fn write(&mut self, buffer: &wgpu::Buffer, offset: u64, bytes: &[u8]) {
        // On WebGPU, StagingBelt's async mapping may not resolve before the
        // next frame; queue writes have no mapping dependency.
        #[cfg(target_arch = "wasm32")]
        self.queue.write_buffer(buffer, offset, bytes);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let size = wgpu::BufferSize::new(bytes.len() as u64).expect("nonempty frame upload");
            let mut mapped = self
                .staging_belt
                .write_buffer(self.encoder, buffer, offset, size);
            mapped.slice(..).copy_from_slice(bytes);
        }
    }
}
