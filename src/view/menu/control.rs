//! What is open and highlighted, and how the keys change that.
use crate::platform::Key;
use crate::ui::{
    Binding, EventMeta, EventViewport, KeyDownEvent, Menu, MenuEntry, MenuItem, Modifiers, NodeRef,
    StandardItem, use_node_ref, use_state, use_timeout, use_viewport, use_viewport_pointer_down,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// How long the pointer may cross other items on its way to a submenu.
const SUBMENU_DELAY: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Opened {
    /// The highlighted entry of each level that shows, of which all but the
    /// last are open submenus. Those of a bar are its first level.
    pub path: Vec<Option<usize>>,
    /// Items that had nothing to do when the menu opened.
    pub idle: Rc<Vec<StandardItem>>,
    /// Whether the window had the focus, so that losing it closes the menu.
    pub focused: bool,
}

/// A press inside the menu, which must not close it.
type Inside = Rc<Cell<bool>>;

#[derive(Clone, PartialEq)]
pub(super) struct Control {
    pub opened: Binding<Option<Opened>>,
    /// The level and entry to highlight once the pointer stays there.
    waiting: Binding<Option<(usize, usize)>>,
    inside: Inside,
    /// Gets the keys while the menu is open.
    pub keys: NodeRef,
    pub bar: bool,
}

/// `opened` is what shows from the start.
pub(super) fn use_control(bar: bool, opened: Option<Opened>) -> Control {
    let control = Control {
        opened: use_state(|| opened).binding(),
        waiting: use_state(|| None).binding(),
        inside: use_state(Inside::default).get(),
        keys: use_node_ref(),
        bar,
    };
    use_viewport_pointer_down({
        let control = control.clone();
        move |_| {
            if !control.inside.take() && control.opened.get_committed().is_some() {
                control.close();
            }
        }
    });
    use_timeout(control.waiting.get().is_some(), SUBMENU_DELAY, {
        let control = control.clone();
        move || {
            if let Some((level, entry)) = control.waiting.get_committed() {
                control.highlight(level, Some(entry));
            }
        }
    });
    let gone = |opened: &Opened| opened.focused && !use_viewport().is_focused();
    if control.opened.get().as_ref().is_some_and(gone) {
        control.close();
    }
    control
}

impl Control {
    pub fn open(&self, meta: &EventMeta<'_>, path: Vec<Option<usize>>) {
        use StandardItem::*;
        let mut idle = vec![Undo, Redo, Cut, Copy, Paste, SelectAll];
        idle.retain(|item| !item.has_effect(meta));
        self.waiting.set(None);
        self.opened.set(Some(Opened {
            path,
            idle: Rc::new(idle),
            focused: use_viewport().is_focused(),
        }));
        self.keys.capture_keyboard();
    }

    pub fn close(&self) {
        self.waiting.set(None);
        self.opened.set(None);
        self.keys.release_keyboard();
        if !self.bar {
            use_viewport().close_context_menu();
        }
    }

    /// Call for each press on the menu.
    pub fn press_inside(&self, meta: &mut EventMeta<'_>) {
        self.inside.set(true);
        meta.suppress_focus_change();
        meta.stop_propagation();
    }

    pub fn set_path(&self, path: Vec<Option<usize>>) {
        self.waiting.set(None);
        self.opened.update(move |opened| {
            if let Some(opened) = opened {
                opened.path = path;
            }
        });
    }

    /// Closes the submenus of this level.
    pub fn highlight(&self, level: usize, entry: Option<usize>) {
        self.waiting.set(None);
        self.opened.update(move |opened| {
            if let Some(opened) = opened.as_mut().filter(|opened| level < opened.path.len()) {
                opened.path.truncate(level);
                opened.path.push(entry);
            }
        });
    }

    /// The pointer is on this entry now. `submenu` opens with it.
    pub fn hover(&self, level: usize, entry: usize, submenu: bool) {
        let Some(opened) = self.opened.get_committed() else {
            return;
        };
        if opened.path.get(level) == Some(&Some(entry)) {
            self.waiting.set(None);
            if submenu && opened.path.len() == level + 1 {
                self.open_submenu(level, entry);
            }
        } else if opened.path.len() > level + 1 {
            self.waiting.set(Some((level, entry)));
        } else if submenu {
            self.open_submenu(level, entry);
        } else {
            self.highlight(level, Some(entry));
        }
    }

    /// The pointer left this entry.
    pub fn leave(&self, level: usize, entry: usize) {
        self.waiting.set(None);
        self.opened.update(move |opened| {
            if let Some(opened) = opened
                && opened.path.len() == level + 1
                && opened.path[level] == Some(entry)
            {
                opened.path[level] = None;
            }
        });
    }

    pub fn open_submenu(&self, level: usize, entry: usize) {
        self.highlight(level, Some(entry));
        self.opened.update(|opened| {
            if let Some(opened) = opened {
                opened.path.push(None);
            }
        });
    }

    /// `index` is the place in [`Menu::items`] of the whole menu.
    pub fn pick(&self, viewport: &mut EventViewport, index: usize, item: &MenuItem) {
        self.close();
        if self.bar {
            // The one of the app may be newer than the one drawn.
            viewport.select_menu_bar_item(index);
        } else {
            viewport.select_menu_item(item);
        }
    }

    /// Handle a key while `menu` is open.
    pub fn key_down(&self, event: &mut KeyDownEvent<'_>, menu: &Menu) {
        let Some(opened) = self.opened.get_committed() else {
            return;
        };
        let held = event.key.modifiers.keys_only();
        if held.intersects(Modifiers::CTRL | Modifiers::META) {
            return;
        }
        event.meta.mark_handled();
        event.meta.stop_propagation();
        let mut path = opened.path.clone();
        let Some(shown) = level(menu, &path) else {
            return self.close();
        };
        let (last, entries) = (path.len() - 1, shown.entries());
        let usable = |&entry: &usize| is_usable(&entries[entry], &opened.idle);
        let current = path[last].filter(|&entry| entry < entries.len());
        let next = || match current {
            Some(at) => (at + 1..entries.len()).chain(0..=at).find(usable),
            None => (0..entries.len()).find(usable),
        };
        let previous = || match current {
            Some(at) => (0..at).rev().chain((at..entries.len()).rev()).find(usable),
            None => (0..entries.len()).rfind(usable),
        };
        let titles = self.bar && last == 0;
        let key = match event.key.key {
            Key::Space | Key::NumberPadEnter => Key::Enter,
            Key::ArrowDown if titles => Key::Enter,
            Key::ArrowRight if titles => Key::ArrowDown,
            Key::ArrowLeft if titles => Key::ArrowUp,
            key => key,
        };
        match key {
            Key::ArrowDown => path[last] = next(),
            // Up in a bar keeps the title.
            Key::ArrowUp if titles && event.key.key == Key::ArrowUp => {}
            Key::ArrowUp => path[last] = previous(),
            Key::Home => path[last] = (0..entries.len()).find(usable),
            Key::End => path[last] = (0..entries.len()).rfind(usable),
            Key::Enter | Key::ArrowRight => match current.filter(usable) {
                Some(entry) if matches!(entries[entry], MenuEntry::Submenu { .. }) => {
                    path.push(None);
                    path[last + 1] = first_usable(menu, &path, &opened.idle);
                }
                Some(entry) if key == Key::Enter => {
                    if let MenuEntry::Item(item) = &entries[entry] {
                        let index = item_index(menu, &path[..last], entry);
                        self.pick(&mut event.meta.viewport(), index, item);
                    }
                    return;
                }
                _ if key == Key::ArrowRight && self.bar => {
                    path = self.other_title(menu, &opened, true)
                }
                _ => {}
            },
            Key::ArrowLeft if self.bar && last == 1 => {
                path = self.other_title(menu, &opened, false)
            }
            Key::ArrowLeft if last > 0 => {
                path.pop();
            }
            Key::Escape if last > 0 => {
                path.pop();
            }
            Key::Escape | Key::Tab | Key::F10 | Key::AltLeft => return self.close(),
            _ => {}
        }
        self.set_path(path);
    }

    /// Move from the open menu of a bar to the one of the next title.
    fn other_title(&self, menu: &Menu, opened: &Opened, forward: bool) -> Vec<Option<usize>> {
        let entries = menu.entries();
        let at = opened.path[0].unwrap_or(0);
        let usable = |&entry: &usize| is_usable(&entries[entry], &opened.idle);
        let title = if forward {
            (at + 1..entries.len()).chain(0..=at).find(usable)
        } else {
            (0..at).rev().chain((at..entries.len()).rev()).find(usable)
        };
        let submenu = title.is_some_and(|at| matches!(entries[at], MenuEntry::Submenu { .. }));
        let mut path = vec![title];
        if submenu {
            path.push(None);
            path[1] = first_usable(menu, &path, &opened.idle);
        }
        path
    }
}

/// The menu that the last level of `path` highlights an entry of.
fn level<'a>(menu: &'a Menu, path: &[Option<usize>]) -> Option<&'a Menu> {
    let (_, parents) = path.split_last()?;
    parents
        .iter()
        .try_fold(menu, |menu, entry| match menu.entries().get((*entry)?)? {
            MenuEntry::Submenu { menu, .. } => Some(menu),
            _ => None,
        })
}

