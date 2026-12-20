//! RFGUI benchmark app. See `../README.md` for the scenarios.

#[cfg(feature = "fixed-cost")]
mod fixed;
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
use scenes::{
    Anim, Frame, ListFull, ListVirtual, Medium, Min, Partial, Root, TextLayout, TextRecolor,
};
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// The frame `BENCH_PASS_REPORT` names, read once.
fn pass_report_frame() -> Option<u64> {
    static FRAME: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *FRAME.get_or_init(|| std::env::var("BENCH_PASS_REPORT").ok()?.parse().ok())
}

struct BenchApp {
    config: &'static Config,
}

impl App for BenchApp {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        let n = self.config.n;
        let content = match (self.config.scenario.as_str(), self.config.variant.as_str()) {
            #[cfg(feature = "fixed-cost")]
            ("fixed", "empty") => return RsxNode::fragment(Vec::new()),
            #[cfg(feature = "fixed-cost")]
            ("fixed", "redraw" | "move") if n > 0 => rsx! {
                <Anim n={n} opaque={true} transform={false} />
            },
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
    compact: bool,
}

impl Host {
    /// The surface size in physical pixels and the device scale.
    fn surface(&self, window: &Window) -> (u32, u32, f32) {
        let scale = window.scale_factor() as f32;
        if self.compact {
            // Render what the standard window renders. Only the layer that
            // shows it on screen is small.
            let pixels = |logical: f32| (logical * scale).round() as u32;
            (pixels(WINDOW_WIDTH), pixels(WINDOW_HEIGHT), scale)
        } else {
            let size = window.inner_size();
            (size.width, size.height, scale)
        }
    }

