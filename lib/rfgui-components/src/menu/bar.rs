use super::control::{first_usable, is_usable, item_count, use_control};
use super::list::{MenuList, Side};
use crate::use_theme;
use rfgui::platform::Key;
use rfgui::style::{Align, Color, ColorLike, Layout, Length, Padding, TextWrap};
use rfgui::ui::{
    AriaRole, MenuEntry, PointerButton, RsxNode, Semantics, component, on_click, on_key_down,
    on_pointer_down, on_pointer_enter, rsx, use_platform, use_viewport,
};
use rfgui::view::{Element, ElementStylePropSchema, Text};

/// The menu bar of the app, see [`App::menu_bar`](rfgui::app::App::menu_bar).
/// Shows nothing where the system draws it, as macOS does, so it can always be
/// there, for example in a [`TitleBar`](crate::TitleBar).
///
/// Alt or F10 moves the keyboard here, the arrows choose and Escape leaves.
#[component]
pub fn MenuBar(style: &Option<ElementStylePropSchema>) -> RsxNode {
    let control = use_control(true);
    let theme = use_theme().0;
    let menu = use_viewport().menu_bar();
    if use_platform().shows_menu_bar || menu.is_empty() {
        return RsxNode::fragment(vec![]);
    }
    let opened = control.opened.get();
    let entries = menu.entries();
    let mut first = 0;
    let titles: Vec<RsxNode> = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let item_at = first;
            first += item_count(entry);
            let (label, submenu) = match entry {
                MenuEntry::Item(item) => (item.label(), None),
                MenuEntry::Submenu { label, menu } => (&**label, Some(menu)),
                _ => return RsxNode::fragment(vec![]),
            };
            let idle = opened.as_ref().map(|opened| opened.idle.clone());
            let enabled = is_usable(entry, idle.as_deref().map_or(&[], |idle| idle));
            let highlighted =
                (opened.as_ref()).is_some_and(|opened| opened.path.first() == Some(&Some(i)));
            let open = (opened.as_ref())
                .filter(|opened| highlighted && opened.path.len() > 1)
                .and_then(|opened| Some((submenu?, opened)));
            let mut semantics = Semantics::new(AriaRole::MenuItem)
                .item(i, entries.len())
                .label(label);
            semantics.expanded = submenu.map(|_| open.is_some());
            let was_open = open.is_some();
            // Menus open with the press, items are picked with the click.
            let down = on_pointer_down({
                let (control, submenu) = (control.clone(), submenu.is_some());
                move |event| {
                    if event.pointer.button == Some(PointerButton::Left) && submenu && enabled {
                        if was_open {
                            control.close();
                        } else {
                            control.open(&event.meta, vec![Some(i), None]);
                        }
                    }
                    control.press_inside(&mut event.meta);
                }
            });
            let click = on_click({
                let (control, entry) = (control.clone(), entry.clone());
                move |event| {
                    event.meta.stop_propagation();
                    match &entry {
                        MenuEntry::Item(item) => {
                            control.pick(&mut event.meta.viewport(), item_at, item);
                        }
                        _ if event.is_activation() => {
                            control.open(&event.meta, vec![Some(i), None]);
                        }
                        _ => {}
                    }
                }
            });
            let enter = on_pointer_enter({
                let (control, submenu) = (control.clone(), submenu.is_some());
                move |_| {
                    // Another title takes over at once, unlike in a list.
                    let open = control.opened.get_committed();
                    let path = open.map(|opened| opened.path).unwrap_or_default();
                    if enabled && !path.is_empty() && path[0] != Some(i) {
                        let mut next = vec![Some(i)];
                        next.extend((submenu && path.len() > 1).then_some(None));
                        control.set_path(next);
                    }
                }
            });
            rsx! {
                <Element
                    key={i}
                    disabled={!enabled}
                    semantics={semantics}
                    active_descendant={highlighted}
                    on_pointer_down={down}
                    on_click={click}
                    on_pointer_enter={enter}
                    style={{
                        padding: Padding::new().y(Length::px(4.)).x(Length::px(8.)),
                        border_radius: theme.radius.sm,
                        text_wrap: TextWrap::NoWrap,
                        color: if enabled {
                            theme.color.text.primary.clone()
                        } else {
                            theme.color.text.disabled.clone()
                        },
                        background: if highlighted {
                            theme.component.select.option_hover_background.clone()
                        } else {
                            Box::new(Color::transparent()) as Box<dyn ColorLike>
                        },
                        hover: {
                            background: theme.component.select.option_hover_background.clone(),
                        },
                    }}
                >
                    <Text>{label.to_string()}</Text>
                    {open.map(|(menu, opened)| rsx! {
                        <MenuList
                            menu={menu.clone()} first={item_at} level={1usize} side={Side::Below}
                            control={control.clone()} opened={opened.clone()}
                        />
                    })}
                </Element>
            }
        })
        .collect();
    let keys = on_key_down({
        let (control, menu) = (control.clone(), menu.clone());
        move |event| {
            if control.opened.get_committed().is_some() {
                control.key_down(event, &menu);
            } else if matches!(event.key.key, Key::AltLeft | Key::F10) {
                control.open(&event.meta, vec![first_usable(&menu, &[None], &[])]);
                event.meta.mark_handled();
                event.meta.stop_propagation();
            }
        }
    });
    rsx! {
        <Element style={style.clone()}>
            <Element
                node_ref={control.keys.clone()}
                semantics={Semantics::new(AriaRole::MenuBar).collection(entries.len())}
                on_key_down={keys}
                style={{
                    layout: Layout::flex().row().align(Align::Center),
                    font_size: theme.typography.size.sm,
                }}
            >
                {titles}
            </Element>
        </Element>
    }
}
