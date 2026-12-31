//! One native window with its delegate and content view.
use super::app::activate;
use super::appearance;
use super::config::{TrafficLights, WindowConfigMacOS};
use super::menu;
use super::native;
use super::screens::{self, primary_height};
use super::view::RfguiView;
use dispatch2::MainThreadBound;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDidChangeScreenParametersNotification, NSFloatingWindowLevel,
    NSNormalWindowLevel, NSScreenColorSpaceDidChangeNotification,
    NSSystemColorsDidChangeNotification, NSWindow, NSWindowDelegate, NSWindowOcclusionState,
    NSWindowStyleMask, NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString, NSUserDefaults,
};
use raw_window_handle::{
    AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle,
    RawWindowHandle, WindowHandle,
};
use rfgui::app::{AppEvent, WindowMode, WindowRelation};
use rfgui::host::WindowHost;
use rfgui::platform::{Screen, WindowCommand};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

pub(super) struct DelegateState {
    host: Rc<WindowHost>,
    view: Retained<RfguiView>,
    position: Cell<Option<(i32, i32)>>,
    screen: RefCell<Option<Screen>>,
    fullscreen: Cell<Fullscreen>,
    mode: Cell<WindowMode>,
    traffic_lights: TrafficLights,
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
            let stays = self.ivars().host.ask_to_close();
            if let Some(stays) = stays.and_then(|host| native::find(self.mtm(), &host)) {
                native::show(&stays, true);
            }
            // The loop shuts the host down before it closes the window.
            false
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, _notification: &NSNotification) {
            self.place_buttons();
            menu::show(&self.ivars().view);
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

        #[unsafe(method(windowDidChangeScreen:))]
        fn did_change_screen(&self, _notification: &NSNotification) {
            self.report_screen();
        }

        #[unsafe(method(windowDidResize:))]
        fn did_resize(&self, _notification: &NSNotification) {
            self.place_buttons();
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
            self.ivars().host.push(AppEvent::Occluded(!visible));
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
            self.place_buttons();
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
            self.report_screen();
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
                );
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &this,
                sel!(displayOptionsDidChange:),
                Some(NSSystemColorsDidChangeNotification),
                None,
            );
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &this,
                sel!(displayOptionsDidChange:),
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
            );
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &this,
                sel!(displayOptionsDidChange:),
                Some(NSScreenColorSpaceDidChangeNotification),
                None,
            );
        };
        this
    }

    fn window(&self) -> Option<Retained<NSWindow>> {
        self.ivars().view.window()
    }

    fn place_buttons(&self) {
        if let Some(window) = self.window() {
            appearance::place_buttons(&window, self.ivars().traffic_lights);
        }
    }

    fn report_position(&self) {
        let Some(window) = self.window() else { return };
        let Some(height) = primary_height(self.mtm()) else {
            return;
        };
        let frame = window.frame();
        let top = height - frame.origin.y - frame.size.height;
        let position = (frame.origin.x.round() as i32, top.round() as i32);
        if self.ivars().position.replace(Some(position)) != Some(position) {
            self.ivars().host.push(AppEvent::Moved {
                x: position.0,
                y: position.1,
            });
        }
    }

    fn report_screen(&self) {
        // A window that is nowhere keeps the one it had.
        let index =
            (self.window()).and_then(|window| screens::index_of_window(&window, self.mtm()));
        let Some(index) = index else { return };
        let info = self.ivars().view.info();
        let Some(screen) = info.screens.get(index) else {
            return;
        };
        if self.ivars().screen.borrow().as_ref() != Some(screen) {
            self.ivars().screen.replace(Some(screen.clone()));
            self.ivars()
                .host
                .push(AppEvent::ScreenChanged(screen.clone()));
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
            self.ivars().host.push(AppEvent::WindowModeChanged(mode));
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
    host: Rc<WindowHost>,
    mode: WindowMode,
}

fn size((width, height): (u32, u32)) -> NSSize {
    NSSize::new(width.into(), height.into())
}

fn style(config: &WindowConfigMacOS) -> NSWindowStyleMask {
    let mut style = NSWindowStyleMask::Borderless;
    if config.app.decorations {
        style |= NSWindowStyleMask::Titled | NSWindowStyleMask::Closable;
    }
    if config.app.relation == WindowRelation::Independent {
        style |= NSWindowStyleMask::Miniaturizable;
    }
    if config.app.resizable {
        style |= NSWindowStyleMask::Resizable;
    }
    if config.content_under_titlebar {
        style |= NSWindowStyleMask::FullSizeContentView;
    }
    if config.panel {
        style |= NSWindowStyleMask::NonactivatingPanel;
        if config.app.decorations {
            style |= NSWindowStyleMask::UtilityWindow;
        }
    }
    style
}

impl MacWindow {
    /// The window stays hidden until `show`, so its first frame can be ready.
    /// It opens next to `opener`, or over it if it belongs to it.
    pub(super) fn new(
        mtm: MainThreadMarker,
        config: &WindowConfigMacOS,
        opener: Option<&Rc<MacWindow>>,
    ) -> Self {
        let app = &config.app;
        let frame = NSRect::new(NSPoint::ZERO, size(app.initial_size));
        let host = WindowHost::new(app.relation, opener.map(|opener| opener.host()));
        let window = native::create(mtm, frame, style(config), config.panel, host.clone());
        // `Retained` owns the window. AppKit must not release it as well.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str(&app.title));
        set_size_limits(&window, app.min_size, app.max_size);
        if app.always_on_top {
            window.setLevel(NSFloatingWindowLevel);
        }

        let view = RfguiView::new(mtm, host.clone(), frame);
        match config.vibrancy {
            Some(vibrancy) => {
                let blur = appearance::blurred(mtm, frame, vibrancy, &view);
                window.setContentView(Some(&blur));
            }
            None => window.setContentView(Some(&view)),
        }
        window.setInitialFirstResponder(Some(&view));
        window.makeFirstResponder(Some(&view));
        appearance::apply(&window, config);
        place(&window, app.position, opener, host.owner().is_some());
        let delegate = Delegate::new(
            mtm,
            DelegateState {
                host: host.clone(),
                view: view.clone(),
                position: Cell::new(None),
                screen: RefCell::default(),
                fullscreen: Cell::default(),
                mode: Cell::default(),
                traffic_lights: config.traffic_lights,
            },
        );
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        delegate.report_screen();
        Self {
            window,
            view,
            delegate,
            host,
            mode: app.mode,
        }
    }

    pub(super) fn host(&self) -> &Rc<WindowHost> {
        &self.host
    }

    pub(super) fn view(&self) -> &RfguiView {
        &self.view
    }

    /// The one that the app knows the window to be on.
    pub(super) fn screen(&self) -> Option<Screen> {
        self.delegate.ivars().screen.borrow().clone()
    }

    pub(super) fn native(&self) -> &NSWindow {
        &self.window
    }

    pub(super) fn show(&self) {
        self.host.request_redraw();
        native::join(&self.window);
        match self.mode {
            WindowMode::Minimized => return self.window.miniaturize(None::<&AnyObject>),
            WindowMode::Maximized => self.apply(WindowCommand::Maximize),
            _ => {}
        }
        self.window.makeKeyAndOrderFront(None);
        if self.mode == WindowMode::Fullscreen {
            self.delegate.set_fullscreen(true);
        }
    }

    /// Show the window, because its app has something to ask or wants it.
    pub(super) fn bring_forward(&self) {
        native::show(&self.window, true);
    }

    pub(super) fn close(&self) {
        // Closing sends more delegate calls, and the host is gone by now.
        self.window.setDelegate(None);
        let was_key = self.window.isKeyWindow();
        menu::forget(&self.view);
        let owner = native::leave(&self.window);
        self.window.close();
        if let Some(owner) = owner.filter(|_| was_key) {
            owner.makeKeyAndOrderFront(None);
        }
    }

    pub(super) fn set_shadow(&self, visible: bool) {
        self.window.setHasShadow(visible);
    }

    /// What the user chose in the settings of the system.
    fn title_bar_double_click(&self) {
        let action = NSUserDefaults::standardUserDefaults()
            .stringForKey(&NSString::from_str("AppleActionOnDoubleClick"))
            .map(|action| action.to_string());
        match action.as_deref() {
            Some("None") => {}
            Some("Minimize") => self.window.miniaturize(None::<&AnyObject>),
            _ => self.window.zoom(None),
        }
    }

    pub(super) fn apply(&self, command: WindowCommand) {
        let window = &self.window;
        match command {
            WindowCommand::Close => self.host.request_close(),
            // Both ask the app, which is still busy with this event.
            WindowCommand::RequestClose => later(window, sel!(performClose:)),
            WindowCommand::Quit | WindowCommand::Restart => {
                super::app::set_restart(command == WindowCommand::Restart);
                let app = NSApplication::sharedApplication(window.mtm());
                later(&app, sel!(terminate:));
            }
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
            WindowCommand::SetTitle(title) => {
                window.setTitle(&NSString::from_str(&title));
                self.delegate.place_buttons();
            }
            WindowCommand::SetSize(..) | WindowCommand::SetPosition(..) | WindowCommand::Center
                if window.styleMask().contains(NSWindowStyleMask::FullScreen) => {}
            WindowCommand::SetSize(width, height) => {
                // AppKit itself would keep the bottom left corner in place.
                let content = NSRect::new(NSPoint::ZERO, size((width, height)));
                let size = window.frameRectForContentRect(content).size;
                let before = window.frame();
                let top = before.origin.y + before.size.height;
                let corner = NSPoint::new(before.origin.x, top - size.height);
                window.setFrame_display(NSRect::new(corner, size), true);
            }
            WindowCommand::SetSizeLimits { min, max } => set_size_limits(window, min, max),
            WindowCommand::SetResizable(resizable) => {
                let mut style = window.styleMask();
                style.set(NSWindowStyleMask::Resizable, resizable);
                window.setStyleMask(style);
                self.delegate.place_buttons();
            }
            WindowCommand::SetPosition(x, y) => move_to(window, (x, y)),
            WindowCommand::Center => window.center(),
            WindowCommand::BringToFront => {
                activate(&NSApplication::sharedApplication(window.mtm()));
                self.bring_forward();
            }
            WindowCommand::SetVisible(true) => native::show(window, false),
            WindowCommand::SetVisible(false) => native::hide(window),
            WindowCommand::SetAlwaysOnTop(above) => window.setLevel(if above {
                NSFloatingWindowLevel
            } else {
                NSNormalWindowLevel
            }),
            WindowCommand::StartMove => {
                if let Some(press) = self.view.take_press() {
                    window.performWindowDragWithEvent(&press);
                }
            }
            WindowCommand::TitleBarDoubleClick => self.title_bar_double_click(),
            // One that this host does not know yet.
            _ => {}
        }
    }

    pub(super) fn surface(&self) -> WindowSurface {
        WindowSurface {
            view: NonNull::from(&*self.view).cast(),
            _owner: MainThreadBound::new(self.view.clone(), self.view.mtm()),
        }
    }
}

/// Call the method once AppKit is back in its loop.
fn later(object: &NSObject, method: Sel) {
    let _: () = unsafe {
        msg_send![
            object,
            performSelector: method,
            withObject: None::<&AnyObject>,
            afterDelay: 0f64,
        ]
    };
}

fn set_size_limits(window: &NSWindow, min: Option<(u32, u32)>, max: Option<(u32, u32)>) {
    window.setContentMinSize(min.map_or(NSSize::ZERO, size));
    window.setContentMaxSize(max.map_or(NSSize::new(f64::MAX, f64::MAX), size));
}

fn move_to(window: &NSWindow, (x, y): (i32, i32)) {
    if let Some(height) = primary_height(window.mtm()) {
        window.setFrameTopLeftPoint(NSPoint::new(x.into(), height - f64::from(y)));
    }
}

fn place(
    window: &NSWindow,
    position: Option<(i32, i32)>,
    opener: Option<&Rc<MacWindow>>,
    over: bool,
) {
    if let Some(position) = position {
        return move_to(window, position);
    }
    let Some(opener) = opener else {
        return window.center();
    };
    let (own, other) = (window.frame().size, opener.window.frame());
    let top = other.origin.y + other.size.height;
    window.setFrameTopLeftPoint(if over {
        NSPoint::new(
            other.origin.x + (other.size.width - own.width) / 2.,
            top - (other.size.height - own.height) / 2.,
        )
    } else {
        // Below the title bar of the other, as documents open.
        NSPoint::new(other.origin.x + 22., top - 22.)
    });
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
