//! What components learn about the system and the window.
use super::*;
use crate::app::{WindowMode, WindowTheme};
use crate::platform::{PlatformInfo, RecordingPlatform, Screen};
use crate::ui::{Binding, component, rsx, use_platform, use_viewport};
use crate::view::Element as Host;
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<String>>>;

/// Logs each render.
#[component]
fn Reader(what: &String, log: &Log) -> RsxNode {
    let window = use_viewport();
    let value = match what.as_str() {
        "platform" => format!("{:?}", use_platform().theme),
        "size" => format!("{:?}", window.size()),
        "scale" => format!("{}", window.scale_factor()),
        "focus" => format!("{}", window.is_focused()),
        "mode" => format!("{:?}", window.window_mode()),
        "screen" => format!("{:?}", window.screen().map(|screen| screen.name)),
        _ => String::new(),
    };
    log.borrow_mut().push(format!("{what} {value}"));
    rsx! { <Host/> }
}

struct Page {
    log: Log,
    readers: Binding<Vec<&'static str>>,
}

impl App for Page {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        self.log.borrow_mut().push("build".into());
        let readers = self.readers.snapshot().get().into_iter();
        let log = &self.log;
        let readers = readers
            .map(|what| rsx! { <Reader key={what} what={what.to_string()} log={log.clone()}/> });
        rsx! { <Host>{readers.collect::<Vec<_>>()}</Host> }
    }
    fn on_event(&mut self, event: &AppEvent, _: &mut AppContext<'_>) {
        let seen = match event {
            // The app sees the new state already.
            AppEvent::PlatformChanged(info) => (use_platform() == *info).then_some("system"),
            AppEvent::WindowModeChanged(mode) => {
                (use_viewport().window_mode() == *mode).then_some("window")
            }
            AppEvent::ScreenChanged(screen) => {
                (use_viewport().screen().as_ref() == Some(screen)).then_some("screen")
            }
            _ => return,
        };
        self.log.borrow_mut().extend(seen.map(String::from));
    }
}

fn dark() -> PlatformInfo {
    PlatformInfo {
        theme: WindowTheme::Dark,
        ..Default::default()
    }
}

fn page(readers: &[&'static str]) -> (Viewport, Log, Binding<Vec<&'static str>>) {
    let log = Log::default();
    let readers = Binding::new(readers.to_vec());
    let mut view = Viewport::with_platform(RecordingPlatform {
        info: dark(),
        ..Default::default()
    });
    view.set_size(200, 100);
    view.set_app(Box::new(Page {
        log: log.clone(),
        readers: readers.clone(),
    }));
    view.render_frame();
    (view, log, readers)
}

fn frame(view: &mut Viewport, log: &Log) -> Vec<String> {
    view.render_frame();
    log.take()
}

#[test]
fn a_changed_system_setting_renders_its_readers_and_tells_the_app() {
    let (mut view, log, _) = page(&["platform", "nothing"]);
    // Known from the first render on, without an event.
    assert_eq!(log.take(), ["build", "platform Dark", "nothing "]);
    assert!(frame(&mut view, &log).is_empty());
    let platform: &mut RecordingPlatform = view.platform_mut().unwrap();
    platform.info.theme = WindowTheme::Light;
    let seen = frame(&mut view, &log);
    assert_eq!(seen, ["system", "build", "platform Light"]);
    assert!(frame(&mut view, &log).is_empty());
}

#[test]
fn window_state_renders_only_what_reads_it() {
    let (mut view, log, readers) = page(&["size", "scale", "focus", "mode", "screen"]);
    let first = ["build", "size (200.0, 100.0)", "scale 1", "focus true"];
    assert_eq!(log.take()[..4], first);

    view.dispatch_app_event(&AppEvent::Resized {
        width: 300,
        height: 100,
        scale: 1.,
    });
    assert_eq!(frame(&mut view, &log), ["build", "size (300.0, 100.0)"]);
    view.dispatch_app_event(&AppEvent::HostFocus(false));
    assert_eq!(frame(&mut view, &log), ["build", "focus false"]);
    for mode in [WindowMode::Maximized, WindowMode::Maximized] {
        view.dispatch_app_event(&AppEvent::WindowModeChanged(mode));
    }
    let seen = frame(&mut view, &log);
    assert_eq!(seen, ["window", "build", "mode Maximized"]);
    for _ in 0..2 {
        let mut screen = Screen::default();
        screen.name = "left".into();
        view.dispatch_app_event(&AppEvent::ScreenChanged(screen));
    }
    let seen = frame(&mut view, &log);
    assert_eq!(seen, ["screen", "build", "screen Some(\"left\")"]);

    // Without a reader left, the first change is the last that builds.
    readers.set(vec!["focus"]);
    frame(&mut view, &log);
    view.set_size(400, 100);
    frame(&mut view, &log);
    view.set_size(500, 100);
    assert!(frame(&mut view, &log).is_empty());
    // A reader that comes later sees the latest, and what follows.
    readers.set(vec!["size"]);
    assert_eq!(frame(&mut view, &log), ["build", "size (500.0, 100.0)"]);
    view.set_size(200, 100);
    assert_eq!(frame(&mut view, &log), ["build", "size (200.0, 100.0)"]);
}
