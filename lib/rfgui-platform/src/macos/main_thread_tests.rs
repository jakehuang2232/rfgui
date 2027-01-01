//! Real AppKit events sent to a real view. The window is never shown.
#![cfg_attr(not(feature = "image-codecs"), allow(unused_imports))]
#![allow(dead_code)]
use super::config::{TrafficLights, Vibrancy, WindowConfigMacOS};
use super::dialog;
use super::host;
use super::menu;
use super::native;
use super::platform::PlatformMacOS;
use super::view::RfguiView;
use super::window::MacWindow;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSDragOperation,
    NSDraggingDestination, NSDraggingInfo, NSEvent, NSEventModifierFlags, NSEventType,
    NSFloatingWindowLevel, NSImage, NSMenu, NSNormalWindowLevel, NSOpenPanel, NSPasteboard,
    NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF,
    NSPasteboardTypeURL, NSTextInputClient, NSWindowButton, NSWindowStyleMask,
};
use objc2_foundation::{NSData, NSObject, NSPoint, NSRange, NSSize, NSString};
use rfgui::app::{
    App, AppConfig, AppContext, AppEvent, ColorOutput, WindowMode, WindowRelation, WindowTheme,
};
use rfgui::host::{EarlyGraphics, WindowInput};
use rfgui::platform::{
    AssetLoader, FileDialog, FileHandle, ImageData, ImeCommand, Key, Modifiers, Platform,
    PlatformPointerButton, PlatformPointerEventKind, Screen, WindowCommand,
};
use rfgui::style::{Layout, Length};
use rfgui::ui::{
    Binding, ClickEvent, ContextMenuEvent, DataTransfer, DragEffect, DragLeaveEvent, DragOverEvent,
    DragPayload, DropEvent, Menu, MenuEvent, MenuItem, PayloadKind, RsxNode, Shortcut,
    StandardItem, rsx, use_viewport,
};
use rfgui::view::{Element, GpuMemory, Image, ImageSource, TextArea, Viewport};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

/// Counts clicks on a button above a text field that starts with focus.
#[derive(Clone, Default)]
struct Form {
    clicks: Rc<Cell<u32>>,
    events: Rc<RefCell<Vec<&'static str>>>,
    text: Rc<RefCell<Option<Binding<String>>>>,
}

impl App for Form {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        let clicks = self.clicks.clone();
        let (left, events) = (self.events.clone(), self.events.clone());
        let text = self
            .text
            .borrow_mut()
            .get_or_insert_with(|| Binding::new(String::new()))
            .clone();
        rsx! {
            <Element style={{ layout: Layout::flow().column() }}>
                <Element
                    style={{ width: Length::px(100.), height: Length::px(40.) }}
                    on_click={move |_: &mut ClickEvent| clicks.set(clicks.get() + 1)}
                    on_drag_over={|event: &mut DragOverEvent| event.accept(DragEffect::Link)}
                    on_drag_leave={move |_: &mut DragLeaveEvent| left.borrow_mut().push("left")}
                    on_drop={move |event: &mut DropEvent| {
                        let files = event.data.files().expect("files");
                        assert_eq!(files[0].path(), Some("/tmp/a b.txt".as_ref()));
                        events.borrow_mut().push("dropped");
                    }}
                />
                <TextArea auto_focus binding={text} style={{ width: Length::px(100.) }} />
            </Element>
        }
    }

    /// Stays the first time.
    fn should_close(&mut self, _ctx: &mut AppContext<'_>) -> bool {
        self.events.borrow_mut().push("should close");
        self.events.borrow().len() > 1
    }

    fn on_shutdown(&mut self, _ctx: &mut AppContext<'_>) {
        self.events.borrow_mut().push("shutdown");
    }
}

struct Fixture {
    window: Rc<MacWindow>,
    platform: PlatformMacOS,
}

impl Fixture {
    fn new() -> Self {
        let mtm = MainThreadMarker::new().expect("runs on the main thread");
        let window = Rc::new(MacWindow::new(mtm, &Default::default(), None));
        window.host().record();
        Self {
            platform: PlatformMacOS::new(window.clone(), AssetLoader::default()),
            window,
        }
    }

    fn take(&self) -> Vec<WindowInput> {
        self.window.host().take_recorded()
    }

    fn marked(&self, text: &str, caret: usize) {
        unsafe {
            self.window
                .view()
                .setMarkedText_selectedRange_replacementRange(
                    &NSString::from_str(text),
                    NSRange::new(caret, 0),
                    NSRange::new(0, 0),
                );
        }
    }

    fn insert(&self, text: &str) {
        insert(self.window.view(), text);
    }
}

fn insert(view: &RfguiView, text: &str) {
    unsafe { view.insertText_replacementRange(&NSString::from_str(text), NSRange::new(0, 0)) };
}

/// `WindowInput` cannot be compared, as some of it has no value to compare.
fn assert_same(seen: Vec<WindowInput>, expected: impl Into<WindowInput>) {
    assert_eq!(format!("{seen:?}"), format!("{:?}", [expected.into()]));
}

fn key(
    kind: NSEventType,
    flags: NSEventModifierFlags,
    text: &str,
    plain: &str,
    code: u16,
) -> Retained<NSEvent> {
    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        kind,
        NSPoint::ZERO,
        flags,
        0.,
        0,
        None,
        &NSString::from_str(text),
        &NSString::from_str(plain),
        false,
        code,
    )
    .expect("a key event")
}

