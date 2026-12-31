//! Starts apps: each gets a window and a viewport.
use super::app;
use super::config::WindowConfigWindows;
use super::platform::PlatformWindows;
use super::window::NativeWindow;
use crate::RunConfig;
use crate::instance;
use rfgui::app::{App, WindowRelation};
use rfgui::host::{EarlyGraphics, WindowHost, guard};
use rfgui::platform::AssetLoader;
use rfgui::view::{GpuMemory, Viewport};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows_core::Result;

/// Run an `App` until the user closes its window. Blocks the calling thread,
/// which every window belongs to.
pub fn run<A: App + 'static>(app: A, config: impl Into<WindowConfigWindows>) {
    run_windows([(Box::new(app) as Box<dyn App>, config)]);
}

/// Run every window on one message loop until the last one closes.
pub fn run_windows<C: Into<WindowConfigWindows>>(
    windows: impl IntoIterator<Item = (Box<dyn App>, C)>,
) {
    run_with(RunConfig::default(), windows);
}

/// Like [`run_windows`], with settings for the app as a whole.
pub fn run_with<C: Into<WindowConfigWindows>>(
    mut config: RunConfig,
    windows: impl IntoIterator<Item = (Box<dyn App>, C)>,
) {
    let Some((starts, exit)) = instance::enter(&mut config, app::wake) else {
        return;
    };
    ASSETS.set(config.assets);
    GPU_MEMORY.set(config.gpu_memory);
    for (app, config) in windows {
        request_open(app, config.into(), None);
    }
    if let Some(transparent) = REQUESTS.with_borrow(|requests| {
        let first = requests.first()?;
        Some(first.config.app.transparent)
    }) {
        let early = EarlyGraphics::start(transparent, config.gpu_memory, app::wake);
        GRAPHICS.set(Some(early));
    }
    app::run(starts, exit);
}

/// A window that waits for the end of the event that asked for it.
struct Request {
    app: Box<dyn App>,
    config: WindowConfigWindows,
    opener: Option<Rc<WindowHost>>,
}

thread_local! {
    static REQUESTS: RefCell<Vec<Request>> = const { RefCell::new(Vec::new()) };
    static ASSETS: RefCell<AssetLoader> = RefCell::default();
    static GPU_MEMORY: Cell<GpuMemory> = Cell::default();
    /// For the first window.
    static GRAPHICS: RefCell<Option<EarlyGraphics>> = const { RefCell::new(None) };
}

pub(super) fn request_open(
    app: Box<dyn App>,
    config: WindowConfigWindows,
    opener: Option<Rc<WindowHost>>,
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
pub(super) fn open_requested() -> Vec<Rc<NativeWindow>> {
    let mut windows = Vec::new();
    for request in REQUESTS.take() {
        let belongs = request.config.app.relation != WindowRelation::Independent;
        let opener = request.opener.as_ref();
        // It would close with its owner at once.
        if belongs && opener.is_some_and(|opener| opener.is_closing()) {
            continue;
        }
        let opened = guard(|| {
            let opened = open(request.app, &request.config, opener);
            // Without its first window there is no app.
            if opener.is_none() {
                return Some(opened.expect("failed to create a window"));
            }
            opened
                .inspect_err(|error| eprintln!("[warn] could not open a window: {error}"))
                .ok()
        });
        windows.extend(opened.flatten());
    }
    windows
}

/// The window stays hidden, so that everything is connected before Windows
/// reports focus and asks for the first frame. The first window does not wait
/// for the graphics API.
fn open(
    app: Box<dyn App>,
    config: &WindowConfigWindows,
    opener: Option<&Rc<WindowHost>>,
) -> Result<Rc<NativeWindow>> {
    let graphics = GRAPHICS.take();
    let window = NativeWindow::new(config, opener)?;
    let config = &config.app;
    let assets = ASSETS.with_borrow(Clone::clone);
    let mut viewport = Viewport::with_platform(PlatformWindows::new(window.clone(), assets));
    viewport.set_wheel_config(config.wheel);
    viewport.set_color_config(config.colors);
    viewport.set_transparent(config.transparent);
    viewport.set_gpu_memory(GPU_MEMORY.get());
    viewport.set_app(app);
    if let Some(color) = config.clear_color {
        viewport.set_clear_color(Box::new(color));
    }
    let (width, height) = window.physical_size();
    viewport.set_scale_factor(window.scale() as f32);
    viewport.set_size(width, height);
    let attached = window.clone();
    let attach = move |viewport: &mut Viewport| {
        if let Some(visuals) = attached.visuals() {
            viewport.use_composition_visuals(Box::new(visuals));
        }
        pollster::block_on(viewport.attach(attached.surface()));
    };
    match graphics {
        Some(graphics) => viewport.use_early_graphics(graphics),
        None => attach(&mut viewport),
    }
    viewport.set_host_focus(false);
    viewport.set_screen(window.screen());
    window.host().connect(viewport, attach);
    Ok(window)
}
