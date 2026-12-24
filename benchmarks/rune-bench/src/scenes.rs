//! The scenarios of `benchmarks/README.md` as a plain Rune app: `State` is the
//! application state, `poll` advances it by one frame, and `view` builds the
//! element tree from it.

use std::borrow::Cow;
use std::collections::VecDeque;

use bench_harness::scene::*;
use bench_harness::Config;
use rune::{col, el, row, text, Color, Cx, El, GrowthSpec, ScrollSpec, TextStyle, Tx};
use rune_kit::{Button, Kit};

/// Key of the viewport that `list` scrolls.
const LIST_KEY: &str = "list";

const BODY: TextStyle = TextStyle::new(14.0, 400.0);
const SMALL: TextStyle = TextStyle::new(12.0, 400.0);
const HEADER: TextStyle = TextStyle::new(20.0, 400.0);

/// The content of the running scenario.
enum Scene {
    Min,
    /// `medium` and `idle`: label and description of each row.
    Medium(Vec<(String, String)>),
    /// Title and subtitle of each row.
    List {
        rows: Vec<(String, String)>,
        is_virtual: bool,
    },
    Partial(usize),
    TextLayout(Vec<String>),
    TextRecolor(Vec<String>),
    Anim(usize),
    Pages {
        settings: Vec<(String, String)>,
        /// Title and value of each card.
        cards: Vec<(String, String)>,
    },
    Table(Vec<TableRow>),
    /// Newest first.
    Feed(VecDeque<Post>),
    Split {
        items: Vec<String>,
        paragraphs: Vec<String>,
    },
}

struct Post {
    id: u64,
    author: String,
    time: String,
    body: String,
}

impl Post {
    fn new(id: u64) -> Self {
        Self {
            id,
            author: feed_author(id),
            time: feed_time(id),
            body: feed_body(id),
        }
    }
}

pub struct State {
    scene: Scene,
    kit: Kit,
    /// Starts the next frame and says its index.
    next_frame: fn() -> u64,
    /// Index of the frame the state describes.
    frame: u64,
    /// Clock of the last `poll`, to count a frame once however often it polls.
    polled_at: Option<f64>,
}

impl State {
    pub fn new(config: &Config, next_frame: fn() -> u64) -> Self {
        Self {
            scene: scene_of(config),
            kit: Kit::neutral(true),
            next_frame,
            frame: 0,
            polled_at: None,
        }
    }
}

fn color([r, g, b]: [u8; 3]) -> Color {
    Color::srgb_u8(r, g, b)
}

fn row_background(i: usize) -> Color {
    color(if i % 2 == 0 { ROW_EVEN } else { ROW_ODD })
}

fn body(content: &str) -> El {
    text(content).font(BODY).color(color(TEXT))
}

fn button(kit: &Kit, label: &str) -> El {
    Button::new(label).on_press(|_: &mut State| {}).build(kit)
}

fn scroller() -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
}

fn medium_row(kit: &Kit, i: usize, label: &str, description: &str) -> El {
    row()
        .h(MEDIUM_ROW_HEIGHT)
        .items_center()
        .gap(12.0)
        .px(12.0)
        .fill(row_background(i))
        .child(el().size(16.0, 16.0).radius(3.0).fill(color(palette(i))))
        .child(body(label).w(140.0))
        .child(body(description).color(color(TEXT_DIM)).grow(1.0))
        .child(button(kit, "Edit"))
        .child(button(kit, "Reset"))
}

fn medium_page(kit: &Kit, rows: &[(String, String)]) -> El {
    scroller()
        .child(
            row()
                .h(40.0)
                .items_center()
                .px(12.0)
                .child(body("Settings").font(HEADER)),
        )
        .children(
            rows.iter()
                .enumerate()
                .map(|(i, (label, description))| medium_row(kit, i, label, description)),
        )
}

fn list_row(kit: &Kit, i: usize, title: &str, subtitle: &str) -> El {
    let icon = el().size(LIST_ICON, LIST_ICON).radius(4.0);
    let labels = col()
        .child(body(title))
        .child(text(subtitle).font(SMALL).color(color(TEXT_DIM)));
    row()
        .h(LIST_ROW_HEIGHT)
        .items_center()
        .gap(12.0)
        .px(12.0)
        .fill(row_background(i))
        .child(icon.fill(color(palette(i))))
        .child(labels)
        .child(el().grow(1.0))
        .child(button(kit, "Open"))
}

fn virtual_rows(count: usize) -> El {
    col().growth(GrowthSpec::default()).virtual_rows(
        count,
        LIST_ROW_HEIGHT,
        |_: &State, i| Cow::Owned(i.to_string()),
        |state: &State, i| {
            let Scene::List { rows, .. } = &state.scene else {
                unreachable!("only `list` has virtual rows");
            };
            list_row(&state.kit, i, &rows[i].0, &rows[i].1)
        },
    )
}

