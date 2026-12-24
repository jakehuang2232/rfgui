//! Unwinding through AppKit frames is not allowed. Keep the first panic, stop
//! the loop, and resume it from `run`.
use std::any::Any;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

thread_local! {
    static PAYLOAD: RefCell<Option<Box<dyn Any + Send>>> = const { RefCell::new(None) };
}

/// Run host code called from AppKit. Later callbacks are skipped once one
/// panicked, because the host may be half updated.
pub(super) fn guard<R>(call: impl FnOnce() -> R) -> Option<R> {
    if pending() {
        return None;
    }
    match catch_unwind(AssertUnwindSafe(call)) {
        Ok(value) => Some(value),
        Err(payload) => {
            PAYLOAD.with(|slot| *slot.borrow_mut() = Some(payload));
            None
        }
    }
}

pub(super) fn pending() -> bool {
    PAYLOAD.with(|slot| slot.borrow().is_some())
}

pub(super) fn resume() {
    if let Some(payload) = PAYLOAD.with(|slot| slot.borrow_mut().take()) {
        resume_unwind(payload);
    }
}
