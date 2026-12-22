use super::super::style_pipeline_tests::read_submitted_texture;
use super::*;
use crate::view::frame_graph::execution_failure_test_support::arm_after;

const SIZE: [u32; 2] = [96, 64];

fn forest() -> Fixture {
    let mut arena = new_test_arena();
    let mut group_style = style([48.0, 24.0], Some([0.0, 0.0]), None);
    group_style.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
    let group = commit_element(
        &mut arena,
        Box::new(element(0xc3_f001, [48.0, 24.0], group_style)),
    );
    for (index, x, color) in [(0, 4.0, RED), (1, 24.0, BLUE)] {
        let mut s = style([16.0, 16.0], Some([x, 4.0]), Some(color));
        s.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
        commit_child(
            &mut arena,
            group,
            Box::new(element(0xc3_f002 + index, [16.0, 16.0], s)),
        );
    }
    let mut s = style([12.0, 12.0], Some([64.0, 4.0]), Some(GREEN));
    s.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
    let independent = commit_element(&mut arena, Box::new(element(0xc3_f010, [12.0, 12.0], s)));
    // The independent probe must still exercise a fourth physical target.
    commit_child(
        &mut arena,
        independent,
        Box::new(element(
            0xc3_f011,
            [6.0, 6.0],
            style([6.0, 6.0], Some([2.0, 2.0]), Some(GREEN)),
        )),
    );
    Fixture {
        arena,
        roots: vec![group, independent],
        paint_owners: vec![],
        probes: vec![
            ("first branch", [8, 8], [255, 0, 0, 64]),
            ("second branch", [28, 8], [0, 0, 255, 64]),
            ("independent root", [68, 8], [0, 255, 0, 128]),
            ("between branches", [22, 8], CLEAR),
            ("below group", [8, 28], CLEAR),
        ],
    }
}

fn install() -> Viewport {
    let f = forest();
    let mut viewport = Viewport::new();
    viewport.install_single_viewport_forest_for_test(f.arena, f.roots);
    viewport
}

fn begin(viewport: &mut Viewport, gpu: &NativeGpu, dpr: u32) -> Result<(), String> {
    viewport.begin_offscreen_test_frame(
        gpu.device.clone(),
        gpu.queue.clone(),
        SIZE[0] * dpr,
        SIZE[1] * dpr,
        FORMAT,
    )?;
    viewport.set_scale_factor(dpr as f32);
    assert_eq!(viewport.logical_size(), (96.0, 64.0));
    Ok(())
}

fn pixels(pixels: &[u8], dpr: u32) {
    for (name, [x, y], expected) in forest().probes {
        let at = ((y * dpr * SIZE[0] * dpr + x * dpr) * 4) as usize;
        assert!(
            pixels[at..at + 4]
                .iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "{name} DPR={dpr}: {:?}",
            &pixels[at..at + 4]
        );
    }
}

/// A warm frame has no use for the branches: their group's target already
/// shows them.
fn actions(warm: bool) -> Vec<DebugSurfaceAction> {
    if warm {
        vec![DebugSurfaceAction::Reuse; 2]
    } else {
        vec![DebugSurfaceAction::Reraster; 4]
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_multi_target_failure_at_every_execution_step_recovers_the_whole_forest()
-> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native GPU");
    for dpr in [1_u32, 2] {
        let mut baseline = install();
        let mut counts = Vec::new();
        for warm in [false, true] {
            begin(&mut baseline, gpu, dpr)?;
            let counter = arm_after(usize::MAX);
            let observed = baseline.render_single_viewport_scene_for_test()?;
            pixels(
                &read_submitted_texture(&observed.texture, gpu, SIZE.map(|v| v * dpr))?,
                dpr,
            );
            assert_eq!(observed.actions, actions(warm));
            assert_eq!(observed.color_targets.len(), observed.actions.len());
            assert!(!counter.fired());
            assert!(counter.steps() > 0);
            if !warm {
                assert!(
                    counter.steps() >= 4,
                    "cold execution must visit multiple targets"
                );
            }
            counts.push(counter.steps());
        }
        // Enumerate every actual cold and warm execute step, including the last
        // one just before commit/submit. No hard-coded pass order is assumed.
        for (warm, steps) in [(false, counts[0]), (true, counts[1])] {
            for step in 1..=steps {
                let mut viewport = install();
                if warm {
                    begin(&mut viewport, gpu, dpr)?;
                    viewport.render_single_viewport_scene_for_test()?;
                }
                begin(&mut viewport, gpu, dpr)?;
                {
                    let fault = arm_after(step);
                    viewport.render_single_viewport_execution_failure_for_test()?;
                    assert!(fault.fired());
                    assert_eq!(fault.steps(), step);
                }
                // A failed cold frame leaves nothing to rely on, and a warm one
                // had no target to draw. The frame after it redraws no more
                // than that. All outputs still have independent probes.
                for recovery in 0..2 {
                    begin(&mut viewport, gpu, dpr)?;
                    let observed = viewport.render_single_viewport_scene_for_test()?;
                    pixels(
                        &read_submitted_texture(&observed.texture, gpu, SIZE.map(|v| v * dpr))?,
                        dpr,
                    );
                    assert_eq!(observed.actions, actions(warm || recovery == 1));
                    assert_eq!(observed.color_targets.len(), observed.actions.len());
                    for (key, desc) in &observed.color_targets {
                        assert!(viewport.has_compatible_persistent_render_target(*key, desc));
                    }
                }
            }
            eprintln!(
                "multi target DPR={dpr} warm={warm}: all {steps} execution failure positions recovered"
            );
        }
    }
    Ok(())
}
