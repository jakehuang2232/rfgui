//! Run in release mode with a real GPU. Includes RSX construction, layout,
//! submission and waiting for completion. Readback and assertions are separate.
use super::*;
use rfgui::{style::Color, view::Text};
use rfgui_components::DynamicVirtualList;

#[test]
#[ignore = "release benchmark with a native GPU"]
fn mixed_rows_touch_scroll() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    rfgui::view::register_font_bytes(include_bytes!(
        "../../../../examples/assets/NotoSans-Regular.ttf"
    ));
    rfgui::view::set_default_font_families("Noto Sans", "Noto Sans", "Noto Sans");
    let mut view = Viewport::new();
    let size = [360, 480];
    view.set_size(size[0], size[1]);
    let start = Instant::now();
    let build: VirtualRowBuilder = Rc::new(|i| {
        let h = match i % 4 {
            0 => 56.,
            1 => 40.,
            _ => 32.,
        };
        let label = if i % 4 == 0 {
            format!("Record {i}\nSecond line")
        } else {
            format!("Record {i}")
        };
        let bg = if i % 2 == 0 {
            Color::rgb(16, 48, 96)
        } else {
            Color::rgb(32, 80, 144)
        };
        rsx! {<Element style={{width:Length::percent(100.),height:Length::px(h),background:bg,color:Color::rgb(255,255,255)}}>
            <Text>{label}</Text>
        </Element>}
    });
    let mut samples = Vec::new();
    let mut dispatch = Vec::new();
    let mut peak_nodes = 0;
    let mut peak_texture = 0;
    let mut last_y = 0.;
    for i in 0..=130u64 {
        let now = start + Duration::from_millis(i * 16);
        let timer = Instant::now();
        // Keep every contact within the surface. Each new press also interrupts inertia.
        if i > 0 {
            let step = (i - 1) % 20;
            if step == 0 {
                if i > 1 {
                    touch(&mut view, Up, (120., 130.), now - Duration::from_millis(12));
                }
                touch(
                    &mut view,
                    Down,
                    (120., 450.),
                    now - Duration::from_millis(8),
                );
            }
            touch(&mut view, Move, (120., 450. - (step + 1) as f32 * 16.), now);
        }
        if i >= 11 {
            dispatch.push(timer.elapsed().as_secs_f64() * 1e6);
        }
        let root=view.with_ui_runtime(||render_root(||rsx!{
            <DynamicVirtualList item_count={100_000} height={480.} estimated_row_height={40.} render_row={build.clone()}/>
        }));
        let f = view.render_rsx_offscreen_for_test(
            &root,
            gpu.device.clone(),
            gpu.queue.clone(),
            size,
            1.,
            start + Duration::from_millis(i * 16),
        )?;
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        let ms = timer.elapsed().as_secs_f64() * 1000.;
        if i >= 11 {
            samples.push(ms);
        }
        peak_nodes = peak_nodes.max(view.node_arena().len());
        peak_texture = peak_texture.max(f.texture_bytes);
        let offset = y(&view);
        if i > 0 {
            assert!(offset > last_y, "stalled at {offset} frame {i}");
        }
        last_y = offset;
        let pixels = gpu.read(&f.texture, size)?;
        for line in 0..480 {
            let p = (line * 360 + 300) * 4;
            assert!(
                pixels[p + 3] > 175,
                "blank row on frame {i} at line {line}, y={offset}, pixel={:?}",
                &pixels[p..p + 4]
            );
        }
    }
    touch(
        &mut view,
        Up,
        (120., 290.),
        start + Duration::from_millis(130 * 16 + 1),
    );
    assert_eq!(view.active_contact_count(), 0);
    assert!(
        (last_y - 2080.).abs() < 1.,
        "expected 130 moves of 16 pixels, got {last_y}"
    );
    // The application clock, not another pointer sample, must move the list.
    for i in 131..=140 {
        let root=view.with_ui_runtime(||render_root(||rsx!{
            <DynamicVirtualList item_count={100_000} height={480.} estimated_row_height={40.} render_row={build.clone()}/>
        }));
        let f = view.render_rsx_offscreen_for_test(
            &root,
            gpu.device.clone(),
            gpu.queue.clone(),
            size,
            1.,
            start + Duration::from_millis(i * 16),
        )?;
        assert!(y(&view) > last_y, "inertia stalled at frame {i}");
        last_y = y(&view);
        let pixels = gpu.read(&f.texture, size)?;
        for row in pixels.chunks_exact(360 * 4) {
            assert!(
                row[300 * 4 + 3] > 175,
                "blank line during inertia on frame {i}"
            );
        }
    }
    for (label, mut values) in [("dispatch_us", dispatch), ("input_to_gpu_ms", samples)] {
        values.sort_by(f64::total_cmp);
        eprintln!(
            "{label} samples={} p50={:.3} p95={:.3} p99={:.3} max={:.3}",
            values.len(),
            values[59],
            values[113],
            values[118],
            values[119]
        );
    }
    eprintln!("peak_nodes={peak_nodes} peak_texture_bytes={peak_texture} offset={last_y}");
    Ok(())
}
