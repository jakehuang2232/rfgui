use super::*;
use crate::platform::Key;
use crate::ui::{FocusReason, KeyboardActivation, NodeRef, Shortcut, ShortcutMap, rsx};
use crate::view::{Element as Host, TextArea};
use std::{cell::Cell, rc::Rc};

type Counter = Rc<Cell<usize>>;

fn map(key: Shortcut, calls: &Counter) -> ShortcutMap {
    let calls = calls.clone();
    ShortcutMap::new().bind(key, move |_| calls.set(calls.get() + 1))
}

fn key(key: Key) -> PlatformKeyEvent {
    PlatformKeyEvent {
        key,
        modifiers: Modifiers::empty(),
        characters: None,
        repeat: false,
        pressed: true,
        is_composing: false,
        timestamp: Instant::now(),
    }
}

fn mount(view: &mut Viewport, tree: RsxNode) {
    view.set_size(320, 160);
    view.render_rsx(&tree).unwrap();
    view.run_layout_pass();
}

struct Commands(ShortcutMap);
impl App for Commands {
    fn build(&mut self, _: &mut crate::app::AppContext<'_>) -> RsxNode {
        RsxNode::fragment(vec![])
    }
    fn shortcuts(&self) -> Option<&ShortcutMap> {
        Some(&self.0)
    }
}

#[test]
fn exact_modifiers_locks_repeat_and_release() {
    let mut v = Viewport::new();
    let calls = Counter::default();
    let ones = Counter::default();
    let bindings =
        map(Shortcut::primary(Key::KeyS), &calls).bind(Shortcut::plain(Key::F3).repeatable(), {
            let ones = ones.clone();
            move |_| ones.set(ones.get() + 1)
        });
    mount(&mut v, rsx! {<Host shortcuts={bindings}/>});
    let mut input = key(Key::KeyS);
    input.modifiers = Modifiers::PRIMARY | Modifiers::CAPS_LOCK | Modifiers::NUM_LOCK;
    assert!(v.dispatch_platform_key_event_outcome(&input).handled);
    input.repeat = true;
    assert!(v.dispatch_platform_key_event_outcome(&input).handled);
    input.repeat = false;
    input.pressed = false;
    assert!(
        v.dispatch_platform_key_event_outcome(&input)
            .allows_default()
    );
    input.pressed = true;
    for extra in [
        Modifiers::SHIFT,
        Modifiers::ALT,
        Modifiers::CTRL | Modifiers::META,
    ] {
        input.modifiers = Modifiers::PRIMARY | extra;
        assert!(
            v.dispatch_platform_key_event_outcome(&input)
                .allows_default()
        );
    }
    assert_eq!(calls.get(), 1);
    for repeat in [false, true, true] {
        let input = PlatformKeyEvent {
            repeat,
            ..key(Key::F3)
        };
        assert!(v.dispatch_platform_key_event_outcome(&input).handled);
    }
    assert_eq!(ones.get(), 3);
}

#[test]
fn closest_live_binding_wins_and_patch_removal_restores_fallback() {
    for incremental in [true, false] {
        let (app, parent, child) = (Counter::default(), Counter::default(), Counter::default());
        let chord = Shortcut::plain(Key::F2);
        let mut v = Viewport::new();
        v.set_use_incremental_commit(incremental);
        v.set_app(Box::new(Commands(map(chord, &app))));
        let leaf = NodeRef::new();
        for (in_child, in_parent) in [(true, true), (false, true), (false, false)] {
            let local = in_child.then(|| map(chord, &child));
            let outer = in_parent.then(|| map(chord, &parent));
            mount(
                &mut v,
                rsx! {<Host shortcuts={outer}>
                    <Host focusable node_ref={leaf.clone()} shortcuts={local}/>
                </Host>},
            );
            v.request_focus(&leaf);
            assert!(v.dispatch_platform_key_event_outcome(&key(Key::F2)).handled);
        }
        assert_eq!((child.get(), parent.get(), app.get()), (1, 1, 1));
    }
}

