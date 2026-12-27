//! What one native window does for its viewport.
use super::*;
use crate::winit_screens::Plane;
use rfgui::app::{AppConfig, WindowRef, WindowTheme};
use rfgui::platform::{
    AssetLoader, Clipboard, FileDialog, FileDialogReply, ImeCommand, NullClipboard, OpenTarget,
    Platform, PlatformInfo, WindowCommand,
};
#[cfg(windows)]
use rfgui::platform::{ContextMenuRequest, PendingDrag};
use rfgui::style::Cursor;
use rfgui::ui::DefaultShortcut;
use std::sync::atomic::{AtomicBool, Ordering};
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::window::WindowLevel;

pub struct WinitPlatform {
    // Drop the adapter before the native window.
    #[cfg(feature = "accessibility")]
    accessibility: super::accessibility::NativeAdapter,
    window: Arc<Window>,
    info: settings::SharedInfo,
    plane: Plane,
    clipboard: Box<dyn Clipboard>,
    assets: AssetLoader,
    /// A frame is wanted. winit drops the redraw request of a hidden window on
    /// some systems, so this stays set until the window can draw.
    redraw: Arc<AtomicBool>,
    wake: EventLoopProxy<()>,
    cursor: Cursor,
    /// To open once the event is over.
    pub(super) windows: Vec<(Box<dyn App>, NativeConfig)>,
    pub(super) leave: Option<super::Leave>,
    /// The app hid the window.
    pub(super) hidden: bool,
    /// A size the window took on at once, which winit then does not report.
    pub(super) resized: Option<PhysicalSize<u32>>,
    /// To carry on once the event is over.
    #[cfg(windows)]
    pub(super) drag: Option<PendingDrag>,
    #[cfg(windows)]
    pub(super) menu_picked: super::menu::Picked,
}

#[cfg(windows)]
impl WinitPlatform {
    /// Open a window with the settings that only Windows has, as
    /// [`open_window`](rfgui::view::ViewportControl::open_window) does with
    /// the shared ones.
    pub fn open_window(
        &mut self,
        app: impl App + 'static,
        config: super::WindowConfigWindows,
    ) -> WindowRef {
        let (window, app) = WindowRef::link(app);
        self.windows.push((Box::new(app), config));
        window
    }
}

#[cfg(not(windows))]
impl WinitPlatform {
    /// Open a window with the settings that only Linux and BSD have, as
    /// [`open_window`](rfgui::view::ViewportControl::open_window) does with
    /// the shared ones.
    pub fn open_window(
        &mut self,
        app: impl App + 'static,
        config: super::WindowConfigUnix,
    ) -> WindowRef {
        let (window, app) = WindowRef::link(app);
        self.windows.push((Box::new(app), config));
        window
    }
}

impl WinitPlatform {
    /// The window must not have been shown yet.
    #[cfg_attr(not(feature = "accessibility"), allow(unused_variables))]
    pub(super) fn new(
        event_loop: &ActiveEventLoop,
        window: Arc<Window>,
        wake: EventLoopProxy<()>,
        assets: AssetLoader,
    ) -> Self {
        let mut info = PlatformInfo::default();
        info.theme = window_theme(window.theme());
        info.opens_windows = true;
        let mut this = Self {
            #[cfg(feature = "accessibility")]
            accessibility: super::accessibility::NativeAdapter::new(event_loop, &window),
            window,
            info: Arc::new(info.into()),
            plane: Plane::default(),
            clipboard: clipboard(),
            assets,
            redraw: Arc::default(),
            wake,
            cursor: Cursor::Default,
            windows: Vec::new(),
            leave: None,
            hidden: false,
            resized: None,
            #[cfg(windows)]
            drag: None,
            #[cfg(windows)]
            menu_picked: Default::default(),
        };
        settings::refresh(&this.info, this.waker(), true);
        this.look_at_screens();
        this
    }

