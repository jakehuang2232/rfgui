//! Context menus, and the menu bar at the top of the screen. The bar shows the
//! menu of the window that has the keyboard, next to the menus every macOS app
//! is expected to have. Without those Cmd+Q, Cmd+W, Cmd+M and Cmd+H do nothing,
//! and neither do the editing keys in the panels of the system.
use super::view::RfguiView;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOn, NSEventModifierFlags, NSMenu, NSMenuItem,
    NSRunningApplication,
};
use objc2_foundation::{NSPoint, NSProcessInfo, NSString};
use rfgui::platform::{ContextMenuRequest, Key, Modifiers};
use rfgui::ui::{DefaultShortcut, Menu, MenuEntry, MenuItem, Shortcut, StandardItem};
use std::cell::Cell;

/// What AppKit calls on the first responder, so that a panel of the system can
/// answer instead of the view.
pub(super) fn edit_actions() -> [(StandardItem, Sel); 6] {
    [
        (StandardItem::Undo, sel!(undo:)),
        (StandardItem::Redo, sel!(redo:)),
        (StandardItem::Cut, sel!(cut:)),
        (StandardItem::Copy, sel!(copy:)),
        (StandardItem::Paste, sel!(paste:)),
        (StandardItem::SelectAll, sel!(selectAll:)),
    ]
}

const COMMAND: NSEventModifierFlags = NSEventModifierFlags::Command;

thread_local! {
    /// The view whose menu shows, or none for the menus every app has. Unset
    /// when an app has made a menu bar without the engine.
    static SHOWN: Cell<Option<Option<*const RfguiView>>> = const { Cell::new(None) };
}

/// Keep the menu of a window, and show it if the window has the keyboard.
pub(super) fn set(view: &RfguiView, menu: &Menu, keys: &DefaultShortcut) {
    view.set_menu(menu.clone(), keys.clone());
    let key = view.window().is_some_and(|window| window.isKeyWindow());
    if key || SHOWN.get() == Some(Some(std::ptr::from_ref(view))) {
        install(
            &NSApplication::sharedApplication(view.mtm()),
            view.mtm(),
            Some(view),
        );
    }
}

/// The window of this view has the keyboard now.
pub(super) fn show(view: &RfguiView) {
    // A dialog leaves the menu of its owner in place.
    if view.menu().0.is_empty() && view.window().is_some_and(|w| w.parentWindow().is_some()) {
        return;
    }
    if SHOWN
        .get()
        .is_some_and(|shown| shown != Some(std::ptr::from_ref(view)))
    {
        install(
            &NSApplication::sharedApplication(view.mtm()),
            view.mtm(),
            Some(view),
        );
    }
}

/// The window of this view closes.
pub(super) fn forget(view: &RfguiView) {
    if SHOWN.get() == Some(Some(std::ptr::from_ref(view))) {
        install(
            &NSApplication::sharedApplication(view.mtm()),
            view.mtm(),
            None,
        );
    }
}

pub(super) fn install(app: &NSApplication, mtm: MainThreadMarker, view: Option<&RfguiView>) {
    let (menu, keys) =
        view.map_or_else(|| (Menu::new(), DefaultShortcut::apple()), RfguiView::menu);
    let has = |wanted| (menu.items().iter()).any(|item| item.standard_item() == Some(wanted));
    let bar = NSMenu::new(mtm);
    let (app_menu, services) = app_menu(mtm);
    let holder = NSMenuItem::new(mtm);
    holder.setSubmenu(Some(&app_menu));
    bar.addItem(&holder);
    fill(&bar, &menu, &mut 0, &|item, index| {
        bar_item(mtm, item, &keys, view, index)
    });
    if !has(StandardItem::Copy) {
        // After the menu of the app that stands for its files.
        let place = bar.numberOfItems().min(2);
        bar.insertItem_atIndex(&edit_menu(mtm, &keys), place);
    }
    if !has(StandardItem::Minimize) {
        let holder = window_menu(mtm, &keys, !has(StandardItem::Close));
        bar.addItem(&holder);
        app.setWindowsMenu(holder.submenu().as_deref());
    }
    app.setServicesMenu(Some(&services));
    app.setMainMenu(Some(&bar));
    SHOWN.set(Some(view.map(std::ptr::from_ref)));
}

