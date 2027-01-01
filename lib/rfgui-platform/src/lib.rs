//! Hosts that open windows for RFGUI apps.
//!
//! The engine stays free of window systems. This crate translates native
//! events into the engine's input types and carries out its platform requests.
//! macOS talks to AppKit and Windows to Win32 directly. Linux, BSD and browsers
//! go through winit.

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

#[cfg(target_os = "macos")]
mod macos;

#[cfg(windows)]
mod win32;

#[cfg(all(
    feature = "desktop-clipboard",
    not(any(target_os = "macos", target_arch = "wasm32"))
))]
pub mod desktop_backend;
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
mod file_dialog;
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
mod system_clipboard;
#[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
pub mod winit_runner;

mod system;

#[cfg(target_arch = "wasm32")]
pub mod web_backend;
#[cfg(target_arch = "wasm32")]
pub mod web_runner;

// These need no window, so their tests run on every system.
#[cfg(any(test, windows))]
#[cfg_attr(not(windows), allow(dead_code))]
mod drag_formats;
#[cfg(any(test, not(any(target_os = "macos", target_arch = "wasm32"))))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod edges;
#[cfg(any(test, not(any(windows, target_os = "macos", target_arch = "wasm32"))))]
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
mod linux_settings;
#[cfg(any(test, not(any(target_os = "macos", target_arch = "wasm32"))))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod screen_plane;
#[cfg(any(test, windows, target_os = "macos"))]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod utf16;
#[cfg(any(test, windows))]
#[cfg_attr(not(windows), allow(dead_code))]
mod win32_composition;
#[cfg(any(test, windows))]
#[cfg_attr(not(windows), allow(dead_code))]
mod win32_keys;
#[cfg(any(test, not(any(windows, target_os = "macos", target_arch = "wasm32"))))]
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
mod winit_files;
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
mod winit_ime;
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
pub mod winit_key_map;
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
mod winit_keyboard;
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
mod winit_touch;
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
mod winit_wheel;
#[cfg(not(any(windows, target_os = "macos")))]
mod winit_window;

#[cfg(not(target_arch = "wasm32"))]
pub use config::{DockWindow, RunConfig};
pub use rfgui::app::AppConfig;
pub use system::{
    KeepScreenOn, clipboard, info, keep_screen_on, languages, open, screen_under_pointer,
};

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
#[cfg(windows)]
pub(crate) use win32::WindowConfigWindows as NativeConfig;
#[cfg(windows)]
pub use win32::{
    Backdrop, Corners, PlatformWindows, WindowConfigWindows, run, run_windows, run_with,
};
#[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
pub(crate) use winit_runner::WindowConfigUnix as NativeConfig;
#[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
pub use winit_runner::{
    WindowConfigUnix, WinitPlatform as PlatformUnix, X11WindowType, run, run_windows, run_with,
};
