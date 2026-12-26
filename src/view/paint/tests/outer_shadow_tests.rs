use super::*;

#[test]
fn outer_shadows_record_in_order_before_the_decoration() {
    let (arena, root, properties, generations) =
        prepared_shadow_leaf(0x6d10, 1.0, two_outer_shadows(), true);
    let artifact = whole_frame_artifact(&arena, &[root], &properties, &generations);
    let shadows = artifact
        .ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::PreparedShadow(shadow) => Some(shadow),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(shadows.len(), 2);
    assert_eq!(
        shadows[0].params.color,
        Color::rgb(220, 30, 20).to_rgba_f32()
    );
    assert_eq!(
        shadows[1].params.color,
        Color::rgb(20, 40, 220).to_rgba_f32()
    );
    assert_eq!([shadows[0].shape.x, shadows[0].shape.y], [10.0, 21.0]);

    let [
        PaintOp::PreparedShadow(_),
        PaintOp::PreparedShadow(_),
        PaintOp::DrawRect(fill),
        PaintOp::DrawRect(border),
    ] = artifact.ops.as_slice()
    else {
        panic!("shadows, fill, border: {:?}", artifact.ops);
    };
    assert_eq!(fill.mode, RectRenderMode::FillOnly);
    assert_eq!(border.mode, RectRenderMode::BorderOnly);
}

#[test]
fn outer_shadow_owner_with_two_children_records_before_children() {
    let (arena, root, first, second, properties, generations) =
        prepared_shadow_owner_tree(0x6d30, 1.0);
    let recorded = record_with_checked_metadata(&arena, &[root], &properties, &generations);
    assert_eq!(
        recorded
            .chunks
            .iter()
            .map(|chunk| (chunk.owner, chunk.id.role, chunk.id.phase, chunk.id.slot))
            .collect::<Vec<_>>(),
        vec![
            (
                root,
                PaintChunkRole::SelfDecoration,
                PaintNodePhase::BeforeChildren,
                0,
            ),
            (
                first,
                PaintChunkRole::SelfDecoration,
                PaintNodePhase::BeforeChildren,
                0,
            ),
            (
                second,
                PaintChunkRole::SelfDecoration,
                PaintNodePhase::BeforeChildren,
                0,
            ),
        ]
    );
    assert!(matches!(
        &recorded.chunks[0].payload_identity,
        PaintPayloadIdentity::PreparedShadows(shadows, decoration)
            if shadows.len() == 2 && decoration.len() == 2
    ));

    let artifact = whole_frame_artifact(&arena, &[root], &properties, &generations);
    assert_eq!(
        artifact
            .chunks
            .iter()
            .map(|chunk| chunk.owner)
            .collect::<Vec<_>>(),
        vec![root, first, second]
    );
    let first_non_shadow = artifact
        .ops
        .iter()
        .position(|op| !matches!(op, PaintOp::PreparedShadow(_)))
        .unwrap();
    assert_eq!(first_non_shadow, 2);
}

#[test]
fn outer_shadow_owner_native_child_boundaries_record_retained_artifact() {
    #[derive(Clone, Copy)]
    enum ChildBoundary {
        MalformedTextAreaRun,
        Deferred,
    }

    for (index, boundary) in [ChildBoundary::MalformedTextAreaRun, ChildBoundary::Deferred]
        .into_iter()
        .enumerate()
    {
        let id = 0x6d40 + index as u64 * 0x10;
        let (mut arena, root, _, _) = prepared_shadow_leaf(id, 1.0, two_outer_shadows(), false);
        let _child = match boundary {
            ChildBoundary::MalformedTextAreaRun => commit_child(
                &mut arena,
                root,
                Box::new(TextAreaTextRun::new("native".to_string(), 0..6)),
            ),
            ChildBoundary::Deferred => {
                let mut child = leaf_element(id + 1, Color::rgb(20, 180, 40), 1.0, false);
                let mut style = Style::new();
                style.insert(
                    PropertyId::Position,
                    ParsedValue::position(Position::absolute().clip(ClipMode::Viewport)),
                );
                child.apply_style(style);
                commit_child(&mut arena, root, Box::new(child))
            }
        };
        let (measure, place) = constraints();
        measure_and_place(&mut arena, root, measure, place);
        let (properties, generations) = sync_identity(&arena, &[root]);
        take_full_artifact_record_count();
        let artifact =
            record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        assert_eq!(
            artifact
                .ops
                .iter()
                .filter(|op| matches!(op, PaintOp::PreparedShadow(_)))
                .count(),
            2,
            "outer shadows remain owned by the retained parent",
        );
        if matches!(boundary, ChildBoundary::Deferred) {
            assert_eq!(
                take_full_artifact_record_count(),
                2,
                "the frame root and deferred child each record one sealed artifact",
            );
        }
    }
}

#[test]
fn nonzero_blur_outer_shadow_is_auto_recordable() {
    for (index, blur) in [(0, 0.000_5_f32), (1, 8.5)] {
        let shadow = || {
            BoxShadow::new()
                .color(Color::rgb(30, 90, 210))
                .offset_x(2.5)
                .offset_y(-1.25)
                .blur(blur)
                .spread(1.75)
        };
        let id = 0x6d1f + index;
        let (arena, root, properties, generations) =
            prepared_shadow_leaf(id, 1.0, vec![shadow()], true);
        let artifact =
            record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        let prepared = artifact
            .ops
            .iter()
            .find_map(|op| match op {
                PaintOp::PreparedShadow(shadow) => Some(shadow),
                _ => None,
            })
            .expect("blur shadow must be frozen into the artifact");
        assert_eq!(prepared.params.blur_radius.to_bits(), blur.to_bits());
    }
}

#[test]
fn inset_blur_shadow_is_auto_recordable() {
    let shadow = || {
        BoxShadow::new()
            .color(Color::rgb(180, 40, 90))
            .offset_x(-2.0)
            .offset_y(3.0)
            .blur(7.25)
            .spread(1.5)
            .inset(true)
    };
    let (arena, root, properties, generations) =
        prepared_shadow_leaf(0x6d21, 1.0, vec![shadow()], true);
    let artifact = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
    let prepared = artifact
        .ops
        .iter()
        .find_map(|op| match op {
            PaintOp::PreparedShadow(shadow) => Some(shadow),
            _ => None,
        })
        .expect("inset blur shadow must be frozen into the artifact");
    assert!(prepared.is_inset());
    assert_eq!(prepared.params.blur_radius.to_bits(), 7.25_f32.to_bits());
}

#[test]
fn an_outer_shadow_shrunk_to_nothing_leaves_the_rest_of_the_box() {
    // The leaf is 80 by 40: the first loses its height, the second both.
    let shadows = [-20.0, -60.0, -19.0].map(|spread| BoxShadow::new().blur(4.0).spread(spread));
    let (arena, root, properties, generations) =
        prepared_shadow_leaf(0x6d22, 1.0, shadows.to_vec(), true);
    let artifact = whole_frame_artifact(&arena, &[root], &properties, &generations);
    let [
        PaintOp::PreparedShadow(shadow),
        PaintOp::DrawRect(fill),
        PaintOp::DrawRect(border),
    ] = artifact.ops.as_slice()
    else {
        panic!("the last shadow, fill, border: {:?}", artifact.ops);
    };
    assert_eq!([shadow.shape.width, shadow.shape.height], [42.0, 2.0]);
    assert_eq!(fill.mode, RectRenderMode::FillOnly);
    assert_eq!(border.mode, RectRenderMode::BorderOnly);
}
