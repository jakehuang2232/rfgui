//! Menus drawn in the window: a menu bar and context menus. Both show a
//! [`Menu`](rfgui::ui::Menu) with the same list.
mod bar;
mod context;
mod control;
mod list;

pub use bar::MenuBar;
pub use context::ContextMenu;
