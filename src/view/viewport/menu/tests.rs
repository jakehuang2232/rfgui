use super::*;
use crate::app::{App, AppContext, AppEvent};
use crate::platform::{
    ContactId, ContactPhase, FileDialog, FileDialogKind, FileHandle, PlatformInfo,
    PlatformKeyEvent, PlatformPointerButton, PlatformPointerEvent, PlatformPointerEventKind,
    PointerType, RecordingPlatform,
};
use crate::style::{Layout, Length};
use crate::ui::{Binding, DefaultShortcut, RsxNode, Shortcut, rsx};
use crate::view::{Element, TextArea};
use std::{cell::RefCell, rc::Rc, time::Duration};

type Log = Rc<RefCell<Vec<String>>>;

/// A text field of 200 by 40 at the top, and a box below it that is modal on
/// request.
struct Page {
    log: Log,
    text: Binding<String>,
    checked: Binding<bool>,
    modal: Binding<bool>,
    builds: u32,
}

impl App for Page {
    fn menu_bar(&mut self, _: &mut AppContext<'_>) -> Option<Menu> {
        self.builds += 1;
        let (build, log, dialog) = (self.builds, self.log.clone(), self.log.clone());
        let open = MenuItem::new("Open")
            .shortcut(Shortcut::primary(Key::KeyO))
            .on_select(move |event| {
                log.borrow_mut().push(format!("open {build}"));
                let answer = log.clone();
                (event.viewport).show_file_dialog(FileDialog::open_many(), move |files| {
                    let names: Vec<_> = files.iter().map(FileHandle::name).collect();
                    answer
                        .borrow_mut()
                        .push(format!("chose {}", names.join(" ")));
                });
            });
        let off = MenuItem::new("Off")
            .shortcut(Shortcut::primary(Key::KeyP))
            .enabled(false)
            .on_select(move |_| dialog.borrow_mut().push("off".into()));
        let checked = self.checked.snapshot().get();
        let edit = Menu::new()
            .item(MenuItem::standard(StandardItem::Copy))
            .item(MenuItem::new("Wrap").checked(checked));
        Some(
            Menu::new()
                .submenu("File", Menu::new().item(open).separator().item(off))
                .submenu("Edit", edit)
                .item(MenuItem::standard(StandardItem::Minimize)),
        )
    }

    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let log = self.log.clone();
        let modal = self.modal.snapshot().get();
        rsx! {
            <Element
                style={{ layout: Layout::flow().column() }}
                on_context_menu={move |event: &mut ContextMenuEvent| {
                    let menu = event.text_menu().map(|menu| {
                        let enabled = menu.items().into_iter().map(MenuItem::is_enabled);
                        enabled.map(|enabled| if enabled { '1' } else { '0' }).collect::<String>()
                    });
                    let (x, y) = (event.pointer.viewport_x, event.pointer.viewport_y);
                    log.borrow_mut().push(format!("menu {menu:?} at {x:.0},{y:.0}"));
                }}
            >
                <TextArea
                    binding={self.text.clone()}
                    multiline={false}
                    style={{ width: Length::px(200.), height: Length::px(40.), font_size: 16. }}
                />
                <Element
                    focusable
                    modal={modal}
                    style={{ width: Length::px(200.), height: Length::px(40.) }}
                />
            </Element>
        }
    }
}

struct Fixture {
    view: Viewport,
    log: Log,
    text: Binding<String>,
    checked: Binding<bool>,
    modal: Binding<bool>,
}

impl Fixture {
    fn new() -> Self {
        let mut info = PlatformInfo::default();
        info.shows_menu_bar = true;
        let mut view = Viewport::with_platform(RecordingPlatform {
            info,
            shortcut: Some(DefaultShortcut::apple()),
            ..Default::default()
        });
        view.set_size(200, 100);
        let _runtime = view.runtime.enter();
        let text = Binding::new("hello world".to_string());
        let (checked, modal) = (Binding::new(false), Binding::new(false));
        let log = Log::default();
        view.set_app(Box::new(Page {
            log: log.clone(),
            text: text.clone(),
            checked: checked.clone(),
            modal: modal.clone(),
            builds: 0,
        }));
        drop(_runtime);
        let mut this = Self {
            view,
            log,
            text,
            checked,
            modal,
        };
        this.frame();
        this
    }

    fn frame(&mut self) {
        self.view.render_frame();
        self.view.run_layout_pass();
    }

    fn platform(&mut self) -> &mut RecordingPlatform {
        self.view.platform_mut().unwrap()
    }

