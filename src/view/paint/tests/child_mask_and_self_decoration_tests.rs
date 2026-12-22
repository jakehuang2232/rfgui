use super::*;

#[test]
fn retained_child_mask_keeps_window_like_overflow_handles_outside_mask_scope() {
    let mut root_element = leaf_element(0x6d30, Color::rgb(40, 80, 160), 1.0, false);
    let mut rounded = Style::new();
    rounded.set_border_radius(BorderRadius::uniform(Length::px(12.0)));
    root_element.apply_style(rounded);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(root_element));
    let content = commit_child(
        &mut arena,
        root,
        Box::new(leaf_element(0x6d31, Color::rgb(20, 180, 40), 1.0, false)),
    );
    let mut handles = Vec::new();
    for index in 0..8 {
        let mut handle = leaf_element(0x6d40 + index, Color::rgb(220, 80, 30), 1.0, false);
        let mut style = Style::new();
        style.insert(
            PropertyId::Position,
            ParsedValue::position(
                Position::absolute()
                    .left(Length::px(index as f32 * 5.0))
                    .top(Length::px(index as f32 * 3.0))
                    .clip(ClipMode::AnchorParent),
            ),
        );
        handle.apply_style(style);
        handles.push(commit_child(&mut arena, root, Box::new(handle)));
    }

    let (measure, place) = constraints();
    measure_and_place(&mut arena, root, measure, place);
    // Layout derives `should_paint`, so make the first resize handle
    // event-only after layout. It must still retain canonical coverage.
    arena
        .get_mut(handles[0])
        .unwrap()
        .element
        .as_any_mut()
        .downcast_mut::<Element>()
        .unwrap()
        .set_should_paint_for_test(false);
    let (properties, generations) = sync_identity(&arena, &[root]);
    let artifact = record_with_checked_metadata(&arena, &[root], &properties, &generations);
    let root_owner = artifact.owner_nodes.iter().find(|it| it.owner == root);
    assert!(root_owner.unwrap().child_clip.is_some());
    let index_of = |owner| {
        let mut chunks = artifact.chunks.iter();
        chunks.position(|chunk| chunk.owner == owner)
    };
    let content = index_of(content).expect("in-scope content records");
    for &handle in &handles {
        let handle = index_of(handle).expect("overflow handles stay covered");
        assert!(handle > content);
    }
    let hidden = &artifact.chunks[index_of(handles[0]).unwrap()];
    assert!(hidden.op_range.is_empty());
}
