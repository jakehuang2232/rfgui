use super::entry::outline;
use super::fields::ColorFormat;
use super::picker::{ColorPicker, ColorPickerArea};
use super::swatches::{sample, spoken};
use crate::use_theme;
use rfgui::platform::Key;
use rfgui::style::{
    Align, Anchor, Border, BorderRadius, ClipMode, Collision, CollisionBoundary, Color, Layout,
    Length, Padding, Position, ScrollDirection,
};
use rfgui::ui::{
    AriaRole, Binding, FocusRing, KeyboardActivation, RsxComponent, RsxNode, Semantics, Shortcut,
    ShortcutMap, on_click, on_pointer_down, props, rsx, use_state,
};
use rfgui::view::{Element, Text};
use std::rc::Rc;

const ANCHOR: &str = "__rfgui_color_field_anchor";

/// Shows a color, and opens a [`ColorPicker`] below it to change it.
///
/// Escape and a press beside the popup close it. What was picked stays.
pub struct ColorField;

#[derive(Clone)]
#[props]
pub struct ColorFieldProps {
    /// Shown above the field.
    pub label: Option<String>,
    /// Names the field for assistive technology when it has no `label`.
    pub accessible_name: Option<String>,
    /// Holds the color: the field reads it and writes each change to it.
    pub binding: Option<Binding<Color>>,
    /// The initial color when there is no `binding`, red by default; later
    /// changes are ignored, so use `binding` to set the color from outside.
    pub value: Option<Color>,
    /// Shows only the color, without its hex digits.
    pub compact: Option<bool>,
    /// Neither takes the focus nor opens, and uses the disabled colors.
    pub disabled: Option<bool>,
    /// See [`ColorPickerProps::area`](crate::ColorPickerProps::area).
    pub area: Option<ColorPickerArea>,
    /// See [`ColorPickerProps::alpha`](crate::ColorPickerProps::alpha).
    pub alpha: Option<bool>,
    /// See [`ColorPickerProps::formats`](crate::ColorPickerProps::formats).
    pub formats: Option<Vec<ColorFormat>>,
    /// See [`ColorPickerProps::swatches`](crate::ColorPickerProps::swatches).
    pub swatches: Option<Vec<Color>>,
    /// See [`ColorPickerProps::on_add_swatch`](crate::ColorPickerProps::on_add_swatch).
    pub on_add_swatch: Option<Rc<dyn Fn(Color)>>,
    /// See [`ColorPickerProps::preview`](crate::ColorPickerProps::preview).
    pub preview: Option<bool>,
    /// Called with the new color after each change, also while dragging.
    pub on_change: Option<Rc<dyn Fn(Color)>>,
    /// Called with the color once a drag, a step with the keys, or typing has
    /// changed it.
    pub on_change_end: Option<Rc<dyn Fn(Color)>>,
}

