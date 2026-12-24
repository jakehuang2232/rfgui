//! Production redraw admission, with acquisition deferred until surface execution.
use rfgui::platform::RecordingPlatform;
use rfgui::style::{Color, Length, Opacity, ScrollDirection, Transition, TransitionProperty};
use rfgui::time::{Duration, Instant};
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::{Element, TextArea, Viewport};
use std::sync::Arc;

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

fn redraw(
    gpu: &gpu::Gpu,
    viewport: &mut Viewport,
    root: &RsxNode,
    size: [u32; 2],
    dpr: f32,
    now: Instant,
) -> Result<Option<Vec<u8>>, String> {
    viewport
        .render_rsx_redraw_offscreen_for_test(
            root,
            gpu.device.clone(),
            gpu.queue.clone(),
            size,
            dpr,
            now,
        )?
        .map(|texture| gpu.read(&texture, size))
        .transpose()
}

/// Whether a frame was asked for since the last call.
fn take_redraw(viewport: &mut Viewport) -> bool {
    let asked = viewport.redraw_requested();
    viewport.flush_platform();
    asked
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// The pixel at logical point `[x, y]` of a frame rendered at `dpr`.
fn pixel_at(pixels: &[u8], size: [u32; 2], dpr: u32, [x, y]: [u32; 2]) -> [u8; 4] {
    let at = ((y * dpr * size[0] + x * dpr) * 4) as usize;
    pixels[at..at + 4].try_into().unwrap()
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn surface_acquisition_failure_aborts_without_submit_and_retries_the_same_renderer()
-> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let cases = [true, false]
        .into_iter()
        .flat_map(|forwarded| [1, 2].map(move |dpr| (forwarded, dpr)));
    for (forwarded, dpr) in cases {
        let mut viewport = Viewport::new();
        // An opaque clear lets the compiler forward the root straight into
        // the surface; a translucent one keeps it offscreen behind a present
        // blit.
        let alpha = if forwarded { 255 } else { 0 };
        viewport.set_clear_color(Box::new(Color::rgba(0, 0, 0, alpha)));
        let root = rsx! { <Element style={{
            width: Length::px(40.), height: Length::px(40.),
            background_color: Color::hex("#ff0000"),
        }} /> };
        let size = [64 * dpr, 64 * dpr];
        let now = Instant::now();
        viewport.fail_next_surface_acquisition_for_test();
        let (failed, work) = rfgui::ui::profile_ui_work(|| {
            redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)
        });
        assert!(failed?.is_none());
        if forwarded {
            // The first pass already draws into the surface, so acquisition
            // fails before any pass is recorded.
            assert_eq!(work.graphics_passes_recorded, 0, "DPR {dpr}");
        } else {
            assert!(
                work.graphics_passes_recorded > 0,
                "offscreen passes precede acquisition"
            );
        }
        assert_eq!(viewport.frame_acquisition_count_for_test(), 1);
        assert_eq!(
            viewport.renderer_performance_sample().2.0,
            0,
            "aborted encoder never submits"
        );
        // The surface may stay unavailable (locked screen, sleeping
        // display): the retry waits a frame instead of redrawing at once,
        // and each further failure doubles the wait.
        assert!(!take_redraw(&mut viewport));
        assert_eq!(
            rfgui::ui::next_timer_deadline(),
            Some(now + Duration::from_millis(16))
        );
        viewport.fail_next_surface_acquisition_for_test();
        assert!(redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.is_none());
        assert!(!take_redraw(&mut viewport));
        assert_eq!(
            rfgui::ui::next_timer_deadline(),
            Some(now + Duration::from_millis(32))
        );

        // Admission retains the obligation, so the next redraw retries.
        let recovered = redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.unwrap();
        assert_eq!(viewport.frame_acquisition_count_for_test(), 3);
        assert_eq!(viewport.renderer_performance_sample().2.0, 1);
        assert_eq!(rfgui::ui::next_timer_deadline(), None);
        assert_eq!(
            pixel_at(&recovered, size, dpr, [20, 20]),
            RED,
            "recovered frame DPR {dpr}, forwarded {forwarded}"
        );
        assert!(redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.is_none());
        assert_eq!(viewport.frame_acquisition_count_for_test(), 3);
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn unchanged_redraws_do_not_acquire_or_submit_and_changes_preserve_pixels() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    for dpr in [1, 2] {
        let mut viewport = Viewport::new();
        viewport.set_clear_color(Box::new(Color::rgba(0, 0, 0, 0)));
        let root = rsx! { <Element style={{
            width: Length::px(40.), height: Length::px(40.),
            background_color: Color::hex("#ff0000"),
            hover: { background_color: Color::hex("#0000ff") },
        }} /> };
        let now = Instant::now();
        let mut size = [64 * dpr, 64 * dpr];
        let first = redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.unwrap();
        assert_eq!(pixel_at(&first, size, dpr, [20, 20]), RED, "DPR {dpr}");
        let before = viewport.renderer_performance_sample().2;
        let acquires = viewport.frame_acquisition_count_for_test();
        for _ in 0..20 {
            viewport.request_redraw();
            viewport.flush_platform();
            let (frame, work) = rfgui::ui::profile_ui_work(|| {
                redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)
            });
            assert!(frame?.is_none());
            assert_eq!(
                work.animation_request_observations, 1,
                "one scheduling observation per clean root per redraw attempt"
            );
        }
        assert_eq!(viewport.renderer_performance_sample().2, before);
        assert_eq!(viewport.frame_acquisition_count_for_test(), acquires);

        viewport.set_pointer_position_viewport(10., 10.);
        viewport.dispatch_pointer_move_event();
        let hover = redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.unwrap();
        assert_eq!(pixel_at(&hover, size, dpr, [20, 20]), BLUE, "DPR {dpr}");
        viewport.clear_pointer_position_viewport();
        let leave = redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.unwrap();
        assert_eq!(first, leave);
        size = [80 * dpr, 80 * dpr];
        let resize = redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.unwrap();
        assert!(redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.is_none());
        viewport.set_clear_color(Box::new(Color::rgb(0, 255, 0)));
        let clear = redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.unwrap();
        assert_ne!(resize, clear);
        assert_eq!(
            pixel_at(&clear, size, dpr, [60, 60]),
            [0, 255, 0, 255],
            "DPR {dpr}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn caret_deadline_survives_skipped_redraws() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let root = rsx! { <TextArea content={"M".to_string()} /> };
    let mut viewport = Viewport::new();
    let now = Instant::now();
    let size = [120, 60];
    redraw(&gpu, &mut viewport, &root, size, 1., now)?.unwrap();
    viewport.set_focused_node_id(Some(viewport.node_arena().roots()[0]));
    let visible = redraw(&gpu, &mut viewport, &root, size, 1., now)?.unwrap();
    for millis in [1, 100, 529] {
        assert!(
            redraw(
                &gpu,
                &mut viewport,
                &root,
                size,
                1.,
                now + Duration::from_millis(millis)
            )?
            .is_none()
        );
        assert_eq!(
            rfgui::ui::next_timer_deadline(),
            Some(now + Duration::from_millis(530))
        );
    }
    let hidden = redraw(
        &gpu,
        &mut viewport,
        &root,
        size,
        1.,
        now + Duration::from_millis(530),
    )?
    .unwrap();
    assert_ne!(visible, hidden, "");
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn asynchronous_resource_completion_wakes_a_clean_scene() -> Result<(), String> {
    use rfgui::view::{Image, ImageSource, Svg, SvgSource, hold_next_resource_load_for_test};
    let gpu = gpu::Gpu::new()?;
    let now = Instant::now();
    let path =
        std::env::temp_dir().join(format!("rfgui-demand-resource-{}.png", std::process::id()));
    image::RgbaImage::from_pixel(32, 32, image::Rgba(RED))
        .save(&path)
        .unwrap();
    let image = rsx! { <Image source={ImageSource::Path(path.clone())}
    style={{ width: Length::px(32.), height: Length::px(32.) }} /> };
    let svg = rsx! { <Svg source={SvgSource::Content(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="red"/></svg>"#.into()
    )} style={{ width: Length::px(32.), height: Length::px(32.) }} /> };
    let idle = rsx! { <Element style={{width: Length::px(40.), height: Length::px(40.)}} /> };
    let mut unrelated = Viewport::new();
    let draw = |v: &mut Viewport, tree: &RsxNode| redraw(&gpu, v, tree, [64, 64], 1., now);
    draw(&mut unrelated, &idle)?.unwrap();
    for (tree, is_svg) in [(&image, false), (&svg, true)] {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut views = [0, 1].map(|id| {
            let tx = tx.clone();
            Viewport::with_platform(RecordingPlatform {
                on_wake: Some(Arc::new(move || _ = tx.send(id))),
                ..Default::default()
            })
        });
        let hold = hold_next_resource_load_for_test();
        for view in &mut views {
            let before = draw(view, tree)?.unwrap();
            assert_ne!(pixel_at(&before, [64, 64], 1, [12, 12]), RED);
            assert!(draw(view, tree)?.is_none());
            view.flush_platform();
        }
        let wait_for_both = || {
            let mut ids = [
                rx.recv_timeout(Duration::from_secs(5)).unwrap(),
                rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            ];
            ids.sort();
            assert_eq!(ids, [0, 1]);
            assert!(rx.try_recv().is_err());
        };
        drop(hold);
        wait_for_both();
        if is_svg {
            // Document and raster completion are distinct notifications.
            let hold_raster = hold_next_resource_load_for_test();
            for v in views.iter_mut().rev() {
                assert!(take_redraw(v));
                // The document alone shows nothing new, so nothing is drawn.
                assert!(draw(v, tree)?.is_none());
                assert!(draw(v, tree)?.is_none());
            }
            drop(hold_raster);
            wait_for_both();
        }
        assert!(draw(&mut unrelated, &idle)?.is_none());
        for view in &mut views {
            assert!(take_redraw(view));
            let ready = draw(view, tree)?.expect("reader lost its completion");
            assert_eq!(pixel_at(&ready, [64, 64], 1, [12, 12]), RED);
            assert!(draw(view, tree)?.is_none());
        }
        if is_svg {
            // A third viewport adopts an already-ready raster after its freeze.
            let mut late = Viewport::new();
            draw(&mut late, tree)?.unwrap();
            assert!(take_redraw(&mut late));
            let ready = draw(&mut late, tree)?.unwrap();
            assert_eq!(pixel_at(&ready, [64, 64], 1, [12, 12]), RED);
            assert!(draw(&mut late, tree)?.is_none());
        }
    }
    std::fs::remove_file(path).unwrap();
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn transition_final_sample_renders_then_settles() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let root = rsx! { <Element style={{
        width: Length::px(40.), height: Length::px(40.),
        background_color: Color::hex("#ff0000"),
        transition: [Transition::new(TransitionProperty::BackgroundColor, 100)],
        hover: { background_color: Color::hex("#0000ff") },
    }} /> };
    let mut viewport = Viewport::new();
    viewport.set_clear_color(Box::new(Color::rgba(0, 0, 0, 0)));
    let now = Instant::now();
    let size = [64, 64];
    let idle = redraw(&gpu, &mut viewport, &root, size, 1., now)?.unwrap();
    // Warm past cold-commit wall-clock initialization before deterministic samples.
    let now = now + Duration::from_secs(1);
    let _ = redraw(&gpu, &mut viewport, &root, size, 1., now)?;
    viewport.set_pointer_position_viewport(10., 10.);
    viewport.dispatch_pointer_move_event();
    viewport.flush_platform();
    // The transition starts from what is already shown. A frame that draws
    // nothing leaves the next one to a timer.
    assert!(redraw(&gpu, &mut viewport, &root, size, 1., now)?.is_none());
    assert_eq!(
        rfgui::ui::next_timer_deadline(),
        Some(now + Duration::from_millis(8))
    );
    let mut frames = vec![idle];
    for millis in [1, 25, 50, 101] {
        frames.push(
            redraw(
                &gpu,
                &mut viewport,
                &root,
                size,
                1.,
                now + Duration::from_millis(millis),
            )?
            .unwrap(),
        );
    }
    assert!(!viewport.is_animating());
    // The box goes from red to blue and never back toward red.
    let probes = frames
        .iter()
        .map(|pixels| pixel_at(pixels, size, 1, [20, 20]))
        .collect::<Vec<_>>();
    assert_eq!(probes.first(), Some(&RED), ": {probes:?}");
    assert_eq!(probes.last(), Some(&BLUE), ": {probes:?}");
    assert!(
        probes
            .windows(2)
            .all(|pair| pair[1][0] <= pair[0][0] && pair[1][2] >= pair[0][2]),
        ": {probes:?}"
    );
    if let Ok(path) = std::env::var("RFGUI_TRANSITION_PIXELS") {
        std::fs::create_dir_all(&path).unwrap();
        for (index, pixels) in frames.iter().enumerate() {
            std::fs::write(
                std::path::Path::new(&path).join(format!("-{index}.rgba")),
                pixels,
            )
            .unwrap();
        }
    }
    assert!(
        redraw(
            &gpu,
            &mut viewport,
            &root,
            size,
            1.,
            now + Duration::from_millis(200)
        )?
        .is_none()
    );
    Ok(())
}

/// Without a presentation there is no vertical sync to pace the frames.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn animation_that_shows_nothing_waits_on_a_timer_and_does_not_submit() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let root = rsx! { <Element style={{
        width: Length::px(40.), height: Length::px(40.), opacity: Opacity::new(1.),
        transition: [Transition::new(TransitionProperty::Opacity, 100)],
        hover: { opacity: Opacity::new(0.5) },
    }} /> };
    let mut viewport = Viewport::new();
    let now = Instant::now();
    let size = [64, 64];
    redraw(&gpu, &mut viewport, &root, size, 1., now)?.unwrap();
    let now = now + Duration::from_secs(1);
    let _ = redraw(&gpu, &mut viewport, &root, size, 1., now)?;
    let counts = viewport.renderer_performance_sample().2;
    let acquired = viewport.frame_acquisition_count_for_test();
    viewport.set_pointer_position_viewport(10., 10.);
    viewport.dispatch_pointer_move_event();
    viewport.flush_platform();
    for millis in [1, 25, 50] {
        let now = now + Duration::from_millis(millis);
        assert!(redraw(&gpu, &mut viewport, &root, size, 1., now)?.is_none());
        assert!(viewport.is_animating());
        assert!(!take_redraw(&mut viewport));
        assert_eq!(
            rfgui::ui::next_timer_deadline(),
            Some(now + Duration::from_millis(8))
        );
    }
    // The last sample asks for one more frame, which finds nothing to do.
    for millis in [200, 208] {
        let now = now + Duration::from_millis(millis);
        assert!(redraw(&gpu, &mut viewport, &root, size, 1., now)?.is_none());
        assert!(!viewport.is_animating());
    }
    assert_eq!(rfgui::ui::next_timer_deadline(), None);
    assert_eq!(viewport.renderer_performance_sample().2, counts);
    assert_eq!(viewport.frame_acquisition_count_for_test(), acquired);
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn explicit_redraw_and_geometry_overlay_submit_once_on_a_clean_scene() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    for dpr in [1, 2] {
        let root = rsx! { <Element style={{width: Length::px(40.), height: Length::px(40.), background_color: Color::hex("#ff0000")}} /> };
        let now = Instant::now();
        let size = [64 * dpr, 64 * dpr];
        let mut viewport = Viewport::new();
        let first = redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.unwrap();
        assert_eq!(pixel_at(&first, size, dpr, [20, 20]), RED, "DPR {dpr}");
        assert!(redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.is_none());
        let before = viewport.renderer_performance_sample().2;
        viewport
            .with_ui_runtime(rfgui::ui::use_viewport)
            .request_redraw();
        let explicit = redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.unwrap();
        assert_eq!(first, explicit);
        assert!(redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.is_none());
        viewport
            .with_ui_runtime(rfgui::ui::use_viewport)
            .set_debug_geometry_overlay(true);
        let overlay = redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.unwrap();
        assert_ne!(first, overlay);
        assert!(redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.is_none());
        viewport
            .with_ui_runtime(rfgui::ui::use_viewport)
            .set_debug_geometry_overlay(true);
        assert!(redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.is_none());
        viewport
            .with_ui_runtime(rfgui::ui::use_viewport)
            .set_debug_geometry_overlay(false);
        let restored = redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.unwrap();
        assert_eq!(first, restored);
        assert!(redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)?.is_none());
        assert_eq!(viewport.renderer_performance_sample().2.0, before.0 + 3);
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn hover_without_visual_styles_does_not_submit() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    // A scrollbar shows when scrolled, not when hovered.
    let root = rsx! {
        <Element style={{width: Length::px(40.), height: Length::px(40.), scroll_direction: ScrollDirection::Vertical}}>
            <Element style={{width: Length::px(40.), height: Length::px(90.), background_color: Color::hex("#ff0000")}} />
        </Element>
    };
    let mut viewport = Viewport::new();
    let now = Instant::now();
    let first = redraw(&gpu, &mut viewport, &root, [64, 64], 1., now)?.unwrap();
    assert_eq!(pixel_at(&first, [64, 64], 1, [20, 20]), RED, "");
    let counts = viewport.renderer_performance_sample().2;
    let acquired = viewport.frame_acquisition_count_for_test();
    for i in 0..40 {
        let x = if i % 2 == 0 { 10. } else { 50. };
        viewport.set_pointer_position_viewport(x, 10.);
        viewport.dispatch_pointer_move_event();
        assert!(
            redraw(
                &gpu,
                &mut viewport,
                &root,
                [64, 64],
                1.,
                now + Duration::from_millis(i * 50)
            )?
            .is_none()
        );
    }
    assert_eq!(viewport.renderer_performance_sample().2, counts);
    assert_eq!(viewport.frame_acquisition_count_for_test(), acquired);
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn presentation_binding_reuses_uniforms_and_preserves_resize_pixels() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    for dpr in [1, 2] {
        let root = rsx! { <Element style={{width: Length::px(40.), height: Length::px(40.), background_color: Color::hex("#ff0000")}} /> };
        let mut viewport = Viewport::new();
        let now = Instant::now();
        let mut frames = Vec::new();
        for side in [64, 96, 128, 64] {
            let size = [side * dpr, side * dpr];
            let mut stable = None;
            for frame in 0..6 {
                viewport
                    .with_ui_runtime(rfgui::ui::use_viewport)
                    .request_redraw();
                let (pixels, work) = rfgui::ui::profile_ui_work(|| {
                    redraw(&gpu, &mut viewport, &root, size, dpr as f32, now)
                });
                let pixels = pixels?.unwrap();
                let red_pixels = pixels
                    .chunks_exact(4)
                    .filter(|pixel| {
                        pixel[0] == 255 && pixel[1] == 0 && pixel[2] == 0 && pixel[3] == 255
                    })
                    .count();
                assert!(
                    ((38 * dpr * 38 * dpr) as usize..=(40 * dpr * 40 * dpr) as usize)
                        .contains(&red_pixels),
                    "presentation UVs must preserve the rectangle extent after resize (excluding antialiased edges): {red_pixels},, DPR {dpr}, size {side}"
                );
                for y in 0..size[1] {
                    for x in 0..size[0] {
                        if x >= 40 * dpr || y >= 40 * dpr {
                            let offset = ((y * size[0] + x) * 4) as usize;
                            assert_ne!(
                                &pixels[offset..offset + 4],
                                &[255, 0, 0, 255],
                                "red rectangle must not grow with the pooled target"
                            );
                        }
                    }
                }
                assert_eq!(
                    work.box_model_reads, 0,
                    "normal rendering must not collect diagnostic boxes"
                );
                assert_eq!(
                    work.box_model_reused_snapshots, 0,
                    "normal rendering must not clone diagnostic boxes"
                );
                if frame >= 2 {
                    assert_eq!(
                        work.present_bind_group_creations, 0,
                        "steady presentation must reuse binding and uniform"
                    );
                }
                if let Some(ref previous) = stable {
                    assert_eq!(&pixels, previous);
                }
                stable = Some(pixels);
            }
            let (boxes, reads) = rfgui::ui::profile_ui_work(|| viewport.frame_box_models().len());
            assert_eq!(boxes, 1);
            assert!(reads.box_model_reads + reads.box_model_reused_snapshots > 0);
            let (_, cached) = rfgui::ui::profile_ui_work(|| viewport.frame_box_models());
            assert_eq!(
                cached.box_model_reads + cached.box_model_reused_snapshots,
                0
            );
            frames.push(stable.unwrap());
        }
        // Resizing back to the first size restores its frame exactly.
        assert_eq!(frames[0], frames[3], "DPR {dpr}");
    }
    Ok(())
}

