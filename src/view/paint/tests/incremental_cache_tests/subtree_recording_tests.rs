use super::*;

#[test]
fn continuously_changing_subtree_rejoins_cache_after_its_inputs_settle() {
    let (arena, root, first, _, mut properties, mut generations) =
        prepared_shadow_owner_tree(0xfeed_9820, 0.5);
    let mut cache = RecordingCache::default();
    for frame in 0..12 {
        if (1..=5).contains(&frame) {
            crate::view::test_support::get_element_mut::<Element>(&arena, first)
                .set_background_color(Color::rgb(frame * 20, 27, 98));
        }
        if frame == 6 {
            // The last mutation also changes inherited recording inputs.
            // Settling the local revision must not revive the earlier context.
            crate::view::test_support::get_element_mut::<Element>(&arena, root).set_opacity(0.75);
        }
        if frame == 10 {
            cache.finish(false);
        }
        properties.sync(&arena, &[root]);
        generations.sync(&arena, &[root], &properties);
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "frame {frame}");
        if [9, 11].contains(&frame) {
            assert!(cache.subtrees.hits > 0, "settled frame {frame}");
        }
        if frame == 10 {
            assert_eq!(cache.subtrees.hits, 0, "failed attempt discards proofs");
        }
    }
}

#[test]
fn ancestor_mutations_and_opacities_keep_child_recordings() {
    let (arena, root, _, _, mut properties, mut generations) =
        prepared_shadow_owner_tree(0xfeed_9816, 0.5);
    let mut cache = RecordingCache::default();
    for frame in 0..8 {
        if frame > 0 {
            drop(arena.get_mut(root));
        }
        if frame == 4 {
            crate::view::test_support::get_element_mut::<Element>(&arena, root).set_opacity(0.75);
        }
        if frame == 7 {
            cache.finish(false);
        }
        properties.sync(&arena, &[root]);
        generations.sync(&arena, &[root], &properties);
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "frame {frame}");
        if [2, 3, 4, 5, 6].contains(&frame) {
            assert!(
                cache.subtrees.hits >= 2,
                "unchanged native child recordings, frame {frame}"
            );
        }
        if frame == 7 {
            assert_eq!(cache.subtrees.hits, 0, "failed attempt");
        }
    }
}

/// What is in a container that draws nothing is not recorded again while the
/// container fades.
#[test]
fn a_fading_container_without_paint_keeps_its_contents() {
    let (mut arena, root, _, _, mut properties, mut generations) =
        prepared_shadow_owner_tree(0xfeed_9850, 1.0);
    let sized = |height: f32| {
        let mut style = Style::new();
        style.insert(PropertyId::Width, ParsedValue::Length(Length::px(30.0)));
        style.insert(PropertyId::Height, ParsedValue::Length(Length::px(height)));
        style
    };
    let mut element = |parent, id, style| {
        let mut element = Element::new_with_id(id, 0.0, 0.0, 0.0, 0.0);
        element.apply_style(style);
        commit_child(&mut arena, parent, Box::new(element))
    };
    let container = element(root, 0xfeed_9853, sized(60.0));
    let mut leaf = sized(20.0);
    let color = Color::rgb(20, 180, 40);
    leaf.insert(PropertyId::BackgroundColor, ParsedValue::color_like(color));
    element(container, 0xfeed_9854, leaf);
    let (measure, place) = constraints();
    measure_and_place(&mut arena, root, measure, place);
    let mut cache = RecordingCache::default();
    for frame in 0..5 {
        crate::view::test_support::get_element_mut::<Element>(&arena, container)
            .set_opacity(0.9 - 0.1 * frame as f32);
        properties.sync(&arena, &[root]);
        generations.sync(&arena, &[root], &properties);
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "frame {frame}");
        // The two boxes beside it, and what is in it, which is kept on its
        // own once the container is found to keep changing.
        if frame >= 3 {
            assert_eq!(cache.subtrees.hits, 3, "frame {frame}");
        }
    }
}

#[test]
fn changing_branch_keeps_replaying_unchanged_siblings() {
    let (arena, root, first, _, mut properties, mut generations) =
        prepared_shadow_owner_tree(0xfeed_9812, 0.5);
    let mut cache = RecordingCache::default();
    for frame in 0..6 {
        if frame > 0 {
            arena
                .get_mut(first)
                .unwrap()
                .element
                .as_any_mut()
                .downcast_mut::<Element>()
                .unwrap()
                .set_background_color(Color::rgb(frame * 10, 27, 98));
            arena.clear_element_dirty_flags(first, DirtyFlags::ALL);
        }
        properties.sync(&arena, &[root]);
        generations.sync(&arena, &[root], &properties);
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "frame {frame}");
        if frame >= 2 {
            assert!(
                cache.subtrees.hits > 0,
                "changing ancestors must not starve stable children"
            );
        }
    }
}

