//! Two independent counter windows on one native event loop.
#[cfg(not(target_arch = "wasm32"))]
use rfgui::{
    app::{App, AppContext},
    platform::WindowCommand,
    style::{Color, Layout, Length, Padding},
    ui::{ClickEvent, KeyboardActivation, RsxNode, global_state, rsx},
    view::{Element, Text},
};
#[cfg(not(target_arch = "wasm32"))]
use rfgui_platform::AppConfig;
#[cfg(not(target_arch = "wasm32"))]
use std::{cell::Cell, rc::Rc};

#[cfg(not(target_arch = "wasm32"))]
struct Counter {
    index: usize,
    shutdowns: Rc<Cell<usize>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl App for Counter {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let count = global_state(|| self.index * 100);
        let value = count.get();
        let add = move |_: &mut ClickEvent| count.update(|n| *n += 1);
        let close =
            |event: &mut ClickEvent| event.meta.viewport().window_command(WindowCommand::Close);
        let accent = if self.index == 0 {
            "#214E69"
        } else {
            "#624290"
        };
        rsx! {
            <Element style={{
                width: Length::percent(100.), height: Length::percent(100.),
                layout: Layout::flow().column(), color: Color::hex("#FFFFFF"),
                background_color: Color::hex("#1D2432"),
            }}>
                <Element focusable keyboard_activation={KeyboardActivation::Button} on_click={add} style={{
                    width: Length::percent(100.), height: Length::percent(60.),
                    padding: Padding::uniform(Length::px(24.)),
                    background_color: Color::hex(accent),
                }}>
                    <Text>{format!("Count  {value}     +1")}</Text>
                </Element>
                <Element focusable keyboard_activation={KeyboardActivation::Button} on_click={close} style={{
                    width: Length::percent(100.), height: Length::percent(40.),
                    padding: Padding::uniform(Length::px(18.)),
                }}>
                    <Text>"Close this window"</Text>
                </Element>
            </Element>
        }
    }

    fn on_shutdown(&mut self, _: &mut AppContext<'_>) {
        self.shutdowns.set(self.shutdowns.get() + 1);
    }
}

#[cfg(all(
    feature = "renderer-perf",
    not(any(windows, target_os = "macos", target_arch = "wasm32"))
))]
#[path = "multi_window/verify.rs"]
mod verify;

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let shutdowns = [Rc::new(Cell::new(0)), Rc::new(Cell::new(0))];
    let apps = std::array::from_fn::<_, 2, _>(|index| {
        let app = Counter {
            index,
            shutdowns: shutdowns[index].clone(),
        };
        let config = AppConfig {
            title: format!("RFGUI · Counter {}", index + 1),
            initial_size: (310, 224),
            ..Default::default()
        };
        (Box::new(app) as Box<dyn App>, config)
    });
    if let Some(mode) = std::env::args().find(|arg| arg == "--verify" || arg == "--verify-routing")
    {
        #[cfg(all(feature = "renderer-perf", not(any(windows, target_os = "macos"))))]
        return verify::run(apps, shutdowns, mode == "--verify-routing");
        #[cfg(any(windows, target_os = "macos", not(feature = "renderer-perf")))]
        panic!("{mode} requires a winit window and --features renderer-perf");
    }
    examples::register_fonts();
    rfgui_platform::run_windows(apps);
}

#[cfg(target_arch = "wasm32")]
fn main() {}
