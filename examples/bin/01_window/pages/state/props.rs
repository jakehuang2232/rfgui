use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Align, Border, JustifyContent, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const NAMES: [&str; 2] = ["Design review", "Lunch"];

/// A list entry with a name, a badge that may be left out, and children.
#[component]
fn Conversation(name: &str, unread: Option<u32>, children: Vec<RsxNode>) -> RsxNode {
    let (theme, _) = use_theme();
    let badge = unread.map(|unread| {
        rsx! {
            <Element style={{
                padding: Padding::uniform(Length::px(1.0)).x(theme.spacing.sm),
                background: theme.color.primary.base.clone(),
                color: theme.color.primary.on.clone(),
                border_radius: Length::px(11.0),
            }}>
                <Text>{unread.to_string()}</Text>
            </Element>
        }
    });
    rsx! {
        <Element style={{
            width: Length::px(320.0),
            max_width: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            gap: theme.spacing.xs,
            padding: Padding::uniform(theme.spacing.md),
            background: theme.color.layer.raised.clone(),
            border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
            border_radius: theme.radius.md,
        }}>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flex()
                    .row()
                    .justify_content(JustifyContent::SpaceBetween)
                    .align(Align::Center),
            }}>
                <Text style={{ font_weight: theme.typography.weight.medium }}>{name}</Text>
                {badge}
            </Element>
            {children}
        </Element>
    }
}

/// One component with the props picked above it.
#[component]
pub fn Props() -> RsxNode {
    let name = use_state(|| 0_usize);
    let unread = use_state(|| 1_usize);
    let nested = use_state(|| 1_usize);
    let message = (nested.get() == 1).then(|| {
        rsx! { <Text>Can we move it to three? The room is taken until then.</Text> }
    });
    rsx! {
        <Example>
            <Settings>
                <Choice property="name" options={NAMES.to_vec()} selected={name.get()} on_pick={pick(&name)} />
                <Choice property="unread" options={vec!["left out", "3"]} selected={unread.get()} on_pick={pick(&unread)} />
                <Choice property="children" options={vec!["none", "a text"]} selected={nested.get()} on_pick={pick(&nested)} />
            </Settings>
            <Conversation name={NAMES[name.get()]} unread={(unread.get() == 1).then_some(3)}>
                {message}
            </Conversation>
        </Example>
    }
}
