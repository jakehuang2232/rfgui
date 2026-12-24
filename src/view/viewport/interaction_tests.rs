use super::*;
use crate::style::Length;
use crate::ui::{FocusReason, NodeRef, rsx};
use crate::view::{Element as Host, Image, ImageSource, TextArea};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn mount(tree: RsxNode) -> Viewport {
    let mut v = Viewport::new();
    v.set_size(240, 120);
    v.set_use_incremental_commit(true);
    v.render_rsx(&tree).unwrap();
    v
}

fn root(v: &Viewport) -> NodeId {
    v.scene.ui_root_keys[0]
}

fn children(v: &Viewport) -> Vec<NodeId> {
    v.node_arena().children_of(root(v))
}

fn down(v: &mut Viewport) -> bool {
    v.run_layout_pass();
    v.set_pointer_position_viewport(5., 5.);
    v.set_pointer_button_pressed(PointerButton::Left, true);
    v.dispatch_pointer_down_event(PointerButton::Left)
}

#[test]
fn defaults_and_explicit_overrides_use_the_same_direct_focus_rules() {
    let mut v = mount(rsx! {
        <Host>
            <Host />
            <Host focusable />
            <Host tab_index={-1} />
            <Host tab_index={4} />
            <Host focusable={false} tab_index={0} />
            <TextArea read_only />
            <TextArea focusable={false} />
        </Host>
    });
    let ids = children(&v);
    let expected = [None, Some(0), Some(-1), Some(4), None, Some(0), None];
    assert_eq!(ids.len(), expected.len());
    for (id, index) in ids.into_iter().zip(expected) {
        let state = v.node_state(id).unwrap();
        assert_eq!(state.tab_index, index);
        assert_eq!(state.tab_stop(), index.is_some_and(|i| i >= 0));
        let before = v.focused_node_id();
        v.set_focused_node_id(Some(id));
        assert_eq!(v.focused_node_id(), index.map(|_| id).or(before));
    }
}

#[test]
fn initial_focus_uses_logical_order_and_never_repeats_on_rebuild() {
    let mut v = mount(rsx! {
        <Host>
            <Host disabled focusable auto_focus />
            <Host inert><TextArea auto_focus /></Host>
            <Host tab_index={-1} auto_focus />
            <TextArea auto_focus />
        </Host>
    });
    assert_eq!(v.focused_node_id(), Some(children(&v)[2]));
    v.set_focused_node_id(None);
    v.set_use_incremental_commit(false);
    v.render_rsx(&rsx! { <TextArea auto_focus content={"new"} /> })
        .unwrap();
    assert_eq!(v.focused_node_id(), None);
    let other = mount(rsx! { <TextArea auto_focus /> });
    assert_eq!(other.focused_node_id(), Some(root(&other)));
}

#[test]
fn late_mount_does_not_steal_focus_after_explicit_interaction() {
    let mut v = mount(rsx! {<Host><Host focusable /></Host>});
    let first = children(&v)[0];
    v.set_focused_node_id(Some(first));
    v.render_rsx(&rsx! {<Host><Host focusable /><TextArea auto_focus /></Host>})
        .unwrap();
    assert_eq!(v.focused_node_id(), Some(first));
}

#[test]
fn incremental_disable_blurs_once_releases_capture_and_stops_ime() {
    let editor = NodeRef::new();
    let blurred = Rc::new(Cell::new(0));
    let log = blurred.clone();
    let blur = crate::ui::on_blur(move |_| log.set(log.get() + 1));
    let build = |disabled: bool| {
        rsx! {
            <Host disabled={disabled}>
                <TextArea node_ref={editor.clone()} on_blur={blur.clone()} />
            </Host>
        }
    };
    let mut v = mount(build(false));
    let first = children(&v)[0];
    assert!(v.request_focus(&editor));
    v.set_keyboard_capture(Some(first));
    v.set_pointer_capture_node_id(Some(first));
    v.drain_platform_requests();
    v.render_rsx(&build(true)).unwrap();
    assert_eq!(children(&v)[0], first);
    assert_eq!(v.focused_node_id(), None);
    assert_eq!(v.keyboard_capture_node_id(), None);
    assert_eq!(v.pointer_capture_node_id(), None);
    assert_eq!(blurred.get(), 1);
    assert!(v.node_state(first).unwrap().disabled);
    assert!(!v.request_focus(&editor));
    assert!(
        v.drain_platform_requests()
            .ime_commands
            .iter()
            .any(|cmd| matches!(cmd, crate::platform::ImeCommand::Disable))
    );
    v.render_rsx(&build(false)).unwrap();
    assert_eq!(children(&v)[0], first);
    assert_eq!(blurred.get(), 1);
    assert_eq!(v.focused_node_id(), None);
    assert!(v.request_focus(&editor));
}

