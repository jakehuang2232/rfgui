use super::area_picture::RECTANGLE_RADIUS;
use super::bar::{Bar, BarKind};
use super::drag::HANDLE_SIZE;
use super::edit::{Edit, use_edit};
use super::entry::outline;
use super::fields::{ColorFormat, Fields};
use super::hsv::{Area, Rectangle};
use super::mix::Mix;
use super::swatches::{Swatches, sample, spoken};
use super::wheel::{ColorWheelShape, Wheel};
use crate::use_theme;
use rfgui::style::{Align, BorderRadius, Color, Layout, Length, Position};
use rfgui::ui::{
    AriaRole, Binding, KeyboardActivation, RsxComponent, RsxNode, Semantics, component, on_click,
    props, rsx, use_state,
};
use rfgui::view::Element;
use std::rc::Rc;

const DEFAULT_WIDTH: f32 = 248.0;
const MIN_WIDTH: f32 = 240.0;
const PREVIEW: [f32; 2] = [48.0, 28.0];

/// What a [`ColorPicker`] mixes the color in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColorPickerArea {
    /// A ring of hues around this shape, as in a
    /// [`ColorWheel`](crate::ColorWheel).
    Wheel(ColorWheelShape),
    /// A wide rectangle with a bar of hues below it, which takes less room.
    Rectangle,
}

impl Default for ColorPickerArea {
    fn default() -> Self {
        Self::Wheel(ColorWheelShape::Triangle)
    }
}

/// A panel with everything to pick a color: a wheel or a rectangle, a bar for
/// the opacity, the color before and after, fields that take text and numbers,
/// and swatches.
///
/// It has no box of its own. [`ColorField`](crate::ColorField) shows it in a
/// popup.
pub struct ColorPicker;

#[derive(Clone)]
#[props]
pub struct ColorPickerProps {
    /// Holds the color: the picker reads it and writes each change to it.
    pub binding: Option<Binding<Color>>,
    /// The initial color when there is no `binding`, red by default; later
    /// changes are ignored, so use `binding` to set the color from outside.
    pub value: Option<Color>,
    /// What to mix the color in. A wheel with a triangle by default.
    pub area: Option<ColorPickerArea>,
    /// Lets the user change the opacity. On by default; when off, the alpha
    /// of the color stays as it is.
    pub alpha: Option<bool>,
    /// The formats of the fields, the first one shown at first. All by
    /// default. An empty list leaves the fields out.
    pub formats: Option<Vec<ColorFormat>>,
    /// Colors to choose from, such as those of a brand or the last ones used.
    pub swatches: Option<Vec<Color>>,
    /// Shows a button at the end of the swatches, which calls this with the
    /// color. Add it to the `swatches` to keep it.
    pub on_add_swatch: Option<Rc<dyn Fn(Color)>>,
    /// Shows the color next to the one the picker started with. A click on
    /// that one brings it back. On by default.
    pub preview: Option<bool>,
    /// In logical pixels. Default 248, at least 240.
    pub width: Option<f32>,
    /// Names the color for assistive technology. It is not shown.
    pub label: Option<String>,
    /// Ignores input and fades the picker.
    pub disabled: Option<bool>,
    /// Called with the new color after each change, also while dragging.
    pub on_change: Option<Rc<dyn Fn(Color)>>,
    /// Called with the color once a drag, a step with the keys, or typing has
    /// changed it, for what is too slow or too much to do all along, such as
    /// saving.
    pub on_change_end: Option<Rc<dyn Fn(Color)>>,
}

