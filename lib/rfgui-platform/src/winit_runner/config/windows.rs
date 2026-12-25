//! What only Windows has.
use super::icon;
use rfgui::app::{AppConfig, WindowIcon};
use rfgui::style::{Color, ColorLike};
use winit::platform::windows::{
    BackdropType, Color as NativeColor, CornerPreference, WindowAttributesExtWindows,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowAttributes};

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

pub(super) fn extend(
    attributes: WindowAttributes,
    config: &WindowConfigWindows,
    owner: Option<&Window>,
) -> WindowAttributes {
    let color = |color: &Option<Color>| {
        color.as_ref().map(|color| {
            let [r, g, b, _] = color.to_rgba_u8();
            NativeColor::from_rgb(r, g, b)
        })
    };
    let mut attributes = attributes
        .with_system_backdrop(match config.backdrop {
            Backdrop::Auto => BackdropType::Auto,
            Backdrop::None => BackdropType::None,
            Backdrop::Mica => BackdropType::MainWindow,
            Backdrop::MicaAlt => BackdropType::TabbedWindow,
            Backdrop::Acrylic => BackdropType::TransientWindow,
        })
        .with_corner_preference(match config.corners {
            Corners::Auto => CornerPreference::Default,
            Corners::Square => CornerPreference::DoNotRound,
            Corners::Round => CornerPreference::Round,
            Corners::RoundSmall => CornerPreference::RoundSmall,
        })
        // `DropTarget` takes the place of winit's, which only knows files.
        .with_drag_and_drop(false)
        .with_skip_taskbar(config.skip_taskbar)
        .with_undecorated_shadow(config.shadow);
    // Setting `None` would replace the default with no color at all.
    if let Some(border) = color(&config.border_color) {
        attributes = attributes.with_border_color(Some(border));
    }
    if let Some(titlebar) = color(&config.titlebar_color) {
        attributes = attributes.with_title_background_color(Some(titlebar));
    }
    if let Some(title) = color(&config.title_color) {
        attributes = attributes.with_title_text_color(title);
    }
    if let Some(taskbar) = config.taskbar_icon.as_ref().and_then(icon) {
        attributes = attributes.with_taskbar_icon(Some(taskbar));
    }
    // The system then keeps the window above its owner, and hides and
    // destroys it along with it.
    if let Some(handle) = owner.and_then(|owner| owner.window_handle().ok())
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        attributes = attributes.with_owner_window(handle.hwnd.get() as _);
    }
    attributes
}
