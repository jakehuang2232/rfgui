//! The window classes. They let a window without a title bar take the
//! keyboard, and keep input from one that a dialog is open for.
use super::queue::EventQueue;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSBeep, NSEvent, NSEventType, NSPanel, NSResponder, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSObject, NSRect};
use rfgui::app::WindowRelation;
use std::rc::Rc;

pub(super) struct NativeState {
    queue: Rc<EventQueue>,
    relation: WindowRelation,
}

macro_rules! window_class {
    ($name:ident: $($super:ty),+) => {
        define_class!(
            // SAFETY: the superclass may be subclassed, and there is no Drop.
            #[unsafe(super($($super),+))]
            #[thread_kind = MainThreadOnly]
            #[ivars = NativeState]
            struct $name;

            impl $name {
                #[unsafe(method(canBecomeKeyWindow))]
                fn can_become_key(&self) -> bool {
                    dialog_over(self).is_none()
                }

                #[unsafe(method(canBecomeMainWindow))]
                fn can_become_main(&self) -> bool {
                    self.parentWindow().is_none() && !self.isFloatingPanel()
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
    queue: Rc<EventQueue>,
    relation: WindowRelation,
) -> Retained<NSWindow> {
    macro_rules! create {
        ($class:ident) => {{
            let this = $class::alloc(mtm).set_ivars(NativeState { queue, relation });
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
fn state(window: &NSWindow) -> Option<&NativeState> {
    let object: &AnyObject = window.as_ref();
    if let Some(window) = object.downcast_ref::<RfguiWindow>() {
        Some(window.ivars())
    } else {
        (object.downcast_ref::<RfguiPanel>()).map(|panel| panel.ivars())
    }
}

/// The dialog that takes the input of this window, or the dialog over that.
pub(super) fn dialog_over(window: &NSWindow) -> Option<Retained<NSWindow>> {
    let dialog = (window.childWindows()?.iter()).find(|child| {
        state(child).is_some_and(|state| {
            state.relation == WindowRelation::Dialog && !state.queue.is_closing()
        })
    })?;
    Some(dialog_over(&dialog).unwrap_or(dialog))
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
    let Some(dialog) = dialog_over(window) else {
        return false;
    };
    if press {
        NSBeep();
        dialog.makeKeyAndOrderFront(None);
    }
    true
}

/// Ask the apps of `window` and of those that close with it. Returns the first
/// window that stays.
pub(super) fn first_to_stay(window: &NSWindow) -> Option<Retained<NSWindow>> {
    if let Some(dialog) = dialog_over(window) {
        return Some(dialog);
    }
    let state = state(window)?;
    if !state.queue.should_close() {
        return Some(window.retain());
    }
    let children = window.childWindows()?.to_vec();
    children.iter().find_map(|child| first_to_stay(child))
}
