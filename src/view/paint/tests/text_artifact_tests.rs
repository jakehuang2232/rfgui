use super::*;

#[test]
fn text_color_only_change_reuses_shaping_and_changes_retained_payload() {
    let (arena, roots, text_key) = prepared_text_tree(false);
    let mut properties = PropertyTrees::default();
    properties.sync(&arena, &roots);
    let mut generations = PaintGenerationTracker::default();
    generations.sync(&arena, &roots, &properties);
    let before_context = arena
        .get(text_key)
        .unwrap()
        .element
        .as_any()
        .downcast_ref::<Text>()
        .unwrap()
        .shaped_context_for_test()
        .unwrap()
        .clone();
    let before = whole_frame_artifact(&arena, &roots, &properties, &generations);

    arena
        .get_mut(text_key)
        .unwrap()
        .element
        .as_any_mut()
        .downcast_mut::<Text>()
        .unwrap()
        .set_color(Color::rgb(230, 40, 70));
    properties.sync(&arena, &roots);
    generations.sync(&arena, &roots, &properties);
    let after_context = arena
        .get(text_key)
        .unwrap()
        .element
        .as_any()
        .downcast_ref::<Text>()
        .unwrap()
        .shaped_context_for_test()
        .unwrap()
        .clone();
    let after = whole_frame_artifact(&arena, &roots, &properties, &generations);

    assert!(Arc::ptr_eq(&before_context, &after_context));
    assert_ne!(
        first_text_color_bits(&before),
        first_text_color_bits(&after)
    );
}

#[test]
fn unchanged_text_records_the_same_again() {
    let (arena, roots, _) = prepared_text_tree(true);
    let (properties, generations) = sync_identity(&arena, &roots);
    let first = whole_frame_artifact(&arena, &roots, &properties, &generations);
    let second = whole_frame_artifact(&arena, &roots, &properties, &generations);
    assert_eq!(format!("{first:?}"), format!("{second:?}"));
}

#[test]
fn hidden_empty_and_zero_opacity_text_are_transparent_without_chunks() {
    for kind in 0..3 {
        let mut arena = new_test_arena();
        let mut text = Text::new_with_id(
            181 + kind,
            0.0,
            0.0,
            if kind == 1 { 0.0 } else { 80.0 },
            30.0,
            if kind == 0 { "" } else { "text" },
        );
        if kind == 2 {
            text.set_opacity(0.0);
        }
        let root = commit_element(&mut arena, Box::new(text));
        let (measure, place) = constraints();
        measure_and_place(&mut arena, root, measure, place);
        let roots = [root];
        let (properties, generations) = sync_identity(&arena, &roots);
        let manifest =
            |mode| record_coverage_manifest(&arena, &roots, true, mode, &properties, &generations);
        let metadata = manifest(CoverageRecordingMode::MetadataOnly);
        let full = manifest(CoverageRecordingMode::FullArtifact);
        assert!(matches!(
            metadata.items.as_slice(),
            [PaintCoverageItem::TransparentNode { owner, .. }] if *owner == root
        ));
        assert!(canonical_manifest_matches_for_test(&metadata, &full));

        let artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
        assert!(artifact.chunks.is_empty());
        assert!(artifact.ops.is_empty());
    }
}

#[test]
fn inline_owned_text_records_source_owned_glyphs_once() {
    let (arena, roots, text_key) = prepared_inline_owned_text_tree();
    let (properties, generations) = sync_identity(&arena, &roots);
    take_full_artifact_record_count();
    let artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
    assert_eq!(artifact.chunks.len(), 1);
    assert_eq!(artifact.chunks[0].owner, text_key);
    assert!(
        matches!(
            artifact.chunks[0].payload_identity,
            PaintPayloadIdentity::PreparedTexts(_)
        ),
        "source Text must own the complete prepared glyph identity"
    );
    assert_eq!(take_full_artifact_record_count(), 1);
    assert!(matches!(
        artifact.ops.as_slice(),
        [PaintOp::PreparedText(_)]
    ));
}
