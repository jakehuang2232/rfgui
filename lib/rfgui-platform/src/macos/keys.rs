//! Virtual key codes, modifier flags and key text.
use objc2_app_kit::NSEventModifierFlags;
use rfgui::platform::{Key, Modifiers};
use smol_str::SmolStr;

pub(super) fn physical_key(code: u16) -> Key {
    match code {
        0x00 => Key::KeyA,
        0x01 => Key::KeyS,
        0x02 => Key::KeyD,
        0x03 => Key::KeyF,
        0x04 => Key::KeyH,
        0x05 => Key::KeyG,
        0x06 => Key::KeyZ,
        0x07 => Key::KeyX,
        0x08 => Key::KeyC,
        0x09 => Key::KeyV,
        0x0a => Key::Backquote,
        0x0b => Key::KeyB,
        0x0c => Key::KeyQ,
        0x0d => Key::KeyW,
        0x0e => Key::KeyE,
        0x0f => Key::KeyR,
        0x10 => Key::KeyY,
        0x11 => Key::KeyT,
        0x12 => Key::Digit1,
        0x13 => Key::Digit2,
        0x14 => Key::Digit3,
        0x15 => Key::Digit4,
        0x16 => Key::Digit6,
        0x17 => Key::Digit5,
        0x18 => Key::Equal,
        0x19 => Key::Digit9,
        0x1a => Key::Digit7,
        0x1b => Key::Minus,
        0x1c => Key::Digit8,
        0x1d => Key::Digit0,
        0x1e => Key::BracketRight,
        0x1f => Key::KeyO,
        0x20 => Key::KeyU,
        0x21 => Key::BracketLeft,
        0x22 => Key::KeyI,
        0x23 => Key::KeyP,
        0x24 => Key::Enter,
        0x25 => Key::KeyL,
        0x26 => Key::KeyJ,
        0x27 => Key::Quote,
        0x28 => Key::KeyK,
        0x29 => Key::Semicolon,
        0x2a => Key::Backslash,
        0x2b => Key::Comma,
        0x2c => Key::Slash,
        0x2d => Key::KeyN,
        0x2e => Key::KeyM,
        0x2f => Key::Period,
        0x30 => Key::Tab,
        0x31 => Key::Space,
        0x32 => Key::Backquote,
        0x33 => Key::Backspace,
        0x35 => Key::Escape,
        0x36 => Key::MetaRight,
        0x37 => Key::MetaLeft,
        0x38 => Key::ShiftLeft,
        0x39 => Key::CapsLock,
        0x3a => Key::AltLeft,
        0x3b => Key::ControlLeft,
        0x3c => Key::ShiftRight,
        0x3d => Key::AltRight,
        0x3e => Key::ControlRight,
        0x40 => Key::F17,
        0x41 => Key::NumberPadDecimal,
        0x43 => Key::NumberPadMultiply,
        0x45 => Key::NumberPadAdd,
        0x47 => Key::NumLock,
        0x49 => Key::AudioVolumeUp,
        0x4a => Key::AudioVolumeDown,
        0x4b => Key::NumberPadDivide,
        0x4c => Key::NumberPadEnter,
        0x4e => Key::NumberPadSubtract,
        0x4f => Key::F18,
        0x50 => Key::F19,
        0x51 => Key::NumberPadEqual,
        0x52 => Key::NumberPad0,
        0x53 => Key::NumberPad1,
        0x54 => Key::NumberPad2,
        0x55 => Key::NumberPad3,
        0x56 => Key::NumberPad4,
        0x57 => Key::NumberPad5,
        0x58 => Key::NumberPad6,
        0x59 => Key::NumberPad7,
        0x5a => Key::F20,
        0x5b => Key::NumberPad8,
        0x5c => Key::NumberPad9,
        0x5d => Key::IntlYen,
        0x5e => Key::IntlRo,
        0x60 => Key::F5,
        0x61 => Key::F6,
        0x62 => Key::F7,
        0x63 => Key::F3,
        0x64 => Key::F8,
        0x65 => Key::F9,
        0x66 => Key::Lang2,
        0x67 => Key::F11,
        0x68 => Key::Lang1,
        0x69 => Key::F13,
        0x6a => Key::F16,
        0x6b => Key::F14,
        0x6d => Key::F10,
        0x6e => Key::ContextMenu,
        0x6f => Key::F12,
        0x71 => Key::F15,
        0x72 => Key::Insert,
        0x73 => Key::Home,
        0x74 => Key::PageUp,
        0x75 => Key::Delete,
        0x76 => Key::F4,
        0x77 => Key::End,
        0x78 => Key::F2,
        0x79 => Key::PageDown,
        0x7a => Key::F1,
        0x7b => Key::ArrowLeft,
        0x7c => Key::ArrowRight,
        0x7d => Key::ArrowDown,
        0x7e => Key::ArrowUp,
        _ => Key::Unidentified(Some(code.into())),
    }
}

pub(super) fn modifiers(flags: NSEventModifierFlags) -> Modifiers {
    let mut out = Modifiers::empty();
    out.set(
        Modifiers::SHIFT,
        flags.contains(NSEventModifierFlags::Shift),
    );
    out.set(
        Modifiers::CTRL,
        flags.contains(NSEventModifierFlags::Control),
    );
    out.set(Modifiers::ALT, flags.contains(NSEventModifierFlags::Option));
    out.set(
        Modifiers::META,
        flags.contains(NSEventModifierFlags::Command),
    );
    out.set(
        Modifiers::CAPS_LOCK,
        flags.contains(NSEventModifierFlags::CapsLock),
    );
    out
}

/// Whether a `flagsChanged:` event pressed or released its key. `None` for
/// keys that are not modifiers.
pub(super) fn modifier_pressed(key: Key, flags: NSEventModifierFlags) -> Option<bool> {
    // IOKit's NX_DEVICE*KEYMASK bits tell the left and right keys apart.
    let (general, own, other) = match key {
        Key::ControlLeft => (NSEventModifierFlags::Control, 0x0001, 0x2000),
        Key::ControlRight => (NSEventModifierFlags::Control, 0x2000, 0x0001),
        Key::ShiftLeft => (NSEventModifierFlags::Shift, 0x0002, 0x0004),
        Key::ShiftRight => (NSEventModifierFlags::Shift, 0x0004, 0x0002),
        Key::MetaLeft => (NSEventModifierFlags::Command, 0x0008, 0x0010),
        Key::MetaRight => (NSEventModifierFlags::Command, 0x0010, 0x0008),
        Key::AltLeft => (NSEventModifierFlags::Option, 0x0020, 0x0040),
        Key::AltRight => (NSEventModifierFlags::Option, 0x0040, 0x0020),
        _ => return None,
    };
    let bits = flags.0;
    // Remote control tools send events without the side bits.
    Some(if bits & (own | other) == 0 {
        flags.contains(general)
    } else {
        bits & own != 0
    })
}

/// Text to report for a press. Function keys arrive as private-use characters
/// and carry no text.
pub(super) fn key_text(characters: &str) -> Option<SmolStr> {
    let first = characters.chars().next()?;
    (!matches!(first, '\u{f700}'..='\u{f8ff}')).then(|| characters.into())
}

/// One printable character. Longer text comes from an input method.
pub(super) fn is_typed_text(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(ch) = chars.next() else { return false };
    chars.next().is_none() && !ch.is_control() && !matches!(ch, '\u{f700}'..='\u{f8ff}')
}

#[cfg(test)]
mod tests;
