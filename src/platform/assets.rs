//! Byte transport for path-backed images and SVG documents. Decoding, cache
//! ownership and reader notification stay in the engine.
use std::ffi::OsStr;
use std::path::Path;
#[cfg(all(feature = "filesystem-assets", not(target_arch = "wasm32")))]
use std::path::{Component, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

type Finish = Box<dyn FnOnce(Result<Vec<u8>, Arc<str>>) + Send>;
type Load = dyn Fn(&Path, AssetRequest);

/// A one-shot completion. Hosts can reply inline or move the request to
/// a worker or local future. Dropping it publishes a terminal error.
#[must_use]
pub struct AssetRequest(Option<Finish>);

impl AssetRequest {
    /// Publish the original encoded bytes.
    pub fn complete(mut self, bytes: Vec<u8>) {
        self.0.take().unwrap()(Ok(bytes));
    }

    /// Publish a transport error and wake the consumers.
    pub fn fail(mut self, message: impl Into<Arc<str>>) {
        self.0.take().unwrap()(Err(message.into()));
    }
}

impl Drop for AssetRequest {
    fn drop(&mut self) {
        if let Some(finish) = self.0.take() {
            finish(Err(Arc::from("asset request cancelled")));
        }
    }
}

/// A viewport's path resolver. Clones share a cache namespace. Independently
/// constructed loaders never share path-backed assets, even for identical paths.
/// The default reads native files only with the filesystem-assets feature, and
/// starts relative paths at the working directory.
/// Other hosts supply their own byte transport.
#[derive(Clone, Default)]
pub struct AssetLoader {
    namespace: u64,
    /// Where relative paths start, or the working directory.
    #[cfg(all(feature = "filesystem-assets", not(target_arch = "wasm32")))]
    folder: Option<Arc<Path>>,
    load: Option<Rc<Load>>,
}

/// Compare exact OS strings so distinct URL paths like a//b and a/b do not
/// alias. Registry entries retain neither the callback nor its owning window.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AssetPath {
    namespace: u64,
    name: Arc<OsStr>,
}

impl AssetPath {
    pub(crate) fn path(&self) -> &Path {
        Path::new(self.name.as_ref())
    }
}

impl AssetLoader {
    /// The callback runs on the requesting UI thread without a registry lock.
    /// A custom loader receives the original path without filesystem resolution.
    pub fn new(load: impl Fn(&Path, AssetRequest) + 'static) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let namespace = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("asset loader id exhausted");
        Self {
            namespace,
            #[cfg(all(feature = "filesystem-assets", not(target_arch = "wasm32")))]
            folder: None,
            load: Some(Rc::new(load)),
        }
    }

    /// Read files like the default loader, but look for relative paths in
    /// `folder` instead of the working directory. Absolute paths stay as they
    /// are. All loaders of files share what they have loaded.
    #[cfg(all(feature = "filesystem-assets", not(target_arch = "wasm32")))]
    pub fn in_folder(folder: impl AsRef<Path>) -> Self {
        Self {
            folder: Some(absolute_normalized_path(folder.as_ref()).into()),
            ..Self::default()
        }
    }

    pub(crate) fn key(&self, path: &Path) -> AssetPath {
        #[cfg(all(feature = "filesystem-assets", not(target_arch = "wasm32")))]
        let normalized;
        #[cfg(all(feature = "filesystem-assets", not(target_arch = "wasm32")))]
        let path = if self.load.is_none() {
            normalized = match &self.folder {
                Some(folder) => absolute_normalized_path(&folder.join(path)),
                None => absolute_normalized_path(path),
            };
            normalized.as_path()
        } else {
            path
        };
        AssetPath {
            namespace: self.namespace,
            name: path.as_os_str().into(),
        }
    }

    pub(crate) fn request(
        &self,
        key: AssetPath,
        finish: impl FnOnce(Result<Vec<u8>, Arc<str>>) + Send + 'static,
    ) {
        debug_assert_eq!(key.namespace, self.namespace);
        let request = AssetRequest(Some(Box::new(finish)));
        if let Some(load) = &self.load {
            load(key.path(), request);
            return;
        }
        #[cfg(any(not(feature = "filesystem-assets"), target_arch = "wasm32"))]
        request.fail("path-backed assets require a host AssetLoader");
        #[cfg(all(feature = "filesystem-assets", not(target_arch = "wasm32")))]
        spawn_loader(move || match std::fs::read(key.path()) {
            Ok(bytes) => request.complete(bytes),
            Err(error) => request.fail(format!("Failed to read {}: {error}", key.path().display())),
        });
    }
}

#[cfg(all(feature = "filesystem-assets", not(target_arch = "wasm32")))]
pub(crate) fn absolute_normalized_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = normalized.pop();
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    normalized
}

#[cfg(any(not(feature = "background-workers"), target_arch = "wasm32"))]
pub(crate) fn spawn_loader(load: impl FnOnce()) {
    load();
}

#[cfg(all(feature = "background-workers", not(target_arch = "wasm32")))]
pub(crate) fn spawn_loader<F: FnOnce() + Send + 'static>(load: F) {
    #[cfg(feature = "renderer-test-support")]
    let pause = NEXT_LOAD.take();
    // Keep the job on the caller until a worker exists. Small Linux hosts
    // may run out of thread slots or stack space under load.
    let (tx, rx) = std::sync::mpsc::sync_channel::<F>(1);
    let worker = std::thread::Builder::new().spawn(move || {
        let Ok(load) = rx.recv() else { return };
        #[cfg(feature = "renderer-test-support")]
        if let Some(receiver) = pause {
            let _ = receiver.recv();
        }
        load();
    });
    if worker.is_err() {
        load();
    } else if let Err(err) = tx.send(load) {
        (err.0)();
    }
}

#[cfg(all(
    feature = "renderer-test-support",
    feature = "background-workers",
    not(target_arch = "wasm32")
))]
thread_local! {
    static NEXT_LOAD: std::cell::Cell<Option<std::sync::mpsc::Receiver<()>>> = const { std::cell::Cell::new(None) };
}

/// Hold the next real image or SVG worker started on this thread until the
/// sender is dropped. This lets two consumers observe the same pending load.
#[cfg(all(
    feature = "renderer-test-support",
    feature = "background-workers",
    not(target_arch = "wasm32")
))]
#[doc(hidden)]
pub fn hold_next_resource_load_for_test() -> std::sync::mpsc::Sender<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    assert!(
        NEXT_LOAD.replace(Some(rx)).is_none(),
        "unused resource hold"
    );
    tx
}
