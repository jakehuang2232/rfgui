use super::super::super::super::scene_pixel_tests::Renderers;
use super::*;
use crate::view::paint::tests::scene_tests::planner::view;

/// Its texture is new, then kept, then drawn again for new content.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_source_in_a_scene_draws_the_same_pixels() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().unwrap());
    let (mut arena, root, host, _) = scene();
    let mut viewport = Viewport::new();
    for revision in [1, 1, 2] {
        {
            let mut node = arena.get_mut(host).unwrap();
            let host = node.element.as_any_mut().downcast_mut::<GpuHost>().unwrap();
            host.revision = revision;
            host.color = [1.0, revision as f32 - 1.0, 0.0, 1.0];
        }
        crate::view::viewport::layout_artifact_style_scene_for_test(
            &mut viewport,
            &mut arena,
            root,
            [80.0, 64.0],
        );
        arena.prepare_registered_paint_resources(PaintResourcePreparationContext {
            frame_number: revision,
            device_scale: 1.0,
            now: crate::time::Instant::now(),
        });
        let (properties, generations) = sync_identity(&arena, &[root]);
        let artifact =
            record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
        let is_source = |op: &PaintOp| matches!(op, PaintOp::PreparedGpu(_));
        assert!(artifact.ops.iter().any(is_source));
        let label = format!("revision {revision}");
        let difference = renderers.difference(&label, &artifact, &view(1.0, [0.0; 2], None));
        assert!(difference.is_some_and(|by| by <= 1), "{label}");
    }
    Ok(())
}
