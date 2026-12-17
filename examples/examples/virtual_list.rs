//! Scroll 100,000 rows (pass --dynamic to measure variable heights) without allocating the entire data set.
use rfgui::{
    app::{App, AppConfig, AppContext, AppEvent},
    style::{Color, Length, Padding},
    ui::{Binding, RsxNode, rsx},
    view::{Element, Text},
};
use rfgui_components::{DynamicVirtualList, VirtualList, VirtualRowBuilder};
use std::rc::Rc;

struct Records {
    height: Binding<f32>,
    dynamic: bool,
}

impl App for Records {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let height = self.height.snapshot().get();
        let dynamic = self.dynamic;
        let row: VirtualRowBuilder = Rc::new(move |index| {
            let label = if dynamic && index % 4 == 0 {
                format!(
                    "Record {:06}   /   100,000\nAdditional details for this record",
                    index + 1
                )
            } else {
                format!("Record {:06}   /   100,000", index + 1)
            };
            let background = if index % 2 == 0 { "#F0F5FA" } else { "#FFFFFF" };
            rsx! {
                <Element style={{
                    width: Length::percent(100.), min_height: Length::px(40.),
                    height: (!dynamic).then_some(Length::px(40.)),
                    padding: Padding::uniform(Length::px(10.)),
                    background: Color::hex(background), color: Color::hex("#153754"),
                }}>
                    <Text>{label}</Text>
                </Element>
            }
        });
        if dynamic {
            rsx! {<DynamicVirtualList item_count={100_000} estimated_row_height={40.} height={height} render_row={row}/>}
        } else {
            rsx! {<VirtualList item_count={100_000} row_height={40.} height={height} render_row={row}/>}
        }
    }

    fn on_event(&mut self, event: &AppEvent, _: &mut AppContext<'_>) {
        match *event {
            AppEvent::Resized { height, scale, .. }
            | AppEvent::ScaleFactorChanged {
                scale,
                suggested_size: Some((_, height)),
            } => {
                self.height.set(height as f32 / scale);
            }
            _ => {}
        }
    }
}

fn main() {
    let config = AppConfig {
        title: "RFGUI · Virtual list".into(),
        initial_size: (420, 520),
        ..Default::default()
    };
    let app = Records {
        height: Binding::new(config.initial_size.1 as f32),
        #[cfg(not(target_arch = "wasm32"))]
        dynamic: std::env::args_os().any(|arg| arg == "--dynamic"),
        #[cfg(target_arch = "wasm32")]
        dynamic: true,
    };
    #[cfg(not(target_arch = "wasm32"))]
    examples::winit_runner::run(app, config);
    #[cfg(target_arch = "wasm32")]
    examples::web_runner::run(app, config);
}
