//! What the style `backdrop` does to the picture behind an element.
use super::*;
use crate::style::{
    Angle, Backdrop, BorderRadius, BoxShadow, ClipMode, Glass as Lens, Opacity, Perspective,
    Position, Rotate, Scale, ScrollDirection, Transform, Translate,
};

mod change_tests;
mod glass_tests;
mod kept_tests;

const BLACK: [u8; 4] = [0, 0, 0, 255];

fn blur(radius: f32) -> Backdrop {
    Backdrop::blur(Length::px(radius))
}

fn at([left, top]: [f32; 2]) -> Position {
    Position::absolute()
        .left(Length::px(left))
        .top(Length::px(top))
        .clip(ClipMode::Viewport)
}

/// A box in the window, on top of what came before.
#[component]
fn Block(place: [f32; 4], color: Color) -> RsxNode {
    let [x, y, width, height] = place;
    rsx! {
        <Element style={{
            position: at([x, y]),
            width: Length::px(width),
            height: Length::px(height),
            background: color,
        }} />
    }
}

#[component]
fn Glass(place: [f32; 4], backdrop: &[Backdrop], radius: Option<f32>) -> RsxNode {
    let [x, y, width, height] = place;
    rsx! {
        <Element style={{
            position: at([x, y]),
            width: Length::px(width),
            height: Length::px(height),
            backdrop: backdrop.to_vec(),
            border_radius: BorderRadius::uniform(Length::px(radius.unwrap_or(0.0))),
        }} />
    }
}

fn shown(build: impl FnMut() -> RsxNode + 'static) -> ImageData {
    let mut view = open(build);
    view.set_clear_color(Box::new(Color::hex("#000000")));
    view.picture().unwrap()
}

fn assert_near(seen: [u8; 4], expected: [u8; 4]) {
    let is_near = seen.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1);
    assert!(is_near, "{seen:?} is not {expected:?}");
}

#[test]
fn a_blur_takes_in_colors_from_around_and_keeps_to_the_corners() {
    let picture = shown(|| {
        rsx! {
            <Element>
                <Block place={[0., 0., 20., 50.]} color={Color::hex("#ff0000")} />
                <Block place={[50., 0., 50., 50.]} color={Color::hex("#ffffff")} />
                <Glass place={[24., 0., 60., 50.]} backdrop={vec![blur(16.)]} radius={16.} />
            </Element>
        }
    });
    // The red ends four pixels before the glass begins.
    let [red, green, ..] = pixel(&picture, 25, 25);
    assert!(red > 40 && green == 0, "{red} {green}");
    assert_eq!(pixel(&picture, 24, 0), BLACK, "outside the corner");
    assert_eq!(pixel(&picture, 22, 25), BLACK, "beside the glass");
    assert_eq!(pixel(&picture, 17, 25), RED);
    // The edge of the white box is soft inside, and sharp nowhere.
    let edge: Vec<_> = (36..64).map(|x| pixel(&picture, x, 25)[1]).collect();
    assert!(edge.is_sorted(), "{edge:?}");
    assert!(edge[0] < 60 && edge[27] > 245, "{edge:?}");
    assert!(
        edge.windows(2).all(|pair| pair[1] - pair[0] < 60),
        "{edge:?}"
    );
    assert_eq!(pixel(&picture, 95, 25), [255; 4]);
}

#[test]
fn effects_apply_in_order_to_the_colors_as_they_are_written() {
    let picture = shown(|| {
        let half = Backdrop::contrast(0.5);
        rsx! {
            <Element>
                <Block place={[0., 0., 100., 50.]} color={Color::hex("#336699")} />
                <Glass place={[0., 0., 20., 50.]} backdrop={vec![Backdrop::brightness(2.)]} />
                <Glass place={[20., 0., 20., 50.]} backdrop={vec![half]} />
                <Glass place={[40., 0., 20., 50.]} backdrop={vec![half, Backdrop::brightness(0.5)]} />
                <Glass place={[60., 0., 20., 50.]} backdrop={vec![Backdrop::saturate(0.)]} />
            </Element>
        }
    });
    assert_near(pixel(&picture, 10, 25), [0x66, 0xcc, 0xff, 255]);
    assert_near(pixel(&picture, 30, 25), [0x59, 0x73, 0x8c, 255]);
    assert_near(pixel(&picture, 50, 25), [0x2d, 0x39, 0x46, 255]);
    assert_near(pixel(&picture, 70, 25), [0x5f, 0x5f, 0x5f, 255]);
    assert_eq!(pixel(&picture, 90, 25), [0x33, 0x66, 0x99, 255]);
}

