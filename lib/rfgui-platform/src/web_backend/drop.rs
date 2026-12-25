//! What is dragged over the canvas from elsewhere.
use super::files;
use rfgui::platform::FileHandle;
use rfgui::ui::{DataTransfer, DragEffect, DragPayload, PayloadKind, PayloadOffer};
use std::io;

/// A browser tells the forms at once, and the content only with the drop.
struct Dragged {
    data: web_sys::DataTransfer,
    dropped: bool,
}

/// What a browser calls this form, the best first. It has no name for a
/// picture, which comes as a file.
fn names(kind: PayloadKind) -> &'static [&'static str] {
    match kind {
        PayloadKind::Files => &["Files"],
        PayloadKind::Html => &["text/html"],
        PayloadKind::Text => &["text/plain", "text/uri-list"],
        PayloadKind::Image => &[],
    }
}

impl Dragged {
    fn text(&self, kind: PayloadKind) -> Option<String> {
        let mut texts = (names(kind).iter()).filter_map(|name| self.data.get_data(name).ok());
        texts.find(|text| !text.is_empty())
    }

    fn files(&self) -> Vec<FileHandle> {
        if self.dropped {
            return files::dropped(&self.data);
        }
        let items = self.data.items();
        (0..items.length())
            .filter(|&index| (items.get(index)).is_some_and(|item| item.kind() == "file"))
            .map(|_| {
                FileHandle::new("", |sender| {
                    sender.send(Err(io::Error::other("the file is not dropped yet")));
                })
            })
            .collect()
    }
}

impl PayloadOffer for Dragged {
    fn has(&self, kind: PayloadKind) -> bool {
        let types = self.data.types();
        (names(kind).iter()).any(|&name| types.includes(&name.into(), 0))
    }

    fn read(&self, kind: PayloadKind) -> Option<DragPayload> {
        match kind {
            PayloadKind::Files => {
                let files = self.files();
                (!files.is_empty()).then_some(DragPayload::Files(files))
            }
            PayloadKind::Html => self.text(kind).map(DragPayload::Html),
            PayloadKind::Text => self.text(kind).map(DragPayload::Text),
            PayloadKind::Image => None,
        }
    }
}

pub(crate) fn transfer(data: web_sys::DataTransfer, dropped: bool) -> DataTransfer {
    let allowed = match data.effect_allowed().as_str() {
        "none" => DragEffect::None,
        "copy" => DragEffect::Copy,
        "move" => DragEffect::Move,
        "link" => DragEffect::Link,
        _ => DragEffect::All,
    };
    let mut transfer = DataTransfer::with_offer(Dragged { data, dropped });
    transfer.set_effect_allowed(allowed);
    transfer
}

/// The name of what a drop does.
pub(crate) fn effect_name(effect: Option<DragEffect>) -> &'static str {
    match effect {
        None | Some(DragEffect::None) => "none",
        Some(DragEffect::Copy | DragEffect::All) => "copy",
        Some(DragEffect::Move) => "move",
        Some(DragEffect::Link) => "link",
    }
}
