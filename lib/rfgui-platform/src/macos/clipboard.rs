//! What goes on a pasteboard and comes off it, for the clipboard and for drags.
#[cfg(feature = "image-codecs")]
use objc2::AnyThread;
use objc2::ClassType;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
#[cfg(feature = "image-codecs")]
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSPasteboardTypePNG, NSPasteboardTypeTIFF,
};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardType, NSPasteboardTypeFileURL,
    NSPasteboardTypeHTML, NSPasteboardTypeString, NSPasteboardTypeURL,
    NSPasteboardURLReadingFileURLsOnlyKey, NSPasteboardWriting,
};
#[cfg(feature = "image-codecs")]
use objc2_foundation::NSData;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};
use rfgui::platform::{Clipboard, FileHandle, ImageData};
use rfgui::ui::{DragPayload, PayloadKind, PayloadOffer};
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
            #[cfg(feature = "image-codecs")]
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
            // What only this app knows, or this host does not know yet.
            _ => false,
        };
    }
    if used {
        writers.push(ProtocolObject::from_retained(item));
    }
    writers
}

/// What a pasteboard can have that makes one of these.
fn types(kind: PayloadKind) -> Vec<&'static NSPasteboardType> {
    // SAFETY: AppKit has them for as long as the app runs.
    unsafe {
        match kind {
            PayloadKind::Files => vec![NSPasteboardTypeFileURL],
            PayloadKind::Html => vec![NSPasteboardTypeHTML],
            PayloadKind::Text => vec![NSPasteboardTypeString, NSPasteboardTypeURL],
            #[cfg(feature = "image-codecs")]
            PayloadKind::Image => vec![NSPasteboardTypePNG, NSPasteboardTypeTIFF],
            _ => Vec::new(),
        }
    }
}

/// All that a view takes.
pub(super) fn all_types() -> Retained<NSArray<NSPasteboardType>> {
    let kinds = [
        PayloadKind::Files,
        PayloadKind::Html,
        PayloadKind::Text,
        PayloadKind::Image,
    ];
    NSArray::from_slice(&kinds.map(types).concat())
}

fn has(pasteboard: &NSPasteboard, kind: PayloadKind) -> bool {
    let available = |types: &[_]| {
        let types = NSArray::from_slice(types);
        pasteboard.availableTypeFromArray(&types).is_some()
    };
    match kind {
        // To the system the address of a file is a link too.
        PayloadKind::Text if has(pasteboard, PayloadKind::Files) => {
            available(&[unsafe { NSPasteboardTypeString }])
        }
        _ => available(&types(kind)),
    }
}

/// A link without words of its own reads as its address.
fn text(pasteboard: &NSPasteboard) -> Option<String> {
    if !has(pasteboard, PayloadKind::Text) {
        return None;
    }
    let mut types = types(PayloadKind::Text).into_iter();
    types.find_map(|kind| Some(pasteboard.stringForType(kind)?.to_string()))
}

fn html(pasteboard: &NSPasteboard) -> Option<String> {
    let html = pasteboard.stringForType(unsafe { NSPasteboardTypeHTML })?;
    let html = html.to_string();
    Some(html.strip_prefix(HTML_START).unwrap_or(&html).to_owned())
}

fn files(pasteboard: &NSPasteboard) -> Vec<FileHandle> {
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
        .map(|path| PathBuf::from(path.to_string()).into())
        .collect()
}

#[cfg(not(feature = "image-codecs"))]
fn image(_: &NSPasteboard) -> Option<ImageData> {
    None
}

#[cfg(feature = "image-codecs")]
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

/// Dragged here from another app.
pub(super) struct Dragged(pub(super) Retained<NSPasteboard>);

impl PayloadOffer for Dragged {
    fn has(&self, kind: PayloadKind) -> bool {
        // A file can come with the picture of its icon.
        let is_icon = kind == PayloadKind::Image && has(&self.0, PayloadKind::Files);
        !is_icon && has(&self.0, kind)
    }

    fn read(&self, kind: PayloadKind) -> Option<DragPayload> {
        match kind {
            PayloadKind::Files => {
                let files = files(&self.0);
                (!files.is_empty()).then_some(DragPayload::Files(files))
            }
            PayloadKind::Html => html(&self.0).map(DragPayload::Html),
            PayloadKind::Text => text(&self.0).map(DragPayload::Text),
            PayloadKind::Image => image(&self.0).map(DragPayload::Image),
            _ => None,
        }
    }
}

pub(crate) fn general() -> Box<dyn Clipboard> {
    Box::new(PasteboardClipboard::general())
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
        text(&self.0)
    }

    fn set(&mut self, text: &str) {
        self.write(&[DragPayload::Text(text.to_owned())]);
    }

    fn read(&mut self) -> Vec<DragPayload> {
        let mut items = Vec::new();
        let files = files(&self.0);
        let has_files = !files.is_empty();
        if has_files {
            items.push(DragPayload::Files(files));
        }
        items.extend(html(&self.0).map(DragPayload::Html));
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
