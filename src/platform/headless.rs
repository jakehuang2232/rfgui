//! A platform for unit tests, offscreen rendering and any host without a
//! window: it draws nothing by itself and keeps the clipboard in memory.

use super::{
    AssetLoader, Clipboard, ImeCommand, OpenTarget, Platform, PlatformInfo, WindowCommand,
};
use crate::app::{App, AppConfig};
use crate::style::Cursor;
use crate::ui::DragPayload;
use std::sync::Arc;

#[derive(Default)]
pub struct NullClipboard {
    items: Vec<DragPayload>,
}

impl Clipboard for NullClipboard {
    fn get(&mut self) -> Option<String> {
        self.items.iter().find_map(|item| match item {
            DragPayload::Text(text) => Some(text.clone()),
            _ => None,
        })
    }
    fn set(&mut self, text: &str) {
        self.items = vec![DragPayload::Text(text.to_owned())];
    }
    fn read(&mut self) -> Vec<DragPayload> {
        self.items.clone()
    }
    fn write(&mut self, items: &[DragPayload]) {
        self.items = items.to_vec();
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
