use crate::doc::{Amount, Choice, Example, Settings, pick};
use crate::rfgui::style::{Border, FontSize, Layout, Length, Padding, VerticalAlign};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const ALIGN: [(&str, VerticalAlign); 4] = [
    ("Baseline", VerticalAlign::Baseline),
    ("Top", VerticalAlign::Top),
    ("Middle", VerticalAlign::Middle),
    ("Bottom", VerticalAlign::Bottom),
];

/// Text of two sizes, a box and an emoji on the same lines.
#[component]
pub fn Playground() -> RsxNode {
    let (theme, _) = use_theme();
    let align = use_state(|| 0_usize);
    let line_height = use_state(|| 140.0_f64);
    let width = use_state(|| 480.0_f64);
    rsx! {
        <Example>
            <Settings>
                <Choice property="vertical_align" options={ALIGN.map(|it| it.0).to_vec()} selected={align.get()} on_pick={pick(&align)} />
                <Amount property="line_height" unit="% of the font size" min={80.0} max={300.0} binding={line_height.binding()} />
                <Amount property="container width" unit=" px" min={200.0} max={640.0} binding={width.binding()} />
            </Settings>
            <Element style={{
                width: Length::px(width.get().round() as f32),
                max_width: Length::percent(100.0),
                layout: Layout::Inline,
                line_height: line_height.get() / 100.0,
                vertical_align: ALIGN[align.get()].1,
                padding: Padding::uniform(theme.spacing.md),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                "The trip takes "
                <Text style={{ font_size: FontSize::px(32.0) }}>3 days</Text>
                " and costs less than you think 😀. Bring the box "
                <Element style={{
                    width: Length::px(56.0),
                    height: Length::px(44.0),
                    background: theme.color.primary.base.clone(),
                    border_radius: theme.radius.sm,
                }} />
                " and enough water. Chinese breaks between any two characters: 記得帶地圖和雨衣，山上的天氣變得很快。"
            </Element>
        </Example>
    }
}
