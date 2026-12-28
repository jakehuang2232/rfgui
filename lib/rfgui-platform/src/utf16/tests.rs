use super::*;

#[test]
fn utf16_ranges_become_utf8_ranges_on_character_boundaries() {
    assert_eq!(utf8_range("你好", 1, 1), (3, 6));
    assert_eq!(utf8_range("a😀b", 1, 2), (1, 5));
    // Inside the surrogate pair, and past the end.
    assert_eq!(utf8_range("a😀b", 2, 9), (1, 6));
    assert_eq!(utf8_range("", 0, usize::MAX), (0, 0));
}
