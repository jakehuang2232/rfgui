use super::*;

#[test]
fn replay_preserves_full_recording_across_content_and_opacity_edits() {
    let (arena, root, mut properties, mut generations) =
        prepared_leaf(0xfeed_9001, Color::rgb(255, 0, 0), 0.5, false);
    let mut recording = RecordingCache::default();
    // Ordered sequence: cold, unchanged, color only, unchanged, opacity only,
    // then explicit cache release and reconstruction of the same content.
    for frame in 0..6 {
        if frame == 2 {
            let mut node = arena.get_mut(root).unwrap();
            let element = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
            let mut style = Style::new();
            style.insert(PropertyId::Layout, ParsedValue::Layout(Layout::Grid));
            style.insert(
                PropertyId::BackgroundColor,
                ParsedValue::color_like(Color::rgb(0, 0, 255)),
            );
            element.apply_style(style);
            element.set_opacity(0.5);
        }
        if frame == 4 {
            arena
                .get_mut(root)
                .unwrap()
                .element
                .as_any_mut()
                .downcast_mut::<Element>()
                .unwrap()
                .set_opacity(0.25);
        }
        if frame == 5 {
            recording.finish(false);
        }
        properties.sync(&arena, &[root]);
        generations.sync(&arena, &[root], &properties);
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut recording,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        // Full structured debug includes all fields and operations; this fixture
        // has deterministic native rectangle payloads, no pointer debug values.
        assert_eq!(
            format!("{cached:?}"),
            format!("{fresh:?}"),
            "recording frame {frame}"
        );
        if frame == 4 {
            assert_eq!(
                recording.scope_store_hits, 1,
                "stable scope topology patches the current effect value"
            );
            assert_eq!(recording.scope_store_effect_updates, 1);
        }
        if frame == 4 {
            assert_eq!(recording.hits, 1, "opacity is no input of what is drawn");
        } else if frame == 1 || frame == 3 {
            assert_eq!(
                recording.scope_hits, 1,
                "unchanged live scopes share immutable storage"
            );
            assert_eq!(
                recording.scope_store_hits, 1,
                "unchanged observations replay the ordered snapshot store"
            );
            assert_eq!(recording.hits, 1);
            assert_eq!(recording.misses, 0);
        } else {
            assert_eq!(
                recording.hits, 0,
                "changed/released recording must not replay"
            );
        }
    }
}

#[test]
fn valid_unknown_host_always_runs_its_full_hook() {
    let (arena, root, records, properties, generations) = malformed_host(MalformedChunk::Valid);
    let mut cache = RecordingCache::default();
    for frame in 1..=3 {
        let _ = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        assert_eq!(records.load(Ordering::Relaxed), frame);
        assert_eq!(
            cache.hits, 0,
            "exact metadata alone cannot authorize a custom host"
        );
    }
}

#[test]
fn absent_owners_release_recorded_commands_before_reentry() {
    let (arena, root, properties, generations) =
        prepared_leaf(0xfeed_9002, Color::rgb(255, 0, 0), 0.5, false);
    let mut cache = RecordingCache::default();
    for roots in [&[root][..], &[root][..], &[][..], &[root][..]] {
        let _ = record_surface_dag_frame_artifact_cached(
            &arena,
            roots,
            &properties,
            &generations,
            &mut cache,
        );
    }
    assert_eq!(cache.hits, 0, "reentry cannot replay an evicted owner");
    assert_eq!(cache.misses, 1);
    assert_eq!(
        cache.scope_hits, 0,
        "reentry cannot retain an absent owner's scope either"
    );
    assert_eq!(
        cache.scope_store_hits, 0,
        "empty-frame store must replace the prior scope key"
    );
}

#[test]
fn large_optional_payload_does_not_set_every_command_storage_size() {
    use std::mem::size_of;
    assert!(size_of::<PaintOp>() < size_of::<PreparedScrollbarOverlayOp>());
    assert!(
        size_of::<PaintPayloadIdentity>() < size_of::<artifact::PreparedScrollbarOverlayIdentity>()
    );
}

