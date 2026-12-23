use super::*;
use crate::platform::input::Key;
use crate::ui::{FocusReason, NodeRef, rsx};
use crate::view::Element as Host;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn render(tree: RsxNode) -> Viewport {
    let mut view = Viewport::new();
    view.render_rsx(&tree).unwrap();
    view
}

fn key(pressed: bool) -> PlatformKeyEvent {
    PlatformKeyEvent {
        key: Key::Enter,
        characters: None,
        modifiers: Modifiers::empty(),
        pressed,
        repeat: false,
        is_composing: false,
        timestamp: crate::time::Instant::now(),
    }
}

fn focus(view: &mut Viewport, target: NodeId) {
    view.set_focused_node_id(Some(target));
}

#[test]
fn focus_and_blur_bubble_once_with_related_targets() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (gain, lose) = (log.clone(), log.clone());
    let mut view = render(rsx! {
        <Host
            on_focus={move |e: &mut FocusEvent| gain.borrow_mut().push((true, e.meta.target_id(), e.meta.related_target().map(|t| t.id), e.reason))}
            on_blur={move |e: &mut BlurEvent| lose.borrow_mut().push((false, e.meta.target_id(), e.meta.related_target().map(|t| t.id), e.reason))}
        >
            <Host focusable /><Host focusable />
        </Host>
    });
    let root = view.scene.ui_root_keys[0];
    let children = view.node_arena().children_of(root);
    let (a, b) = (children[0], children[1]);
    focus(&mut view, a);
    focus(&mut view, a);
    focus(&mut view, b);
    view.clear_input_state();
    let p = FocusReason::Programmatic;
    assert_eq!(
        *log.borrow(),
        [
            (true, a, None, p),
            (false, a, Some(b), p),
            (true, b, Some(a), p),
            (false, b, None, p)
        ]
    );
}

#[test]
fn key_down_focus_is_delivered_before_return() {
    let notified = Rc::new(Cell::new(false));
    let gain = notified.clone();
    let mut view = render(rsx! {
        <Host focusable
            on_key_down={|e: &mut KeyDownEvent| e.meta.viewport().set_focus(Some(e.meta.target_id()))}
            on_focus={move |_: &mut FocusEvent| gain.set(true)}
        />
    });
    assert!(view.dispatch_platform_key_event(&key(true)));
    assert_eq!(view.focused_node_id(), Some(view.scene.ui_root_keys[0]));
    assert!(notified.get());
}

#[test]
fn redirect_during_blur_skips_the_superseded_target() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let dest = Rc::new(Cell::new(None));
    let (gain, lose, redirect) = (log.clone(), log.clone(), dest.clone());
    let mut view = render(rsx! {
        <Host
            on_focus={move |e: &mut FocusEvent| gain.borrow_mut().push((true,e.meta.target_id(),e.meta.related_target().map(|t| t.id)))}
            on_blur={move |e: &mut BlurEvent| {
                lose.borrow_mut().push((false,e.meta.target_id(),e.meta.related_target().map(|t| t.id)));
                e.meta.viewport().set_focus(redirect.get());
            }}
        >
            <Host focusable /><Host focusable /><Host focusable />
        </Host>
    });
    let children = view.node_arena().children_of(view.scene.ui_root_keys[0]);
    let (a, b, c) = (children[0], children[1], children[2]);
    dest.set(Some(c));
    focus(&mut view, a);
    focus(&mut view, b);
    assert_eq!(view.focused_node_id(), Some(c));
    assert_eq!(
        *log.borrow(),
        [(true, a, None), (false, a, Some(b)), (true, c, Some(a))]
    );
}

#[test]
fn a_ref_from_another_viewport_cannot_alias_the_same_slot() {
    let handle = NodeRef::new();
    let a = render(rsx! { <Host focusable node_ref={handle.clone()} /> });
    let b = render(rsx! { <Host /> });
    assert_eq!(a.scene.ui_root_keys, b.scene.ui_root_keys);
    assert_eq!(
        a.node_arena().resolve_node_ref(&handle),
        Some(a.scene.ui_root_keys[0])
    );
    assert_eq!(b.node_arena().resolve_node_ref(&handle), None);
}

