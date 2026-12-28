//! All windows of an app.
use super::{WindowHost, guard};
use crate::time::Instant;
use crate::ui::run_due_timers;
use std::cell::RefCell;
use std::rc::Rc;

/// The open windows of an app, in the order they opened. `W` is what the host
/// knows a native window by.
///
/// With each turn of the event loop, call [`update`](Self::update), open the
/// windows that the apps asked for, and then call
/// [`close_finished`](Self::close_finished). Sleep until
/// [`next_timer_deadline`](crate::ui::next_timer_deadline), or not at all if a
/// window [`needs_frame`](Self::needs_frame).
pub struct Windows<W>(RefCell<Vec<(Rc<WindowHost>, W)>>);

impl<W> Default for Windows<W> {
    fn default() -> Self {
        Self(RefCell::default())
    }
}

// Apps run in between and can get back in here, so nothing stays borrowed.
impl<W: Clone> Windows<W> {
    pub fn add(&self, host: Rc<WindowHost>, window: W) {
        self.0.borrow_mut().push((host, window));
    }

    pub fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }

    pub fn all(&self) -> Vec<W> {
        let windows = self.0.borrow();
        windows.iter().map(|(_, window)| window.clone()).collect()
    }

    pub fn get(&self, host: &Rc<WindowHost>) -> Option<W> {
        let windows = self.0.borrow();
        let (_, window) = windows.iter().find(|(open, _)| Rc::ptr_eq(open, host))?;
        Some(window.clone())
    }

    fn hosts(&self) -> Vec<Rc<WindowHost>> {
        self.0
            .borrow()
            .iter()
            .map(|(host, _)| host.clone())
            .collect()
    }

    /// Run the timers that are due, and draw the windows with something new.
    pub fn update(&self) {
        self.run_timers();
        for host in self.hosts() {
            if host.needs_frame() {
                host.render();
            }
        }
    }

    /// The part of [`update`](Self::update) before drawing, for a system that
    /// tells a window when to draw. Where a window
    /// [`needs_frame`](WindowHost::needs_frame), ask the system for that, and
    /// then call [`render`](WindowHost::render).
    pub fn run_timers(&self) {
        guard(|| run_due_timers(Instant::now()));
        for host in self.hosts() {
            // Timers ran without going through any window.
            host.with_viewport(|viewport| viewport.flush_platform());
        }
    }

    /// Whether a window wants another frame, as animations do.
    pub fn needs_frame(&self) -> bool {
        self.0.borrow().iter().any(|(host, _)| host.needs_frame())
    }

    /// The user wants to quit: ask the app of every window. Returns the first
    /// that stays, and then none may close.
    pub fn ask_to_quit(&self) -> Option<W> {
        let stays = self.hosts().into_iter().find(|host| !host.should_close())?;
        self.get(&stays)
    }

    /// Shut down the windows that are closing, together with those that belong
    /// to them. `close` then takes away the native window, before the owner of
    /// that follows.
    pub fn close_finished(&self, close: impl Fn(W)) {
        let hosts = self.hosts();
        // A window comes after its owner, so that this reaches all below it.
        for host in &hosts {
            if host.owner().is_some_and(|owner| owner.is_closing()) {
                host.request_close();
            }
        }
        for host in hosts.iter().rev() {
            if host.is_closing() && host.shutdown() {
                let window = self.get(host);
                self.0
                    .borrow_mut()
                    .retain(|(open, _)| !Rc::ptr_eq(open, host));
                window.into_iter().for_each(&close);
            }
        }
    }

    /// Shut every window down without asking, because the process is about to
    /// end.
    pub fn shutdown(&self) {
        for (host, _) in self.0.take() {
            host.shutdown();
        }
    }
}
