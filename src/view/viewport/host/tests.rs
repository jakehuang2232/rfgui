use super::*;
use crate::app::WheelConfig;
use crate::platform::{
    AccessibilityRequest, Clipboard, Key, PlatformPointerEventKind as Kind, PointerType,
    RecordingPlatform, WheelPhase, WindowCommand,
};
use crate::style::Length;
use crate::ui::{
    AriaRole, ClickEvent, KeyDownEvent, NodeRef, Semantics, Shortcut, ShortcutMap, WheelEvent, rsx,
};
use crate::view::{Element as Host, TextArea};
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<String>>>;

struct Page {
    log: Log,
    tree: Box<dyn Fn() -> RsxNode>,
}

impl App for Page {
    fn on_ready(&mut self, _: &mut AppContext<'_>) {
        self.log.borrow_mut().push("ready".into());
    }
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        (self.tree)()
    }
    fn on_event(&mut self, event: &AppEvent, _: &mut AppContext<'_>) {
        self.log.borrow_mut().push(match event {
            AppEvent::Pointer(event) => match event.kind {
                Kind::Move { x, y } => format!("move {x} {y}"),
                Kind::Down(_) => "down".into(),
                Kind::Up(_) => "up".into(),
                Kind::Click(_) => "click".into(),
                Kind::Cancel => "cancel".into(),
            },
            AppEvent::Wheel(event) => format!("wheel {} {}", event.delta_x, event.delta_y),
            AppEvent::Key(_) => "key".into(),
            AppEvent::TextInput(input) => format!("text {}", input.text),
            _ => return,
        });
    }
}

fn page(tree: impl Fn() -> RsxNode + 'static) -> (Viewport, Log) {
    let log = Log::default();
    let mut view = Viewport::with_platform(RecordingPlatform::default());
    view.set_size(200, 100);
    view.set_app(Box::new(Page {
        log: log.clone(),
        tree: Box::new(tree),
    }));
    view.render_frame();
    view.run_layout_pass();
    assert_eq!(taken(&log), ["ready"]);
    (view, log)
}

