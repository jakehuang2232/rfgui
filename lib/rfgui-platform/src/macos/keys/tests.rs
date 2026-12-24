use super::*;

#[test]
fn side_bits_tell_left_and_right_modifiers_apart() {
    let shift = NSEventModifierFlags::Shift.0;
    let both = NSEventModifierFlags(shift | 0x6);
    let right_only = NSEventModifierFlags(shift | 0x4);
    assert_eq!(modifier_pressed(Key::ShiftLeft, both), Some(true));
    // Left goes up while right stays down, so the shared flag stays set.
    assert_eq!(modifier_pressed(Key::ShiftLeft, right_only), Some(false));
    assert_eq!(modifier_pressed(Key::ShiftRight, right_only), Some(true));
    // Remote tools leave the side bits out.
    let plain = NSEventModifierFlags(shift);
    assert_eq!(modifier_pressed(Key::ShiftLeft, plain), Some(true));
    assert_eq!(modifier_pressed(Key::KeyA, plain), None);
}
