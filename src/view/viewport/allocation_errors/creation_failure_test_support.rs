//! Makes the device run out of memory for textures with a certain label.

use std::cell::RefCell;

use super::CreationError;

thread_local! {
    static FAILING: RefCell<Option<&'static str>> = const { RefCell::new(None) };
}

/// Ends the failures when dropped.
pub(crate) struct CreationFailures;

pub(crate) fn fail(label: &'static str) -> CreationFailures {
    FAILING.with(|failing| assert!(failing.replace(Some(label)).is_none()));
    CreationFailures
}

impl Drop for CreationFailures {
    fn drop(&mut self) {
        FAILING.with(|failing| failing.replace(None));
    }
}

pub(super) fn check(label: Option<&str>) -> Result<(), CreationError> {
    let fails = FAILING.with(|failing| failing.borrow().is_some_and(|it| Some(it) == label));
    if fails {
        Err(CreationError::OutOfMemory)
    } else {
        Ok(())
    }
}
