//! Iced implementation of the framework benchmark scenarios.
//!
//! See `benchmarks/README.md` for the scenario specification. The app is a
//! plain Elm-style Iced application: `Bench` is the state, `update` advances
//! it by one frame on every `window::frames()` message, and `view` rebuilds
//! the widget tree from it.

mod view;

use bench_harness::scene;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::{event, theme, window, Event, Settings, Subscription, Task, Theme};

/// Id of the scrollable that `list` scrolls programmatically.
pub const LIST_ID: &str = "list";

#[derive(Debug, Clone)]
pub enum Message {
    /// The window was redrawn; start producing the next frame.
    Frame,
    /// A button was pressed. Buttons do nothing.
    Pressed,
}

pub struct Setting {
    pub label: String,
    pub description: String,
}

pub struct Item {
    pub title: String,
    pub subtitle: String,
}

/// The model of the running scenario.
pub enum Scene {
    Min,
    /// `medium` and `idle`.
    Medium { settings: Vec<Setting> },
    List { items: Vec<Item> },
    Partial { cells: usize },
    TextLayout { paragraphs: Vec<String> },
    TextRecolor { rows: Vec<String> },
    Anim { boxes: usize },
}

pub struct Bench {
    pub scene: Scene,
    /// Index of the frame the state describes, from `Tick::frame`.
    pub frame: u64,
    /// `idle` asks for no frames of its own.
    idle: bool,
}

fn unsupported(reason: &str) -> ! {
    eprintln!("unsupported: {reason}");
    std::process::exit(3);
}

fn main() -> iced::Result {
    let config = bench_harness::init("iced");
    if std::env::var_os("BENCH_ICED_LOG").is_some() {
        renderer_log::install();
    }

    match (config.scenario.as_str(), config.variant.as_str()) {
        ("min" | "medium" | "idle" | "partial" | "text-layout" | "text-recolor" | "anim", "") => {}
        ("list", "" | "full") => {}
        ("list", "virtual") => unsupported(
            "iced 0.14 ships no virtual list widget; `lazy` only memoizes a subtree and \
             `sensor` only reports visibility",
        ),
        (scenario, variant) => {
            eprintln!("unknown scenario `{scenario}` with variant `{variant}`");
            std::process::exit(2);
        }
    }

    iced::application(boot, update, view::view)
        .title("bench-iced")
        .window_size((bench_harness::WINDOW_WIDTH, bench_harness::WINDOW_HEIGHT))
        .settings(Settings {
            default_text_size: 14.into(),
            ..Settings::default()
        })
        .theme(Theme::Dark)
        .style(|_, _| theme::Style {
            background_color: view::rgb(scene::BACKGROUND),
            text_color: view::rgb(scene::TEXT),
        })
        .subscription(subscription)
        .run()
}

fn boot() -> Bench {
    let config = bench_harness::config();
    let n = config.n;
    let scene = match config.scenario.as_str() {
        "min" => Scene::Min,
        "medium" | "idle" => Scene::Medium {
            settings: (0..n)
                .map(|i| Setting {
                    label: scene::medium_label(i),
                    description: scene::medium_description(i),
                })
                .collect(),
        },
        "list" => Scene::List {
            items: (0..n)
                .map(|i| Item {
                    title: scene::list_title(i),
                    subtitle: scene::list_subtitle(i),
                })
                .collect(),
        },
        "partial" => Scene::Partial { cells: n },
        "text-layout" => Scene::TextLayout {
            paragraphs: (0..n).map(scene::paragraph).collect(),
        },
        "text-recolor" => Scene::TextRecolor {
            rows: (0..n).map(scene::recolor_text).collect(),
        },
        "anim" => Scene::Anim { boxes: n },
        other => unreachable!("scenario `{other}` was validated in main"),
    };
    let idle = config.scenario == "idle";
    // The first frame starts being produced here: Iced draws the booted
    // state before any message arrives. Every later frame starts at the
    // `Message::Frame` that follows the previous redraw.
    let frame = if idle { 0 } else { bench_harness::tick().frame };
    Bench { scene, frame, idle }
}

fn update(bench: &mut Bench, message: Message) -> Task<Message> {
    match message {
        Message::Frame => {
            bench.frame = bench_harness::tick().frame;
            if let Scene::List { items } = &bench.scene {
                return operation::scroll_to(
                    LIST_ID,
                    AbsoluteOffset {
                        x: 0.0,
                        y: scene::list_scroll_offset(bench.frame, items.len()),
                    },
                );
            }
            Task::none()
        }
        Message::Pressed => Task::none(),
    }
}

fn subscription(bench: &Bench) -> Subscription<Message> {
    if bench.idle {
        // Count the frames Iced produces without asking for any: a message
        // would make Iced redraw, so the listener never produces one.
        event::listen_raw(|event, _status, _window| {
            if let Event::Window(window::Event::RedrawRequested(_)) = event {
                bench_harness::tick();
            }
            None
        })
    } else {
        // One message per redraw. Handling it makes Iced rebuild the view
        // and redraw, which produces the next message.
        window::frames().map(|_| Message::Frame)
    }
}

/// Prints what the renderer logs about itself, to check which backend ran.
mod renderer_log {
    struct Stderr;

    impl log::Log for Stderr {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.target().starts_with("iced") || metadata.level() <= log::Level::Warn
        }

        fn log(&self, record: &log::Record<'_>) {
            if self.enabled(record.metadata()) {
                eprintln!("[{} {}] {}", record.level(), record.target(), record.args());
            }
        }

        fn flush(&self) {}
    }

    pub fn install() {
        log::set_logger(&Stderr).expect("no other logger");
        log::set_max_level(log::LevelFilter::Info);
    }
}
