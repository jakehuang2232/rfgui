//! What only a macOS window can be told before it opens.
use rfgui::app::AppConfig;

/// A window on macOS. Any [`AppConfig`] converts into one with the defaults.
#[derive(Debug, Clone, Default)]
pub struct WindowConfigMacOS {
    /// What windows have on every system.
    pub app: AppConfig,
    /// Draw no background behind the title.
    pub titlebar_transparent: bool,
    pub title_hidden: bool,
    /// Let the content take the whole window, up to its top edge. Only the
    /// buttons are above it, so draw a title bar that sends
    /// [`WindowCommand::StartMove`](rfgui::platform::WindowCommand::StartMove).
    pub content_under_titlebar: bool,
    pub traffic_lights: TrafficLights,
    /// Blur what is behind the window. It shows wherever the content is
    /// transparent, so set a transparent [`AppConfig::clear_color`] as well.
    pub vibrancy: Option<Vibrancy>,
    /// A palette: it floats above the other windows, leaves the app behind it
    /// active, and hides along with its app.
    pub panel: bool,
    /// Windows with the same name become tabs of one window.
    pub tabs: Option<String>,
    /// The native drop shadow. `None` shows it unless the window is
    /// transparent.
    pub shadow: Option<bool>,
    /// Mark the close button, as for a document with unsaved changes. See
    /// [`PlatformMacOS::set_document_edited`](super::PlatformMacOS::set_document_edited)
    /// for later changes.
    pub document_edited: bool,
}

impl From<AppConfig> for WindowConfigMacOS {
    fn from(app: AppConfig) -> Self {
        Self {
            app,
            ..Self::default()
        }
    }
}

/// The buttons that close, minimize and zoom a window.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum TrafficLights {
    #[default]
    Shown,
    Hidden,
    /// Distance of the first button from the left and top edge, in logical
    /// pixels.
    At(f32, f32),
}

/// What a blurred background is for, which decides how it looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vibrancy {
    Titlebar,
    Header,
    Sidebar,
    Menu,
    Popover,
    Sheet,
    Hud,
    /// The background of a whole window.
    Window,
    /// Behind the content, such as a table or a document.
    Content,
    /// What shows below the pages of a document.
    UnderWindow,
}
