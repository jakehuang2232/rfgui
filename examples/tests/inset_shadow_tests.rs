//! An inset shadow falls on a box's background from its edges inward.
use rfgui::style::{Border, BorderRadius, BoxShadow, Color, Length, Padding};
use rfgui::time::Instant;
use rfgui::ui::rsx;
use rfgui::view::{Element, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

/// The darkness of a white box with a black inset shadow, at points across
/// its middle. The box is 100 wide and starts at 50.
fn darkness(gpu: &gpu::Gpu, dpr: u32, border: f32, shadow: BoxShadow, at: [u32; 5]) -> [u8; 5] {
    let scene = rsx! {
        <Element style={{
            width: Length::px(200.),
            height: Length::px(200.),
            padding: Padding::uniform(Length::px(50.)),
            background: Color::rgb(0, 0, 255),
        }}>
            <Element style={{
                width: Length::px(100.),
                height: Length::px(100.),
                background: Color::rgb(255, 255, 255),
                border: Border::uniform(Length::px(border), &Color::rgb(255, 0, 0)),
                border_radius: BorderRadius::uniform(Length::px(12.)),
                box_shadow: vec![shadow.color(Color::rgb(0, 0, 0)).inset(true)],
            }} />
        </Element>
    };
    let size = [200 * dpr, 200 * dpr];
    let frame = Viewport::new()
        .render_rsx_offscreen_for_test(
            &scene,
            gpu.device.clone(),
            gpu.queue.clone(),
            size,
            dpr as f32,
            Instant::now(),
        )
        .unwrap();
    let pixels = gpu.read(&frame.texture, size).unwrap();
    at.map(|x| {
        let i = ((100 * dpr * size[0]) + x * dpr) as usize * 4;
        let [r, g, b] = [pixels[i], pixels[i + 1], pixels[i + 2]];
        // Neither the page nor the border takes any of the shadow.
        match (r, g, b) {
            (255, 0, 0) => 1,
            _ if r == g && g == b => 255 - r,
            _ if r == 0 && g == 0 => 2,
            _ => 3,
        }
    })
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn an_inset_shadow_darkens_the_inside_of_the_edges() {
    let gpu = gpu::Gpu::new().unwrap();
    const PAGE: u8 = 2;
    const BORDER: u8 = 1;
    for dpr in [1, 2] {
        let draw = |border, shadow, at| darkness(&gpu, dpr, border, shadow, at);
        let solid = BoxShadow::new;
        // Sharp ones: the offset opens one side, the spread closes all.
        assert_eq!(
            draw(0., solid().offset_x(10.), [45, 55, 65, 145, 155]),
            [PAGE, 255, 0, 0, PAGE]
        );
        assert_eq!(
            draw(0., solid().spread(10.), [45, 55, 65, 145, 155]),
            [PAGE, 255, 0, 255, PAGE]
        );
        // It starts at the inside of the border.
        assert_eq!(
            draw(8., solid().spread(10.), [54, 63, 72, 137, 146]),
            [BORDER, 255, 0, 255, BORDER]
        );
        // The spread leaves no opening.
        assert_eq!(
            draw(0., solid().spread(60.).blur(8.), [45, 55, 100, 145, 155]),
            [PAGE, 255, 255, 255, PAGE]
        );
        // A blurred one fades toward the middle, evenly from both sides.
        let [left, inner, middle, inner_right, right] =
            draw(0., solid().blur(20.), [51, 56, 100, 143, 148]);
        assert!(
            left > inner && inner > middle && middle == 0,
            "{left} {inner} {middle}"
        );
        assert!(left.abs_diff(right) <= 12 && inner.abs_diff(inner_right) <= 12);
    }
}