pub(super) fn first_usable(
    menu: &Menu,
    path: &[Option<usize>],
    idle: &[StandardItem],
) -> Option<usize> {
    let entries = level(menu, path)?.entries();
    entries.iter().position(|entry| is_usable(entry, idle))
}

pub(super) fn is_usable(entry: &MenuEntry, idle: &[StandardItem]) -> bool {
    match entry {
        MenuEntry::Item(item) => {
            item.is_enabled()
                && item
                    .standard_item()
                    .is_none_or(|item| !idle.contains(&item))
        }
        MenuEntry::Submenu { menu, .. } => !menu.is_empty(),
        _ => false,
    }
}

/// How many items an entry stands for in [`Menu::items`].
pub(super) fn item_count(entry: &MenuEntry) -> usize {
    match entry {
        MenuEntry::Item(_) => 1,
        MenuEntry::Submenu { menu, .. } => menu.items().len(),
        _ => 0,
    }
}

fn item_index(menu: &Menu, parents: &[Option<usize>], entry: usize) -> usize {
    let mut entries = menu.entries();
    let mut index = 0;
    for parent in parents.iter().flatten() {
        index += entries[..*parent].iter().map(item_count).sum::<usize>();
        if let MenuEntry::Submenu { menu, .. } = &entries[*parent] {
            entries = menu.entries();
        }
    }
    index + entries[..entry].iter().map(item_count).sum::<usize>()
}
