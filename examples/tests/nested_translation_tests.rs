//! A translation inside another one adds to it, whatever the opacity.
use rfgui::style::{Color, Length, Opacity, Position, Transform, Translate};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::{Element, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

const SIZE: [u32; 2] = [400, 100];

/// A 40px box, moved by 30px, in a box that is at 20px and moved by 100px.
fn scene(opacity: f32) -> RsxNode {
    rsx! {
        <Element style={{width: Length::px(400.), height: Length::px(100.)}}>
            <Element style={{
                position: Position::absolute().left(Length::px(20.)).top(Length::px(20.)),
                width: Length::px(200.),
                height: Length::px(60.),
                background: Color::rgb(0, 0, 255),
                transform: Transform::new([Translate::x(Length::px(100.))]),
            }}>
                <Element style={{
                    width: Length::px(40.),
                    height: Length::px(40.),
                    background: Color::rgb(255, 0, 0),
                    opacity: Opacity::new(opacity),
                    transform: Transform::new([Translate::x(Length::px(30.))]),
                }} />
            </Element>
        </Element>
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_translated_box_stays_in_place_while_it_fades() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    for opacity in [1.0, 0.5] {
        let frame = Viewport::new().render_rsx_offscreen_for_test(
            &scene(opacity),
            gpu.device.clone(),
            gpu.queue.clone(),
            SIZE,
            1.0,
            Instant::now(),
        )?;
        let pixels = gpu.read(&frame.texture, SIZE)?;
        let row = &pixels[(40 * SIZE[0] * 4) as usize..][..(SIZE[0] * 4) as usize];
        let is_red = |pixel: &[u8]| pixel[0] > 60;
        let red: Vec<_> = (0..)
            .zip(row.chunks_exact(4))
            .filter(|(_, p)| is_red(p))
            .collect();
        let ends = (red.first().map(|(x, _)| *x), red.last().map(|(x, _)| *x));
        assert_eq!(ends, (Some(150), Some(189)), "opacity {opacity}");
    }
    Ok(())
}
