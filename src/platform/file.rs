//! A file the user handed to the app, or let it write.
use super::assets::spawn_loader;
use crate::ui::{UiSender, ui_channel};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

type Bytes = io::Result<Vec<u8>>;

/// A file the user dropped on the app or chose in a dialog. A browser tells its
/// name and content, but not where it is.
#[derive(Clone)]
pub struct FileHandle {
    name: Rc<str>,
    source: Source,
}

#[derive(Clone)]
enum Source {
    Path(Rc<Path>),
    Host(Rc<dyn Fn(UiSender<Bytes>)>),
    /// A new file without a path, which takes content but has none.
    New(Rc<dyn Fn(Vec<u8>) -> io::Result<()>>),
}

impl FileHandle {
    /// For a host whose files have no path. `read` has to send the content, or
    /// the error, once.
    pub fn new(name: impl Into<String>, read: impl Fn(UiSender<Bytes>) + 'static) -> Self {
        Self {
            name: name.into().into(),
            source: Source::Host(Rc::new(read)),
        }
    }

    /// For a host that lets the user save, but without a path. `write` gets the
    /// whole content.
    pub fn new_file(
        name: impl Into<String>,
        write: impl Fn(Vec<u8>) -> io::Result<()> + 'static,
    ) -> Self {
        Self {
            name: name.into().into(),
            source: Source::New(Rc::new(write)),
        }
    }

    /// The last part of the path. Empty while a browser does not tell it yet,
    /// before the drop.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// `None` in a browser.
    pub fn path(&self) -> Option<&Path> {
        match &self.source {
            Source::Path(path) => Some(path),
            Source::Host(_) | Source::New(_) => None,
        }
    }

    /// Reads the whole file without holding up the UI. `done` runs on the UI
    /// thread, unless the viewport is gone by then.
    pub fn read(&self, done: impl FnOnce(io::Result<Vec<u8>>) + 'static) {
        let mut done = Some(done);
        let sender = ui_channel(move |bytes| {
            if let Some(done) = done.take() {
                done(bytes);
            }
        });
        match &self.source {
            Source::Host(read) => read(sender),
            Source::Path(path) => {
                let path = path.to_path_buf();
                spawn_loader(move || sender.send(std::fs::read(path)));
            }
            Source::New(_) => sender.send(Err(io::ErrorKind::NotFound.into())),
        }
    }

    /// Replaces the content of the file, or creates it, without holding up the
    /// UI. `done` runs on the UI thread, unless the viewport is gone by then.
    ///
    /// A browser downloads the content as a new file, and only lets the user
    /// do so for what [`FileDialog::save`](super::FileDialog::save) gave.
    pub fn write(&self, content: Vec<u8>, done: impl FnOnce(io::Result<()>) + 'static) {
        let mut done = Some(done);
        let sender = ui_channel(move |result| {
            if let Some(done) = done.take() {
                done(result);
            }
        });
        match &self.source {
            Source::New(write) => sender.send(write(content)),
            Source::Path(path) => {
                let path = path.to_path_buf();
                spawn_loader(move || sender.send(std::fs::write(path, content)));
            }
            Source::Host(_) => sender.send(Err(io::ErrorKind::PermissionDenied.into())),
        }
    }
}

impl From<PathBuf> for FileHandle {
    fn from(path: PathBuf) -> Self {
        let name = path.file_name().unwrap_or(path.as_os_str());
        Self {
            name: name.to_string_lossy().into(),
            source: Source::Path(path.into()),
        }
    }
}

impl fmt::Debug for FileHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileHandle")
            .field("name", &self.name)
            .field("path", &self.path())
            .finish()
    }
}