    /// The user may have come from changing them.
    pub(super) fn focused(&mut self) {
        settings::refresh(&self.info, self.waker(), false);
        self.look_at_screens();
        // The answer of Windows is there already.
        #[cfg(windows)]
        self.request_redraw();
    }

    /// winit does not report when a screen comes, goes or changes. The system
    /// often moves or scales the windows then.
    pub(super) fn look_at_screens(&mut self) {
        let (plane, screens) = super::screens::read(&self.window);
        self.plane = plane;
        let mut info = self.info.lock().unwrap();
        if *info.screens != *screens {
            info.screens = screens.into();
            self.redraw.store(true, Ordering::Release);
        }
    }

    /// Where the window has moved to.
    pub(super) fn moved(&mut self, corner: PhysicalPosition<i32>) -> (i32, i32) {
        self.look_at_screens();
        self.plane.to_logical((corner.x, corner.y))
    }

    pub(super) fn bring_forward(&mut self) {
        self.set_visible(true);
        self.window.set_minimized(false);
        self.window.focus_window();
    }

    fn set_visible(&mut self, visible: bool) {
        self.hidden = !visible;
        self.window.set_visible(visible);
    }

    fn move_to(&self, (x, y): (i32, i32)) {
        if self.window.fullscreen().is_none() {
            self.window.set_outer_position(PhysicalPosition::new(x, y));
        }
    }

    fn set_size(&mut self, size: (u32, u32)) {
        let window = &self.window;
        if window.fullscreen().is_some() {
            return;
        }
        if window.is_maximized() {
            window.set_maximized(false);
        }
        self.resized = window.request_inner_size(logical(size)).or(self.resized);
    }

    #[cfg(feature = "accessibility")]
    pub(super) fn process_event(&mut self, event: &WindowEvent) {
        self.accessibility.process_event(&self.window, event);
    }

    pub(super) fn theme_changed(&mut self, theme: winit::window::Theme) {
        self.info.lock().unwrap().theme = window_theme(Some(theme));
        settings::refresh(&self.info, self.waker(), false);
        self.request_redraw();
    }

    pub(super) fn restore_cursor(&self) {
        self.window.set_cursor(winit_cursor_from(self.cursor));
    }

    #[cfg(feature = "renderer-perf")]
    pub(super) fn redraw_wanted(&self) -> bool {
        self.redraw.load(Ordering::Acquire)
    }

    pub(super) fn take_redraw(&self) -> bool {
        self.redraw.swap(false, Ordering::AcqRel)
    }
}

fn logical((width, height): (u32, u32)) -> LogicalSize<u32> {
    LogicalSize::new(width, height)
}

fn window_theme(theme: Option<winit::window::Theme>) -> WindowTheme {
    use winit::window::Theme;
    match theme {
        Some(Theme::Dark) => WindowTheme::Dark,
        Some(Theme::Light) | None => WindowTheme::Light,
    }
}

/// Falls back to memory where the system has none, as on headless machines.
fn clipboard() -> Box<dyn Clipboard> {
    #[cfg(feature = "desktop-clipboard")]
    if let Some(host) = crate::desktop_backend::ArboardClipboard::new() {
        return Box::new(host);
    }
    Box::new(NullClipboard::default())
}

impl Platform for WinitPlatform {
    fn info(&self) -> PlatformInfo {
        self.info.lock().unwrap().clone()
    }

    fn asset_loader(&self) -> AssetLoader {
        self.assets.clone()
    }

    fn default_shortcut(&self) -> DefaultShortcut {
        crate::winit_keyboard::default_shortcut()
    }

