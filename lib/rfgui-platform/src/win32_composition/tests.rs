use super::*;
use PlatformPreeditStyle::*;

fn composition(text: &str, caret: usize, attributes: &[u8], clauses: &[u32]) -> Composition {
    Composition {
        text: text.encode_utf16().collect(),
        caret,
        attributes: attributes.into(),
        clauses: clauses.into(),
    }
}

fn spans(preedit: &PlatformImePreedit) -> Vec<(&str, PlatformPreeditStyle)> {
    (preedit.attributes.iter())
        .map(|span| (&preedit.text[span.start..span.end], span.style))
        .collect()
}

#[test]
fn the_caret_counts_units_and_not_characters() {
    // The last character takes two units.
    let preedit = composition("ㄊㄞ𠀋", 4, &[0; 4], &[0, 4]).preedit();
    assert_eq!(
        (preedit.cursor_start, preedit.cursor_end),
        (Some(10), Some(10))
    );
    assert_eq!(spans(&preedit), [("ㄊㄞ𠀋", DottedUnderline)]);
}

#[test]
fn the_target_clause_is_selected() {
    let japanese = composition("今日は良い天気", 0, &[2, 2, 2, 1, 1, 2, 2], &[0, 3, 5, 7]);
    let preedit = japanese.preedit();
    assert_eq!(
        (preedit.cursor_start, preedit.cursor_end),
        (Some(9), Some(15))
    );
    let expected = [
        ("今日は", Underline),
        ("良い", Highlight),
        ("天気", Underline),
    ];
    assert_eq!(spans(&preedit), expected);
}

#[test]
fn input_methods_may_leave_out_what_they_do_not_know() {
    let no_clauses = composition("abcd", 1, &[1, 1, 0, 0], &[]).preedit();
    assert_eq!(
        spans(&no_clauses),
        [("ab", Highlight), ("cd", DottedUnderline)]
    );
    let only_text = composition("abc", 9, &[], &[0, 7]).preedit();
    assert_eq!(
        (only_text.cursor_start, only_text.cursor_end),
        (Some(3), Some(3))
    );
    assert_eq!(spans(&only_text), []);
    let nothing = Composition::default().preedit();
    assert_eq!((nothing.cursor_start, nothing.text.as_str()), (None, ""));
}
