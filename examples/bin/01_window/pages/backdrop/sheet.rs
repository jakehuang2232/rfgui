use crate::doc::Example;
use crate::rfgui::style::{
    Angle, Backdrop, Border, Color, Layout, Length, Opacity, Padding, Position, Rotate, Scale,
    Transform, Transition, TransitionProperty,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, use_theme};

const COLORS: [&str; 5] = ["#ef476f", "#ffd166", "#06d6a0", "#118ab2", "#8338ec"];

#[component]
pub fn Sheet() -> RsxNode {
    let (theme, _) = use_theme();
    let open = use_state(|| true);
    let is_open = open.get();
    let tiles = (0..50).map(|index: usize| {
        let color = COLORS[(index * 3 + index / 10) % COLORS.len()];
        rsx! {
            <Element key={index} style={{
                width: Length::px(48.0),
                height: Length::px(40.0),
                background: Color::hex(color),
                border_radius: theme.radius.sm,
            }} />
        }
    });
    let (opacity, scale, degrees) = if is_open {
        (1.0, 1.0, -4.0)
    } else {
        (0.0, 0.5, -40.0)
    };
    rsx! {
        <Example>
            <Button size={Some(ButtonSize::Small)} on_click={move |_| open.update(|open| *open = !*open)}>
                {if is_open { "Put the note away" } else { "Bring the note back" }}
            </Button>
            <Element style={{
                width: Length::px(552.0),
                max_width: Length::percent(100.0),
                height: Length::px(232.0),
                layout: Layout::flow().row().wrap(),
                gap: theme.spacing.sm,
            }}>
                {tiles.collect::<Vec<_>>()}
                <Element style={{
                    position: Position::absolute().left(Length::px(130.0)).top(Length::px(50.0)),
                    width: Length::px(280.0),
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.xs,
                    padding: Padding::uniform(theme.spacing.lg),
                    background: Color::rgba(255, 255, 255, 110),
                    border: Border::uniform(Length::px(1.0), &Color::rgba(255, 255, 255, 140)),
                    border_radius: theme.radius.lg,
                    color: Color::hex("#101820"),
                    backdrop: Backdrop::blur(Length::px(20.0)),
                    opacity: Opacity::new(opacity),
                    transform: Transform::new([
                        Rotate::z(Angle::deg(degrees)),
                        Scale::uniform(scale),
                    ]),
                    transition: [
                        Transition::new(TransitionProperty::Opacity, 500),
                        Transition::new(TransitionProperty::Transform, 500),
                    ],
                    ignore_pointer: !is_open,
                }}>
                    <Text style={{
                        font_size: theme.typography.size.lg,
                        font_weight: theme.typography.weight.bold,
                    }}>Do not forget</Text>
                    <Text>Water the plants, and call the plumber about the kitchen.</Text>
                </Element>
            </Element>
        </Example>
    }
}
