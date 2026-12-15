//! Exercise the public component API through the viewport's platform key path.
use rfgui::platform::{Key, Modifiers, PlatformKeyEvent};
use rfgui::time::Instant;
use rfgui::ui::{
    Binding, ClickEvent, ClickHandlerProp, DispatchOutcome, KeyDownEvent, KeyUpEvent, RsxNode,
    next_timer_deadline, render_root, rsx,
};
use rfgui::view::{Element, Viewport};
use rfgui_components::{Button, Checkbox, IconButton, Switch, ToggleButton, ToggleButtonGroup};
use std::{cell::RefCell, rc::Rc};

fn draw(v: &mut Viewport, build: impl FnOnce() -> RsxNode) {
    let tree = v.with_ui_runtime(|| render_root(build));
    v.render_rsx(&tree).unwrap();
}

fn mount(build: impl FnOnce() -> RsxNode) -> Viewport {
    let mut v = Viewport::new();
    v.set_size(480, 320);
    v.set_use_incremental_commit(true);
    draw(&mut v, build);
    v
}

fn key(v: &mut Viewport, key: Key, pressed: bool, repeat: bool) -> DispatchOutcome {
    v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
        key,
        pressed,
        repeat,
        characters: None,
        is_composing: false,
        modifiers: Modifiers::empty(),
        timestamp: Instant::now(),
    })
}

fn tap(v: &mut Viewport, k: Key) {
    assert!(key(v, k, true, false).handled);
    key(v, k, false, false);
}

type Clicks = Rc<RefCell<Vec<Option<Key>>>>;

fn record(clicks: &Clicks) -> ClickHandlerProp {
    let clicks = clicks.clone();
    ClickHandlerProp::new(move |event| clicks.borrow_mut().push(event.activation_key()))
}

#[test]
fn ordinary_buttons_fire_once_per_press_with_the_original_key() {
    let clicks = Clicks::default();
    let mut v = mount(|| {
        rsx! {
            <Element>
                <Button on_click={record(&clicks)}>"Save"</Button>
                <IconButton on_click={record(&clicks)}>"+"</IconButton>
                <ToggleButton on_click={record(&clicks)}>"Bold"</ToggleButton>
            </Element>
        }
    });
    let controls = v.node_arena().children_of(v.node_arena().roots()[0]);
    assert_eq!(controls.len(), 3);
    for target in controls {
        tap(&mut v, Key::Tab);
        assert_eq!(v.focused_node_id(), Some(target));
        for k in [Key::Enter, Key::NumberPadEnter, Key::Space] {
            clicks.borrow_mut().clear();
            assert!(key(&mut v, k, true, false).handled);
            assert!(v.node_state(target).unwrap().pressed);
            assert!(key(&mut v, k, true, true).handled);
            assert_eq!(clicks.borrow().len(), usize::from(k != Key::Space));
            key(&mut v, k, false, false);
            assert_eq!(*clicks.borrow(), [Some(k)]);
            assert!(!v.node_state(target).unwrap().pressed);
        }
    }
}

#[test]
fn checkbox_and_switch_toggle_their_own_binding_and_notify_only_on_space_release() {
    let flags = [Binding::new(false), Binding::new(false)];
    let changes = Rc::new(RefCell::new(Vec::new()));
    let observe = |index: usize| -> Rc<dyn Fn(bool)> {
        let log = changes.clone();
        Rc::new(move |value| log.borrow_mut().push((index, value)))
    };
    let form = || {
        rsx! {
            <Element>
                <Checkbox label="Notes" binding={flags[0].clone()} on_change={observe(0)}/>
                <Switch label="Sound" binding={flags[1].clone()} on_change={observe(1)}/>
            </Element>
        }
    };
    let mut v = mount(form);
    for i in 0..2 {
        tap(&mut v, Key::Tab);
        assert!(key(&mut v, Key::Enter, true, false).allows_default());
        key(&mut v, Key::Enter, false, false);
        for value in [true, false] {
            assert!(key(&mut v, Key::Space, true, false).handled);
            key(&mut v, Key::Space, true, true);
            draw(&mut v, form);
            assert_eq!(flags[i].snapshot().get(), !value);
            assert!(changes.borrow().is_empty());
            key(&mut v, Key::Space, false, false);
            assert_eq!(flags[i].snapshot().get(), value);
            assert!(!flags[1 - i].snapshot().get());
            assert_eq!(*changes.borrow(), [(i, value)]);
            changes.borrow_mut().clear();
            draw(&mut v, form);
        }
    }
}

