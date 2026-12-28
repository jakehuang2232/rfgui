use super::use_drag_source;
use crate::doc::{Example, use_narrow_window};
use crate::rfgui::style::{Border, Cursor, Layout, Length, Opacity, Padding, Position, flex};
use crate::rfgui::ui::{
    Callback, DragEffect, DragEndEvent, DragLeaveEvent, DragOverEvent, DropEvent, RsxNode,
    component, rsx, use_state,
};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const COLUMNS: [&str; 3] = ["To do", "In progress", "Done"];

/// The tasks and the columns they start in.
const TASKS: [(&str, usize); 5] = [
    ("Water the plants", 0),
    ("Book the train", 0),
    ("Fix the bike", 0),
    ("Paint the shelf", 1),
    ("Call the dentist", 2),
];

/// From the pointer to the copy of the card, which must not end up under it.
const COPY_OFFSET: f32 = 14.0;

#[component]
fn Card(task: usize, dragged: bool, on_drag: &Callback<Option<usize>>) -> RsxNode {
    let (theme, _) = use_theme();
    let (down, start) = use_drag_source(Vec::new(), DragEffect::Move);
    let (began, ended) = (on_drag.clone(), on_drag.clone());
    rsx! {
        <Element
            style={{
                width: Length::percent(100.0),
                padding: Padding::uniform(theme.spacing.sm),
                background: theme.color.layer.surface.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                border_radius: theme.radius.sm,
                opacity: Opacity::new(if dragged { 0.4 } else { 1.0 }),
                cursor: if dragged { Cursor::Grabbing } else { Cursor::Grab },
            }}
            on_pointer_down={down}
            on_pointer_move={start}
            on_drag_start={move |_| began.call(Some(task))}
            on_drag_end={move |_: &mut DragEndEvent| ended.call(None)}
        >
            <Text>{TASKS[task].0}</Text>
        </Element>
    }
}

/// Three columns of cards to drag from one to another. A narrow window has them
/// below each other.
#[component]
pub fn Board() -> RsxNode {
    let (theme, _) = use_theme();
    let is_narrow = use_narrow_window();
    // The tasks in the order they are shown, each with its column.
    let tasks = use_state(|| {
        let start = TASKS.iter().enumerate();
        start
            .map(|(task, &(_, column))| (task, column))
            .collect::<Vec<_>>()
    });
    let dragged = use_state(|| None::<usize>);
    let target = use_state(|| None::<usize>);
    let pointer = use_state(|| None::<(f32, f32)>);
    let on_drag = {
        let (dragged, target, pointer) = (dragged.clone(), target.clone(), pointer.clone());
        Callback::new(move |task| {
            dragged.set(task);
            target.set(None);
            pointer.set(None);
        })
    };
    let held = dragged.get();
    let columns = COLUMNS
        .iter()
        .enumerate()
        .map(|(column, &name)| {
            let cards = tasks
                .get()
                .into_iter()
                .filter(|&(_, at)| at == column)
                .map(|(task, _)| {
                    rsx! { <Card key={task} task={task} dragged={held == Some(task)} on_drag={on_drag.clone()} /> }
                })
                .collect::<Vec<_>>();
            let (enter, leave, drop_into) = (target.clone(), target.clone(), tasks.clone());
            let border = if target.get() == Some(column) {
                theme.color.primary.base.as_ref()
            } else {
                theme.color.divider.as_ref()
            };
            rsx! {
                <Element
                    key={name}
                    style={{
                        width: is_narrow.then_some(Length::percent(100.0)),
                        flex: (!is_narrow).then(|| flex().grow(1.0).basis(Length::Zero)),
                        min_width: Length::Zero,
                        height: (!is_narrow).then_some(Length::percent(100.0)),
                        layout: Layout::flow().column().no_wrap(),
                        gap: theme.spacing.sm,
                        padding: Padding::uniform(theme.spacing.md),
                        background: theme.color.layer.raised.clone(),
                        border: Border::uniform(Length::px(1.0), border),
                        border_radius: theme.radius.md,
                    }}
                    on_drag_over={move |event: &mut DragOverEvent| {
                        // Something from another app is none of its cards.
                        if held.is_some() {
                            event.accept(DragEffect::Move);
                            enter.set(Some(column));
                        }
                    }}
                    on_drag_leave={move |_: &mut DragLeaveEvent| leave.set(None)}
                    on_drop={move |_: &mut DropEvent| {
                        let Some(task) = held else { return };
                        drop_into.update(move |tasks| {
                            tasks.retain(|&(other, _)| other != task);
                            tasks.push((task, column));
                        });
                    }}
                >
                    <Text style={{ color: theme.color.text.secondary.clone() }}>{name}</Text>
                    {cards}
                </Element>
            }
        })
        .collect::<Vec<_>>();
    let copy = held.zip(pointer.get()).map(|(task, (x, y))| {
        rsx! {
            <Element style={{
                position: Position::absolute()
                    .left(Length::px(x + COPY_OFFSET))
                    .top(Length::px(y + COPY_OFFSET)),
                padding: Padding::uniform(theme.spacing.sm),
                background: theme.color.layer.surface.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.primary.base.as_ref()),
                border_radius: theme.radius.sm,
                box_shadow: vec![theme.shadow.level_2.clone()],
            }}>
                <Text>{TASKS[task].0}</Text>
            </Element>
        }
    });
    let (follow, lose) = (pointer.clone(), pointer);
    rsx! {
        <Example>
            <Element
                style={{
                    width: Length::percent(100.0),
                    height: (!is_narrow).then_some(Length::px(236.0)),
                    layout: if is_narrow { Layout::flex().column() } else { Layout::flex().row() },
                    gap: theme.spacing.md,
                }}
                on_drag_over={move |event: &mut DragOverEvent| {
                    follow.set(Some((event.pointer.local_x, event.pointer.local_y)));
                }}
                on_drag_leave={move |_: &mut DragLeaveEvent| lose.set(None)}
            >
                {columns}
                {copy}
            </Element>
        </Example>
    }
}
