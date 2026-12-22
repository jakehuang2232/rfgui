//! Frames that keep targets from the ones before, against frames that keep
//! nothing.

use super::*;
use crate::view::frame_graph::execution_failure_test_support::arm_after;
use crate::view::paint::tests::scene_tests::frames::{change, split_into_blocks};
use crate::view::viewport::allocation_errors::creation_failure_test_support::fail;

fn largest_difference(a: &[u8], b: &[u8]) -> u8 {
    let differences = std::iter::zip(a, b).map(|(a, b)| a.abs_diff(*b));
    differences.max().unwrap_or(0)
}

/// Every other frame goes back to the recording, so that content returns.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn kept_targets_draw_the_same_pixels() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let (mut reused, mut drawn) = (0, 0);
    for scale in [1.0, 1.5] {
        let mut scratch = SceneRenderer::new();
        for seed in 0..40 {
            let mut random = Random(seed);
            let mut recorded = random_tree(&mut random);
            split_into_blocks(&mut recorded);
            let mut keeping = SceneRenderer::new();
            // Now and then nothing fits, or not everything.
            let budget = [BUDGET, BUDGET, 100_000][random.below(3)];
            for frame in 0..8 {
                let mut artifact = recorded.clone();
                if frame % 2 == 1 {
                    change(&mut artifact, &mut random);
                }
                let view = view(scale, [0.0; 2], None);
                let (kept, uses) = keeping.draw(gpu, &artifact, &view, budget)?;
                scratch.scene = PlannedScene::default();
                let (fresh, all) = scratch.draw(gpu, &artifact, &view, 0)?;
                assert!(all.iter().all(|&it| it == TargetUse::Draw(None)));
                let by = largest_difference(&kept, &fresh);
                assert!(
                    by <= BLENDED_ONCE,
                    "seed {seed}, frame {frame}, {scale}: {by}"
                );
                let is_drawn = |it: &&TargetUse| matches!(it, TargetUse::Draw(_));
                drawn += uses.iter().filter(is_drawn).count();
                reused += uses.len() - uses.iter().filter(is_drawn).count();
            }
        }
    }
    println!("{reused} reused, {drawn} drawn");
    assert!(reused > drawn / 2);
    Ok(())
}

/// Whatever of the frame was drawn before it failed.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn nothing_of_a_failed_frame_is_shown_later() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let view = view(1.0, [0.0; 2], None);
    let recorded = random_tree(&mut Random(3));
    let mut changed = recorded.clone();
    for effect in &mut changed.effect_nodes {
        effect.opacity *= 0.5;
    }
    let mut renderer = SceneRenderer::new();
    let (expected, first) = renderer.draw(gpu, &recorded, &view, BUDGET)?;
    assert!(!first.is_empty());
    let steps = {
        let fault = arm_after(usize::MAX);
        renderer.draw(gpu, &changed, &view, BUDGET)?;
        fault.steps()
    };
    for after in 1..=steps {
        renderer.draw(gpu, &recorded, &view, BUDGET)?;
        let fault = arm_after(after);
        assert!(renderer.draw(gpu, &changed, &view, BUDGET).is_err());
        assert!(fault.fired());
        drop(fault);
        renderer.viewport.abort_offscreen_test_frame();
        let (pixels, uses) = renderer.draw(gpu, &recorded, &view, BUDGET)?;
        assert!(pixels == expected, "after step {after} of {steps}");
        assert!(uses.iter().all(|it| matches!(it, TargetUse::Draw(_))));
    }
    Ok(())
}

/// While there is no memory for the targets, the frame goes without them.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn targets_come_back_once_there_is_memory_for_them() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let view = view(1.0, [0.0; 2], None);
    let (mut missed, mut scratch) = (0, SceneRenderer::new());
    for seed in 0..20 {
        let mut random = Random(seed);
        let mut artifact = random_tree(&mut random);
        split_into_blocks(&mut artifact);
        let mut keeping = SceneRenderer::new();
        keeping.may_miss = true;
        keeping.draw(gpu, &artifact, &view, BUDGET)?;
        for _ in 0..3 {
            change(&mut artifact, &mut random);
            let failures = fail("Scene Target");
            keeping.draw(gpu, &artifact, &view, BUDGET)?;
            missed += keeping.viewport.missing_work_retries_for_test();
            drop(failures);
            let (pixels, _) = keeping.draw(gpu, &artifact, &view, BUDGET)?;
            assert_eq!(keeping.viewport.missing_work_retries_for_test(), 0);
            scratch.scene = PlannedScene::default();
            let (expected, _) = scratch.draw(gpu, &artifact, &view, 0)?;
            let by = largest_difference(&pixels, &expected);
            assert!(by <= BLENDED_ONCE, "seed {seed}: {by}");
        }
    }
    println!("{missed} frames missed something");
    assert!(missed > 10);
    Ok(())
}
