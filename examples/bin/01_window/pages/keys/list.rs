use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Border, Layout, Length, Padding};
use crate::rfgui::ui::{ClickEvent, RsxNode, component, rsx, use_state};
use crate::rfgui::view::Element;
use crate::rfgui_components::{Button, ButtonSize, Checkbox, use_theme};

const NEW_TASKS: [&str; 4] = [
    "Answer the mail",
    "Book a room",
    "Update the notes",
    "Call the printer",
];

/// A row that remembers by itself whether it is done.
#[component]
fn Task(name: &str) -> RsxNode {
    let (theme, _) = use_theme();
    let done = use_state(|| false);
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            padding: Padding::uniform(theme.spacing.xs).x(theme.spacing.sm),
            background: theme.color.layer.raised.clone(),
            border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
            border_radius: theme.radius.sm,
        }}>
            <Checkbox label={name} binding={done.binding()} />
        </Element>
    }
}

/// Tasks whose order changes, with and without keys.
#[component]
pub fn TaskList() -> RsxNode {
    let (theme, _) = use_theme();
    let keyed = use_state(|| 0_usize);
    let has_keys = keyed.get() == 0;
    // Each task with its id.
    let tasks = use_state(|| {
        vec![
            (0_usize, "Write the draft"),
            (1, "Draw the figures"),
            (2, "Send it out"),
        ]
    });
    let reverse = {
        let tasks = tasks.clone();
        move |_: &mut ClickEvent| tasks.update(|tasks| tasks.reverse())
    };
    let add = {
        let tasks = tasks.clone();
        move |_: &mut ClickEvent| {
            tasks.update(|tasks| {
                let id = tasks.len();
                if let Some(&name) = NEW_TASKS.get(id - 3) {
                    tasks.insert(0, (id, name));
                }
            })
        }
    };
    let is_full = tasks.get().len() == 3 + NEW_TASKS.len();
    let rows = tasks
        .get()
        .iter()
        .map(|&(id, name)| {
            if has_keys {
                rsx! { <Task key={id} name={name} /> }
            } else {
                rsx! { <Task name={name} /> }
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice property="key of each row" options={vec!["the id of its task", "none"]} selected={keyed.get()} on_pick={pick(&keyed)} />
            </Settings>
            <Element style={{ layout: Layout::flow().row().wrap(), gap: theme.spacing.sm }}>
                <Button size={Some(ButtonSize::Small)} on_click={reverse}>Reverse</Button>
                <Button size={Some(ButtonSize::Small)} disabled={Some(is_full)} on_click={add}>Add at the top</Button>
            </Element>
            <Element style={{
                width: Length::px(320.0),
                max_width: Length::percent(100.0),
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.xs,
            }}>
                {rows}
            </Element>
        </Example>
    }
}
