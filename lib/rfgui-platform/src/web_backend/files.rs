//! Files dropped on the canvas. The page gets their content, not their path.
use rfgui::platform::FileHandle;
use std::io;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::DataTransfer;

pub(crate) fn has_files(data: &DataTransfer) -> bool {
    data.types().includes(&"Files".into(), 0)
}

/// Before the drop a browser only tells how many there are.
pub(crate) fn hovered(data: &DataTransfer) -> Vec<FileHandle> {
    let unknown = || {
        FileHandle::new("", |sender| {
            sender.send(Err(io::Error::other("the file is not dropped yet")));
        })
    };
    (0..data.items().length()).map(|_| unknown()).collect()
}

pub(crate) fn dropped(data: &DataTransfer) -> Vec<FileHandle> {
    let Some(files) = data.files() else {
        return Vec::new();
    };
    (0..files.length())
        .filter_map(|index| files.get(index))
        .map(|file| {
            FileHandle::new(file.name(), move |sender| {
                let content = JsFuture::from(file.array_buffer());
                spawn_local(async move {
                    sender.send(match content.await {
                        Ok(buffer) => Ok(js_sys::Uint8Array::new(&buffer).to_vec()),
                        Err(error) => Err(io::Error::other(format!("{error:?}"))),
                    });
                });
            })
        })
        .collect()
}