/// However large a blur is and however often it is made smaller for that,
/// also where it reads past the edges of the window.
#[test]
fn a_blur_of_one_color_is_that_color() {
    for steps in [
        vec![blur(5.)],
        vec![blur(20.)],
        vec![blur(90.)],
        vec![blur(5000.)],
        vec![blur(3.), Backdrop::contrast(0.), blur(40.)],
    ] {
        let expected = match steps.len() {
            1 => [0x33, 0x66, 0x99, 255],
            _ => [0x80, 0x80, 0x80, 255],
        };
        let name = format!("{steps:?}");
        let picture = shown(move || {
            rsx! {
                <Element>
                    <Block place={[-9., -9., 120., 70.]} color={Color::hex("#336699")} />
                    <Glass place={[-10., -10., 120., 70.]} backdrop={steps.clone()} />
                </Element>
            }
        });
        for (index, seen) in picture.pixels().as_chunks::<4>().0.iter().enumerate() {
            let is_near = seen.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2);
            assert!(is_near, "{name} at {index}: {seen:?}");
        }
    }
}

/// The radius means the same in both directions, however much smaller the
/// copy is that gets blurred.
#[test]
fn a_blur_is_as_wide_as_its_radius_says() {
    for radius in [8., 16., 44., 100.] {
        for is_upright in [true, false] {
            let place = match is_upright {
                true => [200., -9., 220., 420.],
                false => [-9., 200., 420., 220.],
            };
            let mut view = open(move || {
                rsx! {
                    <Element>
                        <Block place={place} color={Color::hex("#ffffff")} />
                        <Glass place={[0., 0., 400., 400.]} backdrop={vec![blur(radius)]} />
                    </Element>
                }
            });
            view.set_clear_color(Box::new(Color::hex("#000000")));
            view.set_size(400, 400);
            let picture = view.picture().unwrap();
            let light = |from_edge: f32| {
                let along = (200. + from_edge) as u32;
                let (x, y) = if is_upright {
                    (along, 200)
                } else {
                    (200, along)
                };
                let encoded = f32::from(pixel(&picture, x, y)[0]) / 255.;
                ((encoded + 0.055) / 1.055).powf(2.4)
            };
            // A normal distribution that ends at two deviations.
            let deviation = radius * 0.5;
            for (from_edge, expected) in [(-deviation, 0.142), (0., 0.5), (deviation, 0.858)] {
                let seen = light(from_edge);
                assert!(
                    (seen - expected).abs() < 0.05,
                    "{seen} is not {expected}, {from_edge} from the edge, radius {radius}"
                );
            }
        }
    }
}

/// Both blur, in textures of different formats.
#[component]
fn Changing(is_red: bool, moves: bool) -> RsxNode {
    let is_red = use_state(|| is_red);
    let change = {
        let is_red = is_red.clone();
        move |_: &mut crate::ui::ClickEvent| is_red.set(true)
    };
    let color = Color::hex(if is_red.get() { "#ff0000" } else { "#00ff00" });
    rsx! {
        <Element on_click={change} style={{ width: Length::px(100.), height: Length::px(50.) }}>
            <Block place={[20., 0., 30., 50.]} color={color} />
            <Element style={{
                position: at([30., 10.]),
                width: Length::px(40.),
                height: Length::px(30.),
                backdrop: [blur(8.), Backdrop::brightness(0.8)],
                background: Color::rgba(255, 255, 255, 40),
                box_shadow: vec![BoxShadow::new().color(Color::hex("#0000ff")).blur(10.)],
                transform: Transform::new([Scale::uniform(if moves { 1.1 } else { 1. })]),
                opacity: Opacity::new(if moves { 0.8 } else { 1. }),
            }} />
            <Block place={[60., 20., 5., 5.]} color={Color::hex("#ffffff")} />
        </Element>
    }
}

