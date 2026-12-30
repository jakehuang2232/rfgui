//! What every host does the same way, whichever system its windows are from:
//! hand input to the viewport in order, decide when to draw, and close windows
//! together with those that belong to them.
//!
//! A host creates one [`WindowHost`] for each native window and keeps them in
//! [`Windows`]. Its callbacks translate what the system reports into
//! [`WindowInput`]. All of this stays on the thread of the windows, except
//! what [`WindowHost::waker`] returns.
//!
//! None of it is needed to embed a [`Viewport`], which takes the same input
//! through its `dispatch_app_*` methods.
use crate::app::{AppEvent, WindowRelation};
use crate::platform::{Key, PlatformPointerEvent, PlatformPointerEventKind};
use crate::ui::DragEffect;
use crate::view::viewport::{RenderFrameResult, Viewport};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod input;
mod panic;
#[cfg(feature = "renderer-perf")]
mod performance;
mod windows;
pub use crate::view::viewport::graphics::{EarlyGraphics, uses_direct_composition};
pub use crate::view::viewport::visuals::CompositionVisuals;
pub use input::WindowInput;
pub use panic::{guard, has_panicked, resume_panic};
#[cfg(feature = "renderer-perf")]
use performance::WindowPerformance;
pub use windows::Windows;

/// The engine's side of one native window. It owns the viewport from
/// [`connect`](Self::connect) to [`shutdown`](Self::shutdown).
///
/// A system often calls back while the viewport is at work: asking for a new
/// size, for example, reports that size before the call returns. So every
/// method here may be called at any time. Input that comes meanwhile waits in
/// a queue, and arrives in order once the viewport is free.
///
/// A panic in here is kept, see [`guard`].
pub struct WindowHost {
    inputs: RefCell<VecDeque<WindowInput>>,
    connected: RefCell<Option<Connected>>,
    holds: Cell<u32>,
    occluded: Cell<bool>,
    hidden: Cell<bool>,
    closing: Cell<bool>,
    /// The viewport has no surface yet, because the graphics API is starting.
    opening: Cell<bool>,
    key_unused: Cell<bool>,
    drop_effect: Cell<Option<DragEffect>>,
    // Shared with the waker, which any thread may call.
    redraw: Arc<AtomicBool>,
    relation: WindowRelation,
    owner: Option<Weak<WindowHost>>,
    owned: RefCell<Vec<Weak<WindowHost>>>,
    #[cfg(any(test, feature = "renderer-test-support"))]
    recorded: RefCell<Option<Vec<WindowInput>>>,
}

struct Connected {
    viewport: Viewport,
    attach: Box<dyn FnMut(&mut Viewport)>,
    /// The app has built its content ahead of the first frame.
    built: bool,
    #[cfg(feature = "renderer-perf")]
    performance: Option<WindowPerformance>,
}

/// Input waits until this is dropped. See [`WindowHost::hold`].
#[must_use]
pub struct Hold<'a>(&'a WindowHost);

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.0.holds.set(self.0.holds.get() - 1);
        self.0.deliver();
    }
}

impl WindowHost {
    /// `opener` is the window that asked for this one. This one belongs to it
    /// unless `relation` is [`WindowRelation::Independent`].
    pub fn new(relation: WindowRelation, opener: Option<&Rc<WindowHost>>) -> Rc<Self> {
        let owner = opener.filter(|_| relation != WindowRelation::Independent);
        let host = Rc::new(Self {
            inputs: RefCell::default(),
            connected: RefCell::default(),
            holds: Cell::new(0),
            occluded: Cell::new(false),
            hidden: Cell::new(false),
            closing: Cell::new(false),
            opening: Cell::new(false),
            key_unused: Cell::new(false),
            drop_effect: Cell::new(None),
            redraw: Arc::default(),
            relation,
            owner: owner.map(Rc::downgrade),
            owned: RefCell::default(),
            #[cfg(any(test, feature = "renderer-test-support"))]
            recorded: RefCell::default(),
        });
        if let Some(owner) = owner {
            let mut owned = owner.owned.borrow_mut();
            owned.retain(|window| window.strong_count() > 0);
            owned.push(Rc::downgrade(&host));
        }
        host
    }

