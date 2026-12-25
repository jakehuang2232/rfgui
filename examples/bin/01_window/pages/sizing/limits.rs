use crate::doc::{Amount, Container, Example, Settings};
use crate::rfgui::style::{Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// Boxes that are half as wide as their container, within limits.
#[component]
pub fn Limits() -> RsxNode {
    let (theme, _) = use_theme();
    let container = use_state(|| 480.0_f64);
    let boxes = [
        ("50%", None, None),
        ("50%, at least 200 px", Some(200.0), None),
        ("50%, at most 200 px", None, Some(200.0)),
    ]
    .iter()
    .map(|&(name, min, max): &(&str, Option<f32>, Option<f32>)| {
        rsx! {
            <Element key={name} style={{
                width: Length::percent(50.0),
                min_width: min.map(Length::px),
                max_width: max.map(Length::px),
                padding: Padding::uniform(theme.spacing.sm),
                background: theme.color.secondary.base.clone(),
                color: theme.color.secondary.on.clone(),
                border_radius: theme.radius.sm,
            }}>
                <Text>{name}</Text>
            </Element>
        }
    })
    .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Amount property="container width" unit=" px" min={280.0} max={640.0} binding={container.binding()} />
            </Settings>
            <Container layout={Layout::from(Layout::flow().column())} width={Length::px(container.get().round() as f32)}>
                {boxes}
            </Container>
        </Example>
    }
}