#[test]
#[ignore = "requires two independent native GPU devices"]
fn clicking_one_viewport_only_submits_its_pixels_and_the_survivor_keeps_rendering()
-> Result<(), String> {
    use rfgui::ui::{ClickEvent, global_state, render_root};
    use rfgui::view::viewport::PointerButton;

    fn build(view: &Viewport) -> RsxNode {
        view.with_ui_runtime(|| {
            render_root(|| {
                let selected = global_state(|| false);
                let color = if selected.get() { "#0000ff" } else { "#ff0000" };
                let toggle = move |_: &mut ClickEvent| selected.update(|flag| *flag = !*flag);
                rsx! {
                    <Element key={42_u32} on_click={toggle} style={{
                        width: Length::px(40.), height: Length::px(40.),
                        background_color: Color::hex(color),
                    }} />
                }
            })
        })
    }

    fn click(view: &mut Viewport) {
        view.set_pointer_position_viewport(10., 10.);
        view.dispatch_pointer_move_event();
        view.set_pointer_button_pressed(PointerButton::Left, true);
        view.dispatch_pointer_down_event(PointerButton::Left);
        view.set_pointer_button_pressed(PointerButton::Left, false);
        view.dispatch_pointer_up_event(PointerButton::Left);
        assert!(view.dispatch_click_event(PointerButton::Left));
    }

    let gpu_a = gpu::Gpu::new()?;
    let gpu_b = gpu::Gpu::new()?;
    for dpr in [1, 2] {
        let size = [64 * dpr, 64 * dpr];
        let mut a = Viewport::new();
        let mut b = Viewport::new();
        let mut root_a = build(&a);
        let mut root_b = build(&b);
        let draw = |gpu: &gpu::Gpu, view: &mut Viewport, root: &mut RsxNode| {
            // Match render_frame: idle draws must reuse the existing handler props.
            if view
                .with_ui_runtime(rfgui::ui::peek_state_dirty)
                .needs_rebuild()
            {
                *root = build(view);
            }
            let frame = redraw(gpu, view, root, size, dpr as f32, Instant::now())?;
            Ok::<_, String>(frame.map(|pixels| pixel_at(&pixels, size, dpr, [10, 10])))
        };
        assert_eq!(draw(&gpu_a, &mut a, &mut root_a)?, Some(RED));
        assert_eq!(draw(&gpu_b, &mut b, &mut root_b)?, Some(RED));
        assert_eq!(draw(&gpu_a, &mut a, &mut root_a)?, None);
        assert_eq!(draw(&gpu_b, &mut b, &mut root_b)?, None);
        let before = b.renderer_performance_sample().2;
        click(&mut a);
        assert_eq!(draw(&gpu_b, &mut b, &mut root_b)?, None);
        assert_eq!(draw(&gpu_a, &mut a, &mut root_a)?, Some(BLUE));
        assert_eq!(b.renderer_performance_sample().2, before);
        drop(root_a);
        drop(a);
        click(&mut b);
        assert_eq!(draw(&gpu_b, &mut b, &mut root_b)?, Some(BLUE));
        assert_eq!(b.renderer_performance_sample().2.0, before.0 + 1);
        assert_eq!(draw(&gpu_b, &mut b, &mut root_b)?, None);
    }
    Ok(())
}
