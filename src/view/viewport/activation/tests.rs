use super::*;
use crate::style::Length;
use crate::ui::{EventSource, FocusEvent, NodeRef, rsx};
use crate::view::Element as Host;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn mount(tree: RsxNode) -> Viewport {
    let mut v = Viewport::new();
    v.set_size(240, 120);
    v.set_use_incremental_commit(true);
    v.render_rsx(&tree).unwrap();
    v.run_layout_pass();
    v
}

fn event(key: Key, pressed: bool) -> PlatformKeyEvent {
    PlatformKeyEvent {
        key,
        characters: None,
        modifiers: Modifiers::empty(),
        repeat: false,
        is_composing: false,
        pressed,
        timestamp: Instant::now(),
    }
}

fn send(v: &mut Viewport, key: Key, pressed: bool) -> DispatchOutcome {
    v.dispatch_platform_key_event_outcome(&event(key, pressed))
}

fn repeat(v: &mut Viewport, key: Key) -> DispatchOutcome {
    v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
        repeat: true,
        ..event(key, true)
    })
}

fn button(policy: KeyboardActivation) -> (Viewport, Rc<Cell<usize>>) {
    let clicks = Rc::new(Cell::new(0));
    let count = clicks.clone();
    let v = mount(rsx! {
        <Host focusable auto_focus keyboard_activation={policy}
            on_click={move |_: &mut ClickEvent| count.set(count.get()+1)}/>
    });
    (v, clicks)
}

#[test]
fn button_uses_key_specific_timing_and_a_single_bubbling_click() {
    for key in [Key::Enter, Key::NumberPadEnter, Key::Space] {
        let log = Rc::new(RefCell::new(Vec::new()));
        let child = log.clone();
        let parent = log.clone();
        let mut v = mount(rsx! {
            <Host on_click={move |e:&mut ClickEvent| {
                parent.borrow_mut().push(e.meta.current_target_id());
            }}>
                <Host focusable auto_focus keyboard_activation={KeyboardActivation::Button}
                    on_click={move |e:&mut ClickEvent| {
                        assert_eq!(e.activation_key(),Some(key));
                        assert_eq!(e.meta.source(),EventSource::Synthetic);
                        assert_eq!(e.pointer.button,None);
                        assert_eq!(e.click_count,0);
                        assert_eq!(e.meta.target().state().pressed,key!=Key::Space);
                        assert_eq!(e.meta.composed_path().len(),2);
                        child.borrow_mut().push(e.meta.target_id());
                    }}/>
            </Host>
        });
        let root = v.scene.ui_root_keys[0];
        let target = v.focused_node_id().unwrap();
        assert!(send(&mut v, key, true).handled);
        assert!(v.node_state(target).unwrap().pressed);
        assert!(repeat(&mut v, key).handled);
        assert_eq!(log.borrow().len(), if key == Key::Space { 0 } else { 2 });
        assert!(send(&mut v, key, false).handled);
        assert!(!v.node_state(target).unwrap().pressed);
        send(&mut v, key, false);
        assert_eq!(*log.borrow(), [target, root]);
        assert!(v.input_state.last_click.is_none());
        assert!(v.input_state.pending_click.is_none());
        assert!(v.pointer_position_viewport().is_none());
    }
}

#[test]
fn repeats_require_a_matching_press_and_explicit_policy() {
    for key in [Key::Enter, Key::Space] {
        let (mut v, count) = button(KeyboardActivation::RepeatButton);
        assert!(repeat(&mut v, key).handled);
        assert_eq!(count.get(), 0);
        send(&mut v, key, true);
        assert_eq!(count.get(), 1);
        repeat(&mut v, key);
        repeat(&mut v, key);
        send(&mut v, key, false);
        repeat(&mut v, key);
        assert_eq!(count.get(), 3);
    }
    let (mut v, count) = button(KeyboardActivation::Space);
    assert!(send(&mut v, Key::Enter, true).allows_default());
    send(&mut v, Key::Space, true);
    send(&mut v, Key::Enter, false);
    repeat(&mut v, Key::Space);
    assert_eq!(count.get(), 0);
    send(&mut v, Key::Space, false);
    assert_eq!(count.get(), 1);
}

