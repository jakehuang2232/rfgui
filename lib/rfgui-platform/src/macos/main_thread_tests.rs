//! Real AppKit events sent to a real view. The window is never shown.
#![allow(dead_code)]
use super::event::HostEvent;
use super::host;
use super::platform::PlatformMacOS;
use super::queue::WindowHost;
use super::view::RfguiView;
use super::window::MacWindow;
use crate::AppConfig;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSEvent,
    NSEventModifierFlags, NSEventType, NSTextInputClient,
};
use objc2_foundation::{NSPoint, NSRange, NSSize, NSString};
use rfgui::app::{App, AppContext, AppEvent, WindowMode, WindowTheme};
use rfgui::platform::{ImeCommand, Key, Modifiers, Platform, PlatformPointerButton, WindowCommand};
use rfgui::style::{Layout, Length};
use rfgui::ui::{Binding, ClickEvent, RsxNode, rsx};
use rfgui::view::{Element, TextArea};
use std::cell::{Cell, RefCell};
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
                />
                <TextArea auto_focus binding={text} style={{ width: Length::px(100.) }} />
            </Element>
        }
    }

    fn on_event(&mut self, event: &AppEvent, _ctx: &mut AppContext<'_>) {
        if *event == AppEvent::CloseRequested {
            self.events.borrow_mut().push("close requested");
        }
    }

    fn on_shutdown(&mut self, _ctx: &mut AppContext<'_>) {
        self.events.borrow_mut().push("shutdown");
    }
}

struct Recorder(Rc<RefCell<Vec<HostEvent>>>);

impl WindowHost for Recorder {
    fn event(&mut self, event: HostEvent) {
        self.0.borrow_mut().push(event);
    }
    fn render(&mut self) {}
    fn flush(&mut self) {}
    fn shutdown(&mut self, _closing: bool) {}
}

struct Fixture {
    window: Rc<MacWindow>,
    platform: PlatformMacOS,
    events: Rc<RefCell<Vec<HostEvent>>>,
}

impl Fixture {
    fn new() -> Self {
        let mtm = MainThreadMarker::new().expect("runs on the main thread");
        let window = Rc::new(MacWindow::new(mtm, &AppConfig::default()));
        let events = Rc::new(RefCell::default());
        window.connect(Box::new(Recorder(events.clone())));
        Self {
            platform: PlatformMacOS::new(window.clone()),
            window,
            events,
        }
    }

    fn take(&self) -> Vec<HostEvent> {
        self.events.take()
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

fn key(
    kind: NSEventType,
    flags: NSEventModifierFlags,
    text: &str,
    plain: &str,
    code: u16,
) -> objc2::rc::Retained<NSEvent> {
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
        ("system_theme", system_theme),
        ("apps_in_two_windows", apps_in_two_windows),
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
        HostEvent::Key { event: down, text },
        HostEvent::Key {
            event: up,
            text: None,
        },
        HostEvent::Key {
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
        HostEvent::Modifiers(modifiers),
        HostEvent::Key { event, text },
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
    assert_eq!(
        fixture.take(),
        [
            HostEvent::PointerMoved { x: -20., y: -10. },
            HostEvent::PointerButton {
                button: PlatformPointerButton::Left,
                pressed: false,
            },
        ]
    );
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
        HostEvent::ImeEnabled,
        HostEvent::ImePreedit(shown),
        HostEvent::ImePreedit(cleared),
        HostEvent::ImeCommit(text),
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
    assert!(matches!(fixture.take().last(), Some(HostEvent::ImeCommit(text)) if text == "🎉"));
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
    assert_eq!(fixture.take(), [HostEvent::ImeDisabled]);
    assert!(!fixture.window.view().hasMarkedText());
}

fn window_size_and_close() {
    let mut fixture = Fixture::new();
    let view = fixture.window.view();
    let scale = view.scale();
    assert_eq!(scale, view.window().expect("a window").backingScaleFactor());
    view.setFrameSize(NSSize::new(300., 200.));
    assert_eq!(
        fixture.take(),
        [HostEvent::Resized {
            width: (300. * scale) as u32,
            height: (200. * scale) as u32,
        }]
    );
    view.setFrameSize(NSSize::new(300., 200.));
    assert!(fixture.take().is_empty());
    fixture.platform.apply_window(WindowCommand::Close);
    assert!(fixture.window.queue().is_closing());
}

/// Only the ways that need no visible window.
fn window_mode() {
    let mut fixture = Fixture::new();
    let mut modes = |command| {
        fixture.platform.apply_window(command);
        let events = fixture.take().into_iter();
        let modes = events.filter_map(|event| match event {
            HostEvent::ModeChanged(mode) => Some(mode),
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
    let fixture = Fixture::new();
    assert_eq!(fixture.platform.info().theme, WindowTheme::Light);
    for (name, theme) in [
        (unsafe { NSAppearanceNameDarkAqua }, WindowTheme::Dark),
        (unsafe { NSAppearanceNameAqua }, WindowTheme::Light),
    ] {
        look(name);
        assert_eq!(fixture.platform.info().theme, theme);
        assert!(fixture.window.queue().needs_frame());
        fixture.window.queue().render();
    }
    app.setAppearance(None);
}

/// The real path from a native event to the app. Each window keeps to itself.
fn apps_in_two_windows() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let forms = [Form::default(), Form::default()];
    let windows = forms
        .each_ref()
        .map(|form| host::open(mtm, Box::new(form.clone()), &AppConfig::default()));
    for window in &windows {
        window.view().focus_changed(true);
        window.queue().render();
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
        assert!(windows[1].queue().needs_frame());
        windows[1].queue().render();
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

    windows[1].queue().request_close();
    assert!(windows[1].queue().shutdown());
    assert!(windows[0].queue().shutdown());
    assert_eq!(*forms[1].events.borrow(), ["close requested", "shutdown"]);
    assert_eq!(*forms[0].events.borrow(), ["shutdown"]);
}

/// The first question starts the exchange. The next frame has the answer.
#[cfg(feature = "accessibility")]
fn assistive_app_reads_the_view() {
    use objc2::runtime::AnyObject;
    use objc2::{msg_send, rc::Retained};
    use objc2_foundation::NSArray;
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let window = host::open(mtm, Box::new(Form::default()), &AppConfig::default());
    window.queue().render();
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
    assert!(window.queue().needs_frame());
    window.queue().render();
    assert!(roles().contains(&field), "{:?}", roles());
    window.queue().shutdown();
}
