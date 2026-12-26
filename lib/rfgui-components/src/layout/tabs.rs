use crate::keyboard::ArrowChoice;
use crate::use_theme;
use rfgui::style::{
    Align, Border, Color, ColorLike, CrossSize, Cursor, Layout, Length, Padding, ScrollDirection,
    TextWrap, Transition, TransitionProperty,
};
use rfgui::ui::{
    AriaRole, Binding, KeyboardActivation, Provider, RovingFocus, RsxComponent, RsxNode, Semantics,
    component, on_click, on_focus, on_key_down, props, rsx, use_context, use_state,
};
use rfgui::view::{Element, ElementStylePropSchema, Text};

/// Shows one of several panels, chosen with the tabs of a [`TabList`].
///
/// `T` is what a tab stands for, such as an enum of the app, and has to be the
/// same for all parts:
///
/// ```ignore
/// rsx! {
///     <Tabs::<Page> binding={page.binding()}>
///         <TabList>
///             <Tab::<Page> value={Page::General} label="General" />
///             <Tab::<Page> value={Page::Privacy} label="Privacy" />
///         </TabList>
///         <TabPanel::<Page> value={Page::General}><General /></TabPanel>
///         <TabPanel::<Page> value={Page::Privacy}><Privacy /></TabPanel>
///     </Tabs>
/// }
/// ```
///
/// It adds no box of its own: the list and the panels are laid out by the
/// element around it.
pub struct Tabs<T: Clone + PartialEq + 'static>(std::marker::PhantomData<T>);

#[derive(Clone)]
#[props]
pub struct TabsProps<T: Clone + PartialEq + 'static> {
    /// Holds the chosen tab: it is read here and written when the user
    /// chooses another.
    pub binding: Binding<T>,
}

#[derive(Clone)]
struct TabsContext<T: 'static>(Binding<T>);

impl<T: Clone + PartialEq + 'static> RsxComponent<TabsProps<T>> for Tabs<T> {
    fn render(props: &TabsProps<T>, children: Vec<RsxNode>) -> RsxNode {
        // Read here as well, so that a change renders the parts again.
        let binding = props.binding.snapshot();
        rsx! {
            <Provider::<TabsContext<T>> value={TabsContext(binding)}>{children}</Provider>
        }
    }
}

#[rfgui::ui::component]
impl<T: Clone + PartialEq + 'static> rfgui::ui::RsxTag for Tabs<T> {
    type Props = __TabsPropsInit<T>;
    type StrictProps = TabsProps<T>;
    const ACCEPTS_CHILDREN: bool = true;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<TabsProps<T>>>::render(&props, children)
    }
}

/// The row of [`Tab`]s. It scrolls sideways where they do not fit.
///
/// Tab stops once at the row, and the left and right arrow keys choose another
/// tab.
#[component]
pub fn TabList(children: Vec<RsxNode>) -> RsxNode {
    let theme = use_theme().0;
    let arrow = use_state(ArrowChoice::default).get();
    let key_down = {
        let arrow = arrow.clone();
        on_key_down(move |event| arrow.move_group(event, false))
    };
    let line = Border::uniform(Length::Zero, theme.color.border.as_ref())
        .bottom(Some(Length::px(1.0)), Some(theme.color.border.as_ref()));
    rsx! {
        <Provider::<ArrowChoice> value={arrow}>
            <Element semantics={Semantics::new(AriaRole::TabList)} roving={RovingFocus::Group} on_key_down={key_down} style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().no_wrap(),
                scroll_direction: ScrollDirection::Horizontal,
                border: line,
            }}>
                {children}
            </Element>
        </Provider>
    }
}

/// One tab of the [`TabList`] around it.
pub struct Tab<T: Clone + PartialEq + 'static>(std::marker::PhantomData<T>);

#[derive(Clone)]
#[props]
pub struct TabProps<T: Clone + PartialEq + 'static> {
    /// What the [`Tabs`] hold while this tab is chosen.
    pub value: T,
    pub label: String,
    /// Shown to the left of the label.
    pub icon: Option<RsxNode>,
    pub disabled: Option<bool>,
}