    fn log(&self) -> Vec<String> {
        self.log.take()
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> bool {
        let event = PlatformKeyEvent {
            key,
            characters: None,
            modifiers,
            repeat: false,
            is_composing: false,
            timestamp: Instant::now(),
            pressed: true,
        };
        let handled = self.view.dispatch_app_key(&event, None).handled;
        let event = PlatformKeyEvent {
            pressed: false,
            ..event
        };
        self.view.dispatch_app_key(&event, None);
        handled
    }

    fn click(&mut self, button: PlatformPointerButton, x: f32, y: f32) {
        use PlatformPointerEventKind::*;
        for kind in [Move { x, y }, Down(button), Up(button)] {
            self.view.dispatch_app_pointer(&PlatformPointerEvent {
                kind,
                pointer_id: 0,
                pointer_type: PointerType::Mouse,
                pressure: 0.,
            });
        }
    }
}

#[test]
fn a_key_picks_the_item_of_the_menu_bar_once() {
    let mut page = Fixture::new();
    assert!(page.key(Key::KeyO, Modifiers::META));
    assert_eq!(page.log(), ["open 1"]);
    // The text field has the keyboard, but not this key.
    page.click(PlatformPointerButton::Left, 10., 10.);
    assert!(page.key(Key::KeyO, Modifiers::META));
    assert_eq!(page.log(), ["open 1"]);
    assert!(!page.key(Key::KeyP, Modifiers::META));
    page.view.dispatch_app_menu(1);
    assert_eq!(page.log(), [""; 0]);
    page.view.dispatch_app_menu(0);
    assert_eq!(page.log(), ["open 1"]);

    assert!(page.key(Key::KeyM, Modifiers::META));
    assert_eq!(page.platform().window, [WindowCommand::Minimize]);
}

#[test]
fn the_platform_gets_the_menu_bar_once_its_look_changes() {
    let mut page = Fixture::new();
    assert_eq!(page.platform().menu_bars.len(), 1);
    page.view.request_redraw();
    page.text.set("hello".into());
    page.frame();
    assert_eq!(page.platform().menu_bars.len(), 1);
    // The handlers are those of the last build all the same.
    page.view.dispatch_app_menu(0);
    assert_eq!(page.log(), ["open 2"]);

    page.checked.set(true);
    page.frame();
    let menus = &page.platform().menu_bars;
    assert_eq!(menus.len(), 2);
    assert_eq!(menus[1].items()[3].is_checked(), Some(true));
}

#[test]
fn a_modal_blocks_the_items_of_the_app() {
    let mut page = Fixture::new();
    page.modal.set(true);
    page.frame();
    assert!(!page.view.menu_item_enabled(0));
    assert!(!page.key(Key::KeyO, Modifiers::META));
    page.view.dispatch_app_menu(0);
    assert_eq!(page.log(), [""; 0]);
    assert!(page.view.menu_item_enabled(4));
}

#[test]
fn standard_items_edit_the_field_with_focus() {
    use StandardItem::*;
    let mut page = Fixture::new();
    assert!(!page.view.standard_item_enabled(Paste));
    page.click(PlatformPointerButton::Left, 10., 10.);
    let enabled = |page: &Fixture| {
        [Undo, Cut, Copy, Paste, SelectAll].map(|item| page.view.standard_item_enabled(item))
    };
    assert_eq!(enabled(&page), [false, false, false, true, true]);
    page.view.dispatch_app_standard_item(SelectAll);
    assert_eq!(enabled(&page), [false, true, true, true, true]);
    page.view.dispatch_app_standard_item(Cut);
    assert_eq!(page.text.get_committed(), "");
    assert_eq!(enabled(&page), [true, false, false, true, false]);
    page.view.dispatch_app_standard_item(Paste);
    assert_eq!(page.text.get_committed(), "hello world");
    page.view.dispatch_app_standard_item(Undo);
    assert_eq!(page.text.get_committed(), "");
    // Copying with the key counts as done, so no menu copies again.
    assert!(page.key(Key::KeyC, Modifiers::META));
}

#[test]
fn the_right_button_and_keys_ask_for_the_menu_of_a_text_field() {
    let mut page = Fixture::new();
    page.click(PlatformPointerButton::Right, 10., 60.);
    assert_eq!(page.log(), ["menu None at 10,60"]);
    page.click(PlatformPointerButton::Right, 10., 10.);
    assert_eq!(page.log(), ["menu Some(\"0011\") at 10,10"]);
    // The press gave the field the focus, and keeps a selection it hits.
    page.view
        .dispatch_app_standard_item(StandardItem::SelectAll);
    page.click(PlatformPointerButton::Right, 10., 10.);
    assert_eq!(page.log(), ["menu Some(\"1111\") at 10,10"]);
    page.click(PlatformPointerButton::Right, 190., 10.);
    assert_eq!(page.log(), ["menu Some(\"1111\") at 190,10"]);

    for (key, modifiers) in [
        (Key::ContextMenu, Modifiers::empty()),
        (Key::F10, Modifiers::SHIFT),
    ] {
        assert!(page.key(key, modifiers));
        assert!(page.log()[0].starts_with("menu Some(\"1111\")"));
    }
    assert!(!page.key(Key::F10, Modifiers::empty()));
}

#[test]
fn the_platform_shows_the_menu_of_a_text_field_with_the_press() {
    use PlatformPointerEventKind::*;
    let mut page = Fixture::new();
    page.platform().native_context_menus = true;
    page.click(PlatformPointerButton::Left, 10., 10.);
    page.view
        .dispatch_app_standard_item(StandardItem::SelectAll);
    for kind in [Move { x: 20., y: 10. }, Down(PlatformPointerButton::Right)] {
        page.view.dispatch_app_pointer(&PlatformPointerEvent {
            kind,
            pointer_id: 0,
            pointer_type: PointerType::Mouse,
            pressure: 0.,
        });
    }
    assert_eq!(page.log(), ["menu Some(\"1111\") at 20,10"]);
    let shown = std::mem::take(&mut page.platform().context_menus);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].position, (20., 10.));
    page.view.dispatch_app_context_menu(0);
    assert_eq!(page.text.get_committed(), "");
    // It answers once, and the release opens no other.
    page.view.dispatch_app_context_menu(3);
    page.click(PlatformPointerButton::Right, 10., 60.);
    assert!(page.platform().context_menus.is_empty());
    assert_eq!(page.log(), ["menu None at 10,60"]);
}

