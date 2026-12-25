use super::*;
use crate::app::AppConfig;
use crate::platform::RecordingPlatform;
use crate::ui::{ViewportHandle, rsx, use_viewport};
use crate::view::{Element, Viewport};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Tells how to reach its window, and stays open when the user closes it.
#[derive(Clone, Default)]
struct Page(Rc<Cell<Option<ViewportHandle>>>);

impl App for Page {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        rsx! { <Element/> }
    }
    fn on_ready(&mut self, _: &mut AppContext<'_>) {
        self.0.set(Some(use_viewport()));
    }
    fn should_close(&mut self, _: &mut AppContext<'_>) -> bool {
        false
    }
}

fn commands(view: &mut Viewport) -> Vec<WindowCommand> {
    let platform: &mut RecordingPlatform = view.platform_mut().unwrap();
    std::mem::take(&mut platform.window)
}

/// The next app that the platform was told to open.
fn requested(view: &mut Viewport) -> Box<dyn App> {
    view.flush_platform();
    let platform: &mut RecordingPlatform = view.platform_mut().unwrap();
    platform.windows.remove(0).app
}

#[test]
fn windows_control_each_other() {
    let mut owner = Viewport::with_platform(RecordingPlatform::default());
    let owner_page = Page::default();
    owner.set_app(Box::new(owner_page.clone()));
    owner.render_frame();

    let window = owner.open_window(Page::default(), AppConfig::default());
    let same = window.clone();
    window.command(WindowCommand::SetSize(300, 200));
    let app = requested(&mut owner);

    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    let mut view = Viewport::with_platform(RecordingPlatform {
        on_wake: Some(Arc::new(move || _ = count.fetch_add(1, Ordering::Relaxed))),
        ..Default::default()
    });
    view.set_app(app);
    view.render_frame();
    assert_eq!(commands(&mut view), [WindowCommand::SetSize(300, 200)]);

    // The host of a window at rest has to look after it again.
    wakes.store(0, Ordering::Relaxed);
    same.command(WindowCommand::BringToFront);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    view.flush_platform();
    assert_eq!(commands(&mut view), [WindowCommand::BringToFront]);

    let owner_window = owner_page.0.get().unwrap();
    view.with_ui_runtime(|| owner_window.window_command(WindowCommand::Center));
    owner.flush_platform();
    assert_eq!(commands(&mut owner), [WindowCommand::Center]);
    assert_eq!(commands(&mut view), []);

    assert!(!view.app_should_close());
    assert!(window.is_open() && window == same);
    view.app_on_shutdown();
    assert!(!window.is_open());
    window.command(WindowCommand::Center);
    view.flush_platform();
    assert_eq!(commands(&mut view), []);
}

#[test]
fn a_window_that_never_opens_is_closed() {
    let mut owner = Viewport::with_platform(RecordingPlatform::default());
    let window = owner.open_window(Page::default(), AppConfig::default());
    let app = requested(&mut owner);
    assert!(window.is_open());
    drop(app);
    assert!(!window.is_open());
}
