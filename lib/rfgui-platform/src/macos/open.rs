use objc2::rc::Retained;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSString, NSURL};
use rfgui::platform::OpenTarget;
use std::path::Path;

/// Hand something to the app the user chose for it.
pub(super) fn open(target: &OpenTarget) {
    let workspace = NSWorkspace::sharedWorkspace();
    let opened = match target {
        OpenTarget::Url(url) => {
            let url = NSURL::URLWithString(&NSString::from_str(url));
            url.is_some_and(|url| workspace.openURL(&url))
        }
        OpenTarget::File(path) => workspace.openURL(&file_url(path)),
        // This tells nothing about success.
        OpenTarget::Reveal(path) => {
            workspace
                .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[file_url(path)]));
            true
        }
        _ => false,
    };
    if !opened {
        eprintln!("[warn] macOS could not open {target:?}");
    }
}

fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}
