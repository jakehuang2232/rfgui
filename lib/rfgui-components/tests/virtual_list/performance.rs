//! Run in release mode with a real GPU. Includes RSX construction, layout,
//! submission and waiting for completion. Readback and assertions are separate.
use super::*;
use rfgui::{
    style::Color,
    time::{Duration, Instant},
    ui::render_root,
    view::Text,
};
use rfgui_components::DynamicVirtualList;

#[test]
#[ignore = "release benchmark with a native GPU"]
fn mixed_rows_long_scroll() -> Result<(), String> {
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
    let mut peak_nodes = 0;
    let mut max_bytes = 0;
    let mut max_target = 0;
    let mut samples = Vec::new();
    let mut min_y = f32::MAX;
    let mut max_y = 0f32;
    for i in 0..210u64 {
        let timer = Instant::now();
        if i > 0 {
            // A continuous pass, long jumps, then a return towards the head.
            let y = match i {
                1..=69 => i * 97,
                70..=139 => ((i - 70) * 3_999_520) / 69,
                _ => ((209 - i) * 3_999_520) / 69,
            };
            scroll(&view, y as f32);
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
        if i == 0 {
            eprintln!("cold_ms={ms:.3}");
        }
        if i >= 10 {
            samples.push(ms);
        }
        peak_nodes = peak_nodes.max(view.node_arena().len());
        max_bytes = max_bytes.max(f.texture_bytes);
        for (_, wh) in &f.persistent_targets {
            max_target = max_target.max(wh[1]);
        }
        assert_eq!(view.omitted_paint_count_for_test(), 0);
        let arena = view.node_arena();
        let owner = arena.roots()[0];
        let y = arena.get(owner).unwrap().element.get_scroll_offset().1;
        min_y = min_y.min(y);
        max_y = max_y.max(y);
        let pixels = gpu.read(&f.texture, size)?;
        for line in 0..480 {
            let p = (line * 360 + 300) * 4;
            assert!(
                pixels[p + 3] > 175,
                "blank row on frame {i} at line {line}, y={y}, pixel={:?}",
                &pixels[p..p + 4]
            );
        }
    }
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "samples={} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3} max_ms={:.3} nodes={peak_nodes} peak_texture_bytes={max_bytes} peak_target_height={max_target} range={min_y}..{max_y}",
        samples.len(),
        samples[99],
        samples[189],
        samples[197],
        samples[199]
    );
    assert_eq!(samples.len(), 200);
    assert!(peak_nodes <= 64);
    assert!(max_y > 3_990_000. && min_y == 0.);
    // The renderer windows large raster envelopes at 8192 pixels / 32 MiB.
    assert!(max_target <= 8192);
    assert!(max_bytes <= 32 * 1024 * 1024);
    Ok(())
}
