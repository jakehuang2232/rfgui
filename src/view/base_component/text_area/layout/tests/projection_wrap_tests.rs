use super::*;

/// The box around a projected word that no line is wide enough for starts on
/// the line the word does.
#[test]
fn a_long_projected_word_wraps_inside_the_text_area() {
    let max_width = 160.0;
    let (arena, root) = projection_chip_text_area(
        "{{USERAAAAASSZZsdc_ID_USERAAAAASSZZsdc_ID}}",
        max_width,
        240.0,
        true,
    );
    let segment = first_projection_segment(&arena, root);
    let boxes = arena.get(segment).unwrap().element.box_model_snapshot();
    assert!(
        boxes.x >= 0.0 && boxes.x + boxes.width <= max_width + 0.5,
        "the projection must stay inside the text area, x={} width={}",
        boxes.x,
        boxes.width,
    );
    assert!(first_projection_text_line_count(&arena, segment) > 1);
}

#[test]
fn projected_text_stays_on_one_line_when_auto_wrap_disabled() {
    let (arena, root) = projection_chip_text_area(
        "{{USERAAAAASSZZsdc_ID_USERAAAAASSZZsdc_ID}}",
        160.0,
        240.0,
        false,
    );
    let segment = first_projection_segment(&arena, root);
    assert_eq!(first_projection_text_line_count(&arena, segment), 1);
}

#[test]
fn projected_text_breaks_with_the_text_around_it() {
    let (arena, root) = projection_chip_text_area("hello there you are", 160.0, 240.0, true);
    let segment = first_projection_segment(&arena, root);
    let root_node = arena.get(root).unwrap();
    let area = root_node
        .element
        .as_any()
        .downcast_ref::<TextArea>()
        .unwrap();
    let package = area.unified_inline_ifc_render_package(&arena).unwrap();

    // "pre hello there" and "you are post".
    let boxes = package.child_layout_rects(segment);
    let [first, second] = boxes[..] else {
        panic!("the projection is on two lines: {boxes:?}");
    };
    let [before, after] = [0, 2].map(|index| {
        let rects = package.child_layout_rects(area.children[index]);
        rects[0]
    });
    assert_eq!(first.x, before.x + before.width);
    assert_eq!(second.x, 0.0);
    assert_eq!(after.x, second.x + second.width);

    let caret = |char_index| {
        let map = crate::view::base_component::text_area::caret_map::CaretNavigationMap::build(
            area, &arena,
        );
        map.caret_stop_for_char(
            char_index,
            crate::view::base_component::text_area::caret_map::CaretAffinity::Downstream,
        )
        .unwrap()
    };
    // Before "hello", at the edge of its box, and before "you".
    assert_eq!(caret(4).x, first.x);
    assert_eq!(caret(16).x, second.x);
    assert!(caret(16).y_top > caret(4).y_top);

    // Only where its text is does a click reach it.
    let is_projection_at = |x: f32, y: f32| {
        let mut target = hit_test(&arena, root, x, y);
        while let Some(key) = target {
            if key == segment {
                return true;
            }
            target = arena.parent_of(key);
        }
        false
    };
    assert!(is_projection_at(first.x + 2.0, first.y + 10.0));
    assert!(is_projection_at(second.x + 2.0, second.y + 10.0));
    assert!(!is_projection_at(before.x + 2.0, first.y + 10.0));
    assert!(!is_projection_at(after.x + 2.0, second.y + 10.0));
}

