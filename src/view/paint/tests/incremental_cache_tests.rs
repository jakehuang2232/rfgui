use super::*;

#[test]
fn replay_preserves_full_recording_across_content_and_opacity_edits() {
    let (arena, root, mut properties, mut generations) =
        prepared_leaf(0xfeed_9001, Color::rgb(255, 0, 0), 0.5, false);
    let mut recording = SceneRecorder::default();
    // Ordered sequence: cold, unchanged, color only, unchanged, opacity only,
    // then explicit cache release and reconstruction of the same content.
    for frame in 0..6 {
        if frame == 2 {
            let mut node = arena.get_mut(root).unwrap();
            let element = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
            let mut style = Style::new();
            style.insert(
                PropertyId::Layout,
                ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
            );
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
            recording = SceneRecorder::default();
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
        let recorded = recording.stats.recorded_nodes;
        if [0, 2, 5].contains(&frame) {
            assert_eq!(recorded, 1, "changed or without a past, frame {frame}");
        } else {
            // Opacity is no input of what is drawn.
            assert_eq!(recorded, 0, "frame {frame}");
        }
    }
}

#[test]
fn valid_unknown_host_always_runs_its_full_hook() {
    let (arena, root, records, properties, generations) = counting_host();
    let mut cache = SceneRecorder::default();
    for frame in 1..=3 {
        let _ = record_surface_dag_frame_artifact_cached(
            &arena,
            &[root],
            &properties,
            &generations,
            &mut cache,
        );
        assert_eq!(records.load(Ordering::Relaxed), frame);
    }
}

#[test]
fn absent_owners_release_recorded_commands_before_reentry() {
    let (arena, root, properties, generations) =
        prepared_leaf(0xfeed_9002, Color::rgb(255, 0, 0), 0.5, false);
    let mut cache = SceneRecorder::default();
    for roots in [&[root][..], &[root][..], &[][..], &[root][..]] {
        let _ = record_surface_dag_frame_artifact_cached(
            &arena,
            roots,
            &properties,
            &generations,
            &mut cache,
        );
    }
    assert_eq!(cache.stats.recorded_nodes, 1, "nothing is kept of it");
}

#[test]
fn large_optional_payload_does_not_set_every_command_storage_size() {
    use std::mem::size_of;
    assert!(size_of::<PaintOp>() < size_of::<PreparedScrollbarOverlayOp>());
    assert!(
        size_of::<PaintPayloadIdentity>() < size_of::<artifact::PreparedScrollbarOverlayIdentity>()
    );
}

mod child_list_tests;
mod native_observation_tests;
mod subtree_recording_tests;
mod topology_history_tests;
