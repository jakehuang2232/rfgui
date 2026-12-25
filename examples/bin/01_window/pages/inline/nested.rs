use crate::doc::{Amount, Example, Settings};
use crate::rfgui::style::{Border, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Element;
use crate::rfgui_components::use_theme;

/// A highlight inside a highlight, both longer than a line.
#[component]
pub fn Nested() -> RsxNode {
    let (theme, _) = use_theme();
    let width = use_state(|| 420.0_f64);
    rsx! {
        <Example>
            <Settings>
                <Amount property="container width" unit=" px" min={200.0} max={640.0} binding={width.binding()} />
            </Settings>
            <Element style={{
                width: Length::px(width.get().round() as f32),
                max_width: Length::percent(100.0),
                layout: Layout::Inline,
                line_height: 2.0,
                padding: Padding::uniform(theme.spacing.md),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                "The museum opens at nine. "
                <Element style={{
                    padding: Padding::uniform(Length::px(3.0)).x(Length::px(10.0)),
                    background: theme.color.secondary.base.clone(),
                    color: theme.color.secondary.on.clone(),
                    border_radius: theme.radius.md,
                }}>
                    "Tickets are sold at the north entrance until one hour before closing, "
                    <Element style={{
                        padding: Padding::uniform(Length::px(1.0)).x(Length::px(8.0)),
                        background: theme.color.primary.base.clone(),
                        color: theme.color.primary.on.clone(),
                        border_radius: theme.radius.sm,
                    }}>
                        except on the first Sunday of the month
                    </Element>
                    ", when everyone gets in for free"
                </Element>
                " and the garden stays open until sunset."
            </Element>
        </Example>
    }
}
