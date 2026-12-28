//! Drags that leave the window for other apps.
use super::clipboard;
use super::view::RfguiView;
use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2_app_kit::{
    NSAttributedStringNSStringDrawing, NSColor, NSDragOperation, NSDraggingItem, NSEvent, NSFont,
    NSFontAttributeName, NSForegroundColorAttributeName, NSImage, NSWorkspace,
};
#[cfg(feature = "image-codecs")]
use objc2_foundation::NSData;
use objc2_foundation::{
    NSArray, NSAttributedString, NSDictionary, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use rfgui::platform::PendingDrag;
use rfgui::ui::{DragEffect, DragPayload};

/// Longest side of the picture under the pointer.
#[cfg(feature = "image-codecs")]
const PREVIEW: f64 = 128.;
const ICON: f64 = 32.;

/// Start it from the press that the drag began with. AppKit returns at once
/// and calls the view back later.
pub(super) fn begin(view: &RfguiView, press: &NSEvent, drag: &PendingDrag) -> bool {
    // AppKit keeps the distance from there to the pictures, wherever the
    // pointer is by now.
    let pointer = view.convertPoint_fromView(press.locationInWindow(), None);
    let writers = clipboard::writers(&drag.payload);
    let items: Vec<_> = (writers.iter().enumerate())
        .map(|(index, writer)| {
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            let object: &AnyObject = (**writer).as_ref();
            let image = match object.downcast_ref::<NSURL>() {
                Some(url) => url.path().map(|path| {
                    let icon = NSWorkspace::sharedWorkspace().iconForFile(&path);
                    icon.setSize(NSSize::new(ICON, ICON));
                    icon
                }),
                None => preview(&drag.payload),
            };
            let size = (image.as_ref()).map_or(NSSize::new(ICON, ICON), |image| image.size());
            // Below the pointer, which would hide it otherwise.
            let offset = 8. + 4. * index.min(8) as f64;
            let origin = NSPoint::new(pointer.x + offset, pointer.y + offset);
            // SAFETY: a picture is one of the types that it takes.
            unsafe {
                item.setDraggingFrame_contents(
                    NSRect::new(origin, size),
                    image.as_deref().map(|image| &***image),
                )
            };
            item
        })
        .collect();
    if items.is_empty() {
        return false;
    }
    let source = ProtocolObject::from_ref(view);
    view.beginDraggingSessionWithItems_event_source(
        &NSArray::from_retained_slice(&items),
        press,
        source,
    );
    true
}

fn preview(payload: &[DragPayload]) -> Option<Retained<NSImage>> {
    #[cfg(feature = "image-codecs")]
    if let Some(picture) = payload.iter().find_map(|item| match item {
        DragPayload::Image(image) => Some(image),
        _ => None,
    }) {
        let data = NSData::with_bytes(&picture.to_png());
        let image = NSImage::initWithData(NSImage::alloc(), &data)?;
        let (width, height) = (f64::from(picture.width()), f64::from(picture.height()));
        let scale = (PREVIEW / width.max(height)).min(1.);
        image.setSize(NSSize::new(width * scale, height * scale));
        return Some(image);
    }
    let text = payload.iter().find_map(|item| match item {
        DragPayload::Text(text) => Some(text),
        _ => None,
    })?;
    let line = text.lines().find(|line| !line.trim().is_empty())?.trim();
    let mut short: String = line.chars().take(40).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    Some(text_image(&short))
}

fn text_image(text: &str) -> Retained<NSImage> {
    let (font, color) = (NSFont::systemFontOfSize(13.), NSColor::labelColor());
    let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let look = NSDictionary::from_slices(&keys, &[&***font, &***color]);
    // SAFETY: both attributes have the type that goes with their key.
    let text = unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&look),
        )
    };
    let size = text.size();
    let draw = RcBlock::new(move |_: NSRect| {
        text.drawAtPoint(NSPoint::ZERO);
        Bool::YES
    });
    let size = NSSize::new(size.width.ceil(), size.height.ceil());
    NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw)
}

/// What may be done with it.
pub(super) fn operations(allowed: DragEffect) -> NSDragOperation {
    match allowed {
        DragEffect::None => NSDragOperation::None,
        DragEffect::Copy => NSDragOperation::Copy,
        DragEffect::Move => NSDragOperation::Move,
        DragEffect::Link => NSDragOperation::Link,
        DragEffect::All => NSDragOperation::Copy | NSDragOperation::Move | NSDragOperation::Link,
    }
}

/// What the view does with something dragged over it, among what its source
/// allows.
pub(super) fn operation(effect: Option<DragEffect>, allowed: NSDragOperation) -> NSDragOperation {
    let operation = match effect {
        None => NSDragOperation::None,
        Some(DragEffect::All) => NSDragOperation::Copy,
        Some(effect) => operations(effect),
    };
    if operation == NSDragOperation::Copy && !allowed.contains(operation) {
        return allowed & NSDragOperation::Generic;
    }
    allowed & operation
}

/// What a source allows. The system has applied the keys that the user holds.
pub(super) fn allowed_effect(allowed: NSDragOperation) -> DragEffect {
    let kinds = [
        (
            NSDragOperation::Copy | NSDragOperation::Generic,
            DragEffect::Copy,
        ),
        (NSDragOperation::Move, DragEffect::Move),
        (NSDragOperation::Link, DragEffect::Link),
    ];
    let mut kinds = (kinds.into_iter()).filter(|(operation, _)| allowed.intersects(*operation));
    match (kinds.next(), kinds.next()) {
        (Some((_, effect)), None) => effect,
        (Some(_), Some(_)) => DragEffect::All,
        (None, _) => DragEffect::None,
    }
}

/// What was done with it. Finder deletes what is dropped on its trash.
pub(super) fn effect(done: NSDragOperation) -> Option<DragEffect> {
    [
        (NSDragOperation::Move, DragEffect::Move),
        (NSDragOperation::Delete, DragEffect::Move),
        (NSDragOperation::Link, DragEffect::Link),
        (NSDragOperation::Copy, DragEffect::Copy),
        (NSDragOperation::Generic, DragEffect::Copy),
    ]
    .into_iter()
    .find(|(operation, _)| done.intersects(*operation))
    .map(|(_, effect)| effect)
}
