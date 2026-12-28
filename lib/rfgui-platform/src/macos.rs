//! AppKit host. The view and the window delegate translate native events for
//! the engine's [`WindowHost`](rfgui::host::WindowHost), and the run loop
//! drives frames.
//!
//! Everything here runs on the main thread. AppKit can call back into the view
//! while the viewport is still handling an event, which `WindowHost` allows.

#[cfg(feature = "accessibility")]
mod accessibility;
mod app;
mod appearance;
mod clipboard;
mod config;
mod cursor;
mod dialog;
mod drag;
mod host;
mod ime;
mod keys;
mod menu;
mod native;
mod open;
mod platform;
mod screens;
mod view;
mod window;

pub use config::{TrafficLights, Vibrancy, WindowConfigMacOS};
pub use host::{run, run_windows, run_with};
pub use platform::PlatformMacOS;

#[cfg(test)]
pub(crate) mod main_thread_tests;
