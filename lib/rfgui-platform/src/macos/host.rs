//! Runs one app: native events go into its viewport, frames come out.
use super::app;
use super::event::HostEvent;
use super::platform::PlatformMacOS;
use super::queue::WindowHost;
use super::window::MacWindow;
use crate::AppConfig;
#[cfg(feature = "renderer-perf")]
use crate::performance::WindowPerformance;
use objc2::MainThreadMarker;
use rfgui::app::{App, AppEvent};
use rfgui::platform::{
    Key, PlatformKeyEvent, PlatformPointerEvent, PlatformPointerEventKind, PointerType,
};
use rfgui::view::viewport::{RenderFrameResult, Viewport};
use std::rc::Rc;

/// Run an `App` until the user closes its window. Call it on the main thread,
/// which it blocks.
pub fn run<A: App + 'static>(app: A, config: AppConfig) {
    run_windows([(Box::new(app) as Box<dyn App>, config)]);
}

/// Run every window on one event loop until the last one closes.
pub fn run_windows(apps: impl IntoIterator<Item = (Box<dyn App>, AppConfig)>) {
    let apps: Vec<_> = apps.into_iter().collect();
    app::run(Box::new(move |mtm| {
        apps.into_iter()
            .map(|(app, config)| open(mtm, app, &config))
            .collect()
    }));
}

/// The window stays hidden, so that everything is connected before AppKit
/// reports focus and asks for the first frame.
pub(super) fn open(mtm: MainThreadMarker, app: Box<dyn App>, config: &AppConfig) -> Rc<MacWindow> {
    let window = Rc::new(MacWindow::new(mtm, config));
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
            HostEvent::FilesHovered(paths) => AppEvent::FilesHovered(paths),
            HostEvent::FilesHoverCancelled => AppEvent::FilesHoverCancelled,
            HostEvent::FilesDropped(paths) => AppEvent::FilesDropped(paths),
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
            HostEvent::Modifiers(modifiers) => return self.viewport.set_modifiers(modifiers),
            HostEvent::Key { event, text } => return self.key(&event, text.as_deref()),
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

    fn shutdown(&mut self, closing: bool) {
        if closing {
            self.viewport.dispatch_app_event(&AppEvent::CloseRequested);
        }
        self.viewport.app_on_shutdown();
    }
}
