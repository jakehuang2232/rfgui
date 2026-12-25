mod alignment;
mod grid;
mod inline;
mod positioning;
mod scrolling;
mod sizing;

use crate::rfgui::ui::{RsxNode, component, rsx};
use alignment::FlowAlignment;
use grid::GridLayout;
use inline::InlineFormatting;
use positioning::{AnchorsAndCollision, ClipModes};
use scrolling::Scrolling;
use sizing::Sizing;

#[component]
pub fn LayoutPage() -> RsxNode {
    rsx! {
        <FlowAlignment />
        <GridLayout />
        <InlineFormatting />
        <Sizing />
        <AnchorsAndCollision />
        <ClipModes />
        <Scrolling />
    }
}
