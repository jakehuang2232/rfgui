use super::*;
use crate::platform::Key;
use crate::ui::{Binding, DispatchOutcome, NodeRef, rsx};
use crate::view::{Element as Host, TabBehavior, TextArea};
use std::{cell::RefCell, rc::Rc};

fn mount(tree: RsxNode) -> Viewport {
    let mut view = Viewport::new();
    view.set_use_incremental_commit(true);
    view.render_rsx(&tree).unwrap();
    view
}

fn key(key: Key, modifiers: Modifiers) -> PlatformKeyEvent {
    PlatformKeyEvent {
        key,
        characters: None,
        modifiers,
        repeat: false,
        is_composing: false,
        pressed: true,
        timestamp: crate::time::Instant::now(),
    }
}

fn tab(view: &mut Viewport, shift: bool) -> DispatchOutcome {
    let modifiers = if shift {
        Modifiers::SHIFT
    } else {
        Modifiers::empty()
    };
    view.dispatch_platform_key_event_outcome(&key(Key::Tab, modifiers))
}

fn children(v: &Viewport) -> Vec<NodeId> {
    v.node_arena().children_of(v.scene.ui_root_keys[0])
}

#[test]
fn positive_indices_then_tree_order_across_roots_in_both_directions() {
    let mut v = mount(RsxNode::fragment(vec![
        rsx! {<Host><Host focusable/><Host tab_index={2}/><Host disabled focusable/></Host>},
        rsx! {<Host><Host tab_index={1}/><Host tab_index={2}/><Host inert><Host focusable/></Host><Host tab_index={0}/></Host>},
    ]));
    let a = children(&v);
    let b = v.node_arena().children_of(v.scene.ui_root_keys[1]);
    let order = [b[0], a[1], b[1], a[0], b[3]];
    assert_eq!(v.navigation_builds(), 0);
    for expected in order.into_iter().cycle().take(6) {
        assert!(tab(&mut v, false).handled);
        assert_eq!(v.focused_node_id(), Some(expected));
    }
    for expected in order.into_iter().rev() {
        assert!(tab(&mut v, true).handled);
        assert_eq!(v.focused_node_id(), Some(expected));
    }
    assert_eq!(v.navigation_builds(), 1);
}

#[test]
fn negative_index_is_an_anchor_but_never_a_destination() {
    let mut v = mount(rsx! {<Host><Host focusable/><Host tab_index={-1}/><Host focusable/></Host>});
    let ids = children(&v);
    v.set_focused_node_id(Some(ids[1]));
    assert!(v.focus_next());
    assert_eq!(v.focused_node_id(), Some(ids[2]));
    assert!(v.focus_previous());
    assert_eq!(v.focused_node_id(), Some(ids[0]));
    v.set_focused_node_id(Some(ids[1]));
    assert!(v.focus_previous());
    assert_eq!(v.focused_node_id(), Some(ids[0]));
}

#[test]
fn release_at_either_boundary_survives_host_reset() {
    let mut v = mount(rsx! {<Host><Host focusable/><Host focusable/></Host>});
    v.set_focus_boundary(FocusBoundary::Release);
    let ids = children(&v);
    assert!(tab(&mut v, true).handled);
    assert_eq!(v.focused_node_id(), Some(ids[1]));
    assert!(tab(&mut v, false).allows_default());
    v.clear_input_state();
    assert!(tab(&mut v, false).handled);
    assert_eq!(v.focused_node_id(), Some(ids[0]));
    assert!(tab(&mut v, true).allows_default());
    let mut empty = mount(rsx! {<Host />});
    assert!(tab(&mut empty, false).allows_default());
    let mut one = mount(rsx! {<Host focusable/>});
    assert!(tab(&mut one, false).handled);
    assert!(tab(&mut one, true).handled);
    one.set_focus_boundary(FocusBoundary::Release);
    assert!(tab(&mut one, false).allows_default());
}

