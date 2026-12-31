use super::MenuLook;
use super::control::{Control, Opened, is_usable, item_count};
use crate::style::{
    Align, Anchor, Angle, Border, ClipMode, Collision, CollisionBoundary, Color, CrossSize,
    JustifyContent, Layout, Length, Padding, Position, Rotate, ScrollDirection, TextWrap,
    Transform, Translate, flex,
};
use crate::ui::{
    AriaRole, ClickEvent, ContextMenuEvent, Menu, MenuEntry, PointerButton, RsxNode, Semantics,
    component, on_click, on_key_down, on_pointer_down, on_pointer_enter, on_pointer_leave, rsx,
    use_viewport,
};
use crate::view::{Element, Text};

/// Space around the entries, so that a menu does not open with the pointer on
/// one of them.
const INSET: f32 = 4.;

/// Where a list shows, next to the element it is in.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Side {
    Below,
    Right,
}

/// Two sides of a box, turned into a check mark or an arrow. A font may have
/// neither. `up` puts the visible part in the middle.
pub(crate) fn corner((width, height): (f32, f32), angle: f32, up: f32, color: Color) -> RsxNode {
    let line = Border::uniform(Length::px(0.), &color)
        .right_width(Length::px(1.5))
        .bottom_width(Length::px(1.5));
    rsx! {
        <Element style={{
            width: Length::px(width),
            height: Length::px(height),
            border: line,
            transform: Transform::new([
                Translate::xy(Length::px(0.), Length::px(-up)),
                Rotate::z(Angle::deg(angle)),
            ]),
        }}/>
    }
}

