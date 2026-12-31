//! Starts apps: each gets a window and a viewport.
use super::app;
use super::config::WindowConfigMacOS;
use super::platform::PlatformMacOS;
use super::window::MacWindow;
use crate::RunConfig;
use crate::instance;
use objc2::MainThreadMarker;
use rfgui::app::{App, WindowRelation};
use rfgui::host::{EarlyGraphics, guard};
use rfgui::platform::AssetLoader;
use rfgui::view::{GpuMemory, Viewport};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Run an `App` until the user closes its window. Call it on the main thread,
/// which it blocks.
pub fn run<A: App + 'static>(app: A, config: impl Into<WindowConfigMacOS>) {
    run_windows([(Box::new(app) as Box<dyn App>, config)]);
}

/// Run every window on one event loop until the last one closes.
pub fn run_windows<C: Into<WindowConfigMacOS>>(
    windows: impl IntoIterator<Item = (Box<dyn App>, C)>,
) {
    run_with(RunConfig::default(), windows);
}

/// Like [`run_windows`], with settings for the app as a whole.
pub fn run_with<C: Into<WindowConfigMacOS>>(
    mut config: RunConfig,
    windows: impl IntoIterator<Item = (Box<dyn App>, C)>,
) {
    let Some((starts, exit)) = instance::enter(&mut config, app::wake) else {
        return;
    };
    use_assets(config.assets.clone());
    use_gpu_memory(config.gpu_memory);
    for (app, config) in windows {
        request_open(app, config.into(), None);
    }
    if let Some(transparent) = REQUESTS.with_borrow(|requests| {
        let first = requests.first()?;
        Some(first.config.app.transparent)
    }) {
        use_graphics(EarlyGraphics::start(transparent, config.gpu_memory, || ()));
    }
    app::run(config, starts, exit);
}

/// A window that waits for the end of the event that asked for it.
struct Request {
    app: Box<dyn App>,
    config: WindowConfigMacOS,
    opener: Option<Rc<MacWindow>>,
}

thread_local! {
    static REQUESTS: RefCell<Vec<Request>> = const { RefCell::new(Vec::new()) };
    static ASSETS: RefCell<AssetLoader> = RefCell::default();
    static GPU_MEMORY: Cell<GpuMemory> = Cell::default();
    static GRAPHICS: RefCell<Option<EarlyGraphics>> = const { RefCell::new(None) };
}

/// For the windows that open from now on.
pub(super) fn use_assets(assets: AssetLoader) {
    ASSETS.set(assets);
}

/// For the windows that open from now on.
pub(super) fn use_gpu_memory(memory: GpuMemory) {
    GPU_MEMORY.set(memory);
}

/// For the next window that opens.
pub(super) fn use_graphics(early: EarlyGraphics) {
    GRAPHICS.set(Some(early));
}

pub(super) fn request_open(
    app: Box<dyn App>,
    config: WindowConfigMacOS,
    opener: Option<Rc<MacWindow>>,
) {
    REQUESTS.with_borrow_mut(|requests| {
        requests.push(Request {
            app,
            config,
            opener,
        })
    });
}

pub(super) fn has_requests() -> bool {
    REQUESTS.with_borrow(|requests| !requests.is_empty())
}

/// Open what was asked for, still hidden.
pub(super) fn open_requested(mtm: MainThreadMarker) -> Vec<Rc<MacWindow>> {
    let mut windows = Vec::new();
    for request in REQUESTS.take() {
        let belongs = request.config.app.relation != WindowRelation::Independent;
        let opener = request.opener.as_ref();
        // It would close with its owner at once.
        if belongs && opener.is_some_and(|opener| opener.host().is_closing()) {
            continue;
        }
        windows.extend(guard(|| open(mtm, request.app, &request.config, opener)));
    }
    windows
}

/// The window stays hidden, so that everything is connected before AppKit
/// reports focus and asks for the first frame.
pub(super) fn open(
    mtm: MainThreadMarker,
    app: Box<dyn App>,
    config: &WindowConfigMacOS,
    opener: Option<&Rc<MacWindow>>,
) -> Rc<MacWindow> {
    let window = Rc::new(MacWindow::new(mtm, config, opener));
    let config = &config.app;
    let assets = ASSETS.with_borrow(Clone::clone);
    let mut viewport = Viewport::with_platform(PlatformMacOS::new(window.clone(), assets));
    viewport.set_wheel_config(config.wheel);
    viewport.set_color_config(config.colors);
    viewport.set_transparent(config.transparent);
    viewport.set_gpu_memory(GPU_MEMORY.get());
    viewport.set_app(app);
    if let Some(color) = config.clear_color {
        viewport.set_clear_color(Box::new(color));
    }
    let view = window.view();
    let (width, height) = view.physical_size();
    viewport.set_scale_factor(view.scale() as f32);
    viewport.set_size(width, height);
    let attached = window.clone();
    let attach = move |viewport: &mut Viewport| {
        pollster::block_on(viewport.attach(attached.surface()));
    };
    if let Some(graphics) = GRAPHICS.take() {
        viewport.use_early_graphics(graphics);
    }
    attach(&mut viewport);
    viewport.set_host_focus(false);
    viewport.set_screen(window.screen());
    window.host().connect(viewport, attach);
    window
}
