use crate::doc::{Choice, Example, Settings, pick, use_narrow_window};
use crate::rfgui::style;
use crate::rfgui::style::{
    Align, Animation, Animator, Border, Direction, JustifyContent, Keyframe, Layout, Length,
    Padding, Repeat, Transform, Translate, flex,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_interval, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;
use crate::showcase::demo_animator;
use std::time::Duration;

const STEPS: [&str; 4] = ["Render", "Layout", "Record", "Draw"];

/// What can change on the card, what makes it change, and which of `STEPS`
/// have work to do then.
const CHANGES: [(&str, &str, [bool; 4]); 5] = [
    (
        "Nothing",
        "There is no frame at all.",
        [false, false, false, false],
    ),
    (
        "The text",
        "A timer sets a state. The new text can be wider or higher, so the layout has to look at it.",
        [true, true, true, true],
    ),
    (
        "The width",
        "A timer sets a state. The card needs a new place for everything in it.",
        [true, true, true, true],
    ),
    (
        "The color",
        "A timer sets a state. A color does not move anything, so the layout is left alone.",
        [true, false, true, true],
    ),
    (
        "The position",
        "An animation moves the card with a transform. No component takes part.",
        [false, false, false, true],
    ),
];
const TEXT: usize = 1;
const WIDTH: usize = 2;
const COLOR: usize = 3;
const POSITION: usize = 4;

fn sway() -> Animator {
    let at = |x: f32| style! { transform: Transform::new([Translate::x(Length::px(x))]) };
    let keyframes = [Keyframe::new(0.0, at(-60.0)), Keyframe::new(1.0, at(60.0))];
    Animator::new([Animation::new(keyframes)
        .duration(1400)
        .direction(Direction::Alternate)])
    .duration(1400)
    .repeat(Repeat::Infinite)
}

/// The card, which a timer or an animation changes.
#[component]
fn Changing(change: usize, animation_on: bool) -> RsxNode {
    let (theme, _) = use_theme();
    let ticks = use_state(|| 0_u32);
    let tick = ticks.clone();
    use_interval(
        matches!(change, TEXT | WIDTH | COLOR),
        Duration::from_millis(900),
        move || tick.update(|ticks| *ticks += 1),
    );
    let ticks = ticks.get();
    let is_odd = ticks % 2 == 1;
    let (background, color) = if change == COLOR && is_odd {
        (&theme.color.secondary.base, &theme.color.secondary.on)
    } else {
        (&theme.color.primary.base, &theme.color.primary.on)
    };
    let text = if change == TEXT {
        format!("Change number {ticks}")
    } else {
        "A card".to_string()
    };
    let animator = (change == POSITION).then(|| demo_animator(animation_on, sway()));
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::px(96.0),
            layout: Layout::flex()
                .row()
                .justify_content(JustifyContent::Center)
                .align(Align::Center),
        }}>
            <Element style={{
                width: Length::px(if change == WIDTH && is_odd { 280.0 } else { 180.0 }),
                layout: Layout::flex().row().justify_content(JustifyContent::Center),
                padding: Padding::uniform(theme.spacing.md),
                background: background.clone(),
                color: color.clone(),
                border_radius: theme.radius.md,
                animator: animator.flatten(),
            }}>
                <Text>{text}</Text>
            </Element>
        </Element>
    }
}

/// A card that changes in a way of your choice, and what a frame does then.
#[component]
pub fn Steps(animation_on: bool) -> RsxNode {
    let (theme, _) = use_theme();
    let is_narrow = use_narrow_window();
    let change = use_state(|| TEXT);
    let (_, reason, works) = CHANGES[change.get()];
    let steps = STEPS
        .iter()
        .zip(works)
        .enumerate()
        .map(|(index, (&name, works))| {
            let (background, color, border) = if works {
                let primary = &theme.color.primary;
                (&primary.base, &primary.on, &primary.base)
            } else {
                let color = &theme.color;
                (&color.layer.raised, &color.text.disabled, &color.divider)
            };
            rsx! {
                <Element key={name} style={{
                    width: is_narrow.then_some(Length::percent(100.0)),
                    flex: (!is_narrow).then(|| flex().grow(1.0).basis(Length::Zero)),
                    layout: Layout::flex().row().justify_content(JustifyContent::Center),
                    padding: Padding::uniform(theme.spacing.md),
                    background: background.clone(),
                    color: color.clone(),
                    border: Border::uniform(Length::px(1.0), border.as_ref()),
                    border_radius: theme.radius.md,
                }}>
                    <Text>{format!("{}. {name}", index + 1)}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice
                    property="What changes"
                    options={CHANGES.map(|(name, ..)| name).to_vec()}
                    selected={change.get()}
                    on_pick={pick(&change)}
                />
            </Settings>
            <Changing key={change.get()} change={change.get()} animation_on={animation_on} />
            <Element style={{
                width: Length::percent(100.0),
                layout: if is_narrow { Layout::flex().column() } else { Layout::flex().row() },
                gap: theme.spacing.sm,
            }}>
                {steps}
            </Element>
            <Text style={{ color: theme.color.text.secondary.clone() }}>{reason}</Text>
        </Example>
    }
}
