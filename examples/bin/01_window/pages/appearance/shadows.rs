use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Align, BoxShadow, Color, JustifyContent, Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

#[component]
pub fn Shadows() -> RsxNode {
    let (theme, _) = use_theme();
    let color = use_state(|| 0_usize);
    let inset = use_state(|| 0_usize);
    let x = use_state(|| 0.0_f64);
    let y = use_state(|| 10.0_f64);
    let blur = use_state(|| 24.0_f64);
    let spread = use_state(|| 0.0_f64);
    let shade = if color.get() == 0 {
        Color::rgba(0, 0, 0, 130)
    } else {
        Color::rgba(34, 170, 238, 170)
    };
    let shadow = BoxShadow::new()
        .color(shade)
        .offset_x(x.get().round() as f32)
        .offset_y(y.get().round() as f32)
        .blur(blur.get().round() as f32)
        .spread(spread.get().round() as f32)
        .inset(inset.get() == 1);
    rsx! {
        <Example>
            <Settings>
                <Choice property="color" options={vec!["black", "blue"]} selected={color.get()} on_pick={pick(&color)} />
                <Choice property="inset" options={vec!["off", "on"]} selected={inset.get()} on_pick={pick(&inset)} />
                <Amount property="offset_x" unit=" px" min={-30.0} max={30.0} binding={x.binding()} />
                <Amount property="offset_y" unit=" px" min={-30.0} max={30.0} binding={y.binding()} />
                <Amount property="blur" unit=" px" min={0.0} max={60.0} binding={blur.binding()} />
                <Amount property="spread" unit=" px" min={-20.0} max={20.0} binding={spread.binding()} />
            </Settings>
            <Container layout={Layout::flow().row()}>
                <Element style={{
                    width: Length::percent(100.0),
                    height: Length::px(220.0),
                    layout: Layout::flex()
                        .row()
                        .justify_content(JustifyContent::Center)
                        .align(Align::Center),
                }}>
                    <Element style={{
                        width: Length::px(200.0),
                        height: Length::px(100.0),
                        layout: Layout::flex()
                            .row()
                            .justify_content(JustifyContent::Center)
                            .align(Align::Center),
                        background: theme.color.layer.surface.clone(),
                        border_radius: theme.radius.lg,
                        box_shadow: vec![shadow],
                    }}>
                        <Text>A card</Text>
                    </Element>
                </Element>
            </Container>
        </Example>
    }
}
