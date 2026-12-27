//! Host for Windows, Linux and BSD, based on winit. Each window owns a separate App, viewport and input state.
//! The event loop routes by window ID and services all timer queues together.

#![cfg(not(target_arch = "wasm32"))]

use crate::instance::{self, Start};
#[cfg(feature = "renderer-perf")]
use crate::performance::WindowPerformance;
use crate::winit_key_map::winit_modifiers_to_rf;
use crate::{NativeConfig, RunConfig};
use rfgui::app::{App, AppEvent, WindowMode, WindowRelation};
use rfgui::platform::{
    AssetLoader, PlatformPointerButton, PlatformPointerEvent, PlatformPointerEventKind, PointerType,
};
use rfgui::time::Instant;
use rfgui::ui::{next_timer_deadline, run_due_timers};
use rfgui::view::viewport::{RenderFrameResult, Viewport};
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::error::OsError;
use winit::event::{
    DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton as WinitMouseButton, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{ResizeDirection, Window, WindowId};
#[cfg(feature = "accessibility")]
mod accessibility;
mod config;
mod dialog;
#[cfg(windows)]
mod drag;
#[cfg(windows)]
mod drop;
#[cfg(windows)]
mod menu;
mod open;
mod platform;
#[cfg(not(windows))]
mod pointer;
mod screens;
mod settings;
mod windows;
#[cfg(windows)]
pub use config::{Backdrop, Corners, WindowConfigWindows};
#[cfg(not(windows))]
pub use config::{WindowConfigUnix, X11WindowType};
pub use platform::WinitPlatform;
pub use windows::WindowGroup;

/// Run an `App` until the user closes the window.
///
/// Blocks the calling thread. Returns once the window has closed, after
/// calling `App::on_shutdown`.
pub fn run<A: App + 'static>(app: A, config: impl Into<NativeConfig>) {
    run_windows([(Box::new(app) as Box<dyn App>, config)]);
}

/// Run all windows on one event loop until the last one closes.
pub fn run_windows<C: Into<NativeConfig>>(windows: impl IntoIterator<Item = (Box<dyn App>, C)>) {
    run_with(RunConfig::default(), windows);
}

/// Like [`run_windows`], with settings for the app as a whole.
pub fn run_with<C: Into<NativeConfig>>(
    mut config: RunConfig,
    windows: impl IntoIterator<Item = (Box<dyn App>, C)>,
) {
    let event_loop = EventLoop::new().expect("failed to create winit event loop");
    let wake = event_loop.create_proxy();
    let starts = instance::enter(&mut config, move || {
        let _ = wake.send_event(());
    });
    let Some((starts, exit)) = starts else {
        return;
    };
    let mut group = WindowGroup::with_starts(&event_loop, windows, starts, config.assets);
    event_loop.set_control_flow(ControlFlow::Wait);
    event_loop
        .run_app(&mut group)
        .expect("winit event loop exited with error");
    let restart = group.restart;
    // Its windows are closed, but still there.
    drop(group);
    exit.finish(restart);
}

struct Runner {
    #[cfg(feature = "renderer-perf")]
    performance: Option<WindowPerformance>,
    /// Holds the App until the Viewport is created, then `None`.
    pending_app: Option<Box<dyn App>>,
    config: NativeConfig,
    window: Option<Arc<Window>>,
    viewport: Option<Viewport>,
    wake: EventLoopProxy<()>,
    assets: AssetLoader,
    /// Last cursor position in logical (scale-factor-adjusted) viewport
    /// coordinates. Used by `DeviceEvent::MouseMotion` to keep drag
    /// tracking alive when the cursor leaves the window.
    last_mouse_logical: Option<(f32, f32)>,
    /// Whether the cursor is currently inside the window. `DeviceEvent`
    /// drag forwarding only activates when this is false.
    cursor_in_window: bool,
    /// The edge under the cursor, which then belongs to no element.
    edge: Option<ResizeDirection>,
    touch: crate::winit_touch::TouchDevices,
    #[cfg(windows)]
    drops: Option<drop::DropTarget>,
    #[cfg(not(windows))]
    files: crate::winit_files::FileDrag,
    /// True while the window is occluded / in background.
    occluded: bool,
    /// The app was told that nobody sees the window.
    covered: bool,
    leave: Option<Leave>,
}

