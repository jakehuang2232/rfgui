//! Window configuration shared by every native host.
use rfgui::app::WheelConfig;
use rfgui::style::Color;

/// How a host opens one window.
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub title: String,
    /// Content size in logical pixels.
    pub initial_size: (u32, u32),
    pub scale_factor: Option<f32>,
    /// Request a transparent window surface. macOS also drops the native
    /// shadow, which would otherwise outline the transparent area.
    pub transparent: bool,
    /// Initial viewport clear color. `None` keeps the viewport's default.
    pub clear_color: Option<Color>,
    /// Mouse wheel and trackpad normalization.
    pub wheel: WheelConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            title: String::from("rfgui"),
            initial_size: (1280, 800),
            scale_factor: None,
            transparent: false,
            clear_color: None,
            wheel: WheelConfig::default(),
        }
    }
}