#[test]
fn removing_properties_restores_host_defaults_without_remounting() {
    let mut v = mount(rsx! {<Host tab_index={5}><TextArea inert focusable={false}/></Host>});
    let host = root(&v);
    let editor = children(&v)[0];
    assert!(!v.node_state(editor).unwrap().interactive());
    v.set_focused_node_id(Some(host));
    assert_eq!(v.focused_node_id(), Some(host));
    v.render_rsx(&rsx! {<Host><TextArea /></Host>}).unwrap();
    assert_eq!(root(&v), host);
    assert_eq!(children(&v)[0], editor);
    assert_eq!(v.focused_node_id(), None);
    assert!(!v.node_state(host).unwrap().focusable);
    assert!(v.node_state(editor).unwrap().tab_stop());
}

#[test]
fn pointer_keeps_hit_target_and_focus_goes_to_nearest_eligible_owner() {
    let observed = Rc::new(RefCell::new(None));
    let observe = observed.clone();
    let reason = Rc::new(Cell::new(None));
    let gained = reason.clone();
    let mut v = mount(rsx! {
        <Host focusable style={{width:Length::px(100.), height:Length::px(90.)}}>
            <Host focusable style={{width:Length::px(90.), height:Length::px(80.)}}
                on_focus={move |e: &mut FocusEvent| gained.set(Some(e.reason))}
                on_pointer_down={move |e: &mut PointerDownEvent| {
                    *observe.borrow_mut() = Some((e.meta.target_id(),e.meta.target().state()));
                }}>
                <Host style={{width:Length::px(80.),height:Length::px(60.)}} />
            </Host>
        </Host>
    });
    let owner = children(&v)[0];
    let child = v.node_arena().children_of(owner)[0];
    v.set_focused_node_id(Some(root(&v)));
    assert!(down(&mut v));
    let (target, state) = observed.borrow().unwrap();
    assert_eq!(target, child);
    assert!(state.pressed && state.visible && !state.focusable);
    assert_eq!(v.focused_node_id(), Some(owner));
    assert_eq!(reason.get(), Some(FocusReason::Pointer));
    assert!(v.node_state(child).unwrap().pressed);
    v.set_pointer_button_pressed(PointerButton::Left, false);
    v.dispatch_pointer_up_event(PointerButton::Left);
    assert!(!v.node_state(child).unwrap().pressed);
}

#[test]
fn pointer_suppression_and_cancellation_preserve_the_current_focus() {
    for suppress in [true, false] {
        let mut v = mount(rsx! {
            <Host focusable style={{width:Length::px(160.),height:Length::px(90.)}}>
                <Host focusable style={{width:Length::px(70.),height:Length::px(50.)}}
                    on_pointer_down={move |e: &mut PointerDownEvent| {
                        if suppress { e.meta.suppress_focus_change() } else { e.meta.prevent_default() }
                    }}/>
            </Host>
        });
        let initial = root(&v);
        v.set_focused_node_id(Some(initial));
        assert!(down(&mut v));
        assert_eq!(v.focused_node_id(), Some(initial));
    }
}