#[test]
fn keyboard_capture_and_focus_are_local_and_reset_together() {
    let build = || {
        render(rsx! {
            <Host on_key_down={|e: &mut KeyDownEvent| e.meta.viewport().acquire_keyboard_capture(e.meta.current_target_id())}>
                <Host focusable />
            </Host>
        })
    };
    let (mut a, mut b) = (build(), build());
    let root = a.scene.ui_root_keys[0];
    let child = a.node_arena().children_of(root)[0];
    focus(&mut a, child);
    let b_child = b.node_arena().children_of(b.scene.ui_root_keys[0])[0];
    focus(&mut b, b_child);
    a.dispatch_platform_key_event(&key(true));
    assert_eq!(a.keyboard_dispatch_target(), Some(root));
    assert_eq!(a.focused_node_id(), Some(child));
    assert_eq!(b.keyboard_dispatch_target(), Some(b_child));
    a.clear_input_state();
    assert_eq!(a.focused_node_id(), None);
    assert_eq!(a.keyboard_capture_node_id(), None);
    assert_eq!(b.focused_node_id(), Some(b_child));
}

#[test]
fn keyboard_outcome_tracks_delivery_claim_cancel_and_propagation_independently() {
    let mut empty = Viewport::new();
    assert_eq!(
        empty.dispatch_platform_key_event_outcome(&key(true)),
        crate::ui::DispatchOutcome::default()
    );
    let mut passive = render(rsx! { <Host /> });
    let delivered = passive.dispatch_platform_key_event_outcome(&key(true));
    assert!(delivered.dispatched && delivered.allows_default());
    assert!(!delivered.propagation_stopped);
    let mut view = render(rsx! {
        <Host on_key_down={|e: &mut KeyDownEvent| e.meta.stop_propagation()}
              on_key_up={|e: &mut KeyUpEvent| e.meta.prevent_default()} />
    });
    let down = view.dispatch_platform_key_event_outcome(&key(true));
    assert!(down.propagation_stopped && down.allows_default());
    let up = view.dispatch_platform_key_event_outcome(&key(false));
    assert!(up.default_prevented && !up.handled && !up.allows_default());
    let mut claimed =
        render(rsx! {<Host on_key_down={|e: &mut KeyDownEvent| e.meta.mark_handled()} />});
    let result = claimed.dispatch_platform_key_event_outcome(&key(true));
    assert!(result.handled && !result.default_prevented && !result.propagation_stopped);
    assert!(!result.allows_default());
}

#[test]
fn textarea_claims_tab_and_edits_only_once() {
    use crate::ui::Binding;
    use crate::view::TextArea;
    let content = Binding::new(String::new());
    let mut view = render(rsx! { <TextArea binding={content.clone()} /> });
    view.set_focused_node_id(Some(view.scene.ui_root_keys[0]));
    let mut event = key(true);
    event.key = Key::Tab;
    let outcome = view.dispatch_platform_key_event_outcome(&event);
    assert!(outcome.handled && !outcome.allows_default());
    assert_eq!(content.snapshot().get(), "    ");
}

#[test]
fn a_ref_rebound_in_another_arena_survives_the_old_owners_unbind() {
    let target = NodeRef::new();
    let build = || render(rsx! { <Host focusable node_ref={target.clone()} /> });
    let (mut a, mut b) = (build(), build());
    assert!(!a.request_focus(&target));
    assert_eq!(a.focused_node_id(), None);
    a.render_rsx(&rsx! { <Host /> }).unwrap();
    assert!(b.request_focus(&target));
    assert_eq!(b.focused_node_id(), Some(b.scene.ui_root_keys[0]));
}

#[test]
fn queued_refs_follow_the_current_binding_and_stale_requests_do_not_blur() {
    let target = NodeRef::new();
    let requested = target.clone();
    let mut view = render(rsx! {
        <Host on_key_up={move |e: &mut KeyUpEvent| e.meta.viewport().request_focus(&requested)}>
            <Host focusable node_ref={target.clone()} />
        </Host>
    });
    let first = view.node_arena().children_of(view.scene.ui_root_keys[0])[0];
    view.dispatch_platform_key_event(&key(false));
    assert_eq!(view.focused_node_id(), Some(first));
    view.set_use_incremental_commit(false);
    view.render_rsx(&rsx! {<Host><Host focusable node_ref={target.clone()} /></Host>})
        .unwrap();
    let rebuilt = view.node_arena().children_of(view.scene.ui_root_keys[0])[0];
    assert_ne!(first, rebuilt);
    assert_eq!(view.focused_node_id(), Some(rebuilt));
    view.set_focused_node_id(Some(first));
    assert_eq!(view.focused_node_id(), Some(rebuilt));
    view.render_rsx(&rsx! { <Host focusable /> }).unwrap();
    let root = view.scene.ui_root_keys[0];
    view.set_focused_node_id(Some(root));
    assert!(!view.request_focus(&target));
    assert_eq!(view.focused_node_id(), Some(root));
}

