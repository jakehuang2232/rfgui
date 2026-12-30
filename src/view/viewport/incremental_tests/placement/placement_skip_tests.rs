use super::*;

#[test]
fn placement_skip_ignores_paint_only_dirty_and_reuses_box_model_cache() {
    let mut viewport = Viewport::without_frames_for_test();
    viewport
        .render_rsx(&two_child_box_model_tree())
        .expect("cold render");
    run_layout_for_test(&mut viewport, 120.0, 80.0);
    viewport.refresh_frame_box_models();
    let root_key = viewport.scene.ui_root_keys[0];
    crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty(
        &mut viewport.scene.node_arena,
        root_key,
        crate::view::base_component::DirtyFlags::ALL,
    );
    let paint_child = viewport.scene.node_arena.children_of(root_key)[0];
    mark_paint_dirty_for_test(&mut viewport, paint_child);

    let (_gate_profile, place_profile) =
        run_layout_for_test_with_gate_profile(&mut viewport, 120.0, 80.0);

    assert_eq!(place_profile.child_place_calls, 0);
    assert_eq!(
        place_profile.skipped_child_place_calls, 0,
        "paint-only dirty should let the clean root placement early-return"
    );
    assert!(
        viewport
            .scene
            .node_arena
            .cached_subtree_dirty(root_key)
            .contains(crate::view::base_component::DirtyPassMask::PAINT)
    );

    viewport.refresh_frame_box_models();
    assert_eq!(viewport.box_model_refresh_stats().collected_roots, 0);
    assert_eq!(viewport.box_model_refresh_stats().reused_roots, 1);
}
