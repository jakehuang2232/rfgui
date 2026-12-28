use crate::rfgui::style::{Align, Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{ProgressBar, Slider, Spinner, use_theme};
use crate::showcase::{Caption, Demo};

#[component]
pub fn Progress(animation_on: bool) -> RsxNode {
    let (theme, _) = use_theme();
    let done = use_state(|| 40.0_f64);
    let endless = animation_on.then(|| {
        rsx! {
            <Caption text="Without a value" />
            <ProgressBar label="Looking for updates" />
            <Element style={{ layout: Layout::flow().row().align(Align::Center), gap: theme.spacing.sm }}>
                <Spinner />
                <Text>Looking for updates</Text>
            </Element>
        }
    });
    rsx! {
        <Demo
            title="ProgressBar and Spinner"
            description="A bar with a value shows how far the work is. Without one it keeps moving, as the spinner does. Both stand still for users who want less motion."
        >
            <Element style={{ width: Length::px(320.0), max_width: Length::percent(100.0) }}>
                <Slider binding={done.binding()} min=0.0 max=100.0 label="Done" />
            </Element>
            <ProgressBar value={done.get()} max=100.0 label="Download" />
            {endless}
        </Demo>
    }
}
