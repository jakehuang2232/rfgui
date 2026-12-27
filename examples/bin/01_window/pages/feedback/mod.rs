mod alerts;
mod context_menu;
mod dialog;
mod progress;
mod snackbar;
mod tooltip;

use crate::rfgui::ui::{RsxNode, component, rsx};
use alerts::Alerts;
use context_menu::ContextMenus;
use dialog::Dialogs;
use progress::Progress;
use snackbar::Snackbars;
use tooltip::Tooltips;

#[component]
pub fn FeedbackPage(animation_on: bool) -> RsxNode {
    rsx! {
        <Tooltips />
        <Alerts />
        <Snackbars />
        <Progress animation_on={animation_on} />
        <Dialogs />
        <ContextMenus />
    }
}
