//! Open and save dialogs, on a thread of their own since they wait.
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use rfgui::platform::{FileDialog, FileDialogReply};

/// `window` lives until the dialog is closed, because that belongs to it.
#[cfg(feature = "file-dialogs")]
pub(crate) fn show(
    window: impl HasWindowHandle + HasDisplayHandle + Send + 'static,
    dialog: FileDialog,
    reply: FileDialogReply,
) {
    use rfgui::platform::FileDialogKind;
    let mut native = rfd::FileDialog::new().set_parent(&window);
    if let Some(title) = dialog.title {
        native = native.set_title(title);
    }
    if let Some(directory) = dialog.directory {
        native = native.set_directory(directory);
    }
    for filter in dialog.filters {
        native = native.add_filter(filter.name, &filter.extensions);
    }
    let reply = reply.into_path_sender();
    let worker = std::thread::Builder::new().spawn(move || {
        let one = |path: Option<_>| path.into_iter().collect();
        reply.send(match dialog.kind {
            FileDialogKind::Open { many: true } => native.pick_files().unwrap_or_default(),
            FileDialogKind::Folder => one(native.pick_folder()),
            FileDialogKind::Save { name } => one(native.set_file_name(name).save_file()),
            _ => one(native.pick_file()),
        });
        drop(window);
    });
    if let Err(error) = worker {
        eprintln!("[warn] could not show a file dialog: {error}");
    }
}

#[cfg(not(feature = "file-dialogs"))]
pub(crate) fn show(
    _: impl HasWindowHandle + HasDisplayHandle + Send + 'static,
    _: FileDialog,
    reply: FileDialogReply,
) {
    eprintln!("[warn] file dialogs need the `file-dialogs` feature of rfgui-platform");
    reply.send(Vec::new());
}
