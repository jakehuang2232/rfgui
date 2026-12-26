//! A gradient that repeats goes on after its last stop, wherever that is.
use rfgui::style::{Color, Gradient, Length, SideOrCorner};
use rfgui::time::Instant;
use rfgui::ui::rsx;
use rfgui::view::{Element, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_gradient_repeats_from_its_first_stop_to_its_last() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let red = || Color::rgb(255, 0, 0);
    let blue = || Color::rgb(0, 0, 255);
    let at = |percent| Some(Length::percent(percent));
    let stripes = || {
        Gradient::linear(SideOrCorner::Right).stops([
            (red(), at(10.)),
            (red(), at(20.)),
            (blue(), at(20.)),
            (blue(), at(30.)),
        ])
    };
    // One letter for each tenth of the width.
    for (gradient, colors) in [
        (stripes(), "RRBBBBBBBB"),
        (stripes().repeating(), "BRBRBRBRBR"),
        (stripes().mirrored(), "RRBBRRBBRR"),
    ] {
        let scene = rsx! {
            <Element style={{
                width: Length::px(200.),
                height: Length::px(20.),
                background: gradient.build(),
            }} />
        };
        let size = [200, 20];
        let frame = Viewport::new().render_rsx_offscreen_for_test(
            &scene,
            gpu.device.clone(),
            gpu.queue.clone(),
            size,
            1.,
            Instant::now(),
        )?;
        let pixels = gpu.read(&frame.texture, size)?;
        let bgra = format!("{:?}", frame.texture.format()).starts_with("Bgra");
        let drawn: String = (0..10)
            .map(|tenth| {
                let at = (10 * 200 + tenth * 20 + 10) * 4;
                let first_is_larger = pixels[at] > pixels[at + 2];
                if first_is_larger != bgra { 'R' } else { 'B' }
            })
            .collect();
        assert_eq!(drawn, colors);
    }
    Ok(())
}
