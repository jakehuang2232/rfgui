use super::*;

#[test]
fn retained_scroll_content_subtree_offset_allows_absolute_descendants_and_fails_closed() {
    let mut content = Element::new_with_id(91_000, 10.25, 20.75, 200.0, 160.0);
    let mut content_style = Style::new();
    content_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    content_style.insert(
        PropertyId::Position,
        ParsedValue::position(Position::absolute().left(Length::px(10.25))),
    );
    content.apply_style(content_style);
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(content));

    let mut absolute_child = Element::new_with_id(91_001, 30.0, 40.0, 20.0, 20.0);
    let mut child_style = Style::new();
    child_style.insert(
        PropertyId::Position,
        ParsedValue::position(Position::absolute().left(Length::px(30.0))),
    );
    absolute_child.apply_style(child_style);
    commit_child(&mut arena, root, Box::new(absolute_child));

    let offset = arena
        .get(root)
        .unwrap()
        .element
        .as_any()
        .downcast_ref::<Element>()
        .unwrap()
        .exact_retained_scroll_content_subtree_recording_offset([4.0, 8.0]);
    assert_eq!(offset, Some([3.75, 8.25]));

    let mut scroll_style = Style::new();
    scroll_style.insert(
        PropertyId::ScrollDirection,
        ParsedValue::ScrollDirection(ScrollDirection::Both),
    );
    let mut node = arena.get_mut(root).unwrap();
    let content = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
    content.apply_style(scroll_style);
    assert!(
        content
            .exact_retained_scroll_content_subtree_recording_offset([4.0, 8.0])
            .is_none()
    );

    let mut non_scroll_style = Style::new();
    non_scroll_style.insert(
        PropertyId::ScrollDirection,
        ParsedValue::ScrollDirection(ScrollDirection::None),
    );
    content.apply_style(non_scroll_style);
    content.set_resolved_transform_for_test(Some(Mat4::IDENTITY));
    assert!(
        content
            .exact_retained_scroll_content_subtree_recording_offset([4.0, 8.0])
            .is_none()
    );
}

#[test]
fn vertical_scroll_container_does_not_expand_auto_height_flex_row_child() {
    let mut parent = Element::new(0.0, 0.0, 120.0, 120.0);
    let mut parent_style = Style::new();
    parent_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(
            Layout::flow()
                .column()
                .no_wrap()
                .cross_size(CrossSize::Stretch)
                .into(),
        ),
    );
    parent_style.insert(PropertyId::Width, ParsedValue::Length(Length::px(120.0)));
    parent_style.insert(PropertyId::Height, ParsedValue::Length(Length::px(120.0)));
    parent_style.insert(
        PropertyId::ScrollDirection,
        ParsedValue::ScrollDirection(crate::style::ScrollDirection::Vertical),
    );
    parent.apply_style(parent_style);

    let mut row_child = Element::new(0.0, 0.0, 0.0, 0.0);
    let mut row_style = Style::new();
    row_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flex().row().into()),
    );
    row_style.insert(
        PropertyId::Width,
        ParsedValue::Length(Length::percent(100.0)),
    );
    row_child.apply_style(row_style);

    let mut arena = new_test_arena();
    let parent_key = commit_element(&mut arena, Box::new(parent));
    let row_key = commit_child(&mut arena, parent_key, Box::new(row_child));
    let _ = commit_child(
        &mut arena,
        row_key,
        Box::new(Element::new(0.0, 0.0, 40.0, 24.0)),
    );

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

    let row_snapshot = nth_child_snapshot(&arena, parent_key, 0);
    assert!((row_snapshot.height - 24.0).abs() < 0.01);
    let parent_ref = crate::view::test_support::get_element::<Element>(&arena, parent_key);
    assert!((parent_ref.layout_state.content_size.height - 24.0).abs() < 0.01);
}