#[test]
fn it_follows_what_is_behind_next_to_a_shadow() {
    for moves in [false, true] {
        let mut view = open(move || rsx! { <Changing is_red={false} moves={moves} /> });
        let before = view.picture().unwrap();
        assert!(pixel(&before, 80 - 5, 25)[2] > 60, "no shadow");
        let [red, green, ..] = pixel(&before, 35, 25);
        assert!(green > red + 80, "{red} {green}");
        click(&mut view, 5., 5.);
        let after = view.picture().unwrap();
        let mut fresh = open(move || rsx! { <Changing is_red={true} moves={moves} /> });
        let fresh = fresh.picture().unwrap();
        assert!(after == fresh);
        assert_ne!(after, before);
    }
}

#[component]
fn Toggled(is_on: bool) -> RsxNode {
    let is_on = use_state(|| is_on);
    let toggle = {
        let is_on = is_on.clone();
        move |_: &mut crate::ui::ClickEvent| is_on.update(|is_on| *is_on = !*is_on)
    };
    let steps = if is_on.get() {
        vec![blur(8.)]
    } else {
        Vec::new()
    };
    rsx! {
        <Element on_click={toggle} style={{ width: Length::px(100.), height: Length::px(50.) }}>
            <Block place={[20., 0., 30., 50.]} color={Color::hex("#ff0000")} />
            <Element style={{
                position: at([30., 10.]),
                width: Length::px(40.),
                height: Length::px(30.),
                backdrop: steps,
                background: Color::rgba(255, 255, 255, 40),
            }} />
        </Element>
    }
}

#[test]
fn it_comes_and_goes() {
    let on = open(|| rsx! { <Toggled is_on={true} /> })
        .picture()
        .unwrap();
    let off = open(|| rsx! { <Toggled is_on={false} /> })
        .picture()
        .unwrap();
    assert_ne!(on, off);
    let mut view = open(|| rsx! { <Toggled is_on={false} /> });
    for expected in [&off, &on, &off] {
        assert!(view.picture().unwrap() == *expected);
        click(&mut view, 5., 5.);
    }
}

#[test]
fn it_sees_out_of_scrolling_ancestors_but_not_of_moved_or_faded_ones() {
    let inside = |kind: usize| {
        shown(move || {
            let glass = rsx! {
                <Glass place={[0., 0., 40., 30.]} backdrop={vec![Backdrop::brightness(0.5)]} />
            };
            let (width, height) = (Length::px(40.), Length::px(30.));
            let position = Position::absolute();
            let around = match kind {
                0 => rsx! {
                    <Element style={{
                        position: position, width: width, height: height,
                        scroll_direction: ScrollDirection::Vertical,
                        border_radius: BorderRadius::uniform(Length::px(8.)),
                    }}>
                        {glass}
                    </Element>
                },
                1 => rsx! {
                    <Element style={{
                        position: position, width: width, height: height,
                        transform: Transform::new([Translate::x(Length::px(1.))]),
                    }}>
                        {glass}
                    </Element>
                },
                _ => rsx! {
                    <Element style={{
                        position: position, width: width, height: height,
                        opacity: Opacity::new(0.5),
                    }}>
                        {glass}
                    </Element>
                },
            };
            rsx! {
                <Element>
                    <Block place={[0., 0., 100., 50.]} color={Color::hex("#ffffff")} />
                    {around}
                </Element>
            }
        })
    };
    assert_near(pixel(&inside(0), 20, 15), [128, 128, 128, 255]);
    assert_eq!(pixel(&inside(1), 20, 15), [255; 4]);
    assert_eq!(pixel(&inside(2), 20, 15), [255; 4]);
}

