//! The application object and the loop that drives every window.
use super::event::HostEvent;
use super::host;
use super::menu;
use super::panic;
use super::window::MacWindow;
use crate::exit::Exit;
use crate::instance::{Start, Starts};
use crate::{DockWindow, RunConfig};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSEvent, NSEventModifierFlags, NSEventType, NSResponder,
    NSRunningApplication,
};
use objc2_core_foundation::{
    CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop, CFRunLoopActivity, CFRunLoopObserver,
    CFRunLoopTimer, kCFRunLoopCommonModes,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSString, NSURL,
    NSUserDefaults,
};
use rfgui::time::Instant;
use rfgui::ui::{next_timer_deadline, run_due_timers};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

/// Practically never. The timer is rescheduled instead of created again.
const FAR_FUTURE: f64 = 1e10;

define_class!(
    // SAFETY: NSApplication may be subclassed, and there is no Drop impl.
    #[unsafe(super(NSApplication, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    struct RfguiApplication;

    impl RfguiApplication {
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            // AppKit drops the release of any key pressed together with Cmd.
            if event.r#type() == NSEventType::KeyUp
                && event.modifierFlags().contains(NSEventModifierFlags::Command)
                && let Some(window) = self.keyWindow()
            {
                window.sendEvent(event);
                return;
            }
            let _: () = unsafe { msg_send![super(self), sendEvent: event] };
        }
    }
);

struct LoopState {
    dock_window: RefCell<Option<DockWindow>>,
    starts: Starts,
    windows: RefCell<Vec<Rc<MacWindow>>>,
    timer: RefCell<Option<CFRetained<CFRunLoopTimer>>>,
    launched: Cell<bool>,
    exit: RefCell<Option<Exit>>,
}

thread_local! {
    static RESTART: Cell<bool> = const { Cell::new(false) };
}

/// Start the app again, should it quit now.
pub(super) fn set_restart(restart: bool) {
    RESTART.set(restart);
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = LoopState]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        // AppKit gives a bundled app without a menu an empty one after this.
        #[unsafe(method(applicationWillFinishLaunching:))]
        fn will_finish_launching(&self, _notification: &NSNotification) {
            let mtm = self.mtm();
            let app = NSApplication::sharedApplication(mtm);
            if app.mainMenu().is_none() {
                menu::install(&app, mtm, None);
            }
        }

        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            self.launch();
        }

        // A click on the Dock icon, or another start of the bundle. AppKit
        // itself brings back a window that is minimized.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, visible: bool) -> bool {
            if self.ivars().windows.borrow().is_empty() {
                self.open_dock_window();
            } else if !visible {
                self.show_hidden();
            }
            true
        }

        // Files and URLs that the bundle says it can open.
        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            let mut start = Start {
                working_dir: std::env::current_dir().unwrap_or_default(),
                ..Default::default()
            };
            for url in urls {
                if let Some(path) = url.isFileURL().then(|| url.to_file_path()).flatten() {
                    start.files.push(path);
                } else if let Some(url) = url.absoluteString() {
                    start.args.push(url.to_string().into());
                }
            }
            self.ivars().starts.lock().unwrap().push(start);
            wake();
        }

        // Cmd+Q and logging out ask every window before any of them closes.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            let windows = self.ivars().windows.borrow().clone();
            match windows.iter().find(|open| !open.queue().should_close()) {
                Some(stays) => {
                    set_restart(false);
                    stays.bring_forward();
                    NSApplicationTerminateReply::TerminateCancel
                }
                None => NSApplicationTerminateReply::TerminateNow,
            }
        }

        // It ends the process without returning from `run`.
        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            self.shutdown();
            self.finish();
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn supports_secure_restorable_state(&self, _app: &NSApplication) -> bool {
            true
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker, config: RunConfig, starts: Starts, exit: Exit) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(LoopState {
            dock_window: RefCell::new(config.stay_in_dock),
            starts,
            windows: RefCell::default(),
            timer: RefCell::default(),
            launched: Cell::new(false),
            exit: RefCell::new(Some(exit)),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn launch(&self) {
        let mtm = self.mtm();
        let app = NSApplication::sharedApplication(mtm);
        // A bundle chooses its own policy through LSUIElement.
        if NSRunningApplication::currentApplication()
            .bundleIdentifier()
            .is_none()
        {
            app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        }
        activate(&app);
        self.ivars().launched.set(true);
        self.open_requested();
        wake();
    }

    fn open_requested(&self) {
        for window in host::open_requested(self.mtm()) {
            self.ivars().windows.borrow_mut().push(window.clone());
            window.show();
        }
    }

    /// Otherwise the user could not get back to an app that hid its windows.
    fn show_hidden(&self) {
        let windows = self.ivars().windows.borrow().clone();
        if !windows.iter().any(|open| open.native().isMiniaturized())
            && let Some(front) = self.front_window()
        {
            front.bring_forward();
        }
    }

    fn open_dock_window(&self) {
        let window = (self.ivars().dock_window.borrow_mut().as_mut())
            .and_then(|window| panic::guard(|| window()));
        if let Some((app, config)) = window {
            host::request_open(app, config, None);
            wake();
        }
    }

    /// Tell the window in front what the user started the app with.
    fn deliver_starts(&self) {
        let state = self.ivars();
        if state.starts.lock().unwrap().is_empty() {
            return;
        }
        let Some(front) = self.front_window() else {
            // The starts wait for the window.
            if !host::has_requests() {
                self.open_dock_window();
            }
            return;
        };
        let starts = std::mem::take(&mut *state.starts.lock().unwrap());
        activate(&NSApplication::sharedApplication(self.mtm()));
        front.bring_forward();
        for start in starts {
            front.queue().push(HostEvent::Launched(start));
        }
    }

    /// The front one of those that belong to no other.
    fn front_window(&self) -> Option<Rc<MacWindow>> {
        let windows = self.ivars().windows.borrow();
        let order = NSApplication::sharedApplication(self.mtm()).orderedWindows();
        let mut front = (order.iter())
            .find_map(|native| windows.iter().find(|window| *window.native() == *native))
            .or(windows.first())?
            .clone();
        while let Some(owner) = front.owner() {
            front = owner;
        }
        Some(front)
    }

    /// Runs each time the loop is about to sleep, including while AppKit
    /// tracks a window resize or an open menu.
    fn before_waiting(&self) {
        let state = self.ivars();
        if !state.launched.get() {
            return;
        }
        panic::guard(|| run_due_timers(Instant::now()));
        self.deliver_starts();
        let windows = state.windows.borrow().clone();
        for window in &windows {
            window.queue().flush();
            window.queue().render_if_needed();
        }
        // Before the check for the last window, which may have asked for another.
        self.open_requested();
        let windows = state.windows.borrow().clone();
        // A window comes after its owner, so that this reaches all below it.
        for window in &windows {
            if window
                .owner()
                .is_some_and(|owner| owner.queue().is_closing())
            {
                window.queue().request_close();
            }
        }
        for window in windows.iter().rev() {
            if window.queue().is_closing() && window.queue().shutdown() {
                state
                    .windows
                    .borrow_mut()
                    .retain(|open| !Rc::ptr_eq(open, window));
                window.close();
            }
        }
        let over = state.windows.borrow().is_empty()
            && state.dock_window.borrow().is_none()
            && !host::has_requests();
        if panic::pending() || over {
            stop(&NSApplication::sharedApplication(self.mtm()));
            return;
        }
        if let Some(timer) = &*state.timer.borrow() {
            let delay = next_timer_deadline().map_or(FAR_FUTURE, |deadline| {
                deadline
                    .saturating_duration_since(Instant::now())
                    .as_secs_f64()
            });
            timer.set_next_fire_date(CFAbsoluteTimeGetCurrent() + delay);
        }
        // A frame can ask for the next one, as animations do.
        if host::has_requests() || windows.iter().any(|window| window.queue().needs_frame()) {
            wake();
        }
    }

    fn shutdown(&self) {
        for window in self.ivars().windows.take() {
            window.queue().shutdown();
        }
    }

    fn finish(&self) {
        if let Some(exit) = self.ivars().exit.take() {
            panic::guard(|| exit.finish(RESTART.get()));
        }
    }
}

pub(super) fn activate(app: &NSApplication) {
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
}

/// Any thread may call this.
pub(super) fn wake() {
    if let Some(main) = CFRunLoop::main() {
        main.wake_up();
    }
}

fn stop(app: &NSApplication) {
    app.stop(None);
    // `stop` only takes effect after another event.
    if let Some(event) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::ApplicationDefined,
        NSPoint::ZERO,
        NSEventModifierFlags::empty(),
        0.,
        0,
        None,
        0,
        0,
        0,
    ) {
        app.postEvent_atStart(&event, true);
    }
}