/// Returns the menu and the one for the services of other apps in it.
fn app_menu(mtm: MainThreadMarker) -> (Retained<NSMenu>, Retained<NSMenu>) {
    // A bundle's name, or the name of a plain executable.
    let name = NSRunningApplication::currentApplication()
        .localizedName()
        .unwrap_or_else(|| NSProcessInfo::processInfo().processName());
    let menu = NSMenu::new(mtm);
    let about = sel!(orderFrontStandardAboutPanel:);
    menu.addItem(&item(mtm, &format!("About {name}"), Some(about), ""));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let services = item(mtm, "Services", None, "");
    let services_menu = NSMenu::new(mtm);
    services.setSubmenu(Some(&services_menu));
    menu.addItem(&services);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&item(mtm, &format!("Hide {name}"), Some(sel!(hide:)), "h"));
    let others = item(mtm, "Hide Others", Some(sel!(hideOtherApplications:)), "h");
    others.setKeyEquivalentModifierMask(COMMAND | NSEventModifierFlags::Option);
    menu.addItem(&others);
    let all = sel!(unhideAllApplications:);
    menu.addItem(&item(mtm, "Show All", Some(all), ""));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let quit = format!("Quit {name}");
    menu.addItem(&item(mtm, &quit, Some(sel!(terminate:)), "q"));
    (menu, services_menu)
}

fn edit_menu(mtm: MainThreadMarker, keys: &DefaultShortcut) -> Retained<NSMenuItem> {
    use StandardItem::*;
    let menu = [Undo, Redo].map(MenuItem::standard).into_iter();
    let menu = menu.fold(Menu::new(), Menu::item).separator();
    let rest = [Cut, Copy, Paste, SelectAll].map(MenuItem::standard);
    submenu(mtm, "Edit", &rest.into_iter().fold(menu, Menu::item), keys)
}

fn window_menu(mtm: MainThreadMarker, keys: &DefaultShortcut, close: bool) -> Retained<NSMenuItem> {
    use StandardItem::*;
    let menu = [Minimize, Zoom].map(MenuItem::standard).into_iter();
    let menu = menu.fold(Menu::new(), Menu::item);
    let menu = match close {
        true => menu.item(MenuItem::standard(Close)),
        false => menu,
    };
    submenu(mtm, "Window", &menu, keys)
}

/// One of the menus every app has, whose items need no view.
fn submenu(
    mtm: MainThreadMarker,
    title: &str,
    menu: &Menu,
    keys: &DefaultShortcut,
) -> Retained<NSMenuItem> {
    let native = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    fill(&native, menu, &mut 0, &|item, index| {
        bar_item(mtm, item, keys, None, index)
    });
    let holder = item(mtm, title, None, "");
    holder.setSubmenu(Some(&native));
    holder
}

/// Open a context menu, and return once it is closed.
pub(super) fn pop_up(view: &RfguiView, request: &ContextMenuRequest) {
    let (x, y) = request.position;
    context_menu(view, &request.menu).popUpMenuPositioningItem_atLocation_inView(
        None,
        NSPoint::new(x.into(), y.into()),
        Some(view),
    );
}

/// The viewport carries out every item, also those AppKit knows. The keys do
/// not show here, as in the menus of the system.
pub(super) fn context_menu(view: &RfguiView, menu: &Menu) -> Retained<NSMenu> {
    let mtm = view.mtm();
    let native = NSMenu::new(mtm);
    native.setAutoenablesItems(false);
    fill(&native, menu, &mut 0, &|entry, index| {
        let action = sel!(pickContextMenuItem:);
        let native = item(mtm, entry.label(), Some(action), "");
        aim(&native, Some(view), index);
        native.setEnabled(entry.is_enabled());
        check(&native, entry);
        Some(native)
    });
    native
}

/// The view gets the item once the user picks it.
fn aim(native: &NSMenuItem, view: Option<&RfguiView>, index: usize) {
    let view = view.map(|view| -> &AnyObject { view.as_ref() });
    // SAFETY: the view answers the action. The menu goes before the view.
    unsafe { native.setTarget(view) };
    native.setTag(index as isize);
}

fn check(native: &NSMenuItem, entry: &MenuItem) {
    if entry.is_checked() == Some(true) {
        native.setState(NSControlStateValueOn);
    }
}

