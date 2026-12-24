//! Connects a winit window to the system's accessibility service.
use crate::accessibility::Bridge;
use accesskit_winit::Adapter;
use rfgui::platform::{Accessibility, AccessibilityRequest};
use rfgui::view::SemanticTree;
use std::sync::Arc;
use winit::{event::WindowEvent, event_loop::ActiveEventLoop, window::Window};

pub(super) struct NativeAdapter {
    adapter: Adapter,
    bridge: Bridge,
}

impl NativeAdapter {
    pub(super) fn new(event_loop: &ActiveEventLoop, window: &Arc<Window>) -> Self {
        let weak = Arc::downgrade(window);
        let (bridge, handler) = Bridge::new(Arc::new(move || {
            if let Some(window) = weak.upgrade() {
                window.request_redraw();
            }
        }));
        let adapter = Adapter::with_direct_handlers(
            event_loop,
            window,
            handler.clone(),
            handler.clone(),
            handler,
        );
        Self { adapter, bridge }
    }

    pub(super) fn process_event(&mut self, window: &Window, event: &WindowEvent) {
        self.adapter.process_event(window, event);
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
        self.adapter.update_if_active(|| self.bridge.update(tree));
    }
}
