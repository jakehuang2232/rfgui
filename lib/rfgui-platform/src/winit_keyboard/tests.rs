use super::*;
use rfgui::platform::Key;

#[test]
fn altgr_types_and_a_command_does_not() {
    let typed = |modifiers, text: &str| {
        let input = PlatformKeyEvent {
            key: Key::KeyA,
            modifiers,
            characters: Some(text.into()),
            pressed: true,
            repeat: false,
            is_composing: false,
            timestamp: rfgui::time::Instant::now(),
        };
        typed_text(&input, distinct_layout_text(text, Some("a"))).is_some()
    };
    let altgr = Modifiers::ALT | Modifiers::CTRL;
    assert!(typed(Modifiers::empty(), "a"));
    assert!(typed(Modifiers::SHIFT, "A"));
    assert!(typed(altgr, "ą"));
    assert!(!typed(altgr, "a"));
    assert!(!typed(Modifiers::CTRL, "x"));
    assert!(!typed(Modifiers::META, "x"));
    assert!(!typed(Modifiers::empty(), "\u{f703}"));
    assert!(!typed(Modifiers::empty(), "\n"));
}

#[test]
fn ctrl_alt_letters_require_a_distinct_layout_glyph() {
    assert!(!distinct_layout_text("a", Some("a")));
    assert!(!distinct_layout_text("A", Some("a")));
    assert!(!distinct_layout_text("a", None));
    assert!(distinct_layout_text("ą", Some("a")));
}
