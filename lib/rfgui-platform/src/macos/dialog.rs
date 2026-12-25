//! Open and save panels, shown as a sheet of the window that asks.
use block2::RcBlock;
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel, NSWindow};
use objc2_foundation::{NSArray, NSString, NSURL};
use rfgui::platform::{FileDialog, FileDialogKind, FileDialogReply, FileHandle};
use std::cell::Cell;

pub(super) fn show(window: &NSWindow, dialog: FileDialog, reply: FileDialogReply) {
    let panel = panel(window, &dialog);
    let (answered, reply) = (panel.clone(), Cell::new(Some(reply)));
    let done = RcBlock::new(move |response: NSModalResponse| {
        let Some(reply) = reply.take() else { return };
        let chosen = match answered.downcast_ref::<NSOpenPanel>() {
            _ if response != NSModalResponseOK => Vec::new(),
            Some(open) => open.URLs().to_vec(),
            None => answered.URL().into_iter().collect(),
        };
        let paths = chosen.iter().filter_map(|url| url.to_file_path());
        reply.send(paths.map(FileHandle::from).collect());
    });
    panel.beginSheetModalForWindow_completionHandler(window, &done);
}

pub(super) fn panel(window: &NSWindow, dialog: &FileDialog) -> Retained<NSSavePanel> {
    let mtm = window.mtm();
    let open = |files: bool, many: bool| {
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(files);
        panel.setCanChooseDirectories(!files);
        panel.setAllowsMultipleSelection(many);
        Retained::into_super(panel)
    };
    let panel = match &dialog.kind {
        FileDialogKind::Open { many } => open(true, *many),
        FileDialogKind::Folder => open(false, false),
        FileDialogKind::Save { name } => {
            let panel = NSSavePanel::savePanel(mtm);
            panel.setNameFieldStringValue(&NSString::from_str(name));
            panel
        }
        _ => open(true, false),
    };
    panel.setCanCreateDirectories(true);
    if let Some(title) = &dialog.title {
        // A sheet has no title bar.
        panel.setMessage(Some(&NSString::from_str(title)));
    }
    if let Some(directory) = &dialog.directory {
        let path = NSString::from_str(&directory.to_string_lossy());
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath_isDirectory(&path, true)));
    }
    // The panel has no list to pick one filter from.
    let extensions: Vec<_> = (dialog.filters.iter())
        .flat_map(|filter| &filter.extensions)
        .map(|extension| NSString::from_str(extension))
        .collect();
    if !extensions.is_empty() {
        // Its replacement wants types, which an extension may not have.
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&extensions)));
    }
    panel
}