#[test]
fn focus_redirect_cycle_terminates_and_later_requests_work() {
    let left = NodeRef::new();
    let right = NodeRef::new();
    let (to_left, to_right) = (left.clone(), right.clone());
    let count = Rc::new(Cell::new(0));
    let log = count.clone();
    let mut view = render(rsx! {
        <Host on_focus={move |_: &mut FocusEvent| log.set(log.get()+1)}>
            <Host focusable node_ref={left.clone()} on_focus={move |e: &mut FocusEvent| e.meta.viewport().request_focus(&to_right)} />
            <Host focusable node_ref={right.clone()} on_focus={move |e: &mut FocusEvent| e.meta.viewport().request_focus(&to_left)} />
        </Host>
    });
    assert!(view.request_focus(&left));
    assert!((2..=3).contains(&count.get()));
    assert!(view.focused_node_id().is_some());
    view.set_focused_node_id(None);
    assert_eq!(view.focused_node_id(), None);
}

#[test]
fn full_reset_cannot_be_undone_by_a_blur_handler() {
    let count = Rc::new(Cell::new(0));
    let log = count.clone();
    let mut view = render(rsx! {
        <Host focusable on_focus={move |_: &mut FocusEvent| log.set(log.get()+1)}
              on_blur={|e: &mut BlurEvent| {
                  e.meta.viewport().set_focus(Some(e.meta.target_id()));
                  e.meta.viewport().acquire_keyboard_capture(e.meta.target_id());
              }} />
    });
    view.set_focused_node_id(Some(view.scene.ui_root_keys[0]));
    view.clear_input_state();
    assert_eq!(view.focused_node_id(), None);
    assert_eq!(view.keyboard_capture_node_id(), None);
    assert_eq!(count.get(), 1);
}

#[test]
fn stable_id_collisions_do_not_transfer_focus_across_remounts() {
    use crate::view::base_component::Element;
    use crate::view::node_arena::Node;
    let node = || {
        let mut node = Node::new(Box::new(Element::new_with_id(42, 0., 0., 20., 20.)));
        node.interaction.make_mut().focusable = Some(true);
        node
    };
    for collision_before in [false, true] {
        let mut view = Viewport::new();
        let alias = collision_before.then(|| view.scene.node_arena.insert(node()));
        let old = view.scene.node_arena.insert_with_key(|_| node());
        view.scene.ui_root_keys = vec![old];
        view.set_focused_node_id(Some(old));
        assert_eq!(view.focused_node_id(), Some(old));
        let snapshot = view.input_target_ids();
        view.scene.node_arena.remove(old);
        if let Some(alias) = alias {
            view.scene.node_arena.remove(alias);
        }
        let new = view.scene.node_arena.insert(node());
        if !collision_before {
            view.scene.node_arena.insert_with_key(|_| node());
        }
        view.scene.ui_root_keys = vec![new];
        view.fix_up_input_targets(snapshot);
        view.sync_focus_dispatch();
        assert_eq!(view.focused_node_id(), None);
    }
}

#[test]
fn focus_request_batch_uses_last_valid_target_and_skips_intermediate_notifications() {
    let left = NodeRef::new();
    let right = NodeRef::new();
    let missing = NodeRef::new();
    let (first, last) = (left.clone(), right.clone());
    let log = Rc::new(RefCell::new(Vec::new()));
    let notified = log.clone();
    let mut view = render(rsx! {
        <Host on_key_down={move |e: &mut KeyDownEvent| {
            let mut viewport = e.meta.viewport();
            viewport.request_focus(&first);
            viewport.request_focus(&last);
            viewport.request_focus(&missing);
        }} on_focus={move |e: &mut FocusEvent| notified.borrow_mut().push(e.meta.target_id())}>
            <Host focusable node_ref={left} />
            <Host focusable node_ref={right.clone()} />
        </Host>
    });
    view.dispatch_platform_key_event(&key(true));
    let expected = view.node_arena().resolve_node_ref(&right).unwrap();
    assert_eq!(*log.borrow(), [expected]);
    assert_eq!(view.focused_node_id(), Some(expected));
}

