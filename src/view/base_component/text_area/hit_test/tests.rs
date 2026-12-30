use super::*;
use crate::view::base_component::ElementTrait;

/// The empty paragraph of `"a\n\nb"` has no glyphs. Any click in its
/// vertical band must still go to its own char, not to the start of "b".
#[test]
fn click_in_middle_empty_paragraph_lands_in_it_not_in_the_next_one() {
    let mut text_area = TextArea::new();
    text_area.content = "a\n\nb".to_string();
    text_area.font_size = 14.0;
    text_area.line_height = 1.25;

    let mut arena = crate::view::test_support::new_test_arena();
    let root = crate::view::test_support::commit_element(
        &mut arena,
        Box::new(text_area) as Box<dyn ElementTrait>,
    );
    arena.with_element_taken(root, |el, _| {
        el.as_any_mut()
            .downcast_mut::<TextArea>()
            .expect("TextArea root")
            .set_self_node_key(root);
    });
    crate::view::test_support::measure_and_place(
        &mut arena,
        root,
        crate::view::base_component::LayoutConstraints {
            max_width: 300.0,
            max_height: 300.0,
            viewport_width: 300.0,
            viewport_height: 300.0,
            percent_base_width: None,
            percent_base_height: None,
        },
        crate::view::base_component::LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 300.0,
            available_height: 300.0,
            viewport_width: 300.0,
            viewport_height: 300.0,
            percent_base_width: None,
            percent_base_height: None,
        },
    );

    // Visual lines stack at line_height = 14 * 1.25 = 17.5.
    // The empty paragraph sits in the y band [17.5, 35.0].
    let click_y = 25.0;
    let click_x_left = 5.0;
    let click_x_right = 250.0;
    let cursor_left = arena
        .with_element_taken_ref(root, |el, arena| {
            el.as_any()
                .downcast_ref::<TextArea>()
                .unwrap()
                .cursor_target_at_screen(arena, root, click_x_left, click_y)
                .char_index
        })
        .unwrap();
    let cursor_right = arena
        .with_element_taken_ref(root, |el, arena| {
            el.as_any()
                .downcast_ref::<TextArea>()
                .unwrap()
                .cursor_target_at_screen(arena, root, click_x_right, click_y)
                .char_index
        })
        .unwrap();
    assert_eq!(
        cursor_left, 2,
        "click on empty middle line at small x should land on the empty paragraph's char (got {cursor_left})",
    );
    assert_eq!(
        cursor_right, 2,
        "click on empty middle line at large x should land on the empty paragraph's char (got {cursor_right})",
    );
}