#[test]
fn retained_subtree_recording_matches_fresh_after_local_edits() {
    let (arena, root, first, _, mut properties, mut generations) =
        prepared_shadow_owner_tree(0xfeed_9811, 0.5);
    let mut cache = RecordingCache::default();
    for frame in 0..9 {
        if frame == 2 {
            arena
                .get_mut(first)
                .unwrap()
                .element
                .as_any_mut()
                .downcast_mut::<Element>()
                .unwrap()
                .set_background_color(Color::rgb(14, 27, 98));
            arena.clear_element_dirty_flags(first, DirtyFlags::ALL);
        }
        if frame == 6 {
            arena
                .get_mut(root)
                .unwrap()
                .element
                .as_any_mut()
                .downcast_mut::<Element>()
                .unwrap()
                .set_opacity(0.5);
        }
        properties.sync(&arena, &[root]);
        generations.sync(&arena, &[root], &properties);
        if frame == 8 {
            cache.finish(false);
        }
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "frame {frame}");
        // After a local edit, one settled frame coalesces the subtree before replay.
        if [1, 4, 5].contains(&frame) {
            assert!(cache.subtrees.hits > 0, "frame {frame}");
        }
        if frame == 8 {
            assert_eq!(cache.subtrees.hits, 0);
        }
    }
}

#[test]
fn recorded_commands_share_storage_until_one_of_them_changes() {
    let (arena, root, _, _, properties, generations) = prepared_shadow_owner_tree(0xfeed_9813, 0.5);
    let mut cache = RecordingCache::default();
    let mut record = || {
        record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        )
    };
    // First materialization installs the shared command blocks. Subsequent
    // frames retain those same bytes after the complete recording proof.
    let _ = record();
    let first = record();
    let mut second = record();
    assert_eq!(first.chunks.len(), second.chunks.len());
    for (a, b) in first.chunks.iter().zip(&second.chunks) {
        let a = &first.ops[a.op_range.clone()];
        let b = &second.ops[b.op_range.clone()];
        assert!(
            std::ptr::eq(a, b),
            "warm command blocks must retain their allocation"
        );
    }
    let first_before = format!("{first:?}");
    second.ops.clear();
    assert_eq!(format!("{first:?}"), first_before);
}

#[test]
fn scroll_subtree_replay_matches_live_recording_after_offset_changes() {
    let mut arena = new_test_arena();
    let mut scroll = leaf_element(0xfeed_9814, Color::rgb(10, 20, 30), 1., false);
    let mut style = Style::new();
    style.insert(
        PropertyId::ScrollDirection,
        ParsedValue::ScrollDirection(crate::style::ScrollDirection::Both),
    );
    scroll.apply_style(style);
    let root = commit_element(&mut arena, Box::new(scroll));
    let mut child = leaf_element(0xfeed_9815, Color::rgb(80, 100, 120), 1., false);
    let mut style = Style::new();
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(500.)));
    style.insert(PropertyId::Height, ParsedValue::Length(Length::px(500.)));
    child.apply_style(style);
    let child = commit_child(&mut arena, root, Box::new(child));
    let (measure, place) = constraints();
    measure_and_place(&mut arena, root, measure, place);
    for key in [root, child] {
        arena.clear_element_dirty_flags(key, DirtyFlags::ALL);
    }
    arena.clear_arena_dirty_subtree(root, DirtyFlags::ALL);
    arena.refresh_subtree_dirty_cache(root);
    let mut properties = PropertyTrees::default();
    let mut generations = PaintGenerationTracker::default();
    let mut cache = RecordingCache::default();
    for frame in 0..7 {
        if frame >= 2 {
            let step = frame as f32;
            crate::view::test_support::get_element_mut::<Element>(&arena, root)
                .set_scroll_offset((3. + step, 5. + step));
            let (measure, place) = constraints();
            measure_and_place(&mut arena, root, measure, place);
            for key in [root, child] {
                arena.clear_element_dirty_flags(key, DirtyFlags::ALL);
            }
            arena.clear_arena_dirty_subtree(root, DirtyFlags::ALL);
            arena.refresh_subtree_dirty_cache(root);
        }
        properties.sync(&arena, &[root]);
        generations.sync(&arena, &[root], &properties);
        assert!(
            properties
                .scroll_snapshot_for(crate::view::compositor::property_tree::ScrollNodeId(root))
                .is_some(),
            "frame {frame}: {:?} {:?}",
            properties.validation_errors,
            arena
                .get(root)
                .unwrap()
                .element
                .scroll_geometry_observation(root, &arena)
        );
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "frame {frame}");
        // The child records at scroll zero: once its frame names the scroll
        // node, the scrolling container keeps replaying it.
        if frame == 1 || frame >= 4 {
            assert!(cache.subtrees.hits > 0, "frame {frame}");
        }
    }
}

