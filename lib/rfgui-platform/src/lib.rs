//! Hosts that open windows for RFGUI apps.
//!
//! The engine stays free of window systems. This crate translates native
//! events into the engine's input types and carries out its platform requests.
//! macOS talks to AppKit directly. Windows, Linux, BSD and browsers go through
//! winit.

#[cfg(any(target_os = "ios", target_os = "android"))]
compile_error!("rfgui-platform has no mobile host yet");

#[cfg(all(feature = "accessibility", not(target_arch = "wasm32")))]
mod accessibility;
mod config;
#[cfg(all(feature = "renderer-perf", not(target_arch = "wasm32")))]
mod performance;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(all(
    feature = "desktop-clipboard",
    not(any(target_os = "macos", target_arch = "wasm32"))
))]
pub mod desktop_backend;
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
pub mod winit_runner;

#[cfg(target_arch = "wasm32")]
pub mod web_backend;
#[cfg(target_arch = "wasm32")]
pub mod web_runner;

// The tests of the winit input translation also run on macOS, where no window
// uses it.
#[cfg(any(test, not(target_os = "macos")))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod winit_ime;
#[cfg(any(test, not(target_os = "macos")))]
pub mod winit_key_map;
#[cfg(any(test, not(target_os = "macos")))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod winit_keyboard;
#[cfg(any(test, not(target_os = "macos")))]
mod winit_touch;
#[cfg(any(test, not(target_os = "macos")))]
mod winit_wheel;
#[cfg(not(target_os = "macos"))]
mod winit_window;

pub use config::AppConfig;

#[cfg(target_os = "macos")]
pub use macos::{PlatformMacOS, run, run_windows};
#[cfg(target_arch = "wasm32")]
pub use web_backend::PlatformWeb;
#[cfg(target_arch = "wasm32")]
pub use web_runner::run;
#[cfg(target_os = "windows")]
pub use winit_runner::WinitPlatform as PlatformWindows;
#[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
pub use winit_runner::WinitPlatform as PlatformUnix;
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
pub use winit_runner::{run, run_windows};
