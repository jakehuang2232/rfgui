//! Open and save dialogs, on a thread of their own since they wait.
use rfgui::platform::{FileDialog, FileDialogReply};
use std::sync::Arc;
use winit::window::Window;

#[cfg(feature = "file-dialogs")]
pub(super) fn show(window: &Arc<Window>, dialog: FileDialog, reply: FileDialogReply) {
    use rfgui::platform::FileDialogKind;
    let mut native = rfd::FileDialog::new().set_parent(window);
    if let Some(title) = dialog.title {
        native = native.set_title(title);
    }
    if let Some(directory) = dialog.directory {
        native = native.set_directory(directory);
    }
    for filter in dialog.filters {
        native = native.add_filter(filter.name, &filter.extensions);
    }
    // The dialog belongs to the window, so it must not outlive it.
    let (window, reply) = (window.clone(), reply.into_path_sender());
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
pub(super) fn show(_: &Arc<Window>, _: FileDialog, reply: FileDialogReply) {
    eprintln!("[warn] file dialogs need the `file-dialogs` feature of rfgui-platform");
    reply.send(Vec::new());
}