#[test]
fn lazy_owner_inputs_preserve_deferred_descendant_recording_and_reentry() {
    let (mut arena, root, first, second, mut properties, mut generations) =
        prepared_shadow_owner_tree(0xfeed_9818, 0.5);
    let mut style = Style::new();
    style.insert(
        PropertyId::Position,
        ParsedValue::position(
            Position::absolute()
                .left(Length::px(0.))
                .top(Length::px(0.))
                .clip(ClipMode::Viewport),
        ),
    );
    crate::view::test_support::get_element_mut::<Element>(&arena, second).apply_style(style);
    let (measure, place) = constraints();
    measure_and_place(&mut arena, root, measure, place);
    assert!(
        arena
            .get(second)
            .unwrap()
            .element
            .is_deferred_to_root_viewport_render()
    );
    let mut cache = RecordingCache::default();
    let mut warm_hits = 0;
    for frame in 0..7 {
        if frame == 3 {
            crate::view::test_support::get_element_mut::<Element>(&arena, first).set_opacity(0.75);
        }
        if frame == 4 {
            crate::view::test_support::get_element_mut::<Element>(&arena, second)
                .set_background_color(Color::rgb(12, 34, 56));
        }
        if frame == 5 {
            cache.finish(false);
        }
        properties.sync(&arena, &[root]);
        generations.sync_arena(&arena, &[root], &properties);
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "frame {frame}");
        warm_hits += cache.subtrees.hits;
    }
    assert!(warm_hits > 0);
}

/// A box given new insets only moves, and so do its members: the whole
/// recording replays without walking them and equals a fresh recording,
/// also when moves alternate with rests and a recolor.
#[test]
fn moved_subtree_replays_without_walking_its_members() {
    let column = |width: f32, height: f32, color: Option<Color>| {
        let mut style = Style::new();
        style.insert(
            PropertyId::Layout,
            ParsedValue::Layout(Layout::flow().column().into()),
        );
        style.insert(PropertyId::Width, ParsedValue::Length(Length::px(width)));
        style.insert(PropertyId::Height, ParsedValue::Length(Length::px(height)));
        if let Some(color) = color {
            style.insert(PropertyId::BackgroundColor, ParsedValue::color_like(color));
        }
        style
    };
    let mover_at = |left: f32, top: f32| {
        let mut style = column(100.0, 40.0, Some(Color::rgb(30, 60, 90)));
        style.insert(
            PropertyId::Position,
            ParsedValue::position(
                Position::absolute()
                    .left(Length::px(left))
                    .top(Length::px(top)),
            ),
        );
        style
    };
    let element = |id: u64, style: Style| {
        let mut element = Element::new_with_id(id, 0.0, 0.0, 0.0, 0.0);
        element.apply_style(style);
        Box::new(element)
    };
    let mut arena = new_test_arena();
    let root = commit_element(
        &mut arena,
        element(
            0xfeed_9830,
            column(300.0, 200.0, Some(Color::rgb(240, 240, 240))),
        ),
    );
    let mover = commit_child(&mut arena, root, element(0xfeed_9832, mover_at(0.0, 0.0)));
    let leaves = [0xfeed_9833, 0xfeed_9834].map(|id| {
        commit_child(
            &mut arena,
            mover,
            element(id, column(30.0, 10.25, Some(Color::rgb(200, 40, 40)))),
        )
    });
    let mut properties = PropertyTrees::default();
    let mut generations = PaintGenerationTracker::default();
    let mut cache = RecordingCache::default();
    for frame in 0..10 {
        // Moves at frames 2, 4, 7 and 9, as the placement-only update makes
        // them; a leaf recolors at frame 6.
        if [2, 4, 7, 9].contains(&frame) {
            let style = mover_at(frame as f32 * 3.25, frame as f32 * 1.5);
            let change = arena
                .with_element_taken_ref_classified(mover, |element, _| {
                    let change = element
                        .as_any_mut()
                        .downcast_mut::<Element>()
                        .unwrap()
                        .apply_placement_style(&style);
                    (change, None)
                })
                .unwrap();
            assert_eq!(change, crate::view::node_arena::NodeChange::Move);
            arena.mark_moved_dirty(mover, DirtyFlags::RUNTIME);
        }
        if frame == 6 {
            crate::view::test_support::get_element_mut::<Element>(&arena, leaves[1])
                .set_background_color(Color::rgb(40, 200, 40));
        }
        let (measure, place) = constraints();
        measure_and_place(&mut arena, root, measure, place);
        crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty(
            &mut arena,
            root,
            DirtyFlags::ALL,
        );
        properties.sync(&arena, &[root]);
        generations.sync(&arena, &[root], &properties);
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "frame {frame}");
        // One hit is the root replaying whole: walking it would probe the
        // moved box, and walking the box its leaves.
        if [2, 4, 9].contains(&frame) {
            assert_eq!(cache.subtrees.hits, 1, "frame {frame}");
        }
    }
}