#[test]
fn application_map_is_viewport_local_even_with_an_empty_scene() {
    let mut a = Viewport::new();
    let mut b = Viewport::new();
    let first = Counter::default();
    let other = Counter::default();
    let chord = Shortcut::plain(Key::F2);
    a.set_app(Box::new(Commands(map(chord, &first))));
    b.set_app(Box::new(Commands(map(chord, &other))));
    assert!(a.dispatch_platform_key_event_outcome(&key(Key::F2)).handled);
    b.set_host_focus(false);
    assert!(!b.has_shortcut(Key::F2, Modifiers::empty()));
    assert!(!b.dispatch_platform_key_event_outcome(&key(Key::F2)).handled);
    a.set_app(Box::new(Commands(ShortcutMap::new())));
    assert!(!a.dispatch_platform_key_event_outcome(&key(Key::F2)).handled);
    assert_eq!((first.get(), other.get()), (1, 0));
}

#[test]
fn modal_popup_and_capture_limit_the_route() {
    let mut v = Viewport::new();
    let (app, modal, child) = (Counter::default(), Counter::default(), Counter::default());
    let (dialog, popup) = (NodeRef::new(), NodeRef::new());
    v.set_app(Box::new(Commands(map(Shortcut::plain(Key::F4), &app))));
    mount(
        &mut v,
        RsxNode::fragment(vec![
            rsx! {<Host modal node_ref={dialog.clone()} shortcuts={map(Shortcut::plain(Key::Escape),&modal)}/>},
            rsx! {<Host scope_owner={dialog.clone()}>
                <Host focusable node_ref={popup.clone()} shortcuts={map(Shortcut::plain(Key::F2),&child)}/>
            </Host>},
        ]),
    );
    v.request_focus(&popup);
    let id = v.node_arena().resolve_node_ref(&popup).unwrap();
    assert_eq!(v.focused_node_id(), Some(id));
    assert!(
        v.dispatch_platform_key_event_outcome(&key(Key::Escape))
            .handled
    );
    assert!(!v.dispatch_platform_key_event_outcome(&key(Key::F4)).handled);
    v.set_keyboard_capture(Some(id));
    assert!(
        !v.dispatch_platform_key_event_outcome(&key(Key::Escape))
            .handled
    );
    assert!(v.dispatch_platform_key_event_outcome(&key(Key::F2)).handled);
    assert_eq!((app.get(), modal.get(), child.get()), (0, 1, 1));
}

#[test]
fn raw_handlers_default_activation_and_navigation_precede_shortcuts() {
    let calls = Counter::default();
    let mut v = Viewport::new();
    let mut bindings = ShortcutMap::new();
    for k in [Key::F1, Key::F2, Key::F3, Key::Enter, Key::Space, Key::Tab] {
        let seen = calls.clone();
        bindings = bindings.bind(Shortcut::plain(k), move |_| seen.set(seen.get() + 1));
    }
    mount(
        &mut v,
        rsx! {
            <Host shortcuts={bindings}>
                <Host auto_focus focusable keyboard_activation={KeyboardActivation::Button} on_key_down={|e:&mut KeyDownEvent|match e.key.key{
                    Key::F1=>e.meta.mark_handled(),
                    Key::F2=>e.meta.prevent_default(),
                    Key::F3=>e.meta.stop_propagation(),
                    _=>{}
                }}/>
                <Host focusable/>
            </Host>
        },
    );
    let before = v.focused_node_id().unwrap();
    for k in [Key::F1, Key::F2, Key::F3, Key::Enter, Key::Space, Key::Tab] {
        v.dispatch_platform_key_event_outcome(&key(k));
        v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
            pressed: false,
            ..key(k)
        });
    }
    assert_ne!(v.focused_node_id(), Some(before));
    assert_eq!(calls.get(), 0);
}

