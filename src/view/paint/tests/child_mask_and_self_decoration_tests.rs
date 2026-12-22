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
    let manifest = record_coverage_manifest(
        &arena,
        &[root],
        true,
        CoverageRecordingMode::FullArtifact,
        &properties,
        &generations,
    );
    let stats = manifest.stats();
    assert_eq!(stats.total_nodes, 10);

    let root_owner = manifest.owners.iter().find(|it| it.owner == root).unwrap();
    assert!(root_owner.child_clip.is_some());
    let content_index = manifest
        .items
        .iter()
        .position(|item| {
            matches!(item, PaintCoverageItem::ArtifactChunk { chunk, .. } if chunk.owner == content)
        })
        .expect("in-scope content records");
    for handle in &handles {
        let handle_index = manifest
            .items
            .iter()
            .position(|item| match item {
                PaintCoverageItem::ArtifactChunk { chunk, .. } => chunk.owner == *handle,
                PaintCoverageItem::TransparentNode { owner, .. }
                | PaintCoverageItem::CulledSubtree { owner, .. } => *owner == *handle,
            })
            .unwrap_or_else(|| panic!("overflow handle {handle:?} must remain covered"));
        assert!(handle_index > content_index);
    }
    assert!(manifest.items.iter().any(|item| matches!(
        item,
        PaintCoverageItem::ArtifactChunk {
            chunk,
            ops: Some(ops),
            ..
        } if chunk.owner == handles[0] && ops.is_empty()
    )));
}
