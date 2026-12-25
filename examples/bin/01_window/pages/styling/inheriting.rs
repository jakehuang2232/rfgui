use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{FontSize, Layout};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const WEIGHTS: [(&str, u16); 3] = [("400", 400), ("500", 500), ("700", 700)];

/// Text properties of a container, and children that set some of their own.
#[component]
pub fn Inheriting() -> RsxNode {
    let (theme, _) = use_theme();
    let color = use_state(|| 1_usize);
    let size = use_state(|| 18.0_f64);
    let weight = use_state(|| 0_usize);
    let colors = [
        theme.color.text.primary.clone(),
        theme.color.primary.base.clone(),
        theme.color.success.base.clone(),
    ];
    rsx! {
        <Example>
            <Settings>
                <Choice property="color" options={vec!["text", "primary", "success"]} selected={color.get()} on_pick={pick(&color)} />
                <Choice property="font_weight" options={WEIGHTS.map(|it| it.0).to_vec()} selected={weight.get()} on_pick={pick(&weight)} />
                <Amount property="font_size" unit=" px" min={12.0} max={28.0} binding={size.binding()} />
            </Settings>
            <Element style={{
                color: colors[color.get()].clone(),
                font_size: FontSize::px(size.get().round() as f32),
                font_weight: WEIGHTS[weight.get()].1,
            }}>
                <Container layout={Layout::flow().column()}>
                    <Text>This line sets nothing</Text>
                    <Text style={{ color: theme.color.error.base.clone() }}>This one sets its color</Text>
                    <Text style={{ font_size: 13 }}>This one sets its size</Text>
                    <Text style={{ font_size: FontSize::Em(0.75) }}>This one is 0.75 em, three quarters of the size it was handed</Text>
                </Container>
            </Element>
        </Example>
    }
}
