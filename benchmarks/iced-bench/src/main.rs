//! Iced implementation of the framework benchmark scenarios.
//!
//! See `benchmarks/README.md` for the scenario specification. The app is a
//! plain Elm-style Iced application: `Bench` is the state, `update` advances
//! it by one frame on every `window::frames()` message, and `view` rebuilds
//! the widget tree from it.

mod view;

use bench_harness::scene;
use std::collections::VecDeque;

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

/// The texts of a dashboard card.
pub struct Card {
    pub title: String,
    pub value: String,
}

pub struct Post {
    pub id: u64,
    pub author: String,
    pub time: String,
    pub body: String,
}

impl Post {
    fn new(id: u64) -> Self {
        Self {
            id,
            author: scene::feed_author(id),
            time: scene::feed_time(id),
            body: scene::feed_body(id),
        }
    }
}

/// The model of the running scenario.
pub enum Scene {
    Min,
    /// `medium` and `idle`.
    Medium {
        settings: Vec<Setting>,
    },
    List {
        items: Vec<Item>,
    },
    Partial {
        cells: usize,
    },
    TextLayout {
        paragraphs: Vec<String>,
    },
    TextRecolor {
        rows: Vec<String>,
    },
    Anim {
        boxes: usize,
    },
    Pages {
        settings: Vec<Setting>,
        cards: Vec<Card>,
    },
    Table {
        rows: Vec<scene::TableRow>,
    },
    /// Newest first.
    Feed {
        posts: VecDeque<Post>,
    },
    Split {
        items: Vec<String>,
        paragraphs: Vec<String>,
    },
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
        (
            "min" | "medium" | "idle" | "partial" | "text-layout" | "text-recolor" | "anim"
            | "pages" | "table" | "feed" | "split",
            "",
        ) => {}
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

fn settings(n: usize) -> Vec<Setting> {
    (0..n)
        .map(|i| Setting {
            label: scene::medium_label(i),
            description: scene::medium_description(i),
        })
        .collect()
}

fn boot() -> Bench {
    let config = bench_harness::config();
    let n = config.n;
    let scene = match config.scenario.as_str() {
        "min" => Scene::Min,
        "medium" | "idle" => Scene::Medium {
            settings: settings(n),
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
        "pages" => Scene::Pages {
            settings: settings(scene::MEDIUM_ROWS),
            cards: (0..n)
                .map(|i| Card {
                    title: scene::list_title(i),
                    value: scene::card_value(i),
                })
                .collect(),
        },
        "table" => Scene::Table {
            rows: (0..n)
                .map(|i| scene::table_row(i, scene::table_version(i, 0)))
                .collect(),
        },
        "feed" => Scene::Feed {
            posts: (0..=scene::feed_newest(0, n))
                .rev()
                .map(Post::new)
                .collect(),
        },
        "split" => Scene::Split {
            items: (0..scene::SPLIT_ITEMS).map(scene::medium_label).collect(),
            paragraphs: (0..n).map(scene::paragraph).collect(),
        },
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
            match &mut bench.scene {
                Scene::List { items } => {
                    return operation::scroll_to(
                        LIST_ID,
                        AbsoluteOffset {
                            x: 0.0,
                            y: scene::list_scroll_offset(bench.frame, items.len()),
                        },
                    );
                }
                Scene::Table { rows } => {
                    for i in scene::table_changes(rows.len(), bench.frame) {
                        rows[i] = scene::table_row(i, scene::table_version(i, bench.frame));
                    }
                }
                Scene::Feed { posts } => {
                    let newest = scene::feed_newest(bench.frame, posts.len());
                    posts.pop_back();
                    posts.push_front(Post::new(newest));
                }
                _ => {}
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