/// Something the app asked for that takes its window away.
#[derive(Clone, Copy)]
enum Leave {
    Close,
    /// Close if no app speaks against it.
    Ask,
    /// Close every window, or none.
    Quit,
    /// Quit, and start the app again.
    Restart,
}

fn mouse(kind: PlatformPointerEventKind) -> PlatformPointerEvent {
    let pressed = matches!(kind, PlatformPointerEventKind::Down(_));
    PlatformPointerEvent {
        kind,
        pointer_id: 0,
        pointer_type: PointerType::Mouse,
        pressure: if pressed { 0.5 } else { 0. },
    }
}

impl Runner {
    fn new(
        app: Box<dyn App>,
        config: NativeConfig,
        wake: EventLoopProxy<()>,
        assets: AssetLoader,
    ) -> Self {
        Self {
            #[cfg(feature = "renderer-perf")]
            performance: WindowPerformance::from_env(),
            pending_app: Some(app),
            config,
            window: None,
            viewport: None,
            wake,
            assets,
            last_mouse_logical: None,
            cursor_in_window: false,
            edge: None,
            touch: Default::default(),
            #[cfg(windows)]
            drops: None,
            #[cfg(not(windows))]
            files: Default::default(),
            occluded: false,
            covered: false,
            leave: None,
        }
    }

    fn ensure_viewport(&mut self, event_loop: &ActiveEventLoop) {
        if self.viewport.is_some() {
            return;
        }
        let Some(window) = &self.window else { return };
        let platform = WinitPlatform::new(
            event_loop,
            window.clone(),
            self.wake.clone(),
            self.assets.clone(),
        );
        #[cfg(feature = "accessibility")]
        window.set_visible(true);
        let mut viewport = Viewport::with_platform(platform);
        viewport.set_wheel_config(self.config.app.wheel);
        if let Some(app) = self.pending_app.take() {
            viewport.set_app(app);
        }
        viewport.set_scale_factor(window.scale_factor() as f32);
        let size = window.inner_size();
        viewport.set_size(size.width, size.height);
        if let Some(color) = self.config.app.clear_color {
            viewport.set_clear_color(Box::new(color));
        }
        pollster::block_on(viewport.attach(window.clone()));
        viewport.set_host_focus(window.has_focus());
        self.viewport = Some(viewport);
        // Kick the first frame. Winit does not emit RedrawRequested on
        // window creation, so without this the App never renders until
        // something else pokes the event loop.
        window.request_redraw();
    }

    fn handle_keyboard(&mut self, event: KeyEvent) {
        let Some(view) = self.viewport.as_mut() else {
            return;
        };
        let (input, outcome) = crate::winit_keyboard::dispatch(view, event);
        // Leave the diagnostic key available to application shortcuts first.
        if outcome.allows_default()
            && view.has_host_focus()
            && input.pressed
            && !input.is_composing
            && !input.repeat
            && input.key == rfgui::platform::Key::F9
            && input.modifiers.none()
        {
            view.request_retained_auto_report();
        }
    }

