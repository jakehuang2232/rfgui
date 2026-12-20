//! RFGUI benchmark app. See `../README.md` for the scenarios.

mod scenes;

use bench_harness::{Config, WINDOW_HEIGHT, WINDOW_WIDTH, scene};
use rfgui::app::{App, AppConfig, AppContext, WheelConfig};
use rfgui::platform::{
    CallbackCursorSink, CallbackRedrawRequester, NullClipboard, PlatformServices, WheelDeltaMode,
    WheelPhase,
};
use rfgui::style::Color;
use rfgui::ui::{RsxNode, global_state, rsx};
use rfgui::view::viewport::Viewport;
use scenes::{Anim, Frame, ListFull, ListVirtual, Medium, Min, Partial, Root, TextLayout, TextRecolor};
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct BenchApp {
    config: &'static Config,
}

impl App for BenchApp {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        let n = self.config.n;
        let content = match (self.config.scenario.as_str(), self.config.variant.as_str()) {
            ("min", _) => rsx! { <Min /> },
            ("medium" | "idle", _) => rsx! { <Medium /> },
            ("list", "virtual") => rsx! { <ListVirtual n={n} /> },
            ("list", _) => rsx! { <ListFull n={n} /> },
            ("partial", variant) => rsx! { <Partial n={n} by_row={variant == "rows"} /> },
            ("text-layout", _) => rsx! { <TextLayout n={n} /> },
            ("text-recolor", _) => rsx! { <TextRecolor n={n} /> },
            ("anim", variant) => rsx! {
                <Anim n={n} opaque={variant != ""} transform={variant == "transform"} />
            },
            (other, _) => {
                eprintln!("unsupported: unknown scenario {other}");
                std::process::exit(3);
            }
        };
        rsx! { <Root>{content}</Root> }
    }
}

/// A host that renders a frame for every redraw and asks for the next one.
struct Host {
    config: &'static Config,
    app: Option<Box<dyn App>>,
    window: Option<Arc<Window>>,
    viewport: Option<Viewport>,
    clipboard: NullClipboard,
    cursor: CallbackCursorSink,
    redraw: CallbackRedrawRequester,
    scrolled: f32,
}

impl Host {
    fn frame(&mut self) {
        let (Some(window), Some(viewport)) = (&self.window, &mut self.viewport) else {
            return;
        };
        let tick = bench_harness::tick();
        viewport.app_on_ready(PlatformServices {
            clipboard: &mut self.clipboard,
            cursor: &mut self.cursor,
            redraw: &self.redraw,
        });
        match self.config.scenario.as_str() {
            // A state change is how an app asks for a frame. The static
            // scenarios never read it, so their frame has nothing new to show.
            "partial" | "text-recolor" | "anim" | "min" | "medium" | "text-layout" => {
                viewport.with_ui_runtime(|| global_state(|| Frame(0)).set(Frame(tick.frame)));
            }
            "list" => {
                let offset = scene::list_scroll_offset(tick.frame, self.config.n);
                viewport.set_pointer_position_viewport(WINDOW_WIDTH / 2.0, WINDOW_HEIGHT / 2.0);
                // The momentum phase scrolls by the exact distance at once; the
                // other phases start an eased wheel animation instead.
                viewport.dispatch_pointer_wheel_event_full(
                    0.0,
                    offset - self.scrolled,
                    WheelDeltaMode::Pixel,
                    WheelPhase::Momentum,
                );
                self.scrolled = offset;
            }
            _ => {}
        }
        // Diagnostic: print the retained renderer's surface report for one frame.
        if std::env::var("BENCH_RA_REPORT").is_ok_and(|at| at.parse() == Ok(tick.frame)) {
            viewport.request_retained_auto_report();
        }
        let _ = viewport.render_frame(PlatformServices {
            clipboard: &mut self.clipboard,
            cursor: &mut self.cursor,
            redraw: &self.redraw,
        });
        let _ = viewport.drain_platform_requests();
        window.request_redraw();
    }
}

impl ApplicationHandler for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("bench-rfgui")
            .with_inner_size(LogicalSize::new(WINDOW_WIDTH as f64, WINDOW_HEIGHT as f64));
        let window = Arc::new(event_loop.create_window(attributes).expect("window"));
        let mut viewport = Viewport::new();
        viewport.set_app(self.app.take().expect("app"));
        viewport.set_scale_factor(window.scale_factor() as f32);
        let size = window.inner_size();
        viewport.set_size(size.width, size.height);
        viewport.set_clear_color(Box::new(background()));
        pollster::block_on(viewport.attach(window.clone()));
        // Input is synthetic, so it must not depend on which window is key.
        viewport.set_host_focus(true);
        window.request_redraw();
        self.viewport = Some(viewport);
        self.window = Some(window);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(viewport) = self.viewport.as_mut() {
                    viewport.set_size(size.width, size.height);
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(viewport) = self.viewport.as_mut() {
                    viewport.set_scale_factor(scale_factor as f32);
                }
            }
            WindowEvent::RedrawRequested => self.frame(),
            _ => {}
        }
    }
}

fn background() -> Color {
    let [r, g, b] = scene::BACKGROUND;
    Color::rgb(r, g, b)
}

fn main() {
    let config = bench_harness::init("rfgui");
    if config.scenario == "list" && !matches!(config.variant.as_str(), "full" | "virtual") {
        eprintln!("unsupported: list variant {:?}", config.variant);
        std::process::exit(3);
    }
    let app = Box::new(BenchApp { config });
    if config.scenario == "idle" {
        // Nothing drives this scenario, so the stock example runner hosts it.
        examples::winit_runner::run_windows([(
            app as Box<dyn App>,
            AppConfig {
                title: String::from("bench-rfgui"),
                initial_size: (WINDOW_WIDTH as u32, WINDOW_HEIGHT as u32),
                scale_factor: None,
                transparent: false,
                clear_color: Some(background()),
                wheel: WheelConfig::default(),
            },
        )]);
        return;
    }
    let event_loop = EventLoop::new().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut host = Host {
        config,
        app: Some(app),
        window: None,
        viewport: None,
        clipboard: NullClipboard::default(),
        cursor: CallbackCursorSink::new(|_| {}),
        redraw: CallbackRedrawRequester::new(|| {}),
        scrolled: 0.0,
    };
    event_loop.run_app(&mut host).expect("event loop");
}