/// `index` counts the items as [`Menu::items`] does. `make` may leave one out.
fn fill(
    native: &NSMenu,
    menu: &Menu,
    index: &mut usize,
    make: &dyn Fn(&MenuItem, usize) -> Option<Retained<NSMenuItem>>,
) {
    let mtm = native.mtm();
    // Leaving out an item must not leave two separators or one at an end.
    let mut separator = false;
    for entry in menu.entries() {
        let native_entry = match entry {
            MenuEntry::Item(entry) => {
                let at = *index;
                *index += 1;
                match make(entry, at) {
                    Some(native) => native,
                    None => continue,
                }
            }
            MenuEntry::Submenu { label, menu } => {
                let title = NSString::from_str(label);
                let inner = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
                inner.setAutoenablesItems(native.autoenablesItems());
                fill(&inner, menu, index, make);
                let holder = item(mtm, label, None, "");
                holder.setEnabled(!menu.is_empty());
                holder.setSubmenu(Some(&inner));
                holder
            }
            _ => {
                separator = native.numberOfItems() > 0;
                continue;
            }
        };
        if std::mem::take(&mut separator) {
            native.addItem(&NSMenuItem::separatorItem(mtm));
        }
        native.addItem(&native_entry);
    }
}

fn bar_item(
    mtm: MainThreadMarker,
    entry: &MenuItem,
    keys: &DefaultShortcut,
    view: Option<&RfguiView>,
    index: usize,
) -> Option<Retained<NSMenuItem>> {
    // The app menu has it.
    if entry.standard_item() == Some(StandardItem::Quit) {
        return None;
    }
    // An item that the app always disables is one of the view, which knows.
    let standard = entry.standard_item().filter(|_| entry.is_enabled());
    let edit = (edit_actions().into_iter()).find(|(item, _)| Some(*item) == standard);
    let action = match standard {
        _ if edit.is_some() => edit.map(|(_, action)| action),
        Some(StandardItem::Close) => Some(sel!(performClose:)),
        Some(StandardItem::Minimize) => Some(sel!(performMiniaturize:)),
        Some(StandardItem::Zoom) => Some(sel!(performZoom:)),
        Some(StandardItem::Fullscreen) => Some(sel!(toggleFullScreen:)),
        _ => None,
    };
    let native = item(mtm, entry.label(), action.or(Some(sel!(pickMenuItem:))), "");
    if action.is_none() {
        aim(&native, view, index);
    }
    check(&native, entry);
    let shortcut = entry.shown_shortcut(keys);
    if let Some((shortcut, key)) = shortcut.and_then(|s| Some((s, key_equivalent(s.key(), keys)?)))
    {
        native.setKeyEquivalent(&NSString::from_str(&key));
        native.setKeyEquivalentModifierMask(flags(shortcut.modifiers(keys.primary)));
    }
    Some(native)
}

fn flags(modifiers: Modifiers) -> NSEventModifierFlags {
    let mut flags = NSEventModifierFlags::empty();
    for (modifier, flag) in [
        (Modifiers::SHIFT, NSEventModifierFlags::Shift),
        (Modifiers::CTRL, NSEventModifierFlags::Control),
        (Modifiers::ALT, NSEventModifierFlags::Option),
        (Modifiers::META, COMMAND),
    ] {
        flags.set(flag, modifiers.contains(modifier));
    }
    flags
}

/// The character AppKit knows the key by.
fn key_equivalent(key: Key, keys: &DefaultShortcut) -> Option<String> {
    let function = |n: u32| char::from_u32(0xf704 + n - 1);
    let special = match key {
        Key::Enter => Some('\r'),
        Key::Escape => Some('\u{1b}'),
        Key::Backspace => Some('\u{8}'),
        Key::Tab => Some('\t'),
        Key::Space => Some(' '),
        Key::ArrowUp => Some('\u{f700}'),
        Key::ArrowDown => Some('\u{f701}'),
        Key::ArrowLeft => Some('\u{f702}'),
        Key::ArrowRight => Some('\u{f703}'),
        Key::Delete => Some('\u{f728}'),
        Key::Home => Some('\u{f729}'),
        Key::End => Some('\u{f72b}'),
        Key::PageUp => Some('\u{f72c}'),
        Key::PageDown => Some('\u{f72d}'),
        _ => None,
    };
    if let Some(special) = special {
        return Some(special.into());
    }
    let label = Shortcut::plain(key).label(keys);
    if let Some(n) = label.strip_prefix('F').and_then(|n| n.parse().ok()) {
        return function(n).map(Into::into);
    }
    (label.chars().count() == 1).then(|| label.to_lowercase())
}

fn item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<Sel>,
    key: &str,
) -> Retained<NSMenuItem> {
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    }
}
