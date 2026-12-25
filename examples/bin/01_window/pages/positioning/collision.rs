use crate::doc::{Amount, Choice, Example, Settings, pick};
use crate::rfgui::style::{
    Border, Collision, CollisionBoundary, Length, Operator, Origin, Padding, Position,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const COLLISIONS: [(&str, Collision); 4] = [
    ("None", Collision::None),
    ("Flip", Collision::Flip),
    ("Fit", Collision::Fit),
    ("FlipFit", Collision::FlipFit),
];

/// A menu that opens below and to the right of a box that can be moved to
/// the edges.
#[component]
pub fn Colliding() -> RsxNode {
    let (theme, _) = use_theme();
    let collision = use_state(|| 0_usize);
    let across = use_state(|| 90.0_f64);
    let down = use_state(|| 20.0_f64);
    let (x, y) = (across.get() as f32, down.get() as f32);
    rsx! {
        <Example>
            <Settings>
                <Choice property="collision" options={COLLISIONS.map(|it| it.0).to_vec()} selected={collision.get()} on_pick={pick(&collision)} />
                <Amount property="anchor, across" unit="%" min={0.0} max={100.0} binding={across.binding()} />
                <Amount property="anchor, down" unit="%" min={0.0} max={100.0} binding={down.binding()} />
            </Settings>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(260.0),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                <Element
                    anchor="menu-anchor"
                    style={{
                        position: Position::absolute()
                            .left(Length::percent(x))
                            .top(Length::percent(y))
                            .origin(Origin::percent(x, y)),
                        padding: Padding::uniform(theme.spacing.sm),
                        background: theme.color.primary.base.clone(),
                        color: theme.color.primary.on.clone(),
                        border_radius: theme.radius.sm,
                    }}
                >
                    <Text>Anchor</Text>
                </Element>
                <Element style={{
                    position: Position::absolute()
                        .anchor("menu-anchor")
                        .left(Length::Zero)
                        .top(Length::calc(Length::percent(100.0), Operator::plus, Length::px(4.0)))
                        .collision(COLLISIONS[collision.get()].1, CollisionBoundary::Parent),
                    width: Length::px(180.0),
                    height: Length::px(96.0),
                    padding: Padding::uniform(theme.spacing.md),
                    background: theme.color.layer.inverse.clone(),
                    color: theme.color.layer.on_inverse.clone(),
                    border_radius: theme.radius.sm,
                }}>
                    <Text>A menu that opens below its anchor</Text>
                </Element>
            </Element>
        </Example>
    }
}
