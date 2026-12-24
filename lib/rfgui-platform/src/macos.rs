//! AppKit host. The view and window delegate translate native events, the
//! queue hands them to the window's host, and the run loop drives frames.
//!
//! Everything here runs on the main thread. AppKit can call back into the view
//! while the host is still handling an event, so callbacks only queue.

#[cfg(feature = "accessibility")]
mod accessibility;
mod app;
mod clipboard;
mod cursor;
mod event;
mod host;
mod ime;
mod keys;
mod menu;
mod panic;
mod platform;
mod queue;
mod view;
mod window;

pub use host::{run, run_windows};
pub use platform::PlatformMacOS;

#[cfg(test)]
pub(crate) mod main_thread_tests;
