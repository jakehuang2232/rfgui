use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{
    Align, Border, Layout, Length, Padding, Position, Transform, Transition, TransitionProperty,
    Translate,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, use_theme};

const WAYS: [&str; 2] = ["height", "transform"];
/// Covers the first two lines of the letter.
const HEIGHT: f32 = 54.0;
const DURATION: u32 = 600;

const LETTER: &str = "The ferry leaves at noon and takes about two hours. There is a café on the upper deck, and from the stern you can watch the town getting smaller. On the island, turn left at the lighthouse and follow the path along the cliffs. After the second gate you will see the house with the green shutters. The key is under the third pot.";

/// A notice above a letter, which either makes room for it or gets covered.
#[component]
pub fn Notice() -> RsxNode {
    let (theme, _) = use_theme();
    let way = use_state(|| 0_usize);
    let open = use_state(|| false);
    let is_open = open.get();
    let has_transform = way.get() == 1;
    let words = rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::px(HEIGHT),
            layout: Layout::flex().row().align(Align::Center),
            padding: Padding::uniform(Length::Zero).x(theme.spacing.md),
            background: theme.color.primary.base.clone(),
            color: theme.color.primary.on.clone(),
        }}>
            <Text>The ferry at noon has been cancelled.</Text>
        </Element>
    };
    let notice = if has_transform {
        let y = if is_open { 0.0 } else { -HEIGHT };
        rsx! {
            <Element key="transform" style={{
                position: Position::absolute()
                    .left(Length::Zero)
                    .top(Length::Zero)
                    .right(Length::Zero),
                height: Length::px(HEIGHT),
                transform: Transform::new([Translate::xy(Length::Zero, Length::px(y))]),
                transition: [Transition::new(TransitionProperty::Transform, DURATION).ease_in_out()],
            }}>
                {words}
            </Element>
        }
    } else {
        rsx! {
            <Element key="height" style={{
                width: Length::percent(100.0),
                height: if is_open { Length::px(HEIGHT) } else { Length::Zero },
                transition: [Transition::new(TransitionProperty::Height, DURATION).ease_in_out()],
            }}>
                {words}
            </Element>
        }
    };
    let letter = rsx! {
        <Element key="letter" style={{
            width: Length::percent(100.0),
            padding: Padding::uniform(theme.spacing.md),
            line_height: 1.5,
        }}>
            <Text>{LETTER}</Text>
        </Element>
    };
    // Whatever is on top comes last.
    let parts = if has_transform {
        vec![letter, notice]
    } else {
        vec![notice, letter]
    };
    rsx! {
        <Example>
            <Settings>
                <Choice property="What moves the notice" options={WAYS.to_vec()} selected={way.get()} on_pick={pick(&way)} />
            </Settings>
            <Button size={Some(ButtonSize::Small)} on_click={move |_| open.update(|open| *open = !*open)}>
                {if is_open { "Hide the notice" } else { "Show the notice" }}
            </Button>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(188.0),
                layout: Layout::flow().column().no_wrap(),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                {parts}
            </Element>
        </Example>
    }
}
