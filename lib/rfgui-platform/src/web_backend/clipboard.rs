//! The clipboard of a page.
//!
//! The browser lends its own to the handler of a copy, cut or paste event.
//! Outside of those a page may only write to it, shortly after a click or key
//! press, and reads what it wrote last.
use super::files;
use js_sys::{Array, Object, Promise, Reflect, Uint8Array};
use rfgui::platform::{Clipboard, ImageData, NullClipboard};
use rfgui::ui::DragPayload;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, BlobPropertyBag, ClipboardItem, DataTransfer, File};

#[derive(Default)]
pub(super) struct WebClipboard {
    page: NullClipboard,
    /// What a DOM event that lent its clipboard gets back.
    lent: Option<Vec<DragPayload>>,
}

impl WebClipboard {
    pub(super) fn lend(&mut self) {
        self.lent = Some(Vec::new());
    }

    pub(super) fn take_back(&mut self) -> Vec<DragPayload> {
        self.lent.take().unwrap_or_default()
    }
}

impl Clipboard for WebClipboard {
    fn get(&mut self) -> Option<String> {
        self.page.get()
    }

    fn set(&mut self, text: &str) {
        self.write(&[DragPayload::Text(text.to_owned())]);
    }

    fn read(&mut self) -> Vec<DragPayload> {
        self.page.read()
    }

    fn write(&mut self, items: &[DragPayload]) {
        self.page.write(items);
        match &mut self.lent {
            Some(lent) => *lent = items.to_vec(),
            None => write_to_system(items),
        }
    }
}

/// Put what was written during a copy or cut event into it.
pub(crate) fn fill(data: &DataTransfer, items: &[DragPayload]) {
    for item in items {
        let _ = match item {
            DragPayload::Text(text) => data.set_data("text/plain", text),
            DragPayload::Html(html) => data.set_data("text/html", html),
            DragPayload::Image(_) => {
                // The event takes no pictures. This replaces what it wrote.
                write_to_system(items);
                return;
            }
            _ => Ok(()),
        };
    }
}

/// What a paste event brings, and a picture that still has to be read.
pub(crate) fn pasted(data: &DataTransfer) -> (Vec<DragPayload>, Option<File>) {
    let text = |kind| data.get_data(kind).ok().filter(|text| !text.is_empty());
    let mut items = Vec::new();
    items.extend(text("text/html").map(DragPayload::Html));
    let plain = text("text/plain");
    let has_text = plain.is_some();
    items.extend(plain.map(DragPayload::Text));
    // Browsers make a file of a copied picture, and give it this name.
    let first = data.files().and_then(|files| files.get(0));
    let picture = first
        // The app gets the file if this cannot read it.
        .filter(|_| cfg!(feature = "image-codecs"))
        .filter(|file| file.type_() == "image/png" && file.name() == "image.png");
    if picture.is_none() {
        let files = files::dropped(data);
        if !files.is_empty() {
            items.push(DragPayload::Files(files));
        }
    }
    (items, picture.filter(|_| !has_text))
}

#[cfg(not(feature = "image-codecs"))]
pub(crate) async fn read_picture(_: File) -> Option<ImageData> {
    None
}

#[cfg(feature = "image-codecs")]
pub(crate) async fn read_picture(file: File) -> Option<ImageData> {
    let content = JsFuture::from(file.array_buffer()).await.ok()?;
    ImageData::decode(&Uint8Array::new(&content).to_vec())
}

fn write_to_system(items: &[DragPayload]) {
    let warn = |error: JsValue| {
        web_sys::console::warn_2(&"the browser did not take what was copied".into(), &error);
    };
    match system_write(items) {
        Ok(Some(done)) => spawn_local(async move {
            if let Err(error) = JsFuture::from(done).await {
                warn(error);
            }
        }),
        Ok(None) => {}
        Err(error) => warn(error),
    }
}

fn system_write(items: &[DragPayload]) -> Result<Option<Promise>, JsValue> {
    let Some(clipboard) = web_sys::window().map(|window| window.navigator().clipboard()) else {
        return Ok(None);
    };
    if clipboard.is_undefined() {
        return Err("a page needs https for that".into());
    }
    if let [DragPayload::Text(text)] = items {
        return Ok(Some(clipboard.write_text(text)));
    }
    let forms = Object::new();
    for item in items {
        let (kind, content): (_, JsValue) = match item {
            DragPayload::Text(text) => ("text/plain", text.into()),
            DragPayload::Html(html) => ("text/html", html.into()),
            #[cfg(feature = "image-codecs")]
            DragPayload::Image(image) => ("image/png", Uint8Array::from(&*image.to_png()).into()),
            _ => continue,
        };
        let options = BlobPropertyBag::new();
        options.set_type(kind);
        let parts = Array::of1(&content);
        let blob = Blob::new_with_blob_sequence_and_options(&parts, &options)?;
        Reflect::set(&forms, &kind.into(), &Promise::resolve(&blob))?;
    }
    if Object::keys(&forms).length() == 0 {
        return Ok(None);
    }
    let item = ClipboardItem::new_with_record_from_str_to_blob_promise(&forms)?;
    let items: JsValue = Array::of1(&item).into();
    Ok(Some(clipboard.write(items.unchecked_ref())))
}
