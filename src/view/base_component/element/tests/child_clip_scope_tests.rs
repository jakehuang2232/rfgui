use super::*;

#[test]
fn child_clip_scope_is_skipped_when_children_are_fully_inside_inner_rect() {
    let parent = Element::new(0.0, 0.0, 120.0, 120.0);
    let child = Element::new(20.0, 20.0, 40.0, 40.0);

    let mut arena = new_test_arena();
    let parent_key = commit_element(&mut arena, Box::new(parent));
    let _ = commit_child(&mut arena, parent_key, Box::new(child));

    measure_and_place(
        &mut arena,
        parent_key,
        LayoutConstraints {
            max_width: 200.0,
            max_height: 200.0,
            viewport_width: 200.0,
            viewport_height: 200.0,
            percent_base_width: Some(200.0),
            percent_base_height: Some(200.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 200.0,
            available_height: 200.0,
            viewport_width: 200.0,
            viewport_height: 200.0,
            percent_base_width: Some(200.0),
            percent_base_height: Some(200.0),
        },
    );

    let parent_ref = crate::view::test_support::get_element::<Element>(&arena, parent_key);
    let inner_radii = parent_ref.inner_clip_radii(normalize_corner_radii(
        parent_ref.border_radii,
        parent_ref.layout_state.layout_size.width.max(0.0),
        parent_ref.layout_state.layout_size.height.max(0.0),
    ));
    let overflow_child_indices = parent_ref.children_outside_inner_clip(&arena);
    assert!(!parent_ref.should_clip_children(&overflow_child_indices, inner_radii, &arena));
}

#[test]
fn child_clip_scope_is_required_when_child_overflows_inner_rect() {
    let parent = Element::new(0.0, 0.0, 100.0, 100.0);
    let mut child = Element::new(0.0, 0.0, 140.0, 40.0);
    let mut style = Style::new();
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(140.0)));
    child.apply_style(style);

    let mut arena = new_test_arena();
    let parent_key = commit_element(&mut arena, Box::new(parent));
    let _ = commit_child(&mut arena, parent_key, Box::new(child));

    measure_and_place(
        &mut arena,
        parent_key,
        LayoutConstraints {
            max_width: 200.0,
            max_height: 200.0,
            viewport_width: 200.0,
            viewport_height: 200.0,
            percent_base_width: Some(200.0),
            percent_base_height: Some(200.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 200.0,
            available_height: 200.0,
            viewport_width: 200.0,
            viewport_height: 200.0,
            percent_base_width: Some(200.0),
            percent_base_height: Some(200.0),
        },
    );

    let parent_ref = crate::view::test_support::get_element::<Element>(&arena, parent_key);
    let inner_radii = parent_ref.inner_clip_radii(normalize_corner_radii(
        parent_ref.border_radii,
        parent_ref.layout_state.layout_size.width.max(0.0),
        parent_ref.layout_state.layout_size.height.max(0.0),
    ));
    let overflow_child_indices = parent_ref.children_outside_inner_clip(&arena);
    assert!(parent_ref.should_clip_children(&overflow_child_indices, inner_radii, &arena));
}

#[test]
fn the_children_outside_the_clip_of_a_long_list_are_up_to_date() {
    use crate::view::paint::tests::scene_tests::Random;
    use crate::view::test_support::{get_element, get_element_mut};
    use crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty;

    let mut random = Random(1);
    let mut arena = new_test_arena();
    let list = commit_element(&mut arena, Box::new(Element::new(0.0, 0.0, 50.0, 50.0)));
    let children = [(); 80].map(|_| {
        let child = Element::new(0.0, 0.0, 10.0, 10.0);
        commit_child(&mut arena, list, Box::new(child))
    });
    for _ in 0..200 {
        for _ in 0..random.below(3) {
            let position = match random.below(6) {
                0 => Position::absolute().clip(ClipMode::Viewport),
                1 => Position::absolute().clip(ClipMode::AnchorParent),
                2 => Position::absolute().clip(ClipMode::Parent),
                _ => Position::static_(),
            };
            let mut style = Style::new();
            style.insert(PropertyId::Position, ParsedValue::position(position));
            let child = children[random.below(children.len())];
            get_element_mut::<Element>(&arena, child).apply_style(style);
        }
        if random.one_in(2) {
            clear_subtree_dirty_flags_with_arena_dirty(&mut arena, list, DirtyFlags::ALL);
        }
        if random.one_in(2) {
            arena.refresh_subtree_dirty_cache(list);
        }
        let outside = children.map(|child| {
            let child = get_element::<Element>(&arena, child);
            child.computed_style.position.mode() == PositionMode::Absolute
                && child.computed_style.position.clip_mode() != ClipMode::Parent
        });
        let element = get_element::<Element>(&arena, list);
        assert_eq!(element.children_outside_inner_clip(&arena)[..], outside);
    }
}