#[test]
fn composing_and_printable_editor_input_do_not_fire_commands() {
    let calls = Counter::default();
    let mut v = Viewport::new();
    let mut bindings = ShortcutMap::new();
    for (k, mods) in [
        (Key::F2, Modifiers::empty()),
        (Key::KeyA, Modifiers::empty()),
        (Key::KeyA, Modifiers::ALT | Modifiers::CTRL),
    ] {
        let seen = calls.clone();
        bindings = bindings.bind(Shortcut::new(k, mods), move |_| seen.set(seen.get() + 1));
    }
    mount(
        &mut v,
        rsx! {<Host shortcuts={bindings}><TextArea auto_focus/></Host>},
    );
    assert!(v.focused_node_id().is_some());
    for modifiers in [Modifiers::empty(), Modifiers::ALT | Modifiers::CTRL] {
        assert!(!v.has_shortcut(Key::KeyA, modifiers));
        assert!(
            v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
                modifiers,
                ..key(Key::KeyA)
            })
            .allows_default()
        );
    }
    assert!(v.dispatch_text_input_event("a".into()));
    assert!(
        v.semantic_tree()
            .nodes()
            .iter()
            .any(|n| n.properties.value.as_deref() == Some("a"))
    );
    v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
        is_composing: true,
        ..key(Key::F2)
    });
    let session = v.begin_ime_session().unwrap();
    v.dispatch_platform_key_event_outcome(&key(Key::F2));
    assert_eq!(calls.get(), 0);
    v.finish_ime_session(&session, String::new());
    assert!(v.dispatch_platform_key_event_outcome(&key(Key::F2)).handled);
    assert_eq!(calls.get(), 1);
}

#[test]
fn shortcut_focus_uses_the_receiving_viewport_and_reports_reason() {
    let next = NodeRef::new();
    let request = next.clone();
    let reason = Rc::new(Cell::new(None));
    let seen = reason.clone();
    let mut v = Viewport::new();
    let binding = ShortcutMap::new().bind(Shortcut::plain(Key::F3), move |e| {
        assert_ne!(e.meta.target_id(), e.meta.current_target_id());
        assert_eq!(
            &*e.meta.composed_path(),
            &[e.meta.target_id(), e.meta.current_target_id()]
        );
        e.meta.viewport().request_focus(&request);
    });
    mount(
        &mut v,
        rsx! {<Host shortcuts={binding}>
            <Host focusable auto_focus/>
            <Host focusable node_ref={next.clone()} on_focus={move |e:&mut FocusEvent|seen.set(Some(e.reason))}/>
        </Host>},
    );
    v.dispatch_platform_key_event_outcome(&key(Key::F3));
    assert_eq!(reason.get(), Some(FocusReason::Shortcut));
    assert_eq!(v.focused_node_id(), v.node_arena().resolve_node_ref(&next));
}

#[test]
fn duplicate_commands_are_deterministic_and_listener_redirect_cannot_replay() {
    let (first, last) = (Counter::default(), Counter::default());
    let mut v = Viewport::new();
    let next = NodeRef::new();
    let dest = next.clone();
    let chord = Shortcut::plain(Key::F2);
    let sink = last.clone();
    let bindings = map(chord, &first).bind(chord, move |_| sink.set(sink.get() + 1));
    mount(
        &mut v,
        rsx! {<Host shortcuts={bindings}>
            <Host focusable auto_focus on_key_down={move |e:&mut KeyDownEvent| e.meta.viewport().request_focus(&dest)}/>
            <Host focusable node_ref={next.clone()}/>
        </Host>},
    );
    v.dispatch_platform_key_event_outcome(&key(Key::F2));
    assert_eq!(v.focused_node_id(), v.node_arena().resolve_node_ref(&next));
    assert_eq!((first.get(), last.get()), (0, 0));
    v.dispatch_platform_key_event_outcome(&key(Key::F2));
    assert_eq!((first.get(), last.get()), (0, 1));
}

