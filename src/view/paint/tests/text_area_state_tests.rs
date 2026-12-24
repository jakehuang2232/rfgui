use super::*;

#[test]
fn placeholder_and_multiline_text_record_glyphs() {
    for (content, placeholder) in [("", "placeholder text"), ("first\nsecond", "")] {
        let (arena, roots, root) =
            prepared_plain_text_area_tree_with(content, placeholder, 108.0, [7.25, 11.75]);
        let (properties, generations) = sync_identity(&arena, &roots);
        let artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
        let chunks: Vec<_> = artifact.chunks.iter().map(|chunk| chunk.id).collect();
        let [glyphs] = chunks.as_slice() else {
            panic!("one chunk of glyphs: {chunks:?}");
        };
        assert_eq!(
            (glyphs.owner, glyphs.role),
            (root, PaintChunkRole::TextGlyphs)
        );
    }
}

#[test]
fn an_empty_text_area_records_nothing() {
    let (arena, roots, root) = prepared_plain_text_area_tree("");
    let (properties, generations) = sync_identity(&arena, &roots);
    take_full_artifact_record_count();
    let artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
    assert!(artifact.chunks.is_empty());
    assert!(artifact.ops.is_empty());
    assert_eq!(take_full_artifact_record_count(), 0);
    assert!(arena.children_of(root).is_empty());
}

#[test]
fn plain_text_area_paint_neutral_transient_states_remain_recordable() {
    for case in [
        "pointer",
        "pending_scroll",
        "realized_zero_projection_handler",
    ] {
        let (arena, roots, root) = prepared_plain_text_area_tree("state matrix");
        {
            let mut node = arena.get_mut(root).unwrap();
            let text_area = node
                .element
                .as_any_mut()
                .downcast_mut::<TextArea>()
                .unwrap();
            match case {
                "pointer" => text_area.pointer_selecting = true,
                "pending_scroll" => text_area.pending_caret_scroll = true,
                "realized_zero_projection_handler" => {
                    text_area.on_render_handler =
                        Some(crate::ui::on_text_area_render(|_render| {}));
                }
                _ => unreachable!(),
            }
        }
        let (properties, generations) = sync_identity(&arena, &roots);
        let artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
        assert!(
            artifact.chunks.iter().any(|chunk| {
                chunk.owner == root && chunk.id.role == PaintChunkRole::TextGlyphs
            })
        );
    }
}

#[test]
fn plain_text_area_live_empty_ignores_stale_package() {
    let (mut arena, roots, root) = prepared_plain_text_area_tree("clear me");
    arena.with_element_taken(root, |element, _arena| {
        element
            .as_any_mut()
            .downcast_mut::<TextArea>()
            .unwrap()
            .set_text(String::new());
    });
    let (_, place) = constraints();
    // Another width would drop what the text left behind.
    let measure = crate::view::test_support::get_element::<TextArea>(&arena, root)
        .last_measure_constraints
        .unwrap();
    measure_and_place(&mut arena, root, measure, place);
    settle_plain_text_area(&arena, root);
    let text_area_node = arena.get(root).unwrap();
    let text_area = text_area_node
        .element
        .as_any()
        .downcast_ref::<TextArea>()
        .unwrap();
    assert!(text_area.last_unified_apply.get().is_some());
    let capability = text_area.shadow_paint_recording_capability(
        &arena,
        false,
        &PaintRecordingContext::default(),
    );
    assert_eq!(
        capability,
        ShadowPaintRecordingCapability::Recordable,
        "children={:?} children_dirty={} local={:?} arena={:?} pending={}",
        text_area.children,
        text_area.children_dirty,
        text_area.dirty_flags,
        arena.arena_local_dirty(root),
        text_area.pending_caret_scroll,
    );
    drop(text_area_node);

    let (properties, generations) = sync_identity(&arena, &roots);
    let artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
    assert!(artifact.ops.is_empty());
}

#[test]
fn text_area_leaf_deferred_records_and_orphan_run_is_transparent() {
    let (arena, _roots, root) = prepared_plain_text_area_tree("boundary");
    let root_node = arena.get(root).unwrap();
    let text_area = root_node
        .element
        .as_any()
        .downcast_ref::<TextArea>()
        .unwrap();
    assert_eq!(
        text_area.shadow_paint_recording_capability(
            &arena,
            true,
            &PaintRecordingContext::default(),
        ),
        ShadowPaintRecordingCapability::Recordable
    );
    drop(root_node);

    let mut standalone = new_test_arena();
    let run = commit_element(
        &mut standalone,
        Box::new(TextAreaTextRun::new("orphan".to_string(), 0..6)),
    );
    let run_node = standalone.get(run).unwrap();
    assert_eq!(
        run_node.element.shadow_paint_recording_capability(
            &standalone,
            false,
            &PaintRecordingContext::default(),
        ),
        ShadowPaintRecordingCapability::Transparent
    );
}