#[test]
fn navigation_reports_keyboard_reason_without_key_up_or_modified_tab_duplicates() {
    let log = Rc::new(RefCell::new(vec![]));
    let observed = log.clone();
    let mut v = mount(rsx! {
        <Host on_focus={move |e:&mut FocusEvent| observed.borrow_mut().push(e.reason)}>
            <Host focusable/><Host focusable/>
        </Host>
    });
    let mut event = key(Key::Tab, Modifiers::empty());
    v.dispatch_platform_key_event(&event);
    event.pressed = false;
    v.dispatch_platform_key_event(&event);
    for modifier in [Modifiers::CTRL, Modifiers::META, Modifiers::ALT] {
        assert!(
            v.dispatch_platform_key_event_outcome(&key(Key::Tab, modifier))
                .allows_default()
        );
    }
    event.pressed = true;
    event.is_composing = true;
    v.dispatch_platform_key_event(&event);
    assert_eq!(*log.borrow(), [FocusReason::Keyboard]);
    assert_eq!(v.focused_node_id(), Some(children(&v)[0]));
}

#[test]
fn cancellation_claim_and_explicit_requests_win_but_propagation_alone_does_not() {
    for mode in 0..4 {
        let last = NodeRef::new();
        let to = last.clone();
        let mut v = mount(rsx! {
            <Host on_key_down={move |e:&mut KeyDownEvent| match mode {
                0 => e.meta.prevent_default(),
                1 => e.meta.mark_handled(),
                2 => e.meta.viewport().request_focus(&to),
                _ => e.meta.stop_propagation(),
            }}>
                <Host focusable/><Host focusable node_ref={last.clone()}/>
            </Host>
        });
        assert!(!tab(&mut v, false).allows_default());
        assert_eq!(
            v.focused_node_id(),
            match mode {
                0 | 1 => None,
                2 => Some(children(&v)[1]),
                _ => Some(children(&v)[0]),
            }
        );
    }
}

#[test]
fn capture_owns_tab_until_released() {
    let mut v = mount(rsx! {<Host><Host focusable/><Host focusable/></Host>});
    let root = v.scene.ui_root_keys[0];
    v.set_keyboard_capture(Some(root));
    assert!(tab(&mut v, false).handled);
    assert_eq!(v.focused_node_id(), None);
    v.set_keyboard_capture(None);
    assert!(tab(&mut v, false).handled);
    assert_eq!(v.focused_node_id(), Some(children(&v)[0]));
}

#[test]
fn navigation_order_rebuilds_for_eligibility_and_topology_only() {
    let build = |disabled: bool, index: i32, color: crate::style::Color| {
        rsx! {
            <Host style={{background:color}}>
                <Host focusable disabled={disabled}/><Host tab_index={index}/>
            </Host>
        }
    };
    let red = crate::style::Color::rgb(255, 0, 0);
    let mut v = mount(build(false, 0, red.clone()));
    v.focus_next();
    v.render_rsx(&build(false, 0, crate::style::Color::rgb(0, 0, 255)))
        .unwrap();
    v.focus_next();
    assert_eq!(v.navigation_builds(), 1);
    v.render_rsx(&build(true, 0, red.clone())).unwrap();
    v.focus_next();
    assert_eq!(v.navigation_builds(), 2);
    assert_eq!(v.focused_node_id(), Some(children(&v)[1]));
    v.render_rsx(&build(true, -1, red)).unwrap();
    assert!(!v.focus_next());
    assert_eq!(v.navigation_builds(), 3);
    v.render_rsx(&rsx! {<Host><Host focusable/></Host>})
        .unwrap();
    assert!(v.focus_next());
    assert_eq!(v.navigation_builds(), 4);
}

