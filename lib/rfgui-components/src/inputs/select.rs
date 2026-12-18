use rfgui::ui::{AriaRole, Semantics};
use std::any::Any;
use std::rc::Rc;

use crate::keyboard::control_key;
use crate::material_symbol::ExpandMoreIcon;
use crate::use_theme;
use rfgui::platform::Key;
use rfgui::style::flex;
use rfgui::style::{
    Align, Angle, ClipMode, Collision, CollisionBoundary, Color, ColorLike, CrossSize, Layout,
    Length, Operator, Position, Rotate, ScrollDirection, Transform, Transition, TransitionProperty,
};
use rfgui::ui::{
    Binding, BlurHandlerProp, ClickHandlerProp, FocusHandlerProp, KeyDownHandlerProp,
    KeyboardActivation, PointerDownHandlerProp, RsxComponent, RsxNode, component, props, rsx,
    use_state,
};
use rfgui::view::{Element, Text};

pub struct Select<DataType = (), ValueType = ()>(std::marker::PhantomData<(DataType, ValueType)>)
where
    ValueType: 'static;

#[derive(Clone)]
#[props]
pub struct SelectProps<DataType, ValueType: 'static> {
    /// Accessible name for controls without visible text.
    pub accessible_name: Option<String>,
    pub data: Vec<DataType>,
    pub to_label: fn(&DataType, usize) -> String,
    pub to_value: Option<fn(&DataType, usize) -> ValueType>,
    pub to_disabled: Option<fn(&DataType, usize) -> bool>,
    pub value: Binding<ValueType>,
}

#[derive(Clone)]
struct Options {
    len: usize,
    selected: Option<usize>,
    label: Rc<dyn Fn(usize) -> String>,
    disabled: Rc<dyn Fn(usize) -> bool>,
    select: Rc<dyn Fn(usize)>,
}

impl Options {
    fn active(&self, active: Option<usize>) -> Option<usize> {
        let enabled = |&i: &usize| i < self.len && !(self.disabled)(i);
        active
            .filter(enabled)
            .or_else(|| self.selected.filter(enabled))
            .or_else(|| (0..self.len).find(enabled))
    }
}

// Keep one shared data source. Building a trigger or moving the highlight
// must not create a label, a value and a closure for every menu option.
fn select_view<D: 'static, V: Clone + PartialEq + 'static>(props: SelectProps<D, V>) -> RsxNode {
    let selected_value = props.value.snapshot().get();
    let selected = props.data.iter().enumerate().position(|(i, item)| {
        value_of_item(item, i, props.to_label, props.to_value) == selected_value
    });
    let data = Rc::new(props.data);
    let labels = data.clone();
    let disabled = data.clone();
    let options = Options {
        len: data.len(),
        selected,
        label: Rc::new(move |i| (props.to_label)(&labels[i], i)),
        disabled: Rc::new(move |i| props.to_disabled.is_some_and(|f| f(&disabled[i], i))),
        select: Rc::new(move |i| {
            props
                .value
                .set(value_of_item(&data[i], i, props.to_label, props.to_value))
        }),
    };
    let label = if options.len == 0 {
        String::new()
    } else {
        (options.label)(selected.unwrap_or(0))
    };
    rsx! { <SelectView accessible_name={props.accessible_name} selected_label={label} menu_items={options}/> }
}

impl<DataType, ValueType> RsxComponent<SelectProps<DataType, ValueType>>
    for Select<DataType, ValueType>
where
    DataType: Clone + 'static,
    ValueType: Clone + PartialEq + 'static,
{
    fn render(props: &SelectProps<DataType, ValueType>, _children: Vec<RsxNode>) -> RsxNode {
        select_view(props.clone())
    }
}

#[rfgui::ui::component]
impl<DataType, ValueType> rfgui::ui::RsxTag for Select<DataType, ValueType>
where
    DataType: Clone + 'static,
    ValueType: Clone + PartialEq + 'static,
{
    type Props = __SelectPropsInit<DataType, ValueType>;
    type StrictProps = SelectProps<DataType, ValueType>;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        _children: Vec<rfgui::ui::RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> rfgui::ui::RsxNode {
        select_view(props)
    }
}

