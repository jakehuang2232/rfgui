use super::driver::Driver;
use crate::{ColorField, ColorFormat, ColorPicker, ColorPickerArea};
use rfgui::platform::Key;
use rfgui::style::{Color, Length};
use rfgui::ui::{AriaRole, Binding, rsx};
use rfgui::view::Element;
use std::cell::RefCell;
use std::rc::Rc;

const START: Color = Color::rgb(64, 156, 217);

type Colors = Rc<RefCell<Vec<Color>>>;

/// The picker, with what it said at the end of each change.
fn page(format: ColorFormat, alpha: bool) -> (Driver, Binding<Color>, Colors) {
    let ends = Colors::default();
    let (log, mut shared) = (ends.clone(), None);
    let mut page = Driver::new(|state| {
        let color = state.of(START);
        shared = Some(color.clone());
        move || {
            let log = log.clone();
            let end = Rc::new(move |color| log.borrow_mut().push(color)) as Rc<dyn Fn(_)>;
            rsx! {
                <ColorPicker binding={color.clone()} area={ColorPickerArea::Rectangle} alpha={alpha}
                    formats={vec![format]} on_change_end={end}
                    swatches={vec![Color::rgb(255, 0, 0), Color::rgba(0, 128, 0, 128)]} />
            }
        }
    });
    page.view.set_size(400, 600);
    page.view.set_host_focus(true);
    page.frame();
    (page, shared.unwrap(), ends)
}

fn write(page: &mut Driver, name: &str, text: &str) {
    let field = page.find(AriaRole::TextBox, name);
    page.click_on(&field);
    page.view.dispatch_text_input_event(text.into());
    page.frame();
}

fn text(page: &Driver, name: &str) -> Option<String> {
    page.find(AriaRole::TextBox, name).properties.value
}

#[test]
fn text_in_the_fields_becomes_the_color() {
    let (mut page, color, ends) = page(ColorFormat::Hex, true);
    assert_eq!(text(&page, "Hex").as_deref(), Some("#409CD9"));
    // It could go on, so it waits.
    write(&mut page, "Hex", "f80");
    assert_eq!(color.get_committed(), START);
    page.key(Key::Enter);
    assert_eq!(color.get_committed(), Color::rgb(255, 136, 0));
    assert_eq!(text(&page, "Hex").as_deref(), Some("#FF8800"));
    page.key(Key::Tab);
    write(&mut page, "Hex", "#00ff0080");
    assert_eq!(color.get_committed(), Color::rgba(0, 255, 0, 128));
    assert_eq!(text(&page, "Opacity in percent").as_deref(), Some("50"));
    // Leaving the field puts back what is no color.
    write(&mut page, "Hex", "green");
    write(&mut page, "Opacity in percent", "20");
    assert_eq!(text(&page, "Hex").as_deref(), Some("#00FF00"));
    assert_eq!(color.get_committed(), Color::rgba(0, 255, 0, 51));
    page.key(Key::ArrowUp);
    assert_eq!(text(&page, "Opacity in percent").as_deref(), Some("21"));
    let steps = ends.borrow().len();
    assert_eq!(steps, 4, "{:?}", ends.borrow());
}

#[test]
fn numbers_keep_the_hue_of_a_gray() {
    let (mut page, color, _) = page(ColorFormat::Hsl, false);
    write(&mut page, "Hue", "120");
    write(&mut page, "Saturation", "0");
    page.key(Key::Enter);
    let gray = color.get_committed().to_rgba_u8();
    assert_eq!((gray[0], gray[1]), (gray[2], gray[0]));
    assert_eq!(text(&page, "Hue").as_deref(), Some("120"));
    write(&mut page, "Saturation", "100 %");
    write(&mut page, "Lightness", "50");
    assert_eq!(color.get_committed(), Color::rgb(0, 255, 0));
    // The most there is.
    write(&mut page, "Lightness", "900");
    page.key(Key::Enter);
    assert_eq!(text(&page, "Lightness").as_deref(), Some("100"));
}

#[test]
fn bars_swatches_and_the_color_before_change_it() {
    let (mut page, color, ends) = page(ColorFormat::Rgb, true);
    let hue = page.find(AriaRole::Slider, "Hue").bounds;
    page.click(hue.x + hue.width / 2.0, hue.y + 5.0);
    assert_eq!(color.get_committed(), Color::rgb(64, 217, 217));
    let opacity = page.find(AriaRole::Slider, "Opacity").bounds;
    page.press(opacity.x + opacity.width / 2.0, opacity.y + 5.0);
    page.pointer(rfgui::platform::PlatformPointerEventKind::Move { x: 0.0, y: 0.0 });
    page.release();
    assert_eq!(color.get_committed().to_rgba_u8()[3], 0);
    page.key(Key::End);
    assert_eq!(color.get_committed().to_rgba_u8()[3], 255);

    let green = page.find(AriaRole::Button, "#008000 50%");
    page.click_on(&green);
    assert_eq!(color.get_committed(), Color::rgba(0, 128, 0, 128));
    // One stop for all of them.
    page.key(Key::ArrowLeft);
    page.key(Key::Enter);
    assert_eq!(color.get_committed(), Color::rgb(255, 0, 0));
    let before = page.find(AriaRole::Button, "Back to #409CD9");
    page.click_on(&before);
    assert_eq!(color.get_committed(), START);
    assert_eq!(ends.borrow().len(), 6);
}

#[test]
fn without_alpha_a_swatch_leaves_it() {
    let (mut page, color, _) = page(ColorFormat::Hex, false);
    color.set(Color::rgba(1, 2, 3, 40));
    page.frame();
    assert_eq!(page.labels(AriaRole::TextBox), ["Hex"]);
    let red = page.find(AriaRole::Button, "#FF0000 16%");
    page.click_on(&red);
    assert_eq!(color.get_committed(), Color::rgba(255, 0, 0, 40));
    write(&mut page, "Hex", "#0000ffff");
    assert_eq!(color.get_committed(), Color::rgba(0, 0, 255, 40));
}

#[test]
fn a_field_opens_the_picker_and_closes_with_what_was_picked() {
    let mut shared = None;
    let mut page = Driver::new(|state| {
        let color = state.of(START);
        shared = Some(color.clone());
        move || {
            rsx! {
                <Element style={{ width: Length::px(200.0) }}>
                    <ColorField label="Accent" binding={color.clone()} area={ColorPickerArea::Rectangle} />
                </Element>
            }
        }
    });
    let color = shared.unwrap();
    page.view.set_size(500, 500);
    page.view.set_host_focus(true);
    page.frame();
    let field = page.find(AriaRole::Button, "Accent");
    assert_eq!(field.properties.value.as_deref(), Some("#409CD9"));
    page.key(Key::Tab);
    page.key(Key::Enter);
    assert!(page.find(AriaRole::Dialog, "Accent").modal);
    assert_eq!(page.focused().as_deref(), Some("Saturation and brightness"));
    // A press beside it takes over what was typed.
    write(&mut page, "Hex", "f80");
    page.click(490.0, 490.0);
    assert_eq!(page.labels(AriaRole::Dialog), [""; 0]);
    assert_eq!(color.get_committed(), Color::rgb(255, 136, 0));
    assert_eq!(page.focused().as_deref(), Some("Accent"));
    page.click_on(&field);
    assert_eq!(page.labels(AriaRole::Dialog), ["Accent"]);
    page.key(Key::Escape);
    assert_eq!(page.labels(AriaRole::Dialog), [""; 0]);
}
