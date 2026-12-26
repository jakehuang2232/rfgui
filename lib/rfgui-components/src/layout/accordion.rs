use crate::material_symbol::ExpandMoreIcon;
use crate::use_theme;
use rfgui::style::flex;
use rfgui::style::{
    Align, Angle, Border, Color, Cursor, Layout, Length, Rotate, Transform, Transition,
    TransitionProperty,
};
use rfgui::ui::{AriaRole, Semantics};
use rfgui::ui::{
    Binding, KeyboardActivation, RovingFocus, RsxComponent, RsxNode, component, on_click,
    on_key_down, props, rsx, use_state,
};
use rfgui::view::Element;

/// Share a single Tab entry across the headers of these accordions.
/// Expanded content retains its own navigation order.
#[component]
pub fn AccordionGroup(children: Vec<RsxNode>) -> RsxNode {
    let theme = use_theme().0;
    let key_down = on_key_down(|event| {
        crate::keyboard::move_group(event, true, true);
    });
    rsx! {
        <Element semantics={Semantics::new(AriaRole::Group)} roving={RovingFocus::Group} on_key_down={key_down} style={{
            width:Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            gap: theme.spacing.sm,
        }}>
            {children}
        </Element>
    }
}

pub struct Accordion;

#[derive(Clone)]
#[props]
pub struct AccordionProps {
    pub title: String,
    pub default_expanded: Option<bool>,
    pub expanded_binding: Option<Binding<bool>>,
    pub disabled: Option<bool>,
}

impl RsxComponent<AccordionProps> for Accordion {
    fn render(props: &AccordionProps, children: Vec<RsxNode>) -> RsxNode {
        rsx! {
            <AccordionView
                title={props.title.clone()}
                default_expanded={props.default_expanded.unwrap_or(false)}
                expanded_binding={props.expanded_binding.clone()}
                disabled={props.disabled.unwrap_or(false)}
            >
                {children}
            </AccordionView>
        }
    }
}

#[rfgui::ui::component]
impl rfgui::ui::RsxTag for Accordion {
    type Props = __AccordionPropsInit;
    type StrictProps = AccordionProps;
    const ACCEPTS_CHILDREN: bool = true;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<rfgui::ui::RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> rfgui::ui::RsxNode {
        <Self as RsxComponent<AccordionProps>>::render(&props, children)
    }
}

#[component]
fn AccordionView(
    title: &str,
    default_expanded: bool,
    expanded_binding: &Option<Binding<bool>>,
    disabled: bool,
    children: Vec<RsxNode>,
) -> RsxNode {
    let expanded_binding = expanded_binding.clone().map(|binding| binding.snapshot());
    let theme = use_theme().0;
    let fallback_expanded = use_state(|| default_expanded);
    let is_expanded = expanded_binding
        .as_ref()
        .map(Binding::get)
        .unwrap_or_else(|| fallback_expanded.get());
    let expanded_state = expanded_binding.unwrap_or_else(|| fallback_expanded.binding());

    let toggle = on_click(move |_event| {
        if disabled {
            return;
        }
        expanded_state.update(|expanded| *expanded = !*expanded);
    });

    let content_border = Border::uniform(Length::px(0.0), theme.color.border.as_ref())
        .top(Some(Length::px(1.0)), Some(theme.color.border.as_ref()));
    rsx! {
        <Element
            style={{
                width: Length::percent(100.0),
                layout: Layout::flow().column().no_wrap(),
                border_radius: theme.component.input.radius,
                border: theme.component.card.border.clone(),
                background: if disabled {
                    theme.color.state.disabled.clone()
                } else {
                    theme.color.layer.surface.clone()
                },
            }}
        >
            <Element focusable disabled={disabled}
                semantics={Semantics::new(AriaRole::Button).label(title).expanded(is_expanded)}
                roving={RovingFocus::Item} keyboard_activation={KeyboardActivation::Button}
                style={{
                    width: Length::percent(100.0),
                    layout: Layout::flex().align(Align::Center),
                    padding: theme.component.input.padding,
                    cursor: if disabled { Cursor::Default } else { Cursor::Pointer },
                    background: if disabled {
                        theme.color.state.disabled.clone()
                    } else if is_expanded {
                        theme.color.state.hover.clone()
                    } else {
                        Box::new(Color::transparent()) as Box<dyn rfgui::style::ColorLike>
                    },
                    transition: [
                        Transition::new(
                            TransitionProperty::BackgroundColor,
                            theme.motion.duration.normal,
                        )
                        .ease_in_out(),
                    ],
                    hover: {
                        background: if disabled {None} else {theme.color.state.hover.clone()}
                    }
                }}
                on_click={toggle}
            >
                <Element
                    style={{
                        font_size: theme.typography.size.sm,
                        flex: flex().grow(1.0),
                        color: if disabled {
                            theme.color.text.disabled.clone()
                        } else {
                            theme.color.text.primary.clone()
                        },
                    }}
                >
                    {title}
                </Element>
                <Element
                    style={{
                        flex: flex().grow(0.0).shrink(0.0),
                        color: if disabled {
                            theme.color.text.disabled.clone()
                        } else {
                            theme.color.text.secondary.clone()
                        },
                        transition: [
                            Transition::new(
                                TransitionProperty::Transform,
                                theme.motion.duration.normal,
                            )
                            .ease_in_out(),
                        ],
                        transform: if is_expanded {
                            Transform::new([Rotate::z(Angle::deg(0.0))])
                        } else {
                            Transform::new([Rotate::z(Angle::deg(270.0))])
                        },
                    }}
                >
                    <ExpandMoreIcon style={{
                        font_size: theme.typography.size.md,
                        color: if disabled {
                            theme.color.text.disabled.clone()
                        } else {
                            theme.color.text.secondary.clone()
                        },
                    }} />
                </Element>
            </Element>
            <Element inert={!is_expanded} roving={RovingFocus::Boundary}
                style={{
                    layout: Layout::flex().column(),
                    height: if is_expanded { None } else { Length::Zero },
                    background: theme.color.layer.surface.clone(),
                    transition: [
                        Transition::new(
                            TransitionProperty::Height,
                            theme.motion.duration.normal,
                        )
                        .ease_in_out(),
                    ],
                }}
            >
                <Element style={{
                    padding: theme.component.card.padding,
                    border: content_border,
                    gap: theme.spacing.sm,
                }}>
                    {children}
                </Element>
            </Element>
        </Element>
    }
}
