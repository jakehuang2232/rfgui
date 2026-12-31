//! Windows host. The window procedure translates native messages for the
//! engine's [`WindowHost`](rfgui::host::WindowHost), and the message loop
//! drives frames.
//!
//! Every window lives on the thread that calls the run function. Windows calls
//! the window procedure from inside many of its functions, so also while the
//! viewport is still handling an event, which `WindowHost` allows.

#[cfg(feature = "accessibility")]
mod accessibility;
mod app;
mod appearance;
mod config;
mod cursor;
mod drag;
mod drop;
mod host;
mod ime;
mod keyboard;
mod menu;
mod open;
mod platform;
mod pointer;
mod screen_colors;
mod screens;
mod settings;
#[cfg(test)]
mod tests;
mod visuals;
mod window;

pub use config::{Backdrop, Corners, WindowConfigWindows};
pub use host::{run, run_windows, run_with};
pub use platform::PlatformWindows;
