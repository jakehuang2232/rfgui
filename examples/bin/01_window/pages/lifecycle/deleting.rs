use crate::doc::Example;
use crate::rfgui::style::{Align, Layout, Length, Padding};
use crate::rfgui::ui::{ClickEvent, RsxNode, component, rsx, use_state, use_timeout};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};
use std::time::Duration;

/// A notice that goes away by itself, unless it is taken back before.
#[component]
pub fn Deleting() -> RsxNode {
    let (theme, _) = use_theme();
    let messages = use_state(|| 3_u32);
    let deleting = use_state(|| false);
    let count = messages.get();
    let is_deleting = deleting.get();
    {
        let (messages, deleting) = (messages.clone(), deleting.clone());
        use_timeout(is_deleting, Duration::from_secs(3), move || {
            messages.update(|messages| *messages -= 1);
            deleting.set(false);
        });
    }
    let undo = {
        let deleting = deleting.clone();
        move |_: &mut ClickEvent| deleting.set(false)
    };
    let delete = move |_: &mut ClickEvent| {
        if count == 0 {
            messages.set(3);
        } else {
            deleting.set(true);
        }
    };
    let notice = is_deleting.then(|| {
        rsx! {
            <Element style={{
                layout: Layout::flow().row().align(Align::Center),
                gap: theme.spacing.md,
                padding: Padding::uniform(theme.spacing.xs).left(theme.spacing.md),
                background: theme.color.layer.inverse.clone(),
                color: theme.color.layer.on_inverse.clone(),
                border_radius: theme.radius.md,
            }}>
                <Text>Deleting in 3 seconds</Text>
                <Button size={Some(ButtonSize::Small)} on_click={undo}>Undo</Button>
            </Element>
        }
    });
    rsx! {
        <Example>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(40.0),
                layout: Layout::flow().row().align(Align::Center),
                gap: theme.spacing.md,
            }}>
                <Text>{format!("{count} messages")}</Text>
                <Button
                    size={Some(ButtonSize::Small)}
                    variant={Some(ButtonVariant::Outlined)}
                    disabled={Some(is_deleting)}
                    on_click={delete}
                >
                    {if count == 0 { "Bring them back" } else { "Delete one" }}
                </Button>
                {notice}
            </Element>
        </Example>
    }
}
