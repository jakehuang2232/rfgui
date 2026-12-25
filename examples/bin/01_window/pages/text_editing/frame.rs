use crate::rfgui::style::{Border, Color, ColorLike, Layout, Length, Padding};
use crate::rfgui::ui::{FocusRing, RsxNode, component, rsx};
use crate::rfgui::view::Element;
use crate::rfgui_components::use_theme;

/// The look of a field, around the text area that does the work. It also shows
/// the focus of the text area.
#[component]
pub fn Frame(height: Option<Length>, children: Vec<RsxNode>) -> RsxNode {
    let (theme, _) = use_theme();
    let [red, green, blue, alpha] = theme.color.primary.base.to_rgba_u8();
    let ring = FocusRing::new(Color::rgba(red, green, blue, alpha), 2);
    rsx! {
        <Element
            focus_within_ring={ring}
            style={{
                width: Length::percent(100.0),
                height: height,
                layout: Layout::flex().column(),
                padding: Padding::uniform(theme.spacing.sm),
                background: theme.color.background.base.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                border_radius: theme.radius.md,
            }}
        >
            {children}
        </Element>
    }
}
