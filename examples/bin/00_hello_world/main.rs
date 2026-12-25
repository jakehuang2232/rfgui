extern crate rfgui;
extern crate rfgui_components;

mod scene;

use rfgui::app::{App, AppContext, WheelConfig};
use rfgui::style::Color;
use rfgui::ui::{RsxNode, rsx};
use rfgui_platform::AppConfig;

use crate::scene::MainScene;

struct HelloWorldApp;

impl App for HelloWorldApp {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        rsx! { <MainScene /> }
    }
}

fn make_config() -> AppConfig {
    AppConfig {
        title: String::from("RFGUI Example"),
        initial_size: (1280, 800),
        scale_factor: None,
        transparent: false,
        clear_color: Some(Color::rgb(40, 44, 52)),
        wheel: WheelConfig::default(),
        ..Default::default()
    }
}

fn main() {
    examples::register_fonts();
    rfgui_platform::run(HelloWorldApp, make_config());
}
