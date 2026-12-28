use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Border, Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Image, ImageFit};
use crate::rfgui_components::use_theme;
use crate::utils::output_image_source;

const FITS: [(&str, ImageFit); 3] = [
    ("Contain", ImageFit::Contain),
    ("Cover", ImageFit::Cover),
    ("Fill", ImageFit::Fill),
];

#[component]
pub fn Fitting() -> RsxNode {
    let (theme, _) = use_theme();
    let fit = use_state(|| 0_usize);
    let width = use_state(|| 320.0_f64);
    let height = use_state(|| 160.0_f64);
    rsx! {
        <Example>
            <Settings>
                <Choice property="fit" options={FITS.map(|it| it.0).to_vec()} selected={fit.get()} on_pick={pick(&fit)} />
                <Amount property="width" unit=" px" min={60.0} max={560.0} binding={width.binding()} />
                <Amount property="height" unit=" px" min={60.0} max={240.0} binding={height.binding()} />
            </Settings>
            <Container layout={Layout::flow().row()}>
                <Image
                    source={output_image_source("rfgui-logo.png")}
                    fit={FITS[fit.get()].1}
                    style={{
                        width: Length::px(width.get().round() as f32),
                        max_width: Length::percent(100.0),
                        height: Length::px(height.get().round() as f32),
                        background: theme.color.layer.surface.clone(),
                        border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                        border_radius: theme.radius.md,
                    }}
                />
            </Container>
        </Example>
    }
}
