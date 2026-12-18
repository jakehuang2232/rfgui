//! Tab and Shift+Tab move between the two fields, skipping the disabled one.
//! F2 opens a modal. Escape dismisses it. Enter or Space activates a button.
//! F4 opens the controls example. Apply reports the current field values.
//! The application shortcut Cmd/Ctrl+K focuses Name outside a modal.
//! The desktop loops. In a browser the host page gets Tab at the boundary.
use rfgui::{
    app::{App, AppConfig, AppContext},
    platform::Key,
    style::{Color, Layout, Length, Padding, Position},
    ui::{
        AriaRole, Binding, ClickEvent, FocusEvent, FocusRing, KeyboardActivation, RsxNode,
        Semantics, Shortcut, ShortcutMap, TextAreaFocusEvent, TextChangeEvent, global_state, rsx,
    },
    view::{Element, Text, TextArea},
};

use rfgui_components::{Button, NumberField, Select, Slider, ToggleButton, ToggleButtonGroup};

#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Closed,
    Help,
    Controls,
}

fn label(value: &String, _: usize) -> String {
    value.clone()
}

struct Form {
    name: Binding<String>,
    email: Binding<String>,
    name_ref: rfgui::ui::NodeRef,
    commands: ShortcutMap,
}

fn report(field: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(page) = web_sys::window().and_then(|w| w.document()) {
        page.set_title(field);
    }
    #[cfg(not(target_arch = "wasm32"))]
    println!("Focus: {field}");
}

