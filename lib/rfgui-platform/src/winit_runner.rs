//! Host for Linux and BSD, based on winit. Each window owns a separate App, viewport and input state.
//! The event loop routes by window ID and services all timer queues together.

#![cfg(not(target_arch = "wasm32"))]

use crate::edges::{self, Edge};
use crate::instance;
use crate::winit_key_map::winit_modifiers_to_rf;
use crate::{NativeConfig, RunConfig};
use rfgui::app::{App, AppEvent, WindowMode, WindowRelation};
use rfgui::host::{WindowHost, WindowInput};
use rfgui::platform::{PlatformPointerButton, PlatformPointerEvent, PlatformPointerEventKind};
use rfgui::time::Instant;
use rfgui::view::viewport::Viewport;
use std::rc::Rc;
use std::sync::Arc;
use winit::error::OsError;
use winit::event::{DeviceEvent, ElementState, MouseButton as WinitMouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{ResizeDirection, Window};
#[cfg(feature = "accessibility")]
mod accessibility;
mod config;
mod native;
mod open;
mod platform;
mod pointer;
mod screen_request;
mod screens;
mod settings;
mod windows;
pub(crate) use crate::system_clipboard::open as clipboard;
pub use config::{WindowConfigUnix, X11WindowType};
use native::{NativeWindow, Shared};
pub(crate) use open::open;
pub use platform::WinitPlatform;
pub(crate) use screen_request::ScreenRequest;
pub(crate) use screens::under_pointer as screen_under_pointer;
pub(crate) use settings::{info, languages};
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
    let mut group = WindowGroup::with_config(&event_loop, windows, starts, config);
    event_loop.set_control_flow(ControlFlow::Wait);
    event_loop
        .run_app(&mut group)
        .expect("winit event loop exited with error");
    let restart = group.restart;
    // Its windows are closed, but still there.
    drop(group);
    exit.finish(restart);
}

/// Translates what winit reports about one window.
struct Runner {
    native: Rc<NativeWindow>,
    decorations: bool,
    is_dialog: bool,
    /// A dialog is open for this window and takes its input.
    blocked: bool,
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
    files: crate::winit_files::FileDrag,
}

impl Runner {
    fn open(
        event_loop: &ActiveEventLoop,
        app: Box<dyn App>,
        config: &NativeConfig,
        host: Rc<WindowHost>,
        owner: Option<&Window>,
        shared: Shared,
    ) -> Result<Self, OsError> {
        let attributes = config::attributes(event_loop, config, owner);
        let window = Arc::new(event_loop.create_window(attributes)?);
        let native = Rc::new(NativeWindow::new(window.clone(), host.clone(), shared));
        let config = &config.app;
        let platform = WinitPlatform::new(event_loop, native.clone());
        #[cfg(feature = "accessibility")]
        window.set_visible(true);
        let mut viewport = Viewport::with_platform(platform);
        viewport.set_wheel_config(config.wheel);
        viewport.set_color_config(config.colors);
        viewport.set_gpu_memory(native.shared.gpu_memory);
        viewport.set_app(app);
        if let Some(color) = config.clear_color {
            viewport.set_clear_color(Box::new(color));
        }
        let attached = window.clone();
        let attach = move |viewport: &mut Viewport| {
            let size = attached.inner_size();
            viewport.set_scale_factor(attached.scale_factor() as f32);
            viewport.set_size(size.width, size.height);
            pollster::block_on(viewport.attach(attached.clone()));
        };
        attach(&mut viewport);
        viewport.set_host_focus(window.has_focus());
        viewport.set_screen(native.screen());
        host.connect(viewport, attach);
        if config.mode == WindowMode::Minimized {
            window.set_minimized(true);
        }
        // winit does not ask for the first frame.
        host.request_redraw();
        Ok(Self {
            files: Default::default(),
            native,
            decorations: config.decorations,
            is_dialog: config.relation == WindowRelation::Dialog,
            blocked: false,
            last_mouse_logical: None,
            cursor_in_window: false,
            edge: None,
            touch: Default::default(),
        })
    }

