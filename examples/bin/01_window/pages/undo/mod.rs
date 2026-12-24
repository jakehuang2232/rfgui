mod shared_history;
mod single_field;

use crate::rfgui::ui::{RsxNode, component, rsx};
use shared_history::SharedHistory;
use single_field::SingleField;

#[component]
pub fn UndoPage() -> RsxNode {
    rsx! {
        <SharedHistory />
        <SingleField />
    }
}