pub(crate) fn run() {
    let tests: &[(&str, fn())] = &[
        ("typed_keys", typed_keys),
        ("shortcut_keys", shortcut_keys),
        ("drag_released_outside", drag_released_outside),
        ("composition", composition),
        (
            "text_from_outside_the_keyboard",
            text_from_outside_the_keyboard,
        ),
        ("leaving_a_text_field", leaving_a_text_field),
        ("window_size_and_close", window_size_and_close),
        ("window_mode", window_mode),
        ("ctrl_click", ctrl_click),
        ("menu_bar", menu_bar),
        ("context_menu", context_menu),
        ("keys_before_the_menu_bar", keys_before_the_menu_bar),
        ("file_panels", file_panels),
        ("closing_without_a_title_bar", closing_without_a_title_bar),
        ("system_theme", system_theme),
        ("apps_in_two_windows", apps_in_two_windows),
        ("files_from_another_app", files_from_another_app),
        #[cfg(feature = "image-codecs")]
        ("content_from_another_app", content_from_another_app),
        #[cfg(feature = "image-codecs")]
        ("pasteboard", pasteboard),
        ("window_options", window_options),
        ("controlling_a_window", controlling_a_window),
        ("screens", screens),
        ("assets_of_every_window", assets_of_every_window),
        ("windows_of_a_window", windows_of_a_window),
        ("early_graphics", early_graphics),
        ("color_output", color_output),
        ("gpu_memory", gpu_memory),
        #[cfg(feature = "accessibility")]
        ("assistive_app_reads_the_view", assistive_app_reads_the_view),
    ];
    for (name, test) in tests {
        test();
        println!("test {name} ... ok");
    }
}

fn typed_keys() {
    let fixture = Fixture::new();
    let view = fixture.window.view();
    let none = NSEventModifierFlags::empty();
    view.keyDown(&key(NSEventType::KeyDown, none, "q", "q", 0x0c));
    view.keyUp(&key(NSEventType::KeyUp, none, "q", "q", 0x0c));
    // Released without a press here, for example after switching windows.
    view.keyUp(&key(NSEventType::KeyUp, none, "w", "w", 0x0d));
    view.keyDown(&key(
        NSEventType::KeyDown,
        none,
        "\u{f702}",
        "\u{f702}",
        0x7b,
    ));
    let events = fixture.take();
    let [
        WindowInput::Key { event: down, text },
        WindowInput::Key {
            event: up,
            text: None,
        },
        WindowInput::Key {
            event: arrow,
            text: None,
        },
    ] = &events[..]
    else {
        panic!("{events:?}")
    };
    assert_eq!(
        (down.key, down.pressed, text.as_deref()),
        (Key::KeyQ, true, Some("q"))
    );
    assert_eq!((up.key, up.pressed), (Key::KeyQ, false));
    assert_eq!((arrow.key, &arrow.characters), (Key::ArrowLeft, &None));
}

fn shortcut_keys() {
    let fixture = Fixture::new();
    let view = fixture.window.view();
    let command = NSEventModifierFlags::Command;
    view.keyDown(&key(NSEventType::KeyDown, command, "z", "z", 0x06));
    let events = fixture.take();
    let [
        WindowInput::Modifiers(modifiers),
        WindowInput::Key { event, text },
    ] = &events[..]
    else {
        panic!("{events:?}")
    };
    assert_eq!(*modifiers, Modifiers::META);
    assert_eq!(event.modifiers, Modifiers::META);
    assert_eq!(event.characters.as_deref(), Some("z"));
    assert_eq!(*text, None);
}

fn drag_released_outside() {
    let fixture = Fixture::new();
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseUp,
        // AppKit measures from the bottom, the engine from the top.
        NSPoint::new(-20., 810.),
        NSEventModifierFlags::empty(),
        0.,
        0,
        None,
        0,
        1,
        0.,
    )
    .expect("a mouse event");
    fixture.window.view().mouseUp(&event);
    use PlatformPointerEventKind::{Move, Up};
    let kinds: Vec<_> = pointer(fixture.take()).collect();
    let expected = [Move { x: -20., y: -10. }, Up(PlatformPointerButton::Left)];
    assert_eq!(kinds, expected);
}

fn pointer(seen: Vec<WindowInput>) -> impl Iterator<Item = PlatformPointerEventKind> {
    (seen.into_iter()).filter_map(|input| match input {
        WindowInput::Pointer(event) => Some(event.kind),
        _ => None,
    })
}

fn composition() {
    let fixture = Fixture::new();
    let view = fixture.window.view();
    fixture.marked("你好", 1);
    assert!(view.hasMarkedText());
    assert_eq!(view.markedRange(), NSRange::new(0, 2));
    fixture.insert("您好");
    assert!(!view.hasMarkedText());
    let events = fixture.take();
    let [
        WindowInput::ImeEnabled,
        WindowInput::ImePreedit(shown),
        WindowInput::ImePreedit(cleared),
        WindowInput::ImeCommit(text),
    ] = &events[..]
    else {
        panic!("{events:?}")
    };
    // The caret arrives in UTF-16 units and leaves in bytes.
    assert_eq!((shown.text.as_str(), shown.cursor_start), ("你好", Some(3)));
    assert_eq!((cleared.text.as_str(), cleared.cursor_start), ("", None));
    assert_eq!(text, "您好");
}

fn text_from_outside_the_keyboard() {
    let fixture = Fixture::new();
    // The emoji panel and dictation insert text without a key press.
    fixture.insert("🎉");
    assert!(matches!(fixture.take().last(), Some(WindowInput::ImeCommit(text)) if text == "🎉"));
    // Commands outside a key press have nothing to act on.
    unsafe {
        fixture
            .window
            .view()
            .doCommandBySelector(sel!(deleteBackward:))
    };
    assert!(fixture.take().is_empty());
}

