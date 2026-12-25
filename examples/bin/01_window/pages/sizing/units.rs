use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Layout, Length, Operator, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// One box in a container, with every way to say how wide it is.
#[component]
pub fn Units() -> RsxNode {
    let (theme, _) = use_theme();
    let picked = use_state(|| 2_usize);
    let container = use_state(|| 480.0_f64);
    let widths = [
        ("left out", None),
        ("160 px", Some(Length::px(160.0))),
        ("50%", Some(Length::percent(50.0))),
        (
            "100% - 60 px",
            Some(Length::calc(
                Length::percent(100.0),
                Operator::subtract,
                Length::px(60.0),
            )),
        ),
        ("20 vw", Some(Length::vw(20.0))),
    ];
    rsx! {
        <Example>
            <Settings>
                <Choice property="width of the box" options={widths.map(|it| it.0).to_vec()} selected={picked.get()} on_pick={pick(&picked)} />
                <Amount property="container width" unit=" px" min={280.0} max={640.0} binding={container.binding()} />
            </Settings>
            <Container layout={Layout::from(Layout::flow().column())} width={Length::px(container.get().round() as f32)}>
                <Element style={{
                    width: widths[picked.get()].1,
                    padding: Padding::uniform(theme.spacing.md),
                    background: theme.color.primary.base.clone(),
                    color: theme.color.primary.on.clone(),
                    border_radius: theme.radius.sm,
                }}>
                    <Text>The box</Text>
                </Element>
            </Container>
        </Example>
    }
}
