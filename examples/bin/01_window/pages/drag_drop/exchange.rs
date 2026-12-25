use super::use_drag_source;
use crate::doc::Example;
use crate::rfgui::platform::ImageData;
use crate::rfgui::style::{Align, Border, Cursor, JustifyContent, Layout, Length, Padding};
use crate::rfgui::ui::{
    Callback, DataTransfer, DragEffect, DragEndEvent, DragLeaveEvent, DragOverEvent, DragPayload,
    DropEvent, RsxNode, component, rsx, use_state,
};
use crate::rfgui::view::{Element, Image, ImageSource, Text};
use crate::rfgui_components::use_theme;

const PICTURE: u32 = 48;

/// What was dropped on the area.
#[derive(Clone, PartialEq)]
enum Received {
    Files(Vec<String>),
    Picture(ImageData),
    Words(String),
    Unknown,
}

impl Received {
    /// The most telling of the forms that `data` comes in.
    fn new(data: &DataTransfer) -> Self {
        if let Some(files) = data.files() {
            let names = files.iter().map(|file| file.name().to_owned());
            Self::Files(names.collect())
        } else if let Some(picture) = data.image() {
            Self::Picture(picture)
        } else if let Some(words) = data.text() {
            Self::Words(words)
        } else {
            Self::Unknown
        }
    }
}

/// A sun over the sea.
fn picture() -> ImageData {
    let pixel = |x: u32, y: u32| {
        let (dx, dy) = (x as f32 - 24.0, y as f32 - 20.0);
        if y >= 32 {
            [36, 110, 185 - (y - 32) as u8 * 4, 255]
        } else if dx.hypot(dy) < 9.0 {
            [255, 214, 92, 255]
        } else {
            [250 - y as u8 * 2, 140 + y as u8 * 2, 110, 255]
        }
    };
    let pixels = (0..PICTURE).flat_map(|y| (0..PICTURE).flat_map(move |x| pixel(x, y)));
    ImageData::new(PICTURE, PICTURE, pixels.collect::<Vec<u8>>())
        .expect("four bytes for each pixel")
}

/// Something to drag out of the window: the picture, or else a text.
#[component]
fn Source(is_picture: bool, on_end: &Callback<Option<DragEffect>>) -> RsxNode {
    let (theme, _) = use_theme();
    let picture = use_state(picture).get();
    let payload = if is_picture {
        vec![DragPayload::Image(picture.clone())]
    } else {
        vec![
            DragPayload::Text("Hello from RFGUI".into()),
            DragPayload::Html("Hello from <b>RFGUI</b>".into()),
        ]
    };
    let (down, start) = use_drag_source(payload, DragEffect::Copy);
    let on_end = on_end.clone();
    let content = if is_picture {
        rsx! {
            <Image
                source={ImageSource::from(picture)}
                style={{ width: Length::px(48.0), height: Length::px(48.0) }}
            />
        }
    } else {
        rsx! { <Text>"Hello from RFGUI"</Text> }
    };
    rsx! {
        <Element
            style={{
                padding: Padding::uniform(theme.spacing.md),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                border_radius: theme.radius.md,
                cursor: Cursor::Grab,
            }}
            on_pointer_down={down}
            on_pointer_move={start}
            on_drag_end={move |event: &mut DragEndEvent| on_end.call(event.effect)}
        >
            {content}
        </Element>
    }
}

fn describe(received: &Option<Received>) -> String {
    match received {
        None => "Drop something here".into(),
        Some(Received::Files(names)) => format!("Files: {}", names.join(", ")),
        Some(Received::Picture(picture)) => {
            format!("A picture of {} × {}", picture.width(), picture.height())
        }
        Some(Received::Words(words)) => format!("Text: {words}"),
        Some(Received::Unknown) => "Nothing this area can show".into(),
    }
}

/// Things to drag out of the window, and an area that takes what comes in.
#[component]
pub fn Exchange() -> RsxNode {
    let (theme, _) = use_theme();
    let received = use_state(|| None::<Received>);
    let hovered = use_state(|| false);
    let ended = use_state(|| None::<Option<DragEffect>>);
    let on_end = {
        let (ended, hovered) = (ended.clone(), hovered.clone());
        Callback::new(move |effect| {
            ended.set(Some(effect));
            hovered.set(false);
        })
    };
    let outcome = match ended.get() {
        None => "Not dragged yet".to_string(),
        Some(None) => "on_drag_end: nobody took it".into(),
        Some(Some(effect)) => format!("on_drag_end: {effect:?}"),
    };
    let shown = match received.get() {
        Some(Received::Picture(picture)) => Some(rsx! {
            <Image
                source={ImageSource::from(picture)}
                style={{ width: Length::px(64.0), height: Length::px(64.0) }}
            />
        }),
        _ => None,
    };
    let border = if hovered.get() {
        theme.color.primary.base.as_ref()
    } else {
        theme.color.border.as_ref()
    };
    let words = describe(&received.get());
    let (enter, leave) = (hovered.clone(), hovered.clone());
    rsx! {
        <Example>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row().align(Align::Center),
                gap: theme.spacing.md,
            }}>
                <Source is_picture={false} on_end={on_end.clone()} />
                <Source is_picture={true} on_end={on_end} />
                <Text style={{ color: theme.color.text.secondary.clone() }}>{outcome}</Text>
            </Element>
            <Element
                style={{
                    width: Length::percent(100.0),
                    height: Length::px(140.0),
                    layout: Layout::flex()
                        .column()
                        .justify_content(JustifyContent::Center)
                        .align(Align::Center),
                    gap: theme.spacing.sm,
                    padding: Padding::uniform(theme.spacing.md),
                    background: theme.color.layer.raised.clone(),
                    border: Border::uniform(Length::px(1.0), border),
                    border_radius: theme.radius.md,
                }}
                on_drag_over={move |event: &mut DragOverEvent| {
                    // The cards of the board can only be moved.
                    if event.data.effect_allowed() != DragEffect::Move {
                        event.accept(DragEffect::Copy);
                        enter.set(true);
                    }
                }}
                on_drag_leave={move |_: &mut DragLeaveEvent| leave.set(false)}
                on_drop={move |event: &mut DropEvent| {
                    received.set(Some(Received::new(&event.data)));
                    hovered.set(false);
                }}
            >
                {shown}
                <Text>{words}</Text>
            </Element>
        </Example>
    }
}
