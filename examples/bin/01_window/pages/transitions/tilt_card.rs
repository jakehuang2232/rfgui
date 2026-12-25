use crate::doc::Example;
use crate::rfgui::style::{
    Align, Angle, Border, BorderRadius, Color, JustifyContent, Layout, Length, Padding,
    Perspective, Rotate, Scale, Transform, Transition, TransitionProperty, Translate,
};
use crate::rfgui::ui::{RsxNode, component, rsx};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// A dark card on a dark stage, in both themes.
#[component]
pub fn TiltCard() -> RsxNode {
    let (theme, _) = use_theme();
    let shadow = theme.shadow.level_3.offset_x(0.0);
    rsx! {
        <Example>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(260.0),
                layout: Layout::flex()
                    .row()
                    .justify_content(JustifyContent::Center)
                    .align(Align::Center),
                background: Color::hex("#0b1220"),
                border_radius: theme.radius.md,
            }}>
                <Element style={{
                    width: Length::px(240.0),
                    layout: Layout::flow().column().no_wrap(),
                    gap: Length::px(10.0),
                    padding: Padding::uniform(Length::px(18.0)),
                    background: Color::hex("#050816"),
                    color: Color::hex("#94a3b8"),
                    border: Border::uniform(Length::px(1.0), &Color::hex("#1e293b")),
                    border_radius: BorderRadius::uniform(Length::px(22.0)),
                    transform: Transform::new([
                        Perspective::px(1200.0),
                        Translate::xy(Length::px(0.0), Length::px(0.0)),
                        Rotate::x(Angle::deg(0.0)).y(Angle::deg(0.0)).z(Angle::deg(0.0)),
                        Scale::uniform(1.0),
                    ]),
                    box_shadow: vec![shadow.color(Color::rgba(7, 12, 24, 210)).offset_y(18.0).blur(36.0)],
                    hover: {
                        background: Color::hex("#0f172a"),
                        border: Border::uniform(Length::px(1.0), &Color::hex("#7dd3fc")),
                        transform: Transform::new([
                            Perspective::px(1200.0),
                            Translate::xy(Length::px(0.0), Length::px(-10.0)),
                            Rotate::x(Angle::deg(20.0)).y(Angle::deg(-28.0)).z(Angle::deg(-8.0)),
                            Scale::uniform(1.06),
                        ]),
                        box_shadow: vec![shadow.color(Color::rgba(34, 211, 238, 110)).offset_y(28.0).blur(44.0)],
                    },
                    transition: [
                        Transition::new(TransitionProperty::Transform, 900).ease_in_out(),
                        Transition::new(TransitionProperty::BoxShadow, 900).ease_in_out(),
                        Transition::new(TransitionProperty::BackgroundColor, 120),
                        Transition::new(TransitionProperty::BorderColor, 120),
                    ],
                }}>
                    <Element style={{
                        width: Length::percent(100.0),
                        height: Length::px(10.0),
                        background: Color::hex("#22d3ee"),
                        border_radius: BorderRadius::uniform(Length::px(5.0)),
                    }} />
                    <Text style={{ color: Color::hex("#e2e8f0"), font_size: theme.typography.size.lg }}>Night flight</Text>
                    <Text>Seat 14A, by the window</Text>
                </Element>
            </Element>
        </Example>
    }
}
