//! Runs one app: native events go into its viewport, frames come out.
use super::app;
use super::config::WindowConfigMacOS;
use super::event::HostEvent;
use super::panic;
use super::platform::PlatformMacOS;
use super::queue::{MenuTarget, WindowHost};
use super::window::MacWindow;
use crate::RunConfig;
use crate::instance;
#[cfg(feature = "renderer-perf")]
use crate::performance::WindowPerformance;
use objc2::MainThreadMarker;
use rfgui::app::{App, AppEvent, WindowRelation};
use rfgui::platform::{
    FileHandle, Key, PlatformFileDrag, PlatformKeyEvent, PlatformPointerEvent,
    PlatformPointerEventKind, PointerType,
};
use rfgui::view::viewport::{RenderFrameResult, Viewport};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// Run an `App` until the user closes its window. Call it on the main thread,
/// which it blocks.
pub fn run<A: App + 'static>(app: A, config: impl Into<WindowConfigMacOS>) {
    run_windows([(Box::new(app) as Box<dyn App>, config)]);
}

/// Run every window on one event loop until the last one closes.
pub fn run_windows<C: Into<WindowConfigMacOS>>(
    windows: impl IntoIterator<Item = (Box<dyn App>, C)>,
) {
    run_with(RunConfig::default(), windows);
}

/// Like [`run_windows`], with settings for the app as a whole.
pub fn run_with<C: Into<WindowConfigMacOS>>(
    config: RunConfig,
    windows: impl IntoIterator<Item = (Box<dyn App>, C)>,
) {
    let Some(starts) = instance::enter(&config, app::wake) else {
        return;
    };
    for (app, config) in windows {
        request_open(app, config.into(), None);
    }
    app::run(config, starts);
}

/// A window that waits for the end of the event that asked for it.
struct Request {
    app: Box<dyn App>,
    config: WindowConfigMacOS,
    opener: Option<Rc<MacWindow>>,
}

