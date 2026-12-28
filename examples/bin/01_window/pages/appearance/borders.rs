use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{
    Border, BorderRadius, Gradient, JustifyContent, Layout, Length, Padding, SideOrCorner,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const SIDES: [&str; 3] = ["all", "bottom", "left"];
const CORNERS: [&str; 3] = ["all", "top", "top left, bottom right"];

#[component]
pub fn Borders() -> RsxNode {
    let (theme, _) = use_theme();
    let sides = use_state(|| 0_usize);
    let corners = use_state(|| 0_usize);
    let image = use_state(|| 0_usize);
    let width = use_state(|| 4.0_f64);
    let radius = use_state(|| 24.0_f64);
    let line = Length::px(width.get().round() as f32);
    let round = Length::px(radius.get().round() as f32);

    let color = theme.color.primary.base.as_ref();
    let border = match sides.get() {
        0 => Border::uniform(line, color),
        1 => Border::uniform(Length::Zero, color).bottom(Some(line), None),
        _ => Border::uniform(Length::Zero, color).left(Some(line), None),
    };
    let border_radius = match corners.get() {
        0 => BorderRadius::uniform(round),
        1 => BorderRadius::new().top(round),
        _ => BorderRadius::new().top_left(round).bottom_right(round),
    };
    rsx! {
        <Example>
            <Settings>
                <Choice property="sides" options={SIDES.to_vec()} selected={sides.get()} on_pick={pick(&sides)} />
                <Choice property="corners" options={CORNERS.to_vec()} selected={corners.get()} on_pick={pick(&corners)} />
                <Choice property="border_image" options={vec!["none", "rainbow"]} selected={image.get()} on_pick={pick(&image)} />
                <Amount property="border width" unit=" px" min={0.0} max={16.0} binding={width.binding()} />
                <Amount property="border_radius" unit=" px" min={0.0} max={60.0} binding={radius.binding()} />
            </Settings>
            <Container layout={Layout::flow().row().justify_content(JustifyContent::Center)}>
                <Element style={{
                    width: Length::px(280.0),
                    max_width: Length::percent(100.0),
                    height: Length::px(140.0),
                    layout: Layout::flow().column().no_wrap(),
                    background: theme.color.layer.surface.clone(),
                    border: border,
                    border_image: (image.get() == 1).then(|| Gradient::rainbow(SideOrCorner::Right)),
                    border_radius: border_radius,
                }}>
                    <Element style={{
                        width: Length::percent(100.0),
                        height: Length::px(36.0),
                        background: theme.color.warning.base.clone(),
                    }} />
                    <Element style={{ padding: Padding::uniform(theme.spacing.md).x(theme.spacing.lg) }}>
                        <Text>The band has square corners</Text>
                    </Element>
                </Element>
            </Container>
        </Example>
    }
}
