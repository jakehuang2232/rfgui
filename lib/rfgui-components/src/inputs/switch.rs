use crate::use_theme;
use rfgui::style::{
    Align, ColorLike, Layout, Length, Operator, Transition, TransitionProperty, darken_color,
};
use rfgui::ui::{AriaRole, Semantics};
use rfgui::ui::{
    Binding, KeyboardActivation, PointerEnterHandlerProp, PointerLeaveHandlerProp, RsxComponent,
    RsxNode, on_click, props, rsx, use_state,
};
use rfgui::view::{Element, Text};
use std::rc::Rc;

/// A track that fills with the primary color and slides its thumb to the
/// end when on, with a label beside it. Clicking the track or the label
/// toggles it. A label that does not fit the width the switch gets wraps
/// beside the track.
pub struct Switch;

#[derive(Clone)]
#[props]
pub struct SwitchProps {
    /// Shown to the right of the track.
    pub label: String,
    /// Holds the checked state: the switch reads it and writes each toggle
    /// to it.
    pub binding: Option<Binding<bool>>,
    /// The initial state when there is no `binding`; later changes are
    /// ignored, so use `binding` to set the state from outside.
    pub checked: Option<bool>,
    /// Ignores clicks and uses the disabled colors.
    pub disabled: Option<bool>,
    /// Called with the new state after each toggle.
    pub on_change: Option<Rc<dyn Fn(bool)>>,
}

impl RsxComponent<SwitchProps> for Switch {
    fn render(props: &SwitchProps, _children: Vec<RsxNode>) -> RsxNode {
        let checked = props.checked.unwrap_or(false);
        let has_binding = props.binding.is_some();
        let binding = props
            .binding
            .clone()
            .unwrap_or_else(|| Binding::new(checked));
        let disabled = props.disabled.unwrap_or(false);
        let label = props.label.clone();
        let theme = use_theme().0;
        let switch_theme = &theme.component.switch;
        let track_padding = Length::calc(
            switch_theme.track_padding.left,
            Operator::plus,
            switch_theme.track_padding.right,
        );
        let thumb_travel = Length::calc(
            Length::calc(
                switch_theme.track_width,
                Operator::subtract,
                Length::from(track_padding),
            ),
            Operator::subtract,
            switch_theme.thumb_width,
        );
        let fallback_checked = use_state(|| checked);
        let checked_binding = if has_binding {
            binding.snapshot()
        } else {
            fallback_checked.binding()
        };
        let checked = checked_binding.get();

        let on_change = props.on_change.clone();
        let click = on_click(move |_event| {
            if disabled {
                return;
            }
            let next = !checked_binding.get_committed();
            checked_binding.set(next);
            if let Some(cb) = on_change.as_ref() {
                cb(next);
            }
        });

        let hover_state = use_state(|| false);
        let hover_state_for_enter = hover_state.clone();
        let hover_state_for_leave = hover_state.clone();
        let hovered = hover_state.get();
        let on_pointer_enter =
            PointerEnterHandlerProp::new(move |_event| hover_state_for_enter.set(true));
        let on_pointer_leave =
            PointerLeaveHandlerProp::new(move |_event| hover_state_for_leave.set(false));

        let track_base: Box<dyn ColorLike> = if disabled {
            theme.color.state.disabled.clone()
        } else if checked {
            theme.color.primary.base.clone()
        } else {
            theme.color.border.clone()
        };
        let track_background: Box<dyn ColorLike> = if !disabled && hovered {
            let amount = if checked {
                theme.color.state.hover_darken
            } else {
                -theme.color.state.hover_darken
            };
            Box::new(darken_color(track_base.as_ref(), amount))
        } else {
            track_base
        };

        // A flex row, not a flow row: a flow row measures the label against
        // the whole row, so a long one would push past the available width
        // instead of wrapping beside the track.
        rsx! {
            <Element focusable disabled={disabled} keyboard_activation={KeyboardActivation::Space}
                semantics={Semantics::new(AriaRole::Switch).checked(checked)} style={{
                layout: Layout::flex().row().align(Align::Center),
                gap: theme.spacing.md,
            }}
                on_click={click}
                on_pointer_enter={on_pointer_enter}
                on_pointer_leave={on_pointer_leave}
            >
                <Element style={{
                    layout: Layout::flow().row().align(Align::Center).no_wrap(),
                    width: switch_theme.track_width,
                    height: switch_theme.track_height,
                    padding: switch_theme.track_padding,
                    border_radius: switch_theme.track_radius,
                    transition: [
                        Transition::new(
                            TransitionProperty::BackgroundColor,
                            theme.motion.duration.normal,
                        )
                        .ease_in_out(),
                    ],
                    background: track_background,
                }}
                >
                    <Element style={{
                        width: if checked { thumb_travel } else { Length::Zero },
                        height: switch_theme.thumb_height,
                        transition: [
                            Transition::new(TransitionProperty::Width, 180).ease_in_out(),
                        ],
                    }} />
                    <Element style={{
                        width: switch_theme.thumb_width,
                        height: switch_theme.thumb_height,
                        border_radius: switch_theme.thumb_radius,
                        background: if disabled {
                            theme.color.layer.raised.clone()
                        } else {
                            theme.color.layer.surface.clone()
                        },
                    }} />
                </Element>
                <Text
                    style={{
                        font_size: theme.typography.size.sm,
                        color: if disabled { theme.color.text.disabled.clone() } else { theme.color.text.primary.clone() }
                    }}
                >
                    {label}
                </Text>
            </Element>
        }
    }
}

#[rfgui::ui::component]
impl rfgui::ui::RsxTag for Switch {
    type Props = __SwitchPropsInit;
    type StrictProps = SwitchProps;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<rfgui::ui::RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> rfgui::ui::RsxNode {
        <Self as RsxComponent<SwitchProps>>::render(&props, children)
    }
}
