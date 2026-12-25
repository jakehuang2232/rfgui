use crate::doc::Example;
use crate::rfgui::style::{Align, FontSize, Layout, Length};
use crate::rfgui::ui::{ClickEvent, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};

/// Two handlers that both ask three times for one more.
#[component]
pub fn Updating() -> RsxNode {
    let (theme, _) = use_theme();
    let count = use_state(|| 0_i32);
    let set = {
        let count = count.clone();
        move |_: &mut ClickEvent| {
            for _ in 0..3 {
                count.set(count.get() + 1);
            }
        }
    };
    let update = {
        let count = count.clone();
        move |_: &mut ClickEvent| {
            for _ in 0..3 {
                count.update(|count| *count += 1);
            }
        }
    };
    let current = count.get();
    rsx! {
        <Example>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap().align(Align::Center),
                gap: theme.spacing.md,
            }}>
                <Element style={{ width: Length::px(64.0) }}>
                    <Text style={{ font_size: FontSize::px(32.0) }}>{current.to_string()}</Text>
                </Element>
                <Button size={Some(ButtonSize::Small)} on_click={set}>set, three times</Button>
                <Button size={Some(ButtonSize::Small)} on_click={update}>update, three times</Button>
                <Button
                    size={Some(ButtonSize::Small)}
                    variant={Some(ButtonVariant::Text)}
                    on_click={move |_| count.set(0)}
                >Reset</Button>
            </Element>
        </Example>
    }
}
