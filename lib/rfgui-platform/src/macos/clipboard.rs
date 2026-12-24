use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;
use rfgui::platform::Clipboard;

/// Plain text on a system pasteboard.
pub(super) struct PasteboardClipboard(objc2::rc::Retained<NSPasteboard>);

impl PasteboardClipboard {
    pub(super) fn general() -> Self {
        Self(NSPasteboard::generalPasteboard())
    }
}

impl Clipboard for PasteboardClipboard {
    fn get(&mut self) -> Option<String> {
        let text = self.0.stringForType(unsafe { NSPasteboardTypeString })?;
        Some(text.to_string())
    }

    fn set(&mut self, text: &str) {
        self.0.clearContents();
        self.0
            .setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
    }
}
