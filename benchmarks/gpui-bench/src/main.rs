//! GPUI implementation of the cross-framework benchmark scenarios.
//!
//! See `benchmarks/README.md` for the scenario definitions. Every scenario is
//! one root view; `render` calls `bench_harness::tick()` once per frame and
//! derives all per-frame state from the returned frame index.

use bench_harness::scene::*;
use bench_harness::{Config, WINDOW_HEIGHT, WINDOW_WIDTH};
use gpui::{
    div, point, prelude::*, px, rgb, size, uniform_list, AnyElement, App, Bounds, Context, Div,
    QuitMode, Rgba, ScrollHandle, Stateful, TitlebarOptions, UniformListScrollHandle, Window,
    WindowBounds, WindowOptions,
};

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    Min,
    Medium,
    Idle,
    ListFull,
    ListVirtual,
    Partial,
    TextLayout,
    TextRecolor,
    Anim,
}

fn color(c: [u8; 3]) -> Rgba {
    rgb(((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32)
}

fn row_background(i: usize) -> Rgba {
    color(if i % 2 == 0 { ROW_EVEN } else { ROW_ODD })
}

/// GPUI core has no push button widget, so this is the rounded rectangle the
/// spec asks for, with a click handler that does nothing.
fn button(id: (&'static str, usize), label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(10.))
        .py(px(4.))
        .rounded(px(4.))
        .bg(color(BUTTON))
        .hover(|style| style.bg(color(BUTTON_HOVER)))
        .on_click(|_, _, _| {})
        .child(label)
}

fn medium_row(i: usize) -> Div {
    div()
        .h(px(MEDIUM_ROW_HEIGHT))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .px(px(12.))
        .bg(row_background(i))
        .child(
            div()
                .flex_none()
                .size(px(16.))
                .rounded(px(3.))
                .bg(color(palette(i))),
        )
        .child(div().flex_none().w(px(140.)).child(medium_label(i)))
        .child(
            div()
                .flex_1()
                .text_color(color(TEXT_DIM))
                .child(medium_description(i)),
        )
        .child(button(("edit", i), "Edit"))
        .child(button(("reset", i), "Reset"))
}

fn medium_page(n: usize) -> AnyElement {
    div()
        .id("scroll")
        .size_full()
        .overflow_y_scroll()
        .child(
            div()
                .h(px(40.))
                .flex()
                .items_center()
                .px(px(12.))
                .text_size(px(20.))
                .child("Settings"),
        )
        .children((0..n).map(medium_row))
        .into_any_element()
}

fn list_row(i: usize) -> Div {
    div()
        .h(px(LIST_ROW_HEIGHT))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .px(px(12.))
        .bg(row_background(i))
        .child(
            div()
                .flex_none()
                .size(px(LIST_ICON))
                .rounded(px(4.))
                .bg(color(palette(i))),
        )
        .child(
            div().flex().flex_col().child(list_title(i)).child(
                div()
                    .text_size(px(12.))
                    .text_color(color(TEXT_DIM))
                    .child(list_subtitle(i)),
            ),
        )
        .child(div().flex_1())
        .child(button(("open", i), "Open"))
}

fn partial_grid(n: usize, active: usize) -> AnyElement {
    let rows = n.div_ceil(PARTIAL_COLUMNS);
    div()
        .size_full()
        .p(px(4.))
        .flex()
        .flex_col()
        .gap(px(PARTIAL_GAP))
        .children((0..rows).map(|row| {
            let start = row * PARTIAL_COLUMNS;
            let end = (start + PARTIAL_COLUMNS).min(n);
            div()
                .flex_none()
                .flex()
                .flex_row()
                .gap(px(PARTIAL_GAP))
                .children((start..end).map(|i| {
                    div()
                        .flex_none()
                        .size(px(PARTIAL_CELL))
                        .bg(color(if i == active { CELL_ACTIVE } else { CELL }))
                }))
        }))
        .into_any_element()
}

fn text_layout_page(n: usize) -> AnyElement {
    div()
        .id("scroll")
        .size_full()
        .overflow_y_scroll()
        .child(
            div()
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .children((0..n).map(|i| div().child(paragraph(i)))),
        )
        .into_any_element()
}

fn text_recolor_page(n: usize, frame: u64) -> AnyElement {
    let text_color = color(recolor_color(frame));
    div()
        .id("scroll")
        .size_full()
        .overflow_y_scroll()
        .children((0..n).map(|i| {
            div()
                .h(px(RECOLOR_ROW_HEIGHT))
                .text_color(text_color)
                .child(recolor_text(i))
        }))
        .into_any_element()
}

fn anim_page(n: usize, frame: u64) -> AnyElement {
    div()
        .size_full()
        .relative()
        .children((0..n).map(|i| {
            let b = anim_box(i, n, frame);
            div()
                .absolute()
                .left(px(b.x))
                .top(px(b.y))
                .size(px(ANIM_BOX))
                .bg(color(b.color))
                .opacity(b.opacity)
        }))
        .into_any_element()
}

struct Bench {
    scenario: Scenario,
    n: usize,
    /// Scroll position of `list --variant full`.
    scroll: ScrollHandle,
    /// Scroll position of `list --variant virtual`.
    uniform_scroll: UniformListScrollHandle,
}

impl Render for Bench {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // The root view is rendered exactly once per window draw, so this is
        // one tick per frame GPUI produces.
        let frame = bench_harness::tick().frame;
        if self.scenario != Scenario::Idle {
            // Notify this view again on the next display frame.
            window.request_animation_frame();
        }
        let n = self.n;

        let content = match self.scenario {
            Scenario::Min => div().p(px(16.)).child("Hello").into_any_element(),
            Scenario::Medium | Scenario::Idle => medium_page(n),
            Scenario::ListFull => {
                // GPUI scroll offsets are the content's position relative to
                // the viewport, so scrolling down is a negative y.
                self.scroll
                    .set_offset(point(px(0.), px(-list_scroll_offset(frame, n))));
                div()
                    .id("scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children((0..n).map(list_row))
                    .into_any_element()
            }
            Scenario::ListVirtual => {
                self.uniform_scroll
                    .0
                    .borrow()
                    .base_handle
                    .set_offset(point(px(0.), px(-list_scroll_offset(frame, n))));
                uniform_list("list", n, |range, _window, _cx| {
                    range.map(list_row).collect::<Vec<_>>()
                })
                .track_scroll(&self.uniform_scroll)
                .size_full()
                .into_any_element()
            }
            Scenario::Partial => partial_grid(n, partial_active(frame, n)),
            Scenario::TextLayout => text_layout_page(n),
            Scenario::TextRecolor => text_recolor_page(n, frame),
            Scenario::Anim => anim_page(n, frame),
        };

        div()
            .size_full()
            .bg(color(BACKGROUND))
            .text_color(color(TEXT))
            .text_size(px(14.))
            .child(content)
    }
}

fn scenario_of(config: &Config) -> Scenario {
    match (config.scenario.as_str(), config.variant.as_str()) {
        ("min", _) => Scenario::Min,
        ("medium", _) => Scenario::Medium,
        ("idle", _) => Scenario::Idle,
        ("list", "" | "full") => Scenario::ListFull,
        ("list", "virtual") => Scenario::ListVirtual,
        ("partial", _) => Scenario::Partial,
        ("text-layout", _) => Scenario::TextLayout,
        ("text-recolor", _) => Scenario::TextRecolor,
        ("anim", _) => Scenario::Anim,
        (scenario, variant) => {
            eprintln!("unknown scenario `{scenario}` (variant `{variant}`)");
            std::process::exit(2);
        }
    }
}

fn main() {
    let config = bench_harness::init("gpui");
    let scenario = scenario_of(config);
    let n = config.n;

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)), cx);
            let open = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("bench-gpui".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |_window, cx| {
                    cx.new(|_| Bench {
                        scenario,
                        n,
                        scroll: ScrollHandle::new(),
                        uniform_scroll: UniformListScrollHandle::new(),
                    })
                },
            );
            // Opening is asynchronous in GPUI 0.3; fail loudly instead of
            // leaving a process with no window and no ticks.
            cx.spawn(async move |_cx| {
                if let Err(error) = open.await {
                    eprintln!("failed to open window: {error:#}");
                    std::process::exit(1);
                }
            })
            .detach();
            cx.activate(true);
        });
}
