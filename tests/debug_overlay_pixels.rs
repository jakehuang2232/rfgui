//! The debug overlay is composited source-over into the premultiplied root
//! target, and the presented pixel is that result unpremultiplied.
#![cfg(feature = "renderer-test-support")]
use rfgui::style::{Color, ColorLike, Length, Padding};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, render_root, rsx};
use rfgui::view::{Element, Viewport, ViewportDebugOptions};
#[path = "frame_pipeline_bench/gpu.rs"]
mod gpu;

const SIZE: [u32; 2] = [120, 100];
/// Straight-alpha color of the corner markers the overlay draws for a rect.
const CORNER_MARKER: [f32; 4] = [1.0, 0.9, 0.25, 0.95];
/// Covered only by the marker at the box's top-left corner (40, 40), which
/// spans 2px around it, clear of the box's own edge.
const MARKER_PIXEL: [u32; 2] = [38, 38];
const UNCOVERED_PIXEL: [u32; 2] = [10, 10];

/// A root covering the surface with `background`, holding one opaque box at
/// (40, 40).
fn scene(background: Color) -> RsxNode {
    render_root(|| {
        rsx! {
            <Element style={{width: Length::px(120.), height: Length::px(100.), background: background,
                padding: Padding::new().top(Length::px(40.)).left(Length::px(40.))}}>
                <Element style={{width: Length::px(40.), height: Length::px(30.),
                    background: Color::rgb(40, 90, 200)}} />
            </Element>
        }
    })
}

fn render(gpu: &gpu::Gpu, viewport: &mut Viewport, root: &RsxNode) -> Result<Vec<u8>, String> {
    viewport.set_debug_options(ViewportDebugOptions {
        geometry_overlay: true,
        ..Default::default()
    });
    let texture = viewport
        .render_rsx_redraw_offscreen_for_test(
            root,
            gpu.device.clone(),
            gpu.queue.clone(),
            SIZE,
            1.0,
            Instant::now(),
        )?
        .ok_or("the frame was skipped")?;
    gpu.read(&texture, SIZE)
}

fn pixel(pixels: &[u8], [x, y]: [u32; 2]) -> [u8; 4] {
    let at = ((y * SIZE[0] + x) * 4) as usize;
    pixels[at..at + 4].try_into().unwrap()
}

/// The presented pixel for `source` (straight alpha) blended source-over
/// onto a premultiplied `destination`, in the unorm target's linear values.
fn expected_presented(source: [f32; 4], destination: [f32; 4]) -> [u8; 4] {
    let a = source[3];
    let alpha = a + destination[3] * (1.0 - a);
    let channel = |i: usize| {
        let premultiplied = source[i] * a + destination[i] * (1.0 - a);
        if alpha <= 0.0 {
            0.0
        } else {
            premultiplied / alpha
        }
    };
    [channel(0), channel(1), channel(2), alpha].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn assert_close(actual: [u8; 4], expected: [u8; 4], what: &str) {
    assert!(
        actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 2),
        "{what}: {actual:?} != {expected:?}"
    );
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn overlay_on_a_transparent_window_presents_the_unpremultiplied_blend() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let mut viewport = Viewport::new();
    viewport.set_clear_color(Box::new(Color::rgba(0, 0, 0, 0)));
    let pixels = render(&gpu, &mut viewport, &scene(Color::rgba(0, 0, 0, 0)))?;
    assert_close(
        pixel(&pixels, MARKER_PIXEL),
        expected_presented(CORNER_MARKER, [0.0; 4]),
        "marker over a transparent clear",
    );
    assert_eq!(pixel(&pixels, UNCOVERED_PIXEL), [0, 0, 0, 0]);
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn overlay_on_translucent_content_presents_the_unpremultiplied_blend() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let mut viewport = Viewport::new();
    viewport.set_clear_color(Box::new(Color::rgba(0, 0, 0, 0)));
    let background = Color::rgba(200, 60, 120, 128);
    let pixels = render(&gpu, &mut viewport, &scene(background))?;
    // Rects draw linear color, premultiplied, into the unorm root target.
    let [r, g, b, a] = background.to_rgba_f32();
    assert_close(
        pixel(&pixels, MARKER_PIXEL),
        expected_presented(CORNER_MARKER, [r * a, g * a, b * a, a]),
        "marker over translucent content",
    );
    assert_close(
        pixel(&pixels, UNCOVERED_PIXEL),
        [r, g, b, a].map(|v| (v * 255.0).round() as u8),
        "translucent content",
    );
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn overlay_draws_in_viewports_on_different_devices() -> Result<(), String> {
    // Devices from separate instances can share an id; request both from one
    // instance so they are distinct and comparable.
    let [first, second] = pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let mut gpus = Vec::new();
        for _ in 0..2 {
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .map_err(|e| e.to_string())?;
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .map_err(|e| e.to_string())?;
            gpus.push(gpu::Gpu { device, queue });
        }
        Ok::<_, String>(<[gpu::Gpu; 2]>::try_from(gpus).ok().unwrap())
    })?;
    assert_ne!(
        first.device, second.device,
        "must exercise distinct devices"
    );
    let root = scene(Color::rgba(0, 0, 0, 0));
    let expected = expected_presented(CORNER_MARKER, [0.0; 4]);
    let mut viewports = [Viewport::new(), Viewport::new()];
    for (viewport, gpu) in viewports.iter_mut().zip([&first, &second]) {
        viewport.set_clear_color(Box::new(Color::rgba(0, 0, 0, 0)));
        let pixels = render(gpu, viewport, &root)?;
        assert_close(pixel(&pixels, MARKER_PIXEL), expected, "overlay marker");
    }
    Ok(())
}
