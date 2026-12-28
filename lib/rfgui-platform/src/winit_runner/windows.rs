use super::native::Request;
use super::*;
use crate::instance::Starts;
use rfgui::host::{Windows, guard, has_panicked, resume_panic};
use rfgui::platform::AssetLoader;
use rfgui::time::Duration;
use rfgui::ui::next_timer_deadline;
use std::cell::RefCell;
use std::collections::HashMap;
use winit::application::ApplicationHandler;
use winit::event::DeviceId;
use winit::window::WindowId;

/// Native applications sharing an event loop. Window-specific events never
/// fall back to the focused window, even while another window is closing.
pub struct WindowGroup {
    suspended: bool,
    /// Start the app again once it is over.
    pub(super) restart: bool,
    windows: Windows<WindowId>,
    live: HashMap<WindowId, Runner>,
    /// The last window with focus.
    front: Option<WindowId>,
    starts: Starts,
    shared: Shared,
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
        let shared = Shared {
            requests: Rc::default(),
            wake: event_loop.create_proxy(),
            assets,
        };
        for (app, config) in apps {
            shared.request(Request::Open {
                app,
                config: config.into(),
                opener: None,
            });
        }
        Self {
            suspended: false,
            restart: false,
            windows: Windows::default(),
            live: HashMap::new(),
            front: None,
            starts,
            shared,
            pointer_owner: None,
        }
    }

    /// The open windows, each with the host of its viewport.
    pub fn windows(&self) -> impl Iterator<Item = (&Window, &Rc<WindowHost>)> {
        self.live
            .values()
            .map(|runner| (&*runner.native.window, &runner.native.host))
    }

    fn open(
        &mut self,
        event_loop: &ActiveEventLoop,
        app: Box<dyn App>,
        config: &NativeConfig,
        opener: Option<&Rc<WindowHost>>,
    ) -> Result<(), OsError> {
        let host = WindowHost::new(config.app.relation, opener);
        let owner = host.owner();
        // It would close with its owner at once.
        if owner.as_ref().is_some_and(|owner| owner.is_closing()) {
            return Ok(());
        }
        let owner = (owner.and_then(|owner| self.windows.get(&owner)))
            .and_then(|id| self.live.get(&id))
            .map(|runner| runner.native.window.clone());
        let shared = self.shared.clone();
        let runner = Runner::open(
            event_loop,
            app,
            config,
            host.clone(),
            owner.as_deref(),
            shared,
        )?;
        let id = runner.native.window.id();
        self.windows.add(host, id);
        self.live.insert(id, runner);
        Ok(())
    }

    fn bring_forward(&self, id: WindowId) {
        if let Some(runner) = self.live.get(&id) {
            runner.native.bring_forward();
        }
    }

    fn ask_to_close(&self, host: &Rc<WindowHost>) {
        if let Some(stays) = host.ask_to_close().and_then(|host| self.windows.get(&host)) {
            self.bring_forward(stays);
        }
    }

    /// Do what the apps asked for. Whatever comes up meanwhile waits for the
    /// next turn.
    fn carry_out_requests(&mut self, event_loop: &ActiveEventLoop) {
        for request in self.shared.requests.take() {
            match request {
                Request::Open {
                    app,
                    config,
                    opener,
                } => {
                    let opened = guard(|| self.open(event_loop, app, &config, opener.as_ref()));
                    if let Some(Err(error)) = opened {
                        eprintln!("[warn] could not open a window: {error}");
                    }
                }
                Request::AskToClose(host) => self.ask_to_close(&host),
                Request::Quit { restart } => match self.windows.ask_to_quit() {
                    Some(stays) => self.bring_forward(stays),
                    None => {
                        self.restart = restart;
                        event_loop.exit();
                        return;
                    }
                },
                #[cfg(windows)]
                Request::Drag(host, drag) => {
                    let runner = self.windows.get(&host).and_then(|id| self.live.get(&id));
                    if let Some(runner) = runner {
                        super::drag::run(&runner.native, drag);
                    }
                }
            }
        }
    }

    fn close_finished(&mut self) {
        let closed = RefCell::new(Vec::new());
        self.windows
            .close_finished(|id| closed.borrow_mut().push(id));
        // Before the windows go, or the system activates another app.
        self.update_blocked();
        for id in closed.take() {
            let Some(runner) = self.live.remove(&id) else {
                continue;
            };
            let owner = runner.native.host.owner();
            let returns = runner.is_dialog && !runner.native.is_hidden();
            drop(runner);
            let owner_id = owner.as_ref().and_then(|owner| self.windows.get(owner));
            if self.pointer_owner == Some(id) {
                self.pointer_owner = None;
            }
            if self.front == Some(id) {
                self.front = owner_id;
            }
            // It can have another dialog.
            let is_free = owner.is_some_and(|owner| owner.dialog_over().is_none());
            if let Some(owner) = owner_id.filter(|_| returns && is_free) {
                self.bring_forward(owner);
            }
        }
    }

    /// Dialogs opened, closed, or were hidden.
    fn update_blocked(&mut self) {
        for (&id, runner) in &mut self.live {
            let blocked = runner.native.host.dialog_over().is_some();
            if runner.blocked == blocked {
                continue;
            }
            runner.set_blocked(blocked);
            if blocked && self.pointer_owner == Some(id) {
                self.pointer_owner = None;
            }
        }
    }

    /// Tell the window in front what the user started the app with.
    fn deliver_starts(&mut self) {
        let front = self.front.or_else(|| self.windows.all().first().copied());
        let Some(front) = front.and_then(|id| self.live.get(&id)) else {
            return;
        };
        let host = front.native.host.root();
        let starts = std::mem::take(&mut *self.starts.lock().unwrap());
        for start in starts {
            if let Some(id) = self.windows.get(&host) {
                self.bring_forward(id);
            }
            host.push(WindowInput::Launch(start.launch()));
        }
    }

    /// Whether a dialog keeps the window from getting the event.
    fn keep_from(&self, id: WindowId, event: &WindowEvent) -> bool {
        let dialog = (self.live.get(&id))
            .and_then(|runner| runner.native.host.dialog_over())
            .and_then(|dialog| self.windows.get(&dialog));
        let Some(dialog) = dialog else {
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
        if std::mem::take(&mut self.suspended) {
            for runner in self.live.values() {
                runner.resume();
            }
        }
        // Without any window there is no app.
        for request in self.shared.requests.take() {
            match request {
                Request::Open {
                    app,
                    config,
                    opener: None,
                } => (self.open(event_loop, app, &config, None))
                    .expect("failed to create winit window"),
                other => self.shared.request(other),
            }
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(runner) = self.live.get(&id) else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => return self.ask_to_close(&runner.native.host),
            WindowEvent::Destroyed => return runner.native.host.request_close(),
            WindowEvent::Focused(true) => self.front = Some(id),
            _ => {}
        }
        if self.suspended || self.keep_from(id, &event) {
            return;
        }
        let Some(runner) = self.live.get_mut(&id) else {
            return;
        };
        let is_press = matches!(
            event,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            }
        );
        if is_press
            && self.pointer_owner.is_none()
            && runner.ask(|viewport| viewport.active_contact_count()) == 0
        {
            self.pointer_owner = Some(id);
        }
        runner.handle_window_event(event);
        runner.native.request_frame();
        if self.pointer_owner == Some(id) && !runner.has_pressed_button() {
            self.pointer_owner = None;
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let Some(id) = self.pointer_owner else { return };
        let Some(runner) = self.live.get_mut(&id) else {
            return;
        };
        runner.handle_device_event(event);
        if !runner.has_pressed_button() {
            self.pointer_owner = None;
        }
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
        self.windows.run_timers();
        #[cfg(windows)]
        let look_soon = false;
        #[cfg(not(windows))]
        let look_soon = (self.live.values_mut())
            .fold(false, |soon, runner| runner.update_incoming_drag() | soon);
        // Before the check for the last window, which may have asked for another.
        self.carry_out_requests(event_loop);
        self.close_finished();
        self.deliver_starts();
        for runner in self.live.values() {
            runner.native.request_frame();
        }
        let waits = !self.shared.requests.borrow().is_empty();
        if has_panicked() || (self.windows.is_empty() && !waits) {
            event_loop.exit();
        } else if waits {
            self.shared.wake();
        }
        let look_again = look_soon.then(|| Instant::now() + Duration::from_millis(16));
        let deadline = next_timer_deadline().into_iter().chain(look_again).min();
        event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.windows.shutdown();
        self.live.clear();
        resume_panic();
    }
}