#[test]
fn disabled_and_inert_subtrees_block_pointer_keyboard_and_direct_focus() {
    for disabled in [true, false] {
        let calls = Rc::new(Cell::new(0));
        let observed = calls.clone();
        let mut v = mount(rsx! {
            <Host disabled={disabled} inert={!disabled} style={{width:Length::px(160.),height:Length::px(90.)}}>
                <Host focusable style={{width:Length::px(70.),height:Length::px(50.)}}
                    on_pointer_down={move |_: &mut PointerDownEvent| observed.set(observed.get()+1)}/>
            </Host>
        });
        let child = children(&v)[0];
        assert!(!down(&mut v));
        assert_eq!(calls.get(), 0);
        v.set_focused_node_id(Some(child));
        assert_eq!(v.focused_node_id(), None);
        assert_eq!(v.keyboard_dispatch_target(), None);
        let state = v.node_state(child).unwrap();
        assert!(state.visible && !state.interactive());
        assert_eq!(state.disabled, disabled);
        assert_eq!(state.inert, !disabled);
    }
}

#[test]
fn inactive_resource_slot_is_bound_but_cannot_take_focus() {
    let target = NodeRef::new();
    let source = ImageSource::Rgba {
        width: 1,
        height: 1,
        pixels: std::sync::Arc::from([255u8; 4]),
    };
    let slot = rsx! {<Host node_ref={target.clone()} focusable auto_focus />};
    let mut v = mount(rsx! {<Image source={source} error={slot} />});
    let owner = v.node_arena().resolve_node_ref(&target).unwrap();
    assert!(!v.node_state(owner).unwrap().visible);
    assert!(!v.request_focus(&target));
    assert_eq!(v.focused_node_id(), None);
}

#[test]
fn scroll_clipping_does_not_remove_focus_eligibility() {
    use crate::style::{Layout, ScrollDirection};
    let target = NodeRef::new();
    let mut v = mount(rsx! {
        <Host style={{width:Length::px(120.),height:Length::px(40.),scroll_direction:ScrollDirection::Vertical}}>
            <Host style={{width:Length::px(100.),layout:Layout::flow().column().no_wrap()}}>
                <Host style={{width:Length::px(90.),height:Length::px(220.)}}/>
                <Host node_ref={target.clone()} focusable style={{width:Length::px(90.),height:Length::px(20.)}}/>
            </Host>
        </Host>
    });
    v.run_layout_pass();
    let node = v.node_arena().resolve_node_ref(&target).unwrap();
    let rect = v
        .node_arena()
        .get(node)
        .unwrap()
        .element
        .box_model_snapshot();
    assert!(rect.y >= 40., "target outside the scrollport");
    assert!(v.node_state(node).unwrap().tab_stop());
    assert!(v.request_focus(&target));
}

#[test]
fn disabled_hit_does_not_blur_or_activate_the_parent() {
    let clicks = Rc::new(Cell::new(0));
    let observed = clicks.clone();
    let mut v = mount(rsx! {
        <Host focusable style={{width:Length::px(120.),height:Length::px(80.)}}
            on_click={move |_: &mut ClickEvent| observed.set(observed.get()+1)}>
            <Host disabled style={{width:Length::px(40.),height:Length::px(40.)}}/>
        </Host>
    });
    let initial = root(&v);
    v.set_focused_node_id(Some(initial));
    assert!(!down(&mut v));
    v.set_pointer_button_pressed(PointerButton::Left, false);
    v.dispatch_pointer_up_event(PointerButton::Left);
    assert!(!v.dispatch_click_event(PointerButton::Left));
    assert_eq!(v.focused_node_id(), Some(initial));
    assert_eq!(clicks.get(), 0);
}

#[test]
fn blur_on_pointer_down_is_not_undone_by_the_pointer_default() {
    let mut v = mount(rsx! {
        <Host focusable style={{width:Length::px(120.),height:Length::px(80.)}}
            on_pointer_down={|e: &mut PointerDownEvent| e.meta.current_target().blur()}/>
    });
    let target = root(&v);
    v.set_focused_node_id(Some(target));
    assert!(down(&mut v));
    assert_eq!(v.focused_node_id(), None);
}

#[test]
fn explicit_false_prevents_root_editor_from_receiving_fallback_input_or_ime() {
    let mut v = mount(rsx! {
        <TextArea focusable={false} style={{width:Length::px(120.),height:Length::px(40.)}} />
    });
    v.drain_platform_requests();
    down(&mut v);
    assert_eq!(v.focused_node_id(), None);
    assert!(!v.dispatch_text_input_event("a".into()));
    assert!(!v.dispatch_ime_preedit_event("字".into(), None));
    assert!(v.drain_platform_requests().ime_commands.is_empty());
}

