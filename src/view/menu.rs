//! Menus drawn in the window: a menu bar, and context menus where the system
//! has none to offer. Both show a [`Menu`](crate::ui::Menu) with the same list.
mod bar;
mod control;
mod list;
mod popup;

pub use bar::MenuBar;
pub(crate) use list::corner;
pub(crate) use popup::ContextMenuSlot;

use crate::app::WindowTheme;
use crate::style::{BorderRadius, BoxShadow, Color, FontSize, Length};

/// How a menu that the engine draws looks.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuLook {
    pub text: Color,
    /// Of shortcuts and the arrows of submenus.
    pub secondary_text: Color,
    pub disabled_text: Color,
    pub background: Color,
    /// Behind the item that the pointer or the keyboard is on.
    pub highlight: Color,
    /// Of the outline and the separators.
    pub border: Color,
    pub radius: BorderRadius,
    pub item_radius: BorderRadius,
    pub shadow: BoxShadow,
    pub font_size: FontSize,
}

impl MenuLook {
    pub fn light() -> Self {
        Self {
            text: Color::rgb(31, 32, 36),
            secondary_text: Color::rgb(107, 109, 118),
            disabled_text: Color::rgb(160, 161, 167),
            background: Color::rgb(250, 250, 250),
            highlight: Color::rgba(56, 58, 66, 24),
            border: Color::rgb(213, 213, 217),
            radius: BorderRadius::uniform(Length::px(8.)),
            item_radius: BorderRadius::uniform(Length::px(4.)),
            shadow: BoxShadow::new()
                .color(Color::rgba(0, 0, 0, 70))
                .offset_y(4.)
                .blur(12.),
            font_size: FontSize::px(14.),
        }
    }

    pub fn dark() -> Self {
        Self {
            text: Color::rgb(230, 230, 234),
            secondary_text: Color::rgb(162, 164, 173),
            disabled_text: Color::rgb(115, 117, 126),
            background: Color::rgb(43, 44, 49),
            highlight: Color::rgba(255, 255, 255, 14),
            border: Color::rgb(69, 71, 79),
            shadow: BoxShadow::new()
                .color(Color::rgba(0, 0, 0, 120))
                .offset_y(4.)
                .blur(12.),
            ..Self::light()
        }
    }

    /// The one that goes with the system.
    pub fn of(theme: WindowTheme) -> Self {
        match theme {
            WindowTheme::Dark => Self::dark(),
            _ => Self::light(),
        }
    }
}

#[cfg(test)]
mod tests;
