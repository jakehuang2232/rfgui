//! The benchmark scenarios as RFGUI components.

use bench_harness::scene;
use rfgui::style::{
    Align, Color, Layout, Length, Padding, Position, ScrollDirection, Transform, Translate, flex,
};
use rfgui::ui::{RsxNode, component, global_state, rsx};
use rfgui::view::{Element, Text};
use rfgui_components::{Button, ButtonSize, VirtualList, VirtualRowBuilder};
use std::rc::Rc;

/// Index of the frame being produced. The host sets it before every frame of
/// a scenario whose content changes.
#[derive(Clone, PartialEq)]
pub struct Frame(pub u64);

pub(crate) fn frame() -> u64 {
    global_state(|| Frame(0)).get().0
}

fn rgb(color: [u8; 3]) -> Color {
    Color::rgb(color[0], color[1], color[2])
}

fn row_background(index: usize) -> Color {
    rgb(if index % 2 == 0 {
        scene::ROW_EVEN
    } else {
        scene::ROW_ODD
    })
}

/// Fills the window and sets the text defaults every scenario inherits.
#[component]
pub fn Root(children: Vec<RsxNode>) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            font_size: 14.0,
            color: rgb(scene::TEXT),
        }}>
            {children}
        </Element>
    }
}

#[component]
pub fn Min() -> RsxNode {
    rsx! {
        <Element style={{ padding: Padding::uniform(Length::px(16.0)) }}>
            <Text>Hello</Text>
        </Element>
    }
}

#[component]
fn MediumRow(index: usize) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::px(scene::MEDIUM_ROW_HEIGHT),
            layout: Layout::flex().row().align(Align::Center),
            gap: Length::px(12.0),
            padding: Padding::new().x(Length::px(12.0)),
            background: row_background(index),
        }}>
            <Element style={{
                width: Length::px(16.0),
                height: Length::px(16.0),
                flex: flex().shrink(0.0),
                background: rgb(scene::palette(index)),
                border_radius: Length::px(3.0),
            }} />
            <Element style={{ width: Length::px(140.0), flex: flex().shrink(0.0) }}>
                <Text>{scene::medium_label(index)}</Text>
            </Element>
            <Element style={{
                flex: flex().grow(1.0).shrink(1.0),
                min_width: Length::Zero,
                color: rgb(scene::TEXT_DIM),
            }}>
                <Text>{scene::medium_description(index)}</Text>
            </Element>
            <Button size={Some(ButtonSize::Small)}>Edit</Button>
            <Button size={Some(ButtonSize::Small)}>Reset</Button>
        </Element>
    }
}

#[component]
pub fn Medium() -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: ScrollDirection::Vertical,
        }}>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(40.0),
                layout: Layout::flex().row().align(Align::Center),
                padding: Padding::new().x(Length::px(12.0)),
                font_size: 20.0,
            }}>
                <Text>Settings</Text>
            </Element>
            {(0..scene::MEDIUM_ROWS)
                .map(|index| rsx! { <MediumRow key={index} index={index} /> })
                .collect::<Vec<_>>()}
        </Element>
    }
}

#[component]
fn ListRow(index: usize) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::px(scene::LIST_ROW_HEIGHT),
            layout: Layout::flex().row().align(Align::Center),
            gap: Length::px(12.0),
            padding: Padding::new().x(Length::px(12.0)),
            background: row_background(index),
        }}>
            <Element style={{
                width: Length::px(scene::LIST_ICON),
                height: Length::px(scene::LIST_ICON),
                flex: flex().shrink(0.0),
                background: rgb(scene::palette(index)),
                border_radius: Length::px(4.0),
            }} />
            <Element style={{ layout: Layout::flow().column().no_wrap() }}>
                <Text>{scene::list_title(index)}</Text>
                <Text style={{ font_size: 12.0, color: rgb(scene::TEXT_DIM) }}>
                    {scene::list_subtitle(index)}
                </Text>
            </Element>
            <Element style={{ flex: flex().grow(1.0).shrink(1.0), min_width: Length::Zero }} />
            <Button size={Some(ButtonSize::Small)}>Open</Button>
        </Element>
    }
}

#[component]
pub fn ListFull(n: usize) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: ScrollDirection::Vertical,
        }}>
            {(0..n)
                .map(|index| rsx! { <ListRow key={index} index={index} /> })
                .collect::<Vec<_>>()}
        </Element>
    }
}

#[component]
pub fn ListVirtual(n: usize) -> RsxNode {
    let row: VirtualRowBuilder = Rc::new(|index| rsx! { <ListRow index={index} /> });
    rsx! {
        <VirtualList
            item_count={n}
            row_height={scene::LIST_ROW_HEIGHT}
            height={bench_harness::WINDOW_HEIGHT}
            render_row={row}
        />
    }
}

