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
mod screen_request;
mod screens;
mod view;
mod window;

pub(crate) use clipboard::general as clipboard;
pub use config::{TrafficLights, Vibrancy, WindowConfigMacOS};
pub use host::{run, run_windows, run_with};
pub(crate) use open::open;
pub use platform::PlatformMacOS;
pub(crate) use screen_request::ScreenRequest;
pub(crate) use screens::under_pointer as screen_under_pointer;
pub(crate) use view::{info, languages};

#[cfg(test)]
pub(crate) mod main_thread_tests;
