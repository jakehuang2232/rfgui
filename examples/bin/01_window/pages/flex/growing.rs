use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Layout, Length, Padding, flex};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const LABELS: [&str; 3] = ["Tab", "A longer tab", "The longest tab of them all"];

/// Tabs that all grow alike, from their own size or from nothing.
#[component]
pub fn Growing() -> RsxNode {
    let (theme, _) = use_theme();
    let basis = use_state(|| 0_usize);
    let from_nothing = basis.get() == 1;
    let tabs = LABELS
        .iter()
        .map(|&label| {
            rsx! {
                <Element key={label} style={{
                    flex: flex().grow(1.0).basis(from_nothing.then_some(Length::Zero)),
                    padding: Padding::uniform(theme.spacing.sm),
                    background: theme.color.secondary.base.clone(),
                    color: theme.color.secondary.on.clone(),
                    border_radius: theme.radius.sm,
                }}>
                    <Text>{label}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice
                    property="basis of every tab, with grow 1"
                    options={vec!["auto", "0"]}
                    selected={basis.get()}
                    on_pick={pick(&basis)}
                />
            </Settings>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row(),
                gap: theme.spacing.sm,
            }}>
                {tabs}
            </Element>
        </Example>
    }
}
