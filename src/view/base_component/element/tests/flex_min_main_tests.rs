//! The minimum along the line of a flex container is a limit for its children,
//! and not the size that they start from.

use super::*;
use crate::style::{Flex, flex};

fn px(v: f32) -> ParsedValue {
    ParsedValue::Length(Length::px(v))
}

struct Item {
    size: Option<f32>,
    content: f32,
    min: Option<f32>,
    flex: Flex,
}

fn item(content: f32, min: Option<f32>, flex: Flex) -> Item {
    Item {
        size: None,
        content,
        min,
        flex,
    }
}

/// What the items measure along a line of `room`. If `nested`, they are in a
/// line of their own size in there.
fn sizes(is_row: bool, room: f32, nested: bool, items: &[Item]) -> Vec<f32> {
    let (main, cross, min_main) = if is_row {
        (PropertyId::Width, PropertyId::Height, PropertyId::MinWidth)
    } else {
        (PropertyId::Height, PropertyId::Width, PropertyId::MinHeight)
    };
    let line = || {
        let flex = Layout::flex();
        ParsedValue::Layout(if is_row { flex.row() } else { flex.column() }.into())
    };
    let new = |style: Style| {
        let mut element = Element::new(0.0, 0.0, 0.0, 0.0);
        element.apply_style(style);
        Box::new(element)
    };
    let mut style = Style::new();
    style.insert(PropertyId::Layout, line());
    style.insert(main, px(room));
    style.insert(cross, px(100.0));
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, new(style));
    let mut parent = root;
    if nested {
        let mut style = Style::new();
        style.insert(PropertyId::Layout, line());
        parent = commit_child(&mut arena, root, new(style));
    }
    for item in items {
        let mut style = Style::new();
        style.insert(PropertyId::Layout, line());
        style.insert(PropertyId::Width, ParsedValue::Auto);
        style.insert(PropertyId::Height, ParsedValue::Auto);
        style.insert(PropertyId::Flex, ParsedValue::Flex(item.flex));
        if let Some(size) = item.size {
            style.insert(main, px(size));
        }
        if let Some(min) = item.min {
            style.insert(min_main, px(min));
        }
        let key = commit_child(&mut arena, parent, new(style));
        let mut style = Style::new();
        style.insert(main, px(item.content));
        style.insert(cross, px(20.0));
        style.insert(PropertyId::Flex, ParsedValue::Flex(flex().shrink(0.0)));
        commit_child(&mut arena, key, new(style));
    }
    let constraints = LayoutConstraints {
        max_width: 800.0,
        max_height: 800.0,
        viewport_width: 800.0,
        viewport_height: 800.0,
        percent_base_width: Some(800.0),
        percent_base_height: Some(800.0),
    };
    let placement = LayoutPlacement {
        parent_x: 0.0,
        parent_y: 0.0,
        visual_offset_x: 0.0,
        visual_offset_y: 0.0,
        available_width: 800.0,
        available_height: 800.0,
        viewport_width: 800.0,
        viewport_height: 800.0,
        percent_base_width: Some(800.0),
        percent_base_height: Some(800.0),
    };
    measure_and_place(&mut arena, root, constraints, placement);
    (0..items.len())
        .map(|index| {
            let snapshot = nth_child_snapshot(&arena, parent, index);
            if is_row {
                snapshot.width
            } else {
                snapshot.height
            }
        })
        .collect()
}

fn check(room: f32, nested: bool, items: &[Item], expected: &[f32]) {
    for is_row in [true, false] {
        let sizes = sizes(is_row, room, nested, items);
        let fits = std::iter::zip(&sizes, expected).all(|(a, b)| (a - b).abs() < 0.01);
        assert!(
            fits,
            "row {is_row}, room {room}: {sizes:?} instead of {expected:?}"
        );
    }
}

#[test]
fn a_minimum_does_not_make_an_item_smaller() {
    for nested in [false, true] {
        check(400.0, nested, &[item(60.0, Some(24.0), flex())], &[60.0]);
        let rigid = flex().shrink(0.0);
        check(400.0, nested, &[item(60.0, Some(24.0), rigid)], &[60.0]);
        check(400.0, nested, &[item(60.0, Some(0.0), flex())], &[60.0]);
        check(400.0, nested, &[item(60.0, Some(100.0), flex())], &[100.0]);
    }
    let growing = |min| {
        [
            item(60.0, min, flex().grow(1.0)),
            item(20.0, min, flex().grow(1.0)),
        ]
    };
    check(200.0, false, &growing(None), &[120.0, 80.0]);
    check(200.0, false, &growing(Some(0.0)), &[120.0, 80.0]);
}

#[test]
fn an_item_shrinks_down_to_its_minimum() {
    check(40.0, false, &[item(60.0, Some(24.0), flex())], &[40.0]);
    check(10.0, false, &[item(60.0, Some(24.0), flex())], &[24.0]);
    let rigid = flex().shrink(0.0);
    check(40.0, false, &[item(60.0, Some(24.0), rigid)], &[60.0]);
    let two = || {
        [
            item(90.0, Some(24.0), flex()),
            item(30.0, Some(24.0), flex()),
        ]
    };
    check(100.0, false, &two(), &[75.0, 25.0]);
    check(80.0, false, &two(), &[56.0, 24.0]);
}

#[test]
fn an_item_with_a_minimum_shrinks_before_the_others() {
    let line = || {
        let sized = Item {
            size: Some(50.0),
            ..item(10.0, None, flex())
        };
        let last = item(300.0, Some(24.0), flex().grow(1.0));
        [item(60.0, None, flex()), sized, last]
    };
    check(200.0, false, &line(), &[60.0, 50.0, 90.0]);
    check(114.0, false, &line(), &[60.0, 30.0, 24.0]);
}
