use crate::pages::custom_gpu::particle_demo::ParticleDemo;
use crate::rfgui::style::{
    Align, Angle, Border, BoxShadow, Color, Gradient, JustifyContent, Layout, Length, Operator,
    Padding, Perspective, Position, Rotate, SideOrCorner, Transform, Transition,
    TransitionProperty,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state, use_viewport};
use crate::rfgui::view::{Element, Text, TextArea};
use crate::rfgui_components::{Button, ButtonSize, Slider, Switch, ToggleButton, use_theme};

const STAGE_HEIGHT: f32 = 340.0;
const WIDTH: f32 = 340.0;
const HEIGHT: f32 = 236.0;

/// Names of the poses and the turn of each around the vertical axis.
const POSES: [(&str, f32); 3] = [("Left", 28.0), ("Flat", 0.0), ("Right", -28.0)];

/// Working controls on a panel in perspective, above particles from a shader.
/// The particles start off, so that a page nobody touches draws nothing.
#[component]
pub fn TiltedPanel() -> RsxNode {
    let (theme, _) = use_theme();
    let pose = use_state(|| 0_usize);
    let particles = use_state(|| false);
    let glow = use_state(|| 40.0_f64);
    let clicks = use_state(|| 0_u32);
    let name = use_state(String::new);

    let turn = POSES[pose.get()].1;
    let lean = if turn == 0.0 { 0.0 } else { 10.0 };
    let poses = POSES
        .iter()
        .enumerate()
        .map(|(index, &(label, _))| {
            let current = pose.get();
            let pose = pose.clone();
            rsx! {
                <ToggleButton
                    key={label}
                    size={Some(ButtonSize::Small)}
                    selected={Some(index == current)}
                    on_click={move |_| pose.set(index)}
                >
                    {label}
                </ToggleButton>
            }
        })
        .collect::<Vec<_>>();
    let count = clicks.get();
    let greeting = match name.get() {
        name if name.trim().is_empty() => String::from("Hello"),
        name => format!("Hello, {}", name.trim()),
    };
    let canvas = particles
        .get()
        .then(|| rsx! { <ParticleDemo animation_on={particles.binding()} /> });
    // Leaves the turned panel some room on both sides.
    let width = WIDTH.min(use_viewport().size().0 - 64.0);
    let centered = |size: f32| {
        Length::calc(
            Length::percent(50.0),
            Operator::subtract,
            Length::px(size * 0.5),
        )
    };

    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::px(STAGE_HEIGHT),
            background: Gradient::linear(SideOrCorner::BottomRight)
                .stop(Color::hex("#101a33"), None)
                .stop(Color::hex("#05070d"), None)
                .build(),
            border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
            border_radius: theme.radius.lg,
        }}>
            {canvas}
            <Element style={{
                position: Position::absolute().left(centered(width)).top(centered(HEIGHT)),
                width: Length::px(width),
                height: Length::px(HEIGHT),
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.md,
                padding: Padding::uniform(theme.spacing.lg),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                border_radius: theme.radius.lg,
                box_shadow: vec![
                    BoxShadow::new()
                        .color(Color::rgba(56, 189, 248, 150))
                        .blur(glow.get() as f32),
                ],
                transform: Transform::new([
                    Perspective::px(900.0),
                    Rotate::x(Angle::deg(lean)).y(Angle::deg(turn)),
                ]),
                transition: [
                    Transition::new(TransitionProperty::Transform, 500).ease_in_out(),
                ],
            }}>
                <Text style={{
                    font_size: theme.typography.size.lg,
                    font_weight: theme.typography.weight.bold,
                }}>{greeting}</Text>
                <Element style={{
                    width: Length::percent(100.0),
                    height: Length::px(34.0),
                    padding: Padding::uniform(Length::px(7.0)),
                    background: theme.color.background.base.clone(),
                    border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                    border_radius: theme.radius.md,
                }}>
                    <TextArea
                        style={{ width: Length::percent(100.0), color: theme.color.text.primary.clone() }}
                        multiline={false}
                        placeholder="Your name"
                        binding={name.binding()}
                    />
                </Element>
                <Element style={{
                    width: Length::percent(100.0),
                    layout: Layout::flex()
                        .row()
                        .justify_content(JustifyContent::SpaceBetween)
                        .align(Align::Center),
                }}>
                    <Element style={{ layout: Layout::flow().row(), gap: Length::px(2.0) }}>
                        {poses}
                    </Element>
                    <Button size={Some(ButtonSize::Small)} on_click={move |_| clicks.update(|n| *n += 1)}>
                        {format!("Clicked {count}")}
                    </Button>
                </Element>
                <Slider label="Glow" binding={glow.binding()} min={0.0} max={100.0} />
                <Switch label="Particles behind the panel" binding={particles.binding()} />
            </Element>
        </Element>
    }
}
