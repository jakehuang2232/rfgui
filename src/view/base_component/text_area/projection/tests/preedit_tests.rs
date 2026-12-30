use super::*;

/// Caret-in-projection + preedit active triggers the
/// `provide_context_node` wrap. With the unwrap fix the projection
/// segment commits as expected, and holds an `<Element>` node.
#[test]
fn projection_commits_when_caret_inside_with_preedit() {
    let (arena, root) = fixture_with_caret_in_projection("\u{4E2D}", Some((1, 1)));

    let children = arena.children_of(root);
    assert_eq!(children.len(), 1);
    let projection_key = children[0];
    let is_segment = arena
        .with_element_taken_ref(projection_key, |el, _| {
            el.as_any().is::<TextAreaProjectionSegment>()
        })
        .unwrap_or(false);
    assert!(
        is_segment,
        "projection slot should hold a TextAreaProjectionSegment wrapper",
    );
    assert!(
        !arena.children_of(projection_key).is_empty(),
        "projection segment should have its descriptor children committed",
    );

    let text_key = first_text_descendant(&arena, projection_key);
    let text_content = arena
        .with_element_taken_ref(text_key, |el, _| {
            el.as_any()
                .downcast_ref::<Text>()
                .expect("projection Text")
                .content()
                .to_string()
        })
        .expect("text exists");
    assert_eq!(text_content, "X\u{4E2D}YZ");
}

/// Sanity baseline: same fixture without preedit (no Provider wrap).
/// Ensures the test isn't passing for an unrelated reason.
#[test]
fn projection_commits_when_caret_inside_without_preedit() {
    let (arena, root) = fixture_with_caret_in_projection("", None);
    assert_eq!(arena.children_of(root).len(), 1);
}

#[test]
fn projection_reconcile_updates_text_with_preedit_context() {
    let (mut arena, root) = fixture_with_caret_in_projection("", None);
    let projection_key = arena.children_of(root)[0];
    let text_key_before = first_text_descendant(&arena, projection_key);

    arena.with_element_taken(root, |el, _| {
        let ta = el
            .as_any_mut()
            .downcast_mut::<TextArea>()
            .expect("TextArea root");
        ta.ime_preedit = "\u{4E2D}".to_string();
        ta.ime_preedit_cursor = Some((3, 3));
        ta.children_dirty = true;
        ta.dirty_flags = ta.dirty_flags.union(DirtyFlags::ALL);
    });
    relayout(&mut arena, root);

    let projection_key_after = arena.children_of(root)[0];
    let text_key_after = first_text_descendant(&arena, projection_key_after);
    assert_eq!(
        text_key_after, text_key_before,
        "projection Text should be reconciled in place",
    );
    let text_content = arena
        .with_element_taken_ref(text_key_after, |el, _| {
            el.as_any()
                .downcast_ref::<Text>()
                .expect("projection Text")
                .content()
                .to_string()
        })
        .expect("text exists");
    assert_eq!(text_content, "X\u{4E2D}YZ");
}

/// What is composed in a projection is up to the text in it, see
/// `TextAreaImeContext`.
#[test]
fn preedit_in_a_projection_is_not_text_of_the_text_area() {
    let (arena, root) = fixture_with_caret_in_projection("\u{4E2D}\u{6587}", Some((2, 2)));
    assert_eq!(
        shown_pieces(&arena, root),
        ["\"ab\" 0..2", "projection 2..5", "\"cd\" 5..7"]
    );
}

#[test]
fn preedit_shows_at_the_caret_between_the_lines() {
    let (arena, root) = plain_textarea_with_preedit("a\n\nb", 2, "\u{4E2D}");
    assert_eq!(
        shown_pieces(&arena, root),
        [
            "\"a\" 0..1",
            "line break at 1",
            "composed \"中\" at 2",
            "line break at 2",
            "\"b\" 3..4"
        ]
    );
    let (arena, root) = plain_textarea_with_preedit("a\n", 2, "\u{4E2D}");
    assert_eq!(
        shown_pieces(&arena, root),
        ["\"a\" 0..1", "line break at 1", "composed \"中\" at 2"]
    );
    let (arena, root) = plain_textarea_with_preedit("", 0, "\u{4E2D}");
    assert_eq!(shown_pieces(&arena, root), ["composed \"中\" at 0"]);
}
