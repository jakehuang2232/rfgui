use super::*;

#[test]
fn plain_text_of_a_text_area_makes_no_nodes() {
    for prop in ["content", "placeholder"] {
        let tree = host_text_area_node().with_prop(prop, "hello world\nagain");
        let mut arena = crate::view::test_support::new_test_arena();
        let root = commit_rsx_tree(&mut arena, &tree)[0];
        measure_and_place(&mut arena, root, std_constraints(), std_placement());

        assert!(arena.children_of(root).is_empty());
        let text_area = crate::view::test_support::get_element::<TextArea>(&arena, root);
        let text = text_area.rects_of_text(&arena, "hello world")[0];
        let snapshot = arena.get(root).unwrap().element.box_model_snapshot();
        assert!(text.width > 0.0 && snapshot.width >= text.width - 0.5);
        assert!(text.height > 0.0 && snapshot.height >= text.height * 2.0 - 1.0);
    }
}

#[test]
fn text_area_v2_cursor_style_applies() {
    let style = ElementStylePropSchema {
        cursor: Some(Cursor::Pointer),
        ..empty_element_style()
    };
    let tree = host_text_area_node()
        .with_prop("content", "hello world")
        .with_prop("style", style);
    let mut arena = crate::view::test_support::new_test_arena();
    let roots = commit_rsx_tree(&mut arena, &tree);
    let root = *roots.first().expect("single root");
    measure_and_place(&mut arena, root, std_constraints(), std_placement());

    let root_stable_id = arena.get(root).unwrap().element.stable_id();
    let root_cursor = get_cursor_by_id(&arena, root, root_stable_id).expect("root cursor exists");
    assert_eq!(root_cursor, Cursor::Pointer);
}

#[test]
fn text_area_v2_cursor_style_cascades_to_projection_text() {
    let style = ElementStylePropSchema {
        cursor: Some(Cursor::Text),
        ..empty_element_style()
    };
    let tree = host_text_area_node()
        .with_prop("content", "aa/v1/users/bb")
        .with_prop("style", style)
        .with_prop(
            "on_render",
            crate::ui::on_text_area_render(
                |render: &mut crate::view::base_component::TextAreaRenderString| {
                    render.range(2..12).style(crate::style! {
                        padding: crate::style::Padding::uniform(crate::style::Length::Zero),
                    });
                },
            ),
        );
    let mut arena = crate::view::test_support::new_test_arena();
    let roots = commit_rsx_tree(&mut arena, &tree);
    let root = *roots.first().expect("single root");
    measure_and_place(&mut arena, root, std_constraints(), std_placement());

    let projection = arena.children_of(root)[0];
    let mut stack = arena.children_of(projection);
    let mut projection_text = None;
    while let Some(key) = stack.pop() {
        if arena
            .get(key)
            .is_some_and(|node| node.element.as_any().is::<Text>())
        {
            projection_text = Some(key);
            break;
        }
        stack.extend(arena.children_of(key));
    }
    let projection_text = projection_text.expect("projection should contain Text");
    let stable_id = arena.get(projection_text).unwrap().element.stable_id();
    let cursor = get_cursor_by_id(&arena, root, stable_id).expect("cursor exists");
    assert_eq!(cursor, Cursor::Text);
}

#[test]
fn text_area_v2_plain_run_between_projections_hit_tests_as_text_cursor() {
    let tree = host_text_area_node()
        .with_prop("content", "{{API_HOST}}/v1/users/{{USER_ID}}/activity")
        .with_prop(
            "on_render",
            crate::ui::on_text_area_render(
                |render: &mut crate::view::base_component::TextAreaRenderString| {
                    render.range(0..12).style(crate::style! {
                        padding: crate::style::Padding::uniform(crate::style::Length::Zero),
                    });
                    render.range(22..33).style(crate::style! {
                        padding: crate::style::Padding::uniform(crate::style::Length::Zero),
                    });
                },
            ),
        );
    let mut arena = crate::view::test_support::new_test_arena();
    let roots = commit_rsx_tree(&mut arena, &tree);
    let root = *roots.first().expect("single root");
    measure_and_place(&mut arena, root, std_constraints(), std_placement());

    let at = {
        let text_area = crate::view::test_support::get_element::<TextArea>(&arena, root);
        text_area.rects_of_text(&arena, "/v1/users/")[0]
    };
    let target = hit_test(&arena, root, at.x + at.width * 0.5, at.y + at.height * 0.5);
    let target = target.expect("hit-test should find the text between the projections");
    assert_eq!(target, root);
    let stable_id = arena.get(target).unwrap().element.stable_id();
    let cursor = get_cursor_by_id(&arena, root, stable_id).expect("cursor exists");
    assert_eq!(cursor, Cursor::Text);
}

