use super::*;
use crate::app::{App, AppContext};
use crate::platform::RecordingPlatform;
use crate::ui::RsxNode;

type Log = Rc<RefCell<Vec<&'static str>>>;

/// Notes what it is told. It stays open while `stays` is set.
struct Notes {
    host: Rc<WindowHost>,
    log: Log,
    stays: Rc<Cell<bool>>,
}

impl App for Notes {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        self.log.borrow_mut().push("build");
        RsxNode::fragment(Vec::new())
    }

    fn on_event(&mut self, event: &AppEvent, _ctx: &mut AppContext<'_>) {
        let note = |text| self.log.borrow_mut().push(text);
        match event {
            AppEvent::HostFocus(true) => {
                // The system calls back while the app runs.
                self.host.push(AppEvent::Moved { x: 0, y: 0 });
                note("focus");
            }
            AppEvent::Moved { .. } => note("moved"),
            AppEvent::Pointer(_) => note("pointer"),
            _ => {}
        }
    }

    fn should_close(&mut self, _ctx: &mut AppContext<'_>) -> bool {
        self.log.borrow_mut().push("ask");
        !self.stays.get()
    }

    fn on_shutdown(&mut self, _ctx: &mut AppContext<'_>) {
        self.log.borrow_mut().push("shutdown");
    }
}

struct Window {
    host: Rc<WindowHost>,
    log: Log,
    stays: Rc<Cell<bool>>,
}

impl Window {
    fn new(relation: WindowRelation, opener: Option<&Window>) -> Self {
        let host = WindowHost::new(relation, opener.map(|opener| &opener.host));
        let (log, stays) = (Log::default(), Rc::default());
        let mut viewport = Viewport::with_platform(RecordingPlatform::default());
        viewport.set_app(Box::new(Notes {
            host: host.clone(),
            log: log.clone(),
            stays: Rc::clone(&stays),
        }));
        host.connect(viewport, |_| {});
        Self { host, log, stays }
    }
}

#[test]
fn input_during_an_event_waits_for_that_event() {
    let window = Window::new(WindowRelation::Independent, None);
    window.host.push(AppEvent::HostFocus(true));
    assert_eq!(window.log.take(), ["focus", "moved"]);
}

#[test]
fn held_input_arrives_after_the_outer_callback() {
    let window = Window::new(WindowRelation::Independent, None);
    let outer = window.host.hold();
    drop(window.host.hold());
    window.host.push(AppEvent::Moved { x: 1, y: 1 });
    assert!(window.log.borrow().is_empty());
    drop(outer);
    assert_eq!(window.log.take(), ["moved"]);
}

#[test]
fn input_waits_for_a_viewport_that_waits_for_the_system() {
    use std::task::{Context, Poll, Waker};
    let window = Window::new(WindowRelation::Independent, None);
    let answered = Cell::new(false);
    let work = window.host.with_viewport_async(async |_| {
        std::future::poll_fn(|_| match answered.get() {
            true => Poll::Ready(()),
            false => Poll::Pending,
        })
        .await;
    });
    let mut work = std::pin::pin!(work);
    let mut context = Context::from_waker(Waker::noop());
    assert!(work.as_mut().poll(&mut context).is_pending());
    window.host.push(AppEvent::Moved { x: 1, y: 1 });
    window.host.request_redraw();
    assert!(!window.host.needs_frame() && window.log.borrow().is_empty());
    answered.set(true);
    assert!(work.as_mut().poll(&mut context).is_ready());
    assert!(window.host.needs_frame());
    assert_eq!(window.log.take(), ["moved"]);
}

#[test]
fn a_hidden_window_keeps_its_redraw_request() {
    let window = Window::new(WindowRelation::Independent, None);
    let windows = Windows::default();
    windows.add(window.host.clone(), ());
    window.host.push(AppEvent::Occluded(true));
    window.host.request_redraw();
    windows.update();
    assert!(window.log.take().is_empty());
    window.host.push(AppEvent::Occluded(false));
    assert!(windows.needs_frame());
    windows.update();
    assert_eq!(window.log.take(), ["build"]);
}