/// The sharp picture must not show through a blur that is transparent.
/// The glass splits the window's drawing in two while the mask is open.
#[test]
fn what_follows_in_a_rounded_scroller_stays_in_it() {
    let picture = shown(|| {
        let (width, height) = (Length::px(60.), Length::px(40.));
        rsx! {
            <Element style={{
                width: Length::px(100.),
                height: Length::px(50.),
                background: Color::hex("#ffffff"),
            }}>
                <Element style={{
                    position: Position::absolute(),
                    width: width,
                    height: height,
                    scroll_direction: ScrollDirection::Vertical,
                    border_radius: BorderRadius::uniform(Length::px(20.)),
                }}>
                    <Element style={{
                        width: width,
                        height: height,
                        backdrop: Backdrop::brightness(0.5),
                    }}>
                        <Element style={{
                            width: Length::px(30.),
                            height: height,
                            background: Color::hex("#ff0000"),
                        }} />
                    </Element>
                </Element>
                <Block place={[0., 30., 10., 20.]} color={Color::hex("#00ff00")} />
            </Element>
        }
    });
    assert_eq!(pixel(&picture, 1, 1), [255; 4], "the corner of the red");
    assert_eq!(pixel(&picture, 20, 20), RED);
    assert_near(pixel(&picture, 45, 20), [128, 128, 128, 255]);
    assert_eq!(pixel(&picture, 58, 1), [255; 4], "the corner of the glass");
    assert_eq!(pixel(&picture, 5, 35), [0, 255, 0, 255]);
}

#[test]
fn it_takes_the_place_of_what_is_behind_in_a_transparent_window() {
    let mut view = open(|| {
        rsx! {
            <Element>
                <Block place={[45., 20., 10., 10.]} color={Color::hex("#ff0000")} />
                <Glass place={[20., 0., 60., 50.]} backdrop={vec![blur(20.)]} />
            </Element>
        }
    });
    view.set_clear_color(Box::new(Color::transparent()));
    let picture = view.picture().unwrap();
    let [red, green, blue, alpha] = pixel(&picture, 50, 25);
    assert!((10..120).contains(&alpha), "{alpha}");
    assert!(red > 250 && green < 5 && blue < 5);
    let beside = pixel(&picture, 40, 25);
    assert!(beside[3] > 5 && beside[3] < alpha, "{beside:?}");
    assert_eq!(pixel(&picture, 10, 25)[3], 0);
}

/// Each line of a wrapped inline element has a box of its own, and images can
/// have a backdrop too.
#[test]
fn every_host_with_a_box_has_one() {
    let picture = shown(|| {
        let clear = ImageSource::Rgba {
            width: 1,
            height: 1,
            pixels: std::sync::Arc::from([0u8; 4]),
        };
        rsx! {
            <Element>
                <Block place={[0., 0., 100., 50.]} color={Color::hex("#ffffff")} />
                <Element style={{ position: at([0., 0.]), width: Length::px(50.) }}>
                    <Element style={{ backdrop: Backdrop::brightness(0.) }}>
                        <Text style={{ color: Color::transparent(), font_size: 12 }}>
                            "mmmm mmmm mmmm"
                        </Text>
                    </Element>
                </Element>
                <Image source={clear} style={{
                    position: at([60., 0.]),
                    width: Length::px(20.),
                    height: Length::px(20.),
                    backdrop: Backdrop::brightness(0.),
                }} />
            </Element>
        }
    });
    let column: Vec<_> = (0..50).map(|y| pixel(&picture, 5, y) == BLACK).collect();
    let boxes = column.windows(2).filter(|pair| !pair[0] && pair[1]).count();
    assert!(column.contains(&true), "{column:?}");
    assert!(boxes + usize::from(column[0]) >= 1, "{column:?}");
    assert_eq!(pixel(&picture, 70, 10), BLACK);
    assert_eq!(pixel(&picture, 90, 10), [255; 4]);
}

#[test]
fn a_radius_of_the_window_follows_its_size() {
    let build = || {
        rsx! {
            <Element>
                <Block place={[0., 0., 40., 50.]} color={Color::hex("#ffffff")} />
                <Element style={{
                    position: at([10., 0.]),
                    width: Length::px(60.),
                    height: Length::px(50.),
                    backdrop: Backdrop::blur(Length::vw(10.)),
                }} />
            </Element>
        }
    };
    let mut view = open(build);
    let before = view.picture().unwrap();
    view.set_size(200, 50);
    let after = view.picture().unwrap();
    let mut fresh = open(build);
    fresh.set_size(200, 50);
    assert_eq!(after, fresh.picture().unwrap());
    assert_ne!(pixel(&before, 45, 25), pixel(&after, 45, 25));
}

