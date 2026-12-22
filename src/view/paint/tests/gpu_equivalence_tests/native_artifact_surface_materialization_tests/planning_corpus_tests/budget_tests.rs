use super::super::style_pipeline_tests::read_submitted_texture;
use super::*;

const WINDOW: [u32; 2] = [1280, 720];
const LIMIT: u64 = 128 * 1024 * 1024;

fn window_fixture(layers: usize) -> Fixture {
    let mut arena = new_test_arena();
    let mut roots = Vec::new();
    for index in 0..layers {
        let size = WINDOW.map(|v| v as f32);
        let mut s = style(size, None, Some(RED));
        s.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
        let root = commit_element(
            &mut arena,
            Box::new(element(0xc3_b000 + index as u64, size, s)),
        );
        // Overlap the red background so group opacity requires a full
        // surface even when a single fill could draw into the receiver.
        let patch = [8.0, 8.0];
        commit_child(
            &mut arena,
            root,
            Box::new(element(
                0xc3_b200 + index as u64,
                patch,
                style(patch, Some([636.0, 356.0]), Some(RED)),
            )),
        );
        roots.push(root);
    }
    Fixture {
        arena,
        roots,
        paint_owners: vec![],
        probes: vec![],
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_full_window_budget_descriptors_and_reuse() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native GPU");
    for layers in [1, 3, 10] {
        for initial_dpr in [1_u32, 2] {
            if layers == 10 && initial_dpr == 2 {
                continue;
            }
            let f = window_fixture(layers);
            let mut viewport = Viewport::new();
            viewport.install_single_viewport_forest_for_test(f.arena, f.roots);
            let mut first = std::collections::HashMap::<
                u32,
                Vec<(
                    crate::view::frame_graph::PersistentTextureKey,
                    crate::view::frame_graph::TextureDesc,
                )>,
            >::new();
            // Ten layers cross the cache budget on DPR 1 -> 2, then return
            // to 1. Past the budget one layer is drawn every frame without
            // being kept; every DPR change rasters the kept layers again.
            let sequence = if layers == 10 {
                vec![1, 1, 2, 2, 1, 1]
            } else {
                vec![initial_dpr; 3]
            };
            for (frame, dpr) in sequence.iter().copied().enumerate() {
                let [physical_width, physical_height] = WINDOW.map(|side| side * dpr);
                let layer_bytes = u64::from(physical_width) * u64::from(physical_height) * 4;
                viewport.begin_offscreen_test_frame(
                    gpu.device.clone(),
                    gpu.queue.clone(),
                    WINDOW[0] * dpr,
                    WINDOW[1] * dpr,
                    FORMAT,
                )?;
                viewport.set_scale_factor(dpr as f32);
                assert_eq!(viewport.logical_size(), (1280.0, 720.0));
                let observed = viewport.render_single_viewport_scene_for_test()?;
                let pixels =
                    read_submitted_texture(&observed.texture, gpu, WINDOW.map(|v| v * dpr))?;
                // Repeated independent half-opacity red roots: alpha = 1 - 0.5^N.
                // Probe opposite corners and center.
                let alpha = ((1.0 - 0.5_f32.powi(layers as i32)) * 255.0).round() as u8;
                for [x, y] in [[4, 4], [640, 360], [1275, 715]] {
                    let at = ((y * dpr * WINDOW[0] * dpr + x * dpr) * 4) as usize;
                    assert!(
                        pixels[at..at + 4]
                            .iter()
                            .zip([255, 0, 0, alpha])
                            .all(|(a, b)| a.abs_diff(b) <= 1),
                        "{layers}/{dpr}/{frame} {x},{y}: {:?}",
                        &pixels[at..at + 4]
                    );
                }
                let kept = layers.min((LIMIT / layer_bytes) as usize);
                assert_eq!(observed.color_targets.len(), kept);
                assert_eq!(observed.texture_bytes, layer_bytes * kept as u64);
                let cached = if frame > 0 && sequence[frame - 1] == dpr {
                    DebugSurfaceAction::Reuse
                } else {
                    DebugSurfaceAction::Reraster
                };
                assert_eq!(
                    observed
                        .actions
                        .iter()
                        .filter(|action| **action == DebugSurfaceAction::Transient)
                        .count(),
                    layers - kept
                );
                assert!(observed.actions.iter().all(|action| *action == cached
                    || *action == DebugSurfaceAction::Transient));
                for (key, desc) in &observed.color_targets {
                    assert_eq!(
                        (desc.width(), desc.height()),
                        (physical_width, physical_height)
                    );
                    assert!(viewport.has_compatible_persistent_render_target(*key, desc));
                }
                let first = first
                    .entry(dpr)
                    .or_insert_with(|| observed.color_targets.clone());
                assert_eq!(&observed.color_targets, first);
            }
            eprintln!("full window: layers={layers} DPR sequence={sequence:?} passed");
        }
    }
    Ok(())
}
