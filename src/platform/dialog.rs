//! Lets the user choose files, folders and places to save.
use super::FileHandle;
use crate::ui::{UiSender, ui_channel};
use std::cell::RefCell;
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;

/// What the user gets to choose. Show it with
/// [`EventViewport::show_file_dialog`](crate::ui::EventViewport::show_file_dialog)
/// or [`ViewportControl::show_file_dialog`](crate::view::ViewportControl::show_file_dialog).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileDialog {
    pub kind: FileDialogKind,
    pub title: Option<String>,
    /// The user picks one of them where the system lets them, or else sees
    /// the files of all.
    pub filters: Vec<FileFilter>,
    /// Where the dialog starts. The system knows better without it: most
    /// remember the last folder.
    pub directory: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileDialogKind {
    /// One file, or any number.
    Open { many: bool },
    /// A browser has none and answers with nothing.
    Folder,
    /// A place for a new file. A browser does not ask: it answers with the
    /// name at once and downloads what is written to it.
    Save { name: String },
}

/// Files of one kind, by the ends of their names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    /// Without the dot.
    pub extensions: Vec<String>,
}

impl FileDialog {
    fn new(kind: FileDialogKind) -> Self {
        Self {
            kind,
            title: None,
            filters: Vec::new(),
            directory: None,
        }
    }

    pub fn open() -> Self {
        Self::new(FileDialogKind::Open { many: false })
    }

    pub fn open_many() -> Self {
        Self::new(FileDialogKind::Open { many: true })
    }

    pub fn folder() -> Self {
        Self::new(FileDialogKind::Folder)
    }

    /// `name` is what the user finds in the dialog. Write to the answer with
    /// [`FileHandle::write`].
    pub fn save(name: impl Into<String>) -> Self {
        Self::new(FileDialogKind::Save { name: name.into() })
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Offer files that end in one of `extensions`, given without the dot.
    /// The first filter is the one to start with. A user can get around it, so
    /// check the content.
    pub fn filter<E: Into<String>>(
        mut self,
        name: impl Into<String>,
        extensions: impl IntoIterator<Item = E>,
    ) -> Self {
        self.filters.push(FileFilter {
            name: name.into(),
            extensions: extensions.into_iter().map(Into::into).collect(),
        });
        self
    }

    pub fn directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.directory = Some(directory.into());
        self
    }
}

type Done = Box<dyn FnOnce(Vec<FileHandle>)>;

/// A dialog to show, and what to do with the answer.
pub struct FileDialogRequest {
    pub(crate) dialog: FileDialog,
    pub(crate) done: Done,
}

impl FileDialogRequest {
    pub(crate) fn new(dialog: FileDialog, done: impl FnOnce(Vec<FileHandle>) + 'static) -> Self {
        let done = Box::new(done);
        Self { dialog, done }
    }
}

impl fmt::Debug for FileDialogRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("FileDialogRequest")
            .field(&self.dialog)
            .finish()
    }
}

/// Takes the answer of the user back to the app. Without one, as when it is
/// dropped, the app never hears of the dialog again.
pub struct FileDialogReply {
    /// Handles cannot leave the UI thread, so they wait here.
    handles: Rc<RefCell<Vec<FileHandle>>>,
    sender: UiSender<Answer>,
}

enum Answer {
    Handles,
    Paths(Vec<PathBuf>),
}

impl FileDialogReply {
    /// Needs an active viewport.
    pub(crate) fn new(done: Done) -> Self {
        let handles = Rc::<RefCell<Vec<FileHandle>>>::default();
        let waiting = handles.clone();
        let mut done = Some(done);
        let sender = ui_channel(move |answer| {
            let files = match answer {
                Answer::Handles => waiting.take(),
                Answer::Paths(paths) => paths.into_iter().map(FileHandle::from).collect(),
            };
            if let Some(done) = done.take() {
                done(files);
            }
        });
        Self { handles, sender }
    }

    /// The files the user chose, or none if they cancelled. The app gets them
    /// with the next frame, or sooner.
    pub fn send(self, files: Vec<FileHandle>) {
        self.handles.replace(files);
        self.sender.send(Answer::Handles);
    }

    /// For an answer from another thread.
    pub fn into_path_sender(self) -> FilePathSender {
        FilePathSender(self.sender)
    }
}

impl fmt::Debug for FileDialogReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileDialogReply")
    }
}

/// A [`FileDialogReply`] that can leave the UI thread.
pub struct FilePathSender(UiSender<Answer>);

impl FilePathSender {
    pub fn send(self, paths: Vec<PathBuf>) {
        self.0.send(Answer::Paths(paths));
    }
}
