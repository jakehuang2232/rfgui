use super::*;
use crate::platform::Key;
use crate::style::{Color, Layout, Length, ScrollDirection};
use crate::ui::{FocusRing, InputModality, NodeRef, rsx};
use crate::view::{Element as Host, base_component::DirtyFlags};
use std::{cell::RefCell, rc::Rc};

fn mount(tree: RsxNode) -> Viewport {
    let mut view = Viewport::new();
    view.set_size(320, 240);
    view.set_use_incremental_commit(true);
    view.render_rsx(&tree).unwrap();
    view.run_layout_pass();
    view
}

fn key(key: Key) -> PlatformKeyEvent {
    PlatformKeyEvent {
        key,
        characters: None,
        modifiers: Modifiers::empty(),
        repeat: false,
        pressed: true,
        is_composing: false,
        timestamp: crate::time::Instant::now(),
    }
}

#[test]
fn focus_state_is_consistent_in_handlers_and_outside_dispatch() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (gain, lose) = (log.clone(), log.clone());
    let mut v = mount(rsx! {
        <Host on_focus={move |e: &mut FocusEvent| gain.borrow_mut().push((e.meta.target().state(),e.meta.current_target().state()))}
            on_blur={move |e: &mut BlurEvent| lose.borrow_mut().push((e.meta.target().state(),e.meta.current_target().state()))}>
            <Host><Host focusable/></Host><Host focusable/>
        </Host>
    });
    let root = v.scene.ui_root_keys[0];
    let ids = v.node_arena().children_of(root);
    let first = v.node_arena().children_of(ids[0])[0];
    v.dispatch_platform_key_event(&key(Key::Tab));
    let s = v.node_state(first).unwrap();
    assert!(s.focus_visible && s.focus_within && s.focused);
    assert!(v.node_state(ids[0]).unwrap().focus_within);
    assert!(!v.node_state(ids[1]).unwrap().focus_within);
    assert_eq!(log.borrow()[0], (s, v.node_state(root).unwrap()));
    v.focus_next();
    assert!(!v.node_state(ids[0]).unwrap().focus_within);
    assert!(!log.borrow()[1].0.focus_visible);
    assert!(
        log.borrow()[1].1.focus_within,
        "sibling transfer stays inside group"
    );
    v.set_host_focus(false);
    assert!(!v.node_state(root).unwrap().focus_within);
    assert!(!log.borrow().last().unwrap().1.focus_within);
    v.set_host_focus(true);
    assert!(v.node_state(ids[1]).unwrap().focus_visible);
}

#[test]
fn modality_is_local_and_switches_without_refocusing() {
    let build = || rsx! {<Host focusable style={{width:Length::px(90.), height:Length::px(42.)}}/>};
    let (mut a, mut b) = (mount(build()), mount(build()));
    let id = a.scene.ui_root_keys[0];
    a.set_focused_node_id(Some(id));
    assert_eq!(a.input_modality(), InputModality::Unspecified);
    assert!(!a.node_state(id).unwrap().focus_visible);
    a.dispatch_platform_key_event(&key(Key::ShiftLeft));
    let mut composing = key(Key::Enter);
    composing.is_composing = true;
    a.dispatch_platform_key_event(&composing);
    assert!(!a.node_state(id).unwrap().focus_visible);
    a.dispatch_platform_key_event(&key(Key::Space));
    assert!(a.node_state(id).unwrap().focus_visible);
    a.set_pointer_position_viewport(4., 4.);
    a.dispatch_pointer_move_event();
    assert_eq!(a.input_modality(), InputModality::Keyboard);
    a.dispatch_pointer_down_event(PointerButton::Left);
    assert_eq!(a.focused_node_id(), Some(id));
    assert_eq!(a.input_modality(), InputModality::Pointer);
    assert!(!a.node_state(id).unwrap().focus_visible);
    assert!(a.node_state(id).unwrap().focus_within);
    b.focus_next();
    assert_eq!(b.input_modality(), InputModality::Keyboard);
    a.set_host_focus(false);
    a.set_host_focus(true);
    assert!(!a.node_state(id).unwrap().focus_visible);
    b.clear_input_state();
    assert_eq!(b.input_modality(), InputModality::Unspecified);
    assert!(b.node_arena().focus_ring(id).is_none());
}

#[test]
fn sibling_navigation_invalidates_only_the_changed_ring_owners() {
    let ring = FocusRing::new(Color::rgb(128, 24, 12), 3);
    let mut v = mount(rsx! {
        <Host focus_within_ring={ring}>
            <Host focusable/><Host focusable/><Host/>
        </Host>
    });
    let root = v.scene.ui_root_keys[0];
    let ids = v.node_arena().children_of(root);
    v.focus_next();
    assert_eq!(v.node_arena().focus_ring(root), Some(ring));
    assert_eq!(
        v.node_arena().focus_ring(ids[0]),
        Some(FocusRing::default())
    );
    // Consume initial paint work from both the hosts and the arena, as a
    // completed frame does, before measuring the next transfer in isolation.
    scene_helpers::clear_subtree_dirty_flags_with_arena_dirty(
        &mut v.scene.node_arena,
        root,
        crate::view::node_arena::NodeArena::render_consumption_mask(),
    );
    assert!(
        !v.node_arena()
            .subtree_dirty_intersects(root, DirtyFlags::ALL)
    );
    v.focus_next();
    let arena = v.node_arena();
    assert_eq!(arena.arena_local_dirty(root), DirtyFlags::NONE);
    assert_eq!(arena.arena_local_dirty(ids[2]), DirtyFlags::NONE);
    for &key in &ids[..2] {
        assert_eq!(arena.arena_local_dirty(key), DirtyFlags::PAINT);
    }
    assert!(arena.focus_ring(ids[0]).is_none());
    assert!(arena.focus_ring(ids[1]).is_some());
}