#[component]
fn SelectView(
    accessible_name: &Option<String>,
    selected_label: &str,
    menu_items: &Options,
) -> RsxNode {
    const SELECT_TRIGGER_ANCHOR: &str = "__rfgui_select_trigger_anchor";
    let open = use_state(|| false).binding();
    let active = use_state(|| None::<usize>).binding();
    let was_open = use_state(|| false).binding();
    let reveal_serial = use_state(|| 0u64).binding();
    let is_open = open.get();
    let current = is_open.then(|| menu_items.active(active.get())).flatten();
    let theme = use_theme().0;
    let items = menu_items.clone();

    let focus = {
        let open = open.clone();
        let active = active.clone();
        FocusHandlerProp::new(move |event| {
            if event.reason == rfgui::ui::FocusReason::Pointer
                && event.meta.target_id() == event.meta.current_target_id()
            {
                active.set(None);
                open.set(true);
            }
        })
    };
    let blur = {
        let open = open.clone();
        let active = active.clone();
        BlurHandlerProp::new(move |_| {
            active.set(None);
            open.set(false);
        })
    };
    let key_down = {
        let serial = reveal_serial.clone();
        let items = items.clone();
        let open = open.clone();
        let active = active.clone();
        KeyDownHandlerProp::new(move |event| {
            if event.key.key == Key::Tab
                && !event.key.is_composing
                && !event.key.modifiers.intersects(
                    rfgui::ui::Modifiers::CTRL
                        | rfgui::ui::Modifiers::META
                        | rfgui::ui::Modifiers::ALT,
                )
            {
                active.set(None);
                open.set(false);
                return;
            }
            let Some(key) = control_key(event) else {
                return;
            };
            let opened = open.get_committed();
            let current = items.active(active.get_committed());
            let enabled = |&i: &usize| !(items.disabled)(i);
            match key {
                Key::Escape if opened => {
                    open.set(false);
                    active.set(None);
                }
                Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End => {
                    let next = match key {
                        Key::Home => (0..items.len).find(enabled),
                        Key::End => (0..items.len).rfind(enabled),
                        _ if !opened => current,
                        Key::ArrowDown => (current.map_or(0, |i| i + 1)..items.len).find(enabled),
                        _ => (0..current.unwrap_or(0)).rfind(enabled),
                    };
                    serial.update(|n| *n = n.wrapping_add(1));
                    active.set(next.or(current));
                    open.set(true);
                }
                _ => return,
            }
            event.meta.mark_handled();
            event.meta.stop_propagation();
        })
    };
    let pointer_down = {
        let open = open.clone();
        let was_open = was_open.clone();
        PointerDownHandlerProp::new(move |_| was_open.set(open.get_committed()))
    };
    let trigger_click = {
        let open = open.clone();
        let active = active.clone();
        ClickHandlerProp::new(move |event| {
            // Pointer-down may already have opened the menu by focusing its trigger.
            let activation = event.is_activation();
            let close = if activation {
                open.get_committed()
            } else {
                was_open.get_committed()
            };
            if activation && close {
                if let Some(index) = items.active(active.get_committed()) {
                    (items.select)(index);
                }
            }
            active.set(None);
            open.set(!close);
            event.meta.stop_propagation();
        })
    };

    let mut root = rsx! {
        <Element focusable keyboard_activation={KeyboardActivation::Button}
            semantics={Semantics { label: accessible_name.clone(), ..Semantics::new(AriaRole::ComboBox).value(selected_label).expanded(is_open) }}
            style={{
                max_width: Length::percent(100.0),
                font_size: theme.typography.size.sm,
            }}
            on_pointer_down={pointer_down}
            on_click={trigger_click}
            on_focus={focus}
            on_blur={blur}
            on_key_down={key_down}
        >
            <Element
                style={{
                    color: theme.color.background.on.clone(),
                    max_width: Length::percent(100.0),
                    layout: Layout::flex()
                        .row()
                        .align(Align::Center),
                    border_radius: theme.component.input.radius,
                    border: theme.component.input.border.clone(),
                    background: theme.color.background.base.clone(),
                    padding: theme.component.input.padding,
                    hover: {
                        background: theme.component.select.trigger_hover_background.clone(),
                    }
                }}
                anchor={SELECT_TRIGGER_ANCHOR}
            >
                <Element style={{
                    flex: flex().grow(1.0),
                    width: Length::calc(Length::percent(100.0), Operator::subtract, Length::px(24.0)),
                }}>
                    {selected_label}
                </Element>
                <Element style={{
                    flex: flex().grow(0.0).shrink(0.0),
                    color: theme.color.text.secondary.clone(),
                    transition: [
                        Transition::new(
                            TransitionProperty::Transform,
                            theme.motion.duration.normal,
                        )
                        .ease_in_out(),
                    ],
                    transform: if is_open {
                        Transform::new([Rotate::z(Angle::deg(0.0))])
                    } else {
                        Transform::new([Rotate::z(Angle::deg(270.0))])
                    },
                }}>
                    <ExpandMoreIcon style={{
                        font_size: theme.typography.size.md,
                        color: theme.color.text.secondary.clone(),
                    }} />
                </Element>
            </Element>
        </Element>
    };

    if is_open && let RsxNode::Element(root_node) = &mut root {
        std::rc::Rc::make_mut(root_node).children.push(
            rsx! {<SelectMenu menu_items={menu_items.clone()} anchor_name={SELECT_TRIGGER_ANCHOR}
            current={current} serial={reveal_serial.get()} open={open} active={active}/>},
        );
    }

    root
}

