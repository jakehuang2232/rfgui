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
#[cfg(not(target_arch = "wasm32"))]
mod config;
#[cfg(not(target_arch = "wasm32"))]
mod exit;
#[cfg(not(target_arch = "wasm32"))]
mod instance;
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

// The tests of these also run on macOS, where no window uses them.
#[cfg(any(test, windows))]
#[cfg_attr(not(windows), allow(dead_code))]
mod drag_formats;
#[cfg(any(test, not(any(windows, target_os = "macos", target_arch = "wasm32"))))]
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
mod linux_settings;
#[cfg(any(test, not(any(target_os = "macos", target_arch = "wasm32"))))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod winit_edges;
#[cfg(any(test, not(any(target_os = "macos", target_arch = "wasm32"))))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod winit_family;
#[cfg(any(test, not(any(windows, target_os = "macos", target_arch = "wasm32"))))]
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
mod winit_files;
#[cfg(any(test, not(target_os = "macos")))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod winit_ime;
#[cfg(any(test, not(target_os = "macos")))]
pub mod winit_key_map;
#[cfg(any(test, not(target_os = "macos")))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod winit_keyboard;
#[cfg(any(test, not(any(target_os = "macos", target_arch = "wasm32"))))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod winit_screens;
#[cfg(any(test, not(target_os = "macos")))]
mod winit_touch;
#[cfg(any(test, not(target_os = "macos")))]
mod winit_wheel;
#[cfg(not(target_os = "macos"))]
mod winit_window;

#[cfg(not(target_arch = "wasm32"))]
pub use config::{DockWindow, RunConfig};
pub use rfgui::app::AppConfig;

#[cfg(target_os = "macos")]
pub(crate) use macos::WindowConfigMacOS as NativeConfig;
#[cfg(target_os = "macos")]
pub use macos::{
    PlatformMacOS, TrafficLights, Vibrancy, WindowConfigMacOS, run, run_windows, run_with,
};
#[cfg(target_arch = "wasm32")]
pub use web_backend::{PlatformWeb, WindowConfigWeb};
#[cfg(target_arch = "wasm32")]
pub use web_runner::run;
#[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
pub(crate) use winit_runner::WindowConfigUnix as NativeConfig;
#[cfg(target_os = "windows")]
pub(crate) use winit_runner::WindowConfigWindows as NativeConfig;
#[cfg(target_os = "windows")]
pub use winit_runner::WinitPlatform as PlatformWindows;
#[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
pub use winit_runner::WinitPlatform as PlatformUnix;
#[cfg(target_os = "windows")]
pub use winit_runner::{Backdrop, Corners, WindowConfigWindows};
#[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
pub use winit_runner::{WindowConfigUnix, X11WindowType};
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
pub use winit_runner::{run, run_windows, run_with};