#[test]
fn a_long_touch_opens_the_menu_and_ends_the_press() {
    let mut page = Fixture::new();
    let start = Instant::now();
    let send = |page: &mut Fixture, ms, phase, x| {
        page.view.dispatch_platform_contact(PlatformContact {
            id: ContactId {
                device: 1,
                pointer_type: PointerType::Touch,
                pointer_id: 1,
            },
            phase,
            position: (x, 10.),
            pressure: 0.5,
            button: PlatformPointerButton::Left,
            timestamp: start + Duration::from_millis(ms),
        });
    };
    send(&mut page, 0, ContactPhase::Down, 10.);
    // A finger never rests entirely.
    send(&mut page, 100, ContactPhase::Move, 12.);
    page.view.tick_gestures(start + Duration::from_millis(499));
    assert_eq!(page.log(), [""; 0]);
    page.view.tick_gestures(start + Duration::from_millis(501));
    assert_eq!(page.log(), ["menu Some(\"0011\") at 12,10"]);
    // Moving on selects nothing.
    send(&mut page, 600, ContactPhase::Move, 80.);
    send(&mut page, 700, ContactPhase::Up, 80.);
    assert!(!page.view.standard_item_enabled(StandardItem::Copy));

    send(&mut page, 1000, ContactPhase::Down, 10.);
    send(&mut page, 1100, ContactPhase::Move, 80.);
    page.view.tick_gestures(start + Duration::from_millis(2000));
    send(&mut page, 2100, ContactPhase::Up, 80.);
    assert_eq!(page.log(), [""; 0]);
    assert!(page.view.standard_item_enabled(StandardItem::Copy));
}

#[test]
fn a_file_dialog_answers_from_any_thread() {
    let mut page = Fixture::new();
    page.view.dispatch_app_menu(0);
    page.view.dispatch_app_menu(0);
    let mut dialogs = std::mem::take(&mut page.platform().file_dialogs);
    let (dialog, first) = dialogs.remove(0);
    assert_eq!(dialog.kind, FileDialogKind::Open { many: true });
    let (_, second) = dialogs.remove(0);
    first.send(vec![
        FileHandle::new("a", |_| ()),
        FileHandle::new("b", |_| ()),
    ]);
    let second = second.into_path_sender();
    std::thread::spawn(move || second.send(vec!["/x/c".into()]))
        .join()
        .unwrap();
    page.frame();
    assert_eq!(page.log(), ["open 1", "open 1", "chose a b", "chose c"]);
}

#[test]
fn a_window_without_focus_ignores_the_keys_of_its_menu() {
    let mut page = Fixture::new();
    page.view.dispatch_app_event(&AppEvent::HostFocus(false));
    assert!(!page.key(Key::KeyO, Modifiers::META));
}

#[test]
fn shortcuts_are_written_as_on_each_system() {
    let (mac, other) = (DefaultShortcut::apple(), DefaultShortcut::standard());
    let save = Shortcut::primary(Key::KeyS).with_shift();
    assert_eq!(
        (save.label(&mac), save.label(&other)),
        ("⇧⌘S".into(), "Ctrl+Shift+S".into())
    );
    let zoom = Shortcut::new(Key::NumberPad5, Modifiers::ALT);
    assert_eq!(
        (zoom.label(&mac), zoom.label(&other)),
        ("⌥5".into(), "Alt+5".into())
    );
    let slash = Shortcut::plain(Key::Backslash);
    assert_eq!(slash.label(&other), "\\");
    let copy = MenuItem::standard(StandardItem::Copy);
    assert_eq!(copy.shown_shortcut(&other).unwrap().label(&other), "Ctrl+C");
}