#[test]
fn custom_strategy_cannot_focus_a_disabled_node() {
    struct Choose(NodeId);
    impl FocusNavigator for Choose {
        fn next(&self, cx: &FocusNavigationContext<'_>, _: FocusDirection) -> Option<NodeId> {
            assert_eq!(cx.stops().count(), 2);
            Some(self.0)
        }
    }
    let mut v =
        mount(rsx! {<Host><Host focusable/><Host focusable disabled/><Host focusable/></Host>});
    let ids = children(&v);
    v.set_focus_navigator(Choose(ids[2]));
    assert!(v.focus_next());
    v.set_focus_navigator(Choose(ids[1]));
    assert!(!v.focus_next());
    assert_eq!(v.focused_node_id(), Some(ids[2]));
}

#[test]
fn single_line_read_only_and_explicit_navigate_leave_text_unchanged() {
    let text = Binding::new("abc".to_string());
    let mut v = mount(rsx! {
        <Host>
            <TextArea binding={text.clone()} multiline={false}/>
            <TextArea read_only/>
            <TextArea tab_behavior={TabBehavior::Navigate}/>
            <Host focusable/>
        </Host>
    });
    for expected in children(&v) {
        assert!(tab(&mut v, false).handled);
        assert_eq!(v.focused_node_id(), Some(expected));
    }
    assert_eq!(text.snapshot().get(), "abc");
}

#[test]
fn editor_indent_outdent_and_escape_then_tab() {
    let text = Binding::new(String::new());
    let mut v = mount(rsx! {<Host><TextArea binding={text.clone()}/><Host focusable/></Host>});
    let ids = children(&v);
    v.focus_next();
    assert!(tab(&mut v, false).handled);
    assert_eq!(text.snapshot().get(), "    ");
    tab(&mut v, true);
    assert_eq!(text.snapshot().get(), "");
    assert_eq!(v.focused_node_id(), Some(ids[0]));
    v.dispatch_platform_key_event(&key(Key::Escape, Modifiers::empty()));
    tab(&mut v, false);
    assert_eq!(v.focused_node_id(), Some(ids[1]));
}

#[test]
fn composition_and_modified_tab_neither_move_nor_edit() {
    let text = Binding::new(String::new());
    let mut v = mount(rsx! {<Host><TextArea binding={text.clone()}/><Host focusable/></Host>});
    v.focus_next();
    let owner = v.focused_node_id();
    v.dispatch_platform_key_event(&key(Key::Tab, Modifiers::CTRL));
    let mut composing = key(Key::Tab, Modifiers::empty());
    composing.is_composing = true;
    v.dispatch_platform_key_event(&composing);
    v.dispatch_ime_preedit_event("中".into(), Some((3, 3)));
    tab(&mut v, false);
    assert_eq!(v.focused_node_id(), owner);
    assert_eq!(text.snapshot().get(), "");
}

#[test]
fn views_do_not_share_navigation_position_or_boundary() {
    let scene = || rsx! {<Host><Host focusable/><Host focusable/></Host>};
    let (mut a, mut b) = (mount(scene()), mount(scene()));
    b.set_focus_boundary(FocusBoundary::Release);
    assert!(a.focus_next());
    assert!(a.focus_previous());
    assert_eq!(b.focused_node_id(), None);
    assert!(b.focus_previous());
    assert!(!b.focus_next());
    drop(a);
    assert!(b.focus_previous());
}

#[test]
fn changing_and_removing_tab_behavior_does_not_remount_the_editor() {
    let text = Binding::new(String::new());
    let build = |behavior| {
        rsx! {
            <Host>
                <TextArea binding={text.clone()} tab_behavior={behavior}/>
                <Host focusable/>
            </Host>
        }
    };
    let mut v = mount(build(TabBehavior::Navigate));
    let ids = children(&v);
    v.focus_next();
    v.render_rsx(&build(TabBehavior::Indent)).unwrap();
    assert_eq!(ids, children(&v));
    tab(&mut v, false);
    assert_eq!(text.snapshot().get(), "    ");
    v.render_rsx(&build(TabBehavior::Navigate)).unwrap();
    assert_eq!(ids, children(&v));
    tab(&mut v, false);
    assert_eq!(v.focused_node_id(), Some(ids[1]));
    v.focus_previous();
    v.render_rsx(&rsx! {<Host><TextArea binding={text.clone()}/><Host focusable/></Host>})
        .unwrap();
    assert_eq!(ids, children(&v));
    tab(&mut v, false);
    assert_eq!(v.focused_node_id(), Some(ids[0]));
    assert_eq!(text.snapshot().get(), "        ");
}

