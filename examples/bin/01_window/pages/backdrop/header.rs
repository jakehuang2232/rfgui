use crate::doc::Example;
use crate::rfgui::style::{
    Align, Backdrop, Border, Color, Layout, Length, Padding, Position, ScrollDirection,
};
use crate::rfgui::ui::{RsxNode, component, rsx};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const PLACES: [(&str, &str); 9] = [
    ("Coral reef", "#ff6b6b"),
    ("Sunflower field", "#ffd166"),
    ("Pine forest", "#2a9d8f"),
    ("Deep sea", "#1d5fd1"),
    ("Lavender hill", "#9d7bea"),
    ("Autumn park", "#e76f51"),
    ("Ice cave", "#7fd8f7"),
    ("Tea garden", "#6ab04c"),
    ("Night market", "#e84393"),
];
const BAR_HEIGHT: f32 = 44.0;

#[component]
pub fn Header() -> RsxNode {
    let (theme, _) = use_theme();
    let places = PLACES.map(|(name, color)| {
        rsx! {
            <Element key={name} style={{
                width: Length::percent(100.0),
                height: Length::px(64.0),
                padding: Padding::uniform(theme.spacing.md),
                background: Color::hex(color),
                border_radius: theme.radius.md,
                color: Color::hex("#101820"),
            }}>
                <Text style={{ font_weight: theme.typography.weight.medium }}>{name}</Text>
            </Element>
        }
    });
    rsx! {
        <Example>
            <Element style={{ width: Length::px(360.0), height: Length::px(300.0) }}>
                <Element style={{
                    width: Length::percent(100.0),
                    height: Length::percent(100.0),
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.sm,
                    // None above and below, where it would cut off the list.
                    padding: Padding::uniform(Length::Zero).x(theme.spacing.sm),
                    background: theme.color.layer.raised.clone(),
                    border_radius: theme.radius.md,
                    scroll_direction: ScrollDirection::Vertical,
                }}>
                    // The first place starts below the bar.
                    <Element style={{ height: Length::px(BAR_HEIGHT + 16.0) }} />
                    {places.to_vec()}
                </Element>
                <Element style={{
                    position: Position::absolute()
                        .left(Length::px(16.0))
                        .right(Length::px(16.0))
                        .top(Length::px(12.0)),
                    height: Length::px(BAR_HEIGHT),
                    layout: Layout::flex().row().align(Align::Center),
                    padding: Padding::uniform(Length::Zero).x(theme.spacing.md),
                    border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                    border_radius: theme.radius.md,
                    background: Color::rgba(255, 255, 255, 90),
                    color: Color::hex("#101820"),
                    backdrop: [
                        Backdrop::blur(Length::px(20.0)),
                        Backdrop::saturate(1.6),
                    ],
                    // The wheel goes to the list.
                    ignore_pointer: true,
                }}>
                    <Text style={{ font_weight: theme.typography.weight.bold }}>Places to go</Text>
                </Element>
            </Element>
        </Example>
    }
}
