//! The widget tree of every scenario, rebuilt from the state on each update.

use bench_harness::scene;
use iced::widget::{
    button, column, container, pin, row, scrollable, space, stack, text, Column,
};
use iced::{border, Center, Color, Element, Fill};

use crate::{Bench, Item, Message, Scene, Setting, LIST_ID};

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
    let paragraphs = paragraphs.iter().map(|paragraph| text(paragraph.as_str()).into());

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
