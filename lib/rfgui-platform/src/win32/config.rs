//! What only Windows has.
use rfgui::app::{AppConfig, WindowIcon};
use rfgui::style::Color;

/// A window on Windows. Any [`AppConfig`] converts into one with the defaults.
///
/// Backdrops, corners and colors need Windows 11.
#[derive(Debug, Clone)]
pub struct WindowConfigWindows {
    /// What windows have on every system.
    pub app: AppConfig,
    /// The material behind the content. It shows wherever the content is
    /// transparent, so set [`AppConfig::transparent`] and a transparent
    /// [`AppConfig::clear_color`] as well.
    pub backdrop: Backdrop,
    pub corners: Corners,
    pub border_color: Option<Color>,
    pub titlebar_color: Option<Color>,
    pub title_color: Option<Color>,
    /// Shown in the task bar instead of [`AppConfig::icon`].
    pub taskbar_icon: Option<WindowIcon>,
    /// Leave the window out of the task bar.
    pub skip_taskbar: bool,
    /// Whether a window without [`AppConfig::decorations`] has a shadow.
    pub shadow: bool,
}

impl Default for WindowConfigWindows {
    fn default() -> Self {
        AppConfig::default().into()
    }
}

impl From<AppConfig> for WindowConfigWindows {
    fn from(app: AppConfig) -> Self {
        Self {
            shadow: !app.transparent,
            app,
            backdrop: Backdrop::Auto,
            corners: Corners::Auto,
            border_color: None,
            titlebar_color: None,
            title_color: None,
            taskbar_icon: None,
            skip_taskbar: false,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    /// Leave it to the system.
    #[default]
    Auto,
    None,
    /// Takes its color from the desktop, for the main window of an app.
    Mica,
    /// A stronger one, for windows with tabs in the title bar.
    MicaAlt,
    /// Blurs what is behind the window, for one that opens for a short time.
    Acrylic,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Corners {
    /// Leave it to the system.
    #[default]
    Auto,
    Square,
    Round,
    RoundSmall,
}
