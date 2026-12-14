use super::*;
use std::collections::HashMap;

/// Native applications sharing an event loop. Window-specific events never
/// fall back to the focused window, even while another window is closing.
pub struct WindowGroup {
    pending: Vec<Runner>,
    live: HashMap<WindowId, Runner>,
    // Raw device events carry no WindowId. Only the window that received
    // the press can continue an out-of-bounds drag.
    pointer_owner: Option<WindowId>,
}

impl WindowGroup {
    pub fn new(apps: impl IntoIterator<Item = (Box<dyn App>, AppConfig)>) -> Self {
        Self {
            pending: apps
                .into_iter()
                .map(|(app, config)| Runner::new(app, config))
                .collect(),
            live: HashMap::new(),
            pointer_owner: None,
        }
    }

    /// Iterate over live native windows and their corresponding viewports.
    pub fn windows(&self) -> impl Iterator<Item = (&Window, &Viewport)> {
        self.live
            .values()
            .filter_map(|runner| Some((runner.window.as_deref()?, runner.viewport.as_ref()?)))
    }

    fn close(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        if let Some(mut runner) = self.live.remove(&id) {
            if self.pointer_owner == Some(id) {
                self.pointer_owner = None;
            }
            runner.shutdown();
        }
        if self.live.is_empty() {
            event_loop.exit();
        }
    }
}

impl ApplicationHandler for WindowGroup {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        for mut runner in self.pending.drain(..) {
            runner.open(event_loop);
            let id = runner.window.as_ref().expect("window opened").id();
            self.live.insert(id, runner);
        }
        if self.live.is_empty() {
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(runner) = self.live.get_mut(&id) else {
            return;
        };
        if matches!(
            event,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            }
        ) {
            self.pointer_owner = Some(id);
        }
        runner.handle_window_event(event);
        if self.pointer_owner == Some(id) && !runner.has_pressed_button() {
            self.pointer_owner = None;
        }
        if runner.closing {
            self.close(event_loop, id);
        }
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let Some(id) = self.pointer_owner else { return };
        let Some(runner) = self.live.get_mut(&id) else {
            return;
        };
        runner.handle_device_event(event);
        if !runner.has_pressed_button() {
            self.pointer_owner = None;
        }
        if runner.closing {
            self.close(event_loop, id);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        run_due_timers(Instant::now());
        let mut closing = Vec::new();
        for (&id, runner) in &mut self.live {
            #[cfg(feature = "renderer-perf")]
            if runner.performance.as_ref().is_some_and(|p| p.complete()) {
                closing.push(id);
                continue;
            }
            runner.drain_and_apply();
            if runner.closing {
                closing.push(id);
            }
        }
        for id in closing {
            self.close(event_loop, id);
        }
        event_loop.set_control_flow(
            next_timer_deadline().map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
        );
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        for (_, mut runner) in self.live.drain() {
            runner.shutdown();
        }
    }
}

impl Runner {
    fn has_pressed_button(&self) -> bool {
        self.viewport
            .as_ref()
            .is_some_and(|v| v.pressed_pointer_buttons().next().is_some())
    }
}
