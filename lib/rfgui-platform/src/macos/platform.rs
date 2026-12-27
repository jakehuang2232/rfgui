//! What a viewport can ask of macOS.
#[cfg(feature = "accessibility")]
use super::accessibility::NativeAdapter;
use super::clipboard::PasteboardClipboard;
use super::config::WindowConfigMacOS;
use super::cursor;
use super::dialog;
use super::host;
use super::menu;
use super::window::MacWindow;
use objc2_core_foundation::CFRunLoop;
use rfgui::app::{App, AppConfig, WindowRef};
use rfgui::platform::{
    AssetLoader, Clipboard, ContextMenuRequest, FileDialog, FileDialogReply, ImeCommand,
    OpenTarget, PendingDrag, Platform, PlatformInfo, WindowCommand,
};
use rfgui::style::Cursor;
use rfgui::ui::{DefaultShortcut, Menu};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// The macOS side of one window. Methods outside the engine's platform
/// interface are features that only macOS has.
pub struct PlatformMacOS {
    // Drop the adapter before the view it extends.
    #[cfg(feature = "accessibility")]
    accessibility: NativeAdapter,
    window: Rc<MacWindow>,
    clipboard: PasteboardClipboard,
    assets: AssetLoader,
}

impl PlatformMacOS {
    pub(super) fn new(window: Rc<MacWindow>, assets: AssetLoader) -> Self {
        Self {
            #[cfg(feature = "accessibility")]
            accessibility: NativeAdapter::new(window.view(), waker(&window)),
            window,
            clipboard: PasteboardClipboard::general(),
            assets,
        }
    }

    #[cfg(feature = "accessibility")]
    pub(super) fn focus_changed(&mut self, focused: bool) {
        self.accessibility.focus_changed(focused);
    }

    /// Open a window with the settings that only macOS has, as
    /// [`open_window`](rfgui::view::ViewportControl::open_window) does with
    /// the shared ones.
    pub fn open_window(&mut self, app: impl App + 'static, config: WindowConfigMacOS) -> WindowRef {
        let (window, app) = WindowRef::link(app);
        host::request_open(Box::new(app), config, Some(self.window.clone()));
        window
    }

    /// Mark the close button, as for a document with unsaved changes.
    pub fn set_document_edited(&mut self, edited: bool) {
        self.window.native().setDocumentEdited(edited);
    }

    /// Show or hide the native drop shadow. A transparent window usually
    /// hides it, because it follows the outline of the drawn pixels.
    pub fn set_window_shadow(&mut self, visible: bool) {
        self.window.set_shadow(visible);
    }
}

fn waker(window: &MacWindow) -> Arc<dyn Fn() + Send + Sync> {
    let redraw = window.queue().redraw_flag();
    Arc::new(move || {
        redraw.store(true, Ordering::Release);
        // Even a hidden window, which keeps the request, has timers to run.
        if let Some(main) = CFRunLoop::main() {
            main.wake_up();
        }
    })
}

impl Platform for PlatformMacOS {
    fn info(&self) -> PlatformInfo {
        self.window.view().info()
    }

    fn asset_loader(&self) -> AssetLoader {
        self.assets.clone()
    }

    fn default_shortcut(&self) -> DefaultShortcut {
        DefaultShortcut::apple()
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        waker(&self.window)
    }

    #[cfg(feature = "accessibility")]
    fn accessibility(&mut self) -> Option<&mut dyn rfgui::platform::Accessibility> {
        Some(&mut self.accessibility)
    }

    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut self.clipboard
    }

    fn set_cursor(&mut self, cursor: Cursor) {
        self.window.view().set_cursor(cursor::native(cursor));
    }

    fn request_redraw(&mut self) {
        self.window.queue().request_redraw();
    }

    fn apply_ime(&mut self, command: ImeCommand) {
        let view = self.window.view();
        match command {
            ImeCommand::Enable => view.set_ime_allowed(true),
            ImeCommand::Disable => view.set_ime_allowed(false),
            ImeCommand::SetCursorRect(x, y, width, height) => {
                view.set_ime_caret(x, y, width, height)
            }
            _ => {}
        }
    }

    fn apply_window(&mut self, command: WindowCommand) {
        self.window.apply(command);
    }

    fn open_window(&mut self, app: Box<dyn App>, config: AppConfig) {
        host::request_open(app, config.into(), Some(self.window.clone()));
    }

    fn start_drag(&mut self, drag: PendingDrag) -> bool {
        self.window.view().start_drag(&drag)
    }

    fn set_menu_bar(&mut self, menu: &Menu, keys: &DefaultShortcut) {
        menu::set(self.window.view(), menu, keys);
    }

    fn show_context_menu(&mut self, menu: &ContextMenuRequest) -> bool {
        self.window.view().show_context_menu(menu.clone());
        true
    }

    fn context_menu_on_press(&self) -> bool {
        true
    }

    fn show_file_dialog(&mut self, dialog: FileDialog, reply: FileDialogReply) {
        dialog::show(self.window.native(), dialog, reply);
    }

    fn open(&mut self, target: OpenTarget) {
        super::open::open(&target);
    }
}