fn leaving_a_text_field() {
    let mut fixture = Fixture::new();
    fixture.platform.apply_ime(ImeCommand::Enable);
    fixture.marked("ㄋㄧ", 2);
    fixture.take();
    fixture.platform.apply_ime(ImeCommand::Disable);
    assert_same(fixture.take(), WindowInput::ImeDisabled);
    assert!(!fixture.window.view().hasMarkedText());
}

fn window_size_and_close() {
    let mut fixture = Fixture::new();
    let view = fixture.window.view();
    let scale = view.scale();
    assert_eq!(scale, view.window().expect("a window").backingScaleFactor());
    view.setFrameSize(NSSize::new(300., 200.));
    assert_same(
        fixture.take(),
        AppEvent::Resized {
            width: (300. * scale) as u32,
            height: (200. * scale) as u32,
            scale: scale as f32,
        },
    );
    view.setFrameSize(NSSize::new(300., 200.));
    assert!(fixture.take().is_empty());
    fixture.platform.apply_window(WindowCommand::Close);
    assert!(fixture.window.host().is_closing());
}

fn ctrl_click() {
    let fixture = Fixture::new();
    let view = fixture.window.view();
    let mouse = |kind, flags| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind, NSPoint::new(20., 780.), flags, 0., 0, None, 0, 1, 0.,
        )
        .expect("a mouse event")
    };
    // Ctrl is up again before the button is.
    let none = NSEventModifierFlags::empty();
    view.mouseDown(&mouse(
        NSEventType::LeftMouseDown,
        NSEventModifierFlags::Control,
    ));
    view.mouseUp(&mouse(NSEventType::LeftMouseUp, none));
    view.mouseDown(&mouse(NSEventType::LeftMouseDown, none));
    view.mouseUp(&mouse(NSEventType::LeftMouseUp, none));
    use PlatformPointerEventKind::{Down, Move, Up};
    let buttons: Vec<_> = pointer(fixture.take())
        .filter(|kind| !matches!(kind, Move { .. }))
        .collect();
    use PlatformPointerButton::{Left, Right};
    assert_eq!(buttons, [Down(Right), Up(Right), Down(Left), Up(Left)]);
}

/// An app with a menu of its own and a text field that starts with focus.
struct WithMenu {
    log: Rc<RefCell<Vec<&'static str>>>,
    text: Binding<String>,
}

impl App for WithMenu {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        rsx! { <TextArea auto_focus binding={self.text.clone()}/> }
    }

    fn menu_bar(&mut self, _ctx: &mut AppContext<'_>) -> Option<Menu> {
        let item = |label, name: &'static str| {
            let log = self.log.clone();
            MenuItem::new(label).on_select(move |_: &mut MenuEvent| log.borrow_mut().push(name))
        };
        let recent = Menu::new()
            .item(item("a.txt", "a.txt"))
            .item(item("b.txt", "b.txt"));
        let file = Menu::new()
            .item(item("Open", "open").shortcut(Shortcut::primary(Key::KeyO)))
            .submenu("Recent", recent)
            .item(item("Word Wrap", "wrap").checked(true))
            .item(item("Print", "print").enabled(false))
            .separator()
            .item(MenuItem::standard(StandardItem::Quit));
        Some(Menu::new().submenu("File", file))
    }
}

fn titles(menu: &NSMenu) -> Vec<String> {
    (menu.itemArray().iter())
        .map(|item| match item.submenu() {
            Some(menu) => menu.title().to_string(),
            None if item.isSeparatorItem() => "-".into(),
            None => item.title().to_string(),
        })
        .collect()
}

fn submenu(menu: &NSMenu, title: &str) -> Retained<NSMenu> {
    let items = menu.itemArray();
    let found = items
        .iter()
        .find_map(|item| (item.submenu()).filter(|menu| menu.title().to_string() == title));
    found.expect(title)
}

fn menu_bar() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    menu::install(&app, mtm, None);
    let log = Rc::<RefCell<Vec<_>>>::default();
    let text = Binding::new("abc".to_string());
    let own = WithMenu {
        log: log.clone(),
        text: text.clone(),
    };
    let window = host::open(mtm, Box::new(own), &Default::default(), None);
    let view = window.view();
    view.focus_changed(true);
    window.host().render();
    // As when the window gets the keyboard.
    menu::show(view);

    let bar = app.mainMenu().expect("a menu bar");
    // The first one has no title: the system shows the name of the app.
    assert_eq!(titles(&bar), ["", "File", "Edit", "Window"]);
    let file = submenu(&bar, "File");
    assert_eq!(titles(&file), ["Open", "Recent", "Word Wrap", "Print"]);
    let open = file.itemAtIndex(0).expect("Open");
    assert_eq!(open.keyEquivalent().to_string(), "o");
    assert_eq!(
        open.keyEquivalentModifierMask(),
        NSEventModifierFlags::Command
    );
    assert_eq!(file.itemAtIndex(2).expect("Word Wrap").state(), 1);
    let states = |menu: &NSMenu| -> Vec<bool> {
        menu.update();
        let items = menu.itemArray();
        items.iter().map(|item| item.isEnabled()).collect()
    };
    assert_eq!(states(&file), [true, true, true, false]);

    file.performActionForItemAtIndex(0);
    submenu(&file, "Recent").performActionForItemAtIndex(1);
    file.performActionForItemAtIndex(3);
    assert_eq!(log.take(), ["open", "b.txt"]);

    // AppKit asks the first responder of the key window, which a hidden window
    // is not.
    let edit = submenu(&bar, "Edit");
    let names = ["Undo", "Redo", "-", "Cut", "Copy", "Paste", "Select All"];
    assert_eq!(titles(&edit), names);
    let enabled = || -> Vec<bool> {
        let items = edit.itemArray();
        let items = items.iter().filter(|item| !item.isSeparatorItem());
        items
            .map(|item| unsafe { msg_send![view, validateMenuItem: &*item] })
            .collect()
    };
    assert_eq!(enabled(), [false, false, false, false, true, true]);
    let _: () = unsafe { msg_send![view, selectAll: None::<&NSObject>] };
    window.host().render();
    assert_eq!(enabled(), [false, false, true, true, true, true]);

    // Another window without a menu, and then none.
    let plain = Fixture::new();
    menu::show(plain.window.view());
    let main = || titles(&app.mainMenu().expect("a menu bar"));
    assert_eq!(main(), ["", "Edit", "Window"]);
    menu::show(view);
    assert_eq!(main(), ["", "File", "Edit", "Window"]);
    window.close();
    assert_eq!(main(), ["", "Edit", "Window"]);
}

