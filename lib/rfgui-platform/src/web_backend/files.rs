//! Files dropped on the canvas or chosen by the user. The page gets their
//! content, not their path.
use rfgui::platform::{FileDialog, FileDialogKind, FileDialogReply, FileHandle};
use std::io;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, DataTransfer, Document, FileList, HtmlAnchorElement, HtmlInputElement, Url};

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
    handles(data.files())
}

fn handles(files: Option<FileList>) -> Vec<FileHandle> {
    let Some(files) = files else {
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

/// Browsers show the dialog shortly after a click or key press only.
pub(super) fn show_dialog(document: &Document, dialog: FileDialog, reply: FileDialogReply) {
    match dialog.kind {
        FileDialogKind::Open { many } => {
            if let Err(error) = ask(document, &dialog, many, reply) {
                web_sys::console::warn_2(&"could not ask for a file".into(), &error);
            }
        }
        FileDialogKind::Save { name } => {
            let (document, file) = (document.clone(), name.clone());
            let write = move |content: Vec<u8>| {
                let done = download(&document, &file, &content);
                done.map_err(|error| io::Error::other(format!("{error:?}")))
            };
            reply.send(vec![FileHandle::new_file(name, write)]);
        }
        _ => reply.send(Vec::new()),
    }
}

fn ask(
    document: &Document,
    dialog: &FileDialog,
    many: bool,
    reply: FileDialogReply,
) -> Result<(), JsValue> {
    let input: HtmlInputElement = document.create_element("input")?.unchecked_into();
    input.set_type("file");
    input.set_multiple(many);
    let extensions = dialog.filters.iter().flat_map(|filter| &filter.extensions);
    let accept: Vec<_> = extensions.map(|end| format!(".{end}")).collect();
    input.set_accept(&accept.join(","));
    // It holds the input, which is not in the page, until the answer.
    let answered = Closure::once_into_js({
        let input = input.clone();
        move || reply.send(handles(input.files()))
    });
    let answered = answered.unchecked_ref();
    input.add_event_listener_with_callback("change", answered)?;
    input.add_event_listener_with_callback("cancel", answered)?;
    input.click();
    Ok(())
}

fn download(document: &Document, name: &str, content: &[u8]) -> Result<(), JsValue> {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(content));
    let url = Url::create_object_url_with_blob(&Blob::new_with_u8_array_sequence(&parts)?)?;
    let link: HtmlAnchorElement = document.create_element("a")?.unchecked_into();
    link.set_href(&url);
    link.set_download(name);
    link.click();
    // The download has started by then.
    let release = Closure::once_into_js(move || {
        let _ = Url::revoke_object_url(&url);
    });
    if let Some(window) = document.default_view() {
        window.set_timeout_with_callback_and_timeout_and_arguments_0(
            release.unchecked_ref(),
            60_000,
        )?;
    }
    Ok(())
}
