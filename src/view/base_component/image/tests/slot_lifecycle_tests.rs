use super::*;

#[test]
fn image_replaces_inactive_error_and_active_loading_slots_atomically() {
    let mut arena = new_test_arena();
    let owner = commit_element(
        &mut arena,
        Box::new(Image::new_with_id(0x9100, rgba_source(1, 1))),
    );
    let (old_loading, old_loading_child) =
        insert_inactive_slot_subtree(&mut arena, owner, 0x9110);
    let (old_error, old_error_child) = insert_inactive_slot_subtree(&mut arena, owner, 0x9120);
    let (new_loading, _) = insert_inactive_slot_subtree(&mut arena, owner, 0x9130);
    let (new_error, _) = insert_inactive_slot_subtree(&mut arena, owner, 0x9140);

    arena.with_element_taken(owner, |element, arena| {
        let image = element.as_any_mut().downcast_mut::<Image>().unwrap();
        image.attach_loading_slot_cold(vec![old_loading]);
        image.attach_error_slot_cold(vec![old_error]);
        image.sync_active_slot(arena, ActiveSlot::Loading);
        assert_eq!(image.element.children(), &[old_loading]);
        assert_eq!(arena.children_of(owner), vec![old_loading]);

        image
            .replace_error_slot_incremental(arena, owner, &[new_error])
            .unwrap();
        assert_eq!(image.active_slot, ActiveSlot::None);
        assert_eq!(image.loading_slot, vec![old_loading]);
        assert_eq!(image.error_slot, vec![new_error]);
        assert!(image.element.children().is_empty());
        assert!(arena.children_of(owner).is_empty());

        image.sync_active_slot(arena, ActiveSlot::Loading);
        image
            .replace_loading_slot_incremental(arena, owner, &[new_loading])
            .unwrap();
        assert_eq!(image.active_slot, ActiveSlot::None);
        assert_eq!(image.loading_slot, vec![new_loading]);
        assert_eq!(image.error_slot, vec![new_error]);
        assert_eq!(arena.parent_of(new_loading), Some(owner));
        assert_eq!(arena.parent_of(new_error), Some(owner));
        assert_eq!(arena.children_of(owner), image.element.children());
    });

    assert!(!arena.contains_key(old_loading));
    assert!(!arena.contains_key(old_loading_child));
    assert!(!arena.contains_key(old_error));
    assert!(!arena.contains_key(old_error_child));
    assert!(arena.contains_key(new_loading));
    assert!(arena.contains_key(new_error));
}

#[test]
fn loading_wrapper_coverage_traverses_only_the_active_slot_subtree_in_canonical_order() {
    use crate::view::paint::{PaintNodePhase, PaintPropertyScope, record_with_checked_metadata};

    let mut image = Image::new_with_id(0x9140, path_source("loading-active-subtree"));
    let mut image_style = Style::new();
    image_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    image_style.set_box_shadow(vec![
        BoxShadow::new()
            .color(Color::rgb(220, 30, 20))
            .offset_x(1.5)
            .offset_y(-2.25),
    ]);
    image.apply_style(image_style);
    let asset_id = image.source_handle.asset_id();
    crate::view::image_resource::set_image_loading_for_test(asset_id);
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(image));
    let (loading_root, loading_child) = insert_inactive_slot_subtree(&mut arena, root, 0x9141);
    let (inactive_error_root, inactive_error_child) =
        insert_inactive_slot_subtree(&mut arena, root, 0x9151);
    arena.with_element_taken(root, |element, _arena| {
        let image = element.as_any_mut().downcast_mut::<Image>().unwrap();
        image.attach_loading_slot_cold(vec![loading_root]);
        image.attach_error_slot_cold(vec![inactive_error_root]);
    });
    measure_and_place(
        &mut arena,
        root,
        LayoutConstraints {
            max_width: 100.0,
            max_height: 100.0,
            viewport_width: 100.0,
            viewport_height: 100.0,
            percent_base_width: None,
            percent_base_height: None,
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 100.0,
            available_height: 100.0,
            viewport_width: 100.0,
            viewport_height: 100.0,
            percent_base_width: None,
            percent_base_height: None,
        },
    );

    let node = arena.get(root).unwrap();
    assert_eq!(node.children(), &[loading_root]);
    assert_eq!(node.element.children(), &[loading_root]);
    drop(node);
    assert_eq!(arena.parent_of(loading_root), Some(root));
    assert_eq!(arena.parent_of(inactive_error_root), Some(root));

    let roots = [root];
    let mut properties = PropertyTrees::default();
    properties.sync(&arena, &roots);
    let mut generations = PaintGenerationTracker::default();
    generations.sync(&arena, &roots, &properties);
    let artifact = record_with_checked_metadata(&arena, &roots, &properties, &generations);
    let owners: Vec<_> = artifact.chunks.iter().map(|chunk| chunk.owner).collect();
    assert_eq!(owners, [root, loading_root, loading_child]);
    for inactive in [inactive_error_root, inactive_error_child] {
        assert!(!owners.contains(&inactive));
    }
    let wrapper = &artifact.chunks[0];
    assert!(matches!(
        &wrapper.payload_identity,
        crate::view::paint::PaintPayloadIdentity::PreparedShadows(shadows, _)
            if shadows.len() == 1
    ));
    let root_ops = &artifact.ops[wrapper.op_range.clone()];
    assert!(matches!(
        root_ops.first(),
        Some(crate::view::paint::PaintOp::PreparedShadow(shadow))
            if shadow.params.opacity.to_bits() == 1.0_f32.to_bits()
    ));
    assert!(
        root_ops
            .iter()
            .all(|op| !matches!(op, crate::view::paint::PaintOp::PreparedImage(_)))
    );
    assert!(artifact.chunks.iter().all(|chunk| {
        chunk.id.scope == PaintPropertyScope::SelfPaint
            && chunk.id.phase == PaintNodePhase::BeforeChildren
            && chunk.id.slot == 0
    }));
}

#[test]
fn arena_sync_loading_slot_topology_marks_layout_dirty_before_measure() {
    let mut arena = new_test_arena();
    let image_key = commit_element(
        &mut arena,
        Box::new(Image::new_with_id(32, rgba_source(1, 1))),
    );
    let slot_key = commit_child(
        &mut arena,
        image_key,
        Box::new(Element::new_with_id(33, 0.0, 0.0, 4.0, 4.0)),
    );
    arena.with_element_taken(image_key, |element, arena| {
        let image = element
            .as_any_mut()
            .downcast_mut::<Image>()
            .expect("image host");
        image.attach_loading_slot_cold(vec![slot_key]);
        crate::view::image_resource::set_image_loading_for_test(image.source_handle.asset_id());
        image.clear_local_dirty_flags(DirtyFlags::ALL);
        image.sync_arena(arena);
        assert_eq!(image.active_slot, super::super::ActiveSlot::Loading);
        assert_eq!(image.element.children(), &[slot_key]);
        assert!(image.local_dirty_flags().contains(DirtyFlags::LAYOUT));
    });
}
