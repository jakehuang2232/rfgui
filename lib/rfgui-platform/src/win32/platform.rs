//! What a viewport can ask of Windows.
#[cfg(feature = "accessibility")]
use super::accessibility::NativeAdapter;
use super::app::{self, Modal};
use super::config::WindowConfigWindows;
use super::host;
use super::window::NativeWindow;
use rfgui::app::{App, AppConfig, WindowRef};
use rfgui::platform::{
    AssetLoader, Clipboard, ContextMenuRequest, FileDialog, FileDialogReply, ImeCommand,
    OpenTarget, PendingDrag, Platform, PlatformInfo, WindowCommand,
};
use rfgui::style::Cursor;
use rfgui::ui::DefaultShortcut;
use std::rc::Rc;
use std::sync::Arc;

/// The Windows side of one window. Methods outside the engine's platform
/// interface are features that only Windows has.
pub struct PlatformWindows {
    // Drop the adapter before the native window.
    #[cfg(feature = "accessibility")]
    accessibility: NativeAdapter,
    window: Rc<NativeWindow>,
    clipboard: Box<dyn Clipboard>,
    assets: AssetLoader,
}

impl PlatformWindows {
    /// The window must not have been shown yet.
    pub(super) fn new(window: Rc<NativeWindow>, assets: AssetLoader) -> Self {
        Self {
            #[cfg(feature = "accessibility")]
            accessibility: NativeAdapter::new(window.native(), window.host().waker(app::wake)),
            window,
            clipboard: crate::system_clipboard::open(),
            assets,
        }
    }

    /// Open a window with the settings that only Windows has, as
    /// [`open_window`](rfgui::view::ViewportControl::open_window) does with
    /// the shared ones.
    pub fn open_window(
        &mut self,
        app: impl App + 'static,
        config: WindowConfigWindows,
    ) -> WindowRef {
        let (window, app) = WindowRef::link(app);
        host::request_open(Box::new(app), config, Some(self.window.host().clone()));
        window
    }
}

impl Platform for PlatformWindows {
    fn info(&self) -> PlatformInfo {
        self.window.info()
    }

    fn asset_loader(&self) -> AssetLoader {
        self.assets.clone()
    }

    fn default_shortcut(&self) -> DefaultShortcut {
        DefaultShortcut::standard()
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        self.window.host().waker(app::wake)
    }

    #[cfg(feature = "accessibility")]
    fn accessibility(&mut self) -> Option<&mut dyn rfgui::platform::Accessibility> {
        Some(&mut self.accessibility)
    }

    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut *self.clipboard
    }

    fn set_cursor(&mut self, cursor: Cursor) {
        self.window.set_cursor(cursor);
    }

    fn request_redraw(&mut self) {
        self.window.host().request_redraw();
    }

    fn apply_ime(&mut self, command: ImeCommand) {
        match command {
            ImeCommand::Enable => self.window.set_ime_allowed(true),
            ImeCommand::Disable => self.window.set_ime_allowed(false),
            ImeCommand::SetCursorRect(x, y, width, height) => {
                self.window.set_ime_caret(x, y, width, height);
            }
            _ => {}
        }
    }

    fn apply_window(&mut self, command: WindowCommand) {
        self.window.apply(command);
    }

    fn open_window(&mut self, app: Box<dyn App>, config: AppConfig) {
        host::request_open(app, config.into(), Some(self.window.host().clone()));
    }

    fn start_drag(&mut self, drag: PendingDrag) -> bool {
        app::request_modal(Modal::Drag(self.window.clone(), drag));
        true
    }

    fn show_context_menu(&mut self, menu: &ContextMenuRequest) -> bool {
        app::request_modal(Modal::Menu(self.window.clone(), menu.clone()));
        true
    }

    fn show_file_dialog(&mut self, dialog: FileDialog, reply: FileDialogReply) {
        crate::file_dialog::show(self.window.surface(), dialog, reply);
    }

    fn open(&mut self, target: OpenTarget) {
        if !super::open::open(&target) {
            eprintln!("[warn] Windows could not open {target:?}");
        }
    }
}