#[test]
fn toggling_auto_focus_on_an_existing_host_is_not_a_mount() {
    let mut v = mount(rsx! {<Host focusable />});
    let first = root(&v);
    v.render_rsx(&rsx! {<Host focusable auto_focus />}).unwrap();
    assert_eq!(root(&v), first);
    assert_eq!(v.focused_node_id(), None);
}

#[test]
fn platform_contact_reaches_components_and_foreign_clicks_cannot_consume_it() {
    use PlatformPointerEventKind as Kind;
    let log = Rc::new(RefCell::new(Vec::new()));
    let (down, moved, up, click) = (log.clone(), log.clone(), log.clone(), log.clone());
    let mut view = mount(rsx! {
        <Host style={{width:Length::px(140.), height:Length::px(80.)}}
            on_pointer_down={move |e: &mut PointerDownEvent| down.borrow_mut().push(("down",e.pointer,0))}
            on_pointer_move={move |e: &mut PointerMoveEvent| moved.borrow_mut().push(("move",e.pointer,0))}
            on_pointer_up={move |e: &mut PointerUpEvent| up.borrow_mut().push(("up",e.pointer,0))}
            on_click={move |e: &mut ClickEvent| click.borrow_mut().push(("click",e.pointer,e.click_count))}
        />
    });
    view.run_layout_pass();
    view.set_pointer_position_viewport(10., 10.);
    let button = PointerButton::Left;
    for (id, device) in [
        (9, PointerType::Pen),
        (9, PointerType::Touch),
        (10, PointerType::Touch),
    ] {
        let send = |v: &mut Viewport, pointer_id, kind, pressure| {
            v.dispatch_platform_pointer_event(&PlatformPointerEvent {
                kind,
                pointer_id,
                pointer_type: device,
                pressure,
            })
        };
        view.set_pointer_button_pressed(button, true);
        send(&mut view, id, Kind::Down(button), 0.75);
        send(&mut view, id, Kind::Move { x: 11., y: 11. }, 1.5);
        view.set_pointer_button_pressed(button, false);
        send(&mut view, id, Kind::Up(button), f32::NAN);
        assert!(!send(&mut view, id + 1, Kind::Click(button), 0.));
        send(&mut view, id, Kind::Click(button), 0.);
        let events = log.take();
        assert!(
            events
                .iter()
                .all(|(_, p, _)| (p.pointer_id, p.pointer_type) == (id, device))
        );
        assert_eq!(
            events
                .iter()
                .map(|(kind, p, count)| (*kind, p.pressure, *count))
                .collect::<Vec<_>>(),
            [
                ("down", 0.75, 0),
                ("move", 1., 0),
                ("up", 0., 0),
                ("click", 0., 1)
            ]
        );
    }
}

#[test]
fn explicit_click_focus_is_programmatic_and_reveals_the_target() {
    use crate::style::{Layout, ScrollDirection};
    let next = NodeRef::new();
    let dest = next.clone();
    let reason = Rc::new(Cell::new(None));
    let got = reason.clone();
    let mut v = mount(
        rsx! {<Host style={{width:Length::px(140.),height:Length::px(60.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
            <Host style={{height:Length::px(50.),width:Length::px(130.)}}
                on_click={move |_:&mut ClickEvent|dest.focus()}/>
            <Host style={{height:Length::px(190.)}}/>
            <Host focusable node_ref={next.clone()} style={{height:Length::px(32.),width:Length::px(130.)}}
                on_focus={move |e:&mut FocusEvent|got.set(Some(e.reason))}/>
        </Host>},
    );
    assert!(down(&mut v));
    v.set_pointer_button_pressed(PointerButton::Left, false);
    v.dispatch_pointer_up_event(PointerButton::Left);
    assert!(v.dispatch_click_event(PointerButton::Left));
    assert_eq!(reason.get(), Some(FocusReason::Programmatic));
    assert!(
        v.node_arena()
            .get(root(&v))
            .unwrap()
            .element
            .get_scroll_offset()
            .1
            > 0.
    );
}

mod text_area_tests;
