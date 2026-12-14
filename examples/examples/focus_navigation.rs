//! Tab and Shift+Tab move between the two fields, skipping the disabled one.
//! The desktop loops. In a browser the host page gets Tab at the boundary.
use rfgui::{
    app::{App, AppConfig, AppContext},
    style::{Color, Layout, Length, Padding},
    ui::{RsxNode, TextAreaFocusEvent, rsx},
    view::{Element, Text, TextArea},
};

struct Form;

fn report(field: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(page) = web_sys::window().and_then(|w| w.document()) {
        page.set_title(field);
    }
    #[cfg(not(target_arch = "wasm32"))]
    println!("Focus: {field}");
}

impl App for Form {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        rsx! {
            <Element style={{
                width: Length::percent(100.), height: Length::percent(100.),
                layout: Layout::flow().column(), padding: Padding::uniform(Length::px(20.)),
                gap: Length::px(10.), background: Color::hex("#F1F5F9"),
                color: Color::hex("#163049"),
            }}>
                <Text>"Focus navigation"</Text>
                <Text>"Tab / Shift+Tab"</Text>
                <TextArea multiline={false} placeholder={"Name"}
                    on_focus={|_: &mut TextAreaFocusEvent| report("Name")}
                    style={{width:Length::px(260.), height:Length::px(38.), background:Color::hex("#FFFFFF")}} />
                <TextArea disabled multiline={false} content={"Disabled"}
                    on_focus={|_: &mut TextAreaFocusEvent| report("Disabled")}
                    style={{width:Length::px(260.), height:Length::px(38.), background:Color::hex("#CBD5E1")}} />
                <TextArea multiline={false} placeholder={"Email"}
                    on_focus={|_: &mut TextAreaFocusEvent| report("Email")}
                    style={{width:Length::px(260.), height:Length::px(38.), background:Color::hex("#FFFFFF")}} />
            </Element>
        }
    }
    fn on_ready(&mut self, _: &mut AppContext<'_>) {
        report("Ready");
    }
}

fn main() {
    let config = AppConfig {
        title: "Focus navigation".into(),
        initial_size: (340, 280),
        ..Default::default()
    };
    #[cfg(target_arch = "wasm32")]
    examples::web_runner::run(Form, config);
    #[cfg(not(target_arch = "wasm32"))]
    examples::winit_runner::run(Form, config);
}