struct WithContextMenu(Rc<RefCell<Vec<&'static str>>>);

impl App for WithContextMenu {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        let log = self.0.clone();
        let open = move |event: &mut ContextMenuEvent| {
            let item = |label, name: &'static str| {
                let log = log.clone();
                MenuItem::new(label).on_select(move |_: &mut MenuEvent| log.borrow_mut().push(name))
            };
            let label = Menu::new().item(item("Red", "red").checked(true));
            event.show_menu(
                Menu::new()
                    .item(item("Rename", "rename"))
                    .submenu("Label", label)
                    .separator()
                    .item(item("Delete", "delete").enabled(false))
                    .item(MenuItem::standard(StandardItem::Copy)),
            );
        };
        rsx! {
            <Element
                on_context_menu={open}
                style={{ width: Length::px(100.), height: Length::px(40.) }}
            />
        }
    }
}

/// Opens with the press. The test asks for the menu itself, which would block
/// if it showed.
fn context_menu() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let log = Rc::<RefCell<Vec<_>>>::default();
    let app = Box::new(WithContextMenu(log.clone()));
    let window = host::open(mtm, app, &Default::default(), None);
    let view = window.view();
    view.focus_changed(true);
    window.host().render();
    let height = view.frame().size.height;
    let press = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDown,
        NSPoint::new(20., height - 10.),
        NSEventModifierFlags::Control,
        0.,
        0,
        None,
        0,
        1,
        0.,
    )
    .expect("a mouse event");
    view.mouseDown(&press);
    let request = view.take_context_menu().expect("a menu");
    assert_eq!(request.position, (20., 10.));
    let native = menu::context_menu(view, &request.menu);
    let names = ["Rename", "Label", "-", "Delete", "Copy"];
    assert_eq!(titles(&native), names);
    let items = native.itemArray();
    let enabled: Vec<_> = items.iter().map(|item| item.isEnabled()).collect();
    // There is nothing to copy.
    assert_eq!(enabled[..2], [true, true]);
    assert_eq!(enabled[3..], [false, false]);
    let label = submenu(&native, "Label");
    assert_eq!(label.itemAtIndex(0).expect("Red").state(), 1);
    label.performActionForItemAtIndex(0);
    assert_eq!(log.take(), ["red"]);
    window.close();
}

fn keys_before_the_menu_bar() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let log = Rc::<RefCell<Vec<_>>>::default();
    let text = Binding::new(String::new());
    let own = WithMenu {
        log: log.clone(),
        text: text.clone(),
    };
    let window = host::open(mtm, Box::new(own), &Default::default(), None);
    let view = window.view();
    view.window()
        .expect("a window")
        .makeFirstResponder(Some(view));
    view.focus_changed(true);
    window.host().render();
    let command = NSEventModifierFlags::Command;
    let press = |text, code| key(NSEventType::KeyDown, command, text, text, code);
    let offer =
        |event: &NSEvent| -> bool { unsafe { msg_send![view, performKeyEquivalent: event] } };
    // The app has it, so the menu bar must not run it again.
    assert!(offer(&press("o", 0x1f)));
    assert_eq!(log.take(), ["open"]);
    // Nothing in the window wants this one. AppKit then offers it to the menu
    // bar, and sends it back as a key when that does not either.
    let unused = press("m", 0x2e);
    assert!(!offer(&unused));
    view.keyDown(&unused);
    let quit = press("q", 0x0c);
    assert!(offer(&quit));
    // That asked the app to quit, once this test is over.
    let app = NSApplication::sharedApplication(mtm);
    let _: () = unsafe {
        msg_send![objc2::class!(NSObject), cancelPreviousPerformRequestsWithTarget: &*app]
    };
    window.close();
}

fn file_panels() {
    let fixture = Fixture::new();
    let window = fixture.window.native();
    let many = FileDialog::open_many()
        .title("Pick some")
        .filter("Images", ["png", "jpg"])
        .directory("/tmp");
    let panel = dialog::panel(window, &many);
    let open = panel.downcast_ref::<NSOpenPanel>().expect("an open panel");
    assert!(open.canChooseFiles() && !open.canChooseDirectories());
    assert!(open.allowsMultipleSelection());
    assert_eq!(open.message().to_string(), "Pick some");
    let panel = dialog::panel(window, &FileDialog::folder());
    let open = panel.downcast_ref::<NSOpenPanel>().expect("an open panel");
    assert!(!open.canChooseFiles() && open.canChooseDirectories());
    let panel = dialog::panel(window, &FileDialog::save("a.txt"));
    assert!(panel.downcast_ref::<NSOpenPanel>().is_none());
    assert_eq!(panel.nameFieldStringValue().to_string(), "a.txt");
}

/// The menu bar and a shortcut close it all the same.
fn closing_without_a_title_bar() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let form = Form::default();
    let config = AppConfig {
        decorations: false,
        ..Default::default()
    };
    let window = host::open(mtm, Box::new(form.clone()), &config.into(), None);
    window.view().window().expect("a window").performClose(None);
    assert_eq!(*form.events.borrow(), ["should close"]);
    assert!(!window.host().is_closing());
    window.close();
}

