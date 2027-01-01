//! Browser adapters for a canvas host.
mod canvas;
pub(crate) mod clipboard;
pub(crate) mod drop;
pub(crate) mod files;
mod resources;
mod screen_request;
mod semantics;
mod settings;
pub(crate) mod text_field;

pub use canvas::WebCanvasSurfaceTarget;
pub use resources::{browser_asset_loader, load_browser_fonts, load_web_font_from_url};
use rfgui::app::{App, AppConfig};
use rfgui::platform::{
    Accessibility, AssetLoader, Clipboard, FileDialog, FileDialogReply, ImeCommand, OpenTarget,
    Platform, PlatformInfo, Screen, WindowCommand,
};
use rfgui::style::Cursor;
use rfgui::ui::{DefaultShortcut, DragPayload};
pub(crate) use screen_request::ScreenRequest;
pub(crate) use settings::{info, languages};
use std::rc::Rc;
use std::sync::Arc;
use web_sys::HtmlCanvasElement;
use winit::platform::web::WindowExtWebSys;
use winit::window::{Fullscreen, Window};

/// Return the CSS `cursor` property value for a given `Cursor`. Keeps the
/// mapping in one place so backends, docs, and tests agree.
pub fn cursor_to_css_name(cursor: Cursor) -> &'static str {
    match cursor {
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
        _ => "default",
    }
}

/// Browsers do not tell.
pub(crate) fn screen_under_pointer() -> Option<Screen> {
    None
}

pub(crate) fn clipboard() -> Box<dyn Clipboard> {
    Box::new(clipboard::WebClipboard::default())
}

/// A page only opens URLs. Browsers do not tell whether they allowed it.
pub(crate) fn open(target: &OpenTarget) -> bool {
    let OpenTarget::Url(url) = target else {
        return false;
    };
    let scheme = url.split(':').next().unwrap_or_default();
    let is_page = ["http", "https"]
        .iter()
        .any(|page| scheme.eq_ignore_ascii_case(page));
    // Anything else, such as mail, starts another app and leaves the page.
    let place = if is_page { "_blank" } else { "_self" };
    web_sys::window().is_some_and(|window| {
        let opened = window.open_with_url_and_target_and_features(url, place, "noopener");
        opened.is_ok()
    })
}

/// What a canvas does for its viewport.
pub struct PlatformWeb {
    window: Arc<Window>,
    canvas: Option<HtmlCanvasElement>,
    clipboard: clipboard::WebClipboard,
    semantics: Option<semantics::Mirror>,
    settings: settings::Settings,
    /// Without it, a page has no input methods and no on-screen keyboard.
    text_field: Option<Rc<text_field::TextField>>,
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
            clipboard: Default::default(),
            text_field: None,
        }
    }

    pub(crate) fn set_text_field(&mut self, field: Rc<text_field::TextField>) {
        if let Some(mirror) = &mut self.semantics {
            mirror.follow(field.element());
        }
        self.text_field = Some(field);
    }

    /// Keep what is written from here on for the DOM event that asks for it.
    pub(crate) fn lend_clipboard(&mut self) {
        self.clipboard.lend();
    }

    pub(crate) fn take_back_clipboard(&mut self) -> Vec<DragPayload> {
        self.clipboard.take_back()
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
        if let Some(field) = &self.text_field {
            field.apply(command);
        }
    }

    /// A page has no window of its own. Browsers allow full screen shortly
    /// after a click or key press.
    fn apply_window(&mut self, command: WindowCommand) {
        match command {
            WindowCommand::SetFullscreen(enable) => {
                let fullscreen = enable.then_some(Fullscreen::Borderless(None));
                self.window.set_fullscreen(fullscreen);
            }
            WindowCommand::SetTitle(title) => {
                if let Some(document) = web_sys::window().and_then(|window| window.document()) {
                    document.set_title(&title);
                }
            }
            _ => {}
        }
    }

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
        if !open(&target) {
            web_sys::console::warn_1(&format!("a page cannot open {target:?}").into());
        }
    }

    fn sends_clipboard_events(&self) -> bool {
        self.canvas.is_some()
    }
}
