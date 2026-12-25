//! Browser adapters for a canvas host.
mod canvas;
pub(crate) mod files;
mod resources;
mod semantics;
mod settings;

pub use canvas::WebCanvasSurfaceTarget;
pub use resources::{browser_asset_loader, load_browser_fonts, load_web_font_from_url};
use rfgui::app::{App, AppConfig};
use rfgui::platform::{
    Accessibility, AssetLoader, Clipboard, FileDialog, FileDialogReply, ImeCommand, NullClipboard,
    OpenTarget, Platform, PlatformInfo, WindowCommand,
};
use rfgui::style::Cursor;
use rfgui::ui::DefaultShortcut;
use std::sync::Arc;
use web_sys::HtmlCanvasElement;
use winit::{platform::web::WindowExtWebSys, window::Window};

/// Return the CSS `cursor` property value for a given `Cursor`. Keeps the
/// mapping in one place so backends, docs, and tests agree.
pub fn cursor_to_css_name(cursor: Cursor) -> &'static str {
    match cursor {
        Cursor::Default => "default",
        Cursor::ContextMenu => "context-menu",
        Cursor::Help => "help",
        Cursor::Pointer => "pointer",
        Cursor::Progress => "progress",
        Cursor::Wait => "wait",
        Cursor::Cell => "cell",
        Cursor::Crosshair => "crosshair",
        Cursor::Text => "text",
        Cursor::VerticalText => "vertical-text",
        Cursor::Alias => "alias",
        Cursor::Copy => "copy",
        Cursor::Move => "move",
        Cursor::NoDrop => "no-drop",
        Cursor::NotAllowed => "not-allowed",
        Cursor::Grab => "grab",
        Cursor::Grabbing => "grabbing",
        Cursor::EResize => "e-resize",
        Cursor::NResize => "n-resize",
        Cursor::NeResize => "ne-resize",
        Cursor::NwResize => "nw-resize",
        Cursor::SResize => "s-resize",
        Cursor::SeResize => "se-resize",
        Cursor::SwResize => "sw-resize",
        Cursor::WResize => "w-resize",
        Cursor::EwResize => "ew-resize",
        Cursor::NsResize => "ns-resize",
        Cursor::NeswResize => "nesw-resize",
        Cursor::NwseResize => "nwse-resize",
        Cursor::ColResize => "col-resize",
        Cursor::RowResize => "row-resize",
        Cursor::AllScroll => "all-scroll",
        Cursor::ZoomIn => "zoom-in",
        Cursor::ZoomOut => "zoom-out",
        Cursor::DndAsk => "alias",
        Cursor::AllResize => "move",
    }
}

/// What a canvas does for its viewport.
pub struct PlatformWeb {
    window: Arc<Window>,
    canvas: Option<HtmlCanvasElement>,
    clipboard: WebClipboard,
    semantics: Option<semantics::Mirror>,
    settings: settings::Settings,
}

/// The browser only lends its clipboard to the handler of a copy, cut or paste
/// event. Outside of those, text stays in the page.
#[derive(Default)]
struct WebClipboard {
    text: NullClipboard,
    written: Option<String>,
}

impl Clipboard for WebClipboard {
    fn get(&mut self) -> Option<String> {
        self.text.get()
    }

    fn set(&mut self, text: &str) {
        self.text.set(text);
        self.written = Some(text.to_owned());
    }
}

/// The canvas that an app draws on. Any [`AppConfig`] converts into one with
/// the defaults. Of the shared settings only the title, transparency, colors
/// and the wheel mean something in a page.
#[derive(Debug, Clone)]
pub struct WindowConfigWeb {
    pub app: AppConfig,
    /// The `id` of the canvas element. The app adds one to the page if there
    /// is none.
    pub canvas: String,
    /// Whether the browser leaves keys, the wheel and the context menu to the
    /// app while the canvas has them.
    pub prevent_default: bool,
}

impl Default for WindowConfigWeb {
    fn default() -> Self {
        AppConfig::default().into()
    }
}

impl From<AppConfig> for WindowConfigWeb {
    fn from(app: AppConfig) -> Self {
        Self {
            app,
            canvas: String::from("app-canvas"),
            prevent_default: true,
        }
    }
}

impl PlatformWeb {
    /// A canvas with `data-rfgui-semantics` also gets an accessibility tree in
    /// the page.
    pub fn new(window: Arc<Window>) -> Self {
        let canvas = window.canvas();
        let semantics = (canvas.as_ref())
            .filter(|canvas| canvas.has_attribute("data-rfgui-semantics"))
            .map(|canvas| {
                semantics::Mirror::new(canvas, window.clone())
                    .expect("install accessibility mirror")
            });
        Self {
            canvas,
            semantics,
            settings: settings::Settings::new(window.clone()),
            window,
            clipboard: WebClipboard::default(),
        }
    }

    /// The text written since the last call, for the DOM event that asked.
    pub fn take_written(&mut self) -> Option<String> {
        self.clipboard.written.take()
    }
}

impl Platform for PlatformWeb {
    fn info(&self) -> PlatformInfo {
        self.settings.info()
    }

    fn default_shortcut(&self) -> DefaultShortcut {
        crate::winit_keyboard::default_shortcut()
    }

    fn asset_loader(&self) -> AssetLoader {
        browser_asset_loader()
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let window = Arc::downgrade(&self.window);
        Arc::new(move || {
            if let Some(window) = window.upgrade() {
                window.request_redraw();
            }
        })
    }

    fn accessibility(&mut self) -> Option<&mut dyn Accessibility> {
        self.semantics
            .as_mut()
            .map(|mirror| mirror as &mut dyn Accessibility)
    }

    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut self.clipboard
    }

    fn set_cursor(&mut self, cursor: Cursor) {
        if let Some(canvas) = &self.canvas {
            let _ = canvas
                .style()
                .set_property("cursor", cursor_to_css_name(cursor));
        }
    }

    fn request_redraw(&mut self) {
        self.window.request_redraw();
    }

    fn apply_ime(&mut self, command: ImeCommand) {
        crate::winit_ime::apply(&self.window, &command);
    }

    /// A page has no window of its own to change.
    fn apply_window(&mut self, _: WindowCommand) {}

    /// Browsers allow this shortly after a click or key press.
    fn open_window(&mut self, _app: Box<dyn App>, config: AppConfig) {
        let title = config.title;
        web_sys::console::warn_1(&format!("a page cannot open the window {title:?}").into());
    }

    fn show_file_dialog(&mut self, dialog: FileDialog, reply: FileDialogReply) {
        match web_sys::window().and_then(|window| window.document()) {
            Some(document) => files::show_dialog(&document, dialog, reply),
            None => reply.send(Vec::new()),
        }
    }

    fn open(&mut self, target: OpenTarget) {
        let OpenTarget::Url(url) = &target else {
            web_sys::console::warn_1(&format!("a page cannot open {target:?}").into());
            return;
        };
        let scheme = url.split(':').next().unwrap_or_default();
        let is_page = ["http", "https"]
            .iter()
            .any(|page| scheme.eq_ignore_ascii_case(page));
        // Anything else, such as mail, starts another app and leaves the page.
        let place = if is_page { "_blank" } else { "_self" };
        if let Some(window) = web_sys::window() {
            let _ = window.open_with_url_and_target_and_features(url, place, "noopener");
        }
    }

    fn sends_clipboard_events(&self) -> bool {
        self.canvas.is_some()
    }
}
