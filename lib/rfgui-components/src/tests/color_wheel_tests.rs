use super::driver::Driver;
use crate::{ColorWheel, ColorWheelShape};
use rfgui::platform::{Key, PlatformPointerEventKind as Kind};
use rfgui::style::{Color, ColorLike, Length, Position};
use rfgui::ui::{AriaRole, Binding, rsx};
use rfgui::view::Element;
use std::cell::RefCell;
use std::rc::Rc;

/// Of the wheel in `page`, with its center at 120, 120: the middle of the ring
/// and a corner of the triangle.
const RING: f32 = 88.0;
const CORNER: f32 = 68.0;

fn on_circle(hue: f32, radius: f32) -> [f32; 2] {
    let (sin, cos) = hue.to_radians().sin_cos();
    [sin * radius, -cos * radius]
}

fn page(start: Color, disabled: bool) -> (Driver, Binding<Color>, Rc<RefCell<Vec<Color>>>) {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (log, mut shared) = (changes.clone(), None);
    let page = Driver::new(|state| {
        let color = state.of(start);
        shared = Some(color.clone());
        move || {
            let log = log.clone();
            let on_change = Rc::new(move |color| log.borrow_mut().push(color)) as Rc<dyn Fn(_)>;
            rsx! {
                <Element style={{
                    position: Position::absolute().left(Length::px(20.0)).top(Length::px(20.0)),
                }}>
                    <ColorWheel label="Accent" binding={color.clone()} disabled={disabled} on_change={on_change} />
                </Element>
            }
        }
    });
    (page, shared.unwrap(), changes)
}

fn at([x, y]: [f32; 2]) -> (f32, f32) {
    (120.0 + x, 120.0 + y)
}

#[test]
fn the_ring_turns_the_hue_and_the_triangle_mixes_it() {
    let (mut page, color, changes) = page(Color::rgba(255, 0, 0, 128), false);
    let (x, y) = at(on_circle(120.0, RING));
    page.press(x, y);
    assert_eq!(color.get_committed(), Color::rgba(0, 255, 0, 128));
    // The drag goes on where there is no ring.
    let (x, y) = at(on_circle(240.0, 30.0));
    page.pointer(Kind::Move { x, y });
    page.release();
    assert_eq!(color.get_committed(), Color::rgba(0, 0, 255, 128));

    // Off the triangle, whose corner has gone to blue.
    let (x, y) = at(on_circle(60.0, 60.0));
    page.click(x, y);
    assert_eq!(color.get_committed(), Color::rgba(0, 0, 255, 128));
    let white = on_circle(120.0, CORNER);
    let (x, y) = at(white);
    page.click(x, y);
    assert_eq!(color.get_committed(), Color::rgba(255, 255, 255, 128));
    assert_eq!(changes.borrow().last(), Some(&color.get_committed()));

    // White has no hue. The ring still turns, and the triangle with it.
    let (x, y) = at(on_circle(0.0, RING));
    page.click(x, y);
    assert_eq!(color.get_committed(), Color::rgba(255, 255, 255, 128));
    let (x, y) = at(on_circle(0.0, CORNER));
    page.click(x, y);
    assert_eq!(color.get_committed(), Color::rgba(255, 0, 0, 128));
    assert_eq!(changes.borrow().len(), 4);
}