fn cells(start: usize, len: usize, active: Option<usize>) -> Vec<RsxNode> {
    (start..start + len)
        .map(|index| {
            let color = if active == Some(index) {
                scene::CELL_ACTIVE
            } else {
                scene::CELL
            };
            rsx! {
                <Element key={index} style={{
                    width: Length::px(scene::PARTIAL_CELL),
                    height: Length::px(scene::PARTIAL_CELL),
                    background: rgb(color),
                }} />
            }
        })
        .collect()
}

fn cell_row(children: Vec<RsxNode>) -> RsxNode {
    rsx! {
        <Element style={{
            layout: Layout::flow().row().no_wrap(),
            gap: Length::px(scene::PARTIAL_GAP),
        }}>
            {children}
        </Element>
    }
}

/// One grid row behind a component boundary: it renders again only when the
/// highlight enters or leaves it.
#[component]
fn CellRow(start: usize, len: usize, active: Option<usize>) -> RsxNode {
    cell_row(cells(start, len, active))
}

/// `by_row` puts each grid row in its own component.
#[component]
pub fn Partial(n: usize, by_row: bool) -> RsxNode {
    let active = scene::partial_active(frame(), n);
    let rows = (0..n.div_ceil(scene::PARTIAL_COLUMNS))
        .map(|row| {
            let start = row * scene::PARTIAL_COLUMNS;
            let len = scene::PARTIAL_COLUMNS.min(n - start);
            let active = (start..start + len).contains(&active).then_some(active);
            if by_row {
                rsx! { <CellRow key={row} start={start} len={len} active={active} /> }
            } else {
                cell_row(cells(start, len, active))
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{
            layout: Layout::flow().column().no_wrap(),
            gap: Length::px(scene::PARTIAL_GAP),
            padding: Padding::uniform(Length::px(4.0)),
        }}>
            {rows}
        </Element>
    }
}

#[component]
pub fn TextLayout(n: usize) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            gap: Length::px(8.0),
            padding: Padding::uniform(Length::px(16.0)),
            scroll_direction: ScrollDirection::Vertical,
        }}>
            {(0..n)
                .map(|index| rsx! { <Text key={index}>{scene::paragraph(index)}</Text> })
                .collect::<Vec<_>>()}
        </Element>
    }
}

#[component]
pub fn TextRecolor(n: usize) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: ScrollDirection::Vertical,
            color: rgb(scene::recolor_color(frame())),
        }}>
            {(0..n)
                .map(|index| rsx! {
                    <Element key={index} style={{
                        width: Length::percent(100.0),
                        height: Length::px(scene::RECOLOR_ROW_HEIGHT),
                    }}>
                        <Text>{scene::recolor_text(index)}</Text>
                    </Element>
                })
                .collect::<Vec<_>>()}
        </Element>
    }
}

/// `opaque` leaves the opacity out, to tell its cost from the cost of moving.
#[component]
pub fn Anim(n: usize, opaque: bool, transform: bool) -> RsxNode {
    let frame = frame();
    let boxes = (0..n)
        .map(|index| {
            let b = scene::anim_box(index, n, frame);
            rsx! {
                <Element key={index} style={{
                    position: if transform {
                        Position::absolute().left(Length::px(0.0)).top(Length::px(0.0))
                    } else {
                        Position::absolute().left(Length::px(b.x)).top(Length::px(b.y))
                    },
                    transform: if transform {
                        Transform::new([Translate::xy(Length::px(b.x), Length::px(b.y))])
                    } else {
                        Transform::default()
                    },
                    width: Length::px(scene::ANIM_BOX),
                    height: Length::px(scene::ANIM_BOX),
                    background: rgb(b.color),
                    opacity: if opaque { 1.0 } else { b.opacity },
                }} />
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{ width: Length::percent(100.0), height: Length::percent(100.0) }}>
            {boxes}
        </Element>
    }
}

/// The content of a scenario, without the [`Root`] around it.
pub fn content(scenario: &str, variant: &str, n: usize) -> RsxNode {
    match (scenario, variant) {
        ("min", _) => rsx! { <Min /> },
        ("medium" | "idle", _) => rsx! { <Medium /> },
        ("list", "virtual") => rsx! { <ListVirtual n={n} /> },
        ("list", _) => rsx! { <ListFull n={n} /> },
        ("partial", variant) => rsx! { <Partial n={n} by_row={variant == "rows"} /> },
        ("text-layout", _) => rsx! { <TextLayout n={n} /> },
        ("text-recolor", _) => rsx! { <TextRecolor n={n} /> },
        ("anim", variant) => rsx! {
            <Anim n={n} opaque={variant != ""} transform={variant == "transform"} />
        },
        (other, _) => {
            eprintln!("unsupported: unknown scenario {other}");
            std::process::exit(3);
        }
    }
}
