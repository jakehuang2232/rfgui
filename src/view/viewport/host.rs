//! What a host calls. Each kind of event has one method, which tells the app,
//! carries out the built-in behavior, and hands the platform what both asked
//! for. That comes last, after the state batch, so that the platform never
//! meets a viewport halfway through an event.
use super::*;
use crate::app::{AppConfig, AppContext, AppEvent, Launch, WindowRef};
use crate::platform::{
    AccessibilityRequest, NewWindow, OpenTarget, Platform, PlatformIncomingDrag, PlatformInputType,
    WheelDeltaMode, WindowCommand,
};
use crate::ui::{DefaultShortcut, DispatchOutcome, DragEffect};
use std::any::Any;

#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod system_tests;
#[cfg(test)]
mod tests;

/// What the system took the pointer over for.
#[derive(Default, PartialEq)]
struct PointerTaken {
    for_move: bool,
    for_drag: bool,
}

impl Viewport {
    /// The platform this viewport was created with, when it is a `T`.
    pub fn platform_mut<T: Platform>(&mut self) -> Option<&mut T> {
        let platform: &mut dyn Any = &mut *self.platform;
        platform.downcast_mut()
    }

    /// The keys of this system, as its platform gave them.
    pub fn default_shortcut(&self) -> &DefaultShortcut {
        &self.default_shortcut
    }

    /// Open a URL, file or folder with the app the user chose for it. Refuses
    /// a URL that may do harm, see [`OpenTarget::Url`].
    pub fn open(&mut self, target: OpenTarget) {
        if target.is_allowed() {
            self.pending_platform_requests.open.push(target);
        } else {
            eprintln!("[warn] refused to open {target:?}");
        }
    }

    /// Open another window of this app. Its viewport shares nothing with this
    /// one.
    pub fn open_window(&mut self, app: impl App + 'static, config: AppConfig) -> WindowRef {
        let (window, app) = WindowRef::link(app);
        let app = Box::new(app);
        (self.pending_platform_requests.windows).push(NewWindow { app, config });
        window
    }

    /// Pass on what the viewport asks of its platform.
    ///
    /// `render_frame`, `dispatch_app_*`, `dispatch_platform_contact`,
    /// `pointer_left_viewport` and `app_on_shutdown` do this themselves. After
    /// calling anything else, such as `set_focus` or
    /// `dispatch_semantic_action`, call this once.
    pub fn flush_platform(&mut self) {
        let taken = self.apply_platform_requests();
        if taken != PointerTaken::default() {
            {
                let _batch = self.runtime.begin_batch();
                if taken.for_drag {
                    self.system_takes_drag();
                }
                self.cancel_pointer_input();
            }
            self.apply_platform_requests();
        }
        if !std::mem::take(&mut self.pending_platform_requests.request_paste) {
            return;
        }
        let items = self.clipboard_items();
        if !items.is_empty() {
            self.dispatch_paste_event(items);
            self.apply_platform_requests();
            // A paste that asks for another waits for the next call, which a
            // frame makes sure of.
            if self.pending_platform_requests.request_paste {
                self.platform.request_redraw();
            }
        }
    }

    fn apply_platform_requests(&mut self) -> PointerTaken {
        // Not only after a drawn frame: pointing at something else may change
        // nothing but the cursor.
        self.notify_cursor_handler();
        let requests = self.take_platform_requests();
        // The caller reads the clipboard after everything else.
        self.pending_platform_requests.request_paste = requests.request_paste;
        let platform = &mut *self.platform;
        if let Some(cursor) = requests.cursor {
            platform.set_cursor(cursor);
        }
        if let Some(items) = requests.clipboard_write {
            platform.clipboard().write(&items);
        }
        if requests.request_redraw {
            platform.request_redraw();
        }
        let mut taken = PointerTaken {
            for_move: requests.window_commands.contains(&WindowCommand::StartMove),
            for_drag: false,
        };
        for command in requests.window_commands {
            platform.apply_window(command);
        }
        for command in requests.ime_commands {
            platform.apply_ime(command);
        }
        for target in requests.open {
            platform.open(target);
        }
        for NewWindow { app, config } in requests.windows {
            platform.open_window(app, config);
        }
        for call in requests.calls {
            (call.0)(platform);
        }
        if let Some(drag) = requests.pending_drag {
            taken.for_drag = platform.start_drag(drag);
        }
        for request in requests.file_dialogs {
            self.show_file_dialog_request(request);
        }
        if let Some(request) = requests.context_menu {
            self.open_context_menu(request);
        }
        taken
    }

