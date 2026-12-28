//! One native window, which its platform and the event loop share.
use super::settings;
use crate::NativeConfig;
use crate::winit_screens::Plane;
use rfgui::app::{App, AppEvent, WindowTheme};
use rfgui::host::WindowHost;
#[cfg(windows)]
use rfgui::platform::PendingDrag;
use rfgui::platform::{AssetLoader, PlatformInfo, WindowCommand};
use rfgui::style::Cursor;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::EventLoopProxy;
use winit::window::{Theme, Window, WindowLevel};

/// Something for the event loop to do, once the event is over in which an app
/// asked for it.
pub(super) enum Request {
    Open {
        app: Box<dyn App>,
        config: NativeConfig,
        opener: Option<Rc<WindowHost>>,
    },
    /// Close the window if no app speaks against it.
    AskToClose(Rc<WindowHost>),
    /// Close every window, or none.
    Quit { restart: bool },
    #[cfg(windows)]
    Drag(Rc<WindowHost>, PendingDrag),
}

/// What all windows of an event loop have in common.
#[derive(Clone)]
pub(super) struct Shared {
    pub(super) requests: Rc<RefCell<Vec<Request>>>,
    pub(super) wake: EventLoopProxy<()>,
    pub(super) assets: AssetLoader,
}

impl Shared {
    pub(super) fn request(&self, request: Request) {
        self.requests.borrow_mut().push(request);
    }

    pub(super) fn wake(&self) {
        // It only fails once the event loop is gone.
        let _ = self.wake.send_event(());
    }
}

pub(super) struct NativeWindow {
    pub(super) window: Arc<Window>,
    pub(super) host: Rc<WindowHost>,
    pub(super) shared: Shared,
    info: settings::SharedInfo,
    plane: RefCell<Plane>,
    cursor: Cell<Cursor>,
    /// Other windows cover it.
    occluded: Cell<bool>,
    /// The app hid it.
    hidden: Cell<bool>,
    /// The app was told that nobody sees the window.
    unseen: Cell<bool>,
}

impl NativeWindow {
    pub(super) fn new(window: Arc<Window>, host: Rc<WindowHost>, shared: Shared) -> Self {
        let mut info = PlatformInfo::default();
        info.theme = window_theme(window.theme());
        info.opens_windows = true;
        let this = Self {
            window,
            host,
            shared,
            info: Arc::new(info.into()),
            plane: RefCell::default(),
            cursor: Cell::new(Cursor::Default),
            occluded: Cell::new(false),
            hidden: Cell::new(false),
            unseen: Cell::new(false),
        };
        settings::refresh(&this.info, this.waker(), true);
        this.look_at_screens();
        this
    }

    pub(super) fn info(&self) -> PlatformInfo {
        self.info.lock().unwrap().clone()
    }