    /// Take on the viewport, which knows its app, size, scale and focus, and
    /// drop the input from before. The owner of a dialog loses the pointer.
    ///
    /// Attach the surface first. `attach` runs when the graphics device got
    /// lost, and has to do that again.
    ///
    /// Or give the viewport [`EarlyGraphics`] and leave the surface to
    /// `attach`, which runs once these are ready. Show the window right away.
    /// Meanwhile the app builds its content, and the pointer and the keyboard
    /// wait for the first frame. The callback of the early graphics has to wake
    /// the event loop.
    pub fn connect(&self, viewport: Viewport, attach: impl FnMut(&mut Viewport) + 'static) {
        self.inputs.borrow_mut().clear();
        self.opening.set(viewport.has_early_graphics());
        *self.connected.borrow_mut() = Some(Connected {
            viewport,
            attach: Box::new(attach),
            built: false,
            #[cfg(feature = "renderer-perf")]
            performance: WindowPerformance::from_env(),
        });
        self.take_pointer_of_owner();
    }

    fn take_pointer_of_owner(&self) {
        if self.relation == WindowRelation::Dialog
            && let Some(owner) = self.owner()
        {
            owner.push(PlatformPointerEvent::mouse(
                PlatformPointerEventKind::Cancel,
            ));
            owner.push(WindowInput::PointerLeft);
        }
    }

    /// Let go of the surface, because the system takes the window off the
    /// screen for a while, as phones do. The keys and pointers that are down
    /// are released. Do not draw until [`resume`](Self::resume).
    pub fn suspend(&self) {
        self.push(AppEvent::HostFocus(false));
        self.with_viewport(Viewport::detach_surface);
    }

    /// Attach the surface again after [`suspend`](Self::suspend). Report the
    /// focus after that.
    pub fn resume(&self) {
        self.opening.set(false);
        self.with_connected(|connected| (connected.attach)(&mut connected.viewport));
        self.request_redraw();
        self.deliver();
    }

    /// Report input. It reaches the viewport before this returns, unless that
    /// is busy or a [`Hold`] is alive.
    pub fn push(&self, input: impl Into<WindowInput>) {
        let input = input.into();
        if let WindowInput::Window(AppEvent::Occluded(occluded)) = input {
            self.occluded.set(occluded);
        }
        self.inputs.borrow_mut().push_back(input);
        self.deliver();
    }

