use crate::doc::Example;
use crate::rfgui::platform::Key;
use crate::rfgui::style::{Border, Length, Origin, Padding, Position};
use crate::rfgui::ui::{KeyDownEvent, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// How far one press goes, in percent of the field.
const STEP: f32 = 5.0;

#[component]
pub fn Steering() -> RsxNode {
    let (theme, _) = use_theme();
    let place = use_state(|| (50.0_f32, 50.0_f32));
    let last = use_state(|| String::from("No key yet"));
    let focused = use_state(|| false);
    let (gained, lost) = (focused.clone(), focused.clone());
    let (x, y) = place.get();
    let steer = {
        let last = last.clone();
        move |event: &mut KeyDownEvent| {
            let key = event.key.key;
            let again = if event.key.repeat { ", held down" } else { "" };
            last.set(format!("{key:?}{again}"));
            let (dx, dy) = match key {
                Key::ArrowLeft => (-STEP, 0.0),
                Key::ArrowRight => (STEP, 0.0),
                Key::ArrowUp => (0.0, -STEP),
                Key::ArrowDown => (0.0, STEP),
                _ => return,
            };
            place.update(move |(x, y)| {
                *x = (*x + dx).clamp(0.0, 100.0);
                *y = (*y + dy).clamp(0.0, 100.0);
            });
            event.meta.stop_propagation();
            event.meta.prevent_default();
        }
    };
    let edge = if focused.get() {
        &theme.color.primary.base
    } else {
        &theme.color.divider
    };
    rsx! {
        <Example>
            <Element
                focusable
                style={{
                    width: Length::percent(100.0),
                    height: Length::px(180.0),
                    padding: Padding::uniform(theme.spacing.sm),
                    background: theme.color.layer.raised.clone(),
                    border: Border::uniform(Length::px(2.0), edge.as_ref()),
                    border_radius: theme.radius.md,
                }}
                on_focus={move |_| gained.set(true)}
                on_blur={move |_| lost.set(false)}
                on_key_down={steer}
            >
                <Text style={{ color: theme.color.text.secondary.clone() }}>
                    {if focused.get() { "Use the arrow keys" } else { "Click here first" }}
                </Text>
                <Element style={{
                    position: Position::absolute()
                        .left(Length::percent(x))
                        .top(Length::percent(y))
                        .origin(Origin::percent(x, y)),
                    width: Length::px(24.0),
                    height: Length::px(24.0),
                    background: theme.color.primary.base.clone(),
                    border_radius: theme.radius.sm,
                }} />
            </Element>
            <Text>{last.get()}</Text>
        </Example>
    }
}
