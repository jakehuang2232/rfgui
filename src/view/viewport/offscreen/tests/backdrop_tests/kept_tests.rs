//! The blurred picture behind an element stays while nothing changes there.
use super::*;
use crate::view::frame_graph::execution_failure_test_support::{Stage, arm, arm_panic};
use crate::view::frame_graph::scene::targets::backdrops::PictureTexture;
use crate::view::paint::tests::scene_tests::Random;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Block,
    Text,
    Shadow,
    Glass(f32),
    Dark,
    FadedGlass,
    TurnedGlass,
    Lens,
    /// A faded group with a block below a glass.
    Group,
    /// Rounds the corners of the same.
    Scroller,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Item {
    id: usize,
    kind: Kind,
    place: [f32; 4],
    color: [u8; 3],
}

type Items = Rc<RefCell<Vec<Item>>>;

#[component]
fn Shown(item: Item) -> RsxNode {
    let [x, y, width, height] = item.place;
    let [red, green, blue] = item.color;
    let color = Color::rgb(red, green, blue);
    let (position, width, height) = (at([x, y]), Length::px(width), Length::px(height));
    let glass = |backdrop: Vec<Backdrop>, opacity: f32, angle: f32| {
        rsx! {
            <Element style={{
                position: position.clone(),
                width: width,
                height: height,
                backdrop: backdrop,
                background: Color::rgba(red, green, blue, 40),
                opacity: Opacity::new(opacity),
                transform: Transform::new([Rotate::z(Angle::deg(angle))]),
            }} />
        }
    };
    let inside = || {
        rsx! {
            <Element style={{
                width: width,
                height: height,
                backdrop: blur(4.),
            }}>
                <Element style={{ width: Length::px(8.), height: Length::px(8.), background: color }} />
            </Element>
        }
    };
    match item.kind {
        Kind::Block => rsx! { <Block place={item.place} color={color} /> },
        Kind::Text => rsx! {
            <Element style={{ position: position, color: color, font_size: 14 }}>
                <Text>{format!("{red}")}</Text>
            </Element>
        },
        Kind::Shadow => rsx! {
            <Element style={{
                position: position,
                width: width,
                height: height,
                box_shadow: vec![BoxShadow::new().color(color).blur(6.)],
            }} />
        },
        Kind::Glass(radius) => glass(vec![blur(radius)], 1., 0.),
        Kind::Dark => glass(vec![Backdrop::brightness(0.5)], 1., 0.),
        Kind::FadedGlass => glass(vec![blur(5.)], 0.7, 0.),
        Kind::TurnedGlass => glass(vec![blur(5.)], 1., 20.),
        Kind::Lens => glass(vec![blur(2.), Backdrop::glass(Lens::new())], 1., 0.),
        Kind::Group => rsx! {
            <Element style={{
                position: position,
                width: width,
                height: height,
                background: color,
                opacity: Opacity::new(0.6),
            }}>
                {inside()}
            </Element>
        },
        Kind::Scroller => rsx! {
            <Element style={{
                position: position,
                width: width,
                height: height,
                border_radius: BorderRadius::uniform(Length::px(6.)),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                {inside()}
            </Element>
        },
    }
}

fn open_items(items: &Items) -> Viewport {
    let items = Rc::clone(items);
    let mut view = open(move || {
        let items = items.borrow();
        let shown = items
            .iter()
            .map(|item| rsx! { <Shown key={item.id} item={*item} /> });
        rsx! {
            <Element style={{ width: Length::px(100.), height: Length::px(50.) }}>
                {shown.collect::<Vec<_>>()}
            </Element>
        }
    });
    view.set_clear_color(Box::new(Color::hex("#ffffff")));
    view
}

fn random_item(random: &mut Random, id: usize) -> Item {
    let mut side = |least: usize, most: usize| (least + random.below(most - least)) as f32 * 0.5;
    let place = [side(0, 170), side(0, 80), side(10, 80), side(10, 60)];
    Item {
        id,
        kind: match random.below(16) {
            0..5 => Kind::Block,
            5 => Kind::Text,
            6 => Kind::Shadow,
            7 | 8 => Kind::Glass(if random.one_in(2) { 3. } else { 15. }),
            9 => Kind::Dark,
            10 => Kind::FadedGlass,
            11 => Kind::TurnedGlass,
            12 => Kind::Group,
            13 | 14 => Kind::Lens,
            _ => Kind::Scroller,
        },
        place,
        color: [0; 3].map(|_| random.below(256) as u8),
    }
}

fn change(random: &mut Random, items: &mut Vec<Item>, next_id: &mut usize) {
    let at = random.below(items.len());
    match random.below(6) {
        0 => {
            items.insert(at, random_item(random, *next_id));
            *next_id += 1;
        }
        1 if items.len() > 4 => {
            items.remove(at);
        }
        2 => {
            let other = random.below(items.len());
            items.swap(at, other);
        }
        3 => items[at].color[0] ^= 128,
        4 => items[at].place[2] += 2.,
        _ => {
            // By less than a pixel as well.
            items[at].place[0] += [0.25, 0.003, 3.][random.below(3)];
        }
    }
}

fn show(view: &mut Viewport) -> ImageData {
    view.needs_rebuild = true;
    view.picture().unwrap()
}

fn kept(view: &Viewport) -> Vec<PictureTexture> {
    let mut kept: Vec<_> = view.frame.backdrops.held().collect();
    kept.sort_by_key(|texture| texture.0);
    kept
}

/// How far apart the colors of two pictures are at most. What moves by less
/// than can be seen is not drawn again, which can cost a step or two.
fn furthest(a: &ImageData, b: &ImageData) -> u8 {
    let parts = a.pixels().iter().zip(b.pixels());
    parts.map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

#[test]
fn what_is_kept_looks_like_what_is_made_anew() {
    let mut reused = 0;
    for seed in 0..12 {
        let mut random = Random(seed);
        let all = (0..10).map(|id| random_item(&mut random, id)).collect();
        let items = Items::new(RefCell::new(all));
        let mut next_id = 10;
        let (mut view, mut anew) = (open_items(&items), open_items(&items));
        let mut last = Vec::new();
        for step in 0..30 {
            if random.one_in(2) {
                change(&mut random, &mut items.borrow_mut(), &mut next_id);
            }
            let picture = show(&mut view);
            anew.release_render_resource_caches();
            let expected = show(&mut anew);
            assert!(
                furthest(&picture, &expected) <= 2,
                "seed {seed}, step {step}: {:?}",
                items.borrow()
            );
            let now = kept(&view);
            reused += now.iter().filter(|texture| last.contains(*texture)).count();
            last = now;
        }
    }
    assert!(reused > 100, "only {reused} pictures were used again");
}

fn items<const N: usize>(all: [(Kind, [f32; 4]); N]) -> Items {
    let all = all.into_iter().enumerate();
    let all = all.map(|(id, (kind, place))| Item {
        id,
        kind,
        place,
        color: [200, 0, 0],
    });
    Items::new(RefCell::new(all.collect()))
}

/// Below a glass, next to it and on top of it, and another glass over that.
fn stack() -> Items {
    items([
        (Kind::Block, [10., 10., 10., 10.]),
        (Kind::Block, [80., 10., 10., 10.]),
        (Kind::Glass(3.), [5., 5., 30., 30.]),
        (Kind::Block, [12., 12., 5., 5.]),
        (Kind::Glass(3.), [20., 20., 30., 20.]),
    ])
}

#[test]
fn only_what_changes_below_an_element_costs_its_picture() {
    let items = stack();
    let mut view = open_items(&items);
    let mut frame = || {
        show(&mut view);
        kept(&view)
    };
    let recolor = |id: usize| {
        let mut items = items.borrow_mut();
        let item = items.iter_mut().find(|item| item.id == id);
        item.unwrap().color[0] ^= 128;
    };
    // While it may be moving, it is not worth keeping.
    assert_eq!(frame().len(), 0);
    recolor(1);
    let both = frame();
    assert_eq!(both.len(), 2);

    recolor(1);
    assert_eq!(frame(), both, "next to both");
    recolor(4);
    assert_eq!(frame(), both, "on top");
    recolor(3);
    assert_eq!(
        frame(),
        both[..1],
        "between them, and away from the upper one"
    );
}

/// The frame that fails would be the one that makes pictures to keep. It is
/// drawn once more right away.
#[test]
fn a_picture_of_a_frame_that_failed_is_made_again() {
    let items = stack();
    let expected = [show(&mut open_items(&items)), {
        items.borrow_mut()[1].color[0] ^= 128;
        show(&mut open_items(&items))
    }];
    let fails = |show_failing: &dyn Fn(&mut Viewport) -> (ImageData, bool)| {
        items.borrow_mut()[1].color[0] ^= 128;
        let mut view = open_items(&items);
        assert!(show(&mut view) == expected[0]);
        items.borrow_mut()[1].color[0] ^= 128;
        let (picture, has_failed) = show_failing(&mut view);
        assert!(picture == expected[1]);
        has_failed
    };
    let not_submitted = fails(&|view| {
        let fault = arm();
        (show(view), fault.fired())
    });
    assert!(not_submitted);
    for stage in [Stage::Prepare, Stage::Record] {
        let fails_at = |at| {
            fails(&|view| {
                let fault = arm_panic(stage, at);
                (show(view), fault.fired())
            })
        };
        let missing = (1..).take_while(|&at| fails_at(at));
        assert!(missing.count() > 5, "{stage:?}");
    }
}

/// The upper glass only shows what is right behind it, which the lower one
/// changes.
#[test]
fn a_change_spreads_as_far_as_the_blur_above_it() {
    let items = items([
        (Kind::Block, [30., 0., 10., 50.]),
        (Kind::Block, [90., 0., 5., 5.]),
        (Kind::Glass(15.), [0., 0., 60., 50.]),
        (Kind::Dark, [44., 0., 12., 50.]),
    ]);
    let mut view = open_items(&items);
    for changed in [1, 1, 0] {
        show(&mut view);
        items.borrow_mut()[changed].color[0] ^= 128;
    }
    assert_eq!(kept(&view).len(), 2);
    assert!(show(&mut view) == show(&mut open_items(&items)));
}
