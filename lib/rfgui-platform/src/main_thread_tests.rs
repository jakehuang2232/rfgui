//! Entry point for tests that need the main thread. It compiles the crate's
//! own modules, so the tests can reach private types.
#![allow(dead_code, unused_imports)]

#[cfg(all(target_os = "macos", feature = "accessibility"))]
mod accessibility;
#[cfg(target_os = "macos")]
mod config;
#[cfg(target_os = "macos")]
mod exit;
#[cfg(target_os = "macos")]
mod instance;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(target_os = "macos", feature = "renderer-perf"))]
mod performance;
#[cfg(target_os = "macos")]
use {
    config::{DockWindow, RunConfig},
    macos::WindowConfigMacOS as NativeConfig,
};

fn main() {
    #[cfg(target_os = "macos")]
    macos::main_thread_tests::run();
}
