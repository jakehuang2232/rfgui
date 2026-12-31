//! The bars for the hue and the alpha.
use super::area_picture::checkerboard;
use super::drag::{HANDLE_SIZE, handle, use_drag};
use super::edit::Edit;
use super::hsv::Hsv;
use super::mix::slider;
use crate::keyboard::control_key;
use rfgui::platform::Key;
use rfgui::style::{BorderRadius, Color, Cursor, Gradient, Length, Position, SideOrCorner};
use rfgui::ui::{AdjustHandler, Adjustment, RsxNode, component, on_key_down, rsx};
use rfgui::view::Element;

pub(super) const BAR_HEIGHT: f32 = 14.0;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum BarKind {
    Hue,
    Alpha,
}

impl BarKind {
    /// In degrees or percent, as is `value`.
    fn max(self) -> f32 {
        match self {
            // All the way around is where it started.
            Self::Hue => 359.9,
            Self::Alpha => 100.0,
        }
    }

    fn value(self, edit: &Edit) -> f32 {
        match self {
            Self::Hue => edit.hsv.hue,
            Self::Alpha => f32::from(edit.alpha()) / 2.55,
        }
    }

    fn set(self, edit: &Edit, value: f32) {
        let value = value.clamp(0.0, self.max());
        match self {
            Self::Hue => edit.change(|color| Hsv {
                hue: value,
                ..color
            }),
            Self::Alpha => edit.change_alpha(|_| (value * 2.55).round() as u8),
        }
    }

    fn step(self, edit: &Edit, by: f32) {
        match self {
            Self::Hue => edit.change(|color| color.turned(by)),
            Self::Alpha => edit.change_alpha(|alpha| {
                let percent = (f32::from(alpha) / 2.55).round() + by;
                (percent.clamp(0.0, 100.0) * 2.55).round() as u8
            }),
        }
        edit.end();
    }
}

#[component]
pub(super) fn Bar(edit: &Edit, kind: BarKind, width: f32) -> RsxNode {
    // The handle stays inside.
    let (margin, range) = (HANDLE_SIZE / 2.0, width - HANDLE_SIZE);
    let drag = {
        let (edit, ending) = (edit.clone(), edit.clone());
        use_drag(
            edit.disabled,
            move |press| {
                kind.set(&edit, (press.point[0] / range + 0.5) * kind.max());
                true
            },
            move || ending.end(),
        )
    };
    let keys = {
        let edit = edit.clone();
        on_key_down(move |event| {
            match control_key(event) {
                Some(Key::ArrowRight | Key::ArrowUp) => kind.step(&edit, 1.0),
                Some(Key::ArrowLeft | Key::ArrowDown) => kind.step(&edit, -1.0),
                Some(Key::PageUp) => kind.step(&edit, 10.0),
                Some(Key::PageDown) => kind.step(&edit, -10.0),
                Some(key @ (Key::Home | Key::End)) => {
                    let to = if key == Key::Home { 0.0 } else { kind.max() };
                    kind.set(&edit, to);
                    edit.end();
                }
                _ => return,
            }
            event.meta.mark_handled();
            event.meta.stop_propagation();
        })
    };
    let adjust = {
        let edit = edit.clone();
        AdjustHandler::new(move |direction| {
            let by = match direction {
                Adjustment::Increment => 1.0,
                Adjustment::Decrement => -1.0,
            };
            kind.step(&edit, by);
        })
    };
    let value = kind.value(edit);
    let at = |share: f32| Some(Length::px(margin + share * range));
    let solid = edit.color.with_alpha(255);
    let bar = Gradient::linear(SideOrCorner::Right);
    let (semantics, image, shown) = match kind {
        BarKind::Hue => (
            slider("Hue", value, 360.0),
            bar.stops(hues().map(|(share, color)| (color, at(share)))),
            Hsv::full(value).color(255),
        ),
        BarKind::Alpha => (
            slider("Opacity", value, 100.0),
            bar.stop(solid.with_alpha(0), at(0.0)).stop(solid, at(1.0)),
            solid,
        ),
    };
    let under = (kind == BarKind::Alpha).then(checkerboard);
    let round = BorderRadius::uniform(Length::px(BAR_HEIGHT / 2.0));
    rsx! {
        <Element focusable disabled={edit.disabled} on_adjust={adjust} semantics={semantics}
            on_key_down={keys}
            on_gesture={drag.gesture}
            on_pointer_down={drag.down}
            on_pointer_move={drag.moved}
            on_pointer_up={drag.up}
            on_pointer_cancel={drag.cancel}
            style={{
                width: Length::px(width),
                height: Length::px(BAR_HEIGHT),
                border_radius: round,
                cursor: if edit.disabled { Cursor::Default } else { Cursor::Pointer },
            }}
        >
            {under}
            <Element style={{
                position: Position::absolute().left(Length::Zero).top(Length::Zero),
                width: Length::percent(100.0),
                height: Length::percent(100.0),
                border_radius: round,
                background_image: image.build(),
            }} />
            {handle(
                [width, BAR_HEIGHT],
                [(value / kind.max() - 0.5) * range, 0.0],
                HANDLE_SIZE,
                shown,
            )}
        </Element>
    }
}

/// All hues, with how far along each is. Between two stops the engine mixes
/// linear light, which is not the way from one hue to the next, so there are
/// many.
pub(super) fn hues() -> impl Iterator<Item = (f32, Color)> {
    const STEPS: u16 = 36;
    (0..=STEPS).map(|step| {
        let share = f32::from(step) / f32::from(STEPS);
        (share, Hsv::full(share * 360.0).color(255))
    })
}