#[test]
fn unknown_transparent_hosts_keep_the_second_capability_walk() {
    let (arena, root, _, properties, generations) = malformed_host(MalformedChunk::Transparent);
    let mut cache = RecordingCache::default();
    for frame in 1..=2 {
        let _ = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        let node = arena.get(root).unwrap();
        let host = node
            .element
            .as_any()
            .downcast_ref::<MalformedRecordingHost>()
            .unwrap();
        assert_eq!(
            host.capability_calls.load(Ordering::Relaxed),
            frame * 2,
            "no-chunk custom hosts still execute their original two-pass contract"
        );
    }
}

#[test]
fn unknown_hooks_disable_native_replay_during_the_second_walk() {
    let (mut arena, native, _, _) = prepared_leaf(0xfeed_9004, Color::rgb(255, 0, 0), 0.5, false);
    let unknown = commit_element(
        &mut arena,
        Box::new(MalformedRecordingHost {
            id: 45,
            malformed: MalformedChunk::Transparent,
            capability_calls: Arc::new(AtomicUsize::new(0)),
            full_records: Arc::new(AtomicUsize::new(0)),
        }),
    );
    let roots = [native, unknown];
    let (properties, generations) = sync_identity(&arena, &roots);
    let mut cache = RecordingCache::default();
    for _ in 0..3 {
        let _ = record_surface_dag_frame_artifact_cached(
            &arena,
            &roots,
            &properties,
            &generations,
            &mut cache,
        );
        assert_eq!(
            cache.hits, 0,
            "full walk must not substitute a preflight context for a current hook context"
        );
    }
}

#[test]
fn property_closure_replay_reads_live_values() {
    use crate::view::compositor::property_tree::LayoutPositionNodeId;
    for change in 0..3 {
        let (arena, root, mut trees, generations) =
            prepared_leaf(0xfeed_90a0 + change, Color::rgb(17, 43, 61), 0.5, false);
        let mut cache = RecordingCache::default();
        record_surface_dag_frame_artifact_cached(&arena, &[root], &trees, &generations, &mut cache);
        let position = LayoutPositionNodeId(root);
        assert!(trees.layout_positions.contains_key(&position));
        match change {
            0 => {
                trees
                    .layout_positions
                    .get_mut(&position)
                    .unwrap()
                    .translation_at_scroll_zero
                    .x += 3.0
            }
            1 => {
                trees
                    .visual_offsets
                    .values_mut()
                    .next()
                    .expect("visual fixture")
                    .offset
                    .y += 4.0
            }
            2 => {
                trees
                    .effects
                    .values_mut()
                    .next()
                    .expect("effect fixture")
                    .opacity = 0.25
            }
            _ => unreachable!(),
        }
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &trees,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &[root], &trees, &generations);
        assert_eq!(
            format!("{cached:?}"),
            format!("{fresh:?}"),
            "change {change}"
        );
        assert_eq!(
            cache.property_closure_hits, 1,
            "values are fetched through the prior closure"
        );
    }
}

#[test]
fn ancestor_effect_updates_preserve_current_scope_store_and_recording() {
    let (arena, roots, _) = prepared_plain_tree();
    let mut cache = RecordingCache::default();
    for (frame, opacity) in [0.5, 0.25, 0.75].into_iter().enumerate() {
        arena
            .get_mut(roots[0])
            .unwrap()
            .element
            .as_any_mut()
            .downcast_mut::<Element>()
            .unwrap()
            .set_opacity(opacity);
        let (properties, generations) = sync_identity(&arena, &roots);
        let cached = record_surface_dag_frame_artifact_cached(
            &arena,
            &roots,
            &properties,
            &generations,
            &mut cache,
        );
        let fresh = record_surface_dag_frame_artifact(&arena, &roots, &properties, &generations);
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "frame {frame}");
        assert_eq!(cache.scope_store_hits, usize::from(frame != 0));
        assert_eq!(cache.scope_store_effect_updates, usize::from(frame != 0));
    }
}

mod child_list_tests;
mod native_observation_tests;
mod subtree_recording_tests;
mod topology_history_tests;