    fn push(&self, input: impl Into<WindowInput>) {
        self.native.host.push(input);
    }

    fn mouse(&self, kind: PlatformPointerEventKind) {
        self.push(PlatformPointerEvent::mouse(kind));
    }

    /// Ask the viewport. It is only busy if winit reports an event while an app
    /// handles another, and then the answer is the default.
    fn ask<R: Default>(&self, question: impl FnOnce(&Viewport) -> R) -> R {
        (self.native.host)
            .with_viewport(|viewport| question(viewport))
            .unwrap_or_default()
    }

    fn has_pressed_button(&self) -> bool {
        self.ask(|viewport| viewport.pressed_pointer_buttons().next().is_some())
    }

    /// Another window takes the input from here on, or gives it back. The host
    /// has told the viewport, and `WindowGroup::keep_from` drops the events.
    fn set_blocked(&mut self, blocked: bool) {
        self.blocked = blocked;
        if blocked {
            self.touch = Default::default();
            self.cursor_in_window = false;
        }
    }

    /// Resize a window without borders by its edges. Returns whether that is
    /// what the event was for.
    fn handle_edge(&mut self, event: &WindowEvent) -> bool {
        if self.decorations {
            return false;
        }
        let window = &self.native.window;
        if !window.is_resizable() {
            self.edge = None;
            return false;
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let fills = window.is_maximized() || window.fullscreen().is_some();
                let size = window.inner_size();
                let edge = (!fills && !self.has_pressed_button())
                    .then(|| {
                        let size = (size.width.into(), size.height.into());
                        let at = (position.x, position.y);
                        edges::at(at, size, window.scale_factor()).map(resize_direction)
                    })
                    .flatten();
                let before = std::mem::replace(&mut self.edge, edge);
                if before == edge {
                    return edge.is_some();
                }
                match edge {
                    Some(edge) => {
                        self.push(WindowInput::PointerLeft);
                        window.set_cursor(winit::window::CursorIcon::from(edge));
                    }
                    None => self.native.restore_cursor(),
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

    fn handle_window_event(&mut self, event: WindowEvent) {
        #[cfg(feature = "accessibility")]
        self.native.host.with_viewport(|viewport| {
            if let Some(platform) = viewport.platform_mut::<WinitPlatform>() {
                platform.process_event(&event);
            }
        });
        if self.handle_edge(&event) {
            return;
        }
        let may_change_mode = matches!(
            event,
            WindowEvent::Resized(_) | WindowEvent::Focused(_) | WindowEvent::Occluded(_)
        );
        let scale = self.native.window.scale_factor();
        match event {
            WindowEvent::Resized(size) => self.push(AppEvent::Resized {
                width: size.width,
                height: size.height,
                scale: scale as f32,
            }),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.native.look_at_screens();
                self.push(AppEvent::ScaleFactorChanged {
                    scale: scale_factor as f32,
                    suggested_size: None,
                });
            }
            WindowEvent::Touch(touch) => {
                if let Some(contact) = self.touch.contact(touch, scale, Instant::now()) {
                    self.push(WindowInput::Contact(contact));
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_in_window = true;
                let (x, y) = position.to_logical::<f32>(scale).into();
                self.last_mouse_logical = Some((x, y));
                self.mouse(PlatformPointerEventKind::Move { x, y });
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor_in_window = false;
                self.push(WindowInput::PointerLeft);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(button) = winit_button_to_platform(button) else {
                    return;
                };
                if state == ElementState::Pressed {
                    self.mouse(PlatformPointerEventKind::Down(button));
                    return;
                }
                // A release outside the window may have come as a device event
                // already.
                let came = self.ask(|viewport| {
                    viewport.has_host_focus() && !viewport.is_pointer_button_pressed(button)
                });
                if !came {
                    self.mouse(PlatformPointerEventKind::Up(button));
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if let Some(position) = self.last_mouse_logical
                    && self.cursor_in_window
                {
                    let modifiers = self.ask(|viewport| viewport.modifiers());
                    let event = crate::winit_wheel::event(delta, phase, position, scale, modifiers);
                    self.push(WindowInput::Wheel(event));
                }
            }
            WindowEvent::Focused(focused) => {
                if focused {
                    self.native.focused();
                } else {
                    self.touch = Default::default();
                }
                self.push(AppEvent::HostFocus(focused));
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.push(WindowInput::Modifiers(winit_modifiers_to_rf(mods.state())));
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let (modifiers, is_composing) =
                    self.ask(|viewport| (viewport.modifiers(), viewport.is_ime_composing()));
                self.push(crate::winit_keyboard::input(event, modifiers, is_composing));
            }
            WindowEvent::Ime(ime) => self.push(crate::winit_ime::input(ime)),
            WindowEvent::RedrawRequested => self.native.host.render(),
            WindowEvent::Moved(corner) => self.native.moved(corner),
            WindowEvent::Occluded(occluded) => self.native.set_occluded(occluded),
            WindowEvent::ThemeChanged(theme) => self.native.theme_changed(theme),
            other => self.files.event(&other),
        }
        if may_change_mode {
            let mode = crate::winit_window::mode(&self.native.window);
            self.push(AppEvent::WindowModeChanged(mode));
        }
    }

    fn handle_device_event(&mut self, event: DeviceEvent) {
        // Device events are the only drag channel that keeps firing after
        // the cursor leaves the window. We only consume them during an
        // active in-progress drag — indicated by an existing viewport
        // mouse move listener — so we do not double-dispatch otherwise.
        if self.cursor_in_window {
            return;
        }
        let has_listener = self.ask(|viewport| {
            viewport.has_viewport_pointer_listeners()
                || viewport.pointer_capture_node_id().is_some()
        });
        if !has_listener {
            return;
        }
        match event {
            DeviceEvent::MouseMotion { delta } => {
                let Some((last_x, last_y)) = self.last_mouse_logical else {
                    return;
                };
                let scale = self.native.window.scale_factor();
                let (x, y) = (
                    last_x + (delta.0 / scale) as f32,
                    last_y + (delta.1 / scale) as f32,
                );
                self.last_mouse_logical = Some((x, y));
                self.mouse(PlatformPointerEventKind::Move { x, y });
            }
            DeviceEvent::Button {
                button,
                state: ElementState::Released,
            } => {
                if let Some(button) = device_button_to_platform(button)
                    && self.ask(|viewport| viewport.is_pointer_button_pressed(button))
                {
                    self.mouse(PlatformPointerEventKind::Up(button));
                }
            }
            _ => {}
        }
    }

    /// Report the files over the window, where the pointer is now. Returns
    /// whether to look again soon, because nothing reports how they move.
    fn update_incoming_drag(&mut self) -> bool {
        if !self.files.has_news() {
            return false;
        }
        let window = &self.native.window;
        let position = match pointer::position(window) {
            Some(position) => winit::dpi::PhysicalPosition::<f32>::from(position)
                .to_logical::<f32>(window.scale_factor())
                .into(),
            None => self.last_mouse_logical.unwrap_or_default(),
        };
        for report in self.files.take_reports(position) {
            self.push(WindowInput::IncomingDrag(report));
        }
        self.files.is_over()
    }

    fn suspend(&mut self) {
        self.touch = Default::default();
        self.last_mouse_logical = None;
        self.cursor_in_window = false;
        self.native.host.suspend();
    }

    fn resume(&self) {
        self.native.host.resume();
        self.push(AppEvent::HostFocus(self.native.window.has_focus()));
        self.native.request_frame();
    }
}

fn resize_direction(edge: Edge) -> ResizeDirection {
    match edge {
        Edge::Top => ResizeDirection::North,
        Edge::Bottom => ResizeDirection::South,
        Edge::Left => ResizeDirection::West,
        Edge::Right => ResizeDirection::East,
        Edge::TopLeft => ResizeDirection::NorthWest,
        Edge::TopRight => ResizeDirection::NorthEast,
        Edge::BottomLeft => ResizeDirection::SouthWest,
        Edge::BottomRight => ResizeDirection::SouthEast,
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
