//! The window classes. They let a window without a title bar take the
//! keyboard, and keep input from one that a dialog is open for.
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBeep, NSEvent, NSEventType, NSMenuItem, NSPanel,
    NSResponder, NSWindow, NSWindowDelegate, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSObject, NSRect};
use rfgui::host::WindowHost;
use std::rc::Rc;

macro_rules! window_class {
    ($name:ident: $($super:ty),+) => {
        define_class!(
            // SAFETY: the superclass may be subclassed, and there is no Drop.
            #[unsafe(super($($super),+))]
            #[thread_kind = MainThreadOnly]
            #[ivars = Rc<WindowHost>]
            struct $name;

            impl $name {
                #[unsafe(method(canBecomeKeyWindow))]
                fn can_become_key(&self) -> bool {
                    self.ivars().dialog_over().is_none()
                }

                #[unsafe(method(canBecomeMainWindow))]
                fn can_become_main(&self) -> bool {
                    self.parentWindow().is_none() && !self.isFloatingPanel()
                }

                // AppKit only does these for a window with the button.
                #[unsafe(method(performClose:))]
                fn perform_close(&self, sender: Option<&AnyObject>) {
                    if self.styleMask().contains(NSWindowStyleMask::Closable) {
                        let _: () = unsafe { msg_send![super(self), performClose: sender] };
                    } else if let Some(delegate) = self.delegate() {
                        delegate.windowShouldClose(self);
                    }
                }

                #[unsafe(method(performMiniaturize:))]
                fn perform_miniaturize(&self, sender: Option<&AnyObject>) {
                    if self.styleMask().contains(NSWindowStyleMask::Titled) {
                        let _: () = unsafe { msg_send![super(self), performMiniaturize: sender] };
                    } else {
                        self.miniaturize(sender);
                    }
                }

                #[unsafe(method(performZoom:))]
                fn perform_zoom(&self, sender: Option<&AnyObject>) {
                    if self.styleMask().contains(NSWindowStyleMask::Titled) {
                        let _: () = unsafe { msg_send![super(self), performZoom: sender] };
                    } else {
                        self.zoom(sender);
                    }
                }

                #[unsafe(method(validateMenuItem:))]
                fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
                    let style = self.styleMask();
                    match item.action() {
                        _ if self.ivars().dialog_over().is_some() => false,
                        Some(action) if action == sel!(performClose:) => true,
                        Some(action) if action == sel!(performMiniaturize:) => {
                            style.contains(NSWindowStyleMask::Miniaturizable)
                        }
                        Some(action) if action == sel!(performZoom:) => {
                            style.contains(NSWindowStyleMask::Resizable)
                        }
                        _ => unsafe { msg_send![super(self), validateMenuItem: item] },
                    }
                }

                #[unsafe(method(sendEvent:))]
                fn send_event(&self, event: &NSEvent) {
                    if !keep_from(self, event) {
                        let _: () = unsafe { msg_send![super(self), sendEvent: event] };
                    }
                }
            }
        );
    };
}

window_class!(RfguiWindow: NSWindow, NSResponder, NSObject);
window_class!(RfguiPanel: NSPanel, NSWindow, NSResponder, NSObject);

pub(super) fn create(
    mtm: MainThreadMarker,
    frame: NSRect,
    style: NSWindowStyleMask,
    panel: bool,
    host: Rc<WindowHost>,
) -> Retained<NSWindow> {
    macro_rules! create {
        ($class:ident) => {{
            let this = $class::alloc(mtm).set_ivars(host);
            unsafe {
                msg_send![
                    super(this),
                    initWithContentRect: frame,
                    styleMask: style,
                    backing: NSBackingStoreType::Buffered,
                    defer: false,
                ]
            }
        }};
    }
    if panel {
        let panel: Retained<RfguiPanel> = create!(RfguiPanel);
        Retained::into_super(Retained::into_super(panel))
    } else {
        let window: Retained<RfguiWindow> = create!(RfguiWindow);
        Retained::into_super(window)
    }
}

/// `None` for a window of the system, such as the list of an input method.
fn host(window: &NSWindow) -> Option<&Rc<WindowHost>> {
    let object: &AnyObject = window.as_ref();
    if let Some(window) = object.downcast_ref::<RfguiWindow>() {
        Some(window.ivars())
    } else {
        (object.downcast_ref::<RfguiPanel>()).map(|panel| panel.ivars())
    }
}

pub(super) fn find(mtm: MainThreadMarker, wanted: &Rc<WindowHost>) -> Option<Retained<NSWindow>> {
    let windows = NSApplication::sharedApplication(mtm).windows();
    windows
        .iter()
        .find(|window| host(window).is_some_and(|host| Rc::ptr_eq(host, wanted)))
}

fn owner(window: &NSWindow) -> Option<Retained<NSWindow>> {
    find(window.mtm(), &host(window)?.owner()?)
}

/// AppKit then keeps the window above its owner, if it has one.
pub(super) fn join(window: &NSWindow) {
    if let Some(owner) = owner(window) {
        // SAFETY: both windows outlive the link, which `leave` removes.
        unsafe { owner.addChildWindow_ordered(window, NSWindowOrderingMode::Above) };
    }
}

/// Before the window closes. Returns its owner.
pub(super) fn leave(window: &NSWindow) -> Option<Retained<NSWindow>> {
    let owner = owner(window)?;
    owner.removeChildWindow(window);
    Some(owner)
}

pub(super) fn hide(window: &NSWindow) {
    if let Some(host) = host(window) {
        host.set_visible(false);
    }
    window.orderOut(None);
}

/// Show a window that may be hidden or minimized.
pub(super) fn show(window: &NSWindow, with_keyboard: bool) {
    if let Some(host) = host(window) {
        host.set_visible(true);
    }
    // AppKit forgets which window a hidden one belongs to.
    if window.parentWindow().is_none() && leave(window).is_some() {
        join(window);
    }
    if !with_keyboard {
        return window.orderFront(None);
    }
    if window.isMiniaturized() {
        window.deminiaturize(None);
    }
    window.makeKeyAndOrderFront(None);
}

/// Whether a dialog keeps `window` from getting the event.
fn keep_from(window: &NSWindow, event: &NSEvent) -> bool {
    let press = match event.r#type() {
        NSEventType::LeftMouseDown | NSEventType::RightMouseDown | NSEventType::OtherMouseDown => {
            true
        }
        NSEventType::LeftMouseUp
        | NSEventType::RightMouseUp
        | NSEventType::OtherMouseUp
        | NSEventType::LeftMouseDragged
        | NSEventType::RightMouseDragged
        | NSEventType::OtherMouseDragged
        | NSEventType::MouseMoved
        | NSEventType::ScrollWheel
        | NSEventType::KeyDown
        | NSEventType::KeyUp => false,
        _ => return false,
    };
    let Some(dialog) = host(window).and_then(|host| host.dialog_over()) else {
        return false;
    };
    if press {
        NSBeep();
        if let Some(dialog) = find(window.mtm(), &dialog) {
            dialog.makeKeyAndOrderFront(None);
        }
    }
    true
}