#[test]
fn a_window_opens_before_its_graphics() {
    let host = WindowHost::new(WindowRelation::Independent, None);
    let (log, ready) = (Log::default(), Arc::<AtomicBool>::default());
    let mut viewport = Viewport::with_platform(RecordingPlatform::default());
    viewport.set_app(Box::new(Notes {
        host: host.clone(),
        log: log.clone(),
        stays: Rc::default(),
    }));
    viewport.use_early_graphics(EarlyGraphics::pending(ready.clone()));
    let attached = log.clone();
    host.connect(viewport, move |viewport| {
        viewport.drop_early_graphics();
        attached.borrow_mut().push("attach");
    });
    host.request_redraw();
    host.push(AppEvent::Moved { x: 1, y: 1 });
    host.push(PlatformPointerEvent::mouse(
        PlatformPointerEventKind::Cancel,
    ));
    assert_eq!(log.take(), ["moved"], "the pointer waits for the content");
    assert!(host.needs_frame());
    host.render();
    assert_eq!(log.take(), ["build"]);
    assert!(host.is_opening() && !host.needs_frame());
    host.render();
    assert!(log.take().is_empty());

    ready.store(true, Ordering::Release);
    assert!(host.needs_frame());
    host.render();
    assert_eq!(log.take(), ["attach", "pointer"]);
    assert!(!host.is_opening());
}

#[test]
fn a_dialog_takes_the_input_of_its_owner() {
    let owner = Window::new(WindowRelation::Independent, None);
    let palette = Window::new(WindowRelation::Attached, Some(&owner));
    assert!(owner.log.take().is_empty());
    let dialog = Window::new(WindowRelation::Dialog, Some(&owner));
    assert_eq!(owner.log.take(), ["pointer"], "it was cancelled");
    let nested = Window::new(WindowRelation::Dialog, Some(&dialog));
    let over = |window: &Window| window.host.dialog_over();
    assert!(over(&owner).is_some_and(|top| Rc::ptr_eq(&top, &nested.host)));
    assert!(over(&palette).is_none());
    assert!(Rc::ptr_eq(&nested.host.root(), &owner.host));
    dialog.host.set_visible(false);
    assert!(over(&owner).is_none());
    assert!(owner.log.take().is_empty());
    dialog.host.set_visible(true);
    assert_eq!(owner.log.take(), ["pointer"], "it was cancelled again");
    nested.host.request_close();
    assert!(over(&owner).is_some_and(|top| Rc::ptr_eq(&top, &dialog.host)));
    // It has to go first.
    let stays = owner.host.ask_to_close().expect("a window that stays");
    assert!(Rc::ptr_eq(&stays, &dialog.host));
    assert!(owner.log.take().is_empty());
}

#[test]
fn windows_close_with_their_owner() {
    let windows = Windows::default();
    let owner = Window::new(WindowRelation::Independent, None);
    let palette = Window::new(WindowRelation::Attached, Some(&owner));
    let other = Window::new(WindowRelation::Independent, Some(&owner));
    windows.add(owner.host.clone(), "owner");
    windows.add(palette.host.clone(), "palette");
    windows.add(other.host.clone(), "other");
    let closed = || {
        let closed = RefCell::new(Vec::new());
        windows.close_finished(|window| closed.borrow_mut().push(window));
        closed.take()
    };

    palette.stays.set(true);
    let stays = owner
        .host
        .ask_to_close()
        .and_then(|host| windows.get(&host));
    assert_eq!(stays, Some("palette"));
    assert_eq!(windows.ask_to_quit(), Some("palette"));
    assert!(closed().is_empty());
    assert_eq!(owner.log.take(), ["ask", "ask"]);
    assert_eq!(palette.log.take(), ["ask", "ask"]);

    palette.stays.set(false);
    assert!(owner.host.ask_to_close().is_none());
    assert_eq!(closed(), ["palette", "owner"]);
    assert_eq!(owner.log.take(), ["ask", "shutdown"]);
    assert_eq!(palette.log.take(), ["ask", "shutdown"]);
    assert_eq!(windows.all(), ["other"]);
    assert!(windows.ask_to_quit().is_none());
    windows.shutdown();
    assert_eq!(other.log.take(), ["ask", "shutdown"]);
}

#[test]
fn a_panic_waits_for_the_event_loop() {
    assert_eq!(guard(|| 1), Some(1));
    assert!(guard(|| panic!("in the app")).is_none());
    assert!(has_panicked());
    assert_eq!(guard(|| 1), None);
    let resumed = std::panic::catch_unwind(resume_panic);
    assert!(resumed.is_err() && !has_panicked());
}
