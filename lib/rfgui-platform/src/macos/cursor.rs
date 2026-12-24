//! Engine cursors as AppKit cursors.
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{AnyThread, ClassType, msg_send, sel};
use objc2_app_kit::{NSCursor, NSImage};
use objc2_foundation::{NSDictionary, NSNumber, NSObject, NSPoint, NSString, ns_string};
use rfgui::style::Cursor;

pub(super) fn native(cursor: Cursor) -> Retained<NSCursor> {
    match cursor {
        Cursor::Default => NSCursor::arrowCursor(),
        Cursor::Pointer => NSCursor::pointingHandCursor(),
        Cursor::Text => NSCursor::IBeamCursor(),
        Cursor::VerticalText => NSCursor::IBeamCursorForVerticalLayout(),
        Cursor::Crosshair => NSCursor::crosshairCursor(),
        Cursor::ContextMenu => NSCursor::contextualMenuCursor(),
        Cursor::Alias | Cursor::DndAsk => NSCursor::dragLinkCursor(),
        Cursor::Copy => NSCursor::dragCopyCursor(),
        Cursor::NoDrop | Cursor::NotAllowed => NSCursor::operationNotAllowedCursor(),
        Cursor::Grab => NSCursor::openHandCursor(),
        Cursor::Grabbing => NSCursor::closedHandCursor(),
        Cursor::Help => named(sel!(_helpCursor)),
        Cursor::Progress | Cursor::Wait => named(sel!(busyButClickableCursor)),
        Cursor::ZoomIn => named(sel!(_zoomInCursor)),
        Cursor::ZoomOut => named(sel!(_zoomOutCursor)),
        Cursor::EResize => named(sel!(resizeRightCursor)),
        Cursor::WResize => named(sel!(resizeLeftCursor)),
        Cursor::NResize => named(sel!(resizeUpCursor)),
        Cursor::SResize => named(sel!(resizeDownCursor)),
        Cursor::EwResize | Cursor::ColResize => named(sel!(resizeLeftRightCursor)),
        Cursor::NsResize | Cursor::RowResize => named(sel!(resizeUpDownCursor)),
        Cursor::NeResize => named(sel!(_windowResizeNorthEastCursor)),
        Cursor::NwResize => named(sel!(_windowResizeNorthWestCursor)),
        Cursor::SeResize => named(sel!(_windowResizeSouthEastCursor)),
        Cursor::SwResize => named(sel!(_windowResizeSouthWestCursor)),
        Cursor::NeswResize => named(sel!(_windowResizeNorthEastSouthWestCursor)),
        Cursor::NwseResize => named(sel!(_windowResizeNorthWestSouthEastCursor)),
        Cursor::Cell => system_image(ns_string!("cell")),
        Cursor::Move | Cursor::AllScroll | Cursor::AllResize => system_image(ns_string!("move")),
    }
}

/// AppKit draws these cursors itself but only documents some of them. Check
/// first, so that a system without one shows the arrow.
fn named(selector: Sel) -> Retained<NSCursor> {
    let class = NSCursor::class();
    let known: bool = unsafe { msg_send![class, respondsToSelector: selector] };
    if !known {
        return NSCursor::arrowCursor();
    }
    unsafe { msg_send![class, performSelector: selector] }
}

/// Browsers use the same system images for cursors without an AppKit method.
fn system_image(name: &NSString) -> Retained<NSCursor> {
    load_system_image(name).unwrap_or_else(NSCursor::arrowCursor)
}

fn load_system_image(name: &NSString) -> Option<Retained<NSCursor>> {
    let folder = ns_string!(
        "/System/Library/Frameworks/ApplicationServices.framework/Versions/A/Frameworks/HIServices.framework/Versions/A/Resources/cursors"
    )
    .stringByAppendingPathComponent(name);
    let image = NSImage::initWithContentsOfFile(
        NSImage::alloc(),
        &folder.stringByAppendingPathComponent(ns_string!("cursor.pdf")),
    )?;
    let info: Option<Retained<NSDictionary<NSString, NSObject>>> = unsafe {
        msg_send![
            NSDictionary::<NSString, NSObject>::class(),
            dictionaryWithContentsOfFile: &*folder.stringByAppendingPathComponent(ns_string!("info.plist")),
        ]
    };
    let info = info?;
    let number = |key: &NSString| {
        let value = info.objectForKey(key)?;
        Some(value.downcast::<NSNumber>().ok()?.doubleValue())
    };
    let hot_spot = NSPoint::new(number(ns_string!("hotx"))?, number(ns_string!("hoty"))?);
    Some(NSCursor::initWithImage_hotSpot(
        NSCursor::alloc(),
        &image,
        hot_spot,
    ))
}