impl RsxComponent<ColorFieldProps> for ColorField {
    fn render(props: &ColorFieldProps, _children: Vec<RsxNode>) -> RsxNode {
        let theme = use_theme().0;
        let input = &theme.component.input;
        let own = use_state(|| props.value.unwrap_or(Color::rgb(255, 0, 0)));
        let binding = match &props.binding {
            Some(binding) => binding.snapshot(),
            None => own.binding(),
        };
        let open = use_state(|| false).binding();
        let disabled = props.disabled.unwrap_or(false);
        let color = binding.get();
        let is_open = open.get() && !disabled;
        let name = props.label.clone().or(props.accessible_name.clone());

        let popup = is_open.then(|| {
            let close = {
                let open = open.clone();
                ShortcutMap::new().bind(Shortcut::plain(Key::Escape), move |_| open.set(false))
            };
            let press = {
                let open = open.clone();
                on_pointer_down(move |event| {
                    if event.meta.target_id() == event.meta.current_target_id() {
                        open.set(false);
                    }
                })
            };
            let semantics = Semantics {
                label: name.clone(),
                ..Semantics::new(AriaRole::Dialog)
            };
            rsx! {
                // The whole window takes part, so that presses beside the
                // popup arrive here.
                <Element modal focusable tab_index={-1}
                    focus_ring={FocusRing::NONE}
                    semantics={semantics}
                    shortcuts={close}
                    on_pointer_down={press}
                    style={{
                        position: Position::absolute()
                            .anchor(Anchor::Viewport)
                            .left(Length::Zero)
                            .top(Length::Zero)
                            .clip(ClipMode::Viewport),
                        width: Length::vw(100.0),
                        height: Length::vh(100.0),
                    }}
                >
                    <Element style={{
                        position: Position::absolute()
                            .anchor(ANCHOR)
                            .top(Length::calc(
                                Length::percent(100.0),
                                rfgui::style::Operator::plus,
                                Length::px(4.0),
                            ))
                            .left(Length::Zero)
                            .collision(Collision::FlipFit, CollisionBoundary::Viewport)
                            .clip(ClipMode::Viewport),
                        max_height: Length::vh(100.0),
                        padding: Padding::uniform(theme.spacing.md),
                        background: theme.color.layer.surface.clone(),
                        border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                        border_radius: theme.radius.lg,
                        box_shadow: vec![theme.shadow.level_3],
                        scroll_direction: ScrollDirection::Vertical,
                    }}>
                        <ColorPicker
                            binding={binding.clone()}
                            area={props.area}
                            alpha={props.alpha}
                            formats={props.formats.clone()}
                            swatches={props.swatches.clone()}
                            on_add_swatch={props.on_add_swatch.clone()}
                            preview={props.preview}
                            on_change={props.on_change.clone()}
                            on_change_end={props.on_change_end.clone()}
                        />
                    </Element>
                </Element>
            }
        });

        let text_color = if disabled {
            &theme.color.text.disabled
        } else {
            &theme.color.text.primary
        };
        let label = props.label.as_ref().map(|label| {
            let color = if disabled {
                &theme.color.text.disabled
            } else {
                &theme.color.text.secondary
            };
            rsx! {
                <Text semantics={Semantics::new(AriaRole::Presentation)} style={{
                    font_size: theme.typography.size.sm,
                    color: color.clone(),
                }}>{label.clone()}</Text>
            }
        });
        let text = (!props.compact.unwrap_or(false)).then(|| {
            rsx! {
                <Text semantics={Semantics::new(AriaRole::Presentation)}>{spoken(color)}</Text>
            }
        });
        let semantics = Semantics {
            label: name,
            ..Semantics::new(AriaRole::Button)
                .value(spoken(color))
                .expanded(is_open)
        };
        let show = {
            let open = open.clone();
            on_click(move |_| open.set(true))
        };
        rsx! {
            <Element disabled={disabled} style={{
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.xs,
            }}>
                {label}
                <Element focusable
                    keyboard_activation={KeyboardActivation::Button}
                    semantics={semantics}
                    on_click={show}
                    anchor={ANCHOR}
                    style={{
                        layout: Layout::flex().row().align(Align::Center),
                        gap: theme.spacing.sm,
                        padding: Padding::uniform(Length::px(4.0)),
                        border: input.border.clone(),
                        border_radius: input.radius,
                        font_size: theme.typography.size.sm,
                        color: text_color.clone(),
                        background: if disabled {
                            theme.color.state.disabled.clone()
                        } else {
                            theme.color.layer.surface.clone()
                        },
                    }}
                >
                    <Element style={{
                        width: Length::px(28.0),
                        height: Length::px(20.0),
                        border: outline(),
                        border_radius: Length::px(3.0),
                        opacity: if disabled { 0.4 } else { 1.0 },
                    }}>{sample(color, BorderRadius::uniform(Length::px(2.0)))}</Element>
                    {text}
                </Element>
                {popup}
            </Element>
        }
    }
}

#[rfgui::ui::component]
impl rfgui::ui::RsxTag for ColorField {
    type Props = __ColorFieldPropsInit;
    type StrictProps = ColorFieldProps;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<ColorFieldProps>>::render(&props, children)
    }
}
