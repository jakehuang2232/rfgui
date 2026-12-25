//! How the app runs as a whole, apart from its windows.
use crate::NativeConfig;
use rfgui::app::App;

/// The window that a click on the Dock icon opens.
pub type DockWindow = Box<dyn FnMut() -> (Box<dyn App>, NativeConfig)>;

/// The default lets each start of the app run on its own, until its last
/// window closes.
#[derive(Default)]
pub struct RunConfig {
    /// A name that no other app has, such as `com.example.notes`, to run once
    /// for each user. Starting the app again then hands the files and
    /// arguments to the one that runs, which gets
    /// [`App::on_launch`], and returns from the run function.
    pub single_instance: Option<String>,
    /// Keep running in the Dock after the last window closes. Only macOS has
    /// apps without windows. This gives the window for a click on the icon,
    /// or for a file opened with the app:
    ///
    /// ```ignore
    /// stay_in_dock: Some(Box::new(|| (Box::new(Notes::new()), config().into())))
    /// ```
    pub stay_in_dock: Option<DockWindow>,
}