#[test]
fn multiline_escape_arms_tab_escape_and_reaches_dialog_shortcut() {
    let calls = Counter::default();
    let mut v = Viewport::new();
    mount(
        &mut v,
        rsx! {<Host modal shortcuts={map(Shortcut::plain(Key::Escape),&calls)}>
        <TextArea auto_focus multiline/><Host focusable/></Host>},
    );
    let editor = v.focused_node_id().unwrap();
    v.dispatch_platform_key_event_outcome(&key(Key::Escape));
    assert_eq!(calls.get(), 1);
    v.dispatch_platform_key_event_outcome(&key(Key::Tab));
    assert_ne!(v.focused_node_id(), Some(editor));
}

#[test]
fn held_command_cannot_type_after_focus_redirect() {
    let next = NodeRef::new();
    let dest = next.clone();
    let map = ShortcutMap::new().bind(Shortcut::plain(Key::KeyK), move |e| {
        e.meta.viewport().request_focus(&dest)
    });
    let mut v = Viewport::new();
    mount(
        &mut v,
        rsx! {<Host shortcuts={map}><Host focusable auto_focus/><TextArea node_ref={next.clone()}/></Host>},
    );
    let mut input = key(Key::KeyK);
    assert!(v.dispatch_platform_key_event_outcome(&input).handled);
    input.repeat = true;
    assert!(v.dispatch_platform_key_event_outcome(&input).handled);
    input.pressed = false;
    v.dispatch_platform_key_event_outcome(&input);
    assert!(
        v.dispatch_platform_key_event_outcome(&key(Key::KeyK))
            .allows_default()
    );
}

#[test]
fn shortcut_reservations_follow_live_capture_and_editor_capabilities() {
    let mut v = Viewport::new();
    let calls = Counter::default();
    let key_a = Shortcut::plain(Key::KeyA);
    let mut bindings = map(key_a, &calls);
    for k in [Key::KeyC, Key::KeyV, Key::KeyX] {
        bindings = bindings.bind(Shortcut::primary(k), |_| {});
    }
    bindings = bindings.bind(Shortcut::plain(Key::Enter), |_| {});
    mount(
        &mut v,
        rsx! {<Host shortcuts={bindings}>
            <TextArea auto_focus multiline={false}/>
            <TextArea read_only focusable/>
            <Host focusable shortcuts={map(key_a,&calls)}/>
        </Host>},
    );
    let children = v.node_arena().children_of(v.node_arena().roots()[0]);
    for k in [Key::KeyC, Key::KeyV, Key::KeyX] {
        assert!(!v.has_shortcut(k, Modifiers::PRIMARY));
    }
    assert!(v.has_shortcut(Key::Enter, Modifiers::empty()));
    assert!(!v.has_shortcut(Key::KeyA, Modifiers::empty()));
    v.set_keyboard_capture(Some(children[2]));
    assert!(
        v.dispatch_platform_key_event_outcome(&key(Key::KeyA))
            .handled
    );
    v.set_keyboard_capture(None);
    v.set_focused_node_id(Some(children[1]));
    assert!(
        v.dispatch_platform_key_event_outcome(&key(Key::KeyA))
            .handled
    );
    assert_eq!(calls.get(), 2);
}

#[test]
fn only_primary_a_selects_all() {
    let mut v = Viewport::new();
    mount(&mut v, rsx! {<TextArea content="abc" auto_focus/>});
    let selection = |v: &Viewport| {
        v.semantic_tree()
            .nodes()
            .iter()
            .find_map(|n| n.editor.as_ref().map(|ed| ed.anchor.abs_diff(ed.focus)))
            .unwrap()
    };
    for modifiers in [
        Modifiers::CTRL | Modifiers::ALT,
        Modifiers::CTRL | Modifiers::META,
        (Modifiers::CTRL | Modifiers::META) - Modifiers::PRIMARY,
    ] {
        v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
            modifiers,
            ..key(Key::KeyA)
        });
        assert_eq!(selection(&v), 0);
    }
    v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
        modifiers: Modifiers::PRIMARY,
        ..key(Key::KeyA)
    });
    assert_eq!(selection(&v), 3);
}
