use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Border, BorderRadius, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

#[component]
pub fn Card() -> RsxNode {
    let (theme, _) = use_theme();
    let background = use_state(|| 0_usize);
    let padding = use_state(|| 16.0_f64);
    let border = use_state(|| 2.0_f64);
    let radius = use_state(|| 10.0_f64);
    let set = match background.get() {
        0 => &theme.color.primary,
        1 => &theme.color.success,
        _ => &theme.color.warning,
    };
    let px = |amount: f64| amount.round() as f32;
    rsx! {
        <Example>
            <Settings>
                <Choice property="background" options={vec!["primary", "success", "warning"]} selected={background.get()} on_pick={pick(&background)} />
                <Amount property="padding" unit=" px" min={0.0} max={48.0} binding={padding.binding()} />
                <Amount property="border width" unit=" px" min={0.0} max={12.0} binding={border.binding()} />
                <Amount property="border_radius" unit=" px" min={0.0} max={40.0} binding={radius.binding()} />
            </Settings>
            <Container layout={Layout::flow().row()}>
                <Element style={{
                    padding: Padding::uniform(Length::px(px(padding.get()))),
                    background: set.base.clone(),
                    color: set.on.clone(),
                    border: Border::uniform(Length::px(px(border.get())), theme.color.text.primary.as_ref()),
                    border_radius: BorderRadius::uniform(Length::px(px(radius.get()))),
                }}>
                    <Text>One element with four properties</Text>
                </Element>
            </Container>
        </Example>
    }
}
