//! Loopback browser fixture for scripts/test-browser-focus.mjs.
//! The server supplies the same origin resources and a deliberate 404. Below
//! them is a place for a file, which then keeps the page from closing. A click
//! there asks for a file, and the right button saves one.
use rfgui::app::{App, AppContext};
use rfgui::platform::{FileDialog, FileHandle};
use rfgui::style::{Color, Layout, Length};
use rfgui::ui::{
    Binding, ClickEvent, ContextMenuEvent, DragEffect, DragOverEvent, DropEvent, RsxNode, rsx,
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
        let ask = show.clone();
        let on_drop = move |event: &mut DropEvent| {
            if let Some(files) = event.data.files() {
                show(&files);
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
        let failed = || rsx! {<Text>"Unexpected error"</Text>};
        rsx! {
            <Element style={{width: Length::px(320.),height: Length::px(200.),
                background: Color::rgb(255,255,255),layout: Layout::flow().column()}}>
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
                    on_drag_over={|event: &mut DragOverEvent| event.accept(DragEffect::Copy)}
                    on_drop={on_drop} on_click={on_click} on_context_menu={on_context_menu}>
                    <Text>{self.dropped.snapshot().get()}</Text>
                </Element>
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
