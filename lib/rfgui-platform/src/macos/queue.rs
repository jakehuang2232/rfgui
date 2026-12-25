//! Ordered delivery from native callbacks to one window's host.
use super::event::HostEvent;
use super::panic;
use rfgui::ui::StandardItem;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Something the user could pick in the menu bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum MenuTarget {
    /// The place of an item in the menu of the app.
    Item(usize),
    Standard(StandardItem),
}

/// Owns the viewport of one window.
pub(super) trait WindowHost {
    fn event(&mut self, event: HostEvent);
    fn render(&mut self);
    /// Carry out what the viewport asked for outside of an event or a frame.
    fn flush(&mut self);
    fn menu_item_enabled(&self, item: MenuTarget) -> bool;
    /// The user wants to close the window or quit.
    fn should_close(&mut self) -> bool;
    /// The window is about to close, or the process is about to exit.
    fn shutdown(&mut self);
}

#[derive(Default)]
pub(super) struct EventQueue {
    events: RefCell<VecDeque<HostEvent>>,
    host: RefCell<Option<Box<dyn WindowHost>>>,
    holds: Cell<u32>,
    occluded: Cell<bool>,
    closing: Cell<bool>,
    key_unused: Cell<bool>,
    // Shared with the waker, which any thread may call.
    redraw: Arc<AtomicBool>,
}

/// Delays delivery until the native callback has finished. Input methods must
/// not see the view change while they are interpreting a key.
pub(super) struct Hold<'a>(&'a EventQueue);

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.0.holds.set(self.0.holds.get() - 1);
        self.0.deliver();
    }
}

impl EventQueue {
    /// Events from before this point describe the state the host was built with.
    pub(super) fn connect(&self, host: Box<dyn WindowHost>) {
        self.events.borrow_mut().clear();
        *self.host.borrow_mut() = Some(host);
    }

    pub(super) fn push(&self, event: HostEvent) {
        if let HostEvent::Occluded(occluded) = event {
            self.occluded.set(occluded);
        }
        self.events.borrow_mut().push_back(event);
        self.deliver();
    }

    pub(super) fn hold(&self) -> Hold<'_> {
        self.holds.set(self.holds.get() + 1);
        Hold(self)
    }

    /// Deliver in order. A nested call returns at once, and the outer call
    /// picks up whatever was queued meanwhile.
    fn deliver(&self) {
        if self.holds.get() != 0 {
            return;
        }
        let Ok(mut slot) = self.host.try_borrow_mut() else {
            return;
        };
        let Some(host) = slot.as_mut() else { return };
        loop {
            let Some(event) = self.events.borrow_mut().pop_front() else {
                return;
            };
            if panic::guard(|| host.event(event)).is_none() {
                return;
            }
        }
    }

    pub(super) fn redraw_flag(&self) -> Arc<AtomicBool> {
        self.redraw.clone()
    }

    pub(super) fn request_redraw(&self) {
        self.redraw.store(true, Ordering::Release);
    }

    /// Whether the loop should come back for a frame. A hidden window keeps its
    /// request until it is visible again.
    pub(super) fn needs_frame(&self) -> bool {
        self.redraw.load(Ordering::Acquire)
            && !self.occluded.get()
            && !self.closing.get()
            && self.host.try_borrow().is_ok_and(|host| host.is_some())
    }

    pub(super) fn render_if_needed(&self) {
        if self.needs_frame() {
            self.render();
        }
    }

    /// Draw now, because AppKit is waiting for the new content.
    pub(super) fn render(&self) {
        if let Ok(mut slot) = self.host.try_borrow_mut()
            && let Some(host) = slot.as_mut()
        {
            // A request made while rendering asks for another frame.
            self.redraw.store(false, Ordering::Release);
            panic::guard(|| host.render());
        }
        self.deliver();
    }

    /// Timers ran without going through any host.
    pub(super) fn flush(&self) {
        if let Ok(mut slot) = self.host.try_borrow_mut()
            && let Some(host) = slot.as_mut()
        {
            panic::guard(|| host.flush());
        }
        self.deliver();
    }

    #[cfg(feature = "renderer-perf")]
    pub(super) fn redraw_requested(&self) -> bool {
        self.redraw.load(Ordering::Acquire)
    }

    #[cfg(feature = "renderer-perf")]
    pub(super) fn is_occluded(&self) -> bool {
        self.occluded.get()
    }

    /// Ask the app whether the user may close the window. A host in the middle
    /// of something cannot tell, so the window stays.
    pub(super) fn should_close(&self) -> bool {
        if self.closing.get() {
            return true;
        }
        self.deliver();
        let answer = match self.host.try_borrow_mut() {
            Ok(mut slot) => (slot.as_mut())
                .is_none_or(|host| panic::guard(|| host.should_close()).unwrap_or(true)),
            Err(_) => false,
        };
        self.deliver();
        answer
    }

    /// Report a key, and tell whether something in the window used it. Unknown
    /// while the host is busy, and then it counts as used.
    pub(super) fn offer_key(&self, deliver: impl FnOnce()) -> bool {
        self.key_unused.set(false);
        deliver();
        !self.key_unused.get()
    }

    /// Nothing used the key that was reported last.
    pub(super) fn key_unused(&self) {
        self.key_unused.set(true);
    }

    pub(super) fn menu_item_enabled(&self, item: MenuTarget) -> bool {
        let host = self.host.try_borrow();
        host.is_ok_and(|host| (host.as_ref()).is_some_and(|host| host.menu_item_enabled(item)))
    }

    pub(super) fn request_close(&self) {
        self.closing.set(true);
    }

    pub(super) fn is_closing(&self) -> bool {
        self.closing.get()
    }

    /// Shut the host down once. Returns false while the host is still running,
    /// so the caller has to try again later.
    pub(super) fn shutdown(&self) -> bool {
        let Ok(mut slot) = self.host.try_borrow_mut() else {
            return false;
        };
        if let Some(mut host) = slot.take() {
            panic::guard(|| host.shutdown());
        }
        true
    }
}

#[cfg(test)]
mod tests;