#[test]
fn flow_cross_size_stretch_aligns_using_current_then_final_cross_size() {
    for align in [Align::Center, Align::End] {
        let mut parent = Element::new(0.0, 0.0, 320.0, 140.0);
        let mut parent_style = Style::new();
        parent_style.insert(
            PropertyId::Layout,
            ParsedValue::Layout(
                Layout::flow()
                    .row()
                    .no_wrap()
                    .align(Align::Start)
                    .cross_size(CrossSize::Fit)
                    .into(),
            ),
        );
        parent_style.insert(PropertyId::Width, ParsedValue::Length(Length::px(320.0)));
        parent_style.insert(PropertyId::Height, ParsedValue::Length(Length::px(140.0)));
        parent.apply_style(parent_style);

        let mut tall = Element::new(0.0, 0.0, 120.0, 100.0);
        let mut tall_style = Style::new();
        tall_style.insert(PropertyId::Width, ParsedValue::Length(Length::px(120.0)));
        tall_style.insert(PropertyId::Height, ParsedValue::Length(Length::px(100.0)));
        tall.apply_style(tall_style);

        let mut stretched = Element::new(0.0, 0.0, 120.0, 0.0);
        let mut stretched_style = Style::new();
        stretched_style.insert(PropertyId::Width, ParsedValue::Length(Length::px(120.0)));
        stretched_style.insert(
            PropertyId::Transition,
            ParsedValue::Transition(Transition::new(TransitionProperty::Height, 180).into()),
        );
        stretched.apply_style(stretched_style);

        let mut arena = new_test_arena();
        let parent_key = commit_element(&mut arena, Box::new(parent));
        let _ = commit_child(&mut arena, parent_key, Box::new(tall));
        let stretched_key = commit_child(&mut arena, parent_key, Box::new(stretched));
        let _ = commit_child(
            &mut arena,
            stretched_key,
            Box::new(Element::new(0.0, 0.0, 120.0, 40.0)),
        );

        let constraints = LayoutConstraints {
            max_width: 320.0,
            max_height: 140.0,
            viewport_width: 320.0,
            viewport_height: 140.0,
            percent_base_width: Some(320.0),
            percent_base_height: Some(140.0),
        };
        let placement = LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 320.0,
            available_height: 140.0,
            viewport_width: 320.0,
            viewport_height: 140.0,
            percent_base_width: Some(320.0),
            percent_base_height: Some(140.0),
        };
        measure_and_place(&mut arena, parent_key, constraints, placement);
        let _ = crate::view::test_support::get_element_mut::<Element>(&arena, stretched_key)
            .take_layout_transition_requests();

        let mut next_parent_style = Style::new();
        next_parent_style.insert(
            PropertyId::Layout,
            ParsedValue::Layout(
                Layout::flow()
                    .row()
                    .no_wrap()
                    .align(align)
                    .cross_size(CrossSize::Stretch)
                    .into(),
            ),
        );
        next_parent_style.insert(PropertyId::Width, ParsedValue::Length(Length::px(320.0)));
        next_parent_style.insert(PropertyId::Height, ParsedValue::Length(Length::px(140.0)));
        crate::view::test_support::get_element_mut::<Element>(&arena, parent_key)
            .apply_style(next_parent_style);
        arena.with_element_taken(parent_key, |el, a| el.measure(constraints, a));
        {
            let parent_ref = crate::view::test_support::get_element::<Element>(&arena, parent_key);
            assert_eq!(
                parent_ref.computed_style.layout_axis_cross_size(),
                CrossSize::Stretch
            );
        }
        {
            let stretched_ref =
                crate::view::test_support::get_element::<Element>(&arena, stretched_key);
            assert!(stretched_ref.flex_props().allows_cross_stretch(true));
        }
        arena.with_element_taken(parent_key, |el, a| el.place(placement, a));

        let stretched_snapshot = child_snapshot(&arena, stretched_key);
        let expected_animated_y = match align {
            Align::Start => 0.0,
            Align::Center => 50.0,
            Align::End => 100.0,
        };

        assert!(
            (stretched_snapshot.y - expected_animated_y).abs() < 0.01,
            "stretched child should align using current animated height for {align:?}, got y={}, expected {}",
            stretched_snapshot.y,
            expected_animated_y
        );
        assert!(
            (stretched_snapshot.height - 40.0).abs() < 0.01,
            "stretched child should still render previous height during animation for {align:?}, got h={}",
            stretched_snapshot.height
        );

        crate::view::test_support::get_element_mut::<Element>(&arena, stretched_key)
            .set_layout_transition_height(100.0);

        arena.with_element_taken(parent_key, |el, a| el.place(placement, a));

        {
            let mut stretched_mut =
                crate::view::test_support::get_element_mut::<Element>(&arena, stretched_key);
            stretched_mut.layout_transition.make_mut().override_height = None;
            stretched_mut.layout_transition.make_mut().target_height = None;
        }

        arena.with_element_taken(parent_key, |el, a| el.place(placement, a));

        let stretched_snapshot = child_snapshot(&arena, stretched_key);
        let expected_final_y = match align {
            Align::Start => 0.0,
            Align::Center => 20.0,
            Align::End => 40.0,
        };
        assert!(
            (stretched_snapshot.y - expected_final_y).abs() < 0.01,
            "stretched child should align using final cross size after animation for {align:?}, got y={}, expected {}",
            stretched_snapshot.y,
            expected_final_y
        );
    }
}

