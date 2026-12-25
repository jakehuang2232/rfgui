//! Trades text, pictures and files with other apps, by the clipboard and by
//! dragging, and shows what the user set for the whole system.
use rfgui::app::{App, AppContext};
use rfgui::platform::{FileHandle, ImageData};
use rfgui::style::{
    Angle, Border, BorderRadius, Color, Layout, Length, Padding, Rotate, Scale, Transform,
};
use rfgui::ui::{
    Binding, ClickEvent, DataTransfer, DragEffect, DragEndEvent, DragOverEvent, DragPayload,
    DropEvent, Gesture, GestureEvent, PasteEvent, PointerDownEvent, PointerMoveEvent, RsxNode, rsx,
    use_platform,
};
use rfgui::view::{Element, Image, ImageSource, Text};
use rfgui_platform::AppConfig;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

struct Exchange {
    received: Binding<Received>,
    status: Binding<String>,
    scale: Binding<f32>,
    angle: Binding<f32>,
}

#[derive(Clone, Default, PartialEq)]
struct Received {
    words: String,
    picture: Option<ImageData>,
}

impl Received {
    fn new(data: &DataTransfer) -> Self {
        let files = data.files().unwrap_or_default();
        let files: Vec<_> = files.iter().map(|file| file.name().to_owned()).collect();
        let parts = [
            data.text().map(|text| format!("Text: {text}")),
            data.html().map(|html| format!("HTML: {html}")),
            (!files.is_empty()).then(|| format!("Files: {}", files.join(", "))),
        ];
        Self {
            words: parts.into_iter().flatten().collect::<Vec<_>>().join("\n"),
            picture: data.image(),
        }
    }
}

fn picture() -> ImageData {
    let pixel = |x: u32, y: u32| [(x * 4) as u8, (y * 4) as u8, 160, 255];
    let pixels = (0..64).flat_map(|y| (0..64).flat_map(move |x| pixel(x, y)));
    ImageData::new(64, 64, pixels.collect::<Vec<u8>>()).expect("four bytes for each pixel")
}

/// This program, which certainly is a file.
fn file() -> Option<FileHandle> {
    let path: PathBuf = std::env::current_exe().ok()?;
    Some(path.into())
}

/// A click copies it, and it can be dragged, also to other apps.
fn source(name: &str, payload: Vec<DragPayload>, status: &Binding<String>) -> RsxNode {
    let (copied, ended) = (status.clone(), status.clone());
    let (to_copy, to_drag) = (payload.clone(), payload);
    let label = name.to_owned();
    let on_click = move |event: &mut ClickEvent| {
        event.meta.viewport().write_clipboard_items(to_copy.clone());
        copied.set(format!("Copied the {label}"));
    };
    let press = Rc::new(Cell::new(None));
    let pressed = press.clone();
    let on_pointer_down = move |event: &mut PointerDownEvent| {
        pressed.set(Some((event.pointer.viewport_x, event.pointer.viewport_y)));
    };
    let on_pointer_move = move |event: &mut PointerMoveEvent| {
        let Some((x, y)) = press.get().filter(|_| event.pointer.buttons.left) else {
            return;
        };
        let moved = (event.pointer.viewport_x - x).hypot(event.pointer.viewport_y - y);
        if moved > 4. {
            press.set(None);
            let id = event.meta.current_target_id();
            (event.meta.viewport()).start_drag(id, to_drag.clone(), DragEffect::Copy);
        }
    };
    let on_drag_end =
        move |event: &mut DragEndEvent| ended.set(format!("Dropped: {:?}", event.effect));
    rsx! {
        <Element
            style={{
                padding: Padding::uniform(Length::px(12.)),
                border: Border::uniform(Length::px(1.), &Color::hex("#56627A")),
                border_radius: BorderRadius::uniform(Length::px(8.)),
            }}
            on_click={on_click}
            on_pointer_down={on_pointer_down}
            on_pointer_move={on_pointer_move}
            on_drag_end={on_drag_end}
        >
            <Text>{name}</Text>
        </Element>
    }
}

