//! The application object and the loop that drives every window.
use super::menu;
use super::panic;
use super::window::MacWindow;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSEvent,
    NSEventModifierFlags, NSEventType, NSResponder, NSRunningApplication,
};
use objc2_core_foundation::{
    CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop, CFRunLoopActivity, CFRunLoopObserver,
    CFRunLoopTimer, kCFRunLoopCommonModes,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint};
use rfgui::time::Instant;
use rfgui::ui::{next_timer_deadline, run_due_timers};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

/// Creates and connects the windows once AppKit has finished launching.
type Open = Box<dyn FnOnce(MainThreadMarker) -> Vec<Rc<MacWindow>>>;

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
    open: Cell<Option<Open>>,
    windows: RefCell<Vec<Rc<MacWindow>>>,
    timer: RefCell<Option<CFRetained<CFRunLoopTimer>>>,
    launched: Cell<bool>,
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
                menu::install(&app, mtm);
            }
        }

        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            self.launch();
        }

        // Cmd+Q and logging out end the process without returning from `run`.
        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            self.shutdown();
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn supports_secure_restorable_state(&self, _app: &NSApplication) -> bool {
            true
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker, open: Open) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(LoopState {
            open: Cell::new(Some(open)),
            windows: RefCell::default(),
            timer: RefCell::default(),
            launched: Cell::new(false),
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
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        if let Some(open) = self.ivars().open.take()
            && let Some(windows) = panic::guard(|| open(mtm))
        {
            for window in &windows {
                window.show();
            }
            *self.ivars().windows.borrow_mut() = windows;
        }
        self.ivars().launched.set(true);
        wake();
    }

    /// Runs each time the loop is about to sleep, including while AppKit
    /// tracks a window resize or an open menu.
    fn before_waiting(&self) {
        let state = self.ivars();
        if !state.launched.get() {
            return;
        }
        panic::guard(|| run_due_timers(Instant::now()));
        let windows = state.windows.borrow().clone();
        for window in &windows {
            window.queue().flush();
            window.queue().render_if_needed();
        }
        for window in &windows {
            if window.queue().is_closing() && window.queue().shutdown() {
                state
                    .windows
                    .borrow_mut()
                    .retain(|open| !Rc::ptr_eq(open, window));
                window.close();
            }
        }
        if panic::pending() || state.windows.borrow().is_empty() {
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
        if windows.iter().any(|window| window.queue().needs_frame()) {
            wake();
        }
    }

    fn shutdown(&self) {
        for window in self.ivars().windows.take() {
            window.queue().shutdown();
        }
    }
}

fn wake() {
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
pub(super) fn run(open: Open) {
    let mtm = MainThreadMarker::new().expect("AppKit only runs on the main thread");
    // Creates the shared application as our subclass.
    let app: Retained<NSApplication> =
        unsafe { msg_send![RfguiApplication::class(), sharedApplication] };
    let delegate = AppDelegate::new(mtm, open);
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
    app.setDelegate(None);
    panic::resume();
}
