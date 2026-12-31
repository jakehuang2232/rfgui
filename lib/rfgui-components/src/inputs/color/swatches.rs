//! Colors to choose from.
use super::area_picture::checkerboard;
use super::edit::{ColorHandler, Edit};
use super::entry::outline;
use super::fields::hex;
use crate::keyboard::move_group;
use crate::material_symbol::AddIcon;
use crate::use_theme;
use rfgui::style::{Align, Border, BorderRadius, Color, JustifyContent, Layout, Length, Position};
use rfgui::ui::{
    AriaRole, KeyboardActivation, RovingFocus, RsxNode, Semantics, component, on_click,
    on_key_down, rsx,
};
use rfgui::view::Element;

const SIZE: f32 = 22.0;

/// `color` over squares that show how much it lets through. Fills its parent.
pub(super) fn sample(color: Color, radius: BorderRadius) -> RsxNode {
    let under = (color.to_rgba_u8()[3] < 255).then(checkerboard);
    rsx! {
        <Element style={{
            position: Position::absolute().left(Length::Zero).top(Length::Zero),
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            border_radius: radius,
        }}>
            {under}
            <Element style={{
                position: Position::absolute().left(Length::Zero).top(Length::Zero),
                width: Length::percent(100.0),
                height: Length::percent(100.0),
                border_radius: radius,
                background: color,
            }} />
        </Element>
    }
}

/// How a color is read out.
pub(super) fn spoken(color: Color) -> String {
    match color.to_rgba_u8()[3] {
        255 => hex(color),
        alpha => format!("{} {}%", hex(color), (f32::from(alpha) / 2.55).round()),
    }
}

#[component]
pub(super) fn Swatches(
    edit: &Edit,
    colors: &[Color],
    alpha: bool,
    on_add: &Option<ColorHandler>,
) -> RsxNode {
    let theme = use_theme().0;
    let disabled = edit.disabled;
    let radius = BorderRadius::uniform(Length::px(4.0));
    let swatches: Vec<_> = (colors.iter().copied().enumerate())
        .map(|(index, color)| {
            // Without a way to change the alpha, it stays.
            let color = if alpha { color } else { color.with_alpha(edit.alpha()) };
            let chosen = color == edit.color;
            let edit = edit.clone();
            let choose = on_click(move |_| {
                edit.set(color);
                edit.end();
            });
            let border = if chosen {
                Border::uniform(Length::px(2.0), theme.color.primary.base.as_ref())
            } else {
                outline()
            };
            rsx! {
                <Element key={index} focusable disabled={disabled}
                    keyboard_activation={KeyboardActivation::Button}
                    roving={if chosen { RovingFocus::Preferred } else { RovingFocus::Item }}
                    semantics={Semantics::new(AriaRole::Button).label(spoken(color)).selected(chosen)}
                    on_click={choose}
                    style={{
                        width: Length::px(SIZE),
                        height: Length::px(SIZE),
                        border: border,
                        border_radius: radius,
                    }}
                >{sample(color, BorderRadius::uniform(Length::px(2.0)))}</Element>
            }
        })
        .collect();
    let add = on_add.clone().map(|on_add| {
        let color = edit.color;
        rsx! {
            <Element focusable disabled={disabled}
                keyboard_activation={KeyboardActivation::Button}
                roving={RovingFocus::Item}
                semantics={Semantics::new(AriaRole::Button).label("Add this color")}
                on_click={on_click(move |_| on_add(color))}
                style={{
                    width: Length::px(SIZE),
                    height: Length::px(SIZE),
                    layout: Layout::flex().row().align(Align::Center).justify_content(JustifyContent::Center),
                    border: outline(),
                    border_radius: radius,
                    hover: { background: theme.color.state.hover.clone() },
                }}
            >
                <AddIcon style={{
                    font_size: theme.typography.size.sm,
                    color: theme.color.text.secondary.clone(),
                }} />
            </Element>
        }
    });
    rsx! {
        <Element roving={RovingFocus::Group}
            semantics={Semantics::new(AriaRole::Group).label("Swatches")}
            on_key_down={on_key_down(|event| { move_group(event, false, true); })}
            style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap(),
                gap: Length::px(6.0),
            }}
        >
            {swatches}
            {add}
        </Element>
    }
}
