//! The dashboard `bench-latency` operates: a sidebar, a toolbar and `n`
//! records, all of them in the tree.

use bench_harness::scene::{self, DashRecord};
use rfgui::style::{
    Align, Border, ClipMode, Color, Layout, Length, Padding, Position, ScrollDirection, flex,
};
use rfgui::ui::{Binding, Callback, RsxNode, component, rsx, use_callback, use_state};
use rfgui::view::{Element, Text, TextArea};
use std::rc::Rc;

fn rgb(color: [u8; 3]) -> Color {
    Color::rgb(color[0], color[1], color[2])
}

/// Where the pointer finds things, in logical pixels.
pub mod at {
    use bench_harness::scene::*;

    pub fn nav(index: usize) -> (f32, f32) {
        (100.0, 16.0 + (index as f32 + 0.5) * DASH_NAV_HEIGHT)
    }
    /// The `index`th item of the toolbar: search, note, filter, menu.
    pub fn toolbar(index: usize) -> (f32, f32) {
        let gap = 12.0;
        let left = DASH_SIDEBAR + gap;
        let x = match index {
            0 => left + DASH_FIELD.0 / 2.0,
            1 => left + DASH_FIELD.0 * 1.5 + gap,
            _ => {
                left + (DASH_FIELD.0 + gap) * 2.0
                    + (DASH_BUTTON.0 + gap) * (index - 2) as f32
                    + DASH_BUTTON.0 / 2.0
            }
        };
        (x, DASH_TOOLBAR / 2.0)
    }
    pub fn amount_header() -> (f32, f32) {
        let before: f32 = DASH_COLUMNS[..3].iter().map(|(_, width)| width).sum();
        (
            DASH_SIDEBAR + 12.0 + before + 20.0,
            DASH_TOOLBAR + DASH_HEADER_HEIGHT / 2.0,
        )
    }
    pub fn row(index: usize) -> (f32, f32) {
        (
            DASH_SIDEBAR + 300.0,
            DASH_TOOLBAR + DASH_HEADER_HEIGHT + (index as f32 + 0.5) * DASH_ROW_HEIGHT,
        )
    }
}

#[component]
fn NavItem(index: usize, page: &Binding<usize>) -> RsxNode {
    let page = page.clone();
    let background = if page.get() == index {
        scene::BUTTON
    } else {
        scene::ROW_ODD
    };
    rsx! {
        <Element
            style={{
                width: Length::percent(100.0),
                height: Length::px(scene::DASH_NAV_HEIGHT),
                layout: Layout::flex().row().align(Align::Center),
                gap: Length::px(10.0),
                padding: Padding::new().x(Length::px(16.0)),
                background: rgb(background),
                hover: { background: rgb(scene::BUTTON_HOVER) },
            }}
            on_click={move |_| page.set(index)}
        >
            <Element style={{
                width: Length::px(12.0),
                height: Length::px(12.0),
                background: rgb(scene::palette(index)),
                border_radius: Length::px(3.0),
            }} />
            <Text>{scene::DASH_NAV[index]}</Text>
        </Element>
    }
}

#[component]
fn Field(text: &Binding<String>, placeholder: &String) -> RsxNode {
    let (width, height) = scene::DASH_FIELD;
    rsx! {
        <Element style={{
            width: Length::px(width),
            height: Length::px(height),
            flex: flex().shrink(0.0),
            layout: Layout::flex().row().align(Align::Center),
            padding: Padding::new().x(Length::px(10.0)),
            background: rgb(scene::ROW_EVEN),
            border: Border::uniform(Length::px(1.0), &rgb(scene::BUTTON)),
            border_radius: Length::px(4.0),
        }}>
            <TextArea
                style={{ flex: flex().grow(1.0) }}
                multiline={false}
                placeholder={placeholder.clone()}
                binding={text.clone()}
            />
        </Element>
    }
}

/// A switch that looks like a button, lit while it is on.
#[component]
fn Toggle(label: &String, on: &Binding<bool>, children: Vec<RsxNode>) -> RsxNode {
    let (width, height) = scene::DASH_BUTTON;
    let on = on.clone();
    let background = if on.get() {
        scene::palette(0)
    } else {
        scene::BUTTON
    };
    rsx! {
        <Element
            style={{
                width: Length::px(width),
                height: Length::px(height),
                flex: flex().shrink(0.0),
                layout: Layout::flex().row().align(Align::Center),
                padding: Padding::new().x(Length::px(10.0)),
                background: rgb(background),
                border_radius: Length::px(4.0),
                hover: { background: rgb(scene::BUTTON_HOVER) },
            }}
            on_click={move |_| on.update(|on| *on = !*on)}
        >
            <Text>{label.clone()}</Text>
            {children}
        </Element>
    }
}

