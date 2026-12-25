//! Real AppKit events sent to a real view. The window is never shown.
#![allow(dead_code)]
use super::config::{TrafficLights, Vibrancy, WindowConfigMacOS};
use super::event::HostEvent;
use super::host;
use super::native::first_to_stay;
use super::platform::PlatformMacOS;
use super::queue::WindowHost;
use super::view::RfguiView;
use super::window::MacWindow;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSDragOperation,
    NSDraggingDestination, NSDraggingInfo, NSEvent, NSEventModifierFlags, NSEventType,
    NSFloatingWindowLevel, NSPasteboard, NSPasteboardTypeFileURL, NSTextInputClient,
    NSWindowButton, NSWindowStyleMask,
};
use objc2_foundation::{NSObject, NSPoint, NSRange, NSSize, NSString};
use rfgui::app::{App, AppConfig, AppContext, WindowMode, WindowRelation, WindowTheme};
use rfgui::platform::{ImeCommand, Key, Modifiers, Platform, PlatformPointerButton, WindowCommand};
use rfgui::style::{Layout, Length};
use rfgui::ui::{
    Binding, ClickEvent, DragEffect, DragLeaveEvent, DragOverEvent, DropEvent, RsxNode, rsx,
};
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

struct Recorder(Rc<RefCell<Vec<HostEvent>>>);

impl WindowHost for Recorder {
    fn event(&mut self, event: HostEvent) {
        self.0.borrow_mut().push(event);
    }
    fn render(&mut self) {}
    fn flush(&mut self) {}
    fn should_close(&mut self) -> bool {
        true
    }
    fn shutdown(&mut self) {}
}

struct Fixture {
    window: Rc<MacWindow>,
    platform: PlatformMacOS,
    events: Rc<RefCell<Vec<HostEvent>>>,
}

impl Fixture {
    fn new() -> Self {
        let mtm = MainThreadMarker::new().expect("runs on the main thread");
        let window = Rc::new(MacWindow::new(mtm, &Default::default(), None));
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
        ("system_theme", system_theme),
        ("apps_in_two_windows", apps_in_two_windows),
        ("files_from_another_app", files_from_another_app),
        ("window_options", window_options),
        ("windows_of_a_window", windows_of_a_window),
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
        .map(|form| host::open(mtm, Box::new(form.clone()), &Default::default(), None));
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

    let native = windows[1].view().window().expect("a window");
    native.performClose(None);
    assert!(!windows[1].queue().is_closing());
    native.performClose(None);
    assert!(windows[1].queue().is_closing());
    assert!(windows[1].queue().shutdown());
    assert!(windows[0].queue().shutdown());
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
    let events = Rc::new(RefCell::default());
    bare.connect(Box::new(Recorder(events.clone())));
    native.setFrameOrigin(NSPoint::new(31., native.frame().origin.y));
    let (x, y) = (31. * bare.view().scale(), 40. * bare.view().scale());
    let (x, y) = (x as i32, y as i32);
    assert_eq!(events.take(), [HostEvent::Moved { x, y }]);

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
        PlatformMacOS::new(owner.clone()).open_window(form.clone(), config.into());
        let window = host::open_requested(mtm).pop().expect("a window");
        window.join_owner();
        assert!(!window.native().isVisible());
        window
    };
    let attached = open(&palette, WindowRelation::Attached);
    assert!(Rc::ptr_eq(&attached.owner().expect("an owner"), &owner));
    assert!(owner.native().canBecomeKeyWindow());

    let dialog = open(&Form::default(), WindowRelation::Dialog);
    assert!(!owner.native().canBecomeKeyWindow());
    assert!(attached.native().canBecomeKeyWindow());
    let events = Rc::new(RefCell::default());
    owner.connect(Box::new(Recorder(events.clone())));
    let typed = |text| {
        let none = NSEventModifierFlags::empty();
        owner
            .native()
            .sendEvent(&key(NSEventType::KeyDown, none, text, text, 0x0c));
        !events.take().is_empty()
    };
    assert!(!typed("q"));
    dialog.queue().request_close();
    assert!(typed("q"));
    dialog.close();

    assert_eq!(
        first_to_stay(owner.native()).as_deref(),
        Some(attached.native())
    );
    assert_eq!(first_to_stay(owner.native()), None);
    assert_eq!(palette.events.take(), ["should close", "should close"]);
    owner.queue().request_close();
    PlatformMacOS::new(owner.clone()).open_window(
        Form::default(),
        AppConfig {
            relation: WindowRelation::Attached,
            ..Default::default()
        }
        .into(),
    );
    assert!(host::open_requested(mtm).is_empty());
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and there is no Drop.
    /// The parts of `NSDraggingInfo` that the view asks for.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = (Retained<NSPasteboard>, Cell<NSPoint>)]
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
    }
);

fn files_from_another_app() {
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    // Not the one that copy and paste use.
    let pasteboard = NSPasteboard::pasteboardWithUniqueName();
    let url = NSString::from_str("file:///tmp/a%20b.txt");
    pasteboard.setString_forType(&url, unsafe { NSPasteboardTypeFileURL });
    let dragged = Dragged::alloc(mtm).set_ivars((pasteboard, Cell::new(NSPoint::ZERO)));
    let dragged: Retained<Dragged> = unsafe { msg_send![super(dragged), init] };
    let at = |x, y| {
        dragged.ivars().1.set(NSPoint::new(x, y));
        // SAFETY: the view only calls the two methods above.
        unsafe { &*(&raw const *dragged).cast::<ProtocolObject<dyn NSDraggingInfo>>() }
    };

    let form = Form::default();
    let window = host::open(mtm, Box::new(form.clone()), &Default::default(), None);
    window.queue().render();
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
    window.queue().shutdown();
}

/// The first question starts the exchange. The next frame has the answer.
#[cfg(feature = "accessibility")]
fn assistive_app_reads_the_view() {
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSArray;
    let mtm = MainThreadMarker::new().expect("runs on the main thread");
    let window = host::open(mtm, Box::new(Form::default()), &Default::default(), None);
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
