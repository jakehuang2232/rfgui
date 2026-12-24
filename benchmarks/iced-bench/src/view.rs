//! The widget tree of every scenario, rebuilt from the state on each update.

use bench_harness::scene;
use iced::widget::{
    button, column, container, keyed_column, pin, row, scrollable, space, stack, text, Column,
};
use iced::{border, Bottom, Center, Color, Element, Fill};

use std::collections::VecDeque;

use crate::{Bench, Card, Item, Message, Post, Scene, Setting, LIST_ID};

pub fn rgb(color: [u8; 3]) -> Color {
    Color::from_rgb8(color[0], color[1], color[2])
}

pub fn view(bench: &Bench) -> Element<'_, Message> {
    match &bench.scene {
        Scene::Min => container("Hello").padding(16).into(),
        Scene::Medium { settings } => medium(settings),
        Scene::List { items } => list(items),
        Scene::Partial { cells } => partial(*cells, scene::partial_active(bench.frame, *cells)),
        Scene::TextLayout { paragraphs } => text_layout(paragraphs),
        Scene::TextRecolor { rows } => text_recolor(rows, rgb(scene::recolor_color(bench.frame))),
        Scene::Anim { boxes } => anim(*boxes, bench.frame),
        Scene::Pages { settings, cards } => match scene::page(bench.frame) {
            scene::Page::Simple => simple_page(),
            scene::Page::Medium => medium(settings),
            scene::Page::Complex => complex_page(cards),
        },
        Scene::Table { rows } => table(rows),
        Scene::Feed { posts } => feed(posts),
        Scene::Split { items, paragraphs } => {
            split(items, paragraphs, scene::split_width(bench.frame))
        }
    }
}

/// A solid square with rounded corners.
fn swatch<'a>(size: f32, radius: f32, color: [u8; 3]) -> Element<'a, Message> {
    container(space())
        .width(size)
        .height(size)
        .style(move |_| container::background(rgb(color)).border(border::rounded(radius)))
        .into()
}

fn row_background(index: usize) -> Color {
    rgb(if index % 2 == 0 {
        scene::ROW_EVEN
    } else {
        scene::ROW_ODD
    })
}

fn medium(settings: &[Setting]) -> Element<'_, Message> {
    let header = container(text("Settings").size(20))
        .width(Fill)
        .height(40)
        .padding([0, 12])
        .align_y(Center);

    let rows = settings.iter().enumerate().map(|(i, setting)| {
        container(
            row![
                swatch(16.0, 3.0, scene::palette(i)),
                text(setting.label.as_str()).width(140),
                text(setting.description.as_str())
                    .color(rgb(scene::TEXT_DIM))
                    .width(Fill),
                button("Edit").on_press(Message::Pressed),
                button("Reset").on_press(Message::Pressed),
            ]
            .spacing(12)
            .padding([0, 12])
            .height(scene::MEDIUM_ROW_HEIGHT)
            .align_y(Center),
        )
        .style(move |_| container::background(row_background(i)))
        .into()
    });

    scrollable(Column::new().push(header).extend(rows))
        .width(Fill)
        .height(Fill)
        .into()
}

fn list(items: &[Item]) -> Element<'_, Message> {
    let rows = items.iter().enumerate().map(|(i, item)| {
        container(
            row![
                swatch(scene::LIST_ICON, 4.0, scene::palette(i)),
                column![
                    text(item.title.as_str()),
                    text(item.subtitle.as_str())
                        .size(12)
                        .color(rgb(scene::TEXT_DIM)),
                ],
                space::horizontal(),
                button("Open").on_press(Message::Pressed),
            ]
            .spacing(12)
            .padding([0, 12])
            .height(scene::LIST_ROW_HEIGHT)
            .align_y(Center),
        )
        .style(move |_| container::background(row_background(i)))
        .into()
    });

    scrollable(column(rows))
        .id(LIST_ID)
        .width(Fill)
        .height(Fill)
        .into()
}

fn partial<'a>(cells: usize, active: usize) -> Element<'a, Message> {
    let rows = (0..cells).step_by(scene::PARTIAL_COLUMNS).map(|start| {
        let end = (start + scene::PARTIAL_COLUMNS).min(cells);
        row((start..end).map(|i| {
            let color = rgb(if i == active {
                scene::CELL_ACTIVE
            } else {
                scene::CELL
            });
            container(space())
                .width(scene::PARTIAL_CELL)
                .height(scene::PARTIAL_CELL)
                .style(move |_| container::background(color))
                .into()
        }))
        .spacing(scene::PARTIAL_GAP)
        .into()
    });

    column(rows).spacing(scene::PARTIAL_GAP).padding(4).into()
}

fn text_layout(paragraphs: &[String]) -> Element<'_, Message> {
    let paragraphs = paragraphs
        .iter()
        .map(|paragraph| text(paragraph.as_str()).into());

    scrollable(column(paragraphs).spacing(8).padding(16))
        .width(Fill)
        .height(Fill)
        .into()
}

fn text_recolor(rows: &[String], color: Color) -> Element<'_, Message> {
    let rows = rows.iter().map(|row| {
        text(row.as_str())
            .color(color)
            .height(scene::RECOLOR_ROW_HEIGHT)
            .align_y(Center)
            .into()
    });

    scrollable(column(rows)).width(Fill).height(Fill).into()
}

