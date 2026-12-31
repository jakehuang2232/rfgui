//! What an app says about a window before it opens.
use super::{ColorConfig, WheelConfig, WindowMode};
use crate::platform::FileHandle;
use crate::style::Color;
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

/// How a host opens one window. Sizes and positions are in logical pixels.
///
/// A host may ignore what its system does not know. Settings of a single
/// system are in the config type of its platform, which contains this one.
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub title: String,
    /// Content size.
    pub initial_size: (u32, u32),
    /// Smallest and largest content size the user can choose.
    pub min_size: Option<(u32, u32)>,
    pub max_size: Option<(u32, u32)>,
    /// Top-left corner, measured from that of the main screen, as
    /// [`Screen::frame`](crate::platform::Screen::frame) is. `None` leaves it
    /// to the system, which is the only way on Wayland.
    pub position: Option<(i32, i32)>,
    /// Whether the user can change the size.
    pub resizable: bool,
    /// Whether the system draws a title bar and a border. Without them, draw a
    /// title bar that sends [`WindowCommand::StartMove`]. The edges still
    /// change the size of a `resizable` window.
    ///
    /// [`WindowCommand::StartMove`]: crate::platform::WindowCommand::StartMove
    pub decorations: bool,
    /// Stay above the windows of other apps.
    pub always_on_top: bool,
    /// How the window opens.
    pub mode: WindowMode,
    /// Shown in the title bar and the task bar. macOS has no such icon.
    pub icon: Option<WindowIcon>,
    /// How the window relates to the one that opens it. A window that the app
    /// starts with has none to belong to.
    pub relation: WindowRelation,
    pub scale_factor: Option<f32>,
    /// Request a transparent window surface. macOS also drops the native
    /// shadow, which would otherwise outline the transparent area.
    pub transparent: bool,
    /// Initial viewport clear color. `None` keeps the viewport's default.
    pub clear_color: Option<Color>,
    /// How colors reach the screen.
    pub colors: ColorConfig,
    /// Mouse wheel and trackpad normalization.
    pub wheel: WheelConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            title: String::from("rfgui"),
            initial_size: (1280, 800),
            min_size: None,
            max_size: None,
            position: None,
            resizable: true,
            decorations: true,
            always_on_top: false,
            mode: WindowMode::Normal,
            icon: None,
            relation: WindowRelation::Independent,
            scale_factor: None,
            transparent: false,
            clear_color: None,
            colors: ColorConfig::default(),
            wheel: WheelConfig::default(),
        }
    }
}

/// What a window is to the one that opened it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowRelation {
    #[default]
    Independent,
    /// Stays above its owner, and is minimized and closed with it: a palette
    /// or a search window. On macOS it also moves along. Linux and BSD only
    /// close it.
    Attached,
    /// The same, and its owner takes no input until it closes: settings or a
    /// question.
    Dialog,
}

/// A picture of a window. Clones share the pixels.
#[derive(Clone, PartialEq, Eq)]
pub struct WindowIcon {
    rgba: Arc<[u8]>,
    width: u32,
    height: u32,
}

impl WindowIcon {
    /// Rows from the top, 4 bytes for each pixel, with straight alpha. `None`
    /// when the number of bytes does not fit the size.
    pub fn from_rgba(rgba: impl Into<Arc<[u8]>>, width: u32, height: u32) -> Option<Self> {
        let rgba = rgba.into();
        let bytes = u64::from(width) * u64::from(height) * 4;
        (bytes > 0 && rgba.len() as u64 == bytes).then_some(Self {
            rgba,
            width,
            height,
        })
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

impl fmt::Debug for WindowIcon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WindowIcon({}x{})", self.width, self.height)
    }
}

/// What the user started the app with, or handed to it while it runs.
#[derive(Debug, Clone, Default)]
pub struct Launch {
    /// The command line without the name of the program. macOS also puts the
    /// URLs here that the user opened with this app.
    pub args: Vec<OsString>,
    /// Where relative paths in `args` start.
    pub working_dir: PathBuf,
    /// Files opened with this app, which includes each argument that names one
    /// that exists.
    pub files: Vec<FileHandle>,
}