#[component]
fn Menu() -> RsxNode {
    let items = scene::DASH_MENU
        .into_iter()
        .map(|label| {
            rsx! {
                <Element key={label} style={{
                    width: Length::percent(100.0),
                    height: Length::px(scene::DASH_MENU_ITEM),
                    layout: Layout::flex().row().align(Align::Center),
                    padding: Padding::new().x(Length::px(12.0)),
                    hover: { background: rgb(scene::BUTTON_HOVER) },
                }}>
                    <Text>{label}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{
            position: Position::absolute()
                .top(Length::px(scene::DASH_BUTTON.1 + 4.0))
                .left(Length::px(0.0))
                .clip(ClipMode::Viewport),
            width: Length::px(180.0),
            layout: Layout::flow().column().no_wrap(),
            padding: Padding::new().y(Length::px(6.0)),
            background: rgb(scene::ROW_ODD),
            border: Border::uniform(Length::px(1.0), &rgb(scene::BUTTON_HOVER)),
            border_radius: Length::px(6.0),
        }}>
            {items}
        </Element>
    }
}

fn cell(column: usize, content: RsxNode) -> RsxNode {
    let (_, width) = scene::DASH_COLUMNS[column];
    rsx! {
        <Element key={column} style={{
            width: Length::px(width),
            flex: flex().shrink(0.0),
            layout: Layout::flex().row().align(Align::Center),
        }}>
            {content}
        </Element>
    }
}

/// Renders again only when it becomes selected or stops being so.
#[component]
fn Row(id: usize, selected: bool, select: &Callback<usize>) -> RsxNode {
    let DashRecord {
        name,
        status,
        owner,
        amount,
        progress,
    } = scene::dash_record(id);
    let select = select.clone();
    let (status, status_color) = scene::DASH_STATUSES[status];
    // The pointer is on the row it selects, so the text says it too.
    let (background, color) = if selected {
        (scene::BUTTON, scene::TEXT_ALT)
    } else {
        (scene::ROW_EVEN, scene::TEXT)
    };
    rsx! {
        <Element
            style={{
                width: Length::percent(100.0),
                height: Length::px(scene::DASH_ROW_HEIGHT),
                layout: Layout::flex().row().align(Align::Center),
                padding: Padding::new().x(Length::px(12.0)),
                background: rgb(background),
                color: rgb(color),
                hover: { background: rgb(scene::BUTTON_HOVER) },
            }}
            on_click={move |_| select.call(id)}
        >
            {cell(0, rsx! { <Text>{name}</Text> })}
            {cell(1, rsx! {
                <Element style={{
                    padding: Padding::new().x(Length::px(8.0)).y(Length::px(2.0)),
                    background: rgb(scene::BACKGROUND),
                    border_radius: Length::px(4.0),
                    font_size: 12.0,
                    color: rgb(status_color),
                }}>
                    <Text>{status}</Text>
                </Element>
            })}
            {cell(2, rsx! { <Text>{owner}</Text> })}
            {cell(3, rsx! { <Text>{format!("{amount}")}</Text> })}
            {cell(4, rsx! {
                <Element style={{
                    width: Length::px(scene::DASH_PROGRESS),
                    height: Length::px(6.0),
                    background: rgb(scene::BACKGROUND),
                    border_radius: Length::px(3.0),
                }}>
                    <Element style={{
                        width: Length::px(scene::DASH_PROGRESS * progress),
                        height: Length::px(6.0),
                        background: rgb(scene::palette(id)),
                        border_radius: Length::px(3.0),
                    }} />
                </Element>
            })}
        </Element>
    }
}

#[component]
fn Rows(ids: &Rc<Vec<usize>>) -> RsxNode {
    let selected = use_state(|| None::<usize>);
    let current = selected.get();
    let select = use_callback((), move |id| {
        selected.update(move |selected| {
            *selected = if *selected == Some(id) {
                None
            } else {
                Some(id)
            };
        })
    });
    let rows = ids
        .iter()
        .map(|&id| {
            rsx! {
                <Row key={id} id={id} selected={current == Some(id)} select={select.clone()} />
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            flex: flex().grow(1.0).shrink(1.0),
            min_height: Length::Zero,
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: ScrollDirection::Vertical,
        }}>
            {rows}
        </Element>
    }
}

/// The ids of the records to show, in order.
fn visible(n: usize, search: &str, failed_only: bool, by_amount: bool) -> Vec<usize> {
    let mut records = (0..n)
        .map(|id| (id, scene::dash_record(id)))
        .filter(|(_, record)| record.name.contains(search) && (!failed_only || record.status == 2))
        .collect::<Vec<_>>();
    if by_amount {
        records.sort_by_key(|(_, record)| record.amount);
    }
    records.into_iter().map(|(id, _)| id).collect()
}

#[component]
fn Records(n: usize) -> RsxNode {
    let search = use_state(String::new);
    let note = use_state(String::new);
    let failed_only = use_state(|| false);
    let menu_open = use_state(|| false);
    let by_amount = use_state(|| false);
    let ids = Rc::new(visible(
        n,
        &search.get(),
        failed_only.get(),
        by_amount.get(),
    ));
    let sort = by_amount.binding();
    let header = scene::DASH_COLUMNS
        .into_iter()
        .enumerate()
        .map(|(column, (name, _))| cell(column, rsx! { <Text>{name}</Text> }))
        .collect::<Vec<_>>();
    let menu = if menu_open.get() {
        vec![rsx! { <Menu /> }]
    } else {
        Vec::new()
    };
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: Layout::flex().column(),
        }}>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(scene::DASH_TOOLBAR),
                flex: flex().shrink(0.0),
                layout: Layout::flex().row().align(Align::Center),
                gap: Length::px(12.0),
                padding: Padding::new().x(Length::px(12.0)),
            }}>
                <Field text={search.binding()} placeholder={"Search".to_string()} />
                <Field text={note.binding()} placeholder={"Note".to_string()} />
                <Toggle label={"Failed only".to_string()} on={failed_only.binding()} />
                <Toggle label={"Actions".to_string()} on={menu_open.binding()}>{menu}</Toggle>
            </Element>
            <Element
                style={{
                    width: Length::percent(100.0),
                    height: Length::px(scene::DASH_HEADER_HEIGHT),
                    flex: flex().shrink(0.0),
                    layout: Layout::flex().row().align(Align::Center),
                    padding: Padding::new().x(Length::px(12.0)),
                    color: rgb(scene::TEXT_DIM),
                }}
                on_click={move |_| sort.update(|sort| *sort = !*sort)}
            >
                {header}
            </Element>
            <Rows ids={ids} />
        </Element>
    }
}

