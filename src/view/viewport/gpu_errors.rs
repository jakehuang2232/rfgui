//! What the GPU reports outside any error scope, and drawing again after it.

use std::io::Write;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::Viewport;
use super::allocation_errors::PendingCreations;

#[cfg(test)]
mod tests;

/// Reports of one device. wgpu calls in from any thread and from inside any
/// call, possibly holding locks, so its callbacks only write here and the
/// viewport looks between frames.
#[derive(Default)]
struct Inbox(Mutex<Reports>);

#[derive(Default)]
struct Reports {
    error: bool,
    device_lost: bool,
    /// Messages already printed. An error that every frame repeats is printed
    /// once.
    printed: Vec<String>,
}

impl Inbox {
    const REMEMBERED_MESSAGES: usize = 16;

    fn reports(&self) -> MutexGuard<'_, Reports> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn error(&self, error: &wgpu::Error) {
        self.reports().error = true;
        match error {
            // Its own message leaves out what could not be allocated.
            wgpu::Error::OutOfMemory { source } => {
                self.print(format!("GPU error: {error}: {source}"));
            }
            _ => self.print(format!("GPU error: {error}")),
        }
    }

    fn device_lost(&self, reason: wgpu::DeviceLostReason, message: &str) {
        self.reports().device_lost = true;
        self.print(format!("GPU device lost ({reason:?}): {message}"));
    }

    fn print(&self, message: String) {
        {
            let printed = &mut self.reports().printed;
            if printed.contains(&message) {
                return;
            }
            if printed.len() == Self::REMEMBERED_MESSAGES {
                printed.remove(0);
            }
            printed.push(message.clone());
        }
        // `eprintln!` panics when stderr is closed.
        let _ = writeln!(std::io::stderr(), "[warn] {message}");
    }
}

/// Collects what a device reports, in place of wgpu's default panic.
pub(super) struct DeviceReports(Arc<Inbox>);

impl DeviceReports {
    pub(super) fn of(device: &wgpu::Device) -> Self {
        let reports = Arc::<Inbox>::default();
        let inbox = reports.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| inbox.error(&error)));
        let inbox = reports.clone();
        device.set_device_lost_callback(move |reason, message| {
            inbox.device_lost(reason, &message);
        });
        Self(reports)
    }

    pub(super) fn device_is_lost(&self) -> bool {
        self.0.reports().device_lost
    }
}

/// Limits how often an error may cause a redraw. One the frame itself raises
/// comes back with every redraw, and nothing else would ever stop them.
#[derive(Default)]
struct ErrorRetries {
    /// Redraws since the last frame that raised no error.
    attempts: u32,
    submitted_since_error: bool,
}

impl ErrorRetries {
    /// With the delays of an aborted frame, about a second in all.
    const LIMIT: u32 = 6;

    /// Records an error. Returns whether to draw again because of it.
    fn error(&mut self) -> bool {
        self.submitted_since_error = false;
        let retry = self.attempts < Self::LIMIT;
        self.attempts += u32::from(retry);
        retry
    }

    fn submitted(&mut self) {
        self.submitted_since_error = true;
    }

    /// Records that no error is waiting. Only this proves the last submission
    /// was good, because WebGPU reports its errors after it.
    fn no_error(&mut self) {
        if self.submitted_since_error {
            self.attempts = 0;
        }
    }
}

#[derive(Default)]
pub(super) struct GpuErrors {
    inbox: Arc<Inbox>,
    retries: ErrorRetries,
    /// Changes whenever allocations of the device before are gone.
    device_generation: u64,
    pending_creations: PendingCreations,
    /// Creating something failed after a frame had used it.
    pub(super) confirms_creations: bool,
}

impl GpuErrors {
    /// From now on, acts on the reports of a device the viewport is about to
    /// use. Those of an earlier device are lost with its inbox.
    pub(super) fn receive(&mut self, reports: DeviceReports) {
        self.inbox = reports.0;
        self.retries = ErrorRetries::default();
        self.start_device_generation();
    }

    fn start_device_generation(&mut self) {
        self.device_generation += 1;
        self.pending_creations.clear();
        self.confirms_creations = false;
    }

    pub(super) fn device_generation(&self) -> u64 {
        self.device_generation
    }

    pub(super) fn pending_creations_mut(&mut self) -> &mut PendingCreations {
        &mut self.pending_creations
    }

    fn take_error(&self) -> bool {
        std::mem::take(&mut self.inbox.reports().error)
    }

    fn take_device_lost(&self) -> bool {
        std::mem::take(&mut self.inbox.reports().device_lost)
    }
}

impl Viewport {
    /// Acts on what the GPU reported since the last frame.
    pub(super) fn receive_gpu_errors(&mut self) {
        if self.frame.frame_state.is_some() {
            return;
        }
        if self.gpu.errors.take_device_lost() {
            self.gpu.errors.start_device_generation();
            // Hosts attach again when the surface is gone. Drawing cannot
            // help before that.
            self.detach_surface();
            self.frame.render_required = false;
        }
        let failures = self.discard_late_failures();
        for (identity, error) in &failures {
            self.gpu.errors.inbox.print(format!(
                "GPU allocation failed: {:?}: {error:?}",
                identity.slot
            ));
        }
        if self.gpu.errors.take_error() || !failures.is_empty() {
            self.retry_after_gpu_error();
        } else {
            self.gpu.errors.retries.no_error();
        }
    }

    /// Notices errors of the frame just submitted, which nothing else would
    /// bring to light if the scene stays as it is.
    pub(super) fn check_submitted_frame(&mut self) {
        if !self.gpu.errors.take_error() {
            self.gpu.errors.retries.submitted();
        } else if self.retry_after_gpu_error() {
            self.frame.consecutive_aborts = self.gpu.errors.retries.attempts;
        }
        self.retry_missing_work();
    }

    /// The frame leaves something out that may work when it is tried again,
    /// although nothing else asks for another frame.
    pub(crate) fn note_missing_work(&mut self) {
        self.frame.misses_work = true;
    }

    #[cfg(test)]
    pub(crate) fn missing_work_retries_for_test(&self) -> u32 {
        self.frame.missing_work_retries
    }

    /// Tries again for as long as something is missing, at the pace of
    /// aborted frames.
    fn retry_missing_work(&mut self) {
        if !std::mem::take(&mut self.frame.misses_work) {
            self.frame.missing_work_retries = 0;
            return;
        }
        let retries = self.frame.missing_work_retries.saturating_add(1);
        self.frame.missing_work_retries = retries;
        self.frame.render_required = true;
        self.frame.consecutive_aborts = self.frame.consecutive_aborts.max(retries);
    }

    /// Asks for another frame unless too many have failed in a row.
    fn retry_after_gpu_error(&mut self) -> bool {
        let retry = self.gpu.errors.retries.error();
        if retry {
            // A rejected submission leaves the textures it was to fill empty,
            // while the caches count them as drawn.
            self.release_render_resource_caches();
            self.frame.render_required = true;
        }
        retry
    }
}
