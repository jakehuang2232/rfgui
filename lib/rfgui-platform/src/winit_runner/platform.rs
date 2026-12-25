//! What one native window does for its viewport.
use super::*;
use rfgui::app::{AppConfig, WindowTheme};
#[cfg(windows)]
use rfgui::platform::PendingDrag;
use rfgui::platform::{
    Clipboard, FileDialog, FileDialogReply, ImeCommand, NullClipboard, OpenTarget, Platform,
    PlatformInfo, WindowCommand,
};
use rfgui::style::Cursor;
use rfgui::ui::DefaultShortcut;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct WinitPlatform {
    // Drop the adapter before the native window.
    #[cfg(feature = "accessibility")]
    accessibility: super::accessibility::NativeAdapter,
    window: Arc<Window>,
    info: settings::SharedInfo,
    clipboard: Box<dyn Clipboard>,
    /// A frame is wanted. winit drops the redraw request of a hidden window on
    /// some systems, so this stays set until the window can draw.
    redraw: Arc<AtomicBool>,
    wake: EventLoopProxy<()>,
    cursor: Cursor,
    /// To open once the event is over.
    pub(super) windows: Vec<(Box<dyn App>, NativeConfig)>,
    pub(super) leave: Option<super::Leave>,
    /// To carry on once the event is over.
    #[cfg(windows)]
    pub(super) drag: Option<PendingDrag>,
}

#[cfg(windows)]
impl WinitPlatform {
    /// Open a window with the settings that only Windows has, as
    /// [`open_window`](rfgui::view::ViewportControl::open_window) does with
    /// the shared ones.
    pub fn open_window(&mut self, app: impl App + 'static, config: super::WindowConfigWindows) {
        self.windows.push((Box::new(app), config));
    }
}

#[cfg(not(windows))]
impl WinitPlatform {
    /// Open a window with the settings that only Linux and BSD have, as
    /// [`open_window`](rfgui::view::ViewportControl::open_window) does with
    /// the shared ones.
    pub fn open_window(&mut self, app: impl App + 'static, config: super::WindowConfigUnix) {
        self.windows.push((Box::new(app), config));
    }
}

impl WinitPlatform {
    /// The window must not have been shown yet.
    #[cfg_attr(not(feature = "accessibility"), allow(unused_variables))]
    pub(super) fn new(
        event_loop: &ActiveEventLoop,
        window: Arc<Window>,
        wake: EventLoopProxy<()>,
    ) -> Self {
        let mut info = PlatformInfo::default();
        info.theme = window_theme(window.theme());
        info.opens_windows = true;
        let this = Self {
            #[cfg(feature = "accessibility")]
            accessibility: super::accessibility::NativeAdapter::new(event_loop, &window),
            window,
            info: Arc::new(info.into()),
            clipboard: clipboard(),
            redraw: Arc::default(),
            wake,
            cursor: Cursor::Default,
            windows: Vec::new(),
            leave: None,
            #[cfg(windows)]
            drag: None,
        };
        settings::refresh(&this.info, this.waker(), true);
        this
    }

    /// The user may have come from changing them.
    pub(super) fn focused(&mut self) {
        settings::refresh(&self.info, self.waker(), false);
        // The answer of Windows is there already.
        #[cfg(windows)]
        self.request_redraw();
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
            WindowCommand::StartMove => {
                let _ = window.drag_window();
            }
            WindowCommand::TitleBarDoubleClick => {
                if window.is_resizable() {
                    window.set_maximized(!window.is_maximized());
                }
            }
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
        C::Default => CursorIcon::Default,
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
    };
    winit::window::Cursor::Icon(icon)
}