/// Boxes given only a new transform, rotated, scaled or shifted, move: the
/// parent holding them replays whole, without walking them, and equals a
/// fresh recording, also when turns alternate with rests and a recolor.
#[test]
fn subtree_whose_members_only_turn_replays_whole() {
    use crate::style::{Angle, Rotate, Scale, Transform, Translate};
    let leaf = |transform: Transform, color: Color| {
        let mut style = Style::new();
        style.insert(PropertyId::Width, ParsedValue::Length(Length::px(30.0)));
        style.insert(PropertyId::Height, ParsedValue::Length(Length::px(10.25)));
        style.insert(PropertyId::BackgroundColor, ParsedValue::color_like(color));
        style.set_transform(transform);
        style
    };
    let turn = |frame: usize| match frame % 3 {
        0 => Transform::new([Rotate::z(Angle::deg(frame as f32 * 7.5))]),
        1 => Transform::new([Scale::xy(1.0 + frame as f32 * 0.125, 1.0)]),
        _ => Transform::new([Translate::xy(
            Length::px(frame as f32 * 2.25),
            Length::px(1.5),
        )]),
    };
    let element = |id: u64, style: Style| {
        let mut element = Element::new_with_id(id, 0.0, 0.0, 0.0, 0.0);
        element.apply_style(style);
        Box::new(element)
    };
    let mut root_style = Style::new();
    root_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().into()),
    );
    root_style.insert(PropertyId::Width, ParsedValue::Length(Length::px(300.0)));
    root_style.insert(PropertyId::Height, ParsedValue::Length(Length::px(200.0)));
    root_style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(240, 240, 240)),
    );
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, element(0xfeed_9840, root_style));
    let red = Color::rgb(200, 40, 40);
    let leaves = [0xfeed_9841, 0xfeed_9842]
        .map(|id| commit_child(&mut arena, root, element(id, leaf(turn(1), red))));
    let mut properties = PropertyTrees::default();
    let mut generations = PaintGenerationTracker::default();
    let mut cache = RecordingCache::default();
    for frame in 0..10 {
        // The leaves turn at frames 2, 4, 7 and 9, as the placement-only
        // update writes it; a leaf recolors at frame 6.
        if [2, 4, 7, 9].contains(&frame) {
            for (index, &key) in leaves.iter().enumerate() {
                let style = leaf(turn(frame + index), red);
                let change = arena
                    .with_element_taken_ref_classified(key, |element, _| {
                        let change = element
                            .as_any_mut()
                            .downcast_mut::<Element>()
                            .unwrap()
                            .apply_placement_style(&style);
                        (change, None)
                    })
                    .unwrap();
                assert_eq!(change, crate::view::node_arena::NodeChange::Move);
                arena.mark_moved_dirty(key, DirtyFlags::RUNTIME);
            }
        }
        if frame == 6 {
            crate::view::test_support::get_element_mut::<Element>(&arena, leaves[1])
                .set_background_color(Color::rgb(40, 200, 40));
        }
        let (measure, place) = constraints();
        measure_and_place(&mut arena, root, measure, place);
        crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty(
            &mut arena,
            root,
            DirtyFlags::ALL,
        );
        properties.sync(&arena, &[root]);
        generations.sync(&arena, &[root], &properties);
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "frame {frame}");
        if [2, 4, 9].contains(&frame) {
            assert_eq!(cache.subtrees.hits, 1, "frame {frame}");
        }
    }
}
