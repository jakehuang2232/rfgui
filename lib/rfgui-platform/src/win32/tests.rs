//! Real messages sent to a real window, which is never shown.
use super::config::WindowConfigWindows;
use super::platform::PlatformWindows;
use super::window::NativeWindow;
use rfgui::app::{App, AppConfig, AppContext, AppEvent, WindowRelation};
use rfgui::host::WindowInput;
use rfgui::platform::{
    AssetLoader, Key, PlatformPointerButton, PlatformPointerEventKind as Kind, WindowCommand,
};
use rfgui::ui::RsxNode;
use rfgui::view::Viewport;
use std::cell::Cell;
use std::rc::Rc;
use windows::Win32::Foundation::{LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_A, VK_F4, VK_MENU};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetWindowRect, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
    SW_SHOWMINNOACTIVE, SendMessageW, ShowWindow, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_SYSKEYDOWN,
};

fn window(config: impl Into<WindowConfigWindows>) -> Rc<NativeWindow> {
    // SAFETY: each test has a thread of its own.
    let _ = unsafe { OleInitialize(None) };
    let window = NativeWindow::new(&config.into(), None).expect("a window");
    window.host().record();
    window
}

fn send(window: &NativeWindow, message: u32, wparam: usize, lparam: usize) -> LRESULT {
    let (wparam, lparam) = (WPARAM(wparam), LPARAM(lparam as isize));
    // SAFETY: the window belongs to this thread.
    unsafe { SendMessageW(window.native(), message, Some(wparam), Some(lparam)) }
}

fn at(x: i16, y: i16) -> usize {
    usize::from(x as u16) | usize::from(y as u16) << 16
}

fn press(key: VIRTUAL_KEY, scancode: usize, flags: usize) -> (usize, usize) {
    (key.0.into(), 1 | scancode << 16 | flags)
}

fn pointer(window: &NativeWindow) -> Vec<Kind> {
    (window.host().take_recorded().into_iter())
        .filter_map(|input| match input {
            WindowInput::Pointer(event) => Some(event.kind),
            // As a place that no test uses.
            WindowInput::PointerLeft => Some(Kind::Cancel),
            _ => None,
        })
        .collect()
}

#[test]
fn the_content_gets_the_size_it_asks_for() {
    for decorations in [true, false] {
        let window = window(AppConfig {
            initial_size: (320, 200),
            max_size: Some((500, 400)),
            decorations,
            ..Default::default()
        });
        let pixels = |length: f64| (length * window.scale()).round() as u32;
        assert_eq!(window.physical_size(), (pixels(320.), pixels(200.)));

        window.apply(WindowCommand::SetSize(410, 1000));
        let expected = (pixels(410.), pixels(400.));
        assert_eq!(window.physical_size(), expected);
        let sizes = window.host().take_recorded().into_iter();
        let sizes = sizes.filter_map(|input| match input {
            WindowInput::Window(AppEvent::Resized { width, height, .. }) => Some((width, height)),
            _ => None,
        });
        assert_eq!(sizes.collect::<Vec<_>>().last(), Some(&expected));
    }
}

#[test]
fn a_dialog_opens_on_the_screen_of_its_minimized_owner() {
    // SAFETY: each test has a thread of its own.
    let _ = unsafe { OleInitialize(None) };
    let owner = window(AppConfig {
        position: Some((40, 50)),
        initial_size: (600, 500),
        ..Default::default()
    });
    // Windows parks it far away.
    // SAFETY: the window belongs to this thread.
    let _ = unsafe { ShowWindow(owner.native(), SW_SHOWMINNOACTIVE) };
    let dialog = AppConfig {
        initial_size: (200, 100),
        relation: WindowRelation::Dialog,
        ..Default::default()
    };
    let dialog = NativeWindow::new(&dialog.into(), Some(owner.host())).expect("a window");
    let mut frame = RECT::default();
    // SAFETY: the rectangle is valid for the call.
    unsafe { GetWindowRect(dialog.native(), &mut frame) }.expect("a frame");
    assert!(frame.left > 0 && frame.top > 0, "{frame:?}");
}

