use super::*;

#[test]
fn custom_wrapper_public_typed_phases_preserve_order_and_slots() {
    let host = CustomWrapperPaintHost::canonical(0x8f60);
    let (arena, root, child, properties, generations) = custom_wrapper_fixture(
        host,
        Box::new(leaf_element(0x8f61, Color::rgb(1, 2, 3), 1.0, false)),
    );

    let _ = take_full_artifact_record_count();
    let artifact = whole_frame_artifact(&arena, &[root], &properties, &generations);
    let order = artifact
        .chunks
        .iter()
        .map(|chunk| (chunk.owner, chunk.id.phase, chunk.id.slot))
        .collect::<Vec<_>>();
    assert_eq!(
        order,
        vec![
            (root, PaintNodePhase::BeforeChildren, 0),
            (root, PaintNodePhase::BeforeChildren, 1),
            (child, PaintNodePhase::BeforeChildren, 0),
            (root, PaintNodePhase::AfterChildren, 0),
            (root, PaintNodePhase::AfterChildren, 1),
        ]
    );
    assert!(
        artifact
            .chunks
            .iter()
            .filter(|chunk| chunk.owner == root)
            .all(|chunk| chunk.id.scope == PaintPropertyScope::SelfPaint
                && chunk.id.role == PaintChunkRole::SelfDecoration)
    );
    assert!(
        artifact
            .chunks
            .iter()
            .filter(|chunk| chunk.owner == root)
            .all(|chunk| chunk.op_range.len() == 1)
    );

    let rects = rect_ops(&artifact).collect::<Vec<_>>();
    assert_eq!(rects.len(), 5);
    assert_eq!(rects[1].params.opacity, 1.0);
    assert_eq!(rects[1].params.fill_color[3], 0.5);
    assert_eq!(rects[4].params.opacity, 1.0);
    assert_eq!(rects[4].params.fill_color[3], 0.25);
}
