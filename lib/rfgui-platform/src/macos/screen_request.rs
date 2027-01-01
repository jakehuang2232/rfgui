//! Keeps the screen on.
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, ns_string};

/// macOS takes it back by itself when the process ends.
pub(crate) struct ScreenRequest(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl ScreenRequest {
    pub(crate) fn new() -> Self {
        let options = NSActivityOptions::IdleDisplaySleepDisabled
            | NSActivityOptions::IdleSystemSleepDisabled;
        let reason = ns_string!("The user watches the screen");
        Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, reason))
    }
}

impl Drop for ScreenRequest {
    fn drop(&mut self) {
        // SAFETY: this is what `beginActivityWithOptions_reason` returned, and
        // it ends only once.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}