    /// Keep input back while the returned value is alive, for a callback that
    /// must not see the window change before it is over. An input method that
    /// interprets a key is one.
    pub fn hold(&self) -> Hold<'_> {
        self.holds.set(self.holds.get() + 1);
        Hold(self)
    }

    /// A nested call returns at once, and the outer call picks up whatever was
    /// queued meanwhile.
    fn deliver(&self) {
        if self.holds.get() != 0 {
            return;
        }
        #[cfg(any(test, feature = "renderer-test-support"))]
        if let Some(recorded) = &mut *self.recorded.borrow_mut() {
            return recorded.extend(self.inputs.borrow_mut().drain(..));
        }
        let Ok(mut connected) = self.connected.try_borrow_mut() else {
            return;
        };
        let Some(connected) = connected.as_mut() else {
            return;
        };
        loop {
            let input = {
                let mut inputs = self.inputs.borrow_mut();
                let waits = |input: &WindowInput| self.opening.get() && input.needs_content();
                match inputs.front() {
                    Some(input) if !waits(input) => inputs.pop_front(),
                    _ => None,
                }
            };
            let Some(input) = input else {
                return;
            };
            if guard(|| connected.dispatch(self, input)).is_none() {
                return;
            }
        }
    }

    /// Use the viewport outside of an event or a frame. Returns `None` while it
    /// is busy, and before and after its time here.
    pub fn with_viewport<R>(&self, call: impl FnOnce(&mut Viewport) -> R) -> Option<R> {
        let result = self.with_connected(|connected| call(&mut connected.viewport));
        self.deliver();
        result
    }

    /// Like [`with_viewport`](Self::with_viewport), for work that has to wait
    /// for something, such as a new graphics device in a browser. The viewport
    /// is busy until it is done, and input waits.
    // Whoever calls meanwhile only tries to borrow.
    #[allow(clippy::await_holding_refcell_ref)]
    pub async fn with_viewport_async<R>(
        &self,
        call: impl AsyncFnOnce(&mut Viewport) -> R,
    ) -> Option<R> {
        let result = match self.connected.try_borrow_mut() {
            Ok(mut connected) => match connected.as_mut() {
                Some(connected) => Some(call(&mut connected.viewport).await),
                None => None,
            },
            Err(_) => None,
        };
        self.deliver();
        result
    }

    fn with_connected<R>(&self, call: impl FnOnce(&mut Connected) -> R) -> Option<R> {
        let mut connected = self.connected.try_borrow_mut().ok()?;
        let connected = connected.as_mut()?;
        guard(|| call(connected))
    }

    /// Run `report`, which pushes a key, and tell whether something in the
    /// window used that. If not, the system may. Unknown while the viewport is
    /// busy, and then it counts as used.
    pub fn offer_key(&self, report: impl FnOnce()) -> bool {
        self.key_unused.set(false);
        report();
        !self.key_unused.get()
    }

    /// What a drop does where the last [`WindowInput::OwnDrag`] or
    /// [`WindowInput::IncomingDrag`] was, or did there. With `None` nothing
    /// takes it.
    pub fn drop_effect(&self) -> Option<DragEffect> {
        self.drop_effect.get()
    }

    /// For [`Platform::waker`](crate::platform::Platform::waker). `wake` has to
    /// wake the event loop, from any thread.
    pub fn waker(&self, wake: impl Fn() + Send + Sync + 'static) -> Arc<dyn Fn() + Send + Sync> {
        let redraw = self.redraw.clone();
        Arc::new(move || {
            redraw.store(true, Ordering::Release);
            // Even a hidden window, which keeps the request, has timers to run.
            wake();
        })
    }

    pub fn request_redraw(&self) {
        self.redraw.store(true, Ordering::Release);
    }

    /// Whether to draw with the next turn of the event loop. A hidden window
    /// keeps its request until it can be seen again.
    pub fn needs_frame(&self) -> bool {
        self.redraw.load(Ordering::Acquire)
            && !self.occluded.get()
            && !self.closing.get()
            && (self.connected.try_borrow()).is_ok_and(|connected| {
                connected.as_ref().is_some_and(|connected| {
                    !self.opening.get() || !connected.built || connected.can_attach()
                })
            })
    }

    /// Whether the window still waits for the graphics API. Until then the host
    /// may fill it with the background color of the app.
    pub fn is_opening(&self) -> bool {
        self.opening.get()
    }

    /// Draw now, because the system asks for the content. Otherwise leave it to
    /// [`Windows::update`].
    pub fn render(&self) {
        self.with_connected(|connected| {
            // A request made while rendering asks for another frame.
            self.redraw.store(false, Ordering::Release);
            connected.render(self);
        });
        self.deliver();
    }

    /// Tell whether the app hid the window or shows it again. A hidden dialog
    /// leaves the input to its owner.
    pub fn set_visible(&self, visible: bool) {
        if self.hidden.replace(!visible) && visible {
            self.take_pointer_of_owner();
        }
    }

    /// Close the window with the next [`Windows::close_finished`], without
    /// asking its app. Until then it takes no part in anything.
    pub fn request_close(&self) {
        self.closing.set(true);
    }

    pub fn is_closing(&self) -> bool {
        self.closing.get()
    }

    /// The user wants to close the window: ask its app and those of the windows
    /// that close with it. Returns the window that stays, which the host then
    /// brings to the front. If none does, this one closes.
    pub fn ask_to_close(self: &Rc<Self>) -> Option<Rc<WindowHost>> {
        let stays = self.first_to_stay();
        if stays.is_none() {
            self.request_close();
        }
        stays
    }

    fn first_to_stay(self: &Rc<Self>) -> Option<Rc<WindowHost>> {
        if let Some(dialog) = self.dialog_over() {
            return Some(dialog);
        }
        if !self.should_close() {
            return Some(self.clone());
        }
        self.owned().iter().find_map(Self::first_to_stay)
    }

    /// A viewport in the middle of something cannot tell, so the window stays.
    fn should_close(&self) -> bool {
        if self.closing.get() {
            return true;
        }
        self.deliver();
        let answer = match self.connected.try_borrow_mut() {
            Ok(mut connected) => connected.as_mut().is_none_or(|connected| {
                guard(|| connected.viewport.app_should_close()).unwrap_or(true)
            }),
            Err(_) => false,
        };
        self.deliver();
        answer
    }

    /// Tell the app that the window closes, and drop the viewport. Returns
    /// false while that is busy, so try again later.
    pub fn shutdown(&self) -> bool {
        let Ok(mut connected) = self.connected.try_borrow_mut() else {
            return false;
        };
        if let Some(mut connected) = connected.take() {
            guard(move || {
                connected.viewport.app_on_shutdown();
                connected.viewport.drop_early_graphics();
            });
        }
        true
    }

    /// The window that this one belongs to.
    pub fn owner(&self) -> Option<Rc<WindowHost>> {
        self.owner.as_ref()?.upgrade()
    }

    /// The window at the top that this one belongs to, or itself. It stands for
    /// the app when the user starts that again.
    pub fn root(self: &Rc<Self>) -> Rc<WindowHost> {
        self.owner()
            .map_or_else(|| self.clone(), |owner| owner.root())
    }

    fn owned(&self) -> Vec<Rc<WindowHost>> {
        self.owned
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    }

    /// The dialog that takes the input of this window, or the dialog over that.
    /// The host keeps the pointer and the keyboard from this window meanwhile.
    pub fn dialog_over(&self) -> Option<Rc<WindowHost>> {
        let dialog = self.owned().into_iter().find(|window| {
            window.relation == WindowRelation::Dialog
                && !window.hidden.get()
                && !window.closing.get()
        })?;
        Some(dialog.dialog_over().unwrap_or(dialog))
    }

    /// Drop the input from before. From here on, it goes to
    /// [`take_recorded`](Self::take_recorded) instead of the viewport.
    #[cfg(any(test, feature = "renderer-test-support"))]
    pub fn record(&self) {
        self.inputs.borrow_mut().clear();
        *self.recorded.borrow_mut() = Some(Vec::new());
    }

    #[cfg(any(test, feature = "renderer-test-support"))]
    pub fn take_recorded(&self) -> Vec<WindowInput> {
        (self.recorded.borrow_mut().as_mut())
            .map(std::mem::take)
            .unwrap_or_default()
    }
}

