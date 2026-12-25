use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Align, CrossSize, JustifyContent, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const JUSTIFY: [(&str, JustifyContent); 6] = [
    ("Start", JustifyContent::Start),
    ("Center", JustifyContent::Center),
    ("End", JustifyContent::End),
    ("SpaceBetween", JustifyContent::SpaceBetween),
    ("SpaceAround", JustifyContent::SpaceAround),
    ("SpaceEvenly", JustifyContent::SpaceEvenly),
];
const ALIGN: [(&str, Align); 3] = [
    ("Start", Align::Start),
    ("Center", Align::Center),
    ("End", Align::End),
];

/// Widths and heights. The boxes without a height take that of their
/// content, so `Stretch` can change it.
const BOXES: [(f32, Option<f32>); 6] = [
    (72.0, Some(40.0)),
    (120.0, None),
    (56.0, Some(72.0)),
    (150.0, None),
    (96.0, Some(56.0)),
    (110.0, None),
];

#[component]
pub fn Playground() -> RsxNode {
    let (theme, _) = use_theme();
    let wrap = use_state(|| 1_usize);
    let justify = use_state(|| 0_usize);
    let align = use_state(|| 0_usize);
    let cross_size = use_state(|| 0_usize);
    let gap = use_state(|| 8.0_f64);
    let width = use_state(|| 75.0_f64);

    let mut layout = Layout::flow()
        .row()
        .justify_content(JUSTIFY[justify.get()].1)
        .align(ALIGN[align.get()].1);
    if wrap.get() == 1 {
        layout = layout.wrap();
    }
    if cross_size.get() == 1 {
        layout = layout.cross_size(CrossSize::Stretch);
    }
    let boxes = BOXES
        .iter()
        .enumerate()
        .map(|(index, &(width, height))| {
            rsx! {
                <Element key={index} style={{
                    width: Length::px(width),
                    height: height.map(Length::px),
                    padding: Padding::uniform(theme.spacing.sm),
                    background: theme.color.primary.base.clone(),
                    color: theme.color.primary.on.clone(),
                    border_radius: theme.radius.sm,
                }}>
                    <Text>{(index + 1).to_string()}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice property="wrap" options={vec!["no_wrap", "wrap"]} selected={wrap.get()} on_pick={pick(&wrap)} />
                <Choice property="justify_content" options={JUSTIFY.map(|it| it.0).to_vec()} selected={justify.get()} on_pick={pick(&justify)} />
                <Choice property="align" options={ALIGN.map(|it| it.0).to_vec()} selected={align.get()} on_pick={pick(&align)} />
                <Choice property="cross_size" options={vec!["Fit", "Stretch"]} selected={cross_size.get()} on_pick={pick(&cross_size)} />
                <Amount property="gap" unit=" px" min={0.0} max={40.0} binding={gap.binding()} />
                <Amount property="container width" unit="%" min={30.0} max={100.0} binding={width.binding()} />
            </Settings>
            <Element style={{ width: Length::percent(100.0), min_height: Length::px(200.0) }}>
                <Container layout={Layout::from(layout)} width={Length::percent(width.get() as f32)} gap={Length::px(gap.get().round() as f32)}>
                    {boxes}
                </Container>
            </Element>
        </Example>
    }
}
