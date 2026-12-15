//! Tab and Shift+Tab move between the two fields, skipping the disabled one.
//! F2 opens a modal that traps Tab until Escape or Enter.
//! The desktop loops. In a browser the host page gets Tab at the boundary.
use rfgui::{
    app::{App, AppConfig, AppContext},
    platform::Key,
    style::{Color, Layout, Length, Padding, Position},
    ui::{
        ClickEvent, FocusEvent, FocusRing, KeyDownEvent, RsxNode, TextAreaFocusEvent,
        TextChangeEvent, global_state, rsx,
    },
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
        let dialog = global_state(|| false);
        let open = dialog.clone();
        let form = rsx! {
            <Element on_key_down={move |e: &mut KeyDownEvent| {
                if !e.key.is_composing && e.key.key == Key::F2 {
                    e.meta.mark_handled();
                    open.set(true);
                }
            }} focus_within_ring={FocusRing::new(Color::rgb(82, 130, 171), 2)} style={{
                width: Length::percent(100.), height: Length::percent(100.),
                layout: Layout::flow().column(), padding: Padding::uniform(Length::px(20.)),
                gap: Length::px(10.), background: Color::hex("#F1F5F9"),
                color: Color::hex("#163049"),
            }}>
                <Text>"Focus navigation"</Text>
                <Text>"Tab / Shift+Tab    •    F2 for help"</Text>
                <TextArea multiline={false} placeholder={"Name"}
                    on_focus={|_: &mut TextAreaFocusEvent| report("Name")}
                    on_change={|e: &mut TextChangeEvent| report(&format!("Name length {}", e.value.chars().count()))}
                    style={{width:Length::px(260.), height:Length::px(38.), background:Color::hex("#FFFFFF")}} />
                <TextArea disabled multiline={false} content={"Disabled"}
                    on_focus={|_: &mut TextAreaFocusEvent| report("Disabled")}
                    style={{width:Length::px(260.), height:Length::px(38.), background:Color::hex("#CBD5E1")}} />
                <TextArea multiline={false} placeholder={"Email"}
                    on_focus={|_: &mut TextAreaFocusEvent| report("Email")}
                    on_change={|e: &mut TextChangeEvent| report(&format!("Email length {}", e.value.chars().count()))}
                    style={{width:Length::px(260.), height:Length::px(38.), background:Color::hex("#FFFFFF")}} />
            </Element>
        };
        let mut roots = vec![form];
        if dialog.get() {
            let dismiss = dialog.clone();
            let done = dialog.clone();
            roots.push(rsx! {
                <Element modal on_key_down={move |e: &mut KeyDownEvent| {
                    if matches!(e.key.key, Key::Escape | Key::Enter | Key::Space) {
                        e.meta.mark_handled();
                        dialog.set(false);
                    }
                }} style={{
                    position: Position::absolute().left(Length::px(20.)).top(Length::px(32.)),
                    width:Length::px(300.), height:Length::px(212.),
                    background:Color::hex("#163049"),color:Color::hex("#FFFFFF"),
                    layout:Layout::flow().column(),padding:Padding::uniform(Length::px(16.)),
                    gap:Length::px(12.),
                }}>
                    <Text>"Keyboard help"</Text>
                    <Text>"Tab cycles here. Esc goes back."</Text>
                    <Element focusable auto_focus
                        on_focus={|_: &mut FocusEvent| report("Back")}
                        on_click={move |_: &mut ClickEvent|dismiss.set(false)}
                        style={{width:Length::px(250.),height:Length::px(40.),padding:Padding::uniform(Length::px(9.)),background:Color::hex("#F1F5F9"), color:Color::hex("#163049")}}>
                        <Text>"Back"</Text>
                    </Element>
                    <Element focusable
                        on_focus={|_: &mut FocusEvent| report("Done")}
                        on_click={move |_: &mut ClickEvent|done.set(false)}
                        style={{width:Length::px(250.),height:Length::px(40.),padding:Padding::uniform(Length::px(9.)),background:Color::hex("#F1F5F9"), color:Color::hex("#163049")}}>
                        <Text>"Done"</Text>
                    </Element>
                </Element>
            });
        }
        RsxNode::fragment(roots)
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
