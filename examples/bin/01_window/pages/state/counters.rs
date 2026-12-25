use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Align, Border, FontSize, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, use_theme};

#[component]
fn Counter(name: &str) -> RsxNode {
    let (theme, _) = use_theme();
    let count = use_state(|| 0_u32);
    let current = count.get();
    rsx! {
        <Element style={{
            width: Length::px(180.0),
            layout: Layout::flow().column().no_wrap().align(Align::Center),
            gap: theme.spacing.sm,
            padding: Padding::uniform(theme.spacing.md),
            background: theme.color.layer.raised.clone(),
            border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
            border_radius: theme.radius.md,
        }}>
            <Text style={{ color: theme.color.text.secondary.clone() }}>{format!("Counter {name}")}</Text>
            <Text style={{ font_size: FontSize::px(32.0) }}>{current.to_string()}</Text>
            <Button size={Some(ButtonSize::Small)} on_click={move |_| count.update(|n| *n += 1)}>
                Add one
            </Button>
        </Element>
    }
}

/// The same component several times, one of which can be taken away.
#[component]
pub fn Counters() -> RsxNode {
    let (theme, _) = use_theme();
    let shown = use_state(|| 0_usize);
    let third = (shown.get() == 0).then(|| rsx! { <Counter name="C" /> });
    rsx! {
        <Example>
            <Settings>
                <Choice
                    property="Counter C"
                    options={vec!["in the window", "taken away"]}
                    selected={shown.get()}
                    on_pick={pick(&shown)}
                />
            </Settings>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap(),
                gap: theme.spacing.md,
            }}>
                <Counter name="A" />
                <Counter name="B" />
                {third}
            </Element>
        </Example>
    }
}
