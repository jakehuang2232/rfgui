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
struct SelectMenuItem {
    key: usize,
    label: String,
    selected: bool,
    disabled: bool,
    on_select: Rc<dyn Fn()>,
}

impl<DataType, ValueType> RsxComponent<SelectProps<DataType, ValueType>>
    for Select<DataType, ValueType>
where
    DataType: Clone + 'static,
    ValueType: Clone + PartialEq + 'static,
{
    fn render(props: &SelectProps<DataType, ValueType>, _children: Vec<RsxNode>) -> RsxNode {
        let selected_value = props.value.snapshot().get();
        let selected_index =
            resolve_selected_index(&props.data, &selected_value, props.to_value, props.to_label);
        let selected_label = resolve_option_text(&props.data, selected_index, props.to_label);

        let menu_items: Vec<SelectMenuItem> = props
            .data
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let label = (props.to_label)(item, index);
                let value = value_of_item(item, index, props.to_label, props.to_value);
                let disabled = props
                    .to_disabled
                    .map(|resolver| resolver(item, index))
                    .unwrap_or(false);
                let selected = value == selected_value;
                let value_binding = props.value.clone();
                let on_select = Rc::new(move || value_binding.set(value.clone()));

                SelectMenuItem {
                    key: index,
                    label,
                    selected,
                    disabled,
                    on_select,
                }
            })
            .collect();

        rsx! {
            <SelectView
                accessible_name={props.accessible_name.clone()}
                selected_label={selected_label}
                menu_items={menu_items}
            />
        }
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
        children: Vec<rfgui::ui::RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> rfgui::ui::RsxNode {
        <Self as RsxComponent<SelectProps<DataType, ValueType>>>::render(&props, children)
    }
}

fn active_option(items: &[SelectMenuItem], active: Option<usize>) -> Option<usize> {
    active
        .filter(|&i| items.get(i).is_some_and(|item| !item.disabled))
        .or_else(|| {
            items
                .iter()
                .position(|item| item.selected && !item.disabled)
        })
        .or_else(|| items.iter().position(|item| !item.disabled))
}

#[component]
fn SelectView(
    accessible_name: &Option<String>,
    selected_label: &str,
    menu_items: &[SelectMenuItem],
) -> RsxNode {
    const SELECT_TRIGGER_ANCHOR: &str = "__rfgui_select_trigger_anchor";
    let open = use_state(|| false).binding();
    let active = use_state(|| None::<usize>).binding();
    let was_open = use_state(|| false).binding();
    let is_open = open.get();
    let current = active_option(menu_items, active.get());
    let theme = use_theme().0;
    let items: Rc<[SelectMenuItem]> = Rc::from(menu_items);

    let focus = {
        let open = open.clone();
        let active = active.clone();
        FocusHandlerProp::new(move |event| {
            if event.meta.target_id() == event.meta.current_target_id() {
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
            let current = active_option(&items, active.get_committed());
            let mut enabled = items
                .iter()
                .enumerate()
                .filter_map(|(i, row)| (!row.disabled).then_some(i));
            match key {
                Key::Escape if opened => {
                    open.set(false);
                    active.set(None);
                }
                Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End => {
                    let next = match key {
                        Key::Home => enabled.next(),
                        Key::End => enabled.next_back(),
                        _ if !opened => current,
                        Key::ArrowDown => enabled.find(|&i| Some(i) > current),
                        _ => enabled.rfind(|&i| Some(i) < current),
                    };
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
                if let Some(index) = active_option(&items, active.get_committed()) {
                    (items[index].on_select)();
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
        std::rc::Rc::make_mut(root_node)
            .children
            .push(build_menu_node(
                menu_items,
                SELECT_TRIGGER_ANCHOR,
                current,
                open,
                active,
            ));
    }

    root
}

fn build_menu_node(
    menu_items: &[SelectMenuItem],
    anchor_name: &str,
    current: Option<usize>,
    open: Binding<bool>,
    active: Binding<Option<usize>>,
) -> RsxNode {
    let theme = use_theme().0;
    let option_nodes: Vec<RsxNode> = menu_items
        .iter()
        .map(|item| {
            let mouse_down = PointerDownHandlerProp::new(move |event| {
                event.meta.suppress_focus_change();
                event.meta.stop_propagation();
            });
            let highlighted = current == Some(item.key);
            let active = active.clone();
            let open = open.clone();
            let option_disabled = item.disabled;
            let on_select = item.on_select.clone();
            let click = ClickHandlerProp::new(move |event| {
                if option_disabled {
                    return;
                }
                on_select();
                active.set(None);
                open.set(false);
                event.meta.stop_propagation();
            });

            rsx! {
                <Element
                    key={item.key}
                    disabled={option_disabled}
                    semantics={Semantics::new(AriaRole::Option).label(item.label.clone()).selected(item.selected)}
                    active_descendant={highlighted}
                    style={{
                        layout: Layout::flex().row(),
                        width: Length::percent(100.0),
                        padding: theme.component.input.padding,
                        background: if item.disabled {
                            theme.component.select.option_disabled_background.clone()
                        } else if highlighted {
                            theme.component.select.option_hover_background.clone()
                        } else if item.selected {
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
                            color: if item.disabled {
                                theme.component.select.option_disabled_text.clone()
                            } else if item.selected {
                                theme.component.select.option_selected_text.clone()
                            } else {
                                theme.color.background.on.clone()
                            }
                        }}
                    >
                        {item.label.clone()}
                    </Text>
                </Element>
            }
        })
        .collect();

    rsx! {
        <Element semantics={Semantics::new(AriaRole::ListBox)} on_click={|event: &mut rfgui::ui::ClickEvent| event.meta.stop_propagation()}
            style={{
                position: Position::absolute()
                    .anchor(anchor_name)
                    .top(Length::calc(Length::percent(100.0), Operator::subtract, Length::px(1.0)))
                    .left(Length::px(0.0))
                    .collision(Collision::FlipFit, CollisionBoundary::Viewport)
                    .clip(ClipMode::Viewport),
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

fn resolve_option_text<DataType>(
    data: &[DataType],
    selected_index: usize,
    to_label: fn(&DataType, usize) -> String,
) -> String {
    if data.is_empty() {
        return String::new();
    }
    data.get(selected_index)
        .map(|item| to_label(item, selected_index))
        .unwrap_or_else(|| to_label(&data[0], 0))
}

fn resolve_selected_index<DataType, ValueType>(
    data: &[DataType],
    selected_value: &ValueType,
    to_value: Option<fn(&DataType, usize) -> ValueType>,
    to_label: fn(&DataType, usize) -> String,
) -> usize
where
    ValueType: Clone + PartialEq + 'static,
{
    if data.is_empty() {
        return 0;
    }
    data.iter()
        .enumerate()
        .position(|(index, item)| value_of_item(item, index, to_label, to_value) == *selected_value)
        .unwrap_or(0)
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
