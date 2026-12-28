//! The colors of an emoji in a `Text`.
// Only macOS is sure to have a font with emoji.
#![cfg(target_os = "macos")]

use rfgui::style::{Color, FontSize, Layout, Length};
use rfgui::time::Instant;
use rfgui::ui::rsx;
use rfgui::view::{Element, Svg, SvgSource, Text, Viewport};
use std::time::Duration;

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

const SIDE: u32 = 100;

/// The mean of the colored pixels in one half of the picture, if it has any.
fn mean_color(pixels: &[u8], half: usize) -> Option<[f32; 3]> {
    let side = SIDE as usize;
    let mut sum = [0.0; 3];
    let mut count = 0.0;
    for row in pixels.chunks_exact(side * 2 * 4) {
        for pixel in row[half * side * 4..][..side * 4].chunks_exact(4) {
            let rgb = &pixel[..3];
            if rgb.iter().max()? - rgb.iter().min()? > 40 {
                (0..3).for_each(|i| sum[i] += f32::from(rgb[i]));
                count += 1.0;
            }
        }
    }
    (count > 500.0).then(|| sum.map(|channel| channel / count))
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn an_emoji_has_the_same_colors_in_a_text_and_in_an_svg() {
    let gpu = gpu::Gpu::new().unwrap();
    let mut viewport = Viewport::new();
    let svg = r#"<svg width="100" height="100" xmlns="http://www.w3.org/2000/svg"><text x="10" y="70" font-size="60">😀</text></svg>"#;
    let side = Length::px(SIDE as f32);
    let scene = rsx! {
        <Element style={{
            width: Length::px(200.0),
            height: side.clone(),
            layout: Layout::flow().row().no_wrap(),
            background: Color::rgb(255, 255, 255),
        }}>
            <Element style={{ width: side.clone(), height: side.clone() }}>
                <Text style={{ font_size: FontSize::px(60.0) }}>"😀"</Text>
            </Element>
            <Svg
                source={SvgSource::Content(svg.to_string())}
                style={{ width: side.clone(), height: side }}
            />
        </Element>
    };
    // The SVG is loaded in the background.
    let (text, svg) = (0..500)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(10));
            let size = [SIDE * 2, SIDE];
            let frame = viewport
                .render_rsx_offscreen_for_test(
                    &scene,
                    gpu.device.clone(),
                    gpu.queue.clone(),
                    size,
                    1.0,
                    Instant::now(),
                )
                .unwrap();
            let pixels = gpu.read(&frame.texture, size).unwrap();
            Some((mean_color(&pixels, 0)?, mean_color(&pixels, 1)?))
        })
        .expect("both emoji are drawn");
    for (text, svg) in text.iter().zip(svg) {
        assert!((text - svg).abs() < 6.0, "{text} is not {svg}");
    }
}
