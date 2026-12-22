use super::*;
use crate::style::{Layout, Length, ParsedValue, Position as StylePosition, PropertyId, Translate};
use crate::view::test_support::{
    commit_child, commit_element, get_element, measure_and_place, new_test_arena,
};

fn element(width: f32, height: f32, x: f32) -> Element {
    let mut element = Element::new(0.0, 0.0, width, height);
    let mut style = Style::new();
    let column = ParsedValue::Layout(Layout::flow().column().no_wrap().into());
    style.insert(PropertyId::Layout, column);
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(width)));
    style.insert(PropertyId::Height, ParsedValue::Length(Length::px(height)));
    if x != 0.0 {
        style.set_transform(Transform::new([Translate::x(Length::px(x))]));
    }
    element.apply_style(style);
    element
}

fn place(arena: &mut NodeArena, root: NodeKey) {
    let constraints = LayoutConstraints {
        max_width: 400.0,
        max_height: 400.0,
        viewport_width: 400.0,
        viewport_height: 400.0,
        percent_base_width: Some(400.0),
        percent_base_height: Some(400.0),
    };
    let placement = LayoutPlacement {
        parent_x: 0.0,
        parent_y: 0.0,
        visual_offset_x: 0.0,
        visual_offset_y: 0.0,
        available_width: 400.0,
        available_height: 400.0,
        viewport_width: 400.0,
        viewport_height: 400.0,
        percent_base_width: Some(400.0),
        percent_base_height: Some(400.0),
    };
    measure_and_place(arena, root, constraints, placement);
}

fn renders(arena: &NodeArena, key: NodeKey) -> bool {
    let node = arena.get(key).expect("node");
    node.element.box_model_snapshot().should_render
}

#[test]
fn a_child_moved_far_out_of_a_box_that_does_not_clip_renders() {
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(element(400.0, 400.0, 0.0)));
    let parent = commit_child(&mut arena, root, Box::new(element(60.0, 60.0, 0.0)));
    let moved = commit_child(&mut arena, parent, Box::new(element(50.0, 50.0, 200.0)));
    let inside = commit_child(&mut arena, moved, Box::new(element(20.0, 20.0, 0.0)));
    place(&mut arena, root);
    assert!(renders(&arena, moved) && renders(&arena, inside));
}

/// A positioned child is outside of the window it hangs in until the strip
/// around it moves.
#[test]
fn a_positioned_child_renders_where_the_transform_around_it_moves_it() {
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(element(400.0, 400.0, 0.0)));
    let window = commit_child(&mut arena, root, Box::new(element(100.0, 100.0, 0.0)));
    let strip = commit_child(&mut arena, window, Box::new(element(400.0, 100.0, -300.0)));
    let mut child = element(50.0, 50.0, 0.0);
    let mut style = Style::new();
    let position = StylePosition::absolute()
        .left(Length::px(310.0))
        .top(Length::px(0.0));
    style.insert(PropertyId::Position, ParsedValue::position(position));
    child.apply_style(style);
    let child = commit_child(&mut arena, strip, Box::new(child));
    place(&mut arena, root);
    assert!(renders(&arena, child));
}

/// Only what a scroll container around it shows is rendered, also after it
/// scrolls, and then with the row it is in.
#[test]
fn a_scroll_container_culls_what_a_transform_moves() {
    let mut arena = new_test_arena();
    let mut scroller = element(100.0, 100.0, 0.0);
    scroller.scroll_direction = ScrollDirection::Vertical;
    let root = commit_element(&mut arena, Box::new(scroller));
    let rows: Vec<_> = (0..40)
        .map(|_| {
            let row = commit_child(&mut arena, root, Box::new(element(100.0, 50.0, 0.0)));
            let mark = commit_child(&mut arena, row, Box::new(element(20.0, 20.0, 40.0)));
            [row, mark]
        })
        .collect();
    let rendered = |arena: &NodeArena| -> Vec<[bool; 2]> {
        rows.iter()
            .map(|row| row.map(|key| renders(arena, key)))
            .collect()
    };
    place(&mut arena, root);
    let first = rendered(&arena);
    assert_eq!((first[0], first[39]), ([true; 2], [false; 2]));

    let id = arena.get(root).expect("root").element.stable_id();
    assert!(crate::view::viewport::dispatch::set_scroll_offset_by_id(
        &arena,
        root,
        id,
        (0.0, 1900.0)
    ));
    place(&mut arena, root);
    let last = rendered(&arena);
    assert_eq!((last[0], last[39]), ([false; 2], [true; 2]));
    assert!(get_element::<Element>(&arena, rows[39][0]).shows_moved_descendant);
}

/// Off the viewport nothing shows, until the whole moves back in.
#[test]
fn what_a_transform_moves_off_the_viewport_is_culled() {
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(element(400.0, 400.0, 0.0)));
    let above = commit_child(&mut arena, root, Box::new(element(100.0, 10.0, 0.0)));
    let parent = commit_child(&mut arena, root, Box::new(element(60.0, 60.0, 0.0)));
    let mut drawer = element(50.0, 50.0, 0.0);
    drawer.set_transform_value(Transform::new([Translate::xy(
        Length::px(0.0),
        Length::px(-100.0),
    )]));
    let drawer = commit_child(&mut arena, parent, Box::new(drawer));
    place(&mut arena, root);
    assert!(!renders(&arena, drawer));

    arena.mutate_element_with_invalidation(above, |above, cx| {
        let above = above.as_any_mut().downcast_mut::<Element>().expect("above");
        let mut style = Style::new();
        style.insert(PropertyId::Height, ParsedValue::Length(Length::px(80.0)));
        above.apply_style(style);
        cx.invalidate(above.local_dirty_flags());
    });
    place(&mut arena, root);
    assert!(renders(&arena, drawer));
}