    pub(super) fn update_platform_info(&mut self) {
        let info = self.platform.info();
        if self.runtime.host_state().platform.get() == info {
            return;
        }
        let _batch = self.runtime.begin_batch();
        self.runtime.host_state().platform.set(info.clone());
        self.notify_app(&AppEvent::PlatformChanged(info));
    }

    pub(super) fn run_accessibility_requests(&mut self) {
        let Some(system) = self.platform.accessibility() else {
            return;
        };
        // What is open is known again only after the frame. Until then a second
        // request to open the same would close it.
        let mut toggled = Vec::new();
        for request in system.take_requests() {
            match request {
                AccessibilityRequest::Action { target, action } => {
                    if matches!(action, SemanticAction::Expand | SemanticAction::Collapse) {
                        if toggled.contains(&target) {
                            continue;
                        }
                        toggled.push(target.clone());
                    }
                    self.dispatch_semantic_action(&target, action);
                }
                AccessibilityRequest::Select {
                    editor,
                    anchor,
                    focus,
                } => {
                    self.set_semantic_selection(&editor, anchor, focus);
                }
            }
        }
    }

    pub(super) fn update_accessibility(&mut self) {
        let active = (self.platform.accessibility()).is_some_and(|system| system.is_active());
        if !active {
            return;
        }
        let tree = self.semantic_tree();
        if let Some(system) = self.platform.accessibility() {
            system.update(tree);
        }
    }

