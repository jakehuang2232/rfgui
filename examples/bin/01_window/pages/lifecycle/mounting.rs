use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Border, Layout, Length, Padding, flex};
use crate::rfgui::ui::{Binding, RsxNode, component, rsx, use_mount, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// How many lines of the log are shown.
const LINES: usize = 5;

/// Writes down when it comes and when it goes.
#[component]
fn Connection(log: &Binding<Vec<String>>) -> RsxNode {
    let (theme, _) = use_theme();
    let log = log.clone();
    use_mount(move || {
        log.update(|log| log.push("opened".to_string()));
        move || log.update(|log| log.push("closed".to_string()))
    });
    rsx! {
        <Element style={{
            padding: Padding::uniform(theme.spacing.md),
            background: theme.color.primary.base.clone(),
            color: theme.color.primary.on.clone(),
            border_radius: theme.radius.md,
        }}>
            <Text>Connected</Text>
        </Element>
    }
}

#[component]
pub fn Mounting() -> RsxNode {
    let (theme, _) = use_theme();
    let shown = use_state(|| 0_usize);
    let log = use_state(Vec::<String>::new);
    let entries = log.get();
    let first = entries.len().saturating_sub(LINES);
    let lines = entries
        .iter()
        .enumerate()
        .skip(first)
        .map(|(index, entry)| {
            rsx! { <Text key={index}>{format!("{}. {entry}", index + 1)}</Text> }
        })
        .collect::<Vec<_>>();
    let nothing_yet = entries.is_empty().then(|| {
        rsx! {
            <Text style={{ color: theme.color.text.secondary.clone() }}>Nothing happened yet</Text>
        }
    });
    let connection = (shown.get() == 1).then(|| rsx! { <Connection log={log.binding()} /> });
    rsx! {
        <Example>
            <Settings>
                <Choice property="Connection" options={vec!["not in the window", "in the window"]} selected={shown.get()} on_pick={pick(&shown)} />
            </Settings>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(132.0),
                layout: Layout::flex().row(),
                gap: theme.spacing.md,
            }}>
                <Element style={{
                    flex: flex().grow(1.0).basis(Length::Zero),
                    layout: Layout::flow().column(),
                }}>
                    {connection}
                </Element>
                <Element style={{
                    flex: flex().grow(1.0).basis(Length::Zero),
                    height: Length::percent(100.0),
                    layout: Layout::flow().column().no_wrap(),
                    padding: Padding::uniform(theme.spacing.md),
                    background: theme.color.layer.raised.clone(),
                    border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                    border_radius: theme.radius.md,
                }}>
                    {nothing_yet}
                    {lines}
                </Element>
            </Element>
        </Example>
    }
}
