use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Align, Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_interval, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};
use std::time::Duration;

const PACES: [(&str, u64); 3] = [("1 s", 1000), ("250 ms", 250), ("50 ms", 50)];

#[component]
pub fn Stopwatch() -> RsxNode {
    let (theme, _) = use_theme();
    let running = use_state(|| false);
    let pace = use_state(|| 1_usize);
    let ticks = use_state(|| 0_u32);
    let is_running = running.get();
    let count = ticks.get();
    {
        let ticks = ticks.clone();
        use_interval(
            is_running,
            Duration::from_millis(PACES[pace.get()].1),
            move || ticks.update(|ticks| *ticks += 1),
        );
    }
    rsx! {
        <Example>
            <Settings>
                <Choice property="interval" options={PACES.map(|it| it.0).to_vec()} selected={pace.get()} on_pick={pick(&pace)} />
            </Settings>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap().align(Align::Center),
                gap: theme.spacing.md,
            }}>
                <Element style={{ width: Length::px(150.0) }}>
                    <Text style={{ font_size: theme.typography.size.xl }}>{format!("{count} calls")}</Text>
                </Element>
                <Button size={Some(ButtonSize::Small)} on_click={move |_| running.set(!is_running)}>
                    {if is_running { "Stop" } else { "Start" }}
                </Button>
                <Button
                    size={Some(ButtonSize::Small)}
                    variant={Some(ButtonVariant::Text)}
                    on_click={move |_| ticks.set(0)}
                >Reset</Button>
            </Element>
        </Example>
    }
}