impl Connected {
    fn dispatch(&mut self, host: &WindowHost, input: WindowInput) {
        let viewport = &mut self.viewport;
        match input {
            WindowInput::Window(event) => viewport.dispatch_app_event(&event),
            WindowInput::Pointer(event) => {
                #[cfg(feature = "renderer-perf")]
                if let Some(performance) = &mut self.performance {
                    performance.pointer(event.kind);
                }
                viewport.dispatch_app_pointer(&event);
            }
            WindowInput::PointerLeft => viewport.pointer_left_viewport(),
            WindowInput::Contact(contact) => {
                viewport.dispatch_platform_contact(contact);
            }
            WindowInput::Wheel(event) => {
                viewport.dispatch_app_wheel(&event);
            }
            WindowInput::Gesture(event) => {
                viewport.dispatch_app_gesture(&event);
            }
            WindowInput::Modifiers(modifiers) => viewport.set_modifiers(modifiers),
            WindowInput::Key { event, text } => {
                let outcome = viewport.dispatch_app_key(&event, text.as_deref());
                if !outcome.allows_default() {
                    return;
                }
                host.key_unused.set(true);
                // Shortcuts of the app come before the diagnostic key.
                if viewport.has_host_focus()
                    && event.pressed
                    && !event.is_composing
                    && !event.repeat
                    && event.key == Key::F9
                    && event.modifiers.none()
                {
                    viewport.request_retained_auto_report();
                }
            }
            WindowInput::ImeEnabled => {
                viewport.dispatch_ime_enabled_event();
                viewport.flush_platform();
            }
            WindowInput::ImeDisabled => {
                viewport.dispatch_ime_disabled_event();
                viewport.flush_platform();
            }
            WindowInput::ImePreedit(preedit) => {
                viewport.dispatch_app_ime_preedit(&preedit);
            }
            WindowInput::ImeCommit(text) => {
                viewport.dispatch_app_ime_commit(text);
            }
            WindowInput::OwnDrag(drag) => {
                host.drop_effect.set(viewport.dispatch_app_drag(drag));
            }
            WindowInput::IncomingDrag(drag) => {
                let effect = viewport.dispatch_app_incoming_drag(drag);
                host.drop_effect.set(effect);
            }
            WindowInput::MenuItem(index) => viewport.dispatch_app_menu(index),
            WindowInput::ContextMenuItem(index) => viewport.dispatch_app_context_menu(index),
            WindowInput::StandardItem(item) => viewport.dispatch_app_standard_item(item),
            WindowInput::Launch(launch) => viewport.dispatch_app_launch(&launch),
        }
    }

