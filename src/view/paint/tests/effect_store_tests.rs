use super::*;

#[test]
fn direct_element_text_and_image_recordings_draw_without_the_arena() {
    fn record_direct(arena: &NodeArena, owner: NodeKey) -> PaintArtifact {
        arena
            .get(owner)
            .expect("direct host exists")
            .element
            .record_shadow_paint_artifact(
                owner,
                PropertyTreeState::default(),
                PaintContentRevision {
                    self_paint_revision: 1,
                    topology_revision: 1,
                },
                arena,
                &PaintRecordingContext::default(),
            )
            .expect("a direct host records")
    }

    fn assert_owns_its_root_and_draws(artifact: PaintArtifact, owner: NodeKey) {
        assert!(matches!(
            artifact.owner_nodes.as_slice(),
            [PaintOwnerSnapshot {
                owner: root,
                parent: None,
                ..
            }] if *root == owner
        ));
        let count = artifact.ops.len();
        let artifact = RecordedFrame::new(artifact, &PropertyTrees::default());
        assert_eq!(root_draws(&artifact, None).len(), count);
    }

    let mut element_arena = new_test_arena();
    let element = commit_element(
        &mut element_arena,
        Box::new(leaf_element(0x6b50, Color::rgb(10, 20, 30), 1.0, false)),
    );
    let (measure, place) = constraints();
    measure_and_place(&mut element_arena, element, measure, place);
    let element_artifact = record_direct(&element_arena, element);
    drop(element_arena);
    assert_owns_its_root_and_draws(element_artifact, element);

    let mut text_arena = new_test_arena();
    let mut text = Text::new_with_id(0x6b51, 0.0, 0.0, 120.0, 40.0, "owning text");
    text.set_opacity(1.0);
    let text = commit_element(&mut text_arena, Box::new(text));
    measure_and_place(&mut text_arena, text, measure, place);
    let text_artifact = record_direct(&text_arena, text);
    drop(text_arena);
    assert_owns_its_root_and_draws(text_artifact, text);

    let (image_arena, image_roots) = bare_image_fixture(
        Arc::from([255_u8; 16]),
        crate::view::ImageFit::Fill,
        crate::view::ImageSampling::Linear,
        1.0,
    );
    let image = image_roots[0];
    let image_artifact = record_direct(&image_arena, image);
    drop(image_arena);
    assert_owns_its_root_and_draws(image_artifact, image);
}
