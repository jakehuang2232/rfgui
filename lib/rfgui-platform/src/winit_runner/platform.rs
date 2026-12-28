//! What one native window does for its viewport.
use super::native::{NativeWindow, Request};
use rfgui::app::{App, AppConfig, WindowRef};
use rfgui::platform::{
    AssetLoader, Clipboard, FileDialog, FileDialogReply, ImeCommand, NullClipboard, OpenTarget,
    Platform, PlatformInfo, WindowCommand,
};
#[cfg(windows)]
use rfgui::platform::{ContextMenuRequest, PendingDrag};
use rfgui::style::Cursor;
use rfgui::ui::DefaultShortcut;
use std::rc::Rc;
use std::sync::Arc;
use winit::event_loop::ActiveEventLoop;

pub struct WinitPlatform {
    // Drop the adapter before the native window.
    #[cfg(feature = "accessibility")]
    accessibility: super::accessibility::NativeAdapter,
    native: Rc<NativeWindow>,
    clipboard: Box<dyn Clipboard>,
}

impl WinitPlatform {
    /// Open a window with the settings that only this system has, as
    /// [`open_window`](rfgui::view::ViewportControl::open_window) does with
    /// the shared ones.
    pub fn open_window(
        &mut self,
        app: impl App + 'static,
        #[cfg(windows)] config: super::WindowConfigWindows,
        #[cfg(not(windows))] config: super::WindowConfigUnix,
    ) -> WindowRef {
        let (window, app) = WindowRef::link(app);
        self.request_open(Box::new(app), config);
        window
    }

    fn request_open(&self, app: Box<dyn App>, config: crate::NativeConfig) {
        self.native.shared.request(Request::Open {
            app,
            config,
            opener: Some(self.native.host.clone()),
        });
    }

    /// The window must not have been shown yet.
    #[cfg_attr(not(feature = "accessibility"), allow(unused_variables))]
    pub(super) fn new(event_loop: &ActiveEventLoop, native: Rc<NativeWindow>) -> Self {
        Self {
            #[cfg(feature = "accessibility")]
            accessibility: super::accessibility::NativeAdapter::new(
                event_loop,
                &native.window,
                native.waker(),
            ),
            native,
            clipboard: clipboard(),
        }
    }

    #[cfg(feature = "accessibility")]
    pub(super) fn process_event(&mut self, event: &winit::event::WindowEvent) {
        self.accessibility.process_event(&self.native.window, event);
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
        self.native.info()
    }

    fn asset_loader(&self) -> AssetLoader {
        self.native.shared.assets.clone()
    }

    fn default_shortcut(&self) -> DefaultShortcut {
        crate::winit_keyboard::default_shortcut()
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        self.native.waker()
    }

    #[cfg(feature = "accessibility")]
    fn accessibility(&mut self) -> Option<&mut dyn rfgui::platform::Accessibility> {
        Some(&mut self.accessibility)
    }

    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut *self.clipboard
    }

    fn set_cursor(&mut self, cursor: Cursor) {
        self.native.set_cursor(cursor);
    }

    fn request_redraw(&mut self) {
        self.native.host.request_redraw();
    }

    fn apply_window(&mut self, command: WindowCommand) {
        self.native.apply(command);
    }

    fn open_window(&mut self, app: Box<dyn App>, config: AppConfig) {
        self.request_open(app, config.into());
    }

    fn open(&mut self, target: OpenTarget) {
        super::open::open(&target);
    }

    fn show_file_dialog(&mut self, dialog: FileDialog, reply: FileDialogReply) {
        super::dialog::show(&self.native.window, dialog, reply);
    }

    #[cfg(windows)]
    fn show_context_menu(&mut self, menu: &ContextMenuRequest) -> bool {
        super::menu::show(&self.native, menu)
    }

    #[cfg(windows)]
    fn start_drag(&mut self, drag: PendingDrag) -> bool {
        let host = self.native.host.clone();
        self.native.shared.request(Request::Drag(host, drag));
        true
    }

    fn apply_ime(&mut self, command: ImeCommand) {
        crate::winit_ime::apply(&self.native.window, &command);
    }
}

pub(super) fn winit_cursor_from(cursor: Cursor) -> winit::window::Cursor {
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