#[test]
fn keys_and_assistive_technology_change_the_color() {
    let (mut page, color, _) = page(Color::rgb(255, 0, 0), false);
    page.key(Key::Tab);
    assert_eq!(page.focused().as_deref(), Some("Hue"));
    for _ in 0..6 {
        page.key(Key::PageUp);
    }
    assert_eq!(color.get_committed(), Color::rgb(255, 255, 0));
    page.key(Key::Tab);
    assert_eq!(page.focused().as_deref(), Some("Saturation and brightness"));
    page.key(Key::PageDown);
    page.key(Key::ArrowLeft);
    let value = |page: &Driver, label| page.find(AriaRole::Slider, label).properties.value;
    assert_eq!(value(&page, "Hue").as_deref(), Some("60"));
    assert_eq!(value(&page, "Saturation").as_deref(), Some("99"));
    assert_eq!(value(&page, "Brightness").as_deref(), Some("90"));
    let brightness = page.find(AriaRole::Slider, "Brightness");
    page.view.set_host_focus(true);
    let increment = rfgui::view::SemanticAction::Increment;
    assert!(
        page.view
            .dispatch_semantic_action(&brightness.id, increment)
    );
    page.frame();
    assert_eq!(value(&page, "Brightness").as_deref(), Some("91"));
    assert_eq!(
        page.labels(AriaRole::Group),
        ["Accent", "Saturation and brightness"]
    );
}

#[test]
fn a_disabled_wheel_keeps_its_color() {
    let (mut page, color, changes) = page(Color::rgb(255, 0, 0), true);
    for point in [on_circle(120.0, RING), [0.0, 0.0]] {
        let (x, y) = at(point);
        page.click(x, y);
    }
    page.key(Key::Tab);
    assert_eq!(page.focused(), None);
    assert_eq!(color.get_committed(), Color::rgb(255, 0, 0));
    assert!(changes.borrow().is_empty());
}

#[test]
fn a_square_mixes_along_its_sides_and_a_drag_ends_once() {
    let ends = Rc::new(RefCell::new(Vec::new()));
    let (log, mut shared) = (ends.clone(), None);
    let mut page = Driver::new(|state| {
        let color = state.of(Color::rgb(0, 0, 255));
        shared = Some(color.clone());
        move || {
            let log = log.clone();
            let end = Rc::new(move |color| log.borrow_mut().push(color)) as Rc<dyn Fn(_)>;
            rsx! {
                <ColorWheel binding={color.clone()} shape={ColorWheelShape::Square} ring_width=20.0
                    on_change_end={end} />
            }
        }
    });
    let color = shared.unwrap();
    page.press(100.0, 100.0);
    assert!(ends.borrow().is_empty());
    // Far past the corners.
    for (x, y, expected) in [
        (0.0, 200.0, Color::rgb(0, 0, 0)),
        (200.0, 0.0, Color::rgb(0, 0, 255)),
        (0.0, 0.0, Color::rgb(255, 255, 255)),
    ] {
        page.pointer(Kind::Move { x, y });
        assert_eq!(color.get_committed(), expected);
    }
    page.release();
    assert_eq!(*ends.borrow(), [Color::rgb(255, 255, 255)]);
    // A press that changes nothing ends nothing.
    page.click(100.0, 24.0);
    assert_eq!(ends.borrow().len(), 1);
}

/// What a press picks is what is shown there.
#[test]
#[ignore = "requires a native GPU"]
fn a_press_picks_the_color_that_is_shown() {
    let red = Color::rgb(255, 0, 0);
    let (mut page, color, _) = page(red, false);
    let shown = page.view.picture().unwrap();
    let mut check = |point: [f32; 2]| {
        let (x, y) = at(point.map(|offset| offset.floor() + 0.5));
        page.click(x, y);
        let picked = ColorLike::to_rgba_u8(&color.get_committed());
        let start = (y as usize * shown.width() as usize + x as usize) * 4;
        let pixel = &shown.pixels()[start..start + 4];
        let close = (pixel.iter().zip(picked)).all(|(shown, picked)| shown.abs_diff(picked) <= 8);
        assert!(close, "{point:?} shows {pixel:?} and picks {picked:?}");
    };
    for hue in [37.0, 95.0, 163.0, 205.0, 299.0, 341.0, 0.0] {
        check(on_circle(hue, RING));
    }
    // Red again, as in the picture.
    for point in [
        [0.0, 0.0],
        [0.0, -40.0],
        [-20.0, 20.0],
        [15.0, 15.0],
        [40.0, 25.0],
    ] {
        check(point);
    }
}
