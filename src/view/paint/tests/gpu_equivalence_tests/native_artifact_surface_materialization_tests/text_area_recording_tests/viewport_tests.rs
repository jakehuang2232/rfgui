use super::super::style_pipeline_tests::read_submitted_texture;
use super::*;

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_single_viewport_text_area_caret_selection_ime_artifact() -> Result<(), String> {
    run_frames()
}

fn run_frames() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native GPU");
    let _cleanup = TextGpuCleanup;
    for case in 0..4 {
        for dpr in [1_u32, 2] {
            // Fixture setup lays out the navigation/IME selection once. After
            // transfer, every frame re-enters production layout and paint in
            // this same Viewport. Read navigation geometry after that layout:
            // an outer scroll scope can change projected text line wrapping.
            let (arena, roots, caret) = fixture(case);
            let text_owner = arena.children_of(roots[0])[0];
            // The text area scrolls by itself, inside another scroll container.
            let mut outer_style = Style::new();
            outer_style.insert(
                PropertyId::Layout,
                ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
            );
            outer_style.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
            outer_style.insert(
                PropertyId::ScrollDirection,
                ParsedValue::ScrollDirection(ScrollDirection::Vertical),
            );
            outer_style.set_padding(
                crate::style::Padding::new()
                    .left(Length::px(8.0))
                    .top(Length::px(12.0)),
            );
            crate::view::test_support::get_element_mut::<Element>(&arena, roots[0])
                .apply_style(outer_style);
            let mut viewport = Viewport::new();
            viewport.install_single_viewport_forest_for_test(arena, roots);
            let mut targets = None;
            for frame in 0..3 {
                eprintln!("single Viewport TextArea case={case} DPR={dpr} frame={frame}");
                viewport.begin_offscreen_test_frame(
                    gpu.device.clone(),
                    gpu.queue.clone(),
                    EXTENT[0] * dpr,
                    EXTENT[1] * dpr,
                    FORMAT,
                )?;
                viewport.set_scale_factor(dpr as f32);
                assert_eq!(
                    viewport.logical_size(),
                    (EXTENT[0] as f32, EXTENT[1] as f32)
                );
                let observed = viewport.render_single_viewport_scene_for_test()?;
                let pixels =
                    read_submitted_texture(&observed.texture, gpu, EXTENT.map(|v| v * dpr))?;
                let current_caret = if case == 1 {
                    caret // The selection-over-spaces probe is fixture geometry.
                } else {
                    let node = viewport.node_arena().get(text_owner).unwrap();
                    let text = node.element.as_any().downcast_ref::<TextArea>().unwrap();
                    let (x, y, height) = text.caret_screen_position(viewport.node_arena()).unwrap();
                    assert!(height > 4.0);
                    // Above the letter after it, as in `fixture`.
                    [x, y + height * 0.5 - if case == 3 { 6.0 } else { 0.0 }]
                };
                // Colors and rectangle coverage still come from the same
                // independent oracle; no recorded op/readback supplies them.
                check_pixels(&pixels, current_caret, dpr, case);
                assert!(!observed.actions.is_empty(), "the group has a target");
                assert!(
                    observed.actions.iter().all(|a| *a
                        == if frame == 0 {
                            DebugSurfaceAction::Reraster
                        } else {
                            DebugSurfaceAction::Reuse
                        }),
                    "{case}/{dpr}/{frame}: {:?}",
                    observed.actions
                );
                assert_eq!(observed.actions.len(), observed.color_targets.len());
                for (key, desc) in &observed.color_targets {
                    assert!(viewport.has_compatible_persistent_render_target(*key, desc));
                }
                if let Some(first) = &targets {
                    assert_eq!(first, &observed.color_targets);
                } else {
                    targets = Some(observed.color_targets);
                }
            }
        }
    }
    Ok(())
}