/// Only the ways that need no visible window.
fn window_mode() {
    let mut fixture = Fixture::new();
    let mut modes = |command| {
        fixture.platform.apply_window(command);
        let events = fixture.take().into_iter();
        let modes = events.filter_map(|event| match event {
            WindowInput::Window(AppEvent::WindowModeChanged(mode)) => Some(mode),
            _ => None,
        });
        modes.collect::<Vec<_>>()
    };
    assert_eq!(modes(WindowCommand::Maximize), [WindowMode::Maximized]);
    assert_eq!(modes(WindowCommand::Restore), [WindowMode::Normal]);
}

fn system_theme() {
    // Stands in for the system, which a test must not change.
    let app = NSApplication::sharedApplication(MainThreadMarker::new().expect("the main thread"));
    let look = |name| app.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    look(unsafe { NSAppearanceNameAqua });
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let window = host::open(mtm, Box::new(Form::default()), &Default::default(), None);
    window.host().render();
    let info = window.view().info();
    assert_eq!(info.theme, WindowTheme::Light);
    assert!(info.accent_color.is_some() && !info.languages.is_empty());
    for (name, theme) in [
        (unsafe { NSAppearanceNameDarkAqua }, WindowTheme::Dark),
        (unsafe { NSAppearanceNameAqua }, WindowTheme::Light),
    ] {
        look(name);
        assert_eq!(window.view().info().theme, theme);
        assert!(window.host().needs_frame());
        window.host().render();
    }
    app.setAppearance(None);
    assert_eq!(window.view().info(), super::info());
    let screen = super::screen_under_pointer().expect("a screen");
    assert!(info.screens.contains(&screen));
}

/// The real path from a native event to the app. Each window keeps to itself.
fn apps_in_two_windows() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let forms = [Form::default(), Form::default()];
    let windows = forms
        .each_ref()
        .map(|form| host::open(mtm, Box::new(form.clone()), &Default::default(), None));
    for window in &windows {
        window.view().focus_changed(true);
        window.host().render();
    }
    let view = windows[0].view();
    let none = NSEventModifierFlags::empty();
    for kind in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            NSPoint::new(20., 780.),
            none,
            0.,
            0,
            None,
            0,
            1,
            0.,
        )
        .expect("a mouse event");
        match kind {
            NSEventType::LeftMouseDown => view.mouseDown(&event),
            _ => view.mouseUp(&event),
        }
    }
    assert_eq!(forms.each_ref().map(|form| form.clicks.get()), [1, 0]);

    let view = windows[1].view();
    let text = || {
        // The frame that the edit asked for.
        assert!(windows[1].host().needs_frame());
        windows[1].host().render();
        forms[1]
            .text
            .borrow()
            .as_ref()
            .expect("built")
            .get_committed()
    };
    // A plain key would depend on the input source that the user has selected.
    insert(view, "q");
    assert_eq!(text(), "q");
    let command = NSEventModifierFlags::Command;
    view.keyDown(&key(NSEventType::KeyDown, command, "z", "z", 0x06));
    assert_eq!(text(), "");

    let native = windows[1].view().window().expect("a window");
    native.performClose(None);
    assert!(!windows[1].host().is_closing());
    native.performClose(None);
    assert!(windows[1].host().is_closing());
    assert!(windows[1].host().shutdown());
    assert!(windows[0].host().shutdown());
    let asked_twice = ["should close", "should close", "shutdown"];
    assert_eq!(*forms[1].events.borrow(), asked_twice);
    assert_eq!(*forms[0].events.borrow(), ["shutdown"]);
}

fn window_options() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let open = |config: WindowConfigMacOS| MacWindow::new(mtm, &config, None);
    let bare = open(
        AppConfig {
            decorations: false,
            resizable: false,
            always_on_top: true,
            initial_size: (300, 200),
            min_size: Some((100, 50)),
            position: Some((30, 40)),
            ..Default::default()
        }
        .into(),
    );
    let native = bare.native();
    assert_eq!(native.styleMask(), NSWindowStyleMask::Miniaturizable);
    assert!(native.canBecomeKeyWindow() && native.canBecomeMainWindow());
    assert_eq!(native.level(), NSFloatingWindowLevel);
    assert_eq!(native.contentMinSize(), NSSize::new(100., 50.));
    assert_eq!(native.frame().size, NSSize::new(300., 200.));
    bare.host().record();
    native.setFrameOrigin(NSPoint::new(31., native.frame().origin.y));
    assert_same(
        bare.host().take_recorded(),
        AppEvent::Moved { x: 31, y: 40 },
    );

    let styled = open(WindowConfigMacOS {
        content_under_titlebar: true,
        titlebar_transparent: true,
        traffic_lights: TrafficLights::At(20., 18.),
        vibrancy: Some(Vibrancy::Sidebar),
        ..Default::default()
    });
    let native = styled.native();
    // The blur is between the window and the view, which still fills it.
    assert!(!native.isOpaque() && native.hasShadow());
    assert_eq!(styled.view().frame().size, native.frame().size);
    native.setContentSize(NSSize::new(500., 400.));
    assert_eq!(styled.view().frame().size, NSSize::new(500., 400.));
    let close = native
        .standardWindowButton(NSWindowButton::CloseButton)
        .expect("a close button");
    let place = close.convertRect_toView(close.bounds(), None);
    assert_eq!(place.origin.x, 20.);
    assert_eq!(place.origin.y + place.size.height, 400. - 18.);

    let panel = open(WindowConfigMacOS {
        panel: true,
        traffic_lights: TrafficLights::Hidden,
        ..Default::default()
    });
    assert!(panel.native().canBecomeKeyWindow() && !panel.native().canBecomeMainWindow());
}