    pub(super) fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let wake = self.shared.wake.clone();
        self.host.waker(move || {
            let _ = wake.send_event(());
        })
    }

    /// Have the system ask for the frame that the window needs. Windows does
    /// that even while the user resizes the window, when the event loop stands
    /// still.
    pub(super) fn request_frame(&self) {
        if self.host.needs_frame() {
            self.window.request_redraw();
        }
    }

    /// The user may have come from changing them.
    pub(super) fn focused(&self) {
        settings::refresh(&self.info, self.waker(), false);
        self.look_at_screens();
        // The answer of Windows is there already.
        #[cfg(windows)]
        self.host.request_redraw();
    }

    pub(super) fn theme_changed(&self, theme: Theme) {
        self.info.lock().unwrap().theme = window_theme(Some(theme));
        settings::refresh(&self.info, self.waker(), false);
        self.host.request_redraw();
    }

    /// winit does not report when a screen comes, goes or changes. The system
    /// often moves or scales the windows then.
    pub(super) fn look_at_screens(&self) {
        let (plane, screens) = super::screens::read(&self.window);
        self.plane.replace(plane);
        let mut info = self.info.lock().unwrap();
        if *info.screens != *screens {
            info.screens = screens.into();
            self.host.request_redraw();
        }
    }

    pub(super) fn moved(&self, corner: PhysicalPosition<i32>) {
        self.look_at_screens();
        let (x, y) = self.plane.borrow().to_logical((corner.x, corner.y));
        self.host.push(AppEvent::Moved { x, y });
    }

    /// A position in the window, from physical pixels.
    #[cfg(windows)]
    pub(super) fn logical(&self, x: i32, y: i32) -> (f32, f32) {
        PhysicalPosition::new(x, y)
            .to_logical::<f32>(self.window.scale_factor())
            .into()
    }

    pub(super) fn is_hidden(&self) -> bool {
        self.hidden.get()
    }

    pub(super) fn set_occluded(&self, occluded: bool) {
        self.occluded.set(occluded);
        self.update_unseen();
    }

    fn set_visible(&self, visible: bool) {
        self.window.set_visible(visible);
        self.host.set_visible(visible);
        self.hidden.set(!visible);
        self.update_unseen();
    }

    /// Tell the app when the window goes out of sight or comes back.
    fn update_unseen(&self) {
        let unseen = self.occluded.get() || self.hidden.get();
        if self.unseen.replace(unseen) == unseen {
            return;
        }
        self.host.push(AppEvent::Occluded(unseen));
        // The system may have dropped the content.
        if !unseen {
            self.host.request_redraw();
        }
    }

    pub(super) fn bring_forward(&self) {
        self.set_visible(true);
        self.window.set_minimized(false);
        self.window.focus_window();
    }

    pub(super) fn set_cursor(&self, cursor: Cursor) {
        self.cursor.set(cursor);
        self.restore_cursor();
    }

    pub(super) fn restore_cursor(&self) {
        self.window
            .set_cursor(super::platform::winit_cursor_from(self.cursor.get()));
    }

    fn move_to(&self, (x, y): (i32, i32)) {
        if self.window.fullscreen().is_none() {
            self.window.set_outer_position(PhysicalPosition::new(x, y));
        }
    }

    fn set_size(&self, size: (u32, u32)) {
        let window = &self.window;
        if window.fullscreen().is_some() {
            return;
        }
        if window.is_maximized() {
            window.set_maximized(false);
        }
        // winit does not report a size that the window takes on at once.
        if let Some(size) = window.request_inner_size(logical(size)) {
            self.host.push(AppEvent::Resized {
                width: size.width,
                height: size.height,
                scale: window.scale_factor() as f32,
            });
        }
    }

    pub(super) fn apply(&self, command: WindowCommand) {
        let window = &self.window;
        match command {
            WindowCommand::Close => self.host.request_close(),
            WindowCommand::RequestClose => {
                self.shared.request(Request::AskToClose(self.host.clone()));
            }
            WindowCommand::Quit => self.shared.request(Request::Quit { restart: false }),
            WindowCommand::Restart => self.shared.request(Request::Quit { restart: true }),
            WindowCommand::Minimize => window.set_minimized(true),
            WindowCommand::Maximize => window.set_maximized(true),
            WindowCommand::Restore => {
                window.set_minimized(false);
                window.set_maximized(false);
            }
            WindowCommand::SetFullscreen(enable) => {
                use winit::window::Fullscreen;
                window.set_fullscreen(enable.then_some(Fullscreen::Borderless(None)));
            }
            WindowCommand::SetTitle(title) => window.set_title(&title),
            WindowCommand::SetSize(width, height) => self.set_size((width, height)),
            WindowCommand::SetSizeLimits { min, max } => {
                window.set_min_inner_size(min.map(logical));
                window.set_max_inner_size(max.map(logical));
            }
            WindowCommand::SetResizable(resizable) => window.set_resizable(resizable),
            WindowCommand::SetPosition(x, y) => {
                self.look_at_screens();
                let corner = self.plane.borrow().to_physical((x, y));
                self.move_to(corner);
            }
            WindowCommand::Center => {
                if let Some(monitor) = window.current_monitor() {
                    let own = window.outer_size();
                    let area = super::screens::work_area(&monitor);
                    self.move_to(area.centered((own.width, own.height)));
                }
            }
            WindowCommand::BringToFront => self.bring_forward(),
            WindowCommand::SetVisible(visible) => self.set_visible(visible),
            WindowCommand::SetAlwaysOnTop(above) => window.set_window_level(if above {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            }),
            WindowCommand::StartMove => {
                let _ = window.drag_window();
            }
            WindowCommand::TitleBarDoubleClick => {
                if window.is_resizable() {
                    window.set_maximized(!window.is_maximized());
                }
            }
            // One that this host does not know yet.
            _ => {}
        }
    }
}

fn logical((width, height): (u32, u32)) -> LogicalSize<u32> {
    LogicalSize::new(width, height)
}

fn window_theme(theme: Option<Theme>) -> WindowTheme {
    match theme {
        Some(Theme::Dark) => WindowTheme::Dark,
        Some(Theme::Light) | None => WindowTheme::Light,
    }
}