fn partial_grid(n: usize, active: usize) -> El {
    let cells = |row_index: usize| {
        let start = row_index * PARTIAL_COLUMNS;
        (start..(start + PARTIAL_COLUMNS).min(n)).map(move |i| {
            el().size(PARTIAL_CELL, PARTIAL_CELL)
                .fill(color(if i == active { CELL_ACTIVE } else { CELL }))
        })
    };
    col().padding(4.0).gap(PARTIAL_GAP).children(
        (0..n.div_ceil(PARTIAL_COLUMNS)).map(|i| row().gap(PARTIAL_GAP).children(cells(i))),
    )
}

fn anim_box_view(i: usize, n: usize, frame: u64) -> El {
    let b = anim_box(i, n, frame);
    el().absolute(b.x, b.y)
        .size(ANIM_BOX, ANIM_BOX)
        .fill(color(b.color))
        .opacity(b.opacity)
}

fn text_page(paragraphs: &[String]) -> El {
    scroller().child(
        col()
            .padding(16.0)
            .gap(8.0)
            .children(paragraphs.iter().map(|paragraph| body(paragraph).wrap())),
    )
}

fn simple_page(kit: &Kit) -> El {
    col()
        .padding(24.0)
        .gap(12.0)
        .items_start()
        .child(body("Welcome").font(HEADER))
        .child(body("Pick a page to get started").color(color(TEXT_DIM)))
        .child(button(kit, "Get started"))
}

fn card(kit: &Kit, i: usize, title: &str, value: &str) -> El {
    let icon = el().size(LIST_ICON, LIST_ICON).radius(4.0);
    let header = row()
        .items_center()
        .gap(12.0)
        .child(icon.fill(color(palette(i))))
        .child(body(title).grow(1.0))
        .child(button(kit, "View"));
    let bars = (0..CARD_BARS).map(|bar| {
        el().size(CARD_BAR_WIDTH, card_bar(i, bar))
            .fill(color(palette(i)))
    });
    let tags = CARD_TAGS.into_iter().map(|tag| {
        el().px(6.0)
            .py(2.0)
            .radius(4.0)
            .fill(color(BUTTON))
            .child(body(tag).font(SMALL))
    });
    col()
        .w(CARD_WIDTH)
        .padding(12.0)
        .gap(8.0)
        .fill(color(ROW_EVEN))
        .border(1.0, color(BUTTON))
        .radius(8.0)
        .child(header)
        .child(body(value).font(HEADER))
        .child(row().h(CARD_CHART).items_end().gap(4.0).children(bars))
        .child(row().gap(6.0).children(tags))
}

fn complex_page(kit: &Kit, cards: &[(String, String)]) -> El {
    let rows = cards.chunks(CARD_COLUMNS).enumerate().map(|(r, cards)| {
        let start = r * CARD_COLUMNS;
        row().gap(12.0).children(
            cards
                .iter()
                .enumerate()
                .map(|(c, (title, value))| card(kit, start + c, title, value)),
        )
    });
    scroller().child(col().padding(16.0).gap(12.0).children(rows))
}

fn table_page(rows: &[TableRow]) -> El {
    let line = || row().h(TABLE_ROW_HEIGHT).items_center().px(12.0);
    let header = TABLE_COLUMNS
        .into_iter()
        .map(|(name, width)| body(name).color(color(TEXT_DIM)).w(width));
    scroller()
        .child(line().children(header))
        .children(rows.iter().enumerate().map(|(i, figures)| {
            let cells = TABLE_COLUMNS.iter().zip(&figures.cells).enumerate();
            line().fill(row_background(i)).children(cells.map(
                |(column, (&(_, width), content))| {
                    let ink = if column == 2 {
                        figures.change_color
                    } else {
                        TEXT
                    };
                    body(content).color(color(ink)).w(width)
                },
            ))
        }))
}

fn feed_row(post: &Post) -> El {
    let index = post.id as usize;
    let head = row()
        .items_center()
        .gap(8.0)
        .child(body(&post.author))
        .child(text(post.time.as_str()).font(SMALL).color(color(TEXT_DIM)));
    row()
        .key(post.id.to_string())
        .items_start()
        .gap(12.0)
        .px(12.0)
        .py(8.0)
        .fill(row_background(index))
        .child(
            el().size(FEED_AVATAR, FEED_AVATAR)
                .radius(FEED_AVATAR / 2.0)
                .fill(color(palette(index))),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(head)
                .child(body(&post.body).wrap()),
        )
}