/// The entries of one level, and of the submenus open in it. `first` is how
/// many items of the whole menu come before.
#[component]
pub(super) fn MenuList(
    menu: &Menu,
    first: usize,
    level: usize,
    side: Side,
    control: &Control,
    opened: &Opened,
    look: &MenuLook,
) -> RsxNode {
    let keys = use_viewport().default_shortcut();
    let current = opened.path.get(level).copied().flatten();
    let entries = menu.entries();
    let marks = entries
        .iter()
        .any(|entry| matches!(entry, MenuEntry::Item(item) if item.is_checked().is_some()));
    let count = (entries.iter())
        .filter(|entry| !matches!(entry, MenuEntry::Separator))
        .count();
    let (mut index, mut place) = (first, 0);
    let rows: Vec<RsxNode> = entries
        .iter()
        .enumerate()
        .flat_map(|(i, entry)| {
            let item_at = index;
            index += item_count(entry);
            let (label, shortcut, checked, submenu) = match entry {
                MenuEntry::Item(item) => {
                    let shortcut = item.shown_shortcut(&keys).map(|keys_of| keys_of.label(&keys));
                    (item.label(), shortcut, item.is_checked(), None)
                }
                MenuEntry::Submenu { label, menu } => (&**label, None, None, Some(menu)),
                _ => {
                    let line = look.border;
                    // The list gives a width to its own children only.
                    let space = |key: &str| {
                        rsx! { <Element key={format!("{key}-{i}")} style={{ height: Length::px(INSET) }}/> }
                    };
                    return vec![
                        space("above"),
                        rsx! { <Element key={i} style={{ height: Length::px(1.), background: line }}/> },
                        space("below"),
                    ];
                }
            };
            place += 1;
            let enabled = is_usable(entry, &opened.idle);
            let highlighted = current == Some(i) && enabled;
            let open = submenu.filter(|_| highlighted && opened.path.len() > level + 1);
            let mut semantics = Semantics::new(AriaRole::MenuItem)
                .item(place - 1, count)
                .label(label);
            semantics.checked = checked;
            semantics.expanded = submenu.map(|_| open.is_some());
            let color = if enabled { look.text } else { look.disabled_text };
            let is_open = open.is_some();
            let click = on_click({
                let (control, entry) = (control.clone(), entry.clone());
                move |event| {
                    event.meta.stop_propagation();
                    match &entry {
                        _ if !enabled => {}
                        MenuEntry::Item(item) => {
                            control.pick(&mut event.meta.viewport(), item_at, item);
                        }
                        _ if is_open && event.is_activation() => {
                            control.highlight(level, Some(i));
                        }
                        _ => control.open_submenu(level, i),
                    }
                }
            });
            let enter = on_pointer_enter({
                let (control, submenu) = (control.clone(), submenu.is_some() && enabled);
                move |_| control.hover(level, i, submenu)
            });
            let leave = on_pointer_leave({
                let control = control.clone();
                move |_| control.leave(level, i)
            });
            let end_color = match enabled {
                true => look.secondary_text,
                false => look.disabled_text,
            };
            // The row learns its full width too late to push the end to the
            // edge, so one keeps the space and one shows there.
            let end = |color| match &shortcut {
                Some(shortcut) => {
                    let quiet = Semantics::new(AriaRole::Presentation);
                    Some(rsx! { <Text semantics={quiet}>{shortcut.clone()}</Text> })
                }
                None => submenu.map(|_| {
                    rsx! {
                        <Element style={{
                            layout: Layout::flex().row().align(Align::Center),
                            width: Length::px(6.),
                            height: Length::percent(100.),
                        }}>{corner((6., 6.), -45., 0., color)}</Element>
                    }
                }),
            };
            vec![rsx! {
                <Element
                    key={i}
                    disabled={!enabled}
                    semantics={semantics}
                    active_descendant={highlighted}
                    on_click={click}
                    on_pointer_enter={enter}
                    on_pointer_leave={leave}
                    style={{
                        layout: Layout::flex().row().align(Align::Center),
                        gap: Length::px(8.),
                        padding: Padding::new().y(Length::px(INSET)).x(Length::px(8.)),
                        border_radius: look.item_radius,
                        text_wrap: TextWrap::NoWrap,
                        color: color,
                        background: if highlighted {
                            look.highlight
                        } else {
                            Color::transparent()
                        },
                    }}
                >
                    {marks.then(|| rsx! {
                        <Element style={{
                            layout: Layout::flex()
                                .justify_content(JustifyContent::Center)
                                .align(Align::Center),
                            width: Length::px(16.),
                            height: Length::px(16.),
                            flex: flex().shrink(0.),
                        }}>
                            {(checked == Some(true)).then(|| corner((5., 10.), 45., 2., color))}
                        </Element>
                    })}
                    <Element style={{ flex: flex().grow(1.).shrink(0.) }}>
                        <Text>{label.to_string()}</Text>
                    </Element>
                    {end(Color::transparent()).map(|end| rsx! {
                        <Element style={{
                            flex: flex().shrink(0.),
                            padding: Padding::new().left(Length::px(16.)),
                            color: Color::transparent(),
                        }}>{end}</Element>
                    })}
                    {end(end_color).map(|end| rsx! {
                        <Element style={{
                            position: Position::absolute()
                                .right(Length::px(0.))
                                .top(Length::px(0.))
                                .bottom(Length::px(0.)),
                            color: end_color,
                        }}>{end}</Element>
                    })}
                    {open.map(|menu| rsx! {
                        <MenuList
                            menu={menu.clone()} first={item_at} level={level + 1} side={Side::Right}
                            control={control.clone()} opened={opened.clone()} look={look.clone()}
                        />
                    })}
                </Element>
            }]
        })
        .collect();

    let position = Position::absolute()
        .anchor(Anchor::Parent)
        .collision(Collision::FlipFit, CollisionBoundary::Viewport)
        .clip(ClipMode::Viewport);
    let position = match side {
        Side::Below => position.top(Length::percent(100.)).left(Length::px(0.)),
        Side::Right => position.left(Length::percent(100.)).top(Length::px(-INSET)),
    };
    let down = on_pointer_down({
        let control = control.clone();
        move |event| {
            if event.pointer.button == Some(PointerButton::Left) {
                event.meta.mark_handled();
            }
            control.press_inside(&mut event.meta);
        }
    });
    // A context menu gets the keys itself, a menu bar for its menus.
    let root = level == 0;
    let keys = on_key_down({
        let (control, menu) = (control.clone(), menu.clone());
        move |event| {
            if root {
                control.key_down(event, &menu);
            }
        }
    });
    rsx! {
        <Element
            node_ref={root.then(|| control.keys.clone())}
            on_key_down={keys}
            semantics={Semantics::new(AriaRole::Menu).collection(count)}
            on_pointer_down={down}
            on_click={|event: &mut ClickEvent| event.meta.stop_propagation()}
            on_context_menu={|event: &mut ContextMenuEvent| {
                event.meta.mark_handled();
                event.meta.stop_propagation();
            }}
            style={{
                position: position,
                max_height: Length::vh(100.),
                padding: Padding::uniform(Length::px(INSET)),
                layout: Layout::flow().column().no_wrap().cross_size(CrossSize::Stretch),
                font_size: look.font_size,
                border_radius: look.radius,
                border: Border::uniform(Length::px(1.), &look.border),
                background: look.background,
                box_shadow: vec![look.shadow],
                scroll_direction: ScrollDirection::Vertical,
            }}
        >
            {rows}
        </Element>
    }
}
