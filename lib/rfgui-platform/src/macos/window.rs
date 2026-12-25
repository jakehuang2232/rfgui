//! One native window with its delegate and content view.
use super::event::HostEvent;
use super::queue::{EventQueue, WindowHost};
use super::view::RfguiView;
use crate::AppConfig;
use dispatch2::MainThreadBound;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSScreen, NSWindow, NSWindowDelegate, NSWindowOcclusionState,
    NSWindowStyleMask, NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};
use raw_window_handle::{
    AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle,
    RawWindowHandle, WindowHandle,
};
use rfgui::app::WindowMode;
use rfgui::platform::WindowCommand;
use std::cell::Cell;
use std::ptr::NonNull;
use std::rc::Rc;

pub(super) struct DelegateState {
    queue: Rc<EventQueue>,
    view: Retained<RfguiView>,
    position: Cell<Option<(i32, i32)>>,
    fullscreen: Cell<Fullscreen>,
    mode: Cell<WindowMode>,
}

/// AppKit ignores a toggle during the transition animation, so remember the
/// last request and apply it afterwards.
#[derive(Clone, Copy, Default)]
struct Fullscreen {
    changing: bool,
    wanted: Option<bool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateState]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _window: &NSWindow) -> bool {
            // The loop shuts the host down before it closes the window.
            self.ivars().queue.request_close();
            false
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, _notification: &NSNotification) {
            self.ivars().view.focus_changed(true);
        }

        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _notification: &NSNotification) {
            self.ivars().view.focus_changed(false);
        }

        #[unsafe(method(windowDidMove:))]
        fn did_move(&self, _notification: &NSNotification) {
            self.report_position();
            self.report_mode();
        }

        #[unsafe(method(windowDidResize:))]
        fn did_resize(&self, _notification: &NSNotification) {
            // Dragging the top or left edge also moves the window.
            self.report_position();
            self.report_mode();
        }

        #[unsafe(method(windowDidMiniaturize:))]
        fn did_miniaturize(&self, _notification: &NSNotification) {
            self.report_mode();
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn did_deminiaturize(&self, _notification: &NSNotification) {
            self.report_mode();
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn did_change_occlusion(&self, _notification: &NSNotification) {
            let Some(window) = self.window() else { return };
            let visible = window
                .occlusionState()
                .contains(NSWindowOcclusionState::Visible);
            self.ivars().queue.push(HostEvent::Occluded(!visible));
        }

        #[unsafe(method(windowWillEnterFullScreen:))]
        fn will_enter_fullscreen(&self, _notification: &NSNotification) {
            self.fullscreen_changing(true);
        }

        #[unsafe(method(windowWillExitFullScreen:))]
        fn will_exit_fullscreen(&self, _notification: &NSNotification) {
            self.fullscreen_changing(true);
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn did_enter_fullscreen(&self, _notification: &NSNotification) {
            self.fullscreen_changing(false);
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn did_exit_fullscreen(&self, _notification: &NSNotification) {
            self.fullscreen_changing(false);
        }

        #[unsafe(method(windowDidFailToEnterFullScreen:))]
        fn did_fail_to_enter_fullscreen(&self, _window: &NSWindow) {
            self.fullscreen_failed();
        }

        #[unsafe(method(windowDidFailToExitFullScreen:))]
        fn did_fail_to_exit_fullscreen(&self, _window: &NSWindow) {
            self.fullscreen_failed();
        }
    }

    impl Delegate {
        #[unsafe(method(displayOptionsDidChange:))]
        fn display_options_did_change(&self, _notification: &NSNotification) {
            self.ivars().view.update_info();
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, state: DelegateState) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(state);
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // The center forgets an observer that is gone.
        unsafe {
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .addObserver_selector_name_object(
                    &this,
                    sel!(displayOptionsDidChange:),
                    Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                    None,
                )
        };
        this
    }

    fn window(&self) -> Option<Retained<NSWindow>> {
        self.ivars().view.window()
    }

    fn report_position(&self) {
        let Some(window) = self.window() else { return };
        // The first screen owns the global origin, at its bottom left corner.
        let Some(primary) = NSScreen::screens(self.mtm()).firstObject() else {
            return;
        };
        let frame = window.frame();
        let top = primary.frame().size.height - frame.origin.y - frame.size.height;
        let scale = window.backingScaleFactor();
        let position = (
            (frame.origin.x * scale).round() as i32,
            (top * scale).round() as i32,
        );
        if self.ivars().position.replace(Some(position)) != Some(position) {
            self.ivars().queue.push(HostEvent::Moved {
                x: position.0,
                y: position.1,
            });
        }
    }

    fn report_mode(&self) {
        // On its way into or out of fullscreen a window is neither.
        if self.ivars().fullscreen.get().changing {
            return;
        }
        let Some(window) = self.window() else { return };
        let mode = if window.isMiniaturized() {
            WindowMode::Minimized
        } else if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
            WindowMode::Fullscreen
        } else if window.isZoomed() {
            WindowMode::Maximized
        } else {
            WindowMode::Normal
        };
        if self.ivars().mode.replace(mode) != mode {
            self.ivars().queue.push(HostEvent::ModeChanged(mode));
        }
    }

    fn set_fullscreen(&self, enable: bool) {
        let state = &self.ivars().fullscreen;
        let Some(window) = self.window() else { return };
        if state.get().changing {
            state.set(Fullscreen {
                changing: true,
                wanted: Some(enable),
            });
        } else if window.styleMask().contains(NSWindowStyleMask::FullScreen) != enable {
            window.toggleFullScreen(None);
        }
    }

    fn fullscreen_changing(&self, changing: bool) {
        let state = &self.ivars().fullscreen;
        let wanted = state.get().wanted;
        state.set(Fullscreen {
            changing,
            wanted: wanted.filter(|_| changing),
        });
        if let Some(enable) = wanted.filter(|_| !changing) {
            self.set_fullscreen(enable);
        }
        self.report_mode();
    }

    fn fullscreen_failed(&self) {
        // Do not retry, because the same failure could repeat forever.
        self.ivars().fullscreen.set(Fullscreen::default());
        self.report_mode();
    }
}

pub(super) struct MacWindow {
    window: Retained<NSWindow>,
    view: Retained<RfguiView>,
    delegate: Retained<Delegate>,
    queue: Rc<EventQueue>,
}

impl MacWindow {
    /// The window stays hidden until `show`, so its first frame can be ready.
    pub(super) fn new(mtm: MainThreadMarker, config: &AppConfig) -> Self {
        let size = NSSize::new(config.initial_size.0.into(), config.initial_size.1.into());
        let frame = NSRect::new(NSPoint::ZERO, size);
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // `Retained` owns the window. AppKit must not release it as well.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str(&config.title));
        if config.transparent {
            window.setOpaque(false);
            window.setBackgroundColor(Some(&NSColor::clearColor()));
            window.setHasShadow(false);
        }
        window.center();

        let queue = Rc::new(EventQueue::default());
        let view = RfguiView::new(mtm, queue.clone(), frame);
        window.setContentView(Some(&view));
        window.setInitialFirstResponder(Some(&view));
        window.makeFirstResponder(Some(&view));
        let delegate = Delegate::new(
            mtm,
            DelegateState {
                queue: queue.clone(),
                view: view.clone(),
                position: Cell::new(None),
                fullscreen: Cell::default(),
                mode: Cell::default(),
            },
        );
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        Self {
            window,
            view,
            delegate,
            queue,
        }
    }

    pub(super) fn queue(&self) -> &EventQueue {
        &self.queue
    }

    pub(super) fn view(&self) -> &RfguiView {
        &self.view
    }

    pub(super) fn connect(&self, host: Box<dyn WindowHost>) {
        self.queue.connect(host);
    }

    pub(super) fn show(&self) {
        self.queue.request_redraw();
        self.window.makeKeyAndOrderFront(None);
    }

    pub(super) fn close(&self) {
        // Closing sends more delegate calls, and the host is gone by now.
        self.window.setDelegate(None);
        self.window.close();
    }

    pub(super) fn set_shadow(&self, visible: bool) {
        self.window.setHasShadow(visible);
    }

    pub(super) fn apply(&self, command: WindowCommand) {
        let window = &self.window;
        match command {
            WindowCommand::Close => self.queue.request_close(),
            WindowCommand::Minimize => window.miniaturize(None::<&AnyObject>),
            WindowCommand::Maximize => {
                if !window.isZoomed() {
                    window.zoom(None);
                }
            }
            WindowCommand::Restore => {
                if window.isMiniaturized() {
                    window.deminiaturize(None);
                }
                if window.isZoomed() {
                    window.zoom(None);
                }
            }
            WindowCommand::SetFullscreen(enable) => self.delegate.set_fullscreen(enable),
            WindowCommand::SetTitle(title) => window.setTitle(&NSString::from_str(&title)),
        }
    }

    pub(super) fn surface(&self) -> WindowSurface {
        WindowSurface {
            view: NonNull::from(&*self.view).cast(),
            _owner: MainThreadBound::new(self.view.clone(), self.view.mtm()),
        }
    }
}

/// The view as a render target. The engine may drop it on any thread.
pub(super) struct WindowSurface {
    view: NonNull<std::ffi::c_void>,
    _owner: MainThreadBound<Retained<RfguiView>>,
}

// SAFETY: `view` is only handed out as a raw handle. `_owner` keeps the object
// alive and releases it on the main thread.
unsafe impl Send for WindowSurface {}
unsafe impl Sync for WindowSurface {}

impl HasWindowHandle for WindowSurface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::AppKit(AppKitWindowHandle::new(self.view));
        // SAFETY: the view lives as long as `self`.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for WindowSurface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}
