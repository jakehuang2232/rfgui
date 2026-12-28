use crate::doc::{Container, Example};
use crate::rfgui::style::{Align, Border, Cursor, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// A card that reacts to the pointer, with a button that does so as well.
#[component]
pub fn Hovering() -> RsxNode {
    let (theme, _) = use_theme();
    rsx! {
        <Example>
            <Container layout={Layout::flow().row()}>
                <Element style={{
                    width: Length::px(300.0),
                    max_width: Length::percent(100.0),
                    layout: Layout::flow().column().no_wrap().align(Align::Start),
                    gap: theme.spacing.md,
                    padding: Padding::uniform(theme.spacing.lg),
                    background: theme.color.layer.surface.clone(),
                    border: Border::uniform(Length::px(2.0), theme.color.border.as_ref()),
                    border_radius: theme.radius.lg,
                    hover: {
                        border: Border::uniform(Length::px(2.0), theme.color.primary.base.as_ref()),
                    },
                }}>
                    <Text>Point at the card, then at the button</Text>
                    <Element style={{
                        padding: Padding::uniform(theme.spacing.sm).x(theme.spacing.md),
                        background: theme.color.layer.raised.clone(),
                        border_radius: theme.radius.md,
                        cursor: Cursor::Pointer,
                        hover: {
                            background: theme.color.primary.base.clone(),
                            color: theme.color.primary.on.clone(),
                        },
                    }}>
                        <Text>A button</Text>
                    </Element>
                </Element>
            </Container>
        </Example>
    }
}
