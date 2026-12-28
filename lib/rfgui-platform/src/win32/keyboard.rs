//! Keys and the text they type.
//!
//! The message loop has Windows translate a press before it hands it out, so
//! its text already waits in the queue as messages of its own.
use super::app;
use super::window::NativeWindow;
use crate::win32_keys::{is_alt_graph, is_typed_text, physical_key};
use rfgui::app::AppEvent;
use rfgui::host::WindowInput;
use rfgui::platform::{Key, Modifiers, PlatformKeyEvent};
use rfgui::time::Instant;
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, GetKeyboardState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyExW,
    ToUnicodeEx, VIRTUAL_KEY, VK_CAPITAL, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN,
    VK_MENU, VK_NUMLOCK, VK_PACKET, VK_PROCESSKEY, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN,
    VK_SCROLL, VK_SHIFT, VK_SNAPSHOT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageTime, MSG, PEEK_MESSAGE_REMOVE_TYPE, PM_NOREMOVE, PM_REMOVE, PeekMessageW,
    SC_KEYMENU, UNICODE_NOCHAR, WM_CHAR, WM_DEADCHAR, WM_KEYDOWN, WM_KEYFIRST, WM_KEYLAST,
    WM_KEYUP, WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSDEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_UNICHAR,
};

#[derive(Default)]
pub(super) struct Keyboard {
    modifiers: Cell<Modifiers>,
    /// The host was told of their press, but not of their release.
    down: RefCell<Vec<Press>>,
    /// The first half of a character.
    half: Cell<Option<u16>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Press {
    scancode: u32,
    virtual_key: VIRTUAL_KEY,
}

impl Keyboard {
    pub(super) fn modifiers(&self) -> Modifiers {
        self.modifiers.get()
    }
}

fn state(key: VIRTUAL_KEY) -> i16 {
    // SAFETY: it reads the state as of the last message.
    unsafe { GetKeyState(key.0.into()) }
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    state(key) < 0
}

fn current_modifiers() -> Modifiers {
    let is_on = |key| state(key) & 1 != 0;
    [
        (is_down(VK_SHIFT), Modifiers::SHIFT),
        (is_down(VK_CONTROL), Modifiers::CTRL),
        (is_down(VK_MENU), Modifiers::ALT),
        (is_down(VK_LWIN) || is_down(VK_RWIN), Modifiers::META),
        (is_on(VK_CAPITAL), Modifiers::CAPS_LOCK),
        (is_on(VK_NUMLOCK), Modifiers::NUM_LOCK),
        (is_on(VK_SCROLL), Modifiers::SCROLL_LOCK),
    ]
    .into_iter()
    .filter_map(|(held, modifier)| held.then_some(modifier))
    .collect()
}

fn scancode(key: VIRTUAL_KEY, lparam: LPARAM) -> u32 {
    let code = lparam.0 as u32 >> 16 & 0xff;
    let is_extended = lparam.0 as u32 >> 24 & 1 != 0;
    match code {
        // Programs that send keys may leave it out.
        // SAFETY: it accepts any key.
        0 => unsafe {
            MapVirtualKeyExW(key.0.into(), MAPVK_VK_TO_VSC_EX, Some(GetKeyboardLayout(0)))
        },
        code if is_extended => 0xe000 | code,
        code => code,
    }
}

/// What the keyboard layout has for the key if the user only holds Shift, or
/// nothing at all.
fn layout_text(press: Press, with_shift: bool) -> Option<String> {
    /// Accents wait for the next letter, and must go on to do so.
    const LEAVE_STATE_ALONE: u32 = 1 << 2;
    let mut keys = [0u8; 256];
    let mut text = [0u16; 8];
    // SAFETY: both buffers have the size that the functions expect.
    let length = unsafe {
        if with_shift {
            let _ = GetKeyboardState(&mut keys);
        }
        let commands = [
            VK_CONTROL,
            VK_LCONTROL,
            VK_RCONTROL,
            VK_MENU,
            VK_LMENU,
            VK_RMENU,
        ];
        for key in commands {
            keys[key.0 as usize] = 0;
        }
        ToUnicodeEx(
            press.virtual_key.0.into(),
            press.scancode,
            &keys,
            &mut text,
            LEAVE_STATE_ALONE,
            Some(GetKeyboardLayout(0)),
        )
    };
    // It is negative for an accent.
    let text = text.get(..length.unsigned_abs() as usize)?;
    (!text.is_empty()).then(|| String::from_utf16_lossy(text))
}

impl NativeWindow {
    pub(super) fn receive_key(
        &self,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        const DONE: Option<LRESULT> = Some(LRESULT(0));
        let key = VIRTUAL_KEY(wparam.0 as u16);
        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let used = self.key_pressed(key, lparam);
                if message == WM_SYSKEYDOWN && !used {
                    if key == VK_SPACE {
                        // Windows looks for the character, which is gone.
                        self.post(WM_SYSCOMMAND, SC_KEYMENU as usize, 0x20);
                    }
                    // Alt+F4, for example.
                    return None;
                }
                DONE
            }
            // Windows would open the menu of the window with Alt or F10, and
            // keep the next key for that.
            WM_KEYUP | WM_SYSKEYUP => {
                self.key_released(key, lparam);
                DONE
            }
            // These did not come from a key. Some programs type this way.
            WM_CHAR => {
                self.insert(wparam.0 as u16);
                DONE
            }
            WM_UNICHAR if wparam.0 as u32 == UNICODE_NOCHAR => Some(LRESULT(1)),
            WM_UNICHAR => {
                let character = char::from_u32(wparam.0 as u32).unwrap_or_default();
                let mut units = [0; 2];
                for unit in character.encode_utf16(&mut units) {
                    self.insert(*unit);
                }
                DONE
            }
            WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR => DONE,
            _ => None,
        }
    }

    fn peek(&self, (first, last): (u32, u32), how: PEEK_MESSAGE_REMOVE_TYPE) -> Option<MSG> {
        let mut next = MSG::default();
        // SAFETY: the message is valid for the call.
        let found = unsafe { PeekMessageW(&mut next, Some(self.native()), first, last, how) };
        // It also finds the note to quit, whatever it looks for.
        (found.as_bool() && (first..=last).contains(&next.message)).then_some(next)
    }

    /// What the press types, by the messages that belong to it.
    fn take_text(&self) -> Vec<u16> {
        let mut text = Vec::new();
        while let Some(next) = self.peek((WM_KEYFIRST, WM_KEYLAST), PM_NOREMOVE)
            && [WM_CHAR, WM_SYSCHAR, WM_DEADCHAR, WM_SYSDEADCHAR].contains(&next.message)
            && let Some(next) = self.peek((next.message, next.message), PM_REMOVE)
        {
            if [WM_CHAR, WM_SYSCHAR].contains(&next.message) {
                text.push(next.wParam.0 as u16);
            }
        }
        text
    }

    /// Windows puts a left Ctrl before AltGr, at the same moment.
    fn is_part_of_alt_graph(&self, press: Press) -> bool {
        press.scancode == 0x1d
            && (self.peek((WM_KEYFIRST, WM_KEYLAST), PM_NOREMOVE)).is_some_and(|next| {
                let is_press = [WM_KEYDOWN, WM_SYSKEYDOWN].contains(&next.message);
                let key = VIRTUAL_KEY(next.wParam.0 as u16);
                // SAFETY: it reads a number of this thread.
                let is_same_moment = next.time == unsafe { GetMessageTime() } as u32;
                is_press && is_same_moment && key == VK_MENU && scancode(key, next.lParam) == 0xe038
            })
    }

    /// Returns whether something used the key.
    fn key_pressed(&self, key: VIRTUAL_KEY, lparam: LPARAM) -> bool {
        // The input method took it.
        if key == VK_PROCESSKEY {
            return true;
        }
        let units = self.take_text();
        // A character without a key.
        if key == VK_PACKET {
            units.into_iter().for_each(|unit| self.insert(unit));
            return true;
        }
        let press = Press {
            scancode: scancode(key, lparam),
            virtual_key: key,
        };
        if self.is_part_of_alt_graph(press) {
            return true;
        }
        let modifiers = self.sync_modifiers();
        let text = String::from_utf16_lossy(&units);
        let alt_graph = is_alt_graph(&text, modifiers, layout_text(press, false).as_deref());
        let typed = is_typed_text(&text, modifiers, alt_graph).then(|| text.as_str().into());
        // Ctrl turns letters into control characters.
        let characters = if modifiers.ctrl() && !alt_graph {
            layout_text(press, true)
        } else {
            (!text.is_empty()).then_some(text)
        };
        let mut down = self.keyboard.down.borrow_mut();
        if !down.contains(&press) {
            down.push(press);
        }
        drop(down);
        let repeat = lparam.0 as u32 >> 30 & 1 != 0;
        self.host().offer_key(|| {
            self.push_key(press, characters.map(Into::into), true, repeat, typed);
        })
    }

    fn key_released(&self, key: VIRTUAL_KEY, lparam: LPARAM) {
        let press = Press {
            scancode: scancode(key, lparam),
            virtual_key: key,
        };
        let _hold = self.host().hold();
        self.sync_modifiers();
        let is_known = |known: &Press| known.scancode == press.scancode;
        // Windows keeps the press for itself.
        if key == VK_SNAPSHOT && !self.keyboard.down.borrow().iter().any(is_known) {
            self.keyboard.down.borrow_mut().push(press);
            self.push_key(press, None, true, false, None);
        }
        // While both Shift keys are down, it leaves out the first release.
        let all_shifts = key == VK_SHIFT && !is_down(VK_SHIFT);
        self.release_if(|known| is_known(known) || (all_shifts && known.virtual_key == VK_SHIFT));
    }

    fn release_if(&self, over: impl Fn(&Press) -> bool) {
        let mut down = self.keyboard.down.borrow_mut();
        let released: Vec<Press> = down.extract_if(.., |press| over(press)).collect();
        drop(down);
        for press in released {
            self.push_key(press, None, false, false, None);
        }
    }

    /// Something else had the keyboard for a while, and kept the releases.
    pub(super) fn keyboard_is_back(&self) {
        let _hold = self.host().hold();
        self.sync_modifiers();
        self.release_if(|press| {
            let sides: &[VIRTUAL_KEY] = match press.virtual_key {
                VK_SHIFT => &[VK_LSHIFT, VK_RSHIFT],
                VK_CONTROL => &[VK_LCONTROL, VK_RCONTROL],
                VK_MENU => &[VK_LMENU, VK_RMENU],
                ref key => std::slice::from_ref(key),
            };
            !sides.iter().any(|key| is_down(*key))
        });
    }

    fn push_key(
        &self,
        press: Press,
        characters: Option<smol_str::SmolStr>,
        pressed: bool,
        repeat: bool,
        text: Option<smol_str::SmolStr>,
    ) {
        let key: Key = physical_key(press.scancode);
        self.push(WindowInput::Key {
            event: PlatformKeyEvent {
                key,
                characters,
                modifiers: self.keyboard.modifiers(),
                repeat,
                is_composing: self.ime.is_composing(),
                pressed,
                timestamp: Instant::now(),
            },
            text,
        });
    }

    /// Text that no key of ours typed, one UTF-16 unit at a time.
    fn insert(&self, unit: u16) {
        let half = self.keyboard.half.take();
        if (0xd800..0xdc00).contains(&unit) {
            return self.keyboard.half.set(Some(unit));
        }
        for character in char::decode_utf16(half.into_iter().chain([unit])).flatten() {
            if !character.is_control() {
                self.push(WindowInput::ImeCommit(character.into()));
            }
        }
    }

    pub(super) fn sync_modifiers(&self) -> Modifiers {
        let modifiers = current_modifiers();
        self.set_modifiers(modifiers);
        modifiers
    }

    fn set_modifiers(&self, modifiers: Modifiers) {
        if self.keyboard.modifiers.replace(modifiers) != modifiers {
            self.push(WindowInput::Modifiers(modifiers));
        }
    }

    /// Releases go to the window with the focus only. Forget what was held
    /// when it leaves, and read the real state when it comes back.
    pub(super) fn focus_changed(&self, focused: bool) {
        if !focused {
            // It belongs to the text field that has the focus now.
            self.finish_composition();
        }
        let _hold = self.host().hold();
        self.keyboard.down.borrow_mut().clear();
        self.keyboard.half.set(None);
        if focused {
            app::set_front(self.host());
            // The engine ignores modifiers until it has focus, so tell it again.
            self.push(AppEvent::HostFocus(true));
            self.keyboard.modifiers.set(Modifiers::empty());
            self.sync_modifiers();
        } else {
            self.forget_contacts();
            self.set_modifiers(Modifiers::empty());
            self.push(AppEvent::HostFocus(false));
        }
    }
}
