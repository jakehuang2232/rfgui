//! What a menu offers, wherever it is shown: in the menu bar of the system or
//! of a window, or as a context menu.
use super::{DefaultShortcut, EventMeta, EventViewport, Shortcut};
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

/// The entries of a menu, in order. Build it from scratch in every render; a
/// clone is cheap.
///
/// ```
/// use rfgui::platform::Key;
/// use rfgui::ui::{Menu, MenuItem, Shortcut, StandardItem};
///
/// let file = Menu::new()
///     .item(
///         MenuItem::new("Open…")
///             .shortcut(Shortcut::primary(Key::KeyO))
///             .on_select(|_| println!("open")),
///     )
///     .separator()
///     .item(MenuItem::standard(StandardItem::Close));
/// let bar = Menu::new().submenu("File", file);
/// ```
///
/// [`App::menu_bar`](crate::app::App::menu_bar) gives a window its menu bar.
#[derive(Clone, Default, PartialEq)]
pub struct Menu(Rc<Vec<MenuEntry>>);

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MenuEntry {
    Item(MenuItem),
    Submenu { label: Rc<str>, menu: Menu },
    Separator,
}

impl Menu {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn item(self, item: MenuItem) -> Self {
        self.with(MenuEntry::Item(item))
    }

    pub fn submenu(self, label: impl Into<Rc<str>>, menu: Menu) -> Self {
        let label = label.into();
        self.with(MenuEntry::Submenu { label, menu })
    }

    pub fn separator(self) -> Self {
        self.with(MenuEntry::Separator)
    }

    fn with(mut self, entry: MenuEntry) -> Self {
        Rc::make_mut(&mut self.0).push(entry);
        self
    }

    pub fn entries(&self) -> &[MenuEntry] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The items in the order the user reads them, those of submenus
    /// included. The place in here names an item to
    /// [`Viewport::dispatch_app_menu`](crate::view::Viewport::dispatch_app_menu).
    pub fn items(&self) -> Vec<&MenuItem> {
        fn collect<'a>(menu: &'a Menu, items: &mut Vec<&'a MenuItem>) {
            for entry in menu.entries() {
                match entry {
                    MenuEntry::Item(item) => items.push(item),
                    MenuEntry::Submenu { menu, .. } => collect(menu, items),
                    MenuEntry::Separator => {}
                }
            }
        }
        let mut items = Vec::new();
        collect(self, &mut items);
        items
    }

    /// The same menu, without the standard items that have nothing to do.
    pub(crate) fn disable_idle(&self, has_effect: &impl Fn(StandardItem) -> bool) -> Menu {
        let entries = self.0.iter().map(|entry| match entry {
            MenuEntry::Item(item) => {
                let mut item = item.clone();
                item.enabled &= item.standard.is_none_or(has_effect);
                MenuEntry::Item(item)
            }
            MenuEntry::Submenu { label, menu } => MenuEntry::Submenu {
                label: label.clone(),
                menu: menu.disable_idle(has_effect),
            },
            MenuEntry::Separator => MenuEntry::Separator,
        });
        Self(Rc::new(entries.collect()))
    }

    /// Whether both look the same. `==` also compares the handlers, which are
    /// new in each render.
    pub fn looks_like(&self, other: &Menu) -> bool {
        self.0.len() == other.0.len()
            && self.0.iter().zip(&*other.0).all(|pair| match pair {
                (MenuEntry::Item(a), MenuEntry::Item(b)) => a.looks_like(b),
                (
                    MenuEntry::Submenu { label, menu },
                    MenuEntry::Submenu {
                        label: other_label,
                        menu: other_menu,
                    },
                ) => label == other_label && menu.looks_like(other_menu),
                (MenuEntry::Separator, MenuEntry::Separator) => true,
                _ => false,
            })
    }
}

impl fmt::Debug for Menu {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&*self.0).finish()
    }
}

/// What a menu item gets when the user picks it.
#[derive(Debug)]
pub struct MenuEvent {
    pub viewport: EventViewport,
}

type Handler = Rc<RefCell<dyn FnMut(&mut MenuEvent)>>;

/// Something to pick in a [`Menu`].
#[derive(Clone)]
pub struct MenuItem {
    label: Rc<str>,
    shortcut: Option<Shortcut>,
    enabled: bool,
    checked: Option<bool>,
    standard: Option<StandardItem>,
    on_select: Option<Handler>,
}

impl MenuItem {
    pub fn new(label: impl Into<Rc<str>>) -> Self {
        Self {
            label: label.into(),
            shortcut: None,
            enabled: true,
            checked: None,
            standard: None,
            on_select: None,
        }
    }

    /// An item the engine carries out. It has an English label, see
    /// [`Self::label`], and the keys of the system.
    pub fn standard(item: StandardItem) -> Self {
        Self {
            standard: Some(item),
            ..Self::new(item.english())
        }
    }

    /// Replace the label, for a standard item in another language.
    pub fn with_label(mut self, label: impl Into<Rc<str>>) -> Self {
        self.label = label.into();
        self
    }

