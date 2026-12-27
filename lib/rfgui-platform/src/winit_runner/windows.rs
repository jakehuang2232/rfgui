use super::*;
use crate::instance::Starts;
use crate::winit_family::Family;
use rfgui::time::Duration;
use std::collections::HashMap;

/// Native applications sharing an event loop. Window-specific events never
/// fall back to the focused window, even while another window is closing.
pub struct WindowGroup {
    suspended: bool,
    /// Start the app again once it is over.
    pub(super) restart: bool,
    /// To open, each with the window that asked for it.
    pending: Vec<(Runner, Option<WindowId>)>,
    live: HashMap<WindowId, Runner>,
    family: Family<WindowId>,
    /// The last window with focus.
    front: Option<WindowId>,
    starts: Starts,
    wake: EventLoopProxy<()>,
    assets: AssetLoader,
    // Raw device events carry no WindowId. Only the window that received
    // the press can continue an out-of-bounds drag.
    pointer_owner: Option<WindowId>,
}

impl WindowGroup {
    /// Pass the event loop that will run this group so asynchronous resource
    /// completions can wake it even when every window is idle.
    pub fn new<C: Into<NativeConfig>>(
        event_loop: &EventLoop<()>,
        apps: impl IntoIterator<Item = (Box<dyn App>, C)>,
    ) -> Self {
        Self::with_starts(event_loop, apps, Starts::default(), AssetLoader::default())
    }

    pub(super) fn with_starts<C: Into<NativeConfig>>(
        event_loop: &EventLoop<()>,
        apps: impl IntoIterator<Item = (Box<dyn App>, C)>,
        starts: Starts,
        assets: AssetLoader,
    ) -> Self {
        let wake = event_loop.create_proxy();
        let mut group = Self {
            suspended: false,
            restart: false,
            pending: Vec::new(),
            live: HashMap::new(),
            family: Family::default(),
            front: None,
            starts,
            wake,
            assets,
            pointer_owner: None,
        };
        for (app, config) in apps {
            group.request(app, config.into(), None);
        }
        group
    }

    fn request(&mut self, app: Box<dyn App>, config: NativeConfig, opener: Option<WindowId>) {
        let runner = Runner::new(app, config, self.wake.clone(), self.assets.clone());
        self.pending.push((runner, opener));
    }

    /// Iterate over live native windows and their corresponding viewports.
    pub fn windows(&self) -> impl Iterator<Item = (&Window, &Viewport)> {
        self.live
            .values()
            .filter_map(|runner| Some((runner.window.as_deref()?, runner.viewport.as_ref()?)))
    }

    fn open(
        &mut self,
        event_loop: &ActiveEventLoop,
        mut runner: Runner,
        opener: Option<WindowId>,
    ) -> Result<(), OsError> {
        let relation = runner.config.app.relation;
        let owner = opener.filter(|_| relation != WindowRelation::Independent);
        // It would close with its owner at once.
        if owner.is_some_and(|owner| !self.live.contains_key(&owner)) {
            return Ok(());
        }
        let owner_window = (owner.and_then(|owner| self.live.get(&owner)))
            .and_then(|runner| runner.window.clone());
        let id = runner.open(event_loop, owner_window.as_deref())?;
        self.live.insert(id, runner);
        let dialog = relation == WindowRelation::Dialog;
        self.family.add(id, owner, dialog);
        if let Some(blocked) = self.family.blocked_by(id) {
            self.set_enabled(blocked, false);
            if self.pointer_owner == Some(blocked) {
                self.pointer_owner = None;
            }
            if let Some(runner) = self.live.get_mut(&blocked) {
                runner.lose_input();
            }
        }
        Ok(())
    }

    /// Windows then keeps input from the window, title bar included. Elsewhere
    /// `window_event` does what it can.
    #[cfg_attr(not(windows), allow(unused_variables))]
    fn set_enabled(&self, id: WindowId, enabled: bool) {
        #[cfg(windows)]
        if let Some(window) = (self.live.get(&id)).and_then(|runner| runner.window.as_ref()) {
            use winit::platform::windows::WindowExtWindows;
            window.set_enable(enabled);
        }
    }

    fn bring_forward(&mut self, id: WindowId) {
        if let Some(runner) = self.live.get_mut(&id) {
            runner.bring_forward();
        }
    }

    /// Asks the apps of all windows that close with this one. Returns the first
    /// that stays.
    fn first_to_stay(&mut self, id: WindowId) -> Option<WindowId> {
        self.family.dialog_over(id).or_else(|| {
            let mut asked = self.family.with_owned(id).into_iter();
            asked.find(|id| (self.live.get_mut(id)).is_some_and(|runner| !runner.should_close()))
        })
    }

    /// Close the windows, each with those that belong to it, or none if an app
    /// speaks against it, and return whether they closed.
    fn ask_to_close(&mut self, event_loop: &ActiveEventLoop, ids: Vec<WindowId>) -> bool {
        if let Some(stays) = ids.iter().find_map(|&id| self.first_to_stay(id)) {
            self.bring_forward(stays);
            return false;
        }
        for id in ids {
            self.close(event_loop, id);
        }
        true
    }

    /// Do what the app of this window asked for.
    fn leave(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        let runner = self.live.get_mut(&id);
        match runner.and_then(|runner| runner.leave.take()) {
            Some(Leave::Close) => self.close(event_loop, id),
            Some(Leave::Ask) => {
                self.ask_to_close(event_loop, vec![id]);
            }
            Some(leave @ (Leave::Quit | Leave::Restart)) => {
                let quits = self.ask_to_close(event_loop, self.family.roots());
                self.restart = quits && matches!(leave, Leave::Restart);
            }
            None => {}
        }
    }