#[component]
fn SelectMenu(
    menu_items: &Options,
    anchor_name: &str,
    current: &Option<usize>,
    serial: u64,
    open: &Binding<bool>,
    active: &Binding<Option<usize>>,
) -> RsxNode {
    let theme = use_theme().0;
    let count = menu_items.len;
    // Plan from the guaranteed minimum. A jump to the end must mount
    // enough rows immediately, even before the font has been measured.
    const MIN_ROW: f32 = 18.;
    const MENU_HEIGHT: f32 = 336.;
    let (indices, window) = rfgui::ui::use_measured_rows(
        count,
        MIN_ROW,
        MENU_HEIGHT,
        2,
        0,
        current.map(|i| (i, serial)),
    );
    let option_nodes: Vec<RsxNode> = indices
        .map(|index| {
            let selected = menu_items.selected == Some(index);
            let label = (menu_items.label)(index);
            let mouse_down = PointerDownHandlerProp::new(move |event| {
                event.meta.suppress_focus_change();
                event.meta.stop_propagation();
            });
            let highlighted = *current == Some(index);
            let active = active.clone();
            let open = open.clone();
            let option_disabled = (menu_items.disabled)(index);
            let on_select = menu_items.select.clone();
            let click = ClickHandlerProp::new(move |event| {
                if option_disabled {
                    return;
                }
                on_select(index);
                active.set(None);
                open.set(false);
                event.meta.stop_propagation();
            });

            rsx! {
                <Element
                    key={index}
                    disabled={option_disabled}
                    semantics={Semantics::new(AriaRole::Option).item(index,count).label(label.clone()).selected(selected)}
                    active_descendant={highlighted}
                    style={{
                        layout: Layout::flex().row(),
                        min_height: Length::px(MIN_ROW),
                        width: Length::percent(100.0),
                        padding: theme.component.input.padding,
                        background: if option_disabled {
                            theme.component.select.option_disabled_background.clone()
                        } else if highlighted {
                            theme.component.select.option_hover_background.clone()
                        } else if selected {
                            theme.component.select.option_selected_background.clone()
                        } else {
                            Box::new(Color::transparent()) as Box<dyn ColorLike>
                        },
                        hover: {
                            background: theme.component.select.option_hover_background.clone(),
                        }
                    }}
                    on_pointer_down={mouse_down}
                    on_click={click}
                >
                    <Text
                        style={{
                            color: if option_disabled {
                                theme.component.select.option_disabled_text.clone()
                            } else if selected {
                                theme.component.select.option_selected_text.clone()
                            } else {
                                theme.color.background.on.clone()
                            }
                        }}
                    >
                        {label.clone()}
                    </Text>
                </Element>
            }
        })
        .collect();

    rsx! {
        <Element scroll_window={window} semantics={Semantics::new(AriaRole::ListBox).collection(count)} on_click={|event: &mut rfgui::ui::ClickEvent| event.meta.stop_propagation()}
            style={{
                position: Position::absolute()
                    .anchor(anchor_name)
                    .top(Length::calc(Length::percent(100.0), Operator::subtract, Length::px(1.0)))
                    .left(Length::px(0.0))
                    .collision(Collision::FlipFit, CollisionBoundary::Viewport)
                    .clip(ClipMode::Viewport),
                height: (count as f32 * MIN_ROW > MENU_HEIGHT).then_some(Length::px(MENU_HEIGHT)),
                max_height: Length::vh(50.0),
                width: Length::percent(100.0),
                layout: Layout::flow()
                    .column()
                    .no_wrap()
                    .cross_size(CrossSize::Stretch),
                border_radius: theme.component.input.radius,
                border: theme.component.input.border.clone(),
                background: theme.color.background.base.clone(),
                scroll_direction: ScrollDirection::Vertical,
            }}
        >
            {option_nodes}
        </Element>
    }
}

fn value_of_item<DataType, ValueType>(
    item: &DataType,
    index: usize,
    to_label: fn(&DataType, usize) -> String,
    to_value: Option<fn(&DataType, usize) -> ValueType>,
) -> ValueType
where
    ValueType: Clone + 'static,
{
    if let Some(to_value) = to_value {
        return to_value(item, index);
    }
    let label = to_label(item, index);
    let erased: Rc<dyn Any> = Rc::new(label);
    if let Ok(v) = Rc::downcast::<ValueType>(erased) {
        return (*v).clone();
    }
    panic!("Select prop `to_value` is required when ValueType is not String");
}
