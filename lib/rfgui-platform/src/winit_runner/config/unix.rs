//! What only Linux and BSD have.
use rfgui::app::AppConfig;
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::platform::x11::{WindowAttributesExtX11, WindowType};
use winit::window::{Window, WindowAttributes};

/// A window on Linux or BSD. Any [`AppConfig`] converts into one with the
/// defaults.
#[derive(Debug, Clone, Default)]
pub struct WindowConfigUnix {
    /// What windows have on every system.
    pub app: AppConfig,
    /// The name of the app's desktop file without its extension. The desktop
    /// finds the icon by it and groups the windows. This is the class on X11.
    pub app_id: Option<String>,
    /// What the window manager should treat the window as. X11 only.
    pub window_type: Option<X11WindowType>,
}

impl From<AppConfig> for WindowConfigUnix {
    fn from(app: AppConfig) -> Self {
        Self {
            app,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum X11WindowType {
    Dialog,
    Utility,
    Toolbar,
    Menu,
    Splash,
    Notification,
    Dock,
}

pub(super) fn extend(
    mut attributes: WindowAttributes,
    config: &WindowConfigUnix,
    _owner: Option<&Window>,
) -> WindowAttributes {
    if let Some(id) = &config.app_id {
        // X11 reads the same field.
        attributes = WindowAttributesExtWayland::with_name(attributes, id, id);
    }
    if let Some(kind) = config.window_type {
        attributes = attributes.with_x11_window_type(vec![match kind {
            X11WindowType::Dialog => WindowType::Dialog,
            X11WindowType::Utility => WindowType::Utility,
            X11WindowType::Toolbar => WindowType::Toolbar,
            X11WindowType::Menu => WindowType::Menu,
            X11WindowType::Splash => WindowType::Splash,
            X11WindowType::Notification => WindowType::Notification,
            X11WindowType::Dock => WindowType::Dock,
        }]);
    }
    attributes
}