#[test]
fn a_drag_goes_on_outside_of_the_window() {
    let window = window(AppConfig::default());
    send(&window, WM_LBUTTONDOWN, 1, at(10, 20));
    send(&window, WM_MOUSEMOVE, 1, at(-30, 20));
    // Windows likes to repeat itself.
    send(&window, WM_MOUSEMOVE, 1, at(-30, 20));
    send(&window, WM_LBUTTONUP, 0, at(-30, 20));
    // The press went elsewhere.
    send(&window, WM_LBUTTONUP, 0, at(10, 20));
    let length = |pixels: f64| (pixels / window.scale()) as f32;
    let to = |x: f64, y: f64| Kind::Move {
        x: length(x),
        y: length(y),
    };
    let expected = [
        to(10., 20.),
        Kind::Down(PlatformPointerButton::Left),
        to(-30., 20.),
        Kind::Up(PlatformPointerButton::Left),
        Kind::Cancel,
    ];
    assert_eq!(pointer(&window), expected);
}

#[test]
fn a_press_takes_its_text_along() {
    let window = window(AppConfig::default());
    let (key, bits) = press(VK_A, 0x1e, 0);
    // As the message loop leaves it.
    // SAFETY: the window belongs to this thread.
    let posted = unsafe {
        let window = Some(window.native());
        PostMessageW(window, WM_CHAR, WPARAM('a' as usize), LPARAM(bits as isize))
    };
    posted.expect("a message queue");
    send(&window, WM_KEYDOWN, key, bits);
    send(&window, WM_KEYUP, key, bits | 0xc000_0000);
    // A press that another window got.
    send(&window, WM_KEYUP, key, bits | 0xc000_0000);
    let keys = window.host().take_recorded().into_iter();
    let keys: Vec<_> = keys
        .filter_map(|input| match input {
            WindowInput::Key { event, text } => Some((event.key, event.pressed, text)),
            _ => None,
        })
        .collect();
    assert_eq!(
        keys,
        [
            (Key::KeyA, true, Some("a".into())),
            (Key::KeyA, false, None)
        ]
    );
}

#[test]
fn text_without_a_key_comes_in_halves() {
    let window = window(AppConfig::default());
    // The first one never gets its other half.
    for unit in [0xd840, 'x' as usize, 0xd840, 0xdc0b] {
        send(&window, WM_CHAR, unit, 0);
    }
    let texts = window.host().take_recorded().into_iter();
    let texts: Vec<_> = texts
        .filter_map(|input| match input {
            WindowInput::ImeCommit(text) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["x", "𠀋"]);
}

/// Stays the first time.
#[derive(Default)]
struct Careful(Rc<Cell<u32>>);

impl App for Careful {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        RsxNode::fragment(Vec::new())
    }

    fn should_close(&mut self, _: &mut AppContext<'_>) -> bool {
        self.0.set(self.0.get() + 1);
        self.0.get() > 1
    }
}

#[test]
fn alt_f4_asks_the_app() {
    // SAFETY: each test has a thread of its own.
    let _ = unsafe { OleInitialize(None) };
    let window = NativeWindow::new(&Default::default(), None).expect("a window");
    let platform = PlatformWindows::new(window.clone(), AssetLoader::default());
    let mut viewport = Viewport::with_platform(platform);
    let asked = Rc::<Cell<u32>>::default();
    viewport.set_app(Box::new(Careful(asked.clone())));
    window.host().connect(viewport, |_| {});

    const ALT_IS_DOWN: usize = 1 << 29;
    for count in 1..=2 {
        // On its own, Alt must not open the menu of the window.
        let (key, bits) = press(VK_MENU, 0x38, ALT_IS_DOWN);
        send(&window, WM_SYSKEYDOWN, key, bits);
        let (key, bits) = press(VK_F4, 0x3e, ALT_IS_DOWN);
        send(&window, WM_SYSKEYDOWN, key, bits);
        let mut message = MSG::default();
        // SAFETY: the messages belong to this thread.
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
        assert_eq!(asked.get(), count);
        assert_eq!(window.host().is_closing(), count == 2);
    }
}
