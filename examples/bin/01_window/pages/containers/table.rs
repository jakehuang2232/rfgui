use crate::rfgui::style::Length;
use crate::rfgui::ui::{RsxNode, component, rsx, use_memo};
use crate::rfgui::view::Element;
use crate::rfgui_components::{ProgressBar, Table, TableColumn};
use crate::showcase::Demo;
use std::rc::Rc;

struct Task {
    name: String,
    hours: u32,
    done: f64,
}

fn tasks() -> Rc<Vec<Task>> {
    const VERBS: [&str; 5] = ["Draw", "Measure", "Paint", "Build", "Check"];
    const THINGS: [&str; 7] = [
        "the roof",
        "a window",
        "the stairs",
        "a wall",
        "the door",
        "the floor",
        "a chimney",
    ];
    let task = |i: usize| Task {
        name: format!("{} {} no. {}", VERBS[i % 5], THINGS[i % 7], i + 1),
        hours: (i * 37 % 90) as u32 + 1,
        done: (i * 53 % 101) as f64,
    };
    Rc::new((0..10_000).map(task).collect())
}

#[component]
pub fn TableDemo() -> RsxNode {
    let rows = use_memo((), tasks);
    let columns = vec![
        TableColumn::text("Task", |task: &Task| task.name.clone())
            .share(2.0)
            .sort_by(|a, b| a.name.cmp(&b.name)),
        TableColumn::text("Hours", |task: &Task| task.hours.to_string())
            .width(90.0)
            .align_end()
            .sort_by(|a, b| a.hours.cmp(&b.hours)),
        TableColumn::new("Done", |task: &Task| {
            rsx! { <ProgressBar value={task.done} max=100.0 /> }
        })
        .min_width(80.0)
        .sort_by(|a, b| a.done.total_cmp(&b.done)),
    ];
    rsx! {
        <Demo
            title="Table"
            description="Ten thousand rows, of which only those on screen are built. Click a title to sort by it, and drag its right edge to resize the column. A cell can show anything."
        >
            <Element style={{ width: Length::percent(100.0) }}>
                <Table::<Task> rows={rows} columns={columns} height=320.0 accessible_name="Tasks" />
            </Element>
        </Demo>
    }
}
