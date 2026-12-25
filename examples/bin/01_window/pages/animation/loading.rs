use crate::doc::{Amount, Container, Example, Settings};
use crate::rfgui::style::{
    Align, Animation, Animator, BorderRadius, Direction, Keyframe, Layout, Length, Opacity, Repeat,
    Transform, Translate,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;
use crate::showcase::demo_animator;
use rfgui::style;

#[component]
pub fn Loading(animation_on: bool) -> RsxNode {
    let (theme, _) = use_theme();
    let apart = use_state(|| 150.0_f64);
    let at = |opacity: f32, y: f32| {
        style! {
            opacity: Opacity::new(opacity),
            transform: Transform::new([Translate::xy(Length::px(0.0), Length::px(y))]),
        }
    };
    let dots = [0, 1, 2].map(|index| {
        let bounce = Animator::new([Animation::new([
            Keyframe::new(0.0, at(0.3, 3.0)),
            Keyframe::new(1.0, at(1.0, -3.0)),
        ])])
        .duration(500)
        .delay(index * apart.get().round() as i32)
        .ease_in_out()
        .direction(Direction::Alternate)
        .repeat(Repeat::Infinite);
        rsx! {
            <Element key={index} style={{
                width: Length::px(12.0),
                height: Length::px(12.0),
                background: theme.color.primary.base.clone(),
                border_radius: BorderRadius::uniform(Length::px(6.0)),
                animator: demo_animator(animation_on, bounce),
            }} />
        }
    });
    rsx! {
        <Example>
            <Settings>
                <Amount property="delay between two dots" unit=" ms" min={0.0} max={500.0} binding={apart.binding()} />
            </Settings>
            <Container layout={Layout::flow().row().align(Align::Center)}>
                {dots.to_vec()}
                <Text>Loading</Text>
            </Container>
        </Example>
    }
}
