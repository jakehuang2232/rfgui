use crate::doc::{Amount, Container, Example, Settings};
use crate::rfgui::style::{ColorLike, Layout, Length, Opacity, Position};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// Two overlapping squares, faded as a group and one by one.
#[component]
pub fn OpacityDemo() -> RsxNode {
    let (theme, _) = use_theme();
    let amount = use_state(|| 50.0_f64);
    let faded = Opacity::new(amount.get() as f32 / 100.0);
    let square = |color: &Box<dyn ColorLike>, at: f32, opacity: Opacity| {
        rsx! {
            <Element style={{
                position: Position::absolute().top(Length::px(at)).left(Length::px(at)),
                width: Length::px(80.0),
                height: Length::px(80.0),
                background: color.clone(),
                border_radius: theme.radius.md,
                opacity: opacity,
            }} />
        }
    };
    let squares = |label: &str, group: Opacity, each: Opacity| {
        rsx! {
            <Element style={{
                width: Length::px(200.0),
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.sm,
            }}>
                <Text>{label.to_string()}</Text>
                <Element style={{
                    width: Length::px(120.0),
                    height: Length::px(120.0),
                    opacity: group,
                }}>
                    {square(&theme.color.primary.base, 0.0, each)}
                    {square(&theme.color.warning.base, 40.0, each)}
                </Element>
            </Element>
        }
    };
    let opaque = Opacity::new(1.0);
    rsx! {
        <Example>
            <Settings>
                <Amount property="opacity" unit="%" min={0.0} max={100.0} binding={amount.binding()} />
            </Settings>
            <Container layout={Layout::flow().row().wrap()}>
                {squares("On the parent", faded, opaque)}
                {squares("On each child", opaque, faded)}
            </Container>
        </Example>
    }
}