/// Only what needs no visible window.
fn controlling_a_window() {
    let mut fixture = Fixture::new();
    let native = fixture.window.view().window().expect("a window");
    let mut apply = |command| {
        fixture.platform.apply_window(command);
        fixture.take()
    };
    apply(WindowCommand::SetPosition(60, 90));
    let moves = |input: &WindowInput| matches!(input, WindowInput::Window(AppEvent::Moved { .. }));
    // The corner that the user sees stays, although AppKit counts from below.
    let events = apply(WindowCommand::SetSize(300, 200));
    assert!(!events.is_empty() && !events.iter().any(moves));
    let content = native.contentRectForFrameRect(native.frame()).size;
    assert_eq!(content, NSSize::new(300., 200.));
    assert_same(
        apply(WindowCommand::SetPosition(61, 90)),
        AppEvent::Moved { x: 61, y: 90 },
    );

    let (min, max) = (Some((100, 50)), Some((800, 600)));
    apply(WindowCommand::SetSizeLimits { min, max });
    assert_eq!(native.contentMinSize(), NSSize::new(100., 50.));
    assert_eq!(native.contentMaxSize(), NSSize::new(800., 600.));
    let (min, max) = (None, None);
    apply(WindowCommand::SetSizeLimits { min, max });
    assert_eq!(native.contentMinSize(), NSSize::ZERO);
    assert!(native.contentMaxSize().width > 1e6);

    apply(WindowCommand::SetResizable(false));
    assert!(!native.styleMask().contains(NSWindowStyleMask::Resizable));
    // What has the keyboard keeps it.
    let first = native.firstResponder().expect("a responder");
    assert!(first.downcast_ref::<RfguiView>().is_some());
    apply(WindowCommand::SetAlwaysOnTop(true));
    assert_eq!(native.level(), NSFloatingWindowLevel);
    apply(WindowCommand::SetAlwaysOnTop(false));
    assert_eq!(native.level(), NSNormalWindowLevel);
}

fn screens() {
    let info = Fixture::new().platform.info();
    let main = info.screens.first().expect("a screen");
    assert_eq!((main.frame.x, main.frame.y), (0., 0.));
    // The menu bar is at the top.
    assert!(main.work_area.y > 0. && main.work_area.height < main.frame.height);
    assert!(main.scale_factor >= 1.);
    for screen in info.screens.iter() {
        assert!(screen.color_managed && screen.color_profile.is_some());
        assert_eq!(screen.white_level, 1.);
    }

    // The app knows from the start where its window is.
    struct OnScreen(Rc<RefCell<Option<Screen>>>);
    impl App for OnScreen {
        fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
            self.0.replace(use_viewport().screen());
            rsx! { <Element /> }
        }
    }
    let seen = Rc::default();
    let app = Box::new(OnScreen(Rc::clone(&seen)));
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let window = host::open(mtm, app, &Default::default(), None);
    window.host().render();
    let seen = seen.take().expect("a screen");
    assert!(info.screens.contains(&seen));
}

/// A window that another one opens finds its images in the same place.
fn assets_of_every_window() {
    struct Picture;
    impl App for Picture {
        fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
            rsx! { <Image source={ImageSource::Path("logo.png".into())} /> }
        }
    }
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let asked = Rc::new(Cell::new(0));
    let count = asked.clone();
    host::use_assets(AssetLoader::new(move |path, request| {
        assert_eq!(path.to_str(), Some("logo.png"));
        count.set(count.get() + 1);
        request.fail("not needed");
    }));
    let owner = host::open(mtm, Box::new(Form::default()), &Default::default(), None);
    host::request_open(Box::new(Picture), Default::default(), Some(owner));
    let window = host::open_requested(mtm).pop().expect("a window");
    window.host().render();
    assert_eq!(asked.get(), 1);
    host::use_assets(AssetLoader::default());
}

/// Attached windows close with their owner, and a dialog takes its input.
fn windows_of_a_window() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let owner = host::open(mtm, Box::new(Form::default()), &Default::default(), None);
    let palette = Form::default();
    let open = |form: &Form, relation| {
        let config = AppConfig {
            relation,
            ..Default::default()
        };
        host::request_open(Box::new(form.clone()), config.into(), Some(owner.clone()));
        let window = host::open_requested(mtm).pop().expect("a window");
        native::join(window.native());
        assert!(!window.native().isVisible());
        window
    };
    let attached = open(&palette, WindowRelation::Attached);
    let above = attached.native().parentWindow();
    assert_eq!(above.as_deref(), Some(owner.native()));
    assert!(owner.native().canBecomeKeyWindow());

    let dialog = open(&Form::default(), WindowRelation::Dialog);
    assert!(!owner.native().canBecomeKeyWindow());
    assert!(attached.native().canBecomeKeyWindow());
    owner.host().record();
    let typed = |text| {
        let none = NSEventModifierFlags::empty();
        owner
            .native()
            .sendEvent(&key(NSEventType::KeyDown, none, text, text, 0x0c));
        !owner.host().take_recorded().is_empty()
    };
    assert!(!typed("q"));
    dialog.apply(WindowCommand::SetVisible(false));
    assert!(typed("q"), "a hidden dialog is not in the way");
    dialog.host().set_visible(true);
    dialog.host().request_close();
    assert!(typed("q"));
    dialog.close();

    // Each app stays the first time.
    let stays = || (owner.host().ask_to_close()).and_then(|host| native::find(mtm, &host));
    assert_eq!(stays().as_deref(), Some(owner.native()));
    assert_eq!(stays().as_deref(), Some(attached.native()));
    // Hiding it does not take it away from its owner.
    attached.apply(WindowCommand::SetVisible(false));
    assert_eq!(stays(), None);
    assert_eq!(palette.events.take(), ["should close", "should close"]);
    let config = AppConfig {
        relation: WindowRelation::Attached,
        ..Default::default()
    };
    host::request_open(
        Box::new(Form::default()),
        config.into(),
        Some(owner.clone()),
    );
    assert!(host::open_requested(mtm).is_empty());
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and there is no Drop.
    /// The parts of `NSDraggingInfo` that the view asks for.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = (Retained<NSPasteboard>, Cell<NSPoint>, Cell<NSDragOperation>)]
    struct Dragged;

    impl Dragged {
        #[unsafe(method_id(draggingPasteboard))]
        fn pasteboard(&self) -> Retained<NSPasteboard> {
            self.ivars().0.clone()
        }

        #[unsafe(method(draggingLocation))]
        fn location(&self) -> NSPoint {
            self.ivars().1.get()
        }

        #[unsafe(method(draggingSourceOperationMask))]
        fn allowed(&self) -> NSDragOperation {
            self.ivars().2.get()
        }
    }
);

