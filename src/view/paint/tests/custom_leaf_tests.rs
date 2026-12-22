use super::*;

#[test]
fn custom_leaf_typed_adapter_records_canonical_fill() {
    let host = CustomLeafPaintHost::fill(0x8f10);
    let expected = host.bounds;
    let (arena, root, properties, generations) = custom_leaf_fixture(host);
    let _ = take_full_artifact_record_count();
    let artifact = whole_frame_artifact(&arena, &[root], &properties, &generations);
    assert_eq!(take_full_artifact_record_count(), 1);
    assert_eq!(artifact.chunks.len(), 1);
    assert_eq!(artifact.chunks[0].owner, root);
    assert_eq!(artifact.chunks[0].id.scope, PaintPropertyScope::SelfPaint);
    assert_eq!(artifact.chunks[0].id.phase, PaintNodePhase::BeforeChildren);
    assert_eq!(artifact.chunks[0].id.slot, 0);
    assert_eq!(artifact.chunks[0].id.role, PaintChunkRole::SelfDecoration);
    let [PaintOp::DrawRect(rect)] = artifact.ops.as_slice() else {
        panic!("a custom fill is one rectangle: {:?}", artifact.ops)
    };
    assert_eq!(rect.mode, RectRenderMode::FillOnly);
    assert_eq!(rect.params.position, [expected.x, expected.y]);
    assert_eq!(rect.params.size, [expected.width, expected.height]);
    assert_eq!(rect.params.opacity, 1.0);
    assert_eq!(rect.params.fill_color[3], 0.75);
}
