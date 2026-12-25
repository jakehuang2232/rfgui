//! AppKit host. The view and window delegate translate native events, the
//! queue hands them to the window's host, and the run loop drives frames.
//!
//! Everything here runs on the main thread. AppKit can call back into the view
//! while the host is still handling an event, so callbacks only queue.

#[cfg(feature = "accessibility")]
mod accessibility;
mod app;
mod appearance;
mod clipboard;
mod config;
mod cursor;
mod dialog;
mod drag;
mod event;
mod host;
mod ime;
mod keys;
mod menu;
mod native;
mod open;
mod panic;
mod platform;
mod queue;
mod screens;
mod view;
mod window;

pub use config::{TrafficLights, Vibrancy, WindowConfigMacOS};
pub use host::{run, run_windows, run_with};
pub use platform::PlatformMacOS;

#[cfg(test)]
pub(crate) mod main_thread_tests;
