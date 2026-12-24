//! Slint implementation of the cross-framework benchmark scenarios.
//!
//! The UI is declared in `ui/app.slint`, one window component per scenario.
//! This file fills the models and drives the per-frame state.
//!
//! Frame hook: the window's rendering notifier, state `BeforeRendering`. The
//! renderer calls it exactly once for every frame it draws. By then Slint has
//! created and placed the elements of that frame, so a change made there to
//! what an `if`, a `for` or a `ListView` shows would only half arrive in it.
//! The state of frame `k + 1` is therefore set as soon as frame `k` is drawn,
//! in `AfterRendering`. The work between two ticks is that of one frame.
//!
//! Slint only draws when something asks for a frame, and a change made while
//! a frame is being drawn does not ask for another one, so every scenario but
//! `idle` calls `Window::request_redraw` from the notifier.

use std::rc::Rc;

use bench_harness::scene;
use slint::{Color, ComponentHandle, Model, ModelRc, RenderingState, SharedString, VecModel};

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let config = bench_harness::init("slint");
    let n = config.n;

    match config.scenario.as_str() {
        "min" => run(MinWindow::new()?, true, |_, _| {}),
        "medium" => run(medium_window(n)?, true, |_, _| {}),
        // Same page as `medium`, but the app never asks for a frame itself.
        "idle" => run(medium_window(n)?, false, |_, _| {}),
        "list" => match config.variant.as_str() {
            "" | "full" => {
                let ui = ListFullWindow::new()?;
                ui.set_rows(list_rows(n));
                run(ui, true, move |ui, frame| {
                    ui.set_content_y(-scene::list_scroll_offset(frame, n));
                })
            }
            "virtual" => {
                let ui = ListVirtualWindow::new()?;
                ui.set_rows(list_rows(n));
                run(ui, true, move |ui, frame| {
                    ui.set_content_y(-scene::list_scroll_offset(frame, n));
                })
            }
            other => unsupported(&format!("unknown list variant `{other}`")),
        },
        "partial" => {
            let ui = PartialWindow::new()?;
            ui.set_count(n as i32);
            run(ui, true, move |ui, frame| {
                ui.set_active(scene::partial_active(frame, n) as i32);
            })
        }
        "text-layout" => {
            let ui = TextLayoutWindow::new()?;
            ui.set_paragraphs(string_model((0..n).map(scene::paragraph)));
            run(ui, true, |_, _| {})
        }
        "text-recolor" => {
            let ui = TextRecolorWindow::new()?;
            ui.set_rows(string_model((0..n).map(scene::recolor_text)));
            run(ui, true, |ui, frame| {
                ui.set_text_color(color(scene::recolor_color(frame)));
            })
        }
        "anim" => {
            let ui = AnimWindow::new()?;
            let boxes = Rc::new(VecModel::from(
                (0..n).map(|i| box_state(i, n, 0)).collect::<Vec<_>>(),
            ));
            ui.set_boxes(boxes.clone().into());
            run(ui, true, move |_, frame| {
                for i in 0..n {
                    boxes.set_row_data(i, box_state(i, n, frame));
                }
            })
        }
        "pages" => {
            let ui = PagesWindow::new()?;
            ui.set_settings(settings(scene::MEDIUM_ROWS));
            ui.set_cards(card_rows(n));
            ui.set_tags(string_model(scene::CARD_TAGS.into_iter().map(String::from)));
            run(ui, true, |ui, frame| {
                ui.set_page(match scene::page(frame) {
                    scene::Page::Simple => Page::Simple,
                    scene::Page::Medium => Page::Medium,
                    scene::Page::Complex => Page::Complex,
                });
            })
        }
        "table" => {
            let ui = TableWindow::new()?;
            ui.set_columns(model(scene::TABLE_COLUMNS.into_iter().map(
                |(name, width)| ColumnEntry {
                    name: name.into(),
                    width,
                },
            )));
            let rows = Rc::new((0..n).map(|i| table_entry(i, 0)).collect::<VecModel<_>>());
            ui.set_rows(rows.clone().into());
            run(ui, true, move |_, frame| {
                for i in scene::table_changes(n, frame) {
                    rows.set_row_data(i, table_entry(i, frame));
                }
            })
        }
        "feed" => {
            let ui = FeedWindow::new()?;
            let posts = Rc::new(
                (0..=scene::feed_newest(0, n))
                    .rev()
                    .map(post_entry)
                    .collect::<VecModel<_>>(),
            );
            ui.set_posts(posts.clone().into());
            run(ui, true, move |_, frame| {
                if frame > 0 {
                    posts.remove(n - 1);
                    posts.insert(0, post_entry(scene::feed_newest(frame, n)));
                }
            })
        }
        "split" => {
            let ui = SplitWindow::new()?;
            ui.set_items(model((0..scene::SPLIT_ITEMS).map(|i| ItemEntry {
                color: color(scene::palette(i)),
                label: scene::medium_label(i).into(),
            })));
            ui.set_paragraphs(string_model((0..n).map(scene::paragraph)));
            run(ui, true, |ui, frame| {
                ui.set_left_width(scene::split_width(frame));
            })
        }
        other => unsupported(&format!("unknown scenario `{other}`")),
    }
}

