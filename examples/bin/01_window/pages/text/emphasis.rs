use crate::doc::{Amount, Container, Example, Settings};
use crate::rfgui::style::{FontSize, FontVariant, Layout};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Text;
use crate::rfgui_components::Switch;

#[component]
pub fn Emphasis() -> RsxNode {
    let italic = use_state(|| true);
    let underline = use_state(|| true);
    let strikethrough = use_state(|| false);
    let spacing = use_state(|| 0.0_f64);

    let mut variant = FontVariant::new().letter_spacing(spacing.get().round() as f32);
    if italic.get() {
        variant = variant.italic();
    }
    if underline.get() {
        variant = variant.underline();
    }
    if strikethrough.get() {
        variant = variant.strikethrough();
    }
    rsx! {
        <Example>
            <Settings>
                <Switch label="italic" binding={italic.binding()} />
                <Switch label="underline" binding={underline.binding()} />
                <Switch label="strikethrough" binding={strikethrough.binding()} />
                <Amount property="letter_spacing" unit=" px" min={-2.0} max={12.0} binding={spacing.binding()} />
            </Settings>
            <Container layout={Layout::flow().column()}>
                <Text style={{ font_size: FontSize::px(20.0), font_variant: variant }}>
                    {"Departures are listed in local time. 時間以當地為準。"}
                </Text>
            </Container>
        </Example>
    }
}
