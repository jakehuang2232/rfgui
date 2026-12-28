use super::*;
use rfgui::platform::Key;

#[test]
fn keys_that_share_a_number_differ_by_the_extra_byte() {
    let keys = [0x1c, 0xe01c, 0x47, 0xe047, 0x45, 0xe045, 0x1d, 0xe01d];
    assert_eq!(
        keys.map(physical_key),
        [
            Key::Enter,
            Key::NumberPadEnter,
            Key::NumberPad7,
            Key::Home,
            Key::Pause,
            Key::NumLock,
            Key::ControlLeft,
            Key::ControlRight,
        ]
    );
    assert_eq!(physical_key(0xe07f), Key::Unidentified(Some(0xe07f)));
}

#[test]
fn only_altgr_types_with_ctrl_and_alt() {
    let types = |text: &str, modifiers, plain| {
        is_typed_text(text, modifiers, is_alt_graph(text, modifiers, Some(plain)))
    };
    let ctrl_alt = Modifiers::CTRL | Modifiers::ALT;
    assert!(types("a", Modifiers::empty(), "a"));
    assert!(types("A", Modifiers::SHIFT, "a"));
    assert!(types("@", ctrl_alt, "q"));
    assert!(types("´x", Modifiers::empty(), "x"));
    assert!(!types("a", ctrl_alt, "a"));
    assert!(!types("a", Modifiers::ALT, "a"));
    assert!(!types("\u{3}", Modifiers::CTRL, "c"));
    assert!(!types("a", Modifiers::META, "a"));
    assert!(!types("\r", Modifiers::empty(), "\r"));
}
