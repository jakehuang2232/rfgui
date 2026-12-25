use crate::doc::{Container, Example};
use crate::rfgui::style::{
    Animation, Animator, Border, FillMode, Keyframe, Layout, Length, Opacity, Padding, Transform,
    Translate,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, use_theme};
use crate::showcase::demo_animator;
use rfgui::style;

const CARDS: [&str; 4] = ["Monday", "Tuesday", "Wednesday", "Thursday"];

#[component]
pub fn Appearing(animation_on: bool) -> RsxNode {
    let (theme, _) = use_theme();
    let shown = use_state(|| false);
    let is_shown = shown.get();
    let at = |opacity: f32, y: f32| {
        style! {
            opacity: Opacity::new(opacity),
            transform: Transform::new([Translate::xy(Length::px(0.0), Length::px(y))]),
        }
    };
    let cards = CARDS.iter().enumerate().map(|(index, &day)| {
        let entrance = Animator::new([Animation::new([
            Keyframe::new(0.0, at(0.0, 24.0)),
            Keyframe::new(1.0, at(1.0, 0.0)),
        ])])
        .duration(350)
        .delay(index as i32 * 90)
        .ease_out()
        .fill_mode(FillMode::Both);
        rsx! {
            <Element key={day} style={{
                width: Length::px(110.0),
                padding: Padding::uniform(theme.spacing.md),
                background: theme.color.layer.surface.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                border_radius: theme.radius.md,
                animator: demo_animator(animation_on, entrance),
            }}>
                <Text>{day}</Text>
            </Element>
        }
    });
    let cards = is_shown.then(|| cards.collect::<Vec<_>>());
    rsx! {
        <Example>
            <Button size={Some(ButtonSize::Small)} on_click={move |_| shown.update(|shown| *shown = !*shown)}>
                {if is_shown { "Take the days away" } else { "Bring in the days" }}
            </Button>
            <Container layout={Layout::flow().row()}>
                // Keeps its room while it is empty.
                <Element style={{
                    width: Length::percent(100.0),
                    height: Length::px(76.0),
                    layout: Layout::flow().row().no_wrap(),
                    gap: theme.spacing.sm,
                }}>
                    {cards.unwrap_or_default()}
                </Element>
            </Container>
        </Example>
    }
}
