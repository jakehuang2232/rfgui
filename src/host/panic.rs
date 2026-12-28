//! Keeps a panic from unwinding into the code of the system.
use std::any::Any;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

thread_local! {
    static PAYLOAD: RefCell<Option<Box<dyn Any + Send>>> = const { RefCell::new(None) };
}

/// Run code of the app or the engine in a callback of the system, which a panic
/// must not unwind through. The first panic is kept: from then on this returns
/// `None` without a call, as the app may be halfway through something.
///
/// The event loop then has to stop once [`has_panicked`], and to call
/// [`resume_panic`] after it has returned.
pub fn guard<R>(call: impl FnOnce() -> R) -> Option<R> {
    if has_panicked() {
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

/// Whether [`guard`] kept a panic on this thread.
pub fn has_panicked() -> bool {
    PAYLOAD.with(|slot| slot.borrow().is_some())
}

/// Go on with the panic that [`guard`] kept, if there is one.
pub fn resume_panic() {
    if let Some(payload) = PAYLOAD.with(|slot| slot.borrow_mut().take()) {
        resume_unwind(payload);
    }
}
