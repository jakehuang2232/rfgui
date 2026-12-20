//! The root target holds premultiplied color. A surface composited as
//! premultiplied receives it unchanged; one composited as straight alpha
//! receives `rgb / a`.
#![cfg(feature = "renderer-test-support")]
use rfgui::style::{Color, ColorLike, Length};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, UiWorkProfile, profile_ui_work, render_root, rsx};
use rfgui::view::{Element, Viewport};
#[path = "frame_pipeline_bench/gpu.rs"]
mod gpu;

/// Not a power of two, so the offscreen root is allocated larger than the
/// surface.
const SIZE: [u32; 2] = [70, 50];
const CLEAR: Color = Color::rgba(200, 100, 50, 128);
const BOX: Color = Color::rgba(40, 90, 200, 128);
const BOX_PIXEL: [u32; 2] = [10, 10];
const CLEAR_PIXEL: [u32; 2] = [50, 30];

/// One translucent box at the top-left corner; the rest shows the clear.
fn scene() -> RsxNode {
    render_root(|| {
        rsx! {
            <Element style={{width: Length::px(20.), height: Length::px(20.), background: BOX}} />
        }
    })
}

fn frame(gpu: &gpu::Gpu, viewport: &mut Viewport) -> Result<(Vec<u8>, UiWorkProfile), String> {
    viewport.set_clear_color(Box::new(CLEAR));
    let (texture, work) = profile_ui_work(|| {
        viewport.render_rsx_redraw_offscreen_for_test(
            &scene(),
            gpu.device.clone(),
            gpu.queue.clone(),
            SIZE,
            1.0,
            Instant::now(),
        )
    });
    let texture = texture?.ok_or("the frame was skipped")?;
    Ok((gpu.read(&texture, SIZE)?, work))
}

fn premultiplied(color: Color) -> [f32; 4] {
    let [r, g, b, a] = color.to_rgba_f32();
    [r * a, g * a, b * a, a]
}

/// Premultiplied `source` drawn source-over onto premultiplied `destination`.
fn over(source: [f32; 4], destination: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| source[i] + destination[i] * (1.0 - source[3]))
}

fn straight([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    [r / a, g / a, b / a, a]
}

fn assert_pixel(pixels: &[u8], [x, y]: [u32; 2], expected: [f32; 4], what: &str) {
    let at = ((y * SIZE[0] + x) * 4) as usize;
    let actual = &pixels[at..at + 4];
    let expected = expected.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    assert!(
        actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 2),
        "{what}: {actual:?} != {expected:?}"
    );
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn straight_surface_receives_unpremultiplied_color() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let (pixels, _) = frame(&gpu, &mut Viewport::new())?;
    let clear = premultiplied(CLEAR);
    assert_pixel(&pixels, CLEAR_PIXEL, straight(clear), "clear");
    assert_pixel(
        &pixels,
        BOX_PIXEL,
        straight(over(premultiplied(BOX), clear)),
        "box over the clear",
    );
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn premultiplied_surface_receives_the_root_unchanged() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let clear = premultiplied(CLEAR);
    let render = |forwarding: bool| {
        let mut viewport = Viewport::new();
        viewport.present_premultiplied_for_test();
        viewport.set_surface_forwarding_enabled(forwarding);
        let (pixels, work) = frame(&gpu, &mut viewport)?;
        assert_pixel(&pixels, CLEAR_PIXEL, clear, "clear");
        assert_pixel(
            &pixels,
            BOX_PIXEL,
            over(premultiplied(BOX), clear),
            "box over the clear",
        );
        Ok::<_, String>(work)
    };
    let presented = render(false)?;
    let forwarded = render(true)?;
    // A translucent root needs no conversion, so it can be rendered straight
    // into the surface.
    assert_eq!(
        forwarded.graphics_passes_recorded + 1,
        presented.graphics_passes_recorded,
        "the present pass must not run"
    );
    Ok(())
}
