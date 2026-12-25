use crate::doc::{Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{CrossSize, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const ENTRIES: [&str; 3] = ["Open", "Open in a new window", "Remove from the list"];

/// A column whose children are as wide as they need, as each other, or as
/// their container.
#[component]
pub fn Columns() -> RsxNode {
    let (theme, _) = use_theme();
    let widths = use_state(|| 0_usize);
    let mut column = Layout::flow().column();
    if widths.get() == 1 {
        column = column.cross_size(CrossSize::Stretch);
    }
    let fills = widths.get() == 2;
    let entries = ENTRIES
        .iter()
        .map(|&entry| {
            rsx! {
                <Element key={entry} style={{
                    width: fills.then_some(Length::percent(100.0)),
                    padding: Padding::uniform(theme.spacing.sm),
                    background: theme.color.secondary.base.clone(),
                    color: theme.color.secondary.on.clone(),
                    border_radius: theme.radius.sm,
                }}>
                    <Text>{entry}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice
                    property="width of the children"
                    options={vec!["their content", "cross_size: Stretch", "width: 100%"]}
                    selected={widths.get()}
                    on_pick={pick(&widths)}
                />
            </Settings>
            <Container layout={Layout::from(column)}>{entries}</Container>
        </Example>
    }
}