/// Takes text and pictures as a copy, but reads them only at the drop.
struct Taker(Rc<RefCell<Vec<DataTransfer>>>);

impl App for Taker {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        let dropped = self.0.clone();
        rsx! {
            <Element
                style={{ width: Length::px(100.), height: Length::px(40.) }}
                on_drag_over={|event: &mut DragOverEvent| {
                    if event.data.has(PayloadKind::Text) || event.data.has(PayloadKind::Image) {
                        event.accept(DragEffect::Copy);
                    }
                }}
                on_drop={move |event: &mut DropEvent| {
                    event.data.items();
                    dropped.borrow_mut().push(event.data.clone());
                }}
            />
        }
    }
}

#[cfg(feature = "image-codecs")]
fn content_from_another_app() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let dropped = Rc::new(RefCell::default());
    let app = Box::new(Taker(dropped.clone()));
    let window = host::open(mtm, app, &Default::default(), None);
    window.host().render();
    let view = window.view();
    let image = ImageData::new(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
    let drag = |allowed, fill: &dyn Fn(&NSPasteboard)| {
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        fill(&pasteboard);
        let place = Cell::new(NSPoint::new(20., 780.));
        let dragged = Dragged::alloc(mtm).set_ivars((pasteboard, place, Cell::new(allowed)));
        let dragged: Retained<Dragged> = unsafe { msg_send![super(dragged), init] };
        // SAFETY: the view only calls the three methods above.
        let info = unsafe { &*(&raw const *dragged).cast::<ProtocolObject<dyn NSDraggingInfo>>() };
        let operation = view.draggingEntered(info);
        if operation == NSDragOperation::None {
            view.draggingExited(Some(info));
        } else {
            assert!(view.performDragOperation(info));
        }
        operation
    };
    let string = |kind, text: &str| {
        let text = NSString::from_str(text);
        move |board: &NSPasteboard| {
            board.setString_forType(&text, kind);
        }
    };
    let (text, url) = unsafe { (NSPasteboardTypeString, NSPasteboardTypeURL) };

    let every = NSDragOperation::Every;
    assert_eq!(drag(every, &string(text, "ä 中")), NSDragOperation::Copy);
    // A link in some browsers has no text.
    let address = "https://example.com/";
    let generic = NSDragOperation::Generic;
    assert_eq!(drag(generic, &string(url, address)), generic);
    let png = NSData::with_bytes(&image.to_png());
    drag(every, &|board| {
        board.setData_forType(Some(&png), unsafe { NSPasteboardTypePNG });
    });
    // Its source wants to get rid of it, and nobody here takes files.
    let refused = NSDragOperation::None;
    assert_eq!(drag(NSDragOperation::Move, &string(text, "a")), refused);
    let file = unsafe { NSPasteboardTypeFileURL };
    assert_eq!(drag(every, &string(file, "file:///tmp")), refused);

    let dropped = dropped.take();
    assert_eq!(dropped[0].text().as_deref(), Some("ä 中"));
    assert_eq!(dropped[1].text().as_deref(), Some(address));
    assert_eq!(dropped[2].image(), Some(image));
    assert_eq!(dropped.len(), 3);
    window.host().shutdown();
}

fn files_from_another_app() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    // Not the one that copy and paste use.
    let pasteboard = NSPasteboard::pasteboardWithUniqueName();
    let url = NSString::from_str("file:///tmp/a%20b.txt");
    pasteboard.setString_forType(&url, unsafe { NSPasteboardTypeFileURL });
    let allowed = Cell::new(NSDragOperation::Every);
    let dragged = Dragged::alloc(mtm).set_ivars((pasteboard, Cell::new(NSPoint::ZERO), allowed));
    let dragged: Retained<Dragged> = unsafe { msg_send![super(dragged), init] };
    let at = |x, y| {
        dragged.ivars().1.set(NSPoint::new(x, y));
        // SAFETY: the view only calls the three methods above.
        unsafe { &*(&raw const *dragged).cast::<ProtocolObject<dyn NSDraggingInfo>>() }
    };

    let form = Form::default();
    let window = host::open(mtm, Box::new(form.clone()), &Default::default(), None);
    window.host().render();
    let view = window.view();
    assert_eq!(view.draggingEntered(at(20., 780.)), NSDragOperation::Link);
    assert_eq!(view.draggingUpdated(at(300., 780.)), NSDragOperation::None);
    assert_eq!(form.events.take(), ["left"]);
    assert!(!view.performDragOperation(at(300., 780.)));
    view.draggingEntered(at(20., 780.));
    view.draggingExited(None);
    assert_eq!(form.events.take(), ["left"]);
    view.draggingEntered(at(20., 780.));
    assert!(view.performDragOperation(at(20., 780.)));
    assert_eq!(form.events.take(), ["dropped"]);
    window.host().shutdown();
}