#[test]
fn group_click_and_change_observe_the_same_keyboard_activation() {
    let group = Binding::new(None::<String>);
    let clicks = Clicks::default();
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = changes.clone();
    let callback: rfgui_components::ToggleGroupChangeHandler =
        Rc::new(move |e: &mut ClickEvent, value| {
            log.borrow_mut().push((e.activation_key(), value))
        });
    let mut v = mount(|| {
        rsx! {
            <ToggleButtonGroup value={group.clone()} on_change={callback}>
                <ToggleButton value="A" disabled>"A"</ToggleButton>
                <ToggleButton value="B" on_click={record(&clicks)}>"B"</ToggleButton>
            </ToggleButtonGroup>
        }
    });
    tap(&mut v, Key::Tab);
    tap(&mut v, Key::Enter);
    assert_eq!(group.snapshot().get().as_deref(), Some("B"));
    tap(&mut v, Key::Space);
    assert_eq!(group.snapshot().get(), None);
    assert_eq!(*clicks.borrow(), [Some(Key::Enter), Some(Key::Space)]);
    assert_eq!(
        *changes.borrow(),
        [
            (Some(Key::Enter), Some("B".to_owned())),
            (Some(Key::Space), None)
        ]
    );
}

#[test]
fn disabled_controls_cannot_be_focused_and_have_no_keyboard_default() {
    let clicks = Clicks::default();
    let flag = Binding::new(false);
    let mut v = mount(|| {
        rsx! {
            <Element>
                <Button repeat disabled on_click={record(&clicks)}>"Save"</Button>
                <IconButton disabled on_click={record(&clicks)}>"+"</IconButton>
                <ToggleButton disabled on_click={record(&clicks)}>"Bold"</ToggleButton>
                <Checkbox label="Notes" disabled binding={flag.clone()}/>
                <Switch label="Sound" disabled binding={flag.clone()}/>
            </Element>
        }
    });
    let controls = v.node_arena().children_of(v.node_arena().roots()[0]);
    assert_eq!(controls.len(), 5);
    for target in controls {
        assert!(v.node_state(target).unwrap().disabled);
        v.set_focused_node_id(Some(target));
        assert!(v.focused_node_id().is_none());
    }
    key(&mut v, Key::Tab, true, false);
    assert!(v.focused_node_id().is_none());
    for k in [Key::Enter, Key::Space] {
        assert!(key(&mut v, k, true, false).allows_default());
        key(&mut v, k, false, false);
    }
    assert!(clicks.borrow().is_empty());
    assert!(!flag.snapshot().get());
}

#[test]
fn repeat_button_uses_host_repeats_without_scheduling_a_pointer_timer() {
    let clicks = Clicks::default();
    let build = || rsx! {<Button repeat on_click={record(&clicks)}>"More"</Button>};
    let mut v = mount(build);
    tap(&mut v, Key::Tab);
    for k in [Key::Enter, Key::Space] {
        clicks.borrow_mut().clear();
        key(&mut v, k, true, true);
        assert!(clicks.borrow().is_empty());
        key(&mut v, k, true, false);
        assert_eq!(*clicks.borrow(), [Some(k)]);
        for i in 2..=4 {
            draw(&mut v, build);
            assert_eq!(v.with_ui_runtime(next_timer_deadline), None);
            key(&mut v, k, true, true);
            assert_eq!(*clicks.borrow(), vec![Some(k); i]);
        }
        key(&mut v, k, false, false);
        key(&mut v, k, true, true);
        assert_eq!(clicks.borrow().len(), 4);
    }
}