unsafe extern "C-unwind" fn observe(
    _observer: *mut CFRunLoopObserver,
    _activity: CFRunLoopActivity,
    info: *mut c_void,
) {
    // SAFETY: `run` keeps the delegate alive until the observer is gone.
    let delegate = unsafe { &*info.cast::<AppDelegate>() };
    autoreleasepool(|_| delegate.before_waiting());
}

unsafe extern "C-unwind" fn timer_fired(_timer: *mut CFRunLoopTimer, _info: *mut c_void) {
    // Waking up is enough. Due timers run before the loop sleeps again.
}

/// Run until every window has closed. Must be called on the main thread.
pub(super) fn run(config: RunConfig, starts: Starts, exit: Exit) {
    let mtm = MainThreadMarker::new().expect("AppKit only runs on the main thread");
    // AppKit would open arguments as files. They are among the starts already.
    let (key, value) = ("NSTreatUnknownArgumentsAsOpen", "NO");
    let defaults = NSDictionary::from_slices(
        &[&*NSString::from_str(key)],
        &[NSString::from_str(value).as_ref()],
    );
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
    // Creates the shared application as our subclass.
    let app: Retained<NSApplication> =
        unsafe { msg_send![RfguiApplication::class(), sharedApplication] };
    let delegate = AppDelegate::new(mtm, config, starts, exit);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    let main = CFRunLoop::main().expect("the main thread has a run loop");
    let modes = unsafe { kCFRunLoopCommonModes };
    let mut context = objc2_core_foundation::CFRunLoopObserverContext {
        version: 0,
        info: Retained::as_ptr(&delegate).cast_mut().cast(),
        retain: None,
        release: None,
        copyDescription: None,
    };
    let observer = unsafe {
        CFRunLoopObserver::new(
            None,
            CFRunLoopActivity::BeforeWaiting.0,
            true,
            // After every other observer, so that their events count.
            isize::MAX,
            Some(observe),
            &mut context,
        )
    }
    .expect("failed to create the run loop observer");
    let timer = unsafe {
        CFRunLoopTimer::new(
            None,
            CFAbsoluteTimeGetCurrent() + FAR_FUTURE,
            FAR_FUTURE,
            0,
            0,
            Some(timer_fired),
            std::ptr::null_mut(),
        )
    }
    .expect("failed to create the run loop timer");
    main.add_observer(Some(&observer), modes);
    main.add_timer(Some(&timer), modes);
    *delegate.ivars().timer.borrow_mut() = Some(timer.clone());

    app.run();

    observer.invalidate();
    timer.invalidate();
    delegate.shutdown();
    delegate.finish();
    app.setDelegate(None);
    panic::resume();
}
