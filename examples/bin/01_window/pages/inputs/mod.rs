mod buttons;
mod color;
mod number_field;
mod radio;
mod selection;
mod text_field;
mod toggle_buttons;

use crate::rfgui::ui::{RsxNode, component, rsx};
use buttons::Buttons;
use color::Colors;
use number_field::NumberFields;
use radio::Radios;
use selection::SelectionInputs;
use text_field::TextFields;
use toggle_buttons::ToggleButtons;

#[component]
pub fn InputsPage() -> RsxNode {
    rsx! {
        <Buttons />
        <ToggleButtons />
        <SelectionInputs />
        <Radios />
        <Colors />
        <TextFields />
        <NumberFields />
    }
}
