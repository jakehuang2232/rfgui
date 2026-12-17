//! Loopback browser fixture for scripts/test-browser-focus.mjs.
//! The server supplies the same origin resources and a deliberate 404.
use rfgui::app::{App, AppConfig, AppContext};
use rfgui::style::{Color, Layout, Length};
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::{Element, Image, ImageSource, Svg, SvgSource, Text};

struct Assets;

impl App for Assets {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let loading = || rsx! {<Text>"Pending"</Text>};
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
            </Element>
        }
    }
}

fn main() {
    let config = AppConfig {
        initial_size: (320, 200),
        ..Default::default()
    };
    #[cfg(target_arch = "wasm32")]
    examples::web_runner::run(Assets, config);
    #[cfg(not(target_arch = "wasm32"))]
    examples::winit_runner::run(Assets, config);
}