#[cfg(feature = "image-codecs")]
fn pasteboard() {
    use super::clipboard::PasteboardClipboard;
    use rfgui::platform::Clipboard;
    let own = NSPasteboard::pasteboardWithUniqueName();
    let mut clipboard = PasteboardClipboard::new(own.clone());
    let image = ImageData::new(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
    let mut round = |items: Vec<DragPayload>| {
        clipboard.write(&items);
        DataTransfer::from(clipboard.read())
    };

    let text = DragPayload::Text("ä 中".into());
    let html = DragPayload::Html("<b>ä 中</b>".into());
    let read = round(vec![text, html, DragPayload::Image(image.clone())]);
    assert_eq!(read.text().as_deref(), Some("ä 中"));
    assert_eq!(read.html().as_deref(), Some("<b>ä 中</b>"));
    assert!(read.image().is_none(), "it comes with text");
    assert_eq!(
        round(vec![DragPayload::Image(image.clone())]).image(),
        Some(image.clone())
    );

    let files = ["/tmp/a b.txt", "/tmp"].map(|path| FileHandle::from(PathBuf::from(path)));
    let read = round(vec![DragPayload::Files(files.to_vec())])
        .files()
        .unwrap();
    let paths: Vec<_> = read.iter().map(|file| file.path().unwrap()).collect();
    assert_eq!(paths, ["/tmp/a b.txt", "/tmp"].map(std::path::Path::new));

    // Screenshots and older apps leave a TIFF.
    let png = NSData::with_bytes(&image.to_png());
    let tiff = NSImage::initWithData(NSImage::alloc(), &png)
        .unwrap()
        .TIFFRepresentation();
    own.clearContents();
    own.setData_forType(tiff.as_deref(), unsafe { NSPasteboardTypeTIFF });
    let size = DataTransfer::from(clipboard.read())
        .image()
        .map(|image| (image.width(), image.height()));
    assert_eq!(size, Some((2, 1)));
    own.clearContents();
}

/// The first window takes the graphics API that is starting. A start for
/// another kind of window, or that came to nothing, leaves it to the window.
fn early_graphics() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    for early in [
        EarlyGraphics::start(false, GpuMemory::Standard, || ()),
        EarlyGraphics::start(true, GpuMemory::Standard, || ()),
        EarlyGraphics::start(false, GpuMemory::Low, || ()),
        EarlyGraphics::default(),
    ] {
        host::use_graphics(early);
        let window = host::open(mtm, Box::new(Form::default()), &Default::default(), None);
        let attached = |viewport: &mut Viewport| viewport.has_surface();
        assert_eq!(window.host().with_viewport(attached), Some(true));
        window.host().render();
        window.host().shutdown();
    }
}

/// A surface of the system takes 16-bit output, and goes back to 8 bits.
fn color_output() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let mut config = WindowConfigMacOS::default();
    config.app.colors.output = ColorOutput::Extended;
    let window = host::open(mtm, Box::new(Form::default()), &config, None);
    let format = |hdr| {
        let mut screen = Screen::default();
        screen.hdr = hdr;
        window
            .host()
            .with_viewport(|viewport: &mut Viewport| viewport.set_screen(Some(screen)));
        window.host().render();
        let format = |viewport: &mut Viewport| format!("{:?}", viewport.surface_format());
        window.host().with_viewport(format).expect("a viewport")
    };
    let usual = format(false);
    assert_ne!(usual, "Rgba16Float");
    // The switch waits for pipelines, which other threads build.
    let is_extended = (0..2000).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(5));
        format(true) == "Rgba16Float"
    });
    assert!(is_extended);
    assert_eq!(format(false), usual);
    window.host().shutdown();
}

/// What the app says about memory is for all of its windows.
fn gpu_memory() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    for memory in [GpuMemory::Low, GpuMemory::Standard] {
        host::use_gpu_memory(memory);
        for _ in 0..2 {
            let window = host::open(mtm, Box::new(Form::default()), &Default::default(), None);
            let asked = |viewport: &mut Viewport| viewport.gpu_memory();
            assert_eq!(window.host().with_viewport(asked), Some(memory));
            window.host().shutdown();
        }
    }
}

/// The first question starts the exchange. The next frame has the answer.
#[cfg(feature = "accessibility")]
fn assistive_app_reads_the_view() {
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSArray;
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let window = host::open(mtm, Box::new(Form::default()), &Default::default(), None);
    window.host().render();
    // The roles of the window's content, below the root that AccessKit adds.
    let roles = || -> Vec<String> {
        let below = |object: &AnyObject| -> Vec<Retained<AnyObject>> {
            let found: Option<Retained<NSArray<AnyObject>>> =
                unsafe { msg_send![object, accessibilityChildren] };
            found.map_or_else(Vec::new, |found| found.to_vec())
        };
        let mut found = Vec::new();
        let mut open = below(window.view());
        while let Some(object) = open.pop() {
            let role: Option<Retained<NSString>> =
                unsafe { msg_send![&*object, accessibilityRole] };
            found.extend(role.map(|role| role.to_string()));
            open.extend(below(&object));
        }
        found
    };
    let field = String::from("AXTextArea");
    assert!(!roles().contains(&field));
    assert!(window.host().needs_frame());
    window.host().render();
    assert!(roles().contains(&field), "{:?}", roles());
    window.host().shutdown();
}
