//! Loopback browser fixture for scripts/test-browser-focus.mjs.
//! The server supplies the same origin resources and a deliberate 404. Below
//! them is a place for a file or a text, which then keeps the page from
//! closing. A click there asks for a file, and the right button saves one. A
//! click on the row below copies in three forms, and the right button fills
//! the screen.
use rfgui::app::{App, AppContext};
use rfgui::platform::{FileDialog, FileHandle, ImageData, WindowCommand};
use rfgui::style::{Color, Layout, Length};
use rfgui::ui::{
    Binding, ClickEvent, ContextMenuEvent, CopyEvent, DragEffect, DragOverEvent, DragPayload,
    DropEvent, PasteEvent, PayloadKind, RsxNode, rsx,
};
use rfgui::view::{Element, Image, ImageSource, Svg, SvgSource, Text};
use rfgui_platform::AppConfig;

struct Assets {
    dropped: Binding<String>,
}

impl App for Assets {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let loading = || rsx! {<Text>"Pending"</Text>};
        let dropped = self.dropped.clone();
        let show = move |files: &[FileHandle]| {
            let Some(file) = files.first() else {
                return dropped.set("nothing".into());
            };
            let (name, dropped) = (file.name().to_owned(), dropped.clone());
            file.read(move |bytes| {
                let text = String::from_utf8(bytes.expect("the content")).expect("text");
                dropped.set(format!("{name}: {text}"));
            });
        };
        let (ask, note) = (show.clone(), self.dropped.clone());
        let on_drop = move |event: &mut DropEvent| {
            if let Some(files) = event.data.files() {
                show(&files);
            } else if let Some(text) = event.data.text() {
                let html = event.data.html().unwrap_or_default();
                note.set(format!("text: {text} {html}"));
            }
        };
        let on_click = move |event: &mut ClickEvent| {
            let (ask, dialog) = (
                ask.clone(),
                FileDialog::open().filter("Text", ["txt", "md"]),
            );
            let mut viewport = event.meta.viewport();
            viewport.show_file_dialog(dialog, move |files| ask(&files));
        };
        let on_context_menu = |event: &mut ContextMenuEvent| {
            let mut viewport = event.meta.viewport();
            viewport.show_file_dialog(FileDialog::save("saved.txt"), |files| {
                files[0].write(b"from the app".to_vec(), |done| done.expect("a download"));
            });
        };
        let on_copy_click = |event: &mut ClickEvent| {
            let mut viewport = event.meta.viewport();
            viewport.window_command(WindowCommand::SetTitle("Copied".into()));
            let image = ImageData::new(1, 1, vec![255, 0, 0, 255]).expect("one pixel");
            viewport.write_clipboard_items(vec![
                DragPayload::Text("plain".into()),
                DragPayload::Html("<b>rich</b>".into()),
                DragPayload::Image(image),
            ]);
        };
        let on_fullscreen = |event: &mut ContextMenuEvent| {
            let command = WindowCommand::SetFullscreen(true);
            event.meta.viewport().window_command(command);
        };
        let on_copy = |event: &mut CopyEvent| {
            event.data.set_text("event text");
            event.data.set_html("<i>event</i>");
        };
        let pasted = self.dropped.clone();
        let on_paste = move |event: &mut PasteEvent| {
            let data = &event.data;
            let picture = data.image().map(|image| (image.width(), image.height()));
            let files = data.files().map(|files| files.len());
            let forms = (data.text(), data.html(), picture, files);
            pasted.set(format!("{forms:?}"));
        };
        let failed = || rsx! {<Text>"Unexpected error"</Text>};
        rsx! {
            <Element style={{width: Length::px(320.),height: Length::px(200.),
                background: Color::rgb(255,255,255),layout: Layout::flow().column()}}
                focusable auto_focus on_copy={on_copy} on_paste={on_paste}>
                <Image source={ImageSource::Path("pixel.png".into())}
                    loading={loading()} error={failed()}
                    style={{width: Length::px(40.),height: Length::px(40.)}}/>
                <Svg source={SvgSource::Path("square.svg".into())}
                    loading={loading()} error={failed()}
                    style={{width: Length::px(40.),height: Length::px(40.)}}/>
                <Image source={ImageSource::Path("missing.png".into())}
                    loading={loading()} error={rsx!{<Text>"Missing asset"</Text>}}
                    style={{width: Length::px(180.),height: Length::px(40.)}}/>
                <Element style={{width: Length::px(180.),height: Length::px(40.)}}
                    on_drag_over={|event: &mut DragOverEvent| {
                        let kinds = [PayloadKind::Files, PayloadKind::Text];
                        if kinds.into_iter().any(|kind| event.data.has(kind)) {
                            event.accept(DragEffect::Copy);
                        }
                    }}
                    on_drop={on_drop} on_click={on_click} on_context_menu={on_context_menu}>
                    <Text>{self.dropped.snapshot().get()}</Text>
                </Element>
                <Element style={{width: Length::px(180.),height: Length::px(40.)}}
                    on_click={on_copy_click} on_context_menu={on_fullscreen}/>
            </Element>
        }
    }

    fn should_close(&mut self, _: &mut AppContext<'_>) -> bool {
        self.dropped.get_committed().is_empty()
    }
}

fn main() {
    let config = AppConfig {
        initial_size: (320, 200),
        ..Default::default()
    };
    examples::register_fonts();
    let dropped = Binding::new(String::new());
    rfgui_platform::run(Assets { dropped }, config);
}