    fn can_attach(&self) -> bool {
        self.viewport.early_graphics_are_ready()
    }

    fn render(&mut self, host: &WindowHost) {
        if host.opening.get() {
            if !self.can_attach() {
                if !std::mem::replace(&mut self.built, true) {
                    self.viewport.render_frame();
                }
                // The first frame is still to come.
                return host.request_redraw();
            }
            host.opening.set(false);
            (self.attach)(&mut self.viewport);
        }
        let had_surface = self.viewport.has_surface();
        let result = self.render_frame(host);
        let lost_device = had_surface && !self.viewport.has_surface();
        if lost_device {
            (self.attach)(&mut self.viewport);
        }
        if lost_device || matches!(result, RenderFrameResult::NeedsRetry) {
            host.request_redraw();
        }
        self.viewport.flush_platform();
        #[cfg(feature = "renderer-perf")]
        self.after_render(host);
    }

    #[cfg(not(feature = "renderer-perf"))]
    fn render_frame(&mut self, _host: &WindowHost) -> RenderFrameResult {
        self.viewport.render_frame()
    }

    #[cfg(feature = "renderer-perf")]
    fn render_frame(&mut self, host: &WindowHost) -> RenderFrameResult {
        let Some(performance) = &mut self.performance else {
            return self.viewport.render_frame();
        };
        performance.begin_render();
        let start = crate::time::Instant::now();
        let result = self.viewport.render_frame_for_performance();
        let wall_ms = start.elapsed().as_secs_f64() * 1000.;
        let focused = Some(self.viewport.has_host_focus());
        performance.observe(&mut self.viewport, wall_ms, focused, host.occluded.get());
        result
    }

    #[cfg(feature = "renderer-perf")]
    fn after_render(&mut self, host: &WindowHost) {
        let Some(performance) = &mut self.performance else {
            return;
        };
        let requested = host.redraw.load(Ordering::Acquire);
        performance.note_redraw(requested, self.viewport.is_animating());
        if performance.complete() {
            host.request_close();
        } else if performance.continuous() {
            host.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests;
