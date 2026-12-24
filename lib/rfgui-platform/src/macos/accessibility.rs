//! Connects the window's view to VoiceOver and other assistive apps.
use super::view::RfguiView;
use crate::accessibility::Bridge;
use accesskit_macos::SubclassingAdapter;
use rfgui::platform::{Accessibility, AccessibilityRequest};
use rfgui::view::SemanticTree;
use std::sync::Arc;

pub(super) struct NativeAdapter {
    adapter: SubclassingAdapter,
    bridge: Bridge,
}

impl NativeAdapter {
    /// The view must not have been shown yet.
    pub(super) fn new(view: &RfguiView, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (bridge, handler) = Bridge::new(wake);
        let view = std::ptr::from_ref(view).cast_mut().cast();
        // SAFETY: `view` is a live NSView, and the adapter retains it.
        let adapter = unsafe { SubclassingAdapter::new(view, handler.clone(), handler) };
        Self { adapter, bridge }
    }

    pub(super) fn focus_changed(&mut self, focused: bool) {
        if let Some(events) = self.adapter.update_view_focus_state(focused) {
            events.raise();
        }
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