#[test]
fn text_area_v2_projection_applies_on_first_measure() {
    let tree = host_text_area_node()
        .with_prop("content", "abXYZcd")
        .with_prop(
            "on_render",
            crate::ui::on_text_area_render(
                |render: &mut crate::view::base_component::TextAreaRenderString| {
                    render.range(2..5).style(crate::style! {
                        padding: crate::style::Padding::uniform(crate::style::Length::Zero),
                    });
                },
            ),
        );
    let mut arena = crate::view::test_support::new_test_arena();
    let roots = commit_rsx_tree(&mut arena, &tree);
    let root = *roots.first().expect("single root");
    measure_and_place(&mut arena, root, std_constraints(), std_placement());

    let children = arena.children_of(root);
    assert_eq!(children.len(), 1);
    assert!(
        subtree_has_text_descendant(&arena, children[0]),
        "projection subtree should contain the projected Text on the first frame",
    );
}

#[test]
fn text_area_incremental_max_length_normalizes_existing_content() {
    let tree = host_text_area_node().with_prop("content", "abcdef");
    let mut arena = crate::view::test_support::new_test_arena();
    let roots = commit_rsx_tree(&mut arena, &tree);
    let root = *roots.first().expect("single root");
    let viewport_style = crate::style::Style::new();
    let ctx = crate::view::fiber_work::ApplyContext {
        viewport_style: &viewport_style,
        viewport_width: 800.0,
        viewport_height: 600.0,
    };

    arena.with_element_taken(root, |element, arena_ref| {
        {
            let text_area = element
                .as_any_mut()
                .downcast_mut::<TextArea>()
                .expect("TextArea root");
            text_area.cursor_char = 6;
            text_area.selection_anchor_char = Some(1);
            text_area.selection_focus_char = Some(6);
            text_area.ime_preedit = "pending".to_string();
            text_area.ime_preedit_cursor = Some((7, 7));
        }
        element.apply_prop(
            arena_ref,
            root,
            &ctx,
            "max_length",
            crate::ui::PropValue::I64(3),
        );
    });

    let root_node = arena.get(root).expect("TextArea root");
    let text_area = root_node
        .element
        .as_any()
        .downcast_ref::<TextArea>()
        .expect("TextArea root");
    assert_eq!(text_area.content, "abc");
    assert_eq!(text_area.cursor_char, 3);
    assert_eq!(text_area.selection_anchor_char, None);
    assert_eq!(text_area.selection_focus_char, None);
    assert!(text_area.ime_preedit.is_empty());
    assert_eq!(text_area.ime_preedit_cursor, None);
}

#[test]
fn text_area_v2_no_content_no_placeholder_has_no_children() {
    let tree = host_text_area_node();
    let mut arena = crate::view::test_support::new_test_arena();
    let roots = commit_rsx_tree(&mut arena, &tree);
    let root = *roots.first().expect("single root");
    measure_and_place(&mut arena, root, std_constraints(), std_placement());

    assert!(arena.children_of(root).is_empty());
}

// ---------------------------------------------------------------------------
// Phase 6b regression: a downstream-style custom host that implements
// `HostBuilder` (no `RsxTag` boilerplate) gets dispatched through
// `host_builder_node` without any change to renderer_adapter.
// ---------------------------------------------------------------------------
