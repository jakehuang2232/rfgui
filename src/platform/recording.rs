//! Lets tests see what a viewport asked of its platform.
use super::*;

/// Take what was recorded out of the fields, which only grow otherwise.
#[derive(Default)]
pub struct RecordingPlatform {
    pub info: PlatformInfo,
    pub shortcut: Option<DefaultShortcut>,
    pub assets: AssetLoader,
    pub clipboard: NullClipboard,
    /// Leaves the keys for copy, cut and paste to the host.
    pub clipboard_events: bool,
    pub cursors: Vec<Cursor>,
    pub redraws: usize,
    pub ime: Vec<ImeCommand>,
    pub window: Vec<WindowCommand>,
    pub opened: Vec<OpenTarget>,
    pub windows: Vec<NewWindow>,
    pub drags: Vec<PendingDrag>,
    /// Take on the drags that leave the window.
    pub carries_drags: bool,
    pub file_dialogs: Vec<(FileDialog, FileDialogReply)>,
    /// The context menus it was asked to show.
    pub context_menus: Vec<ContextMenuRequest>,
    /// Take them on, and open them with the press.
    pub native_context_menus: bool,
    /// Each menu bar it was told to show.
    pub menu_bars: Vec<Menu>,
    /// What assistive technology asks for before the next frame.
    pub accessibility_requests: Vec<AccessibilityRequest>,
    /// The tree after the last frame. Stays `None` without a listener.
    pub semantics: Option<SemanticTree>,
    /// Whether assistive technology listens.
    pub accessibility_active: bool,
    /// Runs for each call of the waker.
    pub on_wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Platform for RecordingPlatform {
    fn info(&self) -> PlatformInfo {
        self.info.clone()
    }
    fn default_shortcut(&self) -> DefaultShortcut {
        self.shortcut.clone().unwrap_or_default()
    }
    fn asset_loader(&self) -> AssetLoader {
        self.assets.clone()
    }
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        self.on_wake.clone().unwrap_or_else(|| Arc::new(|| {}))
    }
    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut self.clipboard
    }
    fn set_cursor(&mut self, cursor: Cursor) {
        self.cursors.push(cursor);
    }
    fn request_redraw(&mut self) {
        self.redraws += 1;
    }
    fn apply_ime(&mut self, command: ImeCommand) {
        self.ime.push(command);
    }
    fn apply_window(&mut self, command: WindowCommand) {
        self.window.push(command);
    }
    fn open(&mut self, target: OpenTarget) {
        self.opened.push(target);
    }
    fn open_window(&mut self, app: Box<dyn App>, config: AppConfig) {
        self.windows.push(NewWindow { app, config });
    }
    fn start_drag(&mut self, drag: PendingDrag) -> bool {
        self.drags.push(drag);
        self.carries_drags
    }
    fn show_file_dialog(&mut self, dialog: FileDialog, reply: FileDialogReply) {
        self.file_dialogs.push((dialog, reply));
    }
    fn show_context_menu(&mut self, menu: &ContextMenuRequest) -> bool {
        self.context_menus.push(menu.clone());
        self.native_context_menus
    }
    fn context_menu_on_press(&self) -> bool {
        self.native_context_menus
    }
    fn set_menu_bar(&mut self, menu: &Menu, _keys: &DefaultShortcut) {
        self.menu_bars.push(menu.clone());
    }
    fn accessibility(&mut self) -> Option<&mut dyn Accessibility> {
        Some(self)
    }
    fn sends_clipboard_events(&self) -> bool {
        self.clipboard_events
    }
}

impl Accessibility for RecordingPlatform {
    fn take_requests(&mut self) -> Vec<AccessibilityRequest> {
        std::mem::take(&mut self.accessibility_requests)
    }
    fn is_active(&self) -> bool {
        self.accessibility_active
    }
    fn update(&mut self, tree: SemanticTree) {
        self.semantics = Some(tree);
    }
}