#[test]
fn remount_rejects_a_different_host_and_releases_both_captures() {
    use crate::view::TextArea;
    let handle = NodeRef::new();
    let mut view = render(rsx! {
        <Host focusable node_ref={handle.clone()} on_key_down={|e: &mut KeyDownEvent| {
            e.meta.viewport().acquire_keyboard_capture(e.meta.target_id());
        }}/>
    });
    view.set_use_incremental_commit(false);
    assert!(view.request_focus(&handle));
    view.dispatch_platform_key_event(&key(true));
    let old = view.focused_node_id().unwrap();
    assert_eq!(view.keyboard_capture_node_id(), Some(old));
    view.set_pointer_capture_node_id(Some(old));
    view.render_rsx(&rsx! { <TextArea node_ref={handle.clone()} /> })
        .unwrap();
    assert!(view.node_arena().resolve_node_ref(&handle).is_some());
    assert_eq!(view.focused_node_id(), None);
    assert_eq!(view.keyboard_capture_node_id(), None);
    assert_eq!(view.pointer_capture_node_id(), None);
}

#[test]
fn compatibility_events_cannot_bypass_focus_ownership_or_emit_duplicate_notifications() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (gain, lose) = (log.clone(), log.clone());
    let mut view = render(rsx! {
        <Host on_focus={move |e:&mut FocusEvent| gain.borrow_mut().push((true, e.meta.target_id()))}
              on_blur={move |e:&mut BlurEvent| lose.borrow_mut().push((false, e.meta.target_id()))}>
            <Host focusable/><Host focusable/><Host focusable disabled/>
        </Host>
    });
    let root = view.node_arena().roots()[0];
    let ids = view.node_arena().children_of(root);
    assert!(!view.dispatch_focus_event(root));
    assert!(view.dispatch_focus_event(ids[0]));
    assert!(view.dispatch_focus_event(ids[0]));
    assert!(!view.dispatch_focus_event(ids[2]));
    assert!(!view.dispatch_blur_event(ids[1]));
    assert_eq!(view.focused_node_id(), Some(ids[0]));
    assert!(view.dispatch_focus_event(ids[1]));
    assert_eq!(view.focused_node_id(), Some(ids[1]));
    assert!(view.dispatch_blur_event(ids[1]));
    assert!(!view.dispatch_blur_event(ids[1]));
    assert_eq!(view.focused_node_id(), None);
    assert_eq!(
        *log.borrow(),
        [
            (true, ids[0]),
            (false, ids[0]),
            (true, ids[1]),
            (false, ids[1])
        ]
    );
}

#[test]
fn accessibility_focus_checks_ownership_and_attributes_each_transition() {
    use crate::ui::EventSource::{Accessibility, Synthetic};
    let (field, disabled) = (NodeRef::new(), NodeRef::new());
    let log = Rc::new(RefCell::new(Vec::new()));
    let (gain, lose) = (log.clone(), log.clone());
    let mut view = render(rsx! {
        <Host on_focus={move |e:&mut FocusEvent| gain.borrow_mut().push((true, e.meta.source()))}
              on_blur={move |e:&mut BlurEvent| lose.borrow_mut().push((false, e.meta.source()))}>
            <Host focusable/>
            <Host tab_index={-1} node_ref={field.clone()}/>
            <Host disabled focusable node_ref={disabled.clone()}/>
        </Host>
    });
    let mut other = render(rsx! {<Host><Host focusable/><Host focusable/></Host>});
    assert!(!other.request_accessibility_focus(&field));
    assert!(view.focus_next());
    let modality = view.input_modality();
    assert!(view.request_accessibility_focus(&field));
    assert_eq!(
        view.focused_node_id(),
        view.node_arena().resolve_node_ref(&field)
    );
    assert!(view.request_accessibility_focus(&field));
    assert!(!view.request_accessibility_focus(&disabled));
    assert_eq!(view.input_modality(), modality);
    assert!(view.focus_next());
    assert_eq!(
        *log.borrow(),
        [
            (true, Synthetic),
            (false, Accessibility),
            (true, Accessibility),
            (false, Synthetic),
            (true, Synthetic)
        ]
    );
    let current = view.focused_node_id();
    view.set_host_focus(false);
    assert!(!view.request_accessibility_focus(&field));
    assert_eq!(view.logical_focus_node_id(), current);
    view.set_host_focus(true);
    view.render_rsx(&rsx! {<Host/>}).unwrap();
    assert!(!view.request_accessibility_focus(&field));
}
