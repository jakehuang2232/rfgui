//! The clipboard of a window on Windows, Linux and BSD.
use rfgui::platform::{Clipboard, NullClipboard};

/// Falls back to memory where the system has none, as on headless machines.
pub(crate) fn open() -> Box<dyn Clipboard> {
    #[cfg(feature = "desktop-clipboard")]
    if let Some(host) = crate::desktop_backend::ArboardClipboard::new() {
        return Box::new(host);
    }
    Box::new(NullClipboard::default())
}
