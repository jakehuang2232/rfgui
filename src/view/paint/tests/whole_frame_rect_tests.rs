use super::*;

fn recorded_rects((arena, roots): (NodeArena, Vec<NodeKey>)) -> Vec<DrawRectOp> {
    let (properties, generations) = sync_identity(&arena, &roots);
    let artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
    assert_eq!(artifact.chunks.len(), 1);
    let rects: Vec<_> = rect_ops(&artifact).cloned().collect();
    assert_eq!(rects.len(), artifact.ops.len());
    rects
}

#[test]
fn a_border_records_each_side_and_corner_apart() {
    let rects = recorded_rects(prepared_asymmetric_border_tree());
    let [_, border] = rects.as_slice() else {
        panic!("fill, border: {rects:?}");
    };
    assert!(border.params.use_border_side_colors);
    assert_eq!(border.params.border_widths, [5.0, 3.0, 2.0, 4.0]);
    assert_eq!(
        border.params.border_radii,
        [[2.0, 2.0], [6.0, 6.0], [10.0, 10.0], [14.0, 14.0]]
    );
}

#[test]
fn background_and_border_record_their_gradients() {
    let rects = recorded_rects(prepared_gradient_tree());
    let [fill, border] = rects.as_slice() else {
        panic!("fill, border: {rects:?}");
    };
    assert!(fill.params.gradient.is_some());
    assert!(border.params.border_gradient.is_some());
}
