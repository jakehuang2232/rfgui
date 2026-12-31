//! Each side of a border is as wide as it says, as far as the box has room.
use rfgui::style::{Border, BorderRadius, Color, Length};
use rfgui::time::Instant;
use rfgui::ui::rsx;
use rfgui::view::{Element, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

const SIZE: [u32; 2] = [120, 40];

// Only what is inside of the border has any green.
const LEFT: [u8; 3] = [255, 0, 0];
const RIGHT: [u8; 3] = [0, 0, 255];
const TOP: [u8; 3] = [255, 0, 255];
const BOTTOM: [u8; 3] = [0, 0, 0];
const BACKGROUND: [u8; 3] = [0, 255, 0];
const CHILD: [u8; 3] = [255, 255, 0];

/// A box of `SIZE` with a border of `widths`, left, right, top and bottom, and
/// a child of `child` in width.
fn draw(gpu: &gpu::Gpu, widths: [f32; 4], radius: f32, child: f32) -> impl Fn(u32, u32) -> [u8; 3] {
    let color = |[r, g, b]: [u8; 3]| Color::rgb(r, g, b);
    let [left, right, top, bottom] = widths.map(|width| Some(Length::px(width)));
    let scene = rsx! {
        <Element style={{
            width: Length::px(120.0),
            height: Length::px(40.0),
            background: color(BACKGROUND),
            border_radius: BorderRadius::uniform(Length::px(radius)),
            border: Border::uniform(Length::Zero, &color(LEFT))
                .left(left, None)
                .right(right, Some(&color(RIGHT)))
                .top(top, Some(&color(TOP)))
                .bottom(bottom, Some(&color(BOTTOM))),
        }}>
            <Element style={{
                width: Length::px(child),
                height: Length::px(100.0),
                background: color(CHILD),
            }} />
        </Element>
    };
    let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
    let frame = Viewport::new()
        .render_rsx_offscreen_for_test(&scene, device, queue, SIZE, 1.0, Instant::now())
        .unwrap();
    let pixels = gpu.read(&frame.texture, SIZE).unwrap();
    move |x, y| {
        let i = (y * SIZE[0] + x) as usize * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_side_is_only_limited_by_the_one_across() {
    let gpu = gpu::Gpu::new().unwrap();
    // Far more than half of the height, and the content starts after it.
    let at = draw(&gpu, [70.0, 30.0, 0.0, 0.0], 0.0, 10.0);
    assert_eq!(
        [67, 72, 77, 82, 87, 92].map(|x| at(x, 20)),
        [LEFT, CHILD, CHILD, BACKGROUND, BACKGROUND, RIGHT]
    );
    let at = draw(&gpu, [0.0, 0.0, 30.0, 4.0], 0.0, 0.0);
    assert_eq!(
        [27, 32, 34, 38].map(|y| at(60, y)),
        [TOP, BACKGROUND, BACKGROUND, BOTTOM]
    );
    // Those that do not fit share the box, and nothing shows between them, also
    // where they meet within a pixel.
    for (radius, wide) in [(0.0, 180.0), (8.0, 180.0), (0.0, 177.0)] {
        let at = draw(&gpu, [60.0, wide, 0.0, 0.0], radius, 0.0);
        assert_eq!([27, 33].map(|x| at(x, 20)), [LEFT, RIGHT]);
        assert!((0..SIZE[0]).all(|x| at(x, 20)[1] == 0));
        let at = draw(&gpu, [0.0, 0.0, 60.0, wide], radius, 0.0);
        assert_eq!([7, 13].map(|y| at(60, y)), [TOP, BOTTOM]);
        assert!((0..SIZE[1]).all(|y| at(60, y)[1] == 0));
    }
}
