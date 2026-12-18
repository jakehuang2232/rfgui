//! Shared helpers for the example binaries.
//!
//! The viewport decoupling plan keeps all winit-aware code out of the
//! rfgui engine; this crate is where that code lives. Each example bin
//! pulls whatever it needs from here.

#[cfg(all(
    feature = "desktop-clipboard",
    any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )
))]
pub mod desktop_backend;
#[cfg(not(target_arch = "wasm32"))]
pub mod winit_runner;

#[cfg(target_arch = "wasm32")]
pub mod web_backend;

#[cfg(target_arch = "wasm32")]
pub mod web_runner;

mod winit_ime;
pub mod winit_key_map;
mod winit_keyboard;
mod winit_touch;
mod winit_wheel;
