use crate::doc::Example;
use crate::rfgui::style::{
    Backdrop, Layout, Length, Padding, Position, Transition, TransitionProperty,
};
use crate::rfgui::ui::{RsxNode, component, rsx};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const QUESTIONS: [(&str, &str); 3] = [
    ("The largest planet?", "Jupiter"),
    ("Hearts of an octopus?", "Three"),
    ("Seven times eight?", "56"),
];

#[component]
pub fn Hidden() -> RsxNode {
    let (theme, _) = use_theme();
    let cards = QUESTIONS.map(|(question, answer)| {
        rsx! {
            <Element key={question} style={{
                width: Length::px(190.0),
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.sm,
                padding: Padding::uniform(theme.spacing.md),
                background: theme.color.layer.raised.clone(),
                border_radius: theme.radius.md,
            }}>
                <Text style={{ color: theme.color.text.secondary.clone() }}>{question}</Text>
                <Element style={{ width: Length::percent(100.0) }}>
                    <Text style={{
                        color: theme.color.primary.base.clone(),
                        font_size: theme.typography.size.xl,
                        font_weight: theme.typography.weight.bold,
                    }}>{answer}</Text>
                    <Element style={{
                        position: Position::absolute()
                            .left(Length::Zero)
                            .top(Length::Zero)
                            .right(Length::Zero)
                            .bottom(Length::Zero),
                        backdrop: Backdrop::blur(Length::px(18.0)),
                        transition: Transition::new(TransitionProperty::Backdrop, 350),
                        hover: { backdrop: Backdrop::blur(Length::Zero) },
                    }} />
                </Element>
            </Element>
        }
    });
    rsx! {
        <Example>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap(),
                gap: theme.spacing.md,
            }}>
                {cards.to_vec()}
            </Element>
        </Example>
    }
}
