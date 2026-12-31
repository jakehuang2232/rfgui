//! `Backdrop::glass` bends the picture at its edges and puts light on them.
use super::*;

const PLAIN: Lens = Lens::new().dispersion(0.).highlight(0.);

/// Red around a glass, green below its edges, and white below its middle.
/// `cut` hides what is left of it.
fn seen(glass: Lens, blurred: f32, turn: f32, cut: f32) -> ImageData {
    let mut view = open(move || {
        rsx! {
            <Element>
                <Block place={[0., 0., 100., 50.]} color={Color::hex("#ff0000")} />
                <Block place={[20., 5., 60., 40.]} color={Color::hex("#008000")} />
                <Block place={[30., 13., 40., 24.]} color={Color::hex("#ffffff")} />
                <Element style={{
                    position: at([cut, 0.]),
                    width: Length::px(100. - cut),
                    height: Length::px(50.),
                    scroll_direction: ScrollDirection::Vertical,
                }}>
                    <Element style={{
                        position: Position::absolute()
                            .left(Length::px(20. - cut))
                            .top(Length::px(5.))
                            .clip(ClipMode::Parent),
                        width: Length::px(60.),
                        height: Length::px(40.),
                        border_radius: BorderRadius::uniform(Length::px(10.)),
                        backdrop: vec![blur(blurred), Backdrop::glass(glass)],
                        transform: Transform::new([Rotate::z(Angle::deg(turn))]),
                    }} />
                </Element>
            </Element>
        }
    });
    view.set_clear_color(Box::new(Color::hex("#000000")));
    view.picture().unwrap()
}

#[test]
fn edges_show_the_picture_further_inside_and_nothing_from_outside() {
    let picture = seen(PLAIN.depth(Length::px(16.)), 0., 0., 0.);
    // White reaches to the rim, and green is left between it and the middle.
    assert!(pixel(&picture, 20, 25)[2] > 240);
    assert_near(pixel(&picture, 23, 25), [0, 128, 0, 255]);
    assert_near(pixel(&picture, 50, 25), [255; 4]);
    assert_eq!(pixel(&picture, 18, 25), RED);
    // However much it bends.
    let picture = seen(PLAIN.depth(Length::px(90.)).refraction(50.), 0., 0., 0.);
    for x in 21..79 {
        let [red, green, blue, _] = pixel(&picture, x, 25);
        assert!(red <= blue.saturating_add(1) && green >= 127, "at {x}");
    }
}

#[test]
fn a_part_of_a_glass_looks_like_that_part_of_all_of_it() {
    // At 77 only the edge is left, which shows what is hidden.
    for (cut, blurred) in [(40., 0.), (77., 0.), (77., 8.)] {
        let glass = Lens::new().depth(Length::px(18.)).refraction(1.5);
        let (whole, part) = (seen(glass, blurred, 0., 0.), seen(glass, blurred, 0., cut));
        let bare = seen(PLAIN.refraction(0.), blurred, 0., 0.);
        assert_ne!(pixel(&whole, 78, 25), pixel(&bare, 78, 25));
        for y in 0..50 {
            for x in cut as u32..100 {
                assert_near(pixel(&part, x, y), pixel(&whole, x, y));
            }
        }
    }
}

#[test]
fn colors_come_apart_only_where_the_picture_bends() {
    let picture = seen(PLAIN.depth(Length::px(16.)).dispersion(1.), 0., 0., 0.);
    let is_apart = |x| {
        let [red, _, blue, _] = pixel(&picture, x, 25);
        red.abs_diff(blue) > 60
    };
    assert!((21..36).any(is_apart) && !(38..62).any(is_apart));
}

#[test]
fn the_light_stays_when_the_element_turns() {
    let glass = Lens::new()
        .refraction(0.)
        .highlight(1.)
        .light(Angle::deg(0.));
    for turn in [0., 180.] {
        let picture = seen(glass, 0., turn, 0.);
        let [top, side, bottom] =
            [(50, 5), (20, 25), (50, 44)].map(|(x, y)| pixel(&picture, x, y)[2]);
        assert!(
            top > bottom + 20 && bottom > side + 20,
            "{top} {bottom} {side}"
        );
        assert_near(pixel(&picture, 25, 25), [0, 128, 0, 255]);
    }
}
