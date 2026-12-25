extern crate rfgui;
extern crate rfgui_components;

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOCATOR: rlsf::SmallGlobalTlsf = rlsf::SmallGlobalTlsf::new();

mod doc;
mod inspector_panel;
mod outline;
mod page;
mod pages;
mod scene;
mod search;
mod showcase;
mod sidebar;
mod utils;

use rfgui::app::{App, AppContext, WheelConfig};
use rfgui::style::Color;
use rfgui::ui::{RsxNode, rsx};
use rfgui_platform::AppConfig;

use crate::scene::MainScene;

struct WindowDemoApp;

impl App for WindowDemoApp {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        rsx! { <MainScene /> }
    }
}

fn make_config() -> AppConfig {
    AppConfig {
        title: String::from("RFGUI Window Demo"),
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
    rfgui_platform::run(WindowDemoApp, make_config());
}

#[cfg(test)]
#[path = "main/performance_tests.rs"]
mod performance_tests;
