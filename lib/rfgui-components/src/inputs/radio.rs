use crate::keyboard::ArrowChoice;
use crate::use_theme;
use rfgui::style::{
    Align, Border, BorderRadius, Color, ColorLike, JustifyContent, Layout, Length, Transition,
    TransitionProperty,
};
use rfgui::ui::{
    AriaRole, Binding, KeyboardActivation, Provider, RovingFocus, RsxComponent, RsxNode, Semantics,
    on_click, on_focus, on_key_down, props, rsx, use_context, use_state,
};
use rfgui::view::{Element, Text};
use std::rc::Rc;

/// Holds [`Radio`]s, of which one is chosen at a time.
///
/// `T` is what a choice stands for, such as an enum of the app, and has to be
/// the same for the group and its radios:
///
/// ```ignore
/// rsx! {
///     <RadioGroup::<Size> label="Size" binding={size.binding()}>
///         <Radio::<Size> value={Size::Small} label="Small" />
///         <Radio::<Size> value={Size::Large} label="Large" />
///     </RadioGroup>
/// }
/// ```
///
/// Tab stops once at the group, and the arrow keys choose another radio.
pub struct RadioGroup<T: Clone + PartialEq + 'static>(std::marker::PhantomData<T>);

#[derive(Clone)]
#[props]
pub struct RadioGroupProps<T: Clone + PartialEq + 'static> {
    /// Shown above the radios, and names the group for assistive technology.
    pub label: Option<String>,
    /// Holds the chosen value: the group reads it and writes each choice to
    /// it. No radio is checked while none has this value.
    pub binding: Option<Binding<T>>,
    /// The initial choice when there is no `binding`; later changes are
    /// ignored, so use `binding` to set the choice from outside.
    pub value: Option<T>,
    /// Puts the radios beside each other instead of in a column. They wrap to
    /// more lines where they do not fit.
    pub row: Option<bool>,
    /// Disables every radio.
    pub disabled: Option<bool>,
    /// Called with the new value after each choice.
    pub on_change: Option<Rc<dyn Fn(T)>>,
}

#[derive(Clone)]
struct RadioContext<T> {
    chosen: Option<T>,
    choose: Rc<dyn Fn(T)>,
    arrow: ArrowChoice,
    disabled: bool,
}

impl<T: Clone + PartialEq + 'static> RsxComponent<RadioGroupProps<T>> for RadioGroup<T> {
    fn render(props: &RadioGroupProps<T>, children: Vec<RsxNode>) -> RsxNode {
        let theme = use_theme().0;
        let own = use_state(|| props.value.clone());
        let arrow = use_state(ArrowChoice::default).get();
        let binding = props.binding.as_ref().map(Binding::snapshot);
        let chosen = match &binding {
            Some(binding) => Some(binding.get()),
            None => own.get(),
        };
        let on_change = props.on_change.clone();
        let choose = move |value: T| {
            match &binding {
                Some(binding) if binding.get_committed() == value => return,
                Some(binding) => binding.set(value.clone()),
                None if own.binding().get_committed().as_ref() == Some(&value) => return,
                None => own.set(Some(value.clone())),
            }
            if let Some(on_change) = &on_change {
                on_change(value);
            }
        };
        let context = RadioContext {
            chosen,
            choose: Rc::new(choose),
            arrow: arrow.clone(),
            disabled: props.disabled.unwrap_or(false),
        };
        // Both pairs of arrow keys work, however the radios are laid out.
        let key_down = on_key_down(move |event| {
            arrow.move_group(event, true);
            if !event.meta.handled() {
                arrow.move_group(event, false);
            }
        });
        let text_color = if context.disabled {
            theme.color.text.disabled.clone()
        } else {
            theme.color.text.secondary.clone()
        };
        let label = props.label.as_ref().map(|label| {
            rsx! {
                <Text semantics={Semantics::new(AriaRole::Presentation)} style={{
                    font_size: theme.typography.size.sm,
                    color: text_color,
                }}>{label.clone()}</Text>
            }
        });
        // Beside each other, a label has to be nearer to its own circle than
        // to the next one.
        let (layout, gap) = if props.row.unwrap_or(false) {
            (Layout::flow().row().wrap(), theme.spacing.xl)
        } else {
            (Layout::flow().column().no_wrap(), theme.spacing.sm)
        };
        let semantics = Semantics {
            label: props.label.clone(),
            ..Semantics::new(AriaRole::RadioGroup)
        };
        rsx! {
            <Provider::<RadioContext<T>> value={context}>
                <Element semantics={semantics} roving={RovingFocus::Group} on_key_down={key_down} style={{
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.sm,
                }}>
                    {label}
                    <Element style={{ layout: layout, gap: gap }}>
                        {children}
                    </Element>
                </Element>
            </Provider>
        }
    }
}