    /// Run one build+render cycle, on `RedrawRequested`.
    fn render_once(&mut self) {
        #[cfg(feature = "renderer-perf")]
        if self
            .performance
            .as_ref()
            .is_some_and(|performance| performance.complete())
        {
            return;
        }
        #[cfg(feature = "renderer-perf")]
        if let Some(performance) = self.performance.as_mut() {
            performance.begin_render();
        }
        if let Some(viewport) = self.viewport.as_mut() {
            #[cfg(feature = "renderer-perf")]
            let performance_start = self
                .performance
                .as_ref()
                .map(|_| rfgui::time::Instant::now());
            #[cfg(feature = "renderer-perf")]
            let render = if self.performance.is_some() {
                Viewport::render_frame_for_performance
            } else {
                Viewport::render_frame
            };
            #[cfg(not(feature = "renderer-perf"))]
            let render = Viewport::render_frame;
            let had_surface = viewport.has_surface();
            let result = render(viewport);
            #[cfg(feature = "renderer-perf")]
            if let (Some(performance), Some(start)) = (&mut self.performance, performance_start) {
                let wall_ms = start.elapsed().as_secs_f64() * 1000.;
                let focused = self.window.as_ref().map(|window| window.has_focus());
                performance.observe(viewport, wall_ms, focused, self.occluded);
            }
            let lost_device = had_surface && !viewport.has_surface();
            if matches!(result, RenderFrameResult::NeedsRetry) {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            if lost_device {
                self.resume_surface();
            }
        }
        self.apply_requests();
        #[cfg(feature = "renderer-perf")]
        if self
            .performance
            .as_ref()
            .is_some_and(|performance| performance.continuous())
        {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }

    /// Do what is not for the platform to do by itself: ask the window for a
    /// frame, and retire it.
    fn apply_requests(&mut self) {
        let Some(viewport) = self.viewport.as_mut() else {
            return;
        };
        #[cfg(windows)]
        if let Some(index) = (viewport.platform_mut::<WinitPlatform>())
            .and_then(|platform| platform.menu_picked.take())
        {
            viewport.dispatch_app_context_menu(index);
        }
        // For whatever was called besides the `dispatch_app_*` methods, and
        // for timers that ran.
        viewport.flush_platform();
        let resized =
            (viewport.platform_mut::<WinitPlatform>()).and_then(|platform| platform.resized.take());
        if let Some(size) = resized {
            viewport.dispatch_app_event(&AppEvent::Resized {
                width: size.width,
                height: size.height,
                scale: viewport.scale_factor(),
            });
        }
        self.update_covered();
        let Some(viewport) = self.viewport.as_mut() else {
            return;
        };
        #[cfg(windows)]
        if let Some(window) = &self.window
            && let Some(drag) =
                (viewport.platform_mut::<WinitPlatform>()).and_then(|platform| platform.drag.take())
        {
            drag::run(window, viewport, drag);
        }
        #[cfg(feature = "renderer-perf")]
        let animating = viewport.is_animating();
        let platform = viewport
            .platform_mut::<WinitPlatform>()
            .expect("the platform it was created with");
        #[cfg(feature = "renderer-perf")]
        if let Some(performance) = self.performance.as_mut() {
            performance.note_redraw(platform.redraw_wanted(), animating);
        }
        self.leave = platform.leave.take().or(self.leave);
        if !self.covered
            && let Some(window) = &self.window
            && platform.take_redraw()
        {
            window.request_redraw();
        }
    }

    fn open(
        &mut self,
        event_loop: &ActiveEventLoop,
        owner: Option<&Window>,
    ) -> Result<WindowId, OsError> {
        let attributes = config::attributes(event_loop, &self.config, owner);
        let window = Arc::new(event_loop.create_window(attributes)?);
        self.window = Some(window.clone());
        #[cfg(windows)]
        {
            self.drops = drop::DropTarget::new(&window, self.wake.clone());
        }
        self.ensure_viewport(event_loop);
        if self.config.app.mode == WindowMode::Minimized {
            window.set_minimized(true);
        }
        window.request_redraw();
        Ok(window.id())
    }

    fn bring_forward(&mut self) {
        if let Some(platform) = self.platform() {
            platform.bring_forward();
        }
        self.apply_requests();
    }

    fn platform(&mut self) -> Option<&mut WinitPlatform> {
        self.viewport.as_mut()?.platform_mut()
    }

    /// Tell the app when the window goes out of sight or comes back.
    fn update_covered(&mut self) {
        let hidden = self.platform().is_some_and(|platform| platform.hidden);
        let covered = self.occluded || hidden;
        if std::mem::replace(&mut self.covered, covered) == covered {
            return;
        }
        self.app_event(AppEvent::Occluded(covered));
        // The system drops a redraw request while the window is hidden.
        if !covered && let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn launch(&mut self, start: Start) {
        if let Some(viewport) = self.viewport.as_mut() {
            viewport.dispatch_app_launch(&start.launch());
        }
        self.apply_requests();
    }

    /// Another window takes the input from here on.
    fn lose_input(&mut self) {
        self.touch = Default::default();
        self.cursor_in_window = false;
        if let Some(viewport) = self.viewport.as_mut() {
            viewport.dispatch_app_pointer(&mouse(PlatformPointerEventKind::Cancel));
            viewport.pointer_left_viewport();
        }
    }

    /// The windows that the app asked for.
    fn take_requests(&mut self) -> Vec<(Box<dyn App>, NativeConfig)> {
        (self.viewport.as_mut())
            .and_then(|viewport| viewport.platform_mut::<WinitPlatform>())
            .map(|platform| std::mem::take(&mut platform.windows))
            .unwrap_or_default()
    }

    /// Resize a window without borders by its edges. Returns whether that is
    /// what the event was for.
    fn handle_edge(&mut self, event: &WindowEvent) -> bool {
        if self.config.app.decorations {
            return false;
        }
        let (Some(window), Some(viewport)) = (&self.window, &mut self.viewport) else {
            return false;
        };
        if !window.is_resizable() {
            self.edge = None;
            return false;
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let held = viewport.pressed_pointer_buttons().next().is_some();
                let fills = window.is_maximized() || window.fullscreen().is_some();
                let size = window.inner_size();
                let edge = (!held && !fills)
                    .then(|| {
                        let size = (size.width.into(), size.height.into());
                        crate::winit_edges::at(
                            (position.x, position.y),
                            size,
                            window.scale_factor(),
                        )
                    })
                    .flatten();
                let before = std::mem::replace(&mut self.edge, edge);
                if before == edge {
                    return edge.is_some();
                }
                match edge {
                    Some(edge) => {
                        viewport.pointer_left_viewport();
                        window.set_cursor(winit::window::CursorIcon::from(edge));
                    }
                    None => {
                        if let Some(platform) = viewport.platform_mut::<WinitPlatform>() {
                            platform.restore_cursor();
                        }
                    }
                }
                edge.is_some()
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(edge) = self.edge else { return false };
                if *state == ElementState::Pressed && *button == WinitMouseButton::Left {
                    let _ = window.drag_resize_window(edge);
                }
                true
            }
            WindowEvent::CursorLeft { .. } => {
                self.edge = None;
                false
            }
            _ => false,
        }
    }

    fn app_event(&mut self, event: AppEvent) {
        if let Some(viewport) = self.viewport.as_mut() {
            viewport.dispatch_app_event(&event);
        }
    }

    fn suspend(&mut self) {
        self.touch = Default::default();
        self.last_mouse_logical = None;
        self.cursor_in_window = false;
        self.app_event(AppEvent::HostFocus(false));
        if let Some(viewport) = self.viewport.as_mut() {
            viewport.detach_surface();
        }
    }

    fn resume_surface(&mut self) {
        let (Some(window), Some(viewport)) = (&self.window, &mut self.viewport) else {
            return;
        };
        let size = window.inner_size();
        viewport.set_scale_factor(window.scale_factor() as f32);
        viewport.set_size(size.width, size.height);
        pollster::block_on(viewport.attach(window.clone()));
        viewport.dispatch_app_event(&AppEvent::HostFocus(window.has_focus()));
        window.request_redraw();
    }

    fn handle_window_event(&mut self, event: WindowEvent) {
        #[cfg(feature = "accessibility")]
        if let Some(platform) =
            (self.viewport.as_mut()).and_then(|viewport| viewport.platform_mut::<WinitPlatform>())
        {
            platform.process_event(&event);
        }
        if self.handle_edge(&event) {
            return self.apply_requests();
        }
        let may_change_mode = matches!(
            event,
            WindowEvent::Resized(_) | WindowEvent::Focused(_) | WindowEvent::Occluded(_)
        );
        match event {
            WindowEvent::Resized(size) => {
                if let Some(viewport) = self.viewport.as_mut() {
                    viewport.dispatch_app_event(&AppEvent::Resized {
                        width: size.width,
                        height: size.height,
                        scale: viewport.scale_factor(),
                    });
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(platform) = self.platform() {
                    platform.look_at_screens();
                }
                self.app_event(AppEvent::ScaleFactorChanged {
                    scale: scale_factor as f32,
                    suggested_size: None,
                });
            }
            WindowEvent::Touch(touch) => {
                if let Some(viewport) = self.viewport.as_mut() {
                    self.touch.dispatch(viewport, touch, Instant::now());
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_in_window = true;
                let Some(viewport) = self.viewport.as_mut() else {
                    return;
                };
                let (x, y) =
                    viewport.physical_to_logical_point(position.x as f32, position.y as f32);
                self.last_mouse_logical = Some((x, y));
                #[cfg(feature = "renderer-perf")]
                if let Some(performance) = self.performance.as_mut() {
                    performance.pointer_event("move", self.last_mouse_logical);
                }
                viewport.dispatch_app_pointer(&mouse(PlatformPointerEventKind::Move { x, y }));
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor_in_window = false;
                if let Some(viewport) = self.viewport.as_mut() {
                    viewport.pointer_left_viewport();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(mapped) = winit_button_to_platform(button) else {
                    return;
                };
                let pressed = matches!(state, ElementState::Pressed);
                #[cfg(feature = "renderer-perf")]
                if let Some(performance) = self.performance.as_mut() {
                    performance.pointer_event(
                        if pressed { "down" } else { "up" },
                        self.last_mouse_logical,
                    );
                }
                if let Some(viewport) = self.viewport.as_mut() {
                    // A release outside the window may have come as a device
                    // event already.
                    if pressed
                        || !viewport.has_host_focus()
                        || viewport.is_pointer_button_pressed(mapped)
                    {
                        viewport.dispatch_app_pointer(&mouse(if pressed {
                            PlatformPointerEventKind::Down(mapped)
                        } else {
                            PlatformPointerEventKind::Up(mapped)
                        }));
                    }
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if let Some(viewport) = self.viewport.as_mut()
                    && let Some(position) = self.last_mouse_logical
                    && self.cursor_in_window
                {
                    crate::winit_wheel::dispatch(viewport, delta, phase, position);
                }
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.touch = Default::default();
                }
                if focused
                    && let Some(platform) = (self.viewport.as_mut())
                        .and_then(|viewport| viewport.platform_mut::<WinitPlatform>())
                {
                    platform.focused();
                }
                self.app_event(AppEvent::HostFocus(focused));
            }
            WindowEvent::ModifiersChanged(mods) => {
                if let Some(viewport) = self.viewport.as_mut() {
                    viewport.set_modifiers(winit_modifiers_to_rf(mods.state()));
                }
            }
            WindowEvent::KeyboardInput {
                event: key_event, ..
            } => {
                self.handle_keyboard(key_event);
            }
            WindowEvent::Ime(ime) => {
                if let Some(viewport) = self.viewport.as_mut() {
                    crate::winit_ime::dispatch(viewport, ime);
                }
            }
            WindowEvent::RedrawRequested => {
                self.render_once();
            }
            WindowEvent::Moved(pos) => {
                if let Some((x, y)) = self.platform().map(|platform| platform.moved(pos)) {
                    self.app_event(AppEvent::Moved { x, y });
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
            }
            WindowEvent::ThemeChanged(theme) => {
                if let Some(platform) = (self.viewport.as_mut())
                    .and_then(|viewport| viewport.platform_mut::<WinitPlatform>())
                {
                    platform.theme_changed(theme);
                }
            }
            #[cfg(not(windows))]
            other => self.files.event(&other),
            #[cfg(windows)]
            _ => {}
        }
        if may_change_mode && let Some(window) = &self.window {
            let mode = crate::winit_window::mode(window);
            self.app_event(AppEvent::WindowModeChanged(mode));
        }
        self.apply_requests();
    }

    fn handle_device_event(&mut self, event: DeviceEvent) {
        // Device events are the only drag channel that keeps firing after
        // the cursor leaves the window. We only consume them during an
        // active in-progress drag — indicated by an existing viewport
        // mouse move listener — so we do not double-dispatch otherwise.
        if self.cursor_in_window {
            return;
        }
        let has_listener = self
            .viewport
            .as_ref()
            .map(|v| v.has_viewport_pointer_listeners() || v.pointer_capture_node_id().is_some())
            .unwrap_or(false);
        if !has_listener {
            return;
        }
        match event {
            DeviceEvent::MouseMotion { delta } => {
                let Some((last_x, last_y)) = self.last_mouse_logical else {
                    return;
                };
                let Some(viewport) = self.viewport.as_mut() else {
                    return;
                };
                let (dx, dy) = viewport.physical_to_logical_point(delta.0 as f32, delta.1 as f32);
                let next = (last_x + dx, last_y + dy);
                #[cfg(feature = "renderer-perf")]
                if let Some(performance) = self.performance.as_mut() {
                    performance.pointer_event("raw_move", Some(next));
                }
                self.last_mouse_logical = Some(next);
                viewport.dispatch_app_pointer(&mouse(PlatformPointerEventKind::Move {
                    x: next.0,
                    y: next.1,
                }));
            }
            DeviceEvent::Button { button, state } => {
                if !matches!(state, ElementState::Released) {
                    return;
                }
                let Some(mapped) = device_button_to_platform(button) else {
                    return;
                };
                if let Some(viewport) = self.viewport.as_mut()
                    && viewport.is_pointer_button_pressed(mapped)
                {
                    viewport.dispatch_app_pointer(&mouse(PlatformPointerEventKind::Up(mapped)));
                }
            }
            _ => {}
        }
        self.apply_requests();
    }

    fn should_close(&mut self) -> bool {
        let close = (self.viewport.as_mut()).is_none_or(Viewport::app_should_close);
        self.apply_requests();
        close
    }

    /// Report what another app drags over the window. Returns whether to look
    /// again soon.
    #[cfg(windows)]
    fn update_incoming_drag(&mut self) -> bool {
        if let (Some(drops), Some(viewport)) = (&self.drops, &mut self.viewport) {
            drops.deliver(viewport);
        }
        false
    }

    /// Report the files over the window, where the pointer is now. Returns
    /// whether to look again soon, because nothing reports how they move.
    #[cfg(not(windows))]
    fn update_incoming_drag(&mut self) -> bool {
        if !self.files.has_news() {
            return false;
        }
        let (Some(window), Some(viewport)) = (&self.window, &mut self.viewport) else {
            return false;
        };
        let position = match pointer::position(window) {
            Some((x, y)) => viewport.physical_to_logical_point(x, y),
            None => self.last_mouse_logical.unwrap_or_default(),
        };
        for report in self.files.take_reports(position) {
            viewport.dispatch_app_incoming_drag(report);
        }
        self.files.is_over()
    }

    fn shutdown(&mut self) {
        if let Some(viewport) = self.viewport.as_mut() {
            viewport.app_on_shutdown();
        }
    }
}

/// Map winit's `DeviceEvent::Button` numeric code onto the platform enum
/// used by the rest of the pipeline. Only the standard five-button
/// mouse layout is covered — extra side buttons are ignored.
fn device_button_to_platform(button: u32) -> Option<PlatformPointerButton> {
    Some(match button {
        1 => PlatformPointerButton::Left,
        2 => PlatformPointerButton::Right,
        3 => PlatformPointerButton::Middle,
        4 => PlatformPointerButton::Back,
        5 => PlatformPointerButton::Forward,
        _ => return None,
    })
}

fn winit_button_to_platform(button: WinitMouseButton) -> Option<PlatformPointerButton> {
    Some(match button {
        WinitMouseButton::Left => PlatformPointerButton::Left,
        WinitMouseButton::Right => PlatformPointerButton::Right,
        WinitMouseButton::Middle => PlatformPointerButton::Middle,
        WinitMouseButton::Back => PlatformPointerButton::Back,
        WinitMouseButton::Forward => PlatformPointerButton::Forward,
        WinitMouseButton::Other(code) => PlatformPointerButton::Other(code),
    })
}
