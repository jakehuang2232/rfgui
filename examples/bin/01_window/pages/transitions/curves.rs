use crate::doc::{Amount, Container, Example, Settings};
use crate::rfgui::style::{
    Align, BorderRadius, Layout, Length, Operator, Transform, Transition, TransitionProperty,
    TransitionTiming, Translate, flex,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, use_theme};

const TIMINGS: [(&str, TransitionTiming); 4] = [
    ("linear", TransitionTiming::Linear),
    ("ease_in", TransitionTiming::EaseIn),
    ("ease_out", TransitionTiming::EaseOut),
    ("ease_in_out", TransitionTiming::EaseInOut),
];
const TRACK: f32 = 360.0;
const DISC: f32 = 28.0;

#[component]
pub fn Curves() -> RsxNode {
    let (theme, _) = use_theme();
    let there = use_state(|| false);
    let duration = use_state(|| 1000.0_f64);
    let delay = use_state(|| 0.0_f64);
    // In percent of the element that moves, which is as wide as the way to go.
    let across = if there.get() { 100.0 } else { 0.0 };
    let way = Length::calc(Length::percent(100.0), Operator::subtract, Length::px(DISC));
    let tracks = TIMINGS.map(|(name, timing)| {
        rsx! {
            <Element key={name} style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row().align(Align::Center),
                gap: theme.spacing.md,
            }}>
                <Element style={{ width: Length::px(90.0), flex: flex().shrink(0.0) }}>
                    <Text>{name}</Text>
                </Element>
                <Element style={{
                    width: Length::px(TRACK),
                    height: Length::px(DISC),
                    background: theme.color.state.hover.clone(),
                    border_radius: BorderRadius::uniform(Length::px(DISC / 2.0)),
                }}>
                    <Element style={{
                        width: way,
                        height: Length::px(DISC),
                        transform: Transform::new([Translate::x(Length::percent(across))]),
                        transition: [
                            Transition::new(TransitionProperty::Transform, duration.get() as u32)
                                .delay(delay.get() as u32)
                                .timing(timing),
                        ],
                    }}>
                        <Element style={{
                            width: Length::px(DISC),
                            height: Length::px(DISC),
                            background: theme.color.primary.base.clone(),
                            border_radius: BorderRadius::uniform(Length::px(DISC / 2.0)),
                        }} />
                    </Element>
                </Element>
            </Element>
        }
    });
    rsx! {
        <Example>
            <Settings>
                <Amount property="duration" unit=" ms" min={100.0} max={3000.0} binding={duration.binding()} />
                <Amount property="delay" unit=" ms" min={0.0} max={1000.0} binding={delay.binding()} />
            </Settings>
            <Button size={Some(ButtonSize::Small)} on_click={move |_| there.update(|there| *there = !*there)}>
                Send them over
            </Button>
            <Container layout={Layout::flow().column()}>
                {tracks.to_vec()}
            </Container>
        </Example>
    }
}