    fn frame(&mut self) {
        let (Some(window), Some(viewport)) = (&self.window, &mut self.viewport) else {
            return;
        };
        #[cfg(feature = "fixed-cost")]
        let tick = if self.compact && !fixed::has_presented() {
            // AppKit may not have made the inactive window visible yet.
            // Start the full warmup only once we have a drawable.
            bench_harness::Tick { frame: 0 }
        } else if self.config.scenario == "fixed" {
            bench_harness::tick_with_observer(fixed::boundary, fixed::finish)
        } else {
            bench_harness::tick()
        };
        #[cfg(not(feature = "fixed-cost"))]
        let tick = bench_harness::tick();
        viewport.app_on_ready(PlatformServices {
            clipboard: &mut self.clipboard,
            cursor: &mut self.cursor,
            redraw: &self.redraw,
        });
        match self.config.scenario.as_str() {
            #[cfg(feature = "fixed-cost")]
            "fixed" if self.config.variant != "move" => viewport.invalidate_frame_for_profiling(),
            // A state change is how an app asks for a frame. The static
            // scenarios never read it, so their frame has nothing new to show.
            "partial" | "text-recolor" | "anim" | "min" | "medium" | "text-layout" | "fixed" => {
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
        let services = PlatformServices {
            clipboard: &mut self.clipboard,
            cursor: &mut self.cursor,
            redraw: &self.redraw,
        };
        // Diagnostic: count the passes of one frame.
        if pass_report_frame() == Some(tick.frame) {
            let (_, work) = rfgui::ui::profile_ui_work(|| viewport.render_frame(services));
            eprintln!(
                "pass report frame={} graphics_passes_recorded={} render_passes_begun={}",
                tick.frame, work.graphics_passes_recorded, work.render_passes_begun
            );
        } else {
            let _ = viewport.render_frame(services);
        }
        #[cfg(feature = "fixed-cost")]
        if self.config.scenario == "fixed" {
            fixed::enter("host");
        }
        let _ = viewport.drain_platform_requests();
        #[cfg(feature = "fixed-cost")]
        if self.compact && !fixed::has_presented() {
            std::thread::sleep(rfgui::time::Duration::from_millis(10));
        }
        window.request_redraw();
        #[cfg(feature = "fixed-cost")]
        if self.config.scenario == "fixed" {
            fixed::enter("between_redraws");
        }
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
        let attributes = if self.compact {
            let display = event_loop.primary_monitor().expect("primary display");
            let scale = display.scale_factor();
            let size = display.size();
            let origin = display.position();
            // The layer shows the full 1280 × 800 surface scaled down.
            let factor = 0.15 * scale;
            let width = (WINDOW_WIDTH as f64 * factor).round() as u32;
            let height = (WINDOW_HEIGHT as f64 * factor).round() as u32;
            let x = size.width.saturating_sub(width + (12.0 * scale) as u32);
            let y = size.height.saturating_sub(height + (96.0 * scale) as u32);
            attributes
                .with_active(false)
                .with_decorations(false)
                .with_resizable(false)
                .with_window_level(winit::window::WindowLevel::AlwaysOnTop)
                .with_inner_size(winit::dpi::PhysicalSize::new(width, height))
                .with_position(winit::dpi::PhysicalPosition::new(
                    origin.x + x as i32,
                    origin.y + y as i32,
                ))
        } else {
            attributes
        };
        let window = Arc::new(event_loop.create_window(attributes).expect("window"));
        if self.compact {
            window
                .set_cursor_hittest(false)
                .expect("click-through window");
        }
        let mut viewport = Viewport::new();
        #[cfg(feature = "fixed-cost")]
        {
            let forwarding = std::env::var("BENCH_SURFACE_FORWARDING").as_deref() != Ok("0");
            viewport.set_surface_forwarding_enabled(forwarding);
            fixed::set_surface_forwarding(forwarding);
        }
        // Outside the fixed suite a compact window only needs the observer
        // to report its first presentation.
        #[cfg(feature = "fixed-cost")]
        if self.compact || self.config.scenario == "fixed" {
            viewport.set_frame_phase_observer(Some(fixed::enter));
        }
        viewport.set_app(self.app.take().expect("app"));
        let (width, height, scale) = self.surface(&window);
        #[cfg(feature = "fixed-cost")]
        if self.config.scenario == "fixed" {
            fixed::set_surface(self.compact, width, height);
        }
        viewport.set_scale_factor(scale);
        viewport.set_size(width, height);
        viewport.set_clear_color(Box::new(background()));
        pollster::block_on(viewport.attach(window.clone()));
        // Input is synthetic, so it must not depend on which window is key.
        // The fixed scenes take none; a suspended host drops the list's wheel.
        viewport.set_host_focus(!self.compact || self.config.scenario != "fixed");
        window.request_redraw();
        self.viewport = Some(viewport);
        self.window = Some(window);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Focused(true) if self.compact => {
                eprintln!("compact benchmark received keyboard focus");
                event_loop.exit();
            }
            #[cfg(feature = "fixed-cost")]
            WindowEvent::Occluded(true)
                if (self.compact || self.config.scenario == "fixed") && fixed::has_presented() =>
            {
                // A hidden surface can spin through thousands of failed acquisitions
                // and keep appending timing marks without presenting a single frame.
                eprintln!("benchmark window occluded");
                event_loop.exit();
            }
            WindowEvent::Resized(_) => {
                let Some(window) = &self.window else {
                    return;
                };
                let (width, height, scale) = self.surface(window);
                #[cfg(feature = "fixed-cost")]
                if self.config.scenario == "fixed" {
                    fixed::set_surface(self.compact, width, height);
                }
                if let Some(viewport) = self.viewport.as_mut() {
                    if self.compact {
                        viewport.set_scale_factor(scale);
                    }
                    viewport.set_size(width, height);
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } if !self.compact => {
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
    #[cfg(not(feature = "fixed-cost"))]
    if config.scenario == "fixed" {
        eprintln!("unsupported: rebuild rfgui-bench with --features fixed-cost");
        std::process::exit(3);
    }
    if config.scenario == "list" && !matches!(config.variant.as_str(), "full" | "virtual") {
        eprintln!("unsupported: list variant {:?}", config.variant);
        std::process::exit(3);
    }
    let compact = std::env::var("BENCH_FIXED_COMPACT").as_deref() == Ok("1");
    // Warmup waits for the first presentation, which only the phase observer
    // reports. The stock runner behind `idle` opens its own window.
    if compact && (cfg!(not(feature = "fixed-cost")) || config.scenario == "idle") {
        eprintln!(
            "unsupported: a compact window needs --features fixed-cost and a driven scenario"
        );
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
    let mut builder = EventLoop::builder();
    #[cfg(target_os = "macos")]
    if compact {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder
            .with_activation_policy(ActivationPolicy::Accessory)
            .with_activate_ignoring_other_apps(false)
            .with_default_menu(false);
    }
    let event_loop = builder.build().expect("event loop");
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
        compact,
    };
    event_loop.run_app(&mut host).expect("event loop");
}
