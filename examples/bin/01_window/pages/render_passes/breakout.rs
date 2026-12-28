//! The game with everything around it: these are ordinary components.

use super::canvas::{GameView, SharedGame};
use super::passes::View;
use super::rules::Phase;
use crate::doc::{Choice, Example, pick, use_narrow_window};
use crate::rfgui::style::{
    Align, Border, Color, JustifyContent, Layout, Length, Padding, Position,
};
use crate::rfgui::ui::{Binding, ClickEvent, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};

const VIEWS: [View; 4] = [
    View::Finished,
    View::ShadowMap,
    View::Reflection,
    View::Glow,
];

#[component]
pub fn Breakout(animation_on: &Binding<bool>) -> RsxNode {
    let (theme, _) = use_theme();
    let game = use_state(SharedGame::new).get();
    let status = {
        let game = game.clone();
        use_state(move || game.0.borrow().status)
    };
    let view = use_state(|| 0_usize);
    let now = status.get();
    // The message stays clear of the paddle.
    let (height, message_top, message_gap) = if use_narrow_window() {
        (220.0, 44.0, theme.spacing.sm)
    } else {
        (440.0, 58.0, theme.spacing.md)
    };

    let play = {
        let (game, status) = (game.clone(), status.clone());
        move |_: &mut ClickEvent| {
            game.0.borrow_mut().play();
            status.set(game.0.borrow().status);
        }
    };
    let pause = {
        let (game, status) = (game.clone(), status.clone());
        move |_: &mut ClickEvent| {
            game.0.borrow_mut().toggle_pause();
            status.set(game.0.borrow().status);
        }
    };
    let is_running = matches!(now.phase, Phase::Serving | Phase::Playing);
    let message = match now.phase {
        _ if !animation_on.get() => Some(String::from("Turn animations on in the Inspector")),
        _ if now.is_paused => Some(String::from("Paused")),
        Phase::Title => Some(String::from("Break all the bricks")),
        Phase::Over => Some(format!("Game over: {} points", now.score)),
        Phase::Serving => Some(String::from("Click to send off the ball")),
        Phase::Playing => None,
    };
    let button = (!is_running && animation_on.get()).then(|| {
        let label = if now.phase == Phase::Over {
            "Play again"
        } else {
            "Play"
        };
        rsx! { <Button on_click={play}>{label}</Button> }
    });
    let message = message.map(|message| {
        rsx! {
            <Text style={{
                font_size: theme.typography.size.lg,
                font_weight: theme.typography.weight.bold,
                color: Color::hex("#ffffff"),
            }}>{message}</Text>
        }
    });
    let numbers = [
        ("Score", now.score),
        ("Balls", now.lives),
        ("Level", now.level),
    ];
    let numbers = numbers.map(|(name, number)| {
        rsx! { <Text key={name}>{format!("{name} {number}")}</Text> }
    });

    rsx! {
        <Example>
            <Choice
                property="Show"
                options={vec!["Finished picture", "Shadow map", "Reflection", "Glow"]}
                selected={view.get()}
                on_pick={pick(&view)}
            />
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(height),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                <GameView
                    game={game}
                    view={VIEWS[view.get()]}
                    status={status.binding()}
                    animation_on={animation_on.clone()}
                />
                <Element style={{
                    position: Position::absolute()
                        .left(Length::Zero)
                        .right(Length::Zero)
                        .top(Length::percent(message_top)),
                    layout: Layout::flex().column().align(Align::Center),
                    gap: message_gap,
                }}>
                    {message}
                    {button}
                </Element>
            </Element>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flex()
                    .row()
                    .justify_content(JustifyContent::SpaceBetween)
                    .align(Align::Center),
            }}>
                <Element style={{
                    layout: Layout::flow().row().wrap(),
                    gap: theme.spacing.lg,
                    padding: Padding::new().x(theme.spacing.xs),
                }}>
                    {numbers.to_vec()}
                </Element>
                <Button
                    size={Some(ButtonSize::Small)}
                    variant={Some(ButtonVariant::Outlined)}
                    disabled={!is_running}
                    on_click={pause}
                >
                    {if now.is_paused { "Resume" } else { "Pause" }}
                </Button>
            </Element>
        </Example>
    }
}