impl<T: Clone + PartialEq + 'static> RsxComponent<TabProps<T>> for Tab<T> {
    fn render(props: &TabProps<T>, _children: Vec<RsxNode>) -> RsxNode {
        let theme = use_theme().0;
        let tabs = use_context::<TabsContext<T>>();
        let arrow = use_context::<ArrowChoice>();
        let disabled = props.disabled.unwrap_or(false);
        let chosen = tabs
            .as_ref()
            .is_some_and(|tabs| tabs.0.get() == props.value);
        let choose = {
            let value = props.value.clone();
            move || {
                if let Some(TabsContext(binding)) = &tabs
                    && !disabled
                    && binding.get_committed() != value
                {
                    binding.set(value.clone());
                }
            }
        };
        let focus = {
            let choose = choose.clone();
            on_focus(move |_| {
                if arrow.as_ref().is_some_and(ArrowChoice::take) {
                    choose();
                }
            })
        };
        let color = if disabled {
            theme.color.text.disabled.clone()
        } else if chosen {
            theme.color.primary.base.clone()
        } else {
            theme.color.text.secondary.clone()
        };
        let transparent = || Box::new(Color::transparent()) as Box<dyn ColorLike>;
        rsx! {
            <Element focusable disabled={disabled} keyboard_activation={KeyboardActivation::Button}
                roving={if chosen { RovingFocus::Preferred } else { RovingFocus::Item }}
                semantics={Semantics::new(AriaRole::Tab).label(props.label.clone()).selected(chosen)}
                on_click={on_click(move |_| choose())}
                on_focus={focus}
                style={{
                    layout: Layout::flow().column().no_wrap().cross_size(CrossSize::Stretch),
                    font_size: theme.typography.size.sm,
                    color: color,
                    text_wrap: TextWrap::NoWrap,
                    cursor: if disabled { Cursor::Default } else { Cursor::Pointer },
                    hover: {
                        background: if disabled { transparent() } else { theme.color.state.hover.clone() },
                    },
                }}
            >
                <Element style={{
                    layout: Layout::flex().row().align(Align::Center),
                    gap: theme.spacing.sm,
                    padding: Padding::uniform(theme.spacing.sm).x(theme.spacing.lg),
                }}>
                    {props.icon.clone()}
                    <Text>{props.label.clone()}</Text>
                </Element>
                <Element style={{
                    height: Length::px(2.0),
                    background: if chosen { theme.color.primary.base.clone() } else { transparent() },
                    transition: [
                        Transition::new(TransitionProperty::BackgroundColor, theme.motion.duration.normal)
                            .timing(theme.motion.easing.standard),
                    ],
                }} />
            </Element>
        }
    }
}

#[rfgui::ui::component]
impl<T: Clone + PartialEq + 'static> rfgui::ui::RsxTag for Tab<T> {
    type Props = __TabPropsInit<T>;
    type StrictProps = TabProps<T>;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<TabProps<T>>>::render(&props, children)
    }
}

/// What the [`Tabs`] around it show while the tab with the same `value` is
/// chosen.
///
/// The children exist only during that time. Keep what has to outlast it, such
/// as a half-filled form, in a state outside the panel.
pub struct TabPanel<T: Clone + PartialEq + 'static>(std::marker::PhantomData<T>);

#[derive(Clone)]
#[props]
pub struct TabPanelProps<T: Clone + PartialEq + 'static> {
    pub value: T,
    /// Styles the box around the children. It is as wide as its parent unless
    /// this says otherwise.
    pub style: Option<ElementStylePropSchema>,
}

impl<T: Clone + PartialEq + 'static> RsxComponent<TabPanelProps<T>> for TabPanel<T> {
    fn render(props: &TabPanelProps<T>, children: Vec<RsxNode>) -> RsxNode {
        let chosen =
            use_context::<TabsContext<T>>().is_some_and(|tabs| tabs.0.get() == props.value);
        if !chosen {
            return RsxNode::fragment(vec![]);
        }
        let mut style = props.style.clone().unwrap_or_default();
        style.width = style.width.or(Some(Length::percent(100.0)));
        rsx! {
            <Element semantics={Semantics::new(AriaRole::TabPanel)} style={style}>{children}</Element>
        }
    }
}

#[rfgui::ui::component]
impl<T: Clone + PartialEq + 'static> rfgui::ui::RsxTag for TabPanel<T> {
    type Props = __TabPanelPropsInit<T>;
    type StrictProps = TabPanelProps<T>;
    const ACCEPTS_CHILDREN: bool = true;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<TabPanelProps<T>>>::render(&props, children)
    }
}