#[rfgui::ui::component]
fn SystemSettings() -> RsxNode {
    let system = use_platform();
    let accent = system.accent_color.unwrap_or(Color::rgb(128, 128, 128));
    let words = format!(
        "{:?}, languages: {}\nLess motion: {}, high contrast: {}",
        system.theme,
        system.languages.join(", "),
        system.reduce_motion,
        system.high_contrast,
    );
    rsx! {
        <Element style={{
            layout: Layout::flex().row(),
            gap: Length::px(12.),
        }}>
            <Element style={{
                width: Length::px(32.),
                height: Length::px(32.),
                border_radius: BorderRadius::uniform(Length::px(16.)),
                background: accent,
            }}/>
            <Text>{words}</Text>
        </Element>
    }
}

impl App for Exchange {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        // A `Binding` reads what it held when it was taken.
        let (received, status) = (self.received.snapshot(), self.status.snapshot());
        let (scale, angle) = (self.scale.snapshot(), self.angle.snapshot());
        let (dropped, pasted, now) = (received.clone(), received.clone(), received.get());
        let (new_scale, new_angle) = (scale.clone(), angle.clone());
        let on_drop = move |event: &mut DropEvent| dropped.set(Received::new(&event.data));
        let on_paste = move |event: &mut PasteEvent| pasted.set(Received::new(&event.data));
        let on_gesture = move |event: &mut GestureEvent| match event.gesture {
            Gesture::Pinch { scale } => new_scale.set(scale),
            Gesture::Rotate { radians } => new_angle.set(radians),
            _ => {}
        };
        let shown = now.picture.clone().unwrap_or_else(picture);
        let forms = vec![
            DragPayload::Text("Both forms".into()),
            DragPayload::Html("<b>Both</b> <i>forms</i>".into()),
        ];
        let files = file().map(|file| DragPayload::Files(vec![file]));
        rsx! {
            <Element
                focusable
                auto_focus
                style={{
                    width: Length::percent(100.),
                    height: Length::percent(100.),
                    layout: Layout::flex().column(),
                    gap: Length::px(16.),
                    padding: Padding::uniform(Length::px(20.)),
                    color: Color::hex("#E6E9EF"),
                    background: Color::hex("#1D2432"),
                }}
                on_paste={on_paste}
                on_drag_over={|event: &mut DragOverEvent| event.accept(DragEffect::Copy)}
                on_drop={on_drop}
                on_gesture={on_gesture}
            >
                <SystemSettings/>
                <Element style={{layout: Layout::flex().row(), gap: Length::px(12.)}}>
                    {source("Text", vec![DragPayload::Text("Plain text".into())], &status)}
                    {source("Text and HTML", forms, &status)}
                    {source("Picture", vec![DragPayload::Image(picture())], &status)}
                    {source("File", files.into_iter().collect(), &status)}
                </Element>
                <Text>{status.get()}</Text>
                <Image
                    source={ImageSource::from(shown)}
                    style={{
                        width: Length::px(96.),
                        height: Length::px(96.),
                        transform: Transform::new([
                            Rotate::z(Angle::rad(angle.get())),
                            Scale::uniform(scale.get()),
                        ]),
                    }}
                />
                <Text>{now.words}</Text>
            </Element>
        }
    }
}

fn main() {
    let app = Exchange {
        received: Binding::new(Received {
            words: "Paste or drop something here, or pinch and turn the picture.".into(),
            picture: None,
        }),
        status: Binding::new("Click to copy, or drag to another app.".into()),
        scale: Binding::new(1.),
        angle: Binding::new(0.),
    };
    let config = AppConfig {
        title: "System Exchange".into(),
        initial_size: (560, 460),
        ..Default::default()
    };
    examples::register_fonts();
    rfgui_platform::run(app, config);
}
