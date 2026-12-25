//! A file the user handed to the app.
use super::assets::spawn_loader;
use crate::ui::{UiSender, ui_channel};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

type Bytes = io::Result<Vec<u8>>;

/// A file the user dropped on the app. A browser tells its name and content,
/// but not where it is.
#[derive(Clone)]
pub struct FileHandle {
    name: Rc<str>,
    source: Source,
}

#[derive(Clone)]
enum Source {
    Path(Rc<Path>),
    Host(Rc<dyn Fn(UiSender<Bytes>)>),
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

    /// The last part of the path. Empty while a browser does not tell it yet,
    /// before the drop.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// `None` in a browser.
    pub fn path(&self) -> Option<&Path> {
        match &self.source {
            Source::Path(path) => Some(path),
            Source::Host(_) => None,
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
