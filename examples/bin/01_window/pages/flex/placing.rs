use crate::doc::Example;
use crate::rfgui::style::{Align, JustifyContent, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};
use crate::showcase::Caption;

/// Two placements that come up all the time.
#[component]
pub fn Placing() -> RsxNode {
    let (theme, _) = use_theme();
    let bar = |layout: Layout, height: f32, children: Vec<RsxNode>| {
        rsx! {
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(height),
                layout: layout,
                gap: theme.spacing.sm,
                padding: Padding::uniform(theme.spacing.sm).x(theme.spacing.md),
                background: theme.color.layer.raised.clone(),
                border_radius: theme.radius.md,
            }}>
                {children}
            </Element>
        }
    };
    let toolbar = Layout::flex()
        .row()
        .justify_content(JustifyContent::SpaceBetween)
        .align(Align::Center);
    let centered = Layout::flex()
        .column()
        .justify_content(JustifyContent::Center)
        .align(Align::Center);
    rsx! {
        <Example>
            <Caption text="A toolbar: SpaceBetween along the row, Center across it" />
            {bar(toolbar.into(), 52.0, vec![
                rsx! { <Text style={{ font_weight: theme.typography.weight.medium }}>Documents</Text> },
                rsx! { <Button size={Some(ButtonSize::Small)}>New</Button> },
            ])}
            <Caption text="An empty state: Center in both directions" />
            {bar(centered.into(), 120.0, vec![
                rsx! { <Text>Nothing here yet</Text> },
                rsx! { <Button size={Some(ButtonSize::Small)} variant={Some(ButtonVariant::Outlined)}>Create a document</Button> },
            ])}
        </Example>
    }
}
