use crate::use_theme;
use rfgui::style::{BorderRadius, ColorLike};
use rfgui::ui::{RsxNode, component, rsx};
use rfgui::view::{self, ElementStylePropSchema, MenuLook};

/// The menu bar of the app in the colors of the theme, see
/// [`App::menu_bar`](rfgui::app::App::menu_bar). Shows nothing where the
/// system draws it, as macOS does, so it can always be there, for example in a
/// [`TitleBar`](crate::TitleBar).
///
/// Alt or F10 moves the keyboard here, the arrows choose and Escape leaves.
#[component]
pub fn MenuBar(style: &Option<ElementStylePropSchema>) -> RsxNode {
    let theme = use_theme().0;
    let colors = &theme.color;
    let plain = |color: &dyn ColorLike| color.to_style_color().to_color();
    let look = MenuLook {
        text: plain(&*colors.text.primary),
        secondary_text: plain(&*colors.text.secondary),
        disabled_text: plain(&*colors.text.disabled),
        background: plain(&*colors.layer.raised),
        highlight: plain(&*theme.component.select.option_hover_background),
        border: plain(&*colors.border),
        radius: BorderRadius::uniform(theme.radius.md),
        item_radius: BorderRadius::uniform(theme.radius.sm),
        shadow: theme.shadow.level_2,
        font_size: theme.typography.size.sm,
    };
    rsx! { <view::MenuBar look={look} style={style.clone()}/> }
}
