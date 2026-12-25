//! What goes on a pasteboard and comes off it, for the clipboard and for drags.
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, ClassType};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardItem, NSPasteboardTypeHTML,
    NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF,
    NSPasteboardURLReadingFileURLsOnlyKey, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSNumber, NSString, NSURL};
use rfgui::platform::{Clipboard, FileHandle, ImageData};
use rfgui::ui::DragPayload;
use std::path::PathBuf;

/// Tells other apps how to read the bytes. Chrome puts the same there.
const HTML_START: &str = "<meta charset='utf-8'>";

pub(super) type Writer = Retained<ProtocolObject<dyn NSPasteboardWriting>>;

/// One for each file, and one for the other forms together.
pub(super) fn writers(items: &[DragPayload]) -> Vec<Writer> {
    let mut writers = Vec::new();
    let item = NSPasteboardItem::new();
    let mut used = false;
    for payload in items {
        used |= match payload {
            DragPayload::Text(text) => {
                item.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
            }
            DragPayload::Html(html) => {
                let html = NSString::from_str(&format!("{HTML_START}{html}"));
                item.setString_forType(&html, unsafe { NSPasteboardTypeHTML })
            }
            DragPayload::Image(image) => {
                let png = NSData::with_bytes(&image.to_png());
                item.setData_forType(&png, unsafe { NSPasteboardTypePNG })
            }
            DragPayload::Files(files) => {
                let urls = (files.iter())
                    .filter_map(|file| NSURL::from_file_path(file.path()?))
                    .map(|url| ProtocolObject::from_retained(url));
                writers.extend(urls);
                false
            }
            DragPayload::Custom { .. } => false,
        };
    }
    if used {
        writers.push(ProtocolObject::from_retained(item));
    }
    writers
}

pub(super) fn files(pasteboard: &NSPasteboard) -> Vec<PathBuf> {
    let only_files = NSDictionary::<NSString, AnyObject>::from_slices(
        &[unsafe { NSPasteboardURLReadingFileURLsOnlyKey }],
        &[&*NSNumber::new_bool(true)],
    );
    let classes = NSArray::from_slice(&[NSURL::class()]);
    let objects = unsafe { pasteboard.readObjectsForClasses_options(&classes, Some(&only_files)) };
    objects
        .iter()
        .flat_map(|objects| objects.iter())
        .filter_map(|object| object.downcast::<NSURL>().ok()?.path())
        .map(|path| PathBuf::from(path.to_string()))
        .collect()
}

fn image(pasteboard: &NSPasteboard) -> Option<ImageData> {
    if let Some(png) = pasteboard.dataForType(unsafe { NSPasteboardTypePNG }) {
        return ImageData::decode(&png.to_vec());
    }
    let tiff = pasteboard.dataForType(unsafe { NSPasteboardTypeTIFF })?;
    let bitmap = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &tiff)?;
    let no_options = NSDictionary::new();
    // SAFETY: there is no property that could have the wrong type.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &no_options)
    };
    ImageData::decode(&png?.to_vec())
}

pub(super) struct PasteboardClipboard(Retained<NSPasteboard>);

impl PasteboardClipboard {
    pub(super) fn general() -> Self {
        Self::new(NSPasteboard::generalPasteboard())
    }

    pub(super) fn new(pasteboard: Retained<NSPasteboard>) -> Self {
        Self(pasteboard)
    }
}

impl Clipboard for PasteboardClipboard {
    fn get(&mut self) -> Option<String> {
        let text = self.0.stringForType(unsafe { NSPasteboardTypeString })?;
        Some(text.to_string())
    }

    fn set(&mut self, text: &str) {
        self.write(&[DragPayload::Text(text.to_owned())]);
    }

    fn read(&mut self) -> Vec<DragPayload> {
        let mut items = Vec::new();
        let files = files(&self.0);
        let has_files = !files.is_empty();
        if has_files {
            let files = files.into_iter().map(FileHandle::from);
            items.push(DragPayload::Files(files.collect()));
        }
        if let Some(html) = self.0.stringForType(unsafe { NSPasteboardTypeHTML }) {
            let html = html.to_string();
            let html = html.strip_prefix(HTML_START).unwrap_or(&html);
            items.push(DragPayload::Html(html.to_owned()));
        }
        // A file comes with the picture of its icon.
        match self.get() {
            Some(text) => items.push(DragPayload::Text(text)),
            None if has_files => {}
            None => items.extend(image(&self.0).map(DragPayload::Image)),
        }
        items
    }

    fn write(&mut self, items: &[DragPayload]) {
        let writers = writers(items);
        if !writers.is_empty() {
            self.0.clearContents();
            self.0.writeObjects(&NSArray::from_retained_slice(&writers));
        }
    }
}