    /// The keys that pick the item. In a menu bar they work without opening
    /// the menu, once no element and not [`App::shortcuts`] made use of them.
    /// A context menu only shows them.
    ///
    /// [`App::shortcuts`]: crate::app::App::shortcuts
    pub fn shortcut(mut self, shortcut: Shortcut) -> Self {
        self.shortcut = Some(shortcut);
        self
    }

    /// Show the item without letting the user pick it. A standard item is
    /// also disabled while there is nothing it could do.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Show whether what the item stands for is on. Picking it does not
    /// change this.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// Runs when the user picks the item, but not for a standard one.
    pub fn on_select(mut self, handler: impl FnMut(&mut MenuEvent) + 'static) -> Self {
        self.on_select = Some(Rc::new(RefCell::new(handler)));
        self
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    /// What the app set. A standard item can be disabled all the same.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// `None` for an item that is neither on nor off.
    pub fn is_checked(&self) -> Option<bool> {
        self.checked
    }

    pub fn standard_item(&self) -> Option<StandardItem> {
        self.standard
    }

    /// The keys to show next to the item, with those of `keys` for a standard
    /// one.
    pub fn shown_shortcut(&self, keys: &DefaultShortcut) -> Option<Shortcut> {
        let standard = || self.standard?.shortcuts(keys).first().copied();
        self.shortcut.or_else(standard)
    }

    /// The keys that pick the item in a menu bar. Those that edit work
    /// everywhere, so the menu leaves them alone.
    pub(crate) fn bound_shortcuts<'a>(&'a self, keys: &'a DefaultShortcut) -> &'a [Shortcut] {
        match (&self.shortcut, self.standard) {
            (Some(shortcut), _) => std::slice::from_ref(shortcut),
            (None, Some(item)) if !item.edits() => item.shortcuts(keys),
            _ => &[],
        }
    }

    pub(crate) fn select(&self, event: &mut MenuEvent) {
        if let Some(handler) = &self.on_select {
            let _batch = crate::ui::begin_state_batch();
            crate::ui::run_callback("a menu item", || (handler.borrow_mut())(event));
        }
    }

    fn looks_like(&self, other: &MenuItem) -> bool {
        (&self.label, self.shortcut, self.enabled) == (&other.label, other.shortcut, other.enabled)
            && (self.checked, self.standard) == (other.checked, other.standard)
    }
}

impl PartialEq for MenuItem {
    fn eq(&self, other: &Self) -> bool {
        let same_handler = match (&self.on_select, &other.on_select) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same_handler && self.looks_like(other)
    }
}

impl fmt::Debug for MenuItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MenuItem")
            .field("label", &self.label)
            .field("shortcut", &self.shortcut)
            .field("enabled", &self.enabled)
            .field("checked", &self.checked)
            .field("standard", &self.standard)
            .finish_non_exhaustive()
    }
}

/// Items that mean the same in every app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StandardItem {
    /// As the keys do for the element with focus, as are the ones up to
    /// [`Self::SelectAll`].
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    /// Close the window as its close button does, see
    /// [`WindowCommand::RequestClose`](crate::platform::WindowCommand::RequestClose).
    Close,
    Minimize,
    /// Maximize the window, or give it its size back.
    Zoom,
    /// Enter or leave fullscreen.
    Fullscreen,
    /// Close every window, after asking each. A menu bar that the system
    /// shows has this without the app.
    Quit,
}

impl StandardItem {
    fn english(self) -> &'static str {
        match self {
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Cut => "Cut",
            Self::Copy => "Copy",
            Self::Paste => "Paste",
            Self::SelectAll => "Select All",
            Self::Close => "Close Window",
            Self::Minimize => "Minimize",
            Self::Zoom => "Zoom",
            Self::Fullscreen => "Full Screen",
            Self::Quit => "Quit",
        }
    }

    /// Whether the item has something to do for the element with focus, for a
    /// component that draws a menu and disables the others. The items that act
    /// on the window always count.
    pub fn has_effect(self, meta: &EventMeta<'_>) -> bool {
        let scene = meta.scene.filter(|_| self.edits());
        scene.is_none_or(|scene| {
            let focused = scene.focused_node_id();
            focused.is_some_and(|key| scene.can_edit(key, self))
        })
    }

    /// Whether it acts on the element with focus, rather than on the window.
    pub(crate) fn edits(self) -> bool {
        use StandardItem::*;
        matches!(self, Undo | Redo | Cut | Copy | Paste | SelectAll)
    }

    fn shortcuts(self, keys: &DefaultShortcut) -> &[Shortcut] {
        match self {
            Self::Undo => &keys.undo.undo,
            Self::Redo => &keys.undo.redo,
            Self::Cut => &keys.cut,
            Self::Copy => &keys.copy,
            Self::Paste => &keys.paste,
            Self::SelectAll => &keys.select_all,
            Self::Close => &keys.close,
            Self::Minimize => &keys.minimize,
            Self::Fullscreen => &keys.fullscreen,
            Self::Quit => &keys.quit,
            Self::Zoom => &[],
        }
    }
}