fn anim<'a>(boxes: usize, frame: u64) -> Element<'a, Message> {
    let boxes = (0..boxes).map(|i| {
        let anim = scene::anim_box(i, boxes, frame);
        let color = Color {
            a: anim.opacity,
            ..rgb(anim.color)
        };
        pin(container(space())
            .width(scene::ANIM_BOX)
            .height(scene::ANIM_BOX)
            .style(move |_| container::background(color)))
        .x(anim.x)
        .y(anim.y)
        .into()
    });

    stack(boxes).width(Fill).height(Fill).into()
}

fn simple_page<'a>() -> Element<'a, Message> {
    column![
        text("Welcome").size(20),
        text("Pick a page to get started").color(rgb(scene::TEXT_DIM)),
        button("Get started").on_press(Message::Pressed),
    ]
    .spacing(12)
    .padding(24)
    .into()
}

fn card(i: usize, card: &Card) -> Element<'_, Message> {
    let header = row![
        swatch(scene::LIST_ICON, 4.0, scene::palette(i)),
        text(card.title.as_str()).width(Fill),
        button("View").on_press(Message::Pressed),
    ]
    .spacing(12)
    .align_y(Center);

    let bars = (0..scene::CARD_BARS).map(|bar| {
        container(space())
            .width(scene::CARD_BAR_WIDTH)
            .height(scene::card_bar(i, bar))
            .style(move |_| container::background(rgb(scene::palette(i))))
            .into()
    });

    let tags = scene::CARD_TAGS.into_iter().map(|tag| {
        container(text(tag).size(12))
            .padding([2, 6])
            .style(|_| container::background(rgb(scene::BUTTON)).border(border::rounded(4)))
            .into()
    });

    container(
        column![
            header,
            text(card.value.as_str()).size(20),
            row(bars)
                .spacing(4)
                .height(scene::CARD_CHART)
                .align_y(Bottom),
            row(tags).spacing(6),
        ]
        .spacing(8),
    )
    .width(scene::CARD_WIDTH)
    .padding(12)
    .style(|_| {
        container::background(rgb(scene::ROW_EVEN))
            .border(border::rounded(8).width(1).color(rgb(scene::BUTTON)))
    })
    .into()
}

fn complex_page(cards: &[Card]) -> Element<'_, Message> {
    let rows = cards
        .chunks(scene::CARD_COLUMNS)
        .enumerate()
        .map(|(r, cards)| {
            let start = r * scene::CARD_COLUMNS;
            row(cards.iter().enumerate().map(|(c, it)| card(start + c, it)))
                .spacing(12)
                .into()
        });

    scrollable(column(rows).spacing(12).padding(16))
        .width(Fill)
        .height(Fill)
        .into()
}

fn table(rows: &[scene::TableRow]) -> Element<'_, Message> {
    let header = row(scene::TABLE_COLUMNS
        .into_iter()
        .map(|(name, width)| text(name).color(rgb(scene::TEXT_DIM)).width(width).into()))
    .padding([0, 12])
    .height(scene::TABLE_ROW_HEIGHT)
    .align_y(Center);
    let rows = rows.iter().enumerate().map(|(i, line)| {
        let cells = scene::TABLE_COLUMNS.iter().zip(&line.cells).enumerate();
        let cells = cells.map(|(column, (&(_, width), content))| {
            let color = if column == 2 {
                line.change_color
            } else {
                scene::TEXT
            };
            text(content.as_str()).color(rgb(color)).width(width).into()
        });
        container(
            row(cells)
                .padding([0, 12])
                .height(scene::TABLE_ROW_HEIGHT)
                .align_y(Center),
        )
        .width(Fill)
        .style(move |_| container::background(row_background(i)))
        .into()
    });

    scrollable(Column::new().push(header).extend(rows))
        .width(Fill)
        .height(Fill)
        .into()
}

fn feed(posts: &VecDeque<Post>) -> Element<'_, Message> {
    let posts = posts.iter().map(|post| {
        let index = post.id as usize;
        let head = row![
            text(post.author.as_str()),
            text(post.time.as_str())
                .size(12)
                .color(rgb(scene::TEXT_DIM)),
        ]
        .spacing(8)
        .align_y(Center);
        let content = column![head, text(post.body.as_str())]
            .spacing(4)
            .width(Fill);
        let avatar = swatch(
            scene::FEED_AVATAR,
            scene::FEED_AVATAR / 2.0,
            scene::palette(index),
        );
        let row = container(row![avatar, content].spacing(12).padding([8, 12]))
            .style(move |_| container::background(row_background(index)));
        (post.id, row.into())
    });

    scrollable(keyed_column(posts))
        .width(Fill)
        .height(Fill)
        .into()
}

fn split<'a>(items: &'a [String], paragraphs: &'a [String], width: f32) -> Element<'a, Message> {
    let items = items.iter().enumerate().map(|(i, label)| {
        container(
            row![swatch(16.0, 3.0, scene::palette(i)), text(label.as_str()),]
                .spacing(12)
                .padding([0, 12])
                .height(scene::SPLIT_ITEM_HEIGHT)
                .align_y(Center),
        )
        .width(Fill)
        .style(move |_| container::background(row_background(i)))
        .into()
    });
    let divider = container(space())
        .width(scene::SPLIT_DIVIDER)
        .height(Fill)
        .style(|_| container::background(rgb(scene::BUTTON)));

    row![column(items).width(width), divider, text_layout(paragraphs)].into()
}
