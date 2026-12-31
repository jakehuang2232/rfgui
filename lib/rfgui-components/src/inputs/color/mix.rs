//! The part that mixes a hue with black and white.
use super::area_picture::area_picture;
use super::drag::{HANDLE_SIZE, handle, use_drag};
use super::edit::Edit;
use super::hsv::{Area, Hsv};
use crate::keyboard::control_key;
use rfgui::platform::Key;
use rfgui::style::{BorderRadius, Cursor, Length, Position};
use rfgui::ui::{
    AdjustHandler, Adjustment, AriaRole, RsxNode, Semantics, component, on_key_down, rsx,
};
use rfgui::view::Element;

/// The names of its parts for assistive technology.
const LABEL: &str = "Saturation and brightness";

pub(super) fn slider(label: &str, value: f32, max: f32) -> Semantics {
    Semantics {
        min_value: Some("0".into()),
        max_value: Some(max.to_string()),
        ..Semantics::new(AriaRole::Slider)
            .label(label)
            .value(value.round().to_string())
    }
}

/// Of `size`, with `area` in the middle. In a ring of this width it is round,
/// as its corners would cover the ring.
#[component]
pub(super) fn Mix(edit: &Edit, area: Area, size: [f32; 2], ring: Option<f32>) -> RsxNode {
    let drag = {
        let (edit, ending) = (edit.clone(), edit.clone());
        use_drag(
            edit.disabled,
            move |press| {
                if press.starts && !area.contains(press.point, HANDLE_SIZE / 2.0) {
                    return false;
                }
                edit.change(|color| area.pick(press.point, color));
                true
            },
            move || ending.end(),
        )
    };
    let keys = {
        let edit = edit.clone();
        on_key_down(move |event| {
            let (saturation, value) = match control_key(event) {
                Some(Key::ArrowRight) => (0.01, 0.0),
                Some(Key::ArrowLeft) => (-0.01, 0.0),
                Some(Key::ArrowUp) => (0.0, 0.01),
                Some(Key::ArrowDown) => (0.0, -0.01),
                Some(Key::PageUp) => (0.0, 0.1),
                Some(Key::PageDown) => (0.0, -0.1),
                _ => return,
            };
            edit.change(|color| color.mixed(saturation, value));
            edit.end();
            event.meta.mark_handled();
            event.meta.stop_propagation();
        })
    };
    let adjust = |step: fn(Hsv, f32) -> Hsv| {
        let edit = edit.clone();
        AdjustHandler::new(move |direction| {
            let by = match direction {
                Adjustment::Increment => 0.01,
                Adjustment::Decrement => -0.01,
            };
            edit.change(|color| step(color, by));
            edit.end();
        })
    };
    let hsv = edit.hsv;
    let radius = ring.map_or(Length::Zero, |_| Length::percent(50.0));
    let position = ring.map(|width| {
        Position::absolute()
            .left(Length::px(width))
            .top(Length::px(width))
    });
    let filling = || {
        Position::absolute()
            .left(Length::Zero)
            .right(Length::Zero)
            .top(Length::Zero)
            .bottom(Length::Zero)
    };
    rsx! {
        <Element focusable disabled={edit.disabled}
            semantics={Semantics::new(AriaRole::Group).label(LABEL)}
            on_key_down={keys}
            on_gesture={drag.gesture}
            on_pointer_down={drag.down}
            on_pointer_move={drag.moved}
            on_pointer_up={drag.up}
            on_pointer_cancel={drag.cancel}
            style={{
                position: position,
                width: Length::px(size[0]),
                height: Length::px(size[1]),
                border_radius: BorderRadius::uniform(radius),
                cursor: if edit.disabled { Cursor::Default } else { Cursor::Crosshair },
            }}
        >
            <Element disabled={edit.disabled}
                on_adjust={adjust(|color, by| color.mixed(by, 0.0))}
                semantics={slider("Saturation", hsv.saturation * 100.0, 100.0)}
                style={{ position: filling() }}
            >
                {area_picture(hsv.hue, area)}
            </Element>
            // Only for assistive technology.
            <Element disabled={edit.disabled}
                on_adjust={adjust(|color, by| color.mixed(0.0, by))}
                semantics={slider("Brightness", hsv.value * 100.0, 100.0)}
                style={{ position: filling(), ignore_pointer: true }}
            />
            {handle(size, area.position(hsv), HANDLE_SIZE, hsv.color(255))}
        </Element>
    }
}
