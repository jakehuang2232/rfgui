use crate::doc::{Container, Example};
use crate::rfgui::style::{Align, Layout};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui_components::{
    Button, ButtonSize, ButtonVariant, ToggleButton, ToggleButtonGroup, use_theme,
};

#[component]
pub fn Grouped() -> RsxNode {
    let (theme, _) = use_theme();
    let view = use_state(|| Some(String::from("week")));
    rsx! {
        <Example>
            <Container layout={Layout::flow().row().wrap().align(Align::Center)} gap={theme.spacing.md}>
                <Button size={Some(ButtonSize::Small)} variant={Some(ButtonVariant::Outlined)}>Before</Button>
                <ToggleButtonGroup value={view.binding()} size={Some(ButtonSize::Small)}>
                    <ToggleButton value="day">Day</ToggleButton>
                    <ToggleButton value="week">Week</ToggleButton>
                    <ToggleButton value="month">Month</ToggleButton>
                    <ToggleButton value="year">Year</ToggleButton>
                </ToggleButtonGroup>
                <Button size={Some(ButtonSize::Small)} variant={Some(ButtonVariant::Outlined)}>After</Button>
            </Container>
        </Example>
    }
}