thread_local! {
    static REQUESTS: RefCell<Vec<Request>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn request_open(
    app: Box<dyn App>,
    config: WindowConfigMacOS,
    opener: Option<Rc<MacWindow>>,
) {
    REQUESTS.with_borrow_mut(|requests| {
        requests.push(Request {
            app,
            config,
            opener,
        })
    });
}

pub(super) fn has_requests() -> bool {
    REQUESTS.with_borrow(|requests| !requests.is_empty())
}

/// Open what was asked for, still hidden.
pub(super) fn open_requested(mtm: MainThreadMarker) -> Vec<Rc<MacWindow>> {
    let mut windows = Vec::new();
    for request in REQUESTS.take() {
        let belongs = request.config.app.relation != WindowRelation::Independent;
        let opener = request.opener.as_ref();
        // It would close with its owner at once.
        if belongs && opener.is_some_and(|opener| opener.queue().is_closing()) {
            continue;
        }
        windows.extend(panic::guard(|| {
            open(mtm, request.app, &request.config, opener)
        }));
    }
    windows
}

/// The window stays hidden, so that everything is connected before AppKit
/// reports focus and asks for the first frame.
pub(super) fn open(
    mtm: MainThreadMarker,
    app: Box<dyn App>,
    config: &WindowConfigMacOS,
    opener: Option<&Rc<MacWindow>>,
) -> Rc<MacWindow> {
    let window = Rc::new(MacWindow::new(mtm, config, opener));
    let config = &config.app;
    let mut viewport = Viewport::with_platform(PlatformMacOS::new(window.clone()));
    viewport.set_wheel_config(config.wheel);
    viewport.set_app(app);
    if let Some(color) = config.clear_color {
        viewport.set_clear_color(Box::new(color));
    }
    let mut host = ViewportHost {
        #[cfg(feature = "renderer-perf")]
        performance: WindowPerformance::from_env(),
        window: window.clone(),
        viewport,
    };
    host.attach();
    host.viewport.set_host_focus(false);
    window.connect(Box::new(host));
    window
}

fn handles(files: Vec<PathBuf>) -> Vec<FileHandle> {
    files.into_iter().map(FileHandle::from).collect()
}

struct ViewportHost {
    #[cfg(feature = "renderer-perf")]
    performance: Option<WindowPerformance>,
    window: Rc<MacWindow>,
    viewport: Viewport,
}

impl ViewportHost {
    fn attach(&mut self) {
        let view = self.window.view();
        let (width, height) = view.physical_size();
        self.viewport.set_scale_factor(view.scale() as f32);
        self.viewport.set_size(width, height);
        pollster::block_on(self.viewport.attach(self.window.surface()));
    }

    fn pointer(&mut self, kind: PlatformPointerEventKind) {
        #[cfg(feature = "renderer-perf")]
        if let Some(performance) = &mut self.performance {
            match kind {
                PlatformPointerEventKind::Move { x, y } => {
                    performance.pointer_event("move", Some((x, y)))
                }
                PlatformPointerEventKind::Down(_) => performance.pointer_event("down", None),
                _ => performance.pointer_event("up", None),
            }
        }
        let pressed = matches!(kind, PlatformPointerEventKind::Down(_));
        self.viewport.dispatch_app_pointer(&PlatformPointerEvent {
            kind,
            pointer_id: 0,
            pointer_type: PointerType::Mouse,
            pressure: if pressed { 0.5 } else { 0. },
        });
    }

    fn key(&mut self, event: &PlatformKeyEvent, text: Option<&str>) {
        let outcome = self.viewport.dispatch_app_key(event, text);
        if outcome.allows_default() {
            self.window.queue().key_unused();
        }
        // Leave the diagnostic key available to application shortcuts first.
        if outcome.allows_default()
            && self.viewport.has_host_focus()
            && event.pressed
            && !event.is_composing
            && !event.repeat
            && event.key == Key::F9
            && event.modifiers.none()
        {
            self.viewport.request_retained_auto_report();
        }
    }

    fn files(&mut self, drag: PlatformFileDrag) {
        let effect = self.viewport.dispatch_app_file_drag(&drag);
        self.window.view().set_drop_effect(effect);
    }

    #[cfg(not(feature = "renderer-perf"))]
    fn render_frame(&mut self) -> RenderFrameResult {
        self.viewport.render_frame()
    }

    #[cfg(feature = "renderer-perf")]
    fn render_frame(&mut self) -> RenderFrameResult {
        let Some(performance) = &mut self.performance else {
            return self.viewport.render_frame();
        };
        performance.begin_render();
        let start = rfgui::time::Instant::now();
        let result = self.viewport.render_frame_for_performance();
        let wall_ms = start.elapsed().as_secs_f64() * 1000.;
        let focused = Some(self.viewport.has_host_focus());
        let occluded = self.window.queue().is_occluded();
        performance.observe(&mut self.viewport, wall_ms, focused, occluded);
        result
    }

    #[cfg(feature = "renderer-perf")]
    fn after_render(&mut self) {
        let Some(performance) = &mut self.performance else {
            return;
        };
        let queue = self.window.queue();
        performance.note_redraw(queue.redraw_requested(), self.viewport.is_animating());
        if performance.complete() {
            queue.request_close();
        } else if performance.continuous() {
            queue.request_redraw();
        }
    }
}

impl WindowHost for ViewportHost {
    fn event(&mut self, event: HostEvent) {
        let app_event = match event {
            HostEvent::Resized { width, height } => AppEvent::Resized {
                width,
                height,
                scale: self.viewport.scale_factor(),
            },
            HostEvent::ScaleFactorChanged(scale) => AppEvent::ScaleFactorChanged {
                scale,
                suggested_size: None,
            },
            HostEvent::Moved { x, y } => AppEvent::Moved { x, y },
            HostEvent::Focused(focused) => {
                #[cfg(feature = "accessibility")]
                if let Some(platform) = self.viewport.platform_mut::<PlatformMacOS>() {
                    platform.focus_changed(focused);
                }
                AppEvent::HostFocus(focused)
            }
            HostEvent::Occluded(occluded) => AppEvent::Occluded(occluded),
            HostEvent::ModeChanged(mode) => AppEvent::WindowModeChanged(mode),
            HostEvent::FilesOver { position, files } => {
                let files = handles(files);
                return self.files(PlatformFileDrag::Over { position, files });
            }
            HostEvent::FilesLeft => return self.files(PlatformFileDrag::Leave),
            HostEvent::FilesDropped { position, files } => {
                let files = handles(files);
                return self.files(PlatformFileDrag::Drop { position, files });
            }
            HostEvent::Launched(start) => {
                return self.viewport.dispatch_app_launch(&start.launch());
            }
            HostEvent::PointerCancelled => {
                self.pointer(PlatformPointerEventKind::Cancel);
                self.viewport.pointer_left_viewport();
                return;
            }
            HostEvent::PointerMoved { x, y } => {
                return self.pointer(PlatformPointerEventKind::Move { x, y });
            }
            HostEvent::PointerButton { button, pressed } => {
                return self.pointer(if pressed {
                    PlatformPointerEventKind::Down(button)
                } else {
                    PlatformPointerEventKind::Up(button)
                });
            }
            HostEvent::PointerLeft => {
                self.viewport.pointer_left_viewport();
                return self.flush();
            }
            HostEvent::Wheel(event) => {
                self.viewport.dispatch_app_wheel(&event);
                return;
            }
            HostEvent::Gesture(event) => {
                self.viewport.dispatch_app_gesture(&event);
                return;
            }
            HostEvent::OwnDrag(drag) => {
                let effect = self.viewport.dispatch_app_drag(drag);
                return self.window.view().set_drop_effect(effect);
            }
            HostEvent::Modifiers(modifiers) => return self.viewport.set_modifiers(modifiers),
            HostEvent::Key { event, text } => return self.key(&event, text.as_deref()),
            HostEvent::MenuPicked(index) => return self.viewport.dispatch_app_menu(index),
            HostEvent::StandardItem(item) => {
                return self.viewport.dispatch_app_standard_item(item);
            }
            HostEvent::ImeEnabled => {
                self.viewport.dispatch_ime_enabled_event();
                return self.flush();
            }
            HostEvent::ImeDisabled => {
                self.viewport.dispatch_ime_disabled_event();
                return self.flush();
            }
            HostEvent::ImePreedit(preedit) => {
                self.viewport.dispatch_app_ime_preedit(&preedit);
                return;
            }
            HostEvent::ImeCommit(text) => {
                self.viewport.dispatch_app_ime_commit(text);
                return;
            }
        };
        self.viewport.dispatch_app_event(&app_event);
    }

    fn render(&mut self) {
        let had_surface = self.viewport.has_surface();
        let result = self.render_frame();
        let lost_device = had_surface && !self.viewport.has_surface();
        if lost_device {
            self.attach();
        }
        if lost_device || matches!(result, RenderFrameResult::NeedsRetry) {
            self.window.queue().request_redraw();
        }
        self.flush();
        #[cfg(feature = "renderer-perf")]
        self.after_render();
    }

    fn flush(&mut self) {
        self.viewport.flush_platform();
    }

    fn menu_item_enabled(&self, item: MenuTarget) -> bool {
        match item {
            MenuTarget::Item(index) => self.viewport.menu_item_enabled(index),
            MenuTarget::Standard(item) => self.viewport.standard_item_enabled(item),
        }
    }

    fn should_close(&mut self) -> bool {
        self.viewport.app_should_close()
    }

    fn shutdown(&mut self) {
        self.viewport.app_on_shutdown();
    }
}