    pub(super) fn take_platform_requests(&mut self) -> PlatformRequests {
        self.pending_platform_requests.request_redraw |= self.take_redraw_request();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.redraw_was_requested |= self.pending_platform_requests.request_redraw;
        }
        (self.pending_platform_requests.window_commands)
            .append(&mut self.runtime.take_window_commands());
        std::mem::take(&mut self.pending_platform_requests)
    }

    /// Before anything a host reports: the app is ready, and the pointer is
    /// where it was last seen.
    pub(super) fn begin_host_call(&mut self) {
        self.ensure_app_ready();
        self.deliver_pointer_move();
    }

    fn ensure_app_ready(&mut self) {
        if self.app.is_some() && !std::mem::replace(&mut self.ready_dispatched, true) {
            let _runtime = self.runtime.enter();
            self.with_app(|app, ctx| app.on_ready(ctx));
        }
    }

    /// Whether one was waiting.
    pub(super) fn deliver_pointer_move(&mut self) -> bool {
        let Some(event) = self.pending_pointer_move.take() else {
            return false;
        };
        self.send_pointer(event);
        true
    }

    fn send_pointer(&mut self, event: PlatformPointerEvent) -> bool {
        self.notify_app(&AppEvent::Pointer(event));
        self.dispatch_platform_pointer_event(&event)
    }

    /// Call `App::on_event`.
    pub(super) fn notify_app(&mut self, event: &AppEvent) {
        if self.app.is_none() {
            return;
        }
        let _batch = self.runtime.begin_batch();
        self.with_app(|app, ctx| {
            crate::ui::run_callback("App::on_event", || app.on_event(event, ctx))
        });
    }

    /// Temporarily extract the App, build an AppContext, call the closure,
    /// then put the App back.
    pub(super) fn with_app<R>(
        &mut self,
        f: impl FnOnce(&mut dyn App, &mut AppContext<'_>) -> R,
    ) -> R {
        let mut app = self.app.take().expect("no app set");
        let mut ctx = AppContext {
            viewport: ViewportControl::new(self),
        };
        let result = f(&mut *app, &mut ctx);
        self.app = Some(app);
        result
    }

    /// Report an event of the window itself. The viewport takes on a new
    /// size, scale, mode, screen or focus first. Pointer, wheel, key and text input have
    /// methods of their own; here they would only reach the app.
    pub fn dispatch_app_event(&mut self, event: &AppEvent) {
        self.begin_host_call();
        if let AppEvent::HostFocus(focused) = *event
            && let Some(system) = self.platform.accessibility()
        {
            system.focus_changed(focused);
        }
        {
            let _batch = self.runtime.begin_batch();
            let mut news = true;
            match *event {
                AppEvent::ScreenChanged(ref screen) => {
                    news = self.update_screen(Some(screen.clone()));
                }
                AppEvent::HostFocus(active) => self.set_host_focus(active),
                AppEvent::WindowModeChanged(mode) => {
                    news = self.runtime.host_state().window_mode.set(mode);
                }
                AppEvent::Resized {
                    width,
                    height,
                    scale,
                } => {
                    self.set_scale_factor(scale);
                    self.set_size(width, height);
                    self.request_redraw();
                }
                AppEvent::ScaleFactorChanged {
                    scale,
                    suggested_size,
                } => {
                    self.set_scale_factor(scale);
                    if let Some((width, height)) = suggested_size {
                        self.set_size(width, height);
                    }
                    self.request_redraw();
                }
                _ => {}
            }
            if news {
                self.notify_app(event);
            }
        }
        self.flush_platform();
    }

    /// Report a mouse or pen. Touches go to
    /// [`Self::dispatch_platform_contact`], and while any is down this does
    /// nothing.
    ///
    /// `Down` and `Up` happen where the last `Move` was, so send one first
    /// when the system gives them a position. Only the latest of several
    /// moves arrives, with the next frame or before the next other event. A
    /// click follows from `Up`; do not send one.
    pub fn dispatch_app_pointer(&mut self, event: &PlatformPointerEvent) -> bool {
        use PlatformPointerEventKind as Kind;
        self.ensure_app_ready();
        if !self.input_state.contacts.is_empty() {
            return false;
        }
        let same_pointer = self.pending_pointer_move.is_none_or(|waiting| {
            (waiting.pointer_type, waiting.pointer_id) == (event.pointer_type, event.pointer_id)
        });
        let is_move = matches!(event.kind, Kind::Move { .. });
        if !(is_move && same_pointer) {
            self.deliver_pointer_move();
        }
        let handled = match event.kind {
            Kind::Move { .. } => {
                self.pending_pointer_move = Some(*event);
                // Even if nothing turns out to change, a frame delivers it.
                self.request_redraw();
                true
            }
            Kind::Click(_) => false,
            Kind::Cancel => self.send_pointer(*event),
            Kind::Down(button) => {
                self.set_pointer_button_pressed(button, true);
                self.send_pointer(*event)
            }
            Kind::Up(button) => {
                self.set_pointer_button_pressed(button, false);
                let released = self.send_pointer(*event);
                let clicked = self.send_pointer(PlatformPointerEvent {
                    kind: Kind::Click(button),
                    pressure: 0.,
                    ..*event
                });
                released || clicked
            }
        };
        self.flush_platform();
        handled
    }

    /// Report a wheel or trackpad in logical pixels or lines, as the system
    /// measured it. [`Self::set_wheel_config`] scales it, once for the app
    /// and the built-in scrolling, and drops what is left without distance.
    pub fn dispatch_app_wheel(&mut self, event: &PlatformWheelEvent) -> bool {
        self.begin_host_call();
        let handled = match self.normalized_wheel(event) {
            Some(event) if self.input_state.contacts.is_empty() => {
                self.notify_app(&AppEvent::Wheel(event));
                self.dispatch_platform_wheel_event(&event)
            }
            _ => false,
        };
        self.flush_platform();
        handled
    }

    fn normalized_wheel(&self, event: &PlatformWheelEvent) -> Option<PlatformWheelEvent> {
        let config = self.wheel_config;
        let per_axis = |delta: f32, page: f32| match event.delta_mode {
            WheelDeltaMode::Line => delta * config.mouse_line_step,
            WheelDeltaMode::Page => delta * page,
            WheelDeltaMode::Pixel => {
                let delta = delta * config.touchpad_pixel_scale;
                if delta.abs() < config.touchpad_deadzone {
                    0.
                } else {
                    delta
                }
            }
        };
        let delta_x = per_axis(event.delta_x, self.logical_width);
        let delta_y = per_axis(event.delta_y, self.logical_height);
        let moves = delta_x.is_finite() && delta_y.is_finite() && (delta_x, delta_y) != (0., 0.);
        moves.then_some(PlatformWheelEvent {
            delta_x,
            delta_y,
            delta_mode: WheelDeltaMode::Pixel,
            ..*event
        })
    }

    /// Report a key. `text` is what the press types if nothing makes use of
    /// the key, or `None` for a press that types nothing: a command, a control
    /// character, or Alt where it does not select characters.
    pub fn dispatch_app_key(
        &mut self,
        event: &PlatformKeyEvent,
        text: Option<&str>,
    ) -> DispatchOutcome {
        self.begin_host_call();
        let outcome = self.key_with_default_action(event, text);
        self.flush_platform();
        outcome
    }

    fn key_with_default_action(
        &mut self,
        event: &PlatformKeyEvent,
        text: Option<&str>,
    ) -> DispatchOutcome {
        if !self.has_host_focus() {
            return DispatchOutcome::default();
        }
        self.notify_app(&AppEvent::Key(event.clone()));
        let mut outcome = self.dispatch_platform_key_event_outcome(event);
        if !outcome.allows_default()
            || !event.pressed
            || !self.has_host_focus()
            || event.is_composing
            || self.is_ime_composing()
        {
            return outcome;
        }
        if !event.repeat && !self.platform.sends_clipboard_events() {
            let (key, held, keys) = (event.key, event.modifiers, &self.default_shortcut);
            // Handled even if nobody listens, so that no menu does it again.
            outcome.handled = true;
            if keys.has(&keys.copy, key, held) {
                self.dispatch_copy_event();
            } else if keys.has(&keys.cut, key, held) {
                self.dispatch_cut_event();
            } else if keys.has(&keys.paste, key, held) {
                let items = self.clipboard_items();
                if !items.is_empty() {
                    self.dispatch_paste_event(items);
                }
            } else {
                outcome.handled = false;
            }
        }
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            let input = PlatformTextInput {
                text: text.to_owned(),
                input_type: PlatformInputType::Typing,
                is_composing: false,
            };
            self.notify_app(&AppEvent::TextInput(input.clone()));
            self.dispatch_platform_text_input(&input);
        }
        outcome
    }

    /// Report something dragged over the window from another app. It reaches
    /// elements as any other drag does.
    ///
    /// Returns what a drop does here, or did, to show it at the cursor. With
    /// `None` no element takes it, or not in a way that the source allows.
    pub fn dispatch_app_incoming_drag(&mut self, drag: PlatformIncomingDrag) -> Option<DragEffect> {
        self.begin_host_call();
        let effect = {
            let _batch = self.runtime.begin_batch();
            match drag {
                PlatformIncomingDrag::Over { position, data } => {
                    self.incoming_drag(position, data, false)
                }
                PlatformIncomingDrag::Drop { position, data } => {
                    self.incoming_drag(position, data, true)
                }
                PlatformIncomingDrag::Leave => {
                    self.leave_incoming_drag();
                    None
                }
            }
        };
        self.flush_platform();
        effect
    }

    /// Report what the user started the app with, or handed to it later. Do so
    /// for one window only, and bring that to the front.
    pub fn dispatch_app_launch(&mut self, launch: &Launch) {
        self.begin_host_call();
        if self.app.is_some() {
            let _batch = self.runtime.begin_batch();
            self.with_app(|app, ctx| {
                crate::ui::run_callback("App::on_launch", || app.on_launch(launch, ctx))
            });
        }
        self.flush_platform();
    }

    /// Ask the app whether the window may close, when the user wants that.
    /// Not for [`WindowCommand::Close`], which the app sends itself. Close the
    /// window on `true`.
    ///
    /// [`WindowCommand::Close`]: crate::platform::WindowCommand::Close
    pub fn app_should_close(&mut self) -> bool {
        self.begin_host_call();
        let mut close = true;
        if self.app.is_some() {
            let _batch = self.runtime.begin_batch();
            self.with_app(|app, ctx| {
                crate::ui::run_callback("App::should_close", || close = app.should_close(ctx));
            });
        }
        self.flush_platform();
        close
    }

    /// Call `App::on_shutdown`.
    pub fn app_on_shutdown(&mut self) {
        if self.app.is_some() {
            let _runtime = self.runtime.enter();
            self.with_app(|app, ctx| app.on_shutdown(ctx));
        }
        self.flush_platform();
    }
}

