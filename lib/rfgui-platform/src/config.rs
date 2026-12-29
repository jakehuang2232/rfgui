//! How the app runs as a whole, apart from its windows.
use crate::NativeConfig;
use rfgui::app::App;
use rfgui::platform::AssetLoader;
use rfgui::view::GpuMemory;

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
    /// Where the images and SVGs of every window come from. The default starts
    /// relative paths at the working directory, which is not the app's folder
    /// when the user opens an installed app. Give the folder that the package
    /// puts them in, here for an app bundle on macOS:
    ///
    /// ```ignore
    /// let program = std::env::current_exe()?;
    /// let contents = program.parent().and_then(Path::parent).unwrap();
    /// // ...
    /// assets: AssetLoader::in_folder(contents.join("Resources")),
    /// ```
    pub assets: AssetLoader,
    /// How much memory of the GPU each window sets aside.
    /// [`GpuMemory::Low`] suits a small tool, or an app that stays open in the
    /// background. It makes a difference with DX12 and Vulkan, so on Windows
    /// and Linux.
    pub gpu_memory: GpuMemory,
    /// Keep running in the Dock after the last window closes. Only macOS has
    /// apps without windows. This gives the window for a click on the icon,
    /// or for a file opened with the app:
    ///
    /// ```ignore
    /// stay_in_dock: Some(Box::new(|| (Box::new(Notes::new()), config().into())))
    /// ```
    pub stay_in_dock: Option<DockWindow>,
    /// Called once at the very end: every window has closed, and its app got
    /// [`App::on_shutdown`]. Quitting on macOS ends the process without
    /// returning from the run function, so this is the place for what comes
    /// last on every system, such as installing an update.
    ///
    /// No window is left to show progress or to ask, and the user may be
    /// logging out, so keep it short. After
    /// [`Restart`](rfgui::platform::WindowCommand::Restart) the app starts
    /// again once this returns.
    pub on_exit: Option<Box<dyn FnOnce()>>,
}
