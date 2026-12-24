use super::*;
use crate::style::{Layout, Length, ParsedValue, PropertyId, Style, flex};
use crate::view::base_component::Element;
use crate::view::node_arena::{NodeArena, NodeKey};

const LONG: &str = "one two three four five six seven eight nine ten eleven twelve";

/// Lays out a text area in a flex container of 200 by 100, after a sibling
/// of 40 by 20.
fn lay_out(
    layout: Layout,
    content: &str,
    auto_wrap: bool,
    grow: f32,
) -> (NodeArena, NodeKey, NodeKey) {
    let sized = |width: f32, height: f32, layout: Option<Layout>| {
        let mut element = Element::new(0.0, 0.0, 0.0, 0.0);
        let mut style = Style::new();
        style.insert(PropertyId::Width, ParsedValue::Length(Length::px(width)));
        style.insert(PropertyId::Height, ParsedValue::Length(Length::px(height)));
        style.set_flex(flex().shrink(0.0));
        if let Some(layout) = layout {
            style.insert(PropertyId::Layout, ParsedValue::Layout(layout));
        }
        element.apply_style(style);
        Box::new(element)
    };
    let mut text_area = TextArea::new();
    text_area.content = content.to_string();
    text_area.auto_wrap = auto_wrap;
    let mut style = Style::new();
    style.set_flex(flex().grow(grow));
    text_area.apply_style_cold(Some(&style), &Default::default());

    let mut arena = crate::view::test_support::new_test_arena();
    let parent =
        crate::view::test_support::commit_element(&mut arena, sized(200.0, 100.0, Some(layout)));
    crate::view::test_support::commit_child(&mut arena, parent, sized(40.0, 20.0, None));
    let key = crate::view::test_support::commit_child(&mut arena, parent, Box::new(text_area));
    arena.with_element_taken(key, |el, _| {
        el.as_any_mut()
            .downcast_mut::<TextArea>()
            .unwrap()
            .set_self_node_key(key);
    });
    crate::view::test_support::measure_and_place(
        &mut arena,
        parent,
        LayoutConstraints {
            max_width: 200.0,
            max_height: 100.0,
            viewport_width: 200.0,
            viewport_height: 100.0,
            percent_base_width: Some(200.0),
            percent_base_height: Some(100.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 200.0,
            available_height: 100.0,
            viewport_width: 200.0,
            viewport_height: 100.0,
            percent_base_width: Some(200.0),
            percent_base_height: Some(100.0),
        },
    );
    (arena, parent, key)
}

fn frame(arena: &NodeArena, key: NodeKey) -> [f32; 4] {
    let snapshot = arena.get(key).unwrap().element.box_model_snapshot();
    [snapshot.x, snapshot.y, snapshot.width, snapshot.height]
}

fn max_scroll(arena: &NodeArena, key: NodeKey) -> (f32, f32) {
    let node = arena.get(key).unwrap();
    node.element
        .as_any()
        .downcast_ref::<TextArea>()
        .unwrap()
        .max_scroll()
}

#[test]
fn text_area_fills_a_column_and_takes_clicks_below_its_text() {
    let column = Layout::flex().column();
    let (arena, parent, key) = lay_out(column.into(), "short", true, 1.0);
    assert_eq!(frame(&arena, key), [0.0, 20.0, 200.0, 80.0]);
    assert_eq!(hit_test(&arena, parent, 150.0, 90.0), Some(key));
}

#[test]
fn text_area_in_a_column_is_as_high_as_its_text() {
    let column = Layout::flex().column();
    let (arena, _, key) = lay_out(column.into(), "short", true, 0.0);
    let [.., width, line] = frame(&arena, key);
    assert_eq!(width, 200.0);
    assert!(line > 10.0 && line < 30.0, "{line}");

    // More of it than fits is for the column to scroll.
    let (arena, _, key) = lay_out(column.into(), "a\nb\nc\nd\ne\nf", true, 0.0);
    assert_eq!(frame(&arena, key)[3], 6.0 * line);
}

#[test]
fn text_area_with_more_lines_than_a_column_has_room_for_scrolls() {
    let column = Layout::flex().column();
    let (arena, _, key) = lay_out(column.into(), &"line\n".repeat(20), true, 1.0);
    assert_eq!(frame(&arena, key), [0.0, 20.0, 200.0, 80.0]);
    assert!(max_scroll(&arena, key).1 > 200.0);
}

#[test]
fn text_area_in_a_row_wraps_at_the_width_that_is_left() {
    let row = Layout::flex().row();
    let (arena, _, key) = lay_out(row.into(), LONG, true, 1.0);
    let [x, _, width, _] = frame(&arena, key);
    assert!(
        (x - 40.0).abs() < 0.01 && (width - 160.0).abs() < 0.01,
        "{x} {width}"
    );
    // What a line hangs over its end with is space.
    assert!(
        max_scroll(&arena, key).0 < 8.0,
        "{:?}",
        max_scroll(&arena, key)
    );
}

#[test]
fn text_area_that_does_not_wrap_scrolls_in_the_width_that_is_left() {
    let row = Layout::flex().row();
    let (arena, _, key) = lay_out(row.into(), LONG, false, 1.0);
    let [x, _, width, _] = frame(&arena, key);
    assert!(
        (x - 40.0).abs() < 0.01 && (width - 160.0).abs() < 0.01,
        "{x} {width}"
    );
    assert!(max_scroll(&arena, key).0 > 100.0);
}
