use crate::doc::{Amount, Example, Settings};
use crate::rfgui::style::{
    Align, Animation, Animator, Backdrop, Border, BorderRadius, Color, Direction, Gradient,
    JustifyContent, Keyframe, Layout, Length, Padding, Position, Repeat, SideOrCorner, Transform,
    Translate,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;
use crate::showcase::demo_animator;
use rfgui::style;

/// Where it starts, how large it is, how far it goes and what color it has.
const LIGHTS: [([f32; 2], f32, [f32; 2], &str); 4] = [
    ([40.0, 20.0], 130.0, [260.0, 60.0], "#ff5d8f"),
    ([420.0, 120.0], 170.0, [-220.0, -90.0], "#ffb703"),
    ([240.0, 150.0], 100.0, [180.0, -110.0], "#3ddc97"),
    ([560.0, 10.0], 90.0, [-330.0, 130.0], "#4cc9f0"),
];

#[component]
pub fn Playground(animation_on: bool) -> RsxNode {
    let (theme, _) = use_theme();
    let blur = use_state(|| 16.0_f64);
    let brightness = use_state(|| 100.0_f64);
    let contrast = use_state(|| 100.0_f64);
    let saturate = use_state(|| 160.0_f64);
    let part = |percent: f64| percent as f32 / 100.0;
    let backdrop = vec![
        Backdrop::blur(Length::px(blur.get() as f32)),
        Backdrop::brightness(part(brightness.get())),
        Backdrop::contrast(part(contrast.get())),
        Backdrop::saturate(part(saturate.get())),
    ];
    let lights = LIGHTS.iter().enumerate();
    let lights = lights.map(|(index, &([left, top], size, [x, y], color))| {
        let at = |x: f32, y: f32| {
            style! { transform: Transform::new([Translate::xy(Length::px(x), Length::px(y))]) }
        };
        let drift = Animator::new([Animation::new([
            Keyframe::new(0.0, at(0.0, 0.0)),
            Keyframe::new(1.0, at(x, y)),
        ])])
        .duration(5000 + index as u32 * 1300)
        .ease_in_out()
        .direction(Direction::Alternate)
        .repeat(Repeat::Infinite);
        rsx! {
            <Element key={index} style={{
                position: Position::absolute().left(Length::px(left)).top(Length::px(top)),
                width: Length::px(size),
                height: Length::px(size),
                border_radius: BorderRadius::uniform(Length::px(size / 2.0)),
                background: Color::hex(color),
                animator: demo_animator(animation_on, drift),
            }} />
        }
    });
    rsx! {
        <Example>
            <Settings>
                <Amount property="blur" unit=" px" min={0.0} max={60.0} binding={blur.binding()} />
                <Amount property="brightness" unit=" %" min={0.0} max={200.0} binding={brightness.binding()} />
                <Amount property="contrast" unit=" %" min={0.0} max={200.0} binding={contrast.binding()} />
                <Amount property="saturate" unit=" %" min={0.0} max={300.0} binding={saturate.binding()} />
            </Settings>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(300.0),
                layout: Layout::flex()
                    .row()
                    .justify_content(JustifyContent::Center)
                    .align(Align::Center),
                background: Gradient::linear(SideOrCorner::BottomRight)
                    .stop(Color::hex("#2b2d6e"), Some(Length::percent(0.0)))
                    .stop(Color::hex("#7b2d8b"), Some(Length::percent(100.0))),
                border_radius: theme.radius.md,
            }}>
                {lights.collect::<Vec<_>>()}
                <Element style={{
                    position: Position::absolute().left(Length::px(24.0)).bottom(Length::px(4.0)),
                    color: Color::hex("#ffffff"),
                    font_size: 72,
                    font_weight: theme.typography.weight.bold,
                }}>
                    <Text>Behind the glass</Text>
                </Element>
                <Element style={{
                    position: Position::absolute()
                        .left(Length::percent(25.0))
                        .top(Length::px(60.0)),
                    width: Length::percent(50.0),
                    height: Length::px(180.0),
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.sm,
                    padding: Padding::uniform(theme.spacing.lg),
                    background: Color::rgba(255, 255, 255, 50),
                    border: Border::uniform(Length::px(1.0), &Color::rgba(255, 255, 255, 90)),
                    border_radius: theme.radius.lg,
                    color: Color::hex("#ffffff"),
                    backdrop: backdrop,
                }}>
                    <Text style={{
                        font_size: theme.typography.size.lg,
                        font_weight: theme.typography.weight.bold,
                    }}>A card made of glass</Text>
                    <Text>Its own text stays sharp.</Text>
                </Element>
            </Element>
        </Example>
    }
}