    fn close(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        for id in self.family.with_owned(id).into_iter().rev() {
            let blocked = self.family.blocked_by(id);
            self.family.remove(id);
            // It can have another dialog.
            let freed = blocked.filter(|&owner| self.family.dialog_over(owner).is_none());
            if let Some(freed) = freed {
                // Before the window goes, or the system activates another app.
                self.set_enabled(freed, true);
            }
            if self.pointer_owner == Some(id) {
                self.pointer_owner = None;
            }
            if self.front == Some(id) {
                self.front = blocked;
            }
            if let Some(mut runner) = self.live.remove(&id) {
                runner.shutdown();
                for (app, config) in runner.take_requests() {
                    self.request(app, config, Some(id));
                }
            }
            if let Some(freed) = freed {
                self.bring_forward(freed);
            }
        }
        if self.live.is_empty() && self.pending.is_empty() {
            event_loop.exit();
        }
    }

    /// Open what the apps asked for. A new window can ask for the next one.
    fn open_requested(&mut self, event_loop: &ActiveEventLoop) {
        loop {
            for (&id, runner) in &mut self.live {
                for (app, config) in runner.take_requests() {
                    let runner = Runner::new(app, config, self.wake.clone(), self.assets.clone());
                    self.pending.push((runner, Some(id)));
                }
            }
            if self.pending.is_empty() {
                break;
            }
            for (runner, opener) in std::mem::take(&mut self.pending) {
                if let Err(error) = self.open(event_loop, runner, opener) {
                    eprintln!("[warn] could not open a window: {error}");
                }
            }
        }
        if self.live.is_empty() {
            event_loop.exit();
        }
    }

    /// Tell the window in front what the user started the app with.
    fn deliver_starts(&mut self) {
        let starts = std::mem::take(&mut *self.starts.lock().unwrap());
        let front = self.front.or_else(|| self.family.first());
        let Some(front) = front.map(|id| self.family.root(id)) else {
            return;
        };
        for start in starts {
            if let Some(runner) = self.live.get_mut(&front) {
                runner.bring_forward();
                runner.launch(start);
            }
        }
    }

    /// Whether a dialog keeps the window from getting the event.
    fn keep_from(&mut self, id: WindowId, event: &WindowEvent) -> bool {
        let Some(dialog) = self.family.dialog_over(id) else {
            return false;
        };
        match event {
            WindowEvent::MouseInput { state, .. } => {
                if *state == ElementState::Pressed {
                    self.bring_forward(dialog);
                }
                true
            }
            WindowEvent::Focused(true) => {
                self.bring_forward(dialog);
                false
            }
            WindowEvent::CursorMoved { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::KeyboardInput { .. }
            | WindowEvent::Ime(_)
            | WindowEvent::Touch(_)
            | WindowEvent::HoveredFile(_)
            | WindowEvent::DroppedFile(_) => true,
            _ => false,
        }
    }
}

impl ApplicationHandler for WindowGroup {
    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        if self.suspended {
            return;
        }
        self.suspended = true;
        self.pointer_owner = None;
        for runner in self.live.values_mut() {
            runner.suspend();
        }
        event_loop.set_control_flow(ControlFlow::Wait);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.suspended {
            self.suspended = false;
            for runner in self.live.values_mut() {
                runner.resume_surface();
            }
        }
        for (runner, opener) in std::mem::take(&mut self.pending) {
            (self.open(event_loop, runner, opener)).expect("failed to create winit window");
        }
        if self.live.is_empty() {
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.ask_to_close(event_loop, vec![id]);
                return;
            }
            WindowEvent::Destroyed => return self.close(event_loop, id),
            WindowEvent::Focused(true) => self.front = Some(id),
            _ => {}
        }
        if self.suspended || self.keep_from(id, &event) {
            return;
        }
        let Some(runner) = self.live.get_mut(&id) else {
            return;
        };
        if self.pointer_owner.is_none()
            && !runner
                .viewport
                .as_ref()
                .is_some_and(|v| v.active_contact_count() > 0)
            && matches!(
                event,
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    ..
                }
            )
        {
            self.pointer_owner = Some(id);
        }
        runner.handle_window_event(event);
        if self.pointer_owner == Some(id) && !runner.has_pressed_button() {
            self.pointer_owner = None;
        }
        self.leave(event_loop, id);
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
        self.leave(event_loop, id);
    }

    // An open menu keeps winit from getting to `about_to_wait`.
    #[cfg(windows)]
    fn user_event(&mut self, event_loop: &ActiveEventLoop, _: ()) {
        if super::menu::is_open() {
            self.about_to_wait(event_loop);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.suspended {
            return;
        }
        run_due_timers(Instant::now());
        let mut leaving = Vec::new();
        let mut look_soon = false;
        for (&id, runner) in &mut self.live {
            #[cfg(feature = "renderer-perf")]
            if runner.performance.as_ref().is_some_and(|p| p.complete()) {
                runner.leave = Some(Leave::Close);
                leaving.push(id);
                continue;
            }
            look_soon |= runner.update_incoming_drag();
            runner.apply_requests();
            if runner.leave.is_some() {
                leaving.push(id);
            }
        }
        for id in leaving {
            self.leave(event_loop, id);
        }
        self.open_requested(event_loop);
        self.deliver_starts();
        let look_again = look_soon.then(|| Instant::now() + Duration::from_millis(16));
        let deadline = next_timer_deadline().into_iter().chain(look_again).min();
        event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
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