#[test]
fn listener_veto_on_either_edge_and_focus_redirect_win_over_activation() {
    for mode in 0..6 {
        let clicks = Rc::new(Cell::new(0));
        let count = clicks.clone();
        let other = NodeRef::new();
        let destination = other.clone();
        let mut v = mount(rsx! {
            <Host on_key_down={move |e:&mut KeyDownEvent| match mode {
                0 => e.meta.prevent_default(),
                1 => e.meta.mark_handled(),
                2 => e.meta.viewport().request_focus(&destination),
                _ => e.meta.stop_propagation(),
            }}
            on_key_up={move |e:&mut KeyUpEvent| match mode {
                3 => e.meta.prevent_default(),
                4 => e.meta.mark_handled(),
                _ => (),
            }}>
                <Host focusable auto_focus keyboard_activation={KeyboardActivation::Button}
                    on_click={move |_:&mut ClickEvent| count.set(count.get()+1)}/>
                <Host focusable node_ref={other.clone()}/>
            </Host>
        });
        let target = v.focused_node_id().unwrap();
        assert!(!send(&mut v, Key::Space, true).allows_default());
        assert_eq!(v.node_state(target).unwrap().pressed, mode >= 3);
        send(&mut v, Key::Space, false);
        assert!(!v.node_state(target).unwrap().pressed);
        assert_eq!(clicks.get(), usize::from(mode == 5));
    }
}

#[test]
fn click_listener_can_move_focus_once_with_keyboard_reason() {
    let other = NodeRef::new();
    let destination = other.clone();
    let reasons = Rc::new(RefCell::new(Vec::new()));
    let observed = reasons.clone();
    let mut v = mount(rsx! {
        <Host>
            <Host focusable auto_focus keyboard_activation={KeyboardActivation::Button}
                on_click={move |e:&mut ClickEvent| e.meta.viewport().request_focus(&destination)}/>
            <Host focusable node_ref={other.clone()} keyboard_activation={KeyboardActivation::RepeatButton}
                on_focus={move |e:&mut FocusEvent| observed.borrow_mut().push(e.reason)}
                on_click={|_:&mut ClickEvent| panic!("repeat transferred to new focus")}/>
        </Host>
    });
    send(&mut v, Key::Enter, true);
    repeat(&mut v, Key::Enter);
    send(&mut v, Key::Enter, false);
    assert_eq!(v.focused_node_id(), v.node_arena().resolve_node_ref(&other));
    assert_eq!(*reasons.borrow(), [FocusReason::Keyboard]);
}

#[test]
fn only_the_focused_opt_in_node_can_activate() {
    let mut v = mount(rsx! {
        <Host keyboard_activation={KeyboardActivation::Button}
              on_click={|_:&mut ClickEvent| panic!("ancestor or fallback root activated")}>
            <Host focusable auto_focus/>
            <Host disabled focusable keyboard_activation={KeyboardActivation::Button}/>
            <Host inert focusable keyboard_activation={KeyboardActivation::Button}/>
        </Host>
    });
    assert!(send(&mut v, Key::Enter, true).allows_default());
    v.set_focused_node_id(None);
    for child in v
        .node_arena()
        .children_of(v.scene.ui_root_keys[0])
        .into_iter()
        .skip(1)
    {
        v.set_focused_node_id(Some(child));
        assert_eq!(v.focused_node_id(), None);
        assert!(send(&mut v, Key::Enter, true).allows_default());
    }
}

#[test]
fn canceled_space_cannot_be_revived_by_returning_to_the_same_target() {
    for mode in 0..7 {
        let (mut v, count) = button(KeyboardActivation::Button);
        let owner = v.focused_node_id().unwrap();
        send(&mut v, Key::Space, true);
        match mode {
            0 => {
                v.set_focused_node_id(None);
                v.set_focused_node_id(Some(owner));
            }
            1 => {
                v.set_host_focus(false);
                v.set_host_focus(true);
            }
            2 => {
                v.set_keyboard_capture(Some(owner));
                assert!(send(&mut v, Key::Enter, true).allows_default());
                v.set_keyboard_capture(None);
            }
            3 => {
                send(&mut v, Key::Escape, true);
            }
            4 => {
                let session = v.begin_ime_session().unwrap();
                assert!(send(&mut v, Key::Enter, true).allows_default());
                v.finish_ime_session(&session, String::new());
            }
            5 => {
                v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
                    is_composing: true,
                    ..event(Key::Space, false)
                });
            }
            _ => {
                v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
                    modifiers: Modifiers::CTRL,
                    ..event(Key::ControlLeft, true)
                });
            }
        }
        assert!(!v.node_state(owner).unwrap().pressed, "{mode}");
        repeat(&mut v, Key::Space);
        send(&mut v, Key::Space, false);
        assert_eq!(count.get(), 0, "{mode}");
    }
}

#[test]
fn shortcuts_and_ime_never_start_a_press() {
    let (mut v, count) = button(KeyboardActivation::Button);
    for modifiers in [
        Modifiers::CTRL,
        Modifiers::META,
        Modifiers::ALT,
        Modifiers::empty(),
    ] {
        let mut down = event(Key::Enter, true);
        down.modifiers = modifiers;
        down.is_composing = modifiers.is_empty();
        assert!(
            v.dispatch_platform_key_event_outcome(&down)
                .allows_default()
        );
        assert!(v.pressed_target().is_none());
    }
    assert_eq!(count.get(), 0);
}