fn taken(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

fn platform(view: &mut Viewport) -> &mut RecordingPlatform {
    view.platform_mut().unwrap()
}

fn pointer(kind: Kind) -> PlatformPointerEvent {
    PlatformPointerEvent {
        kind,
        pointer_id: 0,
        pointer_type: PointerType::Mouse,
        pressure: 0.,
    }
}

fn press(key: Key, modifiers: Modifiers) -> PlatformKeyEvent {
    PlatformKeyEvent {
        key,
        modifiers,
        characters: None,
        pressed: true,
        repeat: false,
        is_composing: false,
        timestamp: Instant::now(),
    }
}

fn take_redraw(view: &mut Viewport) -> bool {
    std::mem::take(&mut platform(view).redraws) != 0
}

fn value(view: &Viewport) -> String {
    let tree = view.semantic_tree();
    let editor = tree.nodes().iter().find(|node| node.editor.is_some());
    editor.unwrap().properties.value.clone().unwrap_or_default()
}

#[test]
fn the_latest_move_arrives_with_a_frame_or_before_the_next_event() {
    let (mut view, log) = page(|| rsx! { <Host/> });
    take_redraw(&mut view);
    for x in [1., 2., 3.] {
        view.dispatch_app_pointer(&pointer(Kind::Move { x, y: 0. }));
    }
    assert!(take_redraw(&mut view));
    assert!(log.borrow().is_empty());
    view.render_frame();
    assert_eq!(taken(&log), ["move 3 0"]);

    view.dispatch_app_pointer(&pointer(Kind::Move { x: 4., y: 0. }));
    view.dispatch_app_pointer(&pointer(Kind::Down(PointerButton::Left)));
    view.dispatch_app_pointer(&pointer(Kind::Move { x: 5., y: 0. }));
    view.dispatch_app_pointer(&pointer(Kind::Up(PointerButton::Left)));
    assert_eq!(taken(&log), ["move 4 0", "down", "move 5 0", "up", "click"]);
    view.render_frame();
    assert!(log.borrow().is_empty());

    view.dispatch_app_pointer(&pointer(Kind::Move { x: 6., y: 0. }));
    view.set_modifiers(Modifiers::SHIFT);
    assert_eq!(taken(&log), ["move 6 0"]);

    view.dispatch_app_pointer(&pointer(Kind::Move { x: 7., y: 0. }));
    view.detach_surface();
    view.render_frame();
    assert!(log.borrow().is_empty());
}

#[test]
fn a_click_reaches_the_element_and_its_requests_the_platform_in_order() {
    let node = NodeRef::new();
    let target = node.clone();
    let (mut view, _) = page(move || {
        rsx! { <Host node_ref={target.clone()}
        style={{ width: Length::px(50.), height: Length::px(50.) }}
        on_click={|_: &mut ClickEvent| {
            let viewport = crate::ui::use_viewport();
            viewport.set_cursor(Some(Cursor::Wait));
            viewport.request_redraw();
        }}/> }
    });
    view.dispatch_app_pointer(&pointer(Kind::Move { x: 5., y: 5. }));
    view.dispatch_app_pointer(&pointer(Kind::Down(PointerButton::Left)));
    take_redraw(&mut view);
    view.dispatch_app_pointer(&pointer(Kind::Up(PointerButton::Left)));
    assert!(take_redraw(&mut view));
    view.render_frame();
    assert_eq!(platform(&mut view).cursors.last(), Some(&Cursor::Wait));
}

#[test]
fn a_set_cursor_stays_until_it_is_released() {
    let mut view = Viewport::with_platform(RecordingPlatform::default());
    ViewportControl::new(&mut view).set_cursor(Some(Cursor::Wait));
    view.flush_platform();
    ViewportControl::new(&mut view).set_cursor(Some(Cursor::Wait));
    view.flush_platform();
    ViewportControl::new(&mut view).set_cursor(None);
    view.flush_platform();
    assert_eq!(platform(&mut view).cursors, [Cursor::Wait, Cursor::Default]);
}

#[test]
fn a_new_size_and_scale_take_effect_and_ask_for_a_frame() {
    let (mut view, _) = page(|| rsx! { <Host/> });
    take_redraw(&mut view);
    view.dispatch_app_event(&AppEvent::Resized {
        width: 600,
        height: 300,
        scale: 2.,
    });
    assert_eq!(view.logical_size(), (300., 150.));
    assert!(take_redraw(&mut view));
}

#[test]
fn a_wheel_is_scaled_once_for_the_app_and_the_elements() {
    let seen = Log::default();
    let sink = seen.clone();
    let (mut view, log) = page(move || {
        let sink = sink.clone();
        rsx! { <Host style={{ width: Length::px(200.), height: Length::px(100.) }}
        on_wheel={move |event: &mut WheelEvent| {
            sink.borrow_mut().push(format!("wheel {} {}", event.delta_x, event.delta_y));
        }}/> }
    });
    view.set_wheel_config(WheelConfig {
        mouse_line_step: 10.,
        touchpad_pixel_scale: 2.,
        touchpad_deadzone: 1.,
    });
    let mut send = |delta_mode, delta_x, delta_y| {
        view.dispatch_app_wheel(&PlatformWheelEvent {
            delta_x,
            delta_y,
            position: (5., 5.),
            modifiers: Modifiers::empty(),
            delta_mode,
            phase: WheelPhase::Changed,
            timestamp: Instant::now(),
        });
    };
    send(WheelDeltaMode::Line, -1., 3.);
    send(WheelDeltaMode::Pixel, 0.25, 4.);
    send(WheelDeltaMode::Pixel, 0.25, 0.);
    assert_eq!(*log.borrow(), ["wheel -10 30", "wheel 0 8"]);
    assert_eq!(*seen.borrow(), *log.borrow());
}

#[test]
fn the_keys_of_the_platform_reach_the_clipboard_once() {
    for (shortcut, held) in [
        (DefaultShortcut::standard(), Modifiers::CTRL),
        (DefaultShortcut::apple(), Modifiers::META),
    ] {
        for clipboard_events in [false, true] {
            let mut clipboard = crate::platform::NullClipboard::default();
            clipboard.set("clip");
            let mut view = Viewport::with_platform(RecordingPlatform {
                shortcut: Some(shortcut.clone()),
                clipboard,
                clipboard_events,
                ..Default::default()
            });
            // An editor keeps these keys, whatever is bound around it.
            let shadowed = ShortcutMap::new().bind(Shortcut::primary(Key::KeyV), |_| panic!());
            view.render_rsx(&rsx! { <Host shortcuts={shadowed}><TextArea auto_focus/></Host> })
                .unwrap();
            let paste = press(Key::KeyV, held | Modifiers::CAPS_LOCK);
            for ignored in [
                press(Key::KeyV, Modifiers::CTRL | Modifiers::META),
                PlatformKeyEvent {
                    is_composing: true,
                    ..paste.clone()
                },
                PlatformKeyEvent {
                    repeat: true,
                    ..paste.clone()
                },
                PlatformKeyEvent {
                    pressed: false,
                    ..paste.clone()
                },
            ] {
                view.dispatch_app_key(&ignored, None);
                assert_eq!(value(&view), "");
            }
            view.dispatch_app_key(&paste, None);
            assert_eq!(value(&view), if clipboard_events { "" } else { "clip" });
            if clipboard_events {
                continue;
            }
            view.dispatch_app_key(&press(Key::KeyA, held), None);
            view.dispatch_app_key(&press(Key::KeyX, held), None);
            assert_eq!(value(&view), "");
        }
    }
}

#[test]
fn text_of_a_key_that_something_used_is_not_typed() {
    let bound = || ShortcutMap::new().bind(Shortcut::plain(Key::F1), |_| {});
    let (mut view, log) =
        page(move || rsx! { <Host shortcuts={bound()}><TextArea auto_focus/></Host> });
    let none = Modifiers::empty();
    assert!(
        view.dispatch_app_key(&press(Key::F1, none), Some("x"))
            .handled
    );
    view.dispatch_app_key(&press(Key::KeyA, none), Some("ą"));
    assert_eq!(taken(&log), ["key", "key", "text ą"]);
    assert_eq!(value(&view), "ą");
    view.set_host_focus(false);
    view.dispatch_app_key(&press(Key::KeyA, none), Some("a"));
    assert!(log.borrow().is_empty());
}

#[test]
fn a_requested_paste_comes_after_everything_else_was_carried_out() {
    let (mut view, log) = page(|| {
        rsx! { <Host on_key_down={|event: &mut KeyDownEvent| {
            event.meta.viewport().write_clipboard("new");
            event.meta.viewport().request_paste();
            event.meta.viewport().window_command(WindowCommand::Minimize);
        }}><TextArea auto_focus/></Host> }
    });
    view.dispatch_app_key(&press(Key::F1, Modifiers::empty()), None);
    assert_eq!(value(&view), "new");
    assert_eq!(taken(&log), ["key"]);
    let host = platform(&mut view);
    assert_eq!(host.window, [WindowCommand::Minimize]);
    assert_eq!(host.clipboard.get().as_deref(), Some("new"));
}

#[test]
fn assistive_technology_gets_the_tree_and_acts_through_the_platform() {
    let clicks = Rc::new(RefCell::new(0));
    let clicked = clicks.clone();
    let (mut view, _) = page(move || {
        let clicked = clicked.clone();
        rsx! { <Host>
            <Host focusable semantics={Semantics::new(AriaRole::Button).label("Save")}
                on_click={move |_: &mut ClickEvent| *clicked.borrow_mut() += 1}/>
            <TextArea auto_focus content="hello"/>
        </Host> }
    });
    assert!(platform(&mut view).semantics.is_none());

    platform(&mut view).accessibility_active = true;
    view.set_scale_factor(2.);
    view.render_frame();
    let tree = platform(&mut view).semantics.take().unwrap();
    assert_eq!(
        (tree.logical_size(), tree.scale_factor()),
        ((100., 50.), 2.)
    );
    let find = |role| {
        tree.nodes()
            .iter()
            .find(|n| n.properties.role == role)
            .unwrap()
    };
    platform(&mut view).accessibility_requests = vec![
        AccessibilityRequest::Select {
            editor: find(AriaRole::TextBox).clone(),
            anchor: 1,
            focus: 3,
        },
        AccessibilityRequest::Action {
            target: find(AriaRole::Button).id.clone(),
            action: SemanticAction::Activate,
        },
    ];
    view.render_frame();
    assert_eq!(*clicks.borrow(), 1);
    let tree = platform(&mut view).semantics.take().unwrap();
    let editor = tree.nodes().iter().find_map(|n| n.editor.as_ref()).unwrap();
    assert_eq!((editor.anchor, editor.focus), (1, 3));
}

#[test]
fn two_requests_to_open_the_same_leave_it_open() {
    let open = crate::ui::Binding::new(false);
    let shown = open.clone();
    let (mut view, _) = page(move || {
        let toggled = open.clone();
        rsx! { <Host focusable semantics={Semantics::new(AriaRole::Button).expanded(open.get_committed())}
            on_click={move |_: &mut ClickEvent| toggled.update(|open| *open = !*open)}/> }
    });
    let mut ask = |action| {
        let target = view.semantic_tree().nodes()[0].id.clone();
        let request = AccessibilityRequest::Action { target, action };
        platform(&mut view).accessibility_requests = vec![request.clone(), request];
        view.render_frame();
        shown.get_committed()
    };
    assert!(ask(SemanticAction::Expand));
    assert!(ask(SemanticAction::Expand));
    assert!(!ask(SemanticAction::Collapse));
    assert!(!ask(SemanticAction::Collapse));
}

#[test]
fn a_new_last_line_scrolls_into_view() {
    use crate::style::{Layout, ScrollDirection, flex};
    // The text area scrolls itself, or what is around it does.
    for own in [true, false] {
        let text = crate::ui::Binding::new(String::new());
        let (mut view, _) = page(move || {
            rsx! { <Host style={{
                width: Length::px(150.),
                height: Length::px(60.),
                layout: Layout::flex().column(),
                scroll_direction: if own { ScrollDirection::None } else { ScrollDirection::Vertical },
            }}>
                <TextArea auto_focus binding={text.clone()}
                    style={{ flex: flex().grow(if own { 1. } else { 0. }) }}/>
            </Host> }
        });
        let area = view.focused_node_id().unwrap();
        for _ in 0..8 {
            view.dispatch_app_key(&press(Key::Enter, Modifiers::empty()), None);
            view.render_frame();
            view.run_layout_pass();
            view.reveal_caret();
            view.run_layout_pass();
        }
        let scroller = if own {
            area
        } else {
            view.scene.ui_root_keys[0]
        };
        let extent = view.node_arena().scroll_extent(scroller);
        assert!(extent.max.1 > 60., "{own} {extent:?}");
        // Scrolling by whole device pixels may leave up to half of one.
        assert!(
            (extent.max.1 - extent.offset.1).abs() <= 0.5,
            "{own} {extent:?}"
        );
    }
}
