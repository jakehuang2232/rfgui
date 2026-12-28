use crate::doc::{Amount, Container, Example, Settings};
use crate::rfgui::style::{Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{ImageFit, Svg, SvgSource};

const PICTURE: &str = r##"<svg width="160" height="120" viewBox="0 0 160 120" xmlns="http://www.w3.org/2000/svg">
<rect x="8" y="8" width="144" height="104" rx="20" fill="#0f766e"/>
<circle cx="48" cy="42" r="18" fill="#99f6e4"/>
<path d="M38 84 L72 58 L98 80 L122 46" fill="none" stroke="#f0fdfa" stroke-width="10" stroke-linecap="round" stroke-linejoin="round"/>
<rect x="94" y="72" width="34" height="24" rx="8" fill="#f59e0b"/>
<text x="78" y="35" font-size="18" font-weight="bold" fill="#f0fdfa">Sales</text>
</svg>"##;

#[component]
pub fn Drawing() -> RsxNode {
    let width = use_state(|| 200.0_f64);
    let width_px = width.get().round() as f32;
    rsx! {
        <Example>
            <Settings>
                <Amount property="width" unit=" px" min={24.0} max={480.0} binding={width.binding()} />
            </Settings>
            <Container layout={Layout::flow().row()}>
                <Svg
                    source={SvgSource::Content(PICTURE.to_string())}
                    fit={ImageFit::Contain}
                    style={{ width: Length::px(width_px), height: Length::px(width_px * 0.75) }}
                />
            </Container>
        </Example>
    }
}
