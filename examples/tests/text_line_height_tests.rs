//! The line height only says how far lines are apart: glyphs taller than
//! their line are drawn in full, not cut off at the line.
use rfgui::style::{Color, Layout, Length, Padding};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::{Element, Text, TextArea, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

const SIZE: [u32; 2] = [120, 80];
const CONTENT: &str = "Hgpy";

/// Room around the lines, which `top` moves off the pixel grid.
fn text(line_height: f64, top: f32) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::px(120.0),
            height: Length::px(80.0),
            layout: Layout::flow().column().no_wrap(),
            padding: Padding::new().top(Length::px(top)),
        }}>
            <Text style={{
                font_size: 24.0,
                line_height: line_height,
                color: Color::rgb(20, 20, 20),
            }}>{CONTENT}</Text>
        </Element>
    }
}

fn text_area(line_height: f64, top: f32) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::px(120.0),
            height: Length::px(80.0),
            layout: Layout::flow().column().no_wrap(),
            padding: Padding::new().top(Length::px(top)),
        }}>
            <TextArea
                content={CONTENT}
                style={{
                    font_size: 24.0,
                    line_height: line_height,
                    color: Color::rgb(20, 20, 20),
                }}
            />
        </Element>
    }
}

/// How many rows of pixels have ink.
fn inked_rows(gpu: &gpu::Gpu, root: &RsxNode, dpr: u32) -> Result<usize, String> {
    let size = SIZE.map(|side| side * dpr);
    let mut viewport = Viewport::new();
    let frame = viewport.render_rsx_offscreen_for_test(
        root,
        gpu.device.clone(),
        gpu.queue.clone(),
        size,
        dpr as f32,
        Instant::now(),
    )?;
    let pixels = gpu.read(&frame.texture, size)?;
    let background = pixels[..4].to_vec();
    let rows = pixels.chunks_exact(size[0] as usize * 4);
    Ok(rows
        .filter(|row| row.chunks_exact(4).any(|pixel| pixel != background))
        .count())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn glyphs_taller_than_their_line_are_drawn_in_full() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    for (name, scene) in [
        ("text", text as fn(f64, f32) -> RsxNode),
        ("text area", text_area),
    ] {
        for dpr in [1, 2] {
            for top in [12.0, 12.25, 12.5, 12.75] {
                let whole = inked_rows(&gpu, &scene(1.8, top), dpr)?;
                assert!(whole > 0, "{name}: nothing is drawn");
                for line_height in [0.8, 1.0, 1.25] {
                    let rows = inked_rows(&gpu, &scene(line_height, top), dpr)?;
                    assert_eq!(rows, whole, "{name}, {line_height}, top {top}, DPR {dpr}");
                }
            }
        }
    }
    Ok(())
}
