use super::*;

#[test]
fn rounded_loading_and_error_image_wrappers_record_exact_child_mask_scope() {
    use crate::view::paint::record_with_checked_metadata;

    let (mut arena, owner, ..) = prepared_ready_image(
        0x9188,
        path_source("rounded-ready"),
        2,
        2,
        std::sync::Arc::from([0x44_u8; 16]),
    );
    arena.with_element_taken(owner, |element, _arena| {
        let image = element.as_any_mut().downcast_mut::<Image>().unwrap();
        let mut style = Style::new();
        style.set_border_radius(BorderRadius::uniform(Length::px(12.0)));
        image.apply_style(style);
    });
    let node = arena.get(owner).unwrap();
    let context = node
        .element
        .shadow_paint_recording_context(&Default::default());
    assert_eq!(
        node.element
            .shadow_paint_recording_capability(&arena, false, &context),
        ShadowPaintRecordingCapability::Recordable
    );
    assert!(
        node.element
            .retained_child_mask_plan(&arena, &context)
            .is_none(),
        "ready Image has no active slot children, so no child-mask scope is required"
    );
    drop(node);

    for (index, state) in [ActiveSlot::Loading, ActiveSlot::Error]
        .into_iter()
        .enumerate()
    {
        let (arena, owner, active_root) =
            rounded_active_slot_image_fixture(0x91a0 + index as u64 * 0x20, state);
        let roots = [owner];
        let mut properties = PropertyTrees::default();
        properties.sync(&arena, &roots);
        let mut generations = PaintGenerationTracker::default();
        generations.sync(&arena, &roots, &properties);
        let artifact = record_with_checked_metadata(&arena, &roots, &properties, &generations);
        let clips = artifact
            .owner_nodes
            .iter()
            .filter(|it| it.child_clip.is_some());
        let clips: Vec<_> = clips.map(|it| it.owner).collect();
        assert_eq!(clips, [owner], "{state:?}");
        assert_eq!(artifact.chunks[1].owner, active_root);
    }
}

#[test]
fn canonical_hidden_image_wrappers_cull_but_visible_active_slots_do_not() {
    for (index, state) in [ActiveSlot::Loading, ActiveSlot::Error]
        .into_iter()
        .enumerate()
    {
        let (mut arena, owner, _) =
            rounded_active_slot_image_fixture(0x91e0 + index as u64 * 0x20, state);
        let node = arena.get(owner).unwrap();
        let context = node
            .element
            .shadow_paint_recording_context(&Default::default());
        assert_eq!(
            node.element
                .shadow_paint_recording_capability(&arena, false, &context),
            ShadowPaintRecordingCapability::Recordable,
            "visible {state:?} child subtree must remain traversable"
        );
        drop(node);
        arena.with_element_taken(owner, |element, _arena| {
            let image = element.as_any_mut().downcast_mut::<Image>().unwrap();
            image.element.layout_state.should_render = false;
            image.element.layout_state.layout_size = Size {
                width: 0.0,
                height: 0.0,
            };
        });
        let node = arena.get(owner).unwrap();
        let context = node
            .element
            .shadow_paint_recording_context(&Default::default());
        assert_eq!(
            node.element
                .shadow_paint_recording_capability(&arena, false, &context),
            ShadowPaintRecordingCapability::CulledSubtree,
            "zero-area {state:?} wrapper culls its complete subtree"
        );
    }

    let (mut arena, owner, ..) = prepared_ready_image(
        0x9220,
        path_source("culled-ready"),
        2,
        2,
        std::sync::Arc::from([0x55_u8; 16]),
    );
    arena.with_element_taken(owner, |element, _arena| {
        let image = element.as_any_mut().downcast_mut::<Image>().unwrap();
        image.element.layout_state.should_render = false;
    });
    let node = arena.get(owner).unwrap();
    assert_eq!(
        node.element.shadow_paint_recording_capability(
            &arena,
            false,
            &node.element
                .shadow_paint_recording_context(&Default::default()),
        ),
        ShadowPaintRecordingCapability::CulledSubtree
    );
}

#[test]
fn ready_image_with_two_inactive_slot_subtrees_records_only_image_content() {
    use crate::view::paint::{PaintNodePhase, PaintPropertyScope, record_with_checked_metadata};

    let (arena, root, loading_root, _, error_root, _) =
        prepared_ready_image_with_inactive_slots(0x9180);
    let image_node = arena.get(root).unwrap();
    assert!(image_node.children().is_empty());
    assert!(image_node.element.children().is_empty());
    drop(image_node);
    assert_eq!(arena.parent_of(loading_root), Some(root));
    assert_eq!(arena.parent_of(error_root), Some(root));

    let roots = [root];
    let mut properties = PropertyTrees::default();
    properties.sync(&arena, &roots);
    let mut generations = PaintGenerationTracker::default();
    generations.sync(&arena, &roots, &properties);
    let artifact = record_with_checked_metadata(&arena, &roots, &properties, &generations);
    let [chunk] = artifact.chunks.as_slice() else {
        panic!("only the content is recorded: {:?}", artifact.chunks)
    };
    assert_eq!(chunk.owner, root);
    assert_eq!(chunk.id.scope, PaintPropertyScope::SelfPaint);
    assert_eq!(chunk.id.phase, PaintNodePhase::BeforeChildren);
    assert_eq!(chunk.id.slot, 0);
    assert_eq!(
        chunk.id.role,
        crate::view::paint::PaintChunkRole::ImageContent
    );
    assert!(
        artifact
            .ops
            .iter()
            .any(|op| matches!(op, crate::view::paint::PaintOp::PreparedImage(_)))
    );
}