/// The thumb starts and ends on physical pixels, inside its track, wherever
/// the contents are scrolled to.
#[test]
fn scrollbar_thumbs_stay_on_the_pixel_grid() {
    let viewport = Rect {
        x: 0.0,
        y: 0.0,
        width: 200.0,
        height: 151.3,
    };
    for scale in [1.0, 1.5, 2.0] {
        for content in [160.0, 700.0, 100_000.0] {
            let max = content - viewport.height;
            for step in 0..=20 {
                let offset = max * step as f32 / 20.0;
                let (track, thumb) = canonical_vertical_scrollbar_geometry(
                    viewport,
                    content,
                    offset,
                    false,
                    ScrollbarLook::HIDDEN,
                    scale,
                )
                .expect("the contents overflow");
                let case = format!("scale {scale}, contents {content}, offset {offset}");
                let is_whole = |value: f32| (value * scale - (value * scale).round()).abs() < 1e-3;
                assert!(is_whole(thumb.height), "{case}");
                assert!(step == 20 || is_whole(thumb.y - track.y), "{case}");
                assert!(thumb.height >= SCROLLBAR_MIN_THUMB, "{case}");
                assert!(thumb.y >= track.y, "{case}");
                let left = track.y + track.height - (thumb.y + thumb.height);
                assert!(left > -1e-3, "{case}");
                assert!(step != 20 || left * scale < 1.0, "{case}");
            }
        }
    }
}

fn scroller(direction: ScrollDirection, content: [f32; 2]) -> Element {
    let mut element = Element::new(0.0, 0.0, 100.0, 80.0);
    let mut style = Style::new();
    style.insert(
        PropertyId::ScrollDirection,
        ParsedValue::ScrollDirection(direction),
    );
    element.apply_style(style);
    element.layout_state.layout_inner_size = Size {
        width: 100.0,
        height: 80.0,
    };
    element.layout_state.content_size = Size {
        width: content[0],
        height: content[1],
    };
    element
}

/// The opacity of the x and y scrollbar in the frame at `now`.
fn scrollbars_at(element: &mut Element, now: Instant) -> [f32; 2] {
    element.tick_post_layout_animation_frame(now);
    ScrollbarAxis::BOTH.map(|axis| element.scroll.scrollbars.look(axis).opacity)
}

