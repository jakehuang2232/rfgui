//! The mouse, its wheels, fingers and pens.
use super::app;
use super::window::{NativeWindow, high_word, low_word, point};
use rfgui::host::WindowInput;
use rfgui::platform::{
    ContactId, ContactPhase, PlatformContact, PlatformPointerButton, PlatformPointerEvent,
    PlatformPointerEventKind, PlatformWheelEvent, PointerType, WheelDeltaMode, WheelPhase,
};
use rfgui::time::Instant;
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{HANDLE, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Input::Pointer::{
    GetPointerDeviceRects, GetPointerInfo, GetPointerPenInfo, GetPointerTouchInfo,
    POINTER_FLAG_CANCELED, POINTER_FLAG_INCONTACT, POINTER_FLAG_SECONDBUTTON, POINTER_FLAGS,
    POINTER_INFO, POINTER_PEN_INFO, POINTER_TOUCH_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetMessageExtraInfo, HTCAPTION, PEN_MASK_PRESSURE, PT_PEN, PT_TOUCH,
    TOUCH_MASK_PRESSURE, WHEEL_DELTA, WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN,
    WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERLEAVE, WM_POINTERUP, WM_POINTERUPDATE,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP, XBUTTON1,
};

/// What the messages of the mouse leave out.
#[derive(Default)]
pub(super) struct Pointer {
    /// The last place that the host was told of, in physical pixels.
    last: Cell<Option<POINT>>,
    inside: Cell<bool>,
    /// The window keeps the mouse until all of them are up.
    held: RefCell<Vec<PlatformPointerButton>>,
    /// Windows moves the window until the left button is up.
    moves_window: Cell<bool>,
    devices: RefCell<Vec<HANDLE>>,
    contacts: RefCell<Vec<Contact>>,
}

/// A finger or pen that is down, by the number that Windows gave it.
#[derive(Clone, Copy)]
struct Contact {
    pointer: u32,
    sample: PlatformContact,
}

impl Pointer {
    /// Whether the window decides how the cursor looks.
    pub(super) fn has_cursor(&self) -> bool {
        self.inside.get() || !self.held.borrow().is_empty()
    }
}

/// Windows also sends mouse messages for a finger or pen, with this mark.
fn is_from_contact() -> bool {
    // SAFETY: it reads a number of this thread.
    let extra = unsafe { GetMessageExtraInfo() }.0 as usize;
    extra & 0xffff_ff00 == 0xff51_5700
}

fn extra_button(wparam: WPARAM) -> PlatformPointerButton {
    match high_word(wparam.0) {
        XBUTTON1 => PlatformPointerButton::Back,
        _ => PlatformPointerButton::Forward,
    }
}

impl NativeWindow {
    pub(super) fn receive_pointer(
        &self,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        use PlatformPointerButton as Button;
        match message {
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
            | WM_MBUTTONDOWN | WM_MBUTTONUP
                if is_from_contact() => {}
            WM_MOUSEMOVE => self.mouse_moved(point(lparam)),
            WM_LBUTTONDOWN => self.pressed(Button::Left, lparam),
            WM_LBUTTONUP => self.released(Button::Left, lparam),
            WM_RBUTTONDOWN => self.pressed(Button::Right, lparam),
            WM_RBUTTONUP => self.released(Button::Right, lparam),
            WM_MBUTTONDOWN => self.pressed(Button::Middle, lparam),
            WM_MBUTTONUP => self.released(Button::Middle, lparam),
            WM_XBUTTONDOWN => {
                self.pressed(extra_button(wparam), lparam);
                return Some(LRESULT(1));
            }
            WM_XBUTTONUP => {
                self.released(extra_button(wparam), lparam);
                return Some(LRESULT(1));
            }
            WM_MOUSELEAVE => {
                self.pointer.inside.set(false);
                self.left();
            }
            // Windows also tells when this window takes the mouse again.
            WM_CAPTURECHANGED if lparam.0 == self.native().0 as isize => {}
            WM_CAPTURECHANGED => self.lost_mouse(),
            WM_MOUSEWHEEL => self.wheel(wparam, lparam, false),
            WM_MOUSEHWHEEL => self.wheel(wparam, lparam, true),
            WM_POINTERDOWN
            | WM_POINTERUPDATE
            | WM_POINTERUP
            | WM_POINTERLEAVE
            | WM_POINTERCAPTURECHANGED => {
                return self.contact(message, low_word(wparam.0).into());
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn mouse(&self, kind: PlatformPointerEventKind) {
        self.push(PlatformPointerEvent::mouse(kind));
    }

    fn mouse_moved(&self, at: POINT) {
        let state = &self.pointer;
        let inside = self.is_in_content(at);
        if inside && !state.inside.replace(true) {
            let mut leave = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.native(),
                ..Default::default()
            };
            // SAFETY: the structure tells its size.
            let _ = unsafe { TrackMouseEvent(&mut leave) };
        }
        // Windows repeats itself, for example when a window opens or closes.
        if state.last.replace(Some(at)) == Some(at) {
            return;
        }
        let _hold = self.host().hold();
        self.sync_modifiers();
        let (x, y) = self.logical(at);
        self.mouse(PlatformPointerEventKind::Move { x, y });
    }

    fn left(&self) {
        // A drag goes on outside of the window.
        if self.pointer.held.borrow().is_empty() && self.pointer.last.take().is_some() {
            self.push(WindowInput::PointerLeft);
        }
    }

    fn pressed(&self, button: PlatformPointerButton, lparam: LPARAM) {
        // What is still being written belongs to the place before the click.
        self.finish_composition();
        let _hold = self.host().hold();
        self.mouse_moved(point(lparam));
        self.hold_mouse(button);
        self.mouse(PlatformPointerEventKind::Down(button));
    }

    fn hold_mouse(&self, button: PlatformPointerButton) {
        let mut held = self.pointer.held.borrow_mut();
        if !held.contains(&button) {
            held.push(button);
        }
        drop(held);
        // SAFETY: the window belongs to this thread.
        unsafe { SetCapture(self.native()) };
    }

    fn released(&self, button: PlatformPointerButton, lparam: LPARAM) {
        let mut held = self.pointer.held.borrow_mut();
        // The press went to another window, or to a menu.
        let Some(index) = held.iter().position(|other| *other == button) else {
            return;
        };
        held.swap_remove(index);
        let is_last = held.is_empty();
        drop(held);
        let _hold = self.host().hold();
        self.mouse_moved(point(lparam));
        self.mouse(PlatformPointerEventKind::Up(button));
        if is_last {
            // SAFETY: at worst there is nothing to release.
            let _ = unsafe { ReleaseCapture() };
            if !self.is_in_content(point(lparam)) {
                self.pointer.inside.set(false);
                self.left();
            }
        }
    }

    /// Another window took the mouse, and gets the releases.
    fn lost_mouse(&self) {
        if !self.pointer.held.take().is_empty() {
            self.mouse(PlatformPointerEventKind::Cancel);
        }
    }

    /// Their next samples would come after others that nobody saw.
    pub(super) fn forget_contacts(&self) {
        self.pointer.contacts.take();
    }

    /// Let go of everything without telling the host.
    pub(super) fn forget_pointer(&self) {
        let state = &self.pointer;
        self.forget_contacts();
        state.last.set(None);
        state.inside.set(false);
        if !state.held.take().is_empty() {
            // SAFETY: at worst there is nothing to release.
            let _ = unsafe { ReleaseCapture() };
        }
    }

    /// Hand the press to Windows, which keeps the mouse from here on. The host
    /// still waits for the release.
    pub(super) fn lend_mouse(&self) {
        self.pointer.held.take();
        // SAFETY: at worst there is nothing to release.
        let _ = unsafe { ReleaseCapture() };
    }

    /// Windows is done with the mouse, which is at this place in the content.
    pub(super) fn mouse_is_back(&self, at: POINT, released: bool) {
        let _hold = self.host().hold();
        self.pointer.last.set(None);
        self.mouse_moved(at);
        if !released {
            return self.hold_mouse(PlatformPointerButton::Left);
        }
        self.mouse(PlatformPointerEventKind::Up(PlatformPointerButton::Left));
        if !self.is_in_content(at) {
            self.pointer.inside.set(false);
            self.left();
        }
    }

    pub(super) fn start_move(&self) {
        if !self
            .pointer
            .held
            .borrow()
            .contains(&PlatformPointerButton::Left)
        {
            return;
        }
        self.lend_mouse();
        self.pointer.moves_window.set(true);
        let mut at = POINT::default();
        // SAFETY: the point is valid for the call.
        let _ = unsafe { GetCursorPos(&mut at) };
        // As if the user had pressed the button on a title bar.
        let place = (at.x as u16 as u32 | (at.y as u16 as u32) << 16) as isize;
        self.post(WM_NCLBUTTONDOWN, HTCAPTION as usize, place);
    }

    /// The left button went down on the frame. Windows only answers once the
    /// window is where the user wants it.
    pub(super) fn frame_pressed(&self, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        app::enter_modal();
        if wparam.0 == HTCAPTION as usize {
            // Windows would wait half a second for a move or the release, and
            // nothing else would happen meanwhile. This never gets to us, and
            // has to be at the origin to help.
            self.post(WM_MOUSEMOVE, 0, 0);
        }
        let answer = self.default_answer(WM_NCLBUTTONDOWN, wparam, lparam);
        if self.pointer.moves_window.take() {
            let mut at = POINT::default();
            // SAFETY: the point is valid for the call.
            let _ = unsafe { GetCursorPos(&mut at) };
            self.mouse_is_back(self.to_content(at), true);
        }
        answer
    }

    fn wheel(&self, wparam: WPARAM, lparam: LPARAM, sideways: bool) {
        let _hold = self.host().hold();
        self.sync_modifiers();
        let steps = f32::from(high_word(wparam.0) as i16) / WHEEL_DELTA as f32;
        // Windows counts away from the user, and to the right.
        let (delta_x, delta_y) = if sideways { (steps, 0.) } else { (0., -steps) };
        self.push(WindowInput::Wheel(PlatformWheelEvent {
            delta_x,
            delta_y,
            position: self.logical(self.to_content(point(lparam))),
            modifiers: self.keyboard.modifiers(),
            delta_mode: WheelDeltaMode::Line,
            phase: WheelPhase::Changed,
            timestamp: Instant::now(),
        }));
    }

    /// `None` leaves the message to Windows, which makes mouse messages of it.
    fn contact(&self, message: u32, pointer: u32) -> Option<LRESULT> {
        let mut info = POINTER_INFO::default();
        // SAFETY: the structure is valid for the call.
        let known = unsafe { GetPointerInfo(pointer, &mut info) }.is_ok();
        let pointer_type = match info.pointerType {
            PT_TOUCH if known => PointerType::Touch,
            PT_PEN if known => PointerType::Pen,
            _ => {
                self.cancel_contact(pointer);
                return None;
            }
        };
        let _hold = self.host().hold();
        let has = |flag: POINTER_FLAGS| info.pointerFlags.0 & flag.0 != 0;
        let position = self.precise(&info);
        let mut contacts = self.pointer.contacts.borrow_mut();
        let index = (contacts.iter()).position(|contact| contact.pointer == pointer);
        let phase = match message {
            WM_POINTERDOWN => ContactPhase::Down,
            _ if has(POINTER_FLAG_CANCELED) => ContactPhase::Cancel,
            WM_POINTERUP => ContactPhase::Up,
            WM_POINTERUPDATE if has(POINTER_FLAG_INCONTACT) => ContactPhase::Move,
            // Only pens tell where they are above the screen.
            WM_POINTERUPDATE if index.is_none() => {
                drop(contacts);
                if pointer_type == PointerType::Pen {
                    let (x, y) = position;
                    self.push(PlatformPointerEvent {
                        pointer_type,
                        pointer_id: 0,
                        pressure: 0.,
                        ..PlatformPointerEvent::mouse(PlatformPointerEventKind::Move { x, y })
                    });
                }
                return Some(LRESULT(0));
            }
            // The finger is still down, outside of the window.
            WM_POINTERLEAVE if has(POINTER_FLAG_INCONTACT) => return Some(LRESULT(0)),
            WM_POINTERLEAVE if index.is_none() => {
                drop(contacts);
                if pointer_type == PointerType::Pen {
                    self.push(WindowInput::PointerLeft);
                }
                return Some(LRESULT(0));
            }
            _ => ContactPhase::Cancel,
        };
        let sample = if phase == ContactPhase::Down {
            PlatformContact {
                id: ContactId {
                    device: self.device(info.sourceDevice),
                    pointer_type,
                    pointer_id: pointer.into(),
                },
                phase,
                position,
                button: match has(POINTER_FLAG_SECONDBUTTON) {
                    true => PlatformPointerButton::Right,
                    false => PlatformPointerButton::Left,
                },
                pressure: pressure(pointer, pointer_type),
                timestamp: Instant::now(),
            }
        } else if let Some(index) = index {
            PlatformContact {
                phase,
                position,
                pressure: pressure(pointer, pointer_type),
                timestamp: Instant::now(),
                ..contacts[index].sample
            }
        } else {
            // It came down before the window had the focus.
            return Some(LRESULT(0));
        };
        let is_down = matches!(phase, ContactPhase::Down | ContactPhase::Move);
        contacts.retain(|contact| contact.pointer != pointer);
        if is_down {
            contacts.push(Contact { pointer, sample });
        }
        drop(contacts);
        if phase == ContactPhase::Down {
            self.finish_composition();
        }
        self.sync_modifiers();
        self.push(WindowInput::Contact(sample));
        Some(LRESULT(0))
    }

    fn cancel_contact(&self, pointer: u32) {
        let mut contacts = self.pointer.contacts.borrow_mut();
        let Some(index) = (contacts.iter()).position(|contact| contact.pointer == pointer) else {
            return;
        };
        let contact = contacts.swap_remove(index);
        drop(contacts);
        self.push(WindowInput::Contact(PlatformContact {
            phase: ContactPhase::Cancel,
            timestamp: Instant::now(),
            ..contact.sample
        }));
    }

    /// The engine wants small numbers instead of handles.
    fn device(&self, handle: HANDLE) -> u64 {
        let mut devices = self.pointer.devices.borrow_mut();
        let index = (devices.iter().position(|known| *known == handle)).unwrap_or_else(|| {
            devices.push(handle);
            devices.len() - 1
        });
        index as u64
    }

    /// Where a finger or pen is, in logical pixels. Digitizers measure finer
    /// than the pixels of the screen.
    fn precise(&self, info: &POINTER_INFO) -> (f32, f32) {
        let origin = self.to_content(POINT::default());
        let (mut device, mut screen) = (RECT::default(), RECT::default());
        // SAFETY: both rectangles are valid for the call.
        let known =
            unsafe { GetPointerDeviceRects(info.sourceDevice, &mut device, &mut screen) }.is_ok();
        let along = |at: i32, (from, to): (i32, i32), (start, end): (i32, i32)| {
            let part = f64::from(at - from) / f64::from(to - from);
            f64::from(start) + part * f64::from(end - start)
        };
        let is_sized = device.right > device.left && device.bottom > device.top;
        let (x, y) = if known && is_sized {
            let at = info.ptHimetricLocation;
            (
                along(
                    at.x,
                    (device.left, device.right),
                    (screen.left, screen.right),
                ),
                along(
                    at.y,
                    (device.top, device.bottom),
                    (screen.top, screen.bottom),
                ),
            )
        } else {
            let at = info.ptPixelLocation;
            (at.x.into(), at.y.into())
        };
        let scale = self.scale();
        (
            ((x + f64::from(origin.x)) / scale) as f32,
            ((y + f64::from(origin.y)) / scale) as f32,
        )
    }
}

/// Between 0 and 1. Devices that do not measure it count as the middle.
fn pressure(pointer: u32, pointer_type: PointerType) -> f32 {
    /// What Windows calls the most.
    const FULL: f32 = 1024.;
    let measured = if pointer_type == PointerType::Pen {
        let mut info = POINTER_PEN_INFO::default();
        // SAFETY: the structure is valid for the call.
        let known = unsafe { GetPointerPenInfo(pointer, &mut info) }.is_ok();
        (known && info.penMask & PEN_MASK_PRESSURE != 0).then_some(info.pressure)
    } else {
        let mut info = POINTER_TOUCH_INFO::default();
        // SAFETY: as above.
        let known = unsafe { GetPointerTouchInfo(pointer, &mut info) }.is_ok();
        (known && info.touchMask & TOUCH_MASK_PRESSURE != 0).then_some(info.pressure)
    };
    measured.map_or(0.5, |pressure| pressure as f32 / FULL)
}
