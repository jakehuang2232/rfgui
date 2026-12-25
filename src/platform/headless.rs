//! A platform for unit tests, offscreen rendering and any host without a
//! window: it draws nothing by itself and keeps the clipboard in memory.

use super::{
    AssetLoader, Clipboard, ImeCommand, OpenTarget, Platform, PlatformInfo, WindowCommand,
};
use crate::app::{App, AppConfig};
use crate::style::Cursor;
use std::sync::Arc;

#[derive(Default)]
pub struct NullClipboard {
    buf: Option<String>,
}

impl Clipboard for NullClipboard {
    fn get(&mut self) -> Option<String> {
        self.buf.clone()
    }
    fn set(&mut self, text: &str) {
        self.buf = Some(text.to_string());
    }
}

#[derive(Default)]
pub struct HeadlessBackend {
    pub clipboard: NullClipboard,
    /// The settings to draw with.
    pub info: PlatformInfo,
    assets: AssetLoader,
}

impl HeadlessBackend {
    /// Clone one loader for the viewports that share its assets.
    pub fn with_asset_loader(assets: AssetLoader) -> Self {
        Self {
            assets,
            ..Self::default()
        }
    }
}

impl Platform for HeadlessBackend {
    fn info(&self) -> PlatformInfo {
        self.info.clone()
    }
    fn asset_loader(&self) -> AssetLoader {
        self.assets.clone()
    }
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }
    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut self.clipboard
    }
    fn set_cursor(&mut self, _: Cursor) {}
    fn request_redraw(&mut self) {}
    fn apply_ime(&mut self, _: ImeCommand) {}
    fn apply_window(&mut self, _: WindowCommand) {}
    fn open(&mut self, _: OpenTarget) {}
    fn open_window(&mut self, _: Box<dyn App>, _: AppConfig) {}
}

#[cfg(test)]
mod tests;
