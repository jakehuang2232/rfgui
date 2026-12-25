use crate::doc::{Amount, Container, Example, Settings};
use crate::rfgui::style::{
    Align, Angle, Gradient, JustifyContent, Layout, Length, Perspective, Rotate, SideOrCorner,
    Transform,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

#[component]
pub fn Depth() -> RsxNode {
    let (theme, _) = use_theme();
    let distance = use_state(|| 500.0_f64);
    let tip = use_state(|| 20.0_f64);
    let turn = use_state(|| 45.0_f64);
    let degrees = |amount: f64| Angle::deg(amount.round() as f32);
    rsx! {
        <Example>
            <Settings>
                <Amount property="Perspective" unit=" px" min={200.0} max={2000.0} binding={distance.binding()} />
                <Amount property="Rotate::x" unit="°" min={-80.0} max={80.0} binding={tip.binding()} />
                <Amount property="Rotate::y" unit="°" min={-80.0} max={80.0} binding={turn.binding()} />
            </Settings>
            <Container layout={Layout::flow().row()}>
                <Element style={{
                    width: Length::percent(100.0),
                    height: Length::px(260.0),
                    layout: Layout::flex()
                        .row()
                        .justify_content(JustifyContent::Center)
                        .align(Align::Center),
                }}>
                    <Element style={{
                        width: Length::px(220.0),
                        height: Length::px(140.0),
                        layout: Layout::flex()
                            .row()
                            .justify_content(JustifyContent::Center)
                            .align(Align::Center),
                        background: Gradient::linear(SideOrCorner::BottomRight)
                            .stop(theme.color.primary.base.clone(), None)
                            .stop(theme.color.secondary.base.clone(), None),
                        color: theme.color.primary.on.clone(),
                        font_size: theme.typography.size.lg,
                        border_radius: theme.radius.lg,
                        transform: Transform::new([
                            Perspective::px(distance.get().round() as f32),
                            Rotate::x(degrees(tip.get())).y(degrees(turn.get())),
                        ]),
                    }}>
                        <Text>A picture on the wall</Text>
                    </Element>
                </Element>
            </Container>
        </Example>
    }
}
