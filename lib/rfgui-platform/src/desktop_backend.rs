//! The clipboard of native (non-wasm) hosts.

#![cfg(not(target_arch = "wasm32"))]

#[cfg(feature = "image-codecs")]
use rfgui::platform::ImageData;
use rfgui::platform::{Clipboard, FileHandle};
use rfgui::ui::DragPayload;

/// Clipboard backed by `arboard`. Construction is fallible because the
/// system clipboard may be unavailable on headless CI machines; callers
/// should fall back to `NullClipboard` in that case.
///
/// It holds text, with or without HTML, or else files, or else one picture.
pub struct ArboardClipboard {
    inner: arboard::Clipboard,
}

impl ArboardClipboard {
    pub fn new() -> Option<Self> {
        arboard::Clipboard::new().ok().map(|inner| Self { inner })
    }
}

impl ArboardClipboard {
    #[cfg(feature = "image-codecs")]
    fn image(&mut self) -> Option<ImageData> {
        let image = self.inner.get_image().ok()?;
        let size = (image.width.try_into().ok()?, image.height.try_into().ok()?);
        ImageData::new(size.0, size.1, image.bytes.into_owned())
    }

    fn write_other(&mut self, items: &[DragPayload]) -> Result<(), arboard::Error> {
        for item in items {
            match item {
                DragPayload::Files(files) => {
                    let paths: Vec<_> = files.iter().filter_map(FileHandle::path).collect();
                    if !paths.is_empty() {
                        return self.inner.set().file_list(&paths);
                    }
                }
                #[cfg(feature = "image-codecs")]
                DragPayload::Image(image) => {
                    return self.inner.set_image(arboard::ImageData {
                        width: image.width() as usize,
                        height: image.height() as usize,
                        bytes: image.pixels().into(),
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl Clipboard for ArboardClipboard {
    fn get(&mut self) -> Option<String> {
        self.inner.get_text().ok()
    }
    fn set(&mut self, text: &str) {
        let _ = self.inner.set_text(text.to_string());
    }

    fn read(&mut self) -> Vec<DragPayload> {
        let mut items = Vec::new();
        let files = self.inner.get().file_list().unwrap_or_default();
        let has_files = !files.is_empty();
        if has_files {
            let files = files.into_iter().map(FileHandle::from);
            items.push(DragPayload::Files(files.collect()));
        }
        if let Ok(html) = self.inner.get().html() {
            items.push(DragPayload::Html(html));
        }
        match self.get() {
            Some(text) => items.push(DragPayload::Text(text)),
            // Files can come with the picture of an icon.
            None if has_files => {}
            #[cfg(feature = "image-codecs")]
            None => items.extend(self.image().map(DragPayload::Image)),
            #[cfg(not(feature = "image-codecs"))]
            None => {}
        }
        items
    }

    fn write(&mut self, items: &[DragPayload]) {
        let text = items.iter().find_map(|item| match item {
            DragPayload::Text(text) => Some(text),
            _ => None,
        });
        let html = items.iter().find_map(|item| match item {
            DragPayload::Html(html) => Some(html),
            _ => None,
        });
        let _ = match (html, text) {
            (Some(html), text) => self.inner.set_html(html, text),
            (None, Some(text)) => self.inner.set_text(text),
            (None, None) => self.write_other(items),
        };
    }
}

#[cfg(test)]
mod tests;