impl ViewportControl<'_> {
    /// The platform of this viewport, when it is a `T`: the way to what only
    /// one system offers.
    pub fn platform_mut<T: Platform>(&mut self) -> Option<&mut T> {
        self.viewport.platform_mut()
    }

    pub fn default_shortcut(&self) -> &DefaultShortcut {
        self.viewport.default_shortcut()
    }

    /// Open a URL, file or folder with the app the user chose for it.
    pub fn open(&mut self, target: OpenTarget) {
        self.viewport.open(target);
    }

    /// Open another window of this app. See [`AppConfig::relation`] for one
    /// that belongs to this window, and
    /// [`PlatformInfo::opens_windows`](crate::platform::PlatformInfo::opens_windows)
    /// for hosts that cannot.
    pub fn open_window(&mut self, app: impl App + 'static, config: AppConfig) -> WindowRef {
        self.viewport.open_window(app, config)
    }

    /// Ask something of the window, once this call into the app is over.
    pub fn window_command(&mut self, command: WindowCommand) {
        (self.viewport.pending_platform_requests.window_commands).push(command);
    }

    /// Show this cursor everywhere, until set to `None`.
    pub fn set_cursor(&mut self, cursor: Option<Cursor>) {
        self.viewport.set_cursor(cursor);
    }
}
