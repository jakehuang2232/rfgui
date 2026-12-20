//! Slint implementation of the cross-framework benchmark scenarios.
//!
//! The UI is declared in `ui/app.slint`, one window component per scenario.
//! This file fills the models and drives the per-frame state.
//!
//! Frame hook: the window's rendering notifier, state `BeforeRendering`. The
//! renderer calls it exactly once for every frame it draws, before it walks
//! the item tree, so properties and model rows set there are what that frame
//! shows. The one exception is `ListView`: Slint creates and places its rows
//! before the notifier runs, so a scroll offset set in frame `k` moves the
//! rows in frame `k + 1`. The work per frame is the same.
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
        other => unsupported(&format!("unknown scenario `{other}`")),
    }
}

/// Shows `ui` and runs the event loop.
///
/// `update` receives the index of the frame that is about to be drawn and
/// sets the state for it. With `keep_drawing` the window asks for another
/// frame after every frame, so ticks keep coming even when nothing changes.
fn run<C: ComponentHandle + 'static>(
    ui: C,
    keep_drawing: bool,
    mut update: impl FnMut(&C, u64) + 'static,
) -> Result<(), slint::PlatformError> {
    let weak = ui.as_weak();
    ui.window()
        .set_rendering_notifier(move |state, _| {
            if !matches!(state, RenderingState::BeforeRendering) {
                return;
            }
            let tick = bench_harness::tick();
            let Some(ui) = weak.upgrade() else { return };
            update(&ui, tick.frame);
            if keep_drawing {
                ui.window().request_redraw();
            }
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

fn medium_window(n: usize) -> Result<MediumWindow, slint::PlatformError> {
    let ui = MediumWindow::new()?;
    let rows: Vec<SettingEntry> = (0..n)
        .map(|i| SettingEntry {
            color: color(scene::palette(i)),
            label: scene::medium_label(i).into(),
            description: scene::medium_description(i).into(),
        })
        .collect();
    ui.set_rows(ModelRc::new(VecModel::from(rows)));
    Ok(ui)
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