#[component]
fn Overview() -> RsxNode {
    let cards = (0..scene::DASH_OVERVIEW_CARDS)
        .map(|index| {
            rsx! {
                <Element key={index} style={{
                    width: Length::px(240.0),
                    layout: Layout::flow().column().no_wrap(),
                    gap: Length::px(8.0),
                    padding: Padding::uniform(Length::px(16.0)),
                    background: rgb(scene::ROW_EVEN),
                    border_radius: Length::px(8.0),
                }}>
                    <Text style={{ color: rgb(scene::TEXT_DIM) }}>{scene::list_title(index)}</Text>
                    <Text style={{ font_size: 20.0 }}>{scene::card_value(index)}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: Layout::flow().row().wrap(),
            gap: Length::px(16.0),
            padding: Padding::uniform(Length::px(16.0)),
        }}>
            {cards}
        </Element>
    }
}

#[component]
pub fn Dashboard(n: usize) -> RsxNode {
    let page = use_state(|| 0_usize);
    let nav = (0..scene::DASH_NAV.len())
        .map(|index| rsx! { <NavItem key={index} index={index} page={page.binding()} /> })
        .collect::<Vec<_>>();
    let content = if page.get() == 0 {
        rsx! { <Records n={n} /> }
    } else {
        rsx! { <Overview /> }
    };
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: Layout::flex().row(),
            background: rgb(scene::BACKGROUND),
            font_size: 14.0,
            color: rgb(scene::TEXT),
        }}>
            <Element style={{
                width: Length::px(scene::DASH_SIDEBAR),
                height: Length::percent(100.0),
                flex: flex().shrink(0.0),
                layout: Layout::flow().column().no_wrap(),
                padding: Padding::new().y(Length::px(16.0)),
                background: rgb(scene::ROW_ODD),
            }}>
                {nav}
            </Element>
            <Element style={{
                height: Length::percent(100.0),
                flex: flex().grow(1.0).shrink(1.0),
                min_width: Length::Zero,
            }}>
                {content}
            </Element>
        </Element>
    }
}
