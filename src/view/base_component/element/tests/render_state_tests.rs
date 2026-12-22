use super::*;

#[test]
fn zero_opacity_sets_should_paint_false_but_keeps_render() {
    let mut arena = new_test_arena();
    let mut el = Element::new(0.0, 0.0, 100.0, 40.0);
    let mut style = Style::new();
    style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::hex("#112233")),
    );
    style.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.0)));
    el.apply_style(style);
    let key = commit_element(&mut arena, Box::new(el));

    measure_and_place(
        &mut arena,
        key,
        LayoutConstraints {
            max_width: 100.0,
            max_height: 40.0,
            viewport_width: 100.0,
            viewport_height: 40.0,
            percent_base_width: Some(100.0),
            percent_base_height: Some(40.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 100.0,
            available_height: 40.0,
            viewport_width: 100.0,
            viewport_height: 40.0,
            percent_base_width: Some(100.0),
            percent_base_height: Some(40.0),
        },
    );

    let el = crate::view::test_support::get_element::<Element>(&arena, key);
    assert!(el.layout_state.should_render);
    assert!(!el.core.should_paint);
}

#[test]
fn transformed_bounds_are_used_for_clip_culling() {
    let mut arena = new_test_arena();
    let mut el = Element::new(120.0, 0.0, 40.0, 40.0);
    let mut style = Style::new();
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(40.0)));
    style.insert(PropertyId::Height, ParsedValue::Length(Length::px(40.0)));
    style.set_transform(Transform::new([Translate::x(Length::px(-80.0))]));
    style.set_transform_origin(TransformOrigin::center());
    el.apply_style(style);
    let key = commit_element(&mut arena, Box::new(el));

    measure_and_place(
        &mut arena,
        key,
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
            available_width: 100.0,
            available_height: 100.0,
            viewport_width: 200.0,
            viewport_height: 100.0,
            percent_base_width: Some(100.0),
            percent_base_height: Some(100.0),
        },
    );

    let el = crate::view::test_support::get_element::<Element>(&arena, key);
    let transformed = el.transformed_frame_bounding_rect(super::super::LayoutFrame {
        x: el.layout_state.layout_position.x,
        y: el.layout_state.layout_position.y,
        width: el.layout_state.layout_size.width,
        height: el.layout_state.layout_size.height,
    });
    assert!((transformed.x - 40.0).abs() < 0.01, "{transformed:?}");
    assert!((transformed.width - 40.0).abs() < 0.01, "{transformed:?}");
    assert!(
        el.layout_state.should_render,
        "translate 後的 bounding box 已進入 parent clip，不應被提前剔除"
    );
}

#[test]
fn transparent_borderless_shadowless_element_does_not_paint_even_with_child() {
    let mut arena = new_test_arena();
    let parent = Element::new(0.0, 0.0, 120.0, 120.0);
    let parent_key = commit_element(&mut arena, Box::new(parent));

    let mut child = Element::new(0.0, 0.0, 60.0, 40.0);
    let mut child_style = Style::new();
    child_style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::hex("#ff0000")),
    );
    child.apply_style(child_style);
    let _ = commit_child(&mut arena, parent_key, Box::new(child));

    measure_and_place(
        &mut arena,
        parent_key,
        LayoutConstraints {
            max_width: 120.0,
            max_height: 120.0,
            viewport_width: 120.0,
            viewport_height: 120.0,
            percent_base_width: Some(120.0),
            percent_base_height: Some(120.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 120.0,
            available_height: 120.0,
            viewport_width: 120.0,
            viewport_height: 120.0,
            percent_base_width: Some(120.0),
            percent_base_height: Some(120.0),
        },
    );

    let parent = crate::view::test_support::get_element::<Element>(&arena, parent_key);
    assert!(parent.layout_state.should_render);
    assert!(!parent.core.should_paint);
}

/// Padding that takes the whole box leaves no content box, but the box
/// still paints its background, as in CSS.
#[test]
fn zero_inner_area_still_paints_the_box() {
    let mut arena = new_test_arena();
    let mut el = Element::new(0.0, 0.0, 20.0, 20.0);
    let mut style = Style::new();
    style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::hex("#112233")),
    );
    style.insert(
        PropertyId::PaddingLeft,
        ParsedValue::Length(Length::px(10.0)),
    );
    style.insert(
        PropertyId::PaddingRight,
        ParsedValue::Length(Length::px(10.0)),
    );
    style.insert(
        PropertyId::PaddingTop,
        ParsedValue::Length(Length::px(10.0)),
    );
    style.insert(
        PropertyId::PaddingBottom,
        ParsedValue::Length(Length::px(10.0)),
    );
    el.apply_style(style);
    let key = commit_element(&mut arena, Box::new(el));

    measure_and_place(
        &mut arena,
        key,
        LayoutConstraints {
            max_width: 20.0,
            max_height: 20.0,
            viewport_width: 20.0,
            viewport_height: 20.0,
            percent_base_width: Some(20.0),
            percent_base_height: Some(20.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 20.0,
            available_height: 20.0,
            viewport_width: 20.0,
            viewport_height: 20.0,
            percent_base_width: Some(20.0),
            percent_base_height: Some(20.0),
        },
    );

    let el = crate::view::test_support::get_element::<Element>(&arena, key);
    assert_eq!(el.layout_state.layout_inner_size.width, 0.0);
    assert_eq!(el.layout_state.layout_inner_size.height, 0.0);
    assert!(el.layout_state.should_render);
    assert!(el.core.should_paint);
}