#[test]
fn updating_ring_preserves_focus_and_navigation_order() {
    let tree = |ring: FocusRing| rsx! {<Host focusable focus_ring={ring}/>};
    let mut v = mount(tree(FocusRing::NONE));
    let root = v.scene.ui_root_keys[0];
    v.focus_next();
    assert_eq!(v.node_arena().focus_ring(root), None);
    assert!(v.node_state(root).unwrap().focus_visible);
    let new = FocusRing::new(Color::rgb(255, 0, 0), 3);
    v.render_rsx(&tree(new)).unwrap();
    assert_eq!(v.focused_node_id(), Some(root));
    assert_eq!(v.node_arena().focus_ring(root), Some(new));
    v.render_rsx(&rsx! {<Host focusable/>}).unwrap();
    assert_eq!(v.node_arena().focus_ring(root), Some(FocusRing::default()));
    v.focus_next();
    assert_eq!(v.navigation_builds(), 1);
}

#[test]
fn keyboard_redirect_reveals_the_final_target_through_both_scrollports_once() {
    let target = NodeRef::new();
    let dest = target.clone();
    let mut v = mount(rsx! {
        <Host style={{width:Length::px(140.),height:Length::px(100.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
            <Host style={{width:Length::px(140.), layout:Layout::flow().column()}}>
                <Host focusable on_focus={move |e:&mut FocusEvent|e.meta.viewport().request_focus(&dest)}
                    style={{width:Length::px(130.),height:Length::px(180.)}} />
                <Host style={{width:Length::px(120.), height:Length::px(60.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
                    <Host style={{width:Length::px(120.),layout:Layout::flow().column()}}>
                        <Host style={{width:Length::px(110.),height:Length::px(140.)}}/>
                        <Host focusable node_ref={target.clone()} style={{width:Length::px(110.),height:Length::px(30.)}}/>
                        <Host style={{width:Length::px(110.),height:Length::px(50.)}}/>
                    </Host>
                </Host>
            </Host>
        </Host>
    });
    v.dispatch_platform_key_event(&key(Key::Tab));
    let arena = v.node_arena();
    let owner = arena.resolve_node_ref(&target).unwrap();
    assert_eq!(v.focused_node_id(), Some(owner));
    let outer = arena.roots()[0];
    let inner = arena.parent_of(arena.parent_of(owner).unwrap()).unwrap();
    assert_eq!(
        arena.get(inner).unwrap().element.get_scroll_offset().1,
        110.
    );
    assert_eq!(
        arena.get(outer).unwrap().element.get_scroll_offset().1,
        140.
    );
    let rect = dispatch::event_bounds(
        arena,
        owner,
        &arena.get(owner).unwrap().element.box_model_snapshot(),
    );
    assert_eq!((rect.y, rect.height), (70., 30.));
    let id = arena.get(outer).unwrap().element.stable_id();
    set_scroll_offset_by_id(arena, outer, id, (0., 0.));
    v.sync_interaction();
    v.set_focused_node_id(Some(owner));
    assert_eq!(
        v.node_arena()
            .get(outer)
            .unwrap()
            .element
            .get_scroll_offset()
            .1,
        0.
    );
}

#[test]
fn oversized_target_covering_the_scrollport_keeps_the_reading_position() {
    let mut v = mount(rsx! {
        <Host style={{width:Length::px(160.), height:Length::px(80.), layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
            <Host focusable style={{width:Length::px(140.),height:Length::px(240.)}} />
        </Host>
    });
    let root = v.scene.ui_root_keys[0];
    let id = v.node_arena().get(root).unwrap().element.stable_id();
    set_scroll_offset_by_id(v.node_arena(), root, id, (0., 64.));
    assert_eq!(
        v.node_arena()
            .get(root)
            .unwrap()
            .element
            .get_scroll_offset()
            .1,
        64.
    );
    assert!(v.focus_next());
    assert_eq!(
        v.node_arena()
            .get(root)
            .unwrap()
            .element
            .get_scroll_offset()
            .1,
        64.
    );
}

#[test]
fn text_input_keeps_a_visible_indicator_for_pointer_and_keyboard() {
    use crate::view::TextArea;
    let mut v = mount(rsx! {<TextArea style={{width:Length::px(180.), height:Length::px(32.)}} />});
    let id = v.scene.ui_root_keys[0];
    v.set_pointer_position_viewport(5., 5.);
    v.dispatch_pointer_down_event(PointerButton::Left);
    assert_eq!(v.input_modality(), InputModality::Pointer);
    assert!(v.node_state(id).unwrap().focus_visible);
    assert_eq!(v.node_arena().focus_ring_outset(id), 2.);
    v.dispatch_platform_key_event(&key(Key::ArrowDown));
    assert!(v.node_state(id).unwrap().focus_visible);
    v.set_host_focus(false);
    assert_eq!(v.node_arena().focus_ring_outset(id), 0.);
    assert!(!v.node_state(id).unwrap().focus_visible);
}
