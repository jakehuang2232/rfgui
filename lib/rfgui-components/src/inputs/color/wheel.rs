use super::bar::hues;
use super::drag::{HANDLE_SIZE, handle, use_drag};
use super::edit::{Edit, use_edit};
use super::hsv::{Area, Hsv, Rectangle, Triangle, hue_at, on_circle};
use super::mix::{Mix, slider};
use crate::keyboard::control_key;
use rfgui::platform::Key;
use rfgui::style::{Angle, Border, BorderRadius, Color, Cursor, Gradient, Length, Position};
use rfgui::ui::{
    AdjustHandler, Adjustment, AriaRole, Binding, RsxComponent, RsxNode, Semantics, component,
    on_key_down, props, rsx,
};
use rfgui::view::Element;
use std::rc::Rc;

const DEFAULT_SIZE: f32 = 200.0;
const MIN_SIZE: f32 = 80.0;
const MIN_RING: f32 = 8.0;

/// What is in the ring of a [`ColorWheel`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColorWheelShape {
    /// The hue, black and white are its corners. It turns with the hue.
    #[default]
    Triangle,
    /// The saturation goes up to the right, and the brightness to the top.
    Square,
}

/// Picks a color: a ring of hues, and in it a triangle or a square that mixes
/// the hue with black and white.
///
/// Both take the focus, for the arrow keys. On the ring they turn the hue. In
/// the middle, left and right change the saturation, up and down the
/// brightness. Page Up and Page Down take larger steps.
///
/// It picks the colors that sRGB has, and leaves the alpha of the color as it
/// is. For more ways to pick, see [`ColorPicker`](crate::ColorPicker).
pub struct ColorWheel;

#[derive(Clone)]
#[props]
pub struct ColorWheelProps {
    /// Holds the color: the wheel reads it and writes each change to it.
    pub binding: Option<Binding<Color>>,
    /// The initial color when there is no `binding`, red by default; later
    /// changes are ignored, so use `binding` to set the color from outside.
    pub value: Option<Color>,
    /// The width and height in logical pixels. Default 200, at least 80.
    pub size: Option<f32>,
    /// How wide the ring is in logical pixels, from 8 to a quarter of the
    /// size. By default it goes with the size.
    pub ring_width: Option<f32>,
    /// What is in the ring. A triangle by default.
    pub shape: Option<ColorWheelShape>,
    /// Names the color for assistive technology. It is not shown.
    pub label: Option<String>,
    /// Ignores input and fades the wheel.
    pub disabled: Option<bool>,
    /// Called with the new color after each change, also while dragging.
    pub on_change: Option<Rc<dyn Fn(Color)>>,
    /// Called with the color once a drag or a step with the keys has changed
    /// it, for what is too slow or too much to do all along, such as saving.
    pub on_change_end: Option<Rc<dyn Fn(Color)>>,
}

impl RsxComponent<ColorWheelProps> for ColorWheel {
    fn render(props: &ColorWheelProps, _children: Vec<RsxNode>) -> RsxNode {
        let edit = use_edit(
            &props.binding,
            props.value,
            props.disabled,
            &props.on_change,
            &props.on_change_end,
        );
        let size = props.size.filter(|size| size.is_finite());
        let size = size.unwrap_or(DEFAULT_SIZE).max(MIN_SIZE);
        let ring_width = (props.ring_width.filter(|width| width.is_finite()))
            .map(|width| width.clamp(MIN_RING, size / 4.0));
        let semantics = Semantics {
            label: props.label.clone(),
            ..Semantics::new(AriaRole::Group)
        };
        rsx! {
            <Element semantics={semantics} style={{
                opacity: if edit.disabled { 0.4 } else { 1.0 },
            }}>
                <Wheel edit={edit.clone()} size={size} ring_width={ring_width} shape={props.shape.unwrap_or_default()} />
            </Element>
        }
    }
}

#[rfgui::ui::component]
impl rfgui::ui::RsxTag for ColorWheel {
    type Props = __ColorWheelPropsInit;
    type StrictProps = ColorWheelProps;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<ColorWheelProps>>::render(&props, children)
    }
}

#[component]
pub(super) fn Wheel(
    edit: &Edit,
    size: f32,
    ring_width: Option<f32>,
    shape: ColorWheelShape,
) -> RsxNode {
    let ring_width = ring_width.unwrap_or((size * 0.12).round().max(14.0));
    let middle = size - ring_width * 2.0;
    let area = match shape {
        // Its handle stays off the ring.
        ColorWheelShape::Triangle => Area::Triangle(Triangle {
            hue: edit.hsv.hue,
            radius: middle / 2.0 - HANDLE_SIZE / 2.0 - 1.0,
        }),
        ColorWheelShape::Square => {
            let side = ((middle - 8.0) * std::f32::consts::FRAC_1_SQRT_2).floor();
            Area::Rectangle(Rectangle {
                size: [side; 2],
                margin: HANDLE_SIZE / 2.0,
            })
        }
    };

    let drag = {
        let (edit, ending) = (edit.clone(), edit.clone());
        use_drag(
            edit.disabled,
            move |press| {
                let hue = hue_at(press.point);
                edit.change(|color| Hsv { hue, ..color });
                true
            },
            move || ending.end(),
        )
    };
    let keys = {
        let edit = edit.clone();
        on_key_down(move |event| {
            let by = match control_key(event) {
                Some(Key::ArrowRight | Key::ArrowUp) => 1.0,
                Some(Key::ArrowLeft | Key::ArrowDown) => -1.0,
                Some(Key::PageUp) => 10.0,
                Some(Key::PageDown) => -10.0,
                _ => return,
            };
            edit.change(|color| color.turned(by));
            edit.end();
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
            edit.change(|color| color.turned(by));
            edit.end();
        })
    };
    let hue = edit.hsv.hue;
    let ring = Gradient::conic(Angle::deg(0.0)).stops(hues().map(|(_, color)| (color, None)));
    let at = on_circle(hue, (size - ring_width) / 2.0);
    rsx! {
        <Element style={{ width: Length::px(size), height: Length::px(size) }}>
            <Element focusable disabled={edit.disabled} on_adjust={adjust}
                semantics={slider("Hue", hue, 360.0)}
                on_key_down={keys}
                on_gesture={drag.gesture}
                on_pointer_down={drag.down}
                on_pointer_move={drag.moved}
                on_pointer_up={drag.up}
                on_pointer_cancel={drag.cancel}
                style={{
                    position: Position::absolute().left(Length::Zero).top(Length::Zero),
                    width: Length::px(size),
                    height: Length::px(size),
                    border: Border::uniform(Length::px(ring_width), &Color::transparent()),
                    border_image: ring.build(),
                    border_radius: BorderRadius::uniform(Length::percent(50.0)),
                    cursor: if edit.disabled { Cursor::Default } else { Cursor::Crosshair },
                }}
            />
            <Mix edit={edit.clone()} area={area} size={[middle; 2]} ring={Some(ring_width)} />
            {handle([size; 2], at, ring_width - 4.0, Hsv::full(hue).color(255))}
        </Element>
    }
}