impl App for Form {
    fn shortcuts(&self) -> Option<&ShortcutMap> {
        Some(&self.commands)
    }

    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let dialog = global_state(|| Dialog::Closed);
        let open = dialog.clone();
        let controls = dialog.clone();
        let shortcuts = ShortcutMap::new()
            .bind(Shortcut::plain(Key::F2), move |_| open.set(Dialog::Help))
            .bind(Shortcut::plain(Key::F4), move |_| {
                controls.set(Dialog::Controls)
            });
        let form = rsx! {
            <Element shortcuts={shortcuts} focus_within_ring={FocusRing::new(Color::rgb(82, 130, 171), 2)} style={{
                width: Length::percent(100.), height: Length::percent(100.),
                layout: Layout::flow().column(), padding: Padding::uniform(Length::px(20.)),
                gap: Length::px(10.), background: Color::hex("#F1F5F9"),
                color: Color::hex("#163049"),
            }}>
                <Text>"Focus navigation"</Text>
                <Text>"Tab / Shift+Tab   •   F2 Help   •   F4 Controls"</Text>
                <TextArea node_ref={self.name_ref.clone()} binding={self.name.clone()} multiline={false} placeholder={"Name"}
                    on_focus={|_: &mut TextAreaFocusEvent| report("Name")}
                    on_change={|e: &mut TextChangeEvent| report(&format!("Name length {}", e.value.chars().count()))}
                    style={{width:Length::px(260.), height:Length::px(38.), background:Color::hex("#FFFFFF")}} />
                <TextArea disabled multiline={false} content={"Disabled"}
                    semantics={Semantics::new(AriaRole::TextBox).label("Disabled")}
                    on_focus={|_: &mut TextAreaFocusEvent| report("Disabled")}
                    style={{width:Length::px(260.), height:Length::px(38.), background:Color::hex("#CBD5E1")}} />
                <TextArea binding={self.email.clone()} multiline={false} placeholder={"Email"}
                    on_focus={|_: &mut TextAreaFocusEvent| report("Email")}
                    on_change={|e: &mut TextChangeEvent| report(&format!("Email length {}", e.value.chars().count()))}
                    style={{width:Length::px(260.), height:Length::px(38.), background:Color::hex("#FFFFFF")}} />
            </Element>
        };
        let mut roots = vec![form];
        if dialog.get() == Dialog::Help {
            let dismiss = dialog.clone();
            let done = dialog.clone();
            roots.push(rsx! {
                <Element modal on_gesture={|e:&mut rfgui::ui::GestureEvent| {
                    if e.phase==rfgui::ui::GesturePhase::Started && matches!(e.gesture,rfgui::ui::Gesture::Pinch{..}) {
                        report("Pinch");
                    }
                }} semantics={Semantics::new(AriaRole::Dialog).label("Keyboard help")} shortcuts={ShortcutMap::new().bind(Shortcut::plain(Key::Escape),move |_|dialog.set(Dialog::Closed))} style={{
                    position: Position::absolute().left(Length::px(20.)).top(Length::px(32.)),
                    width:Length::px(300.), height:Length::px(212.),
                    background:Color::hex("#163049"),color:Color::hex("#FFFFFF"),
                    layout:Layout::flow().column(),padding:Padding::uniform(Length::px(16.)),
                    gap:Length::px(12.),
                }}>
                    <Text>"Keyboard help"</Text>
                    <Text>"Tab cycles here. Esc goes back."</Text>
                    <Element focusable auto_focus keyboard_activation={KeyboardActivation::Button}
                        on_focus={|_: &mut FocusEvent| report("Back")}
                        on_click={move |_: &mut ClickEvent|dismiss.set(Dialog::Closed)}
                        style={{width:Length::px(250.),height:Length::px(40.),padding:Padding::uniform(Length::px(9.)),background:Color::hex("#F1F5F9"), color:Color::hex("#163049")}}>
                        <Text>"Back"</Text>
                    </Element>
                    <Element focusable keyboard_activation={KeyboardActivation::Button}
                        on_focus={|_: &mut FocusEvent| report("Done")}
                        on_click={move |_: &mut ClickEvent|done.set(Dialog::Closed)}
                        style={{width:Length::px(250.),height:Length::px(40.),padding:Padding::uniform(Length::px(9.)),background:Color::hex("#F1F5F9"), color:Color::hex("#163049")}}>
                        <Text>"Done"</Text>
                    </Element>
                </Element>
            });
        } else if dialog.get() == Dialog::Controls {
            let quantity = global_state(|| 3_i32).binding();
            let volume = global_state(|| 25_f64).binding();
            let mode = global_state(|| String::from("Draft")).binding();
            let side = global_state(|| None::<String>).binding();
            let apply = {
                let (q, v, m, s) = (quantity.clone(), volume.clone(), mode.clone(), side.clone());
                move |_: &mut ClickEvent| {
                    report(&format!(
                        "Applied {} {} {} {}",
                        q.get_committed(),
                        v.get_committed(),
                        m.get_committed(),
                        s.get_committed().as_deref().unwrap_or("None")
                    ));
                }
            };
            roots.push(rsx! {
                <Element modal semantics={Semantics::new(AriaRole::Dialog).label("Controls")} shortcuts={ShortcutMap::new().bind(Shortcut::plain(Key::Escape),move |_|dialog.set(Dialog::Closed))} style={{
                    position: Position::absolute().left(Length::px(10.)).top(Length::px(10.)),
                    width:Length::px(320.), height:Length::px(260.),
                    background:Color::hex("#FFFFFF"), color:Color::hex("#163049"),
                    layout:Layout::flow().column(), padding:Padding::uniform(Length::px(12.)),
                    gap:Length::px(6.),
                }}>
                    <Text>"Controls   •   Esc to return"</Text>
                    <Element on_focus={|_:&mut FocusEvent|report("Quantity")} style={{width:Length::percent(100.)}}>
                        <NumberField::<i32> binding={quantity} label="Quantity" step={2}/>
                    </Element>
                    <Element on_focus={|_:&mut FocusEvent|report("Volume")} style={{width:Length::percent(100.)}}>
                        <Slider binding={volume} label="Volume"/>
                    </Element>
                    <Element on_focus={|_:&mut FocusEvent|report("Mode")}>
                        <Select::<String,String> accessible_name="Mode" value={mode} data={vec!["Draft".into(),"Final".into()]}
                            to_label={label as fn(&String,usize)->String}/>
                    </Element>
                    <Element on_focus={|_:&mut FocusEvent|report("Side")}>
                        <ToggleButtonGroup value={side}>
                            <ToggleButton value="Left">"Left"</ToggleButton>
                            <ToggleButton disabled value="Center">"Center"</ToggleButton>
                            <ToggleButton value="Right">"Right"</ToggleButton>
                        </ToggleButtonGroup>
                    </Element>
                    <Element on_focus={|_:&mut FocusEvent|report("Apply")}>
                        <Button on_click={apply}>"Apply"</Button>
                    </Element>
                </Element>
            });
        }
        RsxNode::fragment(roots)
    }
    // Correlate native host events with field change notifications during
    // manual checks. Never print typed characters or the composition text.
    #[cfg(not(target_arch = "wasm32"))]
    fn on_event(&mut self, event: &rfgui::app::AppEvent, _: &mut AppContext<'_>) {
        use rfgui::{app::AppEvent, platform::PlatformInputType};
        match event {
            AppEvent::HostFocus(active) => println!("Host focus={active}"),
            AppEvent::Key(key) if key.pressed && key.key == Key::Tab => {
                println!(
                    "Host Tab shift={} composing={}",
                    key.modifiers.shift(),
                    key.is_composing
                );
            }
            AppEvent::ImePreedit(preedit) => {
                println!("Host preedit length={}", preedit.text.chars().count());
            }
            AppEvent::TextInput(input) if input.input_type == PlatformInputType::ImeCommit => {
                println!("Host IME commit length={}", input.text.chars().count());
            }
            _ => {}
        }
    }

    fn on_ready(&mut self, _: &mut AppContext<'_>) {
        report("Ready");
    }
}

fn main() {
    let name_ref = rfgui::ui::NodeRef::new();
    let target = name_ref.clone();
    let form = Form {
        name_ref,
        commands: ShortcutMap::new().bind(Shortcut::primary(Key::KeyK), move |event| {
            event.meta.viewport().request_focus(&target);
        }),
        name: Binding::new(String::new()),
        email: Binding::new(String::new()),
    };
    let config = AppConfig {
        title: "Focus navigation".into(),
        initial_size: (340, 280),
        ..Default::default()
    };
    #[cfg(target_arch = "wasm32")]
    examples::web_runner::run(form, config);
    #[cfg(not(target_arch = "wasm32"))]
    examples::winit_runner::run(form, config);
}