/// Shows `ui` and runs the event loop.
///
/// `update` receives the index of the frame that is drawn next and sets the
/// state for it. With `keep_drawing` the window asks for another
/// frame after every frame, so ticks keep coming even when nothing changes.
fn run<C: ComponentHandle + 'static>(
    ui: C,
    keep_drawing: bool,
    mut update: impl FnMut(&C, u64) + 'static,
) -> Result<(), slint::PlatformError> {
    update(&ui, 0);
    let weak = ui.as_weak();
    let mut frame = 0;
    ui.window()
        .set_rendering_notifier(move |state, _| match state {
            RenderingState::BeforeRendering => frame = bench_harness::tick().frame,
            RenderingState::AfterRendering => {
                let Some(ui) = weak.upgrade() else { return };
                update(&ui, frame + 1);
                if keep_drawing {
                    ui.window().request_redraw();
                }
            }
            _ => {}
        })
        .expect("the renderer supports rendering notifiers");
    ui.run()
}

fn unsupported(reason: &str) -> ! {
    eprintln!("unsupported: {reason}");
    std::process::exit(3);
}

fn color([r, g, b]: [u8; 3]) -> Color {
    Color::from_rgb_u8(r, g, b)
}

fn string_model(strings: impl Iterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        strings.map(SharedString::from).collect::<Vec<_>>(),
    ))
}

fn model<T: Clone + 'static>(entries: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(entries.collect::<VecModel<T>>())
}

fn medium_window(n: usize) -> Result<MediumWindow, slint::PlatformError> {
    let ui = MediumWindow::new()?;
    ui.set_rows(settings(n));
    Ok(ui)
}

fn settings(n: usize) -> ModelRc<SettingEntry> {
    model((0..n).map(|i| SettingEntry {
        color: color(scene::palette(i)),
        label: scene::medium_label(i).into(),
        description: scene::medium_description(i).into(),
    }))
}

fn card_rows(n: usize) -> ModelRc<ModelRc<CardEntry>> {
    let card = |i| CardEntry {
        color: color(scene::palette(i)),
        title: scene::list_title(i).into(),
        value: scene::card_value(i).into(),
        bars: model((0..scene::CARD_BARS).map(|bar| scene::card_bar(i, bar))),
    };
    model(
        (0..n)
            .step_by(scene::CARD_COLUMNS)
            .map(|start| model((start..(start + scene::CARD_COLUMNS).min(n)).map(card))),
    )
}

fn table_entry(i: usize, frame: u64) -> TableEntry {
    let row = scene::table_row(i, scene::table_version(i, frame));
    TableEntry {
        cells: string_model(row.cells.into_iter()),
        change_color: color(row.change_color),
    }
}

fn post_entry(id: u64) -> PostEntry {
    PostEntry {
        is_even: id % 2 == 0,
        color: color(scene::palette(id as usize)),
        author: scene::feed_author(id).into(),
        time: scene::feed_time(id).into(),
        body: scene::feed_body(id).into(),
    }
}

fn list_rows(n: usize) -> ModelRc<ListEntry> {
    let rows: Vec<ListEntry> = (0..n)
        .map(|i| ListEntry {
            color: color(scene::palette(i)),
            title: scene::list_title(i).into(),
            subtitle: scene::list_subtitle(i).into(),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn box_state(i: usize, n: usize, frame: u64) -> BoxState {
    let state = scene::anim_box(i, n, frame);
    BoxState {
        x: state.x,
        y: state.y,
        opacity: state.opacity,
        color: color(state.color),
    }
}
