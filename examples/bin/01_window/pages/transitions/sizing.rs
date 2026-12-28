use crate::doc::Example;
use crate::rfgui::style::{Layout, Length, Padding, Transition, TransitionProperty};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, use_theme};

const SHORT: &str = "The harbor closes at six.";
const LONG: &str = "The harbor closes at six. Boats that arrive later may tie up at the outer pier, where the light stays on all night. Please ring the bell twice, so that somebody comes down to help with the lines.";

#[component]
pub fn Resizing() -> RsxNode {
    let (theme, _) = use_theme();
    let long = use_state(|| false);
    let is_long = long.get();
    rsx! {
        <Example>
            <Button size={Some(ButtonSize::Small)} on_click={move |_| long.update(|long| *long = !*long)}>
                {if is_long { "Show less" } else { "Show more" }}
            </Button>
            <Element style={{
                width: Length::px(320.0),
                max_width: Length::percent(100.0),
                layout: Layout::flow().column(),
                padding: Padding::uniform(theme.spacing.md),
                background: theme.color.primary.base.clone(),
                color: theme.color.primary.on.clone(),
                border_radius: theme.radius.md,
                transition: [
                    Transition::new(TransitionProperty::Height, 400).ease_in_out(),
                ],
            }}>
                <Text>{if is_long { LONG } else { SHORT }}</Text>
            </Element>
        </Example>
    }
}
