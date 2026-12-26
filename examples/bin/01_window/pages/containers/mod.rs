mod accordion;
mod table;
mod tabs;
mod tree_view;
mod windows;

use crate::rfgui::ui::{RsxNode, component, rsx};
use accordion::Accordions;
use table::TableDemo;
use tabs::TabsDemo;
use tree_view::TreeViewDemo;
use windows::Windows;

#[component]
pub fn ContainersPage() -> RsxNode {
    rsx! {
        <Windows />
        <TabsDemo />
        <Accordions />
        <TableDemo />
        <TreeViewDemo />
    }
}
