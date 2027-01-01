//! What an app can ask of the system without a window: before `run`, or in a
//! program that never opens one.
#[cfg(target_os = "macos")]
use crate::macos as native;
#[cfg(target_arch = "wasm32")]
use crate::web_backend as native;
#[cfg(windows)]
use crate::win32 as native;
#[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
use crate::winit_runner as native;
use rfgui::platform::{Clipboard, OpenTarget, PlatformInfo, Screen};
use std::marker::PhantomData;

/// What the user reads, the preferred one first, as BCP 47 tags such as
/// `zh-Hant-TW` or `en`. Empty if unknown.
///
/// The same as in [`info`], without reading the rest.
pub fn languages() -> Vec<String> {
    native::languages()
}

/// The settings of the system as they are now. Components get them from
/// [`use_platform`](rfgui::ui::use_platform), and follow changes that way.
///
/// The list of screens is empty on Linux and BSD, where it takes a window to
/// know them, and on macOS outside of the main thread. On Linux and BSD this
/// waits for the desktop to answer, a second at most. On Windows, the process
/// counts as aware of the scale of each screen afterwards, as it does with a
/// window.
pub fn info() -> PlatformInfo {
    native::info()
}

/// The screen that the pointer is on, such as the one where the user just
/// clicked a file. It is one of `screens` in [`info`], so its `frame` tells
/// where [`AppConfig::position`](crate::AppConfig::position) puts a window on
/// it.
///
/// The main screen if the pointer is on none. `None` where [`info`] has no
/// screens: in a browser, on Linux and BSD, and on macOS outside of the main
/// thread. On Windows, this changes the process as [`info`] does.
pub fn screen_under_pointer() -> Option<Screen> {
    native::screen_under_pointer()
}

/// Keep the screen on and the screen saver away while the user only watches,
/// as in a slide show, until the result is dropped. Each call counts for
/// itself: the screen stays on until all of them are dropped. It also ends with
/// the program, however that happens.
///
/// A component holds on to it for as long as it is there:
///
/// ```no_run
/// use rfgui::ui::{RsxNode, component, rsx, use_mount};
/// use rfgui::view::Text;
///
/// #[component]
/// fn SlideShow() -> RsxNode {
///     use_mount(|| {
///         let screen = rfgui_platform::keep_screen_on();
///         move || drop(screen)
///     });
///     rsx! { <Text>"..."</Text> }
/// }
/// ```
///
/// The user can still turn the screen off. A browser allows this only while the
/// page shows. On Linux and BSD it takes `gnome-session-inhibit` with GNOME and
/// `systemd-inhibit` elsewhere, and a desktop that listens to it. Nothing
/// happens where the system cannot do this.
pub fn keep_screen_on() -> KeepScreenOn {
    KeepScreenOn {
        _request: native::ScreenRequest::new(),
        _not_send: PhantomData,
    }
}

/// The screen stays on until this is dropped, see [`keep_screen_on`].
#[must_use = "the screen may turn off again once this is dropped"]
pub struct KeepScreenOn {
    _request: native::ScreenRequest,
    /// Some systems want it back on the same thread.
    _not_send: PhantomData<*const ()>,
}

/// The clipboard that all apps share. Where there is none, as on a machine
/// without a desktop, it only keeps what is written to it.
///
/// On Linux and BSD what a program has put there can be gone once the program
/// ends. That is up to the desktop. In a browser, it can be written to shortly
/// after a click or key press, and reads only what was written to it.
pub fn clipboard() -> Box<dyn Clipboard> {
    native::clipboard()
}

/// Open a URL, file or folder with the app the user chose for it, and tell
/// whether that worked, as far as the system says. Refuses a URL that may do
/// harm, see [`OpenTarget::Url`].
///
/// It returns once the system has taken over, so the program may end right
/// after. In a window, use
/// [`ViewportControl::open`](rfgui::view::ViewportControl::open), which does
/// not wait.
pub fn open(target: OpenTarget) -> bool {
    target.is_allowed() && native::open(&target)
}

#[cfg(test)]
mod tests;
