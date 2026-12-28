use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style;
use crate::rfgui::style::{
    Align, Angle, Animation, Animator, Border, Color, Direction, JustifyContent, Keyframe, Layout,
    Length, Opacity, Padding, Repeat, Rotate, Style, Transform, Translate, flex,
};
use crate::rfgui::ui::{Binding, RsxNode, component, rsx, use_interval, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Switch, use_theme};
use std::time::Duration;

const CARDS: [(&str, u32); 2] = [("Orders", 1284), ("Visitors", 9310)];

/// What happens to the first card.
const CHANGES: [&str; 4] = ["Nothing", "It moves", "It fades", "Its number"];
const MOVES: usize = 1;
const FADES: usize = 2;
const COUNTS: usize = 3;

/// The outline colors of the debug overlay.
const LEGEND: [(&str, &str); 3] = [
    (
        "#26f25a",
        "Kept: the pixels of an earlier frame are used again",
    ),
    ("#ff731a", "Drawn again, and kept for the next frame"),
    ("#ff3b30", "Drawn again, and not kept"),
];

fn swing(from: Style, to: Style) -> Animator {
    Animator::new([
        Animation::new([Keyframe::new(0.0, from), Keyframe::new(1.0, to)])
            .duration(1200)
            .direction(Direction::Alternate),
    ])
    .duration(1200)
    .repeat(Repeat::Infinite)
}

fn pose(x: f32, degrees: f32) -> Style {
    style! {
        transform: Transform::new([
            Translate::x(Length::px(x)),
            Rotate::z(Angle::deg(degrees)),
        ]),
    }
}

/// Two cards with a surface each. One of them changes in a way of your
/// choice while the overlay tells what happens to every surface.
#[component]
pub fn SurfaceCards(show_surfaces: &Binding<bool>) -> RsxNode {
    let (theme, _) = use_theme();
    let change = use_state(|| COUNTS);
    let ticks = use_state(|| 0_u32);
    {
        let ticks = ticks.clone();
        use_interval(
            change.get() == COUNTS,
            Duration::from_millis(400),
            move || ticks.update(|ticks| *ticks += 1),
        );
    }
    let animator = match change.get() {
        MOVES => Some(swing(pose(-10.0, -3.0), pose(10.0, 3.0))),
        FADES => Some(swing(
            style! { opacity: Opacity::new(0.95) },
            style! { opacity: Opacity::new(0.35) },
        )),
        _ => None,
    };
    let cards = CARDS
        .iter()
        .enumerate()
        .map(|(index, &(title, value))| {
            let value = if index == 0 {
                value + ticks.get()
            } else {
                value
            };
            rsx! {
                <Element key={title} style={{
                    flex: flex().basis(Length::px(300.0)),
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.xs,
                    padding: Padding::uniform(theme.spacing.lg),
                    background: theme.color.layer.raised.clone(),
                    border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                    border_radius: theme.radius.md,
                    opacity: 0.95,
                    animator: (index == 0).then(|| animator.clone()).flatten(),
                }}>
                    <Text style={{ color: theme.color.text.secondary.clone() }}>{title}</Text>
                    <Text style={{
                        font_size: theme.typography.size.xl,
                        font_weight: theme.typography.weight.bold,
                    }}>{value.to_string()}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    let legend = LEGEND
        .iter()
        .map(|&(color, meaning)| {
            rsx! {
                <Element key={color} style={{
                    width: Length::percent(100.0),
                    layout: Layout::flex().row(),
                    gap: theme.spacing.sm,
                }}>
                    <Element style={{
                        width: Length::px(14.0),
                        height: Length::px(14.0),
                        flex: flex().shrink(0.0),
                        border: Border::uniform(Length::px(2.0), &Color::hex(color)),
                    }} />
                    <Text>{meaning}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice
                    property="What changes on the first card"
                    options={CHANGES.to_vec()}
                    selected={change.get()}
                    on_pick={pick(&change)}
                />
            </Settings>
            <Switch label="Outline the surfaces" binding={show_surfaces.clone()} />
            <Element style={{
                width: Length::percent(100.0),
                // Room around the cards, as a container clips what leaves it.
                height: Length::px(148.0),
                layout: Layout::flex()
                    .row()
                    .justify_content(JustifyContent::SpaceEvenly)
                    .align(Align::Center),
            }}>
                {cards}
            </Element>
            {legend}
        </Example>
    }
}
