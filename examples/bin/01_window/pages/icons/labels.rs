use crate::doc::{Container, Example};
use crate::rfgui::style::{Align, Border, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::material_symbol::{CloudIcon, SearchIcon, StarIcon};
use crate::rfgui_components::{Button, use_theme};

#[component]
pub fn Labels() -> RsxNode {
    let (theme, _) = use_theme();
    let row = |icon: RsxNode, label: &str| {
        rsx! {
            <Element style={{
                layout: Layout::flow().row().no_wrap().align(Align::Center),
                gap: theme.spacing.sm,
                padding: Padding::uniform(theme.spacing.sm).x(theme.spacing.md),
                border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                border_radius: theme.radius.md,
            }}>
                {icon}
                <Text>{label.to_string()}</Text>
            </Element>
        }
    };
    rsx! {
        <Example>
            <Container layout={Layout::flow().row().wrap().align(Align::Center)} gap={theme.spacing.md}>
                {row(rsx! { <SearchIcon style={{ font_size: 20 }} /> }, "Search")}
                {row(rsx! {
                    <StarIcon style={{ font_size: 20, color: theme.color.warning.base.clone() }} />
                }, "Favorites")}
                <Button start_icon={rsx! { <CloudIcon style={{ font_size: 18 }} /> }}>Upload</Button>
            </Container>
        </Example>
    }
}
