//! Connects a window to screen readers and other assistive apps.
use crate::accessibility::Bridge;
use accesskit_windows::SubclassingAdapter;
use rfgui::platform::{Accessibility, AccessibilityRequest};
use rfgui::view::SemanticTree;
use std::sync::Arc;
use windows::Win32::Foundation::HWND;

/// Follows the focus of the window itself.
pub(super) struct NativeAdapter {
    adapter: SubclassingAdapter,
    bridge: Bridge,
}

impl NativeAdapter {
    /// The window must not have been shown yet.
    pub(super) fn new(window: HWND, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (bridge, handler) = Bridge::new(wake);
        let adapter = SubclassingAdapter::new(window, handler.clone(), handler);
        Self { adapter, bridge }
    }
}

impl Accessibility for NativeAdapter {
    fn take_requests(&mut self) -> Vec<AccessibilityRequest> {
        self.bridge.take_requests()
    }

    fn is_active(&self) -> bool {
        self.bridge.is_active()
    }

    fn update(&mut self, tree: SemanticTree) {
        if let Some(events) = self.adapter.update_if_active(|| self.bridge.update(tree)) {
            events.raise();
        }
    }
}
