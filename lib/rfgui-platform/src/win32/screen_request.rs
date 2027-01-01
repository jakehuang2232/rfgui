//! Keeps the screen on.
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Power::{
    PowerCreateRequest, PowerRequestDisplayRequired, PowerSetRequest,
};
use windows_sys::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows_sys::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows_sys::w;

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// Whether windows should refuse the screen saver. The request alone stops it,
/// but the documentation does not promise that.
pub(super) fn is_active() -> bool {
    ACTIVE.load(Ordering::Relaxed) > 0
}

/// `powercfg /requests` lists it. Windows takes it back by itself when the
/// process ends.
pub(crate) struct ScreenRequest(HANDLE);

impl ScreenRequest {
    pub(crate) fn new() -> Self {
        ACTIVE.fetch_add(1, Ordering::Relaxed);
        let reason = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: w!("The user watches the screen").cast_mut(),
            },
        };
        // SAFETY: Windows only reads the text, which ends with a zero.
        let request = unsafe { PowerCreateRequest(&reason) };
        if request.is_null() || request == INVALID_HANDLE_VALUE {
            return Self(null_mut());
        }
        // SAFETY: the handle is valid until this is dropped.
        unsafe { PowerSetRequest(request, PowerRequestDisplayRequired) };
        Self(request)
    }
}

impl Drop for ScreenRequest {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
        if !self.0.is_null() {
            // SAFETY: nothing else has the handle. Closing it ends the request.
            unsafe { CloseHandle(self.0) };
        }
    }
}
