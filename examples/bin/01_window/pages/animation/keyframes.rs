use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{
    Align, Angle, Animation, Animator, ColorLike, Direction, JustifyContent, Keyframe, Layout,
    Length, PlayState, Repeat, Rotate, Scale, Transform, TransitionTiming, Translate,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Element;
use crate::rfgui_components::use_theme;
use crate::showcase::demo_animator;
use rfgui::style;

const DIRECTIONS: [(&str, Direction); 3] = [
    ("Normal", Direction::Normal),
    ("Reverse", Direction::Reverse),
    ("Alternate", Direction::Alternate),
];
const TIMINGS: [(&str, TransitionTiming); 2] = [
    ("Linear", TransitionTiming::Linear),
    ("EaseInOut", TransitionTiming::EaseInOut),
];
const REPEATS: [(&str, Repeat); 3] = [
    ("Infinite", Repeat::Infinite),
    ("Count(1)", Repeat::Count(1)),
    ("Count(3)", Repeat::Count(3)),
];
const PLAY_STATES: [(&str, PlayState); 2] = [
    ("Running", PlayState::Running),
    ("Paused", PlayState::Paused),
];

#[component]
pub fn Keyframes(animation_on: bool) -> RsxNode {
    let (theme, _) = use_theme();
    let duration = use_state(|| 1600.0_f64);
    let direction = use_state(|| 2_usize);
    let timing = use_state(|| 1_usize);
    let repeat = use_state(|| 0_usize);
    let play_state = use_state(|| 0_usize);
    let step = |x: f32, degrees: f32, scale: f32, color: &Box<dyn ColorLike>| {
        style! {
            transform: Transform::new([
                Translate::x(Length::px(x)),
                Rotate::z(Angle::deg(degrees)),
                Scale::uniform(scale),
            ]),
            background_color: color.clone(),
        }
    };
    let colors = &theme.color;
    let animator = Animator::new([Animation::new([
        Keyframe::new(0.0, step(-160.0, 0.0, 1.0, &colors.primary.base)),
        Keyframe::new(0.5, step(0.0, 90.0, 1.6, &colors.warning.base)),
        Keyframe::new(1.0, step(160.0, 180.0, 1.0, &colors.success.base)),
    ])])
    .duration(duration.get() as u32)
    .direction(DIRECTIONS[direction.get()].1)
    .timing(TIMINGS[timing.get()].1)
    .repeat(REPEATS[repeat.get()].1)
    .play_state(PLAY_STATES[play_state.get()].1);
    rsx! {
        <Example>
            <Settings>
                <Amount property="duration" unit=" ms" min={300.0} max={4000.0} binding={duration.binding()} />
                <Choice property="direction" options={DIRECTIONS.map(|it| it.0).to_vec()} selected={direction.get()} on_pick={pick(&direction)} />
                <Choice property="timing" options={TIMINGS.map(|it| it.0).to_vec()} selected={timing.get()} on_pick={pick(&timing)} />
                <Choice property="repeat" options={REPEATS.map(|it| it.0).to_vec()} selected={repeat.get()} on_pick={pick(&repeat)} />
                <Choice property="play_state" options={PLAY_STATES.map(|it| it.0).to_vec()} selected={play_state.get()} on_pick={pick(&play_state)} />
            </Settings>
            <Container layout={Layout::flow().row()}>
                <Element style={{
                    width: Length::percent(100.0),
                    height: Length::px(130.0),
                    layout: Layout::flex()
                        .row()
                        .justify_content(JustifyContent::Center)
                        .align(Align::Center),
                }}>
                    <Element style={{
                        width: Length::px(48.0),
                        height: Length::px(48.0),
                        background: theme.color.primary.base.clone(),
                        border_radius: theme.radius.md,
                        animator: demo_animator(animation_on, animator),
                    }} />
                </Element>
            </Container>
        </Example>
    }
}
