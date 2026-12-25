use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Align, Layout, Length, flex};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, use_theme};

/// The same three children in every mode.
#[component]
pub fn Modes() -> RsxNode {
    let (theme, _) = use_theme();
    let mode = use_state(|| 0_usize);
    let width = use_state(|| 420.0_f64);
    let modes: [(&'static str, Layout); 4] = [
        ("Inline", Layout::Inline),
        ("Flow row", Layout::flow().row().align(Align::Center).into()),
        (
            "Flow row, wrap",
            Layout::flow().row().wrap().align(Align::Center).into(),
        ),
        ("Flex row", Layout::flex().row().align(Align::Center).into()),
    ];
    let layout = modes[mode.get()].1;
    rsx! {
        <Example>
            <Settings>
                <Choice property="layout" options={modes.map(|it| it.0).to_vec()} selected={mode.get()} on_pick={pick(&mode)} />
                <Amount property="container width" unit=" px" min={200.0} max={640.0} binding={width.binding()} />
            </Settings>
            <Element style={{ width: Length::percent(100.0), min_height: Length::px(200.0) }}>
                <Container layout={layout} width={Length::px(width.get().round() as f32)}>
                    <Element style={{
                        flex: flex().shrink(0.0),
                        width: Length::px(40.0),
                        height: Length::px(40.0),
                        background: theme.color.primary.base.clone(),
                        border_radius: theme.radius.sm,
                    }} />
                    <Text>The new version is ready. It installs the next time you quit the app, and takes about a minute.</Text>
                    <Element style={{ flex: flex().shrink(0.0) }}>
                        <Button size={Some(ButtonSize::Small)}>Install</Button>
                    </Element>
                </Container>
            </Element>
        </Example>
    }
}