#[test]
fn scrolling_shows_the_scrollbar_of_the_axis_it_moves_along() {
    use crate::time::Duration;
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let mut element = scroller(ScrollDirection::Both, [300.0, 400.0]);

    element.set_hovered(true);
    assert!(element.post_layout_animation_is_noop());
    element.restore_scroll_offset((10.0, 10.0));
    assert_eq!(scrollbars_at(&mut element, start), [0.0, 0.0]);

    // The user, then the app. Each axis counts from its own latest move.
    assert!(element.scroll_by(0.0, 20.0));
    assert_eq!(scrollbars_at(&mut element, start), [0.0, 1.0]);
    element.set_scroll_offset((50.0, 30.0));
    assert_eq!(scrollbars_at(&mut element, after(400)), [1.0, 1.0]);
    assert_eq!(scrollbars_at(&mut element, after(625)), [1.0, 0.5]);
    assert_eq!(scrollbars_at(&mut element, after(800)), [1.0, 0.0]);
    assert_eq!(scrollbars_at(&mut element, after(1150)), [0.0, 0.0]);
    assert!(element.post_layout_animation_is_noop());

    // At the end of the contents there is nothing to show.
    element.restore_scroll_offset((0.0, 0.0));
    assert!(!element.scroll_by(0.0, -5.0));
    assert_eq!(scrollbars_at(&mut element, after(3000)), [0.0, 0.0]);

    // The contents fit by the time of the frame.
    let mut element = scroller(ScrollDirection::Vertical, [100.0, 400.0]);
    element.scroll_by(0.0, 20.0);
    element.layout_state.content_size.height = 40.0;
    assert_eq!(scrollbars_at(&mut element, start), [0.0, 0.0]);
    assert!(element.post_layout_animation_is_noop());
}

#[test]
fn a_scrollbar_holds_while_dragged_or_pointed_at_but_not_when_hidden() {
    use crate::time::Duration;
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let mut element = scroller(ScrollDirection::Vertical, [100.0, 400.0]);
    let hit = |element: &Element| element.is_on_scrollbar(99.0, 40.0);
    assert!(!hit(&element));

    element.scroll_by(0.0, 20.0);
    scrollbars_at(&mut element, start);
    assert!(hit(&element));
    // It takes no more than its thumb and the margins beside it.
    let thumb = |element: &Element| {
        let port = element.scroll_port((0.0, 0.0));
        element
            .scroll
            .scrollbars
            .geometry(&port)
            .vertical_thumb
            .unwrap()
    };
    assert_eq!((thumb(&element).x, thumb(&element).width), (91.0, 6.0));
    assert!(element.is_on_scrollbar(88.0, 0.0));
    assert!(!element.is_on_scrollbar(87.0, 0.0));
    let scrollbars = &mut element.scroll.make_mut().scrollbars;
    assert!(scrollbars.point_at(Some((ScrollbarAxis::Vertical, Hold::On))));
    scrollbars_at(&mut element, after(1000));
    assert_eq!(scrollbars_at(&mut element, after(5000)), [0.0, 1.0]);
    assert_eq!((thumb(&element).x, thumb(&element).width), (86.0, 11.0));
    assert!(element.is_on_scrollbar(83.0, 0.0));
    assert!(!element.is_on_scrollbar(82.0, 0.0));
    element.leave_scrollbar();
    assert_eq!(scrollbars_at(&mut element, after(9000)), [0.0, 1.0]);
    assert_eq!(scrollbars_at(&mut element, after(9750)), [0.0, 0.0]);
    assert!(!hit(&element));

    element.scroll.make_mut().scrollbars.drag = Some(ScrollbarDrag {
        axis: ScrollbarAxis::Vertical,
        grab_offset: 0.0,
        reanchor_on_first_move: false,
    });
    assert_eq!(scrollbars_at(&mut element, after(20_000)), [0.0, 1.0]);
    assert!(element.cancel_pointer_interaction());
    assert_eq!(scrollbars_at(&mut element, after(30_000)), [0.0, 1.0]);
    assert_eq!(scrollbars_at(&mut element, after(30_750)), [0.0, 0.0]);
}