#[test]
fn listener_cancellation_and_ime_prevent_component_side_effects() {
    let flag = Binding::new(false);
    let clicks = Clicks::default();
    let mut v = mount(|| {
        rsx! {
            <Element on_key_down={|e:&mut KeyDownEvent| {
                if e.key.key == Key::Enter {e.meta.prevent_default();}
            }} on_key_up={|e:&mut KeyUpEvent| {
                if e.key.key == Key::Space {e.meta.mark_handled();}
            }}>
                <Button on_click={record(&clicks)}>"Save"</Button>
                <Switch label="Sound" binding={flag.clone()}/>
            </Element>
        }
    });
    tap(&mut v, Key::Tab);
    assert!(key(&mut v, Key::Enter, true, false).default_prevented);
    key(&mut v, Key::Enter, false, false);
    tap(&mut v, Key::Space);
    assert!(clicks.borrow().is_empty());
    tap(&mut v, Key::Tab);
    tap(&mut v, Key::Space);
    assert!(!flag.snapshot().get());

    let mut v = mount(|| rsx! {<Button repeat on_click={record(&clicks)}>"More"</Button>});
    tap(&mut v, Key::Tab);
    let session = v.begin_ime_session().unwrap();
    assert!(key(&mut v, Key::Space, true, false).allows_default());
    v.finish_ime_session(&session, String::new());
    key(&mut v, Key::Space, true, true);
    key(&mut v, Key::Space, false, false);
    assert!(clicks.borrow().is_empty());
}

#[test]
fn slider_uses_the_pointer_grid_and_clamps_both_ends() {
    use rfgui_components::Slider;
    let value = Binding::new(0.0);
    let mut v = mount(|| {
        rsx! {
            <Element>
                <Slider disabled binding={value.clone()}/>
                <Slider binding={value.clone()} min={-5.0} max={5.0} option_count={21}/>
            </Element>
        }
    });
    tap(&mut v, Key::Tab);
    for (k, expected) in [
        (Key::ArrowRight, 0.5),
        (Key::ArrowUp, 1.),
        (Key::PageDown, 0.),
        (Key::Home, -5.),
        (Key::ArrowDown, -5.),
        (Key::PageUp, -4.),
        (Key::End, 5.),
        (Key::ArrowRight, 5.),
        (Key::ArrowLeft, 4.5),
    ] {
        tap(&mut v, k);
        assert_eq!(value.snapshot().get(), expected);
    }
    let session = v.begin_ime_session().unwrap();
    key(&mut v, Key::ArrowLeft, true, true);
    v.finish_ime_session(&session, String::new());
    assert_eq!(value.snapshot().get(), 4.5);
}

#[test]
fn number_field_steps_the_draft_without_stealing_editing_keys_or_extra_tab_stops() {
    use rfgui_components::NumberField;
    let value = Binding::new(4_i32);
    let form = || {
        rsx! {
            <Element>
                <NumberField::<i32> binding={value.clone()} min={-3} max={12} step={3}/>
                <Button>"Next"</Button>
            </Element>
        }
    };
    let mut v = mount(form);
    tap(&mut v, Key::Tab);
    let editor = v.focused_node_id().unwrap();
    assert!(v.dispatch_text_input_event("8".into()));
    assert_eq!(value.snapshot().get(), 8);
    draw(&mut v, form);
    tap(&mut v, Key::ArrowUp);
    assert_eq!(value.snapshot().get(), 11);
    key(&mut v, Key::ArrowUp, true, true);
    assert_eq!(value.snapshot().get(), 12);
    draw(&mut v, form);
    tap(&mut v, Key::Home);
    tap(&mut v, Key::ArrowRight);
    tap(&mut v, Key::Backspace);
    assert_eq!(value.snapshot().get(), 2);
    tap(&mut v, Key::ArrowDown);
    assert_eq!(value.snapshot().get(), -1);
    let session = v.begin_ime_session().unwrap();
    key(&mut v, Key::ArrowUp, true, false);
    v.finish_ime_session(&session, String::new());
    assert_eq!(value.snapshot().get(), -1);
    assert_eq!(v.focused_node_id(), Some(editor));
    tap(&mut v, Key::Tab);
    assert_eq!(
        v.focused_node_id(),
        v.node_arena()
            .children_of(v.node_arena().roots()[0])
            .last()
            .copied()
    );
    assert_eq!(value.snapshot().get(), -1);
}