fn split_page(items: &[String], paragraphs: &[String], width: f32) -> El {
    let items = items.iter().enumerate().map(|(i, label)| {
        row()
            .h(SPLIT_ITEM_HEIGHT)
            .items_center()
            .gap(12.0)
            .px(12.0)
            .fill(row_background(i))
            .child(el().size(16.0, 16.0).radius(3.0).fill(color(palette(i))))
            .child(body(label))
    });
    row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(col().w(width).children(items))
        .child(el().w(SPLIT_DIVIDER).h_full().fill(color(BUTTON)))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .child(text_page(paragraphs)),
        )
}

pub fn view(state: &State, _: &mut Cx<State>) -> El {
    let kit = &state.kit;
    let content = match &state.scene {
        Scene::Min => el().padding(16.0).child(body("Hello")),
        Scene::Medium(rows) => medium_page(kit, rows),
        Scene::List { rows, is_virtual } => {
            let viewport = scroller().key(LIST_KEY);
            if *is_virtual {
                viewport.child(virtual_rows(rows.len()))
            } else {
                viewport.children(
                    rows.iter()
                        .enumerate()
                        .map(|(i, (title, subtitle))| list_row(kit, i, title, subtitle)),
                )
            }
        }
        Scene::Partial(n) => partial_grid(*n, partial_active(state.frame, *n)),
        Scene::TextLayout(paragraphs) => text_page(paragraphs),
        Scene::TextRecolor(rows) => {
            let ink = color(recolor_color(state.frame));
            scroller().children(
                rows.iter()
                    .map(|content| row().h(RECOLOR_ROW_HEIGHT).child(body(content).color(ink))),
            )
        }
        Scene::Anim(n) => el()
            .w_full()
            .grow(1.0)
            .children((0..*n).map(|i| anim_box_view(i, *n, state.frame))),
        Scene::Pages { settings, cards } => match page(state.frame) {
            Page::Simple => simple_page(kit),
            Page::Medium => medium_page(kit, settings),
            Page::Complex => complex_page(kit, cards),
        },
        Scene::Table(rows) => table_page(rows),
        Scene::Feed(posts) => scroller().children(posts.iter().map(feed_row)),
        Scene::Split { items, paragraphs } => {
            split_page(items, paragraphs, split_width(state.frame))
        }
    };
    col()
        .w_full()
        .h_full()
        .fill(color(BACKGROUND))
        .child(content)
}

/// Runs at the start of every frame, before the view.
pub fn poll(state: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if state.polled_at.replace(clock) == Some(clock) {
        return false;
    }
    state.frame = (state.next_frame)();
    // A deadline already past asks for the next frame.
    tx.wake_at(clock);
    // Changes spring to their new value by default; every frame's state is
    // meant to be on screen in that frame.
    tx.instant();
    let frame = state.frame;
    match &mut state.scene {
        Scene::List { rows, .. } => {
            tx.scroll_to_y(LIST_KEY, list_scroll_offset(frame, rows.len()));
            // The view reads nothing that changed.
            return false;
        }
        Scene::Table(rows) => {
            for i in table_changes(rows.len(), frame) {
                rows[i] = table_row(i, table_version(i, frame));
            }
        }
        Scene::Feed(posts) if frame > 0 => {
            let newest = feed_newest(frame, posts.len());
            posts.pop_back();
            posts.push_front(Post::new(newest));
        }
        _ => {}
    }
    true
}

fn settings(n: usize) -> Vec<(String, String)> {
    (0..n)
        .map(|i| (medium_label(i), medium_description(i)))
        .collect()
}

fn scene_of(config: &Config) -> Scene {
    let n = config.n;
    match (config.scenario.as_str(), config.variant.as_str()) {
        ("min", "") => Scene::Min,
        ("medium" | "idle", "") => Scene::Medium(settings(n)),
        ("list", variant @ ("" | "full" | "virtual")) => Scene::List {
            rows: (0..n).map(|i| (list_title(i), list_subtitle(i))).collect(),
            is_virtual: variant == "virtual",
        },
        ("partial", "") => Scene::Partial(n),
        ("text-layout", "") => Scene::TextLayout((0..n).map(paragraph).collect()),
        ("text-recolor", "") => Scene::TextRecolor((0..n).map(recolor_text).collect()),
        ("anim", "") => Scene::Anim(n),
        ("pages", "") => Scene::Pages {
            settings: settings(MEDIUM_ROWS),
            cards: (0..n).map(|i| (list_title(i), card_value(i))).collect(),
        },
        ("table", "") => Scene::Table((0..n).map(|i| table_row(i, table_version(i, 0))).collect()),
        ("feed", "") => Scene::Feed((0..=feed_newest(0, n)).rev().map(Post::new).collect()),
        ("split", "") => Scene::Split {
            items: (0..SPLIT_ITEMS).map(medium_label).collect(),
            paragraphs: (0..n).map(paragraph).collect(),
        },
        (scenario, variant) => {
            eprintln!("unknown scenario `{scenario}` with variant `{variant}`");
            std::process::exit(2);
        }
    }
}
