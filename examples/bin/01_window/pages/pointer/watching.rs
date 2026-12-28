use crate::doc::{Example, use_narrow_window};
use crate::rfgui::style::{Align, Border, Cursor, JustifyContent, Layout, Length};
use crate::rfgui::ui::{
    ClickEvent, ContextMenuEvent, PointerDownEvent, PointerMoveEvent, PointerUpEvent, RsxNode,
    component, rsx, use_state,
};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// An area to try the events in, and the last one of each kind.
#[component]
pub fn Watching() -> RsxNode {
    let (theme, _) = use_theme();
    let is_narrow = use_narrow_window();
    let inside = use_state(|| false);
    let at = use_state(|| None::<(i32, i32)>);
    let pressed = use_state(|| String::from("not yet"));
    let clicked = use_state(|| String::from("not yet"));
    let menu = use_state(|| String::from("not yet"));

    let (enter, leave, position) = (inside.clone(), inside.clone(), at.clone());
    let (down, up) = (pressed.clone(), pressed.clone());
    let (click, context) = (clicked.clone(), menu.clone());

    let whether = if inside.get() { "inside" } else { "outside" };
    let place = at
        .get()
        .map_or(String::from("not yet"), |(x, y)| format!("{x}, {y}"));
    let lines = [
        ("on_pointer_enter, on_pointer_leave", whether.to_string()),
        ("on_pointer_move", place),
        ("on_pointer_down, on_pointer_up", pressed.get()),
        ("on_click", clicked.get()),
        ("on_context_menu", menu.get()),
    ]
    .into_iter()
    .map(|(name, value)| {
        rsx! {
            <Element key={name} style={{ layout: Layout::flow().row().no_wrap(), gap: theme.spacing.md }}>
                <Element style={{
                    width: Length::px(if is_narrow { 170.0 } else { 270.0 }),
                    color: theme.color.text.secondary.clone(),
                }}>
                    <Text>{name}</Text>
                </Element>
                <Text>{value}</Text>
            </Element>
        }
    })
    .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Element
                style={{
                    width: Length::percent(100.0),
                    height: Length::px(140.0),
                    layout: Layout::flex()
                        .row()
                        .justify_content(JustifyContent::Center)
                        .align(Align::Center),
                    background: theme.color.layer.raised.clone(),
                    border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                    border_radius: theme.radius.md,
                    cursor: Cursor::Crosshair,
                }}
                on_pointer_enter={move |_| enter.set(true)}
                on_pointer_leave={move |_| leave.set(false)}
                on_pointer_move={move |event: &mut PointerMoveEvent| {
                    let pointer = &event.pointer;
                    position.set(Some((pointer.local_x as i32, pointer.local_y as i32)));
                }}
                on_pointer_down={move |event: &mut PointerDownEvent| {
                    let button = event.pointer.button;
                    down.set(button.map_or(String::new(), |button| format!("{button:?} is down")));
                }}
                on_pointer_up={move |event: &mut PointerUpEvent| {
                    let button = event.pointer.button;
                    up.set(button.map_or(String::new(), |button| format!("{button:?} is up again")));
                }}
                on_click={move |event: &mut ClickEvent| {
                    click.set(format!("click_count is {}", event.click_count));
                }}
                on_context_menu={move |event: &mut ContextMenuEvent| {
                    let pointer = &event.pointer;
                    context.set(format!("at {:.0}, {:.0}", pointer.local_x, pointer.local_y));
                }}
            >
                <Text style={{ color: theme.color.text.secondary.clone() }}>Use your pointer here</Text>
            </Element>
            <Element style={{ layout: Layout::flow().column(), gap: theme.spacing.xs }}>
                {lines}
            </Element>
        </Example>
    }
}
