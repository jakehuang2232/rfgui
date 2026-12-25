//! Loopback browser fixture for scripts/test-browser-focus.mjs.
//! The server supplies the same origin resources and a deliberate 404. Below
//! them is a place for a file, which then keeps the page from closing.
use rfgui::app::{App, AppContext};
use rfgui::style::{Color, Layout, Length};
use rfgui::ui::{Binding, DragEffect, DragOverEvent, DropEvent, RsxNode, rsx};
use rfgui::view::{Element, Image, ImageSource, Svg, SvgSource, Text};
use rfgui_platform::AppConfig;

struct Assets {
    dropped: Binding<String>,
}

impl App for Assets {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let loading = || rsx! {<Text>"Pending"</Text>};
        let dropped = self.dropped.clone();
        let on_drop = move |event: &mut DropEvent| {
            let Some(file) = event
                .data
                .files()
                .and_then(|files| files.into_iter().next())
            else {
                return;
            };
            let (name, dropped) = (file.name().to_owned(), dropped.clone());
            file.read(move |bytes| {
                let text = String::from_utf8(bytes.expect("the content")).expect("text");
                dropped.set(format!("{name}: {text}"));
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
                    on_drop={on_drop}>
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