fn turned(kind: usize) -> Transform {
    let angle = Angle::deg(30.);
    match kind {
        0 => Transform::new([Translate::xy(Length::px(7.5), Length::px(-3.))]),
        1 => Transform::new([Rotate::z(angle)]),
        2 => Transform::new([Scale::xy(1.4, 0.6), Rotate::z(angle)]),
        _ => Transform::new([
            Perspective::px(90.),
            Rotate::y(Angle::deg(50.)),
            Rotate::x(angle),
        ]),
    }
}

/// Black glass looks like a black element, whatever moves it.
#[test]
fn it_covers_what_the_element_would_with_a_transform_of_its_own() {
    for kind in 0..4 {
        for opacity in [1., 0.5] {
            let drawn = |is_glass: bool| {
                shown(move || {
                    let steps = if is_glass {
                        vec![Backdrop::brightness(0.)]
                    } else {
                        Vec::new()
                    };
                    let background = Color::rgba(0, 0, 0, if is_glass { 0 } else { 255 });
                    rsx! {
                        <Element>
                            <Block place={[-9., -9., 120., 70.]} color={Color::hex("#ffffff")} />
                            <Element style={{
                                position: at([30., 10.]),
                                width: Length::px(40.),
                                height: Length::px(30.),
                                border_radius: BorderRadius::uniform(Length::px(8.)),
                                transform: turned(kind),
                                opacity: Opacity::new(opacity),
                                background: background,
                                backdrop: steps,
                            }} />
                        </Element>
                    }
                })
            };
            let (glass, solid) = (drawn(true), drawn(false));
            // The edges of the element itself are not smooth, so each pixel
            // may look like one next to it.
            for (x, y) in (1..99).flat_map(|x| (1..49).map(move |y| (x, y))) {
                let around = (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y)));
                let around: Vec<_> = around.map(|(x, y)| pixel(&solid, x, y)[0]).collect();
                let least = around.iter().min().unwrap().saturating_sub(9);
                let most = around.iter().max().unwrap().saturating_add(9);
                let seen = pixel(&glass, x, y)[0];
                assert!(
                    (least..=most).contains(&seen),
                    "{seen} at {x} {y}, not {least} to {most}: transform {kind}, opacity {opacity}"
                );
            }
            let center = pixel(&glass, 50, 25)[0];
            assert!(
                center.abs_diff(if opacity < 1. { 188 } else { 0 }) <= 1,
                "{center}"
            );
        }
    }
}

#[test]
fn it_fades_together_with_what_is_on_top() {
    let picture = shown(|| {
        rsx! {
            <Element>
                <Block place={[-9., -9., 120., 70.]} color={Color::hex("#ffffff")} />
                <Element style={{
                    position: at([0., 0.]),
                    width: Length::px(50.),
                    height: Length::px(50.),
                    backdrop: Backdrop::brightness(0.),
                    background: Color::rgba(255, 0, 0, 128),
                    opacity: Opacity::new(0.5),
                }} />
                <Element style={{
                    position: at([50., 0.]),
                    width: Length::px(50.),
                    height: Length::px(50.),
                    backdrop: Backdrop::brightness(0.),
                    background: Color::rgba(255, 0, 0, 128),
                    opacity: Opacity::new(0.5),
                    transform: Transform::new([Rotate::z(Angle::deg(180.))]),
                }} />
            </Element>
        }
    });
    // Half of the red over black, and the other half white.
    assert_near(pixel(&picture, 25, 25), [225, 188, 188, 255]);
    assert_near(pixel(&picture, 75, 25), [225, 188, 188, 255]);
}

/// Whether the engine needs a texture for the ancestor must not matter.
#[test]
fn an_ancestor_that_moves_hides_what_is_behind_from_one_that_fades() {
    let picture = shown(|| {
        rsx! {
            <Element>
                <Block place={[-9., -9., 120., 70.]} color={Color::hex("#ffffff")} />
                <Element style={{
                    position: at([0., 0.]),
                    width: Length::px(60.),
                    height: Length::px(50.),
                    transform: Transform::new([Translate::x(Length::px(4.))]),
                }}>
                    <Element style={{
                        width: Length::px(60.),
                        height: Length::px(50.),
                        backdrop: Backdrop::brightness(0.),
                        opacity: Opacity::new(0.5),
                    }} />
                </Element>
            </Element>
        }
    });
    assert_eq!(pixel(&picture, 30, 25), [255; 4]);
}
