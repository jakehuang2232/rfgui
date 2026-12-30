//! Resizing a window that DirectComposition shows.
//!
//! A swap chain shows nothing from the time it gets a new size until its next
//! picture is on the screen. Windows covers that up if the swap chain belongs
//! to a window, but not if it belongs to a visual, and then what is behind the
//! window flashes. So every size gets a visual and a surface of its own, which
//! take the place of the ones before once they have a picture.

use super::GpuContext;
use std::ffi::c_void;
use std::ptr::NonNull;

/// The DirectComposition visuals of one window, for
/// [`Viewport::use_composition_visuals`](super::Viewport::use_composition_visuals).
///
/// # Safety
///
/// What [`create`](Self::create) returns has to be a valid
/// `IDCompositionVisual`, at least until the next call of a method here.
pub unsafe trait CompositionVisuals {
    /// A new visual that the window does not show yet. It takes the place of
    /// an earlier one that was never shown. `None` if there is no way to make
    /// one.
    fn create(&mut self) -> Option<NonNull<c_void>>;

    /// Show the visual that was created last, and in the same step no longer
    /// the one before.
    fn show(&mut self);
}

/// Keeps what is on the screen until there is something to take its place. `S`
/// is a surface.
pub(super) struct HeldSurfaces<S> {
    /// On the screen, while the current one has no picture.
    shown: Option<S>,
    /// Nobody has seen the current one yet.
    waits: bool,
    visuals: Box<dyn CompositionVisuals>,
}

impl<S> HeldSurfaces<S> {
    /// For a current surface on the visual that was created last.
    pub(super) fn new(visuals: Box<dyn CompositionVisuals>) -> Self {
        Self {
            shown: None,
            waits: true,
            visuals,
        }
    }

    /// Puts another surface in the place of `current` if that is on the
    /// screen, so that it can be configured unseen. If that fails, it stays.
    fn renew(&mut self, current: &mut S, on_visual: impl FnOnce(NonNull<c_void>) -> Option<S>) {
        if self.waits {
            return;
        }
        if let Some(next) = self.visuals.create().and_then(on_visual) {
            self.shown = Some(std::mem::replace(current, next));
            self.waits = true;
        }
    }

    /// The current surface has a picture, which is complete after `finish`.
    pub(super) fn presented(&mut self, finish: impl FnOnce()) {
        if std::mem::take(&mut self.waits) {
            finish();
            self.visuals.show();
            self.shown = None;
        }
    }
}

/// Only DX12 knows visuals.
#[cfg_attr(not(all(windows, feature = "dx12")), allow(unused_variables))]
pub(super) fn surface_on(
    instance: &wgpu::Instance,
    visual: NonNull<c_void>,
) -> Option<wgpu::Surface<'static>> {
    #[cfg(all(windows, feature = "dx12"))]
    {
        let target = wgpu::SurfaceTargetUnsafe::CompositionVisual(visual.as_ptr());
        // SAFETY: `CompositionVisuals` promises a valid visual, and the surface
        // counts as one of its owners.
        unsafe { instance.create_surface_unsafe(target) }.ok()
    }
    #[cfg(not(all(windows, feature = "dx12")))]
    None
}

impl GpuContext {
    /// Gives the surface the size and format of `surface_config`.
    pub(super) fn configure_surface(&mut self) {
        let (Some(device), Some(surface)) = (&self.device, &mut self.surface) else {
            return;
        };
        if let (Some(held), Some(instance)) = (&mut self.held_surfaces, &self.instance) {
            held.renew(surface, |visual| surface_on(instance, visual));
        }
        surface.configure(device, &self.surface_config);
    }
}

#[cfg(test)]
mod tests;