impl RsxComponent<ColorPickerProps> for ColorPicker {
    fn render(props: &ColorPickerProps, _children: Vec<RsxNode>) -> RsxNode {
        let theme = use_theme().0;
        let edit = use_edit(
            &props.binding,
            props.value,
            props.disabled,
            &props.on_change,
            &props.on_change_end,
        );
        let width = props.width.filter(|width| width.is_finite());
        let width = width.unwrap_or(DEFAULT_WIDTH).max(MIN_WIDTH);
        let alpha = props.alpha.unwrap_or(true);
        let formats = props.formats.clone();
        let formats = formats.unwrap_or_else(|| ColorFormat::ALL.to_vec());
        let swatches = props.swatches.clone().unwrap_or_default();

        let mut bars = Vec::new();
        let area = match props.area.unwrap_or_default() {
            ColorPickerArea::Wheel(shape) => rsx! {
                <Wheel edit={edit.clone()} size={width} ring_width={None::<f32>} shape={shape} />
            },
            ColorPickerArea::Rectangle => {
                bars.push(BarKind::Hue);
                let size = [width, (width * 0.6).round()];
                let area = Area::Rectangle(Rectangle {
                    size,
                    margin: HANDLE_SIZE / 2.0,
                });
                rsx! {
                    <Element style={{ border_radius: Length::px(RECTANGLE_RADIUS) }}>
                        <Mix edit={edit.clone()} area={area} size={size} ring={None::<f32>} />
                    </Element>
                }
            }
        };
        if alpha {
            bars.push(BarKind::Alpha);
        }
        let preview = props.preview.unwrap_or(true);
        let gap = 12.0;
        let bar_width = if preview {
            width - PREVIEW[0] - gap
        } else {
            width
        };
        let preview_width = if bars.is_empty() { width } else { PREVIEW[0] };
        let preview = preview.then(|| {
            rsx! { <Preview edit={edit.clone()} width={preview_width} /> }
        });
        let bars = (!bars.is_empty()).then(|| {
            let bars: Vec<_> = (bars.into_iter())
                .map(|kind| {
                    let key = usize::from(kind == BarKind::Alpha);
                    rsx! { <Bar key={key} edit={edit.clone()} kind={kind} width={bar_width} /> }
                })
                .collect();
            rsx! {
                <Element style={{ layout: Layout::flow().column().no_wrap(), gap: Length::px(8.0) }}>
                    {bars}
                </Element>
            }
        });
        let row = (preview.is_some() || bars.is_some()).then(|| {
            rsx! {
                <Element style={{
                    width: Length::percent(100.0),
                    layout: Layout::flex().row().align(Align::Center),
                    gap: Length::px(gap),
                }}>
                    {preview}
                    {bars}
                </Element>
            }
        });
        let fields = (!formats.is_empty()).then(|| {
            rsx! { <Fields edit={edit.clone()} formats={formats} alpha={alpha} /> }
        });
        let swatches = (!swatches.is_empty() || props.on_add_swatch.is_some()).then(|| {
            rsx! {
                <Swatches edit={edit.clone()} colors={swatches} alpha={alpha}
                    on_add={props.on_add_swatch.clone()} />
            }
        });
        let semantics = Semantics {
            label: props.label.clone(),
            ..Semantics::new(AriaRole::Group)
        };
        rsx! {
            <Element semantics={semantics} style={{
                width: Length::px(width),
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.md,
                opacity: if edit.disabled { 0.4 } else { 1.0 },
            }}>
                {area}
                {row}
                {fields}
                {swatches}
            </Element>
        }
    }
}

#[rfgui::ui::component]
impl rfgui::ui::RsxTag for ColorPicker {
    type Props = __ColorPickerPropsInit;
    type StrictProps = ColorPickerProps;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<ColorPickerProps>>::render(&props, children)
    }
}

/// The color it started with on the left, and the one it is now.
#[component]
fn Preview(edit: &Edit, width: f32) -> RsxNode {
    let before = use_state(|| edit.color).get();
    let restore = {
        let edit = edit.clone();
        on_click(move |_| {
            edit.set(before);
            edit.end();
        })
    };
    let half = Length::percent(50.0);
    // Goes on under the one on the left where that hides it, for no gap.
    let now = if before.to_rgba_u8()[3] == 255 {
        Length::percent(100.0)
    } else {
        half
    };
    let name = format!("Back to {}", spoken(before));
    rsx! {
        <Element style={{
            width: Length::px(width),
            height: Length::px(PREVIEW[1]),
            border: outline(),
            border_radius: Length::px(4.0),
        }}>
            <Element style={{
                position: Position::absolute().right(Length::Zero).top(Length::Zero),
                width: now,
                height: Length::percent(100.0),
            }}>{sample(edit.color, BorderRadius::uniform(Length::Zero))}</Element>
            <Element focusable disabled={edit.disabled}
                keyboard_activation={KeyboardActivation::Button}
                semantics={Semantics::new(AriaRole::Button).label(name)}
                on_click={restore}
                style={{
                    position: Position::absolute().left(Length::Zero).top(Length::Zero),
                    width: half,
                    height: Length::percent(100.0),
                }}
            >{sample(before, BorderRadius::uniform(Length::Zero))}</Element>
        </Element>
    }
}
