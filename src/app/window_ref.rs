//! The way to a window from outside of it.
use super::{App, AppContext, AppEvent, Launch};
use crate::platform::WindowCommand;
use crate::ui::{Menu, RsxNode, RuntimeId, ShortcutMap};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

/// A window that an app opened. Keep it, for example in a state, to control
/// the window later. It does not keep the window open.
///
/// ```ignore
/// match palette.get().filter(WindowRef::is_open) {
///     Some(window) => window.command(WindowCommand::BringToFront),
///     None => palette.set(Some(event.meta.viewport().open_window(Palette, config))),
/// }
/// ```
///
/// The other way around, a window can take commands from those it opened: give
/// their app what [`use_viewport`](crate::ui::use_viewport) returns.
#[derive(Clone)]
pub struct WindowRef(Rc<Link>);

struct Link {
    /// The viewport of the window, once there is one.
    viewport: Cell<Option<RuntimeId>>,
    /// Commands from before that.
    waiting: RefCell<Vec<WindowCommand>>,
    closed: Cell<bool>,
}

impl WindowRef {
    /// Refers to the window that will run the returned app. `open_window` does
    /// this for you. Use it for the windows an app starts with.
    pub fn link<A: App + 'static>(app: A) -> (Self, impl App + 'static) {
        let link = Rc::new(Link {
            viewport: Cell::new(None),
            waiting: RefCell::default(),
            closed: Cell::new(false),
        });
        (Self(link.clone()), Linked { app, link })
    }

    /// Ask something of the window. Does nothing once that has closed.
    pub fn command(&self, command: WindowCommand) {
        if self.0.closed.get() {
            return;
        }
        match self.0.viewport.get() {
            Some(viewport) => viewport.push_window_command(command),
            None => self.0.waiting.borrow_mut().push(command),
        }
    }

    /// Whether the window is there or about to open. One that is hidden or
    /// minimized is open as well.
    pub fn is_open(&self) -> bool {
        !self.0.closed.get()
    }
}

/// Whether both are the same window.
impl PartialEq for WindowRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for WindowRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (f.debug_struct("WindowRef").field("open", &self.is_open())).finish()
    }
}

/// Tells the [`WindowRef`] what becomes of the window.
struct Linked<A> {
    app: A,
    link: Rc<Link>,
}

/// Also for a window that never opened.
impl<A> Drop for Linked<A> {
    fn drop(&mut self) {
        self.link.closed.set(true);
    }
}

impl<A: App> App for Linked<A> {
    fn build(&mut self, ctx: &mut AppContext<'_>) -> RsxNode {
        self.app.build(ctx)
    }

    fn on_event(&mut self, event: &AppEvent, ctx: &mut AppContext<'_>) {
        self.app.on_event(event, ctx);
    }

    fn shortcuts(&self) -> Option<&ShortcutMap> {
        self.app.shortcuts()
    }

    fn menu_bar(&mut self, ctx: &mut AppContext<'_>) -> Option<Menu> {
        self.app.menu_bar(ctx)
    }

    fn on_ready(&mut self, ctx: &mut AppContext<'_>) {
        let viewport = RuntimeId::current();
        self.link.viewport.set(Some(viewport));
        for command in self.link.waiting.take() {
            viewport.push_window_command(command);
        }
        self.app.on_ready(ctx);
    }

    fn on_launch(&mut self, launch: &Launch, ctx: &mut AppContext<'_>) {
        self.app.on_launch(launch, ctx);
    }

    fn should_close(&mut self, ctx: &mut AppContext<'_>) -> bool {
        self.app.should_close(ctx)
    }

    fn on_shutdown(&mut self, ctx: &mut AppContext<'_>) {
        self.link.closed.set(true);
        self.app.on_shutdown(ctx);
    }
}

#[cfg(test)]
mod tests;
