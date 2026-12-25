use crate::doc::{Amount, Choice, Example, Settings, pick};
use crate::rfgui::style::{
    Align, Border, JustifyContent, Layout, Length, Operator, Origin, Padding, Position,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const PLACES: [&str; 4] = ["below", "below, centered", "right", "top right corner"];

/// A label placed against a box in several ways.
#[component]
pub fn Anchored() -> RsxNode {
    let (theme, _) = use_theme();
    let place = use_state(|| 0_usize);
    let distance = use_state(|| 8.0_f64);
    let apart = Length::px(distance.get().round() as f32);
    let beyond = Length::calc(Length::percent(100.0), Operator::plus, apart);
    let at = Position::absolute().anchor("page-anchor");
    let (position, values) = match place.get() {
        0 => (
            at.top(beyond).left(Length::Zero),
            "top: 100% + distance, left: 0",
        ),
        1 => (
            at.top(beyond)
                .left(Length::percent(50.0))
                .origin(Origin::top_center()),
            "top: 100% + distance, left: 50%, origin: top_center",
        ),
        2 => (
            at.top(Length::percent(50.0))
                .left(beyond)
                .origin(Origin::center_left()),
            "top: 50%, left: 100% + distance, origin: center_left",
        ),
        _ => (
            at.top(Length::Zero)
                .left(Length::percent(100.0))
                .origin(Origin::center()),
            "top: 0, left: 100%, origin: center",
        ),
    };
    rsx! {
        <Example>
            <Settings>
                <Choice property="place" options={PLACES.to_vec()} selected={place.get()} on_pick={pick(&place)} />
                <Amount property="distance" unit=" px" min={0.0} max={32.0} binding={distance.binding()} />
            </Settings>
            <Text style={{ color: theme.color.text.secondary.clone() }}>{values}</Text>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(200.0),
                layout: Layout::flex()
                    .row()
                    .justify_content(JustifyContent::Center)
                    .align(Align::Center),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                <Element
                    anchor="page-anchor"
                    style={{
                        width: Length::px(180.0),
                        height: Length::px(64.0),
                        padding: Padding::uniform(theme.spacing.md),
                        background: theme.color.primary.base.clone(),
                        color: theme.color.primary.on.clone(),
                        border_radius: theme.radius.sm,
                    }}
                >
                    <Text>The anchor</Text>
                </Element>
                <Element style={{
                    position: position,
                    padding: Padding::uniform(theme.spacing.sm),
                    background: theme.color.layer.inverse.clone(),
                    color: theme.color.layer.on_inverse.clone(),
                    border_radius: theme.radius.sm,
                }}>
                    <Text>Label</Text>
                </Element>
            </Element>
        </Example>
    }
}
