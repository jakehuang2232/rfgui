use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{
    Align, Angle, Border, JustifyContent, Layout, Length, Position, Rotate, Scale, Transform,
    TransformOrigin, Translate,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const ORIGINS: [(&str, f32, f32); 3] = [
    ("center", 50.0, 50.0),
    ("top left", 0.0, 0.0),
    ("bottom right", 100.0, 100.0),
];
const SIZE: (f32, f32) = (120.0, 72.0);

#[component]
pub fn Playground() -> RsxNode {
    let (theme, _) = use_theme();
    let order = use_state(|| 0_usize);
    let origin = use_state(|| 0_usize);
    let across = use_state(|| 60.0_f64);
    let degrees = use_state(|| 30.0_f64);
    let scale = use_state(|| 100.0_f64);
    let moving = Translate::x(Length::px(across.get().round() as f32));
    let turning = Rotate::z(Angle::deg(degrees.get().round() as f32));
    let scaling = Scale::uniform(scale.get() as f32 / 100.0);
    let steps = if order.get() == 0 {
        [moving, turning.into(), scaling]
    } else {
        [turning.into(), moving, scaling]
    };
    let (_, x, y) = ORIGINS[origin.get()];
    rsx! {
        <Example>
            <Settings>
                <Choice property="order" options={vec!["move, then turn", "turn, then move"]} selected={order.get()} on_pick={pick(&order)} />
                <Choice property="transform_origin" options={ORIGINS.map(|it| it.0).to_vec()} selected={origin.get()} on_pick={pick(&origin)} />
                <Amount property="Translate::x" unit=" px" min={-140.0} max={140.0} binding={across.binding()} />
                <Amount property="Rotate::z" unit="°" min={-180.0} max={180.0} binding={degrees.binding()} />
                <Amount property="Scale" unit="%" min={40.0} max={160.0} binding={scale.binding()} />
            </Settings>
            <Container layout={Layout::flow().row()}>
                <Element style={{
                    width: Length::percent(100.0),
                    height: Length::px(240.0),
                    layout: Layout::flex()
                        .row()
                        .justify_content(JustifyContent::Center)
                        .align(Align::Center),
                }}>
                    // Where the layout has put the box.
                    <Element style={{ width: Length::px(SIZE.0), height: Length::px(SIZE.1) }}>
                        <Element style={{
                            width: Length::px(SIZE.0),
                            height: Length::px(SIZE.1),
                            border: Border::uniform(Length::px(1.0), theme.color.text.secondary.as_ref()),
                            border_radius: theme.radius.sm,
                        }} />
                    </Element>
                    <Element style={{
                        position: Position::absolute()
                            .left(Length::percent(50.0))
                            .top(Length::percent(50.0))
                            .origin(crate::rfgui::style::Origin::center()),
                        width: Length::px(SIZE.0),
                        height: Length::px(SIZE.1),
                        layout: Layout::flex()
                            .row()
                            .justify_content(JustifyContent::Center)
                            .align(Align::Center),
                        background: theme.color.primary.base.clone(),
                        color: theme.color.primary.on.clone(),
                        border_radius: theme.radius.sm,
                        transform: Transform::new(steps),
                        transform_origin: TransformOrigin::percent(x, y),
                    }}>
                        <Text>The box</Text>
                    </Element>
                </Element>
            </Container>
        </Example>
    }
}