#[test]
fn projection_badges_do_not_overlap_following_text_runs() {
    let content = "First line with a long value that can wrap when auto wrap is enabled.{{API_HOST}}/v1/users/{{USER_ID}}/activity/with/a/very/long/path\nTail line";
    let mut text_area = TextArea::new();
    text_area.content = content.to_string();
    text_area.font_size = 14.0;
    text_area.line_height = 1.25;
    text_area.auto_wrap = true;
    text_area.on_render_handler = Some(crate::ui::on_text_area_render(move |render| {
        let ranges = [(69..81), (91..102)];
        for range in ranges {
            render.range(range.clone()).style(
                crate::view::ElementStylePropSchema {
                    padding: Some(
                        crate::style::Padding::uniform(crate::style::Length::px(0.0))
                            .x(crate::style::Length::px(20.0)),
                    ),
                    font_size: Some(crate::style::FontSize::Px(24.0)),
                    border: Some(crate::style::Border::uniform(
                        crate::style::Length::px(1.0),
                        &crate::style::Color::hex("#42566f"),
                    )),
                    ..Default::default()
                }
                .to_style(),
            );
        }
    }));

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
        LayoutConstraints {
            max_width: 360.0,
            max_height: 240.0,
            viewport_width: 360.0,
            viewport_height: 240.0,
            percent_base_width: Some(360.0),
            percent_base_height: Some(240.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 360.0,
            available_height: 240.0,
            viewport_width: 360.0,
            viewport_height: 240.0,
            percent_base_width: Some(360.0),
            percent_base_height: Some(240.0),
        },
    );

    let root_node = arena.get(root).expect("TextArea root");
    let text_area = root_node
        .element
        .as_any()
        .downcast_ref::<TextArea>()
        .unwrap();
    let mut api = None;
    let mut user = None;
    let mut users_path = None;
    let mut activity_path = None;
    for &child in &text_area.children {
        let node = arena.get(child).expect("TextArea child");
        let snapshot = node.element.box_model_snapshot();
        if let Some(segment) = node
            .element
            .as_any()
            .downcast_ref::<crate::view::base_component::text_area::TextAreaProjectionSegment>(
        ) {
            match segment.char_range() {
                range if range == (69..81) => api = Some(snapshot),
                range if range == (91..102) => user = Some(snapshot),
                _ => {}
            }
        } else if let Some(run) =
            node.element
                .as_any()
                .downcast_ref::<crate::view::base_component::text_area::TextAreaTextRun>()
        {
            if run.text == "/v1/users/" {
                users_path = Some(snapshot);
            }
            if run.text.contains("/activity/with") {
                activity_path = Some(snapshot);
            }
        }
    }

    fn assert_no_same_line_overlap(
        left: crate::view::base_component::BoxModelSnapshot,
        right: crate::view::base_component::BoxModelSnapshot,
        label: &str,
    ) {
        let vertical_overlap =
            left.y < right.y + right.height - 0.5 && right.y < left.y + left.height - 0.5;
        if vertical_overlap {
            assert!(
                right.x + 0.5 >= left.x + left.width,
                "{label} overlap: left={left:?}, right={right:?}",
            );
        }
    }

    assert_no_same_line_overlap(
        api.expect("API projection"),
        users_path.expect("/v1/users/ run"),
        "API projection and following path",
    );
    assert_no_same_line_overlap(
        user.expect("USER projection"),
        activity_path.expect("/activity run"),
        "USER projection and following path",
    );
}

#[test]
fn text_area_places_projection_tail_line_below_wrapped_rows() {
    let content = "First line with a long value that can wrap when auto wrap is enabled.{{API_HOST}}/v1/users/{{USER_ID}}/activity/with/a/very/long/path\nTail line";
    let mut text_area = TextArea::new();
    text_area.content = content.to_string();
    text_area.font_size = 14.0;
    text_area.line_height = 1.25;
    text_area.auto_wrap = true;
    text_area.on_render_handler = Some(crate::ui::on_text_area_render(move |render| {
        let ranges = [(69..81), (91..102)];
        for range in ranges {
            render.range(range.clone()).style(
                crate::view::ElementStylePropSchema {
                    padding: Some(
                        crate::style::Padding::uniform(crate::style::Length::px(0.0))
                            .x(crate::style::Length::px(20.0)),
                    ),
                    font_size: Some(crate::style::FontSize::Px(24.0)),
                    border: Some(crate::style::Border::uniform(
                        crate::style::Length::px(1.0),
                        &crate::style::Color::hex("#42566f"),
                    )),
                    ..Default::default()
                }
                .to_style(),
            );
        }
    }));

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
        LayoutConstraints {
            max_width: 360.0,
            max_height: 600.0,
            viewport_width: 360.0,
            viewport_height: 600.0,
            percent_base_width: Some(360.0),
            percent_base_height: Some(600.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 360.0,
            available_height: 600.0,
            viewport_width: 360.0,
            viewport_height: 600.0,
            percent_base_width: Some(360.0),
            percent_base_height: Some(600.0),
        },
    );

    arena.with_element_taken_ref(root, |el, arena| {
        let text_area = el.as_any().downcast_ref::<TextArea>().unwrap();
        let tail_run = text_area
            .children
            .iter()
            .copied()
            .find(|key| {
                arena.get(*key).is_some_and(|node| {
                    node.element
                        .as_any()
                        .downcast_ref::<crate::view::base_component::text_area::TextAreaTextRun>()
                        .is_some_and(|run| run.text == "Tail line")
                })
            })
            .expect("Tail line run");
        let first_child_y = arena
            .get(text_area.children[0])
            .expect("first child")
            .element
            .box_model_snapshot()
            .y;
        let tail_y = arena
            .get(tail_run)
            .expect("tail run")
            .element
            .box_model_snapshot()
            .y;
        assert!(
            tail_y > first_child_y + 1.0,
            "Tail line must be placed below the first visual row, first_y={first_child_y}, tail_y={tail_y}",
        );
    });
}

#[test]
fn typing_with_projections_keeps_caret_at_insertion_point() {
    for cursor in [10_usize, 68, 69, 70, 81, 82, 90, 91, 102, 103] {
        typing_with_projections_keeps_caret_at_insertion_point_at(cursor);
    }
}

#[test]
fn arrow_right_traverses_projection_in_reading_order() {
    for width in [342.0_f32, 300.0, 240.0, 180.0] {
        arrow_right_traverses_projection_in_reading_order_at(width);
    }
}