#[rfgui::ui::component]
impl<T: Clone + PartialEq + 'static> rfgui::ui::RsxTag for RadioGroup<T> {
    type Props = __RadioGroupPropsInit<T>;
    type StrictProps = RadioGroupProps<T>;
    const ACCEPTS_CHILDREN: bool = true;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<RadioGroupProps<T>>>::render(&props, children)
    }
}

/// One choice of the [`RadioGroup`] around it, with a label beside the circle.
/// Outside a group of the same `T` it is never checked.
pub struct Radio<T: Clone + PartialEq + 'static>(std::marker::PhantomData<T>);

#[derive(Clone)]
#[props]
pub struct RadioProps<T: Clone + PartialEq + 'static> {
    /// What the group holds while this radio is checked.
    pub value: T,
    /// Shown to the right of the circle.
    pub label: String,
    /// Ignores clicks and uses the disabled colors.
    pub disabled: Option<bool>,
}

impl<T: Clone + PartialEq + 'static> RsxComponent<RadioProps<T>> for Radio<T> {
    fn render(props: &RadioProps<T>, _children: Vec<RsxNode>) -> RsxNode {
        let theme = use_theme().0;
        let radio = &theme.component.radio;
        let group = use_context::<RadioContext<T>>();
        let checked = group
            .as_ref()
            .is_some_and(|group| group.chosen.as_ref() == Some(&props.value));
        let disabled =
            props.disabled.unwrap_or(false) || group.as_ref().is_some_and(|group| group.disabled);
        let choose = {
            let (group, value) = (group.clone(), props.value.clone());
            move || {
                if let Some(group) = group.as_ref().filter(|_| !disabled) {
                    (group.choose)(value.clone());
                }
            }
        };
        let focus = {
            let choose = choose.clone();
            on_focus(move |_| {
                if group.as_ref().is_some_and(|group| group.arrow.take()) {
                    choose();
                }
            })
        };
        let transparent = || Box::new(Color::transparent()) as Box<dyn ColorLike>;
        let ring = if checked && !disabled {
            theme.color.primary.base.clone()
        } else {
            theme.color.border.clone()
        };
        let dot = match (checked, disabled) {
            (false, _) => transparent(),
            (true, false) => theme.color.primary.base.clone(),
            (true, true) => theme.color.text.disabled.clone(),
        };
        let round = BorderRadius::uniform(Length::percent(50.0));
        rsx! {
            <Element focusable disabled={disabled} keyboard_activation={KeyboardActivation::Space}
                roving={if checked { RovingFocus::Preferred } else { RovingFocus::Item }}
                semantics={Semantics::new(AriaRole::Radio).label(props.label.clone()).checked(checked)}
                on_click={on_click(move |_| choose())}
                on_focus={focus}
                style={{
                    layout: Layout::flex().row().align(Align::Center),
                    gap: theme.spacing.sm,
                }}
            >
                <Element style={{
                    width: radio.size,
                    height: radio.size,
                    layout: Layout::flex().justify_content(JustifyContent::Center).align(Align::Center),
                    border: Border::uniform(radio.border_width, ring.as_ref()),
                    border_radius: round,
                    background: if disabled { theme.color.state.disabled.clone() } else { transparent() },
                    hover: {
                        background: if disabled {
                            theme.color.state.disabled.clone()
                        } else {
                            theme.color.state.hover.clone()
                        },
                    },
                }}>
                    <Element style={{
                        width: radio.dot_size,
                        height: radio.dot_size,
                        border_radius: round,
                        background: dot,
                        transition: [
                            Transition::new(TransitionProperty::BackgroundColor, theme.motion.duration.normal)
                                .timing(theme.motion.easing.standard),
                        ],
                    }} />
                </Element>
                <Text style={{
                    font_size: theme.typography.size.sm,
                    color: if disabled { theme.color.text.disabled.clone() } else { theme.color.text.primary.clone() },
                }}>
                    {props.label.clone()}
                </Text>
            </Element>
        }
    }
}

#[rfgui::ui::component]
impl<T: Clone + PartialEq + 'static> rfgui::ui::RsxTag for Radio<T> {
    type Props = __RadioPropsInit<T>;
    type StrictProps = RadioProps<T>;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<RadioProps<T>>>::render(&props, children)
    }
}