#[test]
fn space_release_stays_in_its_own_viewport() {
    let (mut a, first) = button(KeyboardActivation::Button);
    let (mut b, second) = button(KeyboardActivation::Button);
    send(&mut a, Key::Space, true);
    send(&mut b, Key::Space, false);
    assert_eq!(second.get(), 0);
    assert_eq!(first.get(), 0);
    send(&mut a, Key::Space, false);
    assert_eq!(first.get(), 1);
}

#[test]
fn pointer_down_cancels_space_and_pointer_click_keeps_its_own_metadata() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let observed = log.clone();
    let mut v = mount(rsx! {
        <Host focusable auto_focus keyboard_activation={KeyboardActivation::Button}
            style={{width:Length::px(100.),height:Length::px(60.)}}
            on_click={move |e:&mut ClickEvent| {
                observed.borrow_mut().push((e.activation_key(),e.pointer.button,e.click_count));
            }}/>
    });
    send(&mut v, Key::Space, true);
    v.set_pointer_position_viewport(5., 5.);
    v.set_pointer_button_pressed(PointerButton::Left, true);
    assert!(v.dispatch_pointer_down_event(PointerButton::Left));
    v.set_pointer_button_pressed(PointerButton::Left, false);
    v.dispatch_pointer_up_event(PointerButton::Left);
    assert!(v.dispatch_click_event(PointerButton::Left));
    send(&mut v, Key::Space, false);
    assert_eq!(*log.borrow(), [(None, Some(PointerButton::Left), 1)]);
}

#[test]
fn pointer_button_without_a_hit_and_resumed_preedit_cancel_space() {
    let (mut v, count) = button(KeyboardActivation::Button);
    send(&mut v, Key::Space, true);
    v.set_pointer_button_pressed(PointerButton::Left, true);
    v.set_pointer_button_pressed(PointerButton::Left, false);
    send(&mut v, Key::Space, false);
    assert_eq!(count.get(), 0);
    v.begin_ime_session().unwrap();
    v.preedit_target(true).unwrap();
    send(&mut v, Key::Space, true);
    assert!(v.pressed_target().is_some());
    v.preedit_target(false).unwrap();
    v.preedit_target(true).unwrap();
    send(&mut v, Key::Space, false);
    assert_eq!(count.get(), 0);
}

#[test]
fn policy_changes_disabling_and_remounts_invalidate_the_press() {
    for mode in 0..4 {
        let clicks = Rc::new(Cell::new(0));
        let handle = NodeRef::new();
        let tree = |change: bool| {
            let count = clicks.clone();
            let policy = if change && mode == 0 {
                KeyboardActivation::Space
            } else {
                KeyboardActivation::Button
            };
            rsx! {
                <Host disabled={change && mode==1} inert={change && mode==2}>
                    <Host focusable auto_focus keyboard_activation={policy} node_ref={handle.clone()}
                        on_click={move |_:&mut ClickEvent| count.set(count.get()+1)}/>
                </Host>
            }
        };
        let mut v = mount(tree(false));
        let owner = v.focused_node_id().unwrap();
        send(&mut v, Key::Space, true);
        assert_eq!(v.pressed_target(), Some(owner));
        v.render_rsx(&tree(false)).unwrap();
        assert_eq!(
            v.pressed_target(),
            Some(owner),
            "unchanged incremental commit"
        );
        v.set_use_incremental_commit(mode != 3);
        v.render_rsx(&tree(true)).unwrap();
        let new_owner = v.node_arena().resolve_node_ref(&handle).unwrap();
        assert_eq!(owner == new_owner, mode != 3);
        assert_eq!(v.pressed_target(), None, "{mode}");
        v.render_rsx(&tree(false)).unwrap();
        assert!(v.request_focus(&handle));
        send(&mut v, Key::Space, false);
        assert_eq!(clicks.get(), 0, "{mode}");
    }
}

#[test]
fn modal_switch_cancels_held_space_even_when_opener_is_restored() {
    let opener = NodeRef::new();
    let tree = |open: bool| {
        let mut roots = vec![rsx! {
            <Host focusable auto_focus node_ref={opener.clone()} keyboard_activation={KeyboardActivation::Button}
                on_click={|_:&mut ClickEvent| panic!("old press activated restored opener")}/>
        }];
        if open {
            roots.push(rsx! {<Host modal><Host focusable /></Host>});
        }
        RsxNode::fragment(roots)
    };
    let mut v = mount(tree(false));
    send(&mut v, Key::Space, true);
    v.render_rsx(&tree(true)).unwrap();
    assert!(v.active_modal_node_id().is_some());
    assert!(v.pressed_target().is_none());
    v.render_rsx(&tree(false)).unwrap();
    assert_eq!(
        v.focused_node_id(),
        v.node_arena().resolve_node_ref(&opener)
    );
    send(&mut v, Key::Space, false);
}
