use objc2::rc::Retained;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSString, NSURL};
use rfgui::platform::OpenTarget;
use std::path::Path;

/// Hand something to the app the user chose for it. `false` if that failed.
pub(crate) fn open(target: &OpenTarget) -> bool {
    let workspace = NSWorkspace::sharedWorkspace();
    match target {
        OpenTarget::Url(url) => {
            let url = NSURL::URLWithString(&NSString::from_str(url));
            url.is_some_and(|url| workspace.openURL(&url))
        }
        OpenTarget::File(path) => workspace.openURL(&file_url(path)),
        OpenTarget::Reveal(path) => {
            if !path.exists() {
                return false;
            }
            // This tells nothing about success.
            workspace
                .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[file_url(path)]));
            true
        }
        _ => false,
    }
}

fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}
