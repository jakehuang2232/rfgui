use super::*;
use rfgui::{
    platform::{HeadlessBackend, PlatformKeyEvent},
    ui::{Shortcut, ShortcutMap, rsx},
    view::{Element, TextArea},
};
use std::{cell::Cell, rc::Rc};

fn press(key: Key, modifiers: Modifiers) -> PlatformKeyEvent {
    PlatformKeyEvent {
        key,
        modifiers,
        characters: None,
        pressed: true,
        repeat: false,
        is_composing: false,
        timestamp: rfgui::time::Instant::now(),
    }
}

fn editor(bindings: ShortcutMap) -> Viewport {
    let mut v = Viewport::new();
    v.set_size(300, 120);
    v.render_rsx(&rsx! {<Element shortcuts={bindings}><TextArea auto_focus/></Element>})
        .unwrap();
    assert!(v.focused_node_id().is_some());
    v
}

fn value(v: &Viewport) -> String {
    v.semantic_tree()
        .nodes()
        .iter()
        .find(|n| n.editor.is_some())
        .unwrap()
        .properties
        .value
        .clone()
        .unwrap_or_default()
}

#[test]
fn editor_clipboard_precedes_shortcuts_and_only_pastes_once() {
    let mut host = HeadlessBackend::default();
    host.clipboard.set("clip");
    let count = Rc::new(Cell::new(0));
    let calls = count.clone();
    let mut v = editor(
        ShortcutMap::new().bind(Shortcut::primary(Key::KeyV), move |_| {
            calls.set(calls.get() + 1)
        }),
    );
    let input = press(Key::KeyV, Modifiers::PRIMARY | Modifiers::CAPS_LOCK);
    dispatch(&mut v, &input, host.services(), false, false);
    assert_eq!(count.get(), 0);
    assert_eq!(value(&v), "clip");
    let mut v = editor(ShortcutMap::new());
    dispatch(&mut v, &input, host.services(), true, false);
    dispatch(
        &mut v,
        &press(Key::KeyV, Modifiers::CTRL | Modifiers::META),
        host.services(),
        false,
        false,
    );
    dispatch(
        &mut v,
        &PlatformKeyEvent {
            is_composing: true,
            ..input.clone()
        },
        host.services(),
        false,
        false,
    );
    assert_eq!(value(&v), "");
    dispatch(&mut v, &input, host.services(), false, false);
    dispatch(
        &mut v,
        &PlatformKeyEvent {
            repeat: true,
            ..input.clone()
        },
        host.services(),
        false,
        false,
    );
    dispatch(
        &mut v,
        &PlatformKeyEvent {
            pressed: false,
            ..input
        },
        host.services(),
        false,
        false,
    );
    assert_eq!(value(&v), "clip");
}

#[test]
fn altgr_text_reaches_the_editor_and_command_text_does_not() {
    let mut host = HeadlessBackend::default();
    let mut v = editor(ShortcutMap::new());
    for (mods, text) in [
        (Modifiers::empty(), "a"),
        (Modifiers::SHIFT, "A"),
        (Modifiers::ALT | Modifiers::CTRL, "a"),
        (Modifiers::ALT | Modifiers::CTRL, "ą"),
        (Modifiers::PRIMARY, "x"),
        (Modifiers::empty(), "\u{f703}"),
        (Modifiers::empty(), "\n"),
    ] {
        let input = PlatformKeyEvent {
            characters: Some(text.into()),
            ..press(Key::KeyA, mods)
        };
        dispatch(
            &mut v,
            &input,
            host.services(),
            false,
            distinct_layout_text(text, Some("a")),
        );
    }
    assert_eq!(value(&v), "aAą");
}

#[test]
fn consumed_press_does_not_generate_a_second_app_text_event() {
    use rfgui::app::{App, AppContext};
    use rfgui::ui::RsxNode;
    #[derive(Default)]
    struct Observer(Rc<Cell<(usize, usize)>>);
    impl App for Observer {
        fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
            unreachable!()
        }
        fn on_event(&mut self, input: &AppEvent, _: &mut AppContext<'_>) {
            let (keys, text) = self.0.get();
            self.0.set((
                keys + usize::from(matches!(input, AppEvent::Key(_))),
                text + usize::from(matches!(input, AppEvent::TextInput(_))),
            ));
        }
    }
    let mut v = Viewport::new();
    let app = Observer::default();
    let log = app.0.clone();
    v.set_app(Box::new(app));
    let map = ShortcutMap::new().bind(Shortcut::plain(Key::KeyA), |_| {});
    v.render_rsx(&rsx! {<Element shortcuts={map}/>}).unwrap();
    let mut host = HeadlessBackend::default();
    let input = PlatformKeyEvent {
        characters: Some("a".into()),
        ..press(Key::KeyA, Modifiers::empty())
    };
    assert!(dispatch(&mut v, &input, host.services(), false, false).handled);
    assert_eq!(log.get(), (1, 0));
    v.set_host_focus(false);
    dispatch(&mut v, &input, host.services(), false, false);
    assert_eq!(log.get(), (1, 0));
}

#[test]
fn ctrl_alt_letters_require_a_distinct_layout_glyph() {
    assert!(!distinct_layout_text("a", Some("a")));
    assert!(!distinct_layout_text("A", Some("a")));
    assert!(!distinct_layout_text("a", None));
    assert!(distinct_layout_text("ą", Some("a")));
}
