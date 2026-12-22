//! Rendering an opaque root straight into the surface must produce the same
//! pixels as rendering it offscreen and presenting it, with one pass less.
#![cfg(feature = "renderer-test-support")]
use rfgui::style::{BorderRadius, Color, Layout, Length, Opacity, ScrollDirection};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, UiWorkProfile, profile_ui_work, render_root, rsx};
use rfgui::view::{Element, Text, Viewport, ViewportDebugOptions};
#[path = "frame_pipeline_bench/gpu.rs"]
mod gpu;

/// Not a power of two, so the offscreen root is allocated larger than the
/// surface.
const SIZE: [u32; 2] = [203, 141];

fn frame(
    gpu: &gpu::Gpu,
    root: &RsxNode,
    clear: Color,
    overlay: bool,
    dpr: f32,
) -> Result<(Vec<u8>, UiWorkProfile), String> {
    let mut viewport = Viewport::new();
    viewport.set_clear_color(Box::new(clear));
    viewport.set_debug_options(ViewportDebugOptions {
        geometry_overlay: overlay,
        ..Default::default()
    });
    let (texture, work) = profile_ui_work(|| {
        viewport.render_rsx_redraw_offscreen_for_test(
            root,
            gpu.device.clone(),
            gpu.queue.clone(),
            SIZE,
            dpr,
            Instant::now(),
        )
    });
    let texture = texture?.ok_or("the frame was skipped")?;
    Ok((gpu.read(&texture, SIZE)?, work))
}

/// `root` has to cover the surface. The clear behind it then does not show,
/// but a translucent one still keeps the root offscreen.
fn assert_forwarding_is_invisible(root: &RsxNode, overlay: bool, dpr: f32) -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let [translucent, opaque] = [254, 255].map(|alpha| Color::rgba(0, 0, 0, alpha));
    let (presented, presented_work) = frame(&gpu, root, translucent, overlay, dpr)?;
    let (forwarded, forwarded_work) = frame(&gpu, root, opaque, overlay, dpr)?;
    let differing = presented
        .chunks_exact(4)
        .zip(forwarded.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differing, 0, "pixels differ (overlay {overlay}, dpr {dpr})");
    assert_eq!(
        forwarded_work.graphics_passes_recorded + 1,
        presented_work.graphics_passes_recorded,
        "the present pass must not run"
    );
    assert_eq!(
        forwarded_work.render_passes_begun + 1,
        presented_work.render_passes_begun
    );
    Ok(())
}

fn opaque_scene() -> RsxNode {
    render_root(|| {
        rsx! {
            <Element style={{layout: Layout::flow().column(), width: Length::px(210.), height: Length::px(150.),
                background: Color::rgb(240, 236, 228), gap: Length::px(4.)}}>
                <Element style={{width: Length::px(120.), height: Length::px(24.), background: Color::rgb(40, 90, 200),
                    border_radius: BorderRadius::uniform(Length::px(7.))}} />
                <Text style={{font_size: 15.}}>{"Forwarded text"}</Text>
                <Element style={{layout: Layout::flow().column(), width: Length::px(90.), height: Length::px(40.),
                    scroll_direction: ScrollDirection::Both, border_radius: BorderRadius::uniform(Length::px(12.)),
                    background: Color::rgb(30, 160, 90)}}>
                    <Element style={{width: Length::px(150.), height: Length::px(80.), background: Color::rgba(200, 40, 40, 160)}} />
                </Element>
            </Element>
        }
    })
}

fn layered_scene() -> RsxNode {
    render_root(|| {
        rsx! {
            <Element style={{layout: Layout::flow().column(), width: Length::px(210.), height: Length::px(150.),
                background: Color::rgb(20, 24, 30)}}>
                <Element style={{width: Length::px(150.), height: Length::px(50.), background: Color::rgb(220, 80, 40)}} />
                <Element style={{layout: Layout::flow().column(), width: Length::px(160.), height: Length::px(70.),
                    background: Color::rgb(40, 160, 220), opacity: Opacity::new(0.5)}}>
                    <Element style={{width: Length::px(100.), height: Length::px(30.), background: Color::rgb(250, 250, 90),
                        opacity: Opacity::new(0.6)}} />
                    <Text style={{font_size: 14.}}>{"Isolated"}</Text>
                </Element>
            </Element>
        }
    })
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn opaque_scene_matches_the_presented_frame() -> Result<(), String> {
    for dpr in [1., 2.] {
        assert_forwarding_is_invisible(&opaque_scene(), false, dpr)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn layered_scene_matches_the_presented_frame() -> Result<(), String> {
    assert_forwarding_is_invisible(&layered_scene(), false, 1.)
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn debug_overlay_matches_the_presented_frame() -> Result<(), String> {
    assert_forwarding_is_invisible(&layered_scene(), true, 1.)
}
