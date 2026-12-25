//! What a winit window tells about itself, on the desktop and in a browser.
use rfgui::app::WindowMode;
use winit::window::Window;

/// winit has no event for this. Ask after a resize or a change of focus or
/// visibility.
pub(crate) fn mode(window: &Window) -> WindowMode {
    if window.is_minimized() == Some(true) {
        WindowMode::Minimized
    } else if window.fullscreen().is_some() {
        WindowMode::Fullscreen
    } else if window.is_maximized() {
        WindowMode::Maximized
    } else {
        WindowMode::Normal
    }
}