    // A loader thread only wakes the loop, which then asks the window.
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let (redraw, wake) = (self.redraw.clone(), self.wake.clone());
        Arc::new(move || {
            redraw.store(true, Ordering::Release);
            // Even a hidden window, which keeps the request, has timers to run.
            let _ = wake.send_event(());
        })
    }

    #[cfg(feature = "accessibility")]
    fn accessibility(&mut self) -> Option<&mut dyn rfgui::platform::Accessibility> {
        Some(&mut self.accessibility)
    }

    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut *self.clipboard
    }

    fn set_cursor(&mut self, cursor: Cursor) {
        self.cursor = cursor;
        self.restore_cursor();
    }

    fn request_redraw(&mut self) {
        self.redraw.store(true, Ordering::Release);
    }

    fn apply_window(&mut self, command: WindowCommand) {
        let window = &self.window;
        match command {
            WindowCommand::Close => self.leave = Some(super::Leave::Close),
            WindowCommand::RequestClose => self.leave = Some(super::Leave::Ask),
            WindowCommand::Quit => self.leave = Some(super::Leave::Quit),
            WindowCommand::Restart => self.leave = Some(super::Leave::Restart),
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
                self.move_to(self.plane.to_physical((x, y)));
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

    fn open_window(&mut self, app: Box<dyn App>, config: AppConfig) {
        self.windows.push((app, config.into()));
    }

    fn open(&mut self, target: OpenTarget) {
        super::open::open(&target);
    }

    fn show_file_dialog(&mut self, dialog: FileDialog, reply: FileDialogReply) {
        super::dialog::show(&self.window, dialog, reply);
    }

    #[cfg(windows)]
    fn show_context_menu(&mut self, menu: &ContextMenuRequest) -> bool {
        let (picked, wake) = (self.menu_picked.clone(), self.wake.clone());
        super::menu::show(&self.window, menu, picked, wake)
    }

    #[cfg(windows)]
    fn start_drag(&mut self, drag: PendingDrag) -> bool {
        self.drag = Some(drag);
        true
    }

    fn apply_ime(&mut self, command: ImeCommand) {
        crate::winit_ime::apply(&self.window, &command);
    }
}

fn winit_cursor_from(cursor: Cursor) -> winit::window::Cursor {
    use rfgui::style::Cursor as C;
    use winit::window::CursorIcon;
    let icon = match cursor {
        C::ContextMenu => CursorIcon::ContextMenu,
        C::Help => CursorIcon::Help,
        C::Pointer => CursorIcon::Pointer,
        C::Progress => CursorIcon::Progress,
        C::Wait => CursorIcon::Wait,
        C::Cell => CursorIcon::Cell,
        C::Crosshair => CursorIcon::Crosshair,
        C::Text => CursorIcon::Text,
        C::VerticalText => CursorIcon::VerticalText,
        C::Alias => CursorIcon::Alias,
        C::Copy => CursorIcon::Copy,
        C::Move => CursorIcon::Move,
        C::NoDrop => CursorIcon::NoDrop,
        C::NotAllowed => CursorIcon::NotAllowed,
        C::Grab => CursorIcon::Grab,
        C::Grabbing => CursorIcon::Grabbing,
        C::EResize => CursorIcon::EResize,
        C::NResize => CursorIcon::NResize,
        C::NeResize => CursorIcon::NeResize,
        C::NwResize => CursorIcon::NwResize,
        C::SResize => CursorIcon::SResize,
        C::SeResize => CursorIcon::SeResize,
        C::SwResize => CursorIcon::SwResize,
        C::WResize => CursorIcon::WResize,
        C::EwResize => CursorIcon::EwResize,
        C::NsResize => CursorIcon::NsResize,
        C::NeswResize => CursorIcon::NeswResize,
        C::NwseResize => CursorIcon::NwseResize,
        C::ColResize => CursorIcon::ColResize,
        C::RowResize => CursorIcon::RowResize,
        C::AllScroll => CursorIcon::AllScroll,
        C::ZoomIn => CursorIcon::ZoomIn,
        C::ZoomOut => CursorIcon::ZoomOut,
        C::DndAsk => CursorIcon::Alias,
        C::AllResize => CursorIcon::Move,
        _ => CursorIcon::Default,
    };
    winit::window::Cursor::Icon(icon)
}