#[test]
fn keyed_root_reorder_invalidates_the_cached_order() {
    let tree = |reverse: bool| {
        let a = rsx! {<Host key={"a"} focusable/>};
        let b = rsx! {<Host key={"b"} focusable/>};
        RsxNode::fragment(if reverse { vec![b, a] } else { vec![a, b] })
    };
    let mut v = mount(tree(false));
    v.focus_next();
    let old = v.scene.ui_root_keys.clone();
    v.set_focused_node_id(None);
    v.render_rsx(&tree(true)).unwrap();
    assert!(v.focus_next());
    assert_eq!(v.focused_node_id(), Some(old[1]));
    assert_eq!(v.navigation_builds(), 2);
}

#[test]
fn roving_stops_are_live_for_direct_focus_nested_groups_and_disabled_items() {
    use crate::ui::RovingFocus::{Group, Item, Preferred};
    let tree = |disabled: bool| {
        rsx! {
            <Host roving={Group}>
                <Host focusable roving={Item}/>
                <Host focusable roving={Preferred} disabled={disabled}/>
                <Host roving={Group}>
                    <Host focusable roving={Item}/>
                    <Host focusable roving={Item}/>
                </Host>
            </Host>
        }
    };
    let mut v = mount(tree(false));
    let items = children(&v);
    let nested = v.node_arena().children_of(items[2]);
    assert!(tab(&mut v, false).handled);
    assert_eq!(v.focused_node_id(), Some(items[1]));
    v.set_focused_node_id(Some(items[0]));
    assert!(v.node_state(items[0]).unwrap().tab_stop());
    assert!(!v.node_state(items[1]).unwrap().tab_stop());
    assert!(tab(&mut v, false).handled);
    assert_eq!(v.focused_node_id(), Some(nested[0]));
    v.set_focused_node_id(Some(nested[1]));
    assert!(tab(&mut v, true).handled);
    assert_eq!(v.focused_node_id(), Some(items[0]));
    v.set_focused_node_id(Some(items[1]));
    v.render_rsx(&tree(true)).unwrap();
    assert_eq!(v.focused_node_id(), None);
    assert!(v.node_state(items[0]).unwrap().tab_stop());
    assert!(!v.node_state(nested[0]).unwrap().tab_stop());
    assert!(v.node_state(nested[1]).unwrap().tab_stop());
}

#[test]
fn text_area_key_handler_can_veto_editing_and_be_removed_without_remounting() {
    let text = Binding::new("a".to_owned());
    let mut v = mount(rsx! {
        <TextArea auto_focus binding={text.clone()} on_key_down={|e:&mut KeyDownEvent| {
            if e.key.key == Key::Backspace { e.meta.prevent_default(); }
        }}/>
    });
    let editor = v.focused_node_id().unwrap();
    let end = key(Key::End, Modifiers::empty());
    let delete = key(Key::Backspace, Modifiers::empty());
    assert!(v.dispatch_platform_key_event_outcome(&end).handled);
    assert!(
        v.dispatch_platform_key_event_outcome(&delete)
            .default_prevented
    );
    assert_eq!(text.snapshot().get(), "a");
    v.render_rsx(&rsx! {<TextArea auto_focus binding={text.clone()}/>})
        .unwrap();
    assert_eq!(v.focused_node_id(), Some(editor));
    assert!(v.dispatch_platform_key_event_outcome(&delete).handled);
    assert_eq!(text.snapshot().get(), "");
}

mod scale;
