use super::*;
use crate::platform::PlatformPointerEventKind as Kind;
use crate::style::Length;
use crate::ui::{
    DragEffect, DragEndEvent, PointerDownEvent, PointerMoveEvent, PointerUpEvent, RsxNode, rsx,
};
use crate::view::{Element as Host, TextArea};
use PointerButton::Left;
use std::{cell::Cell, rc::Rc};

fn mount(tree: RsxNode) -> Viewport {
    let mut v = Viewport::new();
    v.set_size(300, 150);
    v.render_rsx(&tree).unwrap();
    v.run_layout_pass();
    v
}

fn send(v: &mut Viewport, id: u64, kind: Kind) -> bool {
    v.dispatch_platform_pointer_event(&PlatformPointerEvent {
        pointer_id: id,
        pointer_type: PointerType::Touch,
        kind,
        pressure: 0.5,
    })
}

fn down(v: &mut Viewport) {
    v.set_pointer_position_viewport(8., 12.);
    v.set_pointer_button_pressed(Left, true);
    assert!(send(v, 1, Kind::Down(Left)));
}

#[test]
fn cancel_ends_text_selection_without_losing_focus() {
    let mut v = mount(
        rsx! {<TextArea content="abcdefghijklmno" style={{width:Length::px(250.),height:Length::px(60.)}}/>},
    );
    down(&mut v);
    let owner = v.focused_node_id().unwrap();
    let selection = |v: &Viewport| {
        v.semantic_tree()
            .nodes()
            .iter()
            .find_map(|n| n.editor.as_ref().map(|e| (e.anchor, e.focus)))
            .unwrap()
    };
    send(&mut v, 1, Kind::Move { x: 48., y: 12. });
    let before = selection(&v);
    assert!(send(&mut v, 1, Kind::Cancel));
    assert_eq!(v.focused_node_id(), Some(owner));
    assert!(v.pointer_capture_node_id().is_none());
    assert!(!v.is_pointer_button_pressed(Left));
    v.dispatch_platform_pointer_event(&PlatformPointerEvent {
        kind: Kind::Move { x: 100., y: 12. },
        pointer_id: 0,
        pointer_type: PointerType::Mouse,
        pressure: 0.,
    });
    assert_eq!(selection(&v), before);
}

#[test]
fn cancel_retires_pending_drag_and_notifies_source_once() {
    let ends = Rc::new(Cell::new(0));
    let sink = ends.clone();
    let mut v = mount(rsx! {
        <Host style={{width:Length::px(120.),height:Length::px(60.)}}
            on_pointer_move={|event:&mut PointerMoveEvent| {
                let id=event.meta.current_target_id();
                event.viewport.start_drag(id,vec![],DragEffect::Move);
            }}
            on_drag_end={move |event:&mut DragEndEvent| {
                if event.effect.is_none() {sink.set(sink.get()+1);}
            }}/>
    });
    down(&mut v);
    send(&mut v, 1, Kind::Move { x: 50., y: 12. });
    assert!(v.is_dragging());
    assert!(send(&mut v, 1, Kind::Cancel));
    assert!(!v.is_dragging());
    assert_eq!(ends.get(), 1);
    assert!(v.drain_platform_requests().pending_drags.is_empty());
    assert!(!send(&mut v, 1, Kind::Cancel));
    assert!(!send(&mut v, 1, Kind::Up(Left)));
    assert!(!send(&mut v, 1, Kind::Click(Left)));
    assert_eq!(ends.get(), 1);
}

#[test]
fn legacy_pointer_cannot_steal_or_release_another_capture() {
    let foreign = Rc::new(Cell::new(0));
    let moved = foreign.clone();
    let up = foreign.clone();
    let mut v = mount(rsx! {
        <Host style={{width:Length::px(100.),height:Length::px(60.)}}
            on_pointer_down={|e:&mut PointerDownEvent|e.meta.request_pointer_capture()}
            on_pointer_move={move |e:&mut PointerMoveEvent|moved.set(e.pointer.pointer_id)}
            on_pointer_up={move |e:&mut PointerUpEvent|up.set(e.pointer.pointer_id)}/>
    });
    down(&mut v);
    let owner = v.pointer_capture_node_id().unwrap();
    assert!(!send(&mut v, 2, Kind::Down(Left)));
    assert!(!send(&mut v, 2, Kind::Move { x: 180., y: 12. }));
    assert!(!send(&mut v, 2, Kind::Up(Left)));
    assert_eq!(foreign.get(), 0);
    assert_eq!(v.pointer_capture_node_id(), Some(owner));
    assert!(send(&mut v, 1, Kind::Cancel));
}

use crate::platform::{ContactId, ContactPhase, HeadlessBackend, PlatformContact};
use crate::ui::ContactEvent;
use ContactPhase::{Cancel, Down, Move, Up};
use std::cell::RefCell;

fn touch(device: u64) -> ContactId {
    ContactId {
        device,
        pointer_id: 7,
        pointer_type: PointerType::Touch,
    }
}

fn sample(id: ContactId, phase: ContactPhase, x: f32) -> PlatformContact {
    PlatformContact {
        id,
        phase,
        button: Left,
        position: (x, 12.),
        pressure: 1.5,
        timestamp: Instant::now(),
    }
}

fn contact(v: &mut Viewport, id: ContactId, phase: ContactPhase, x: f32) -> bool {
    v.dispatch_platform_contact(sample(id, phase, x), HeadlessBackend::default().services())
}

#[test]
fn separate_contacts_capture_independently_and_secondary_never_takes_focus_or_clicks() {
    use crate::style::Layout;
    let events = Rc::new(RefCell::new(Vec::new()));
    let clicks = Rc::new(Cell::new(0));
    let make = || {
        let events = events.clone();
        let clicks = clicks.clone();
        rsx! {
            <Host focusable style={{width:Length::px(90.),height:Length::px(60.)}}
                on_contact={move |e:&mut ContactEvent|{
                    if e.sample.phase==Down {e.meta.request_pointer_capture();}
                    events.borrow_mut().push((e.meta.current_target_id(),e.sample,e.is_primary,e.local_position));
                }}
                on_click={move |_:&mut crate::ui::ClickEvent|clicks.set(clicks.get()+1)}/>
        }
    };
    let mut v = mount(
        rsx! {<Host style={{layout:Layout::flow().row().no_wrap(),width:Length::px(200.),height:Length::px(60.)}}>
            {make()}{make()}
        </Host>},
    );
    let children = v.node_arena().children_of(v.node_arena().roots()[0]);
    let (a, b) = (children[0], children[1]);
    let (first, second) = (touch(1), touch(2));
    let start = sample(first, Down, 10.);
    assert!(v.dispatch_platform_contact(start, HeadlessBackend::default().services()));
    assert!(!contact(&mut v, first, Down, 10.));
    assert!(contact(&mut v, second, Down, 100.));
    assert_eq!(v.contact_capture(first), Some(a));
    assert_eq!(v.contact_capture(second), Some(b));
    assert_eq!(v.focused_node_id(), Some(a));
    assert!(contact(&mut v, second, Move, 15.));
    assert_eq!(v.pointer_position_viewport(), Some((10., 12.)));
    assert!(contact(&mut v, first, Move, 105.));
    assert!(contact(&mut v, first, Cancel, 105.));
    assert_eq!(v.active_contact_count(), 1);
    assert_eq!(v.contact_capture(second), Some(b));
    assert_eq!(v.contact_capture(first), None);
    assert!(!contact(&mut v, first, Up, 105.));
    assert!(contact(&mut v, second, Up, 100.));
    assert_eq!(v.active_contact_count(), 0);
    assert_eq!(clicks.get(), 0);
    let log = events.take();
    assert_eq!(log[0].1.timestamp, start.timestamp);
    assert_eq!(log[0].1.pressure, 1.);
    assert_eq!(log[2].3, (-75., 12.));
    assert_eq!(log[5].1.pressure, 0.);
    let actual: Vec<_> = log
        .iter()
        .map(|(k, s, p, _)| (*k, s.id, s.phase, *p))
        .collect();
    assert_eq!(
        actual,
        [
            (a, first, Down, true),
            (b, second, Down, false),
            (b, second, Move, false),
            (a, first, Move, true),
            (a, first, Cancel, true),
            (b, second, Up, false)
        ]
    );
    assert!(contact(&mut v, first, Down, 10.));
    assert!(contact(&mut v, first, Up, 10.));
    assert_eq!(clicks.get(), 1);
}

#[test]
fn cancellation_is_scoped_and_deactivation_rejects_stale_input() {
    let ended = Rc::new(Cell::new(0));
    let build = || {
        let ended = ended.clone();
        rsx! {<Host style={{width:Length::px(150.),height:Length::px(60.)}}
        on_contact={move |e:&mut ContactEvent|{
            e.meta.request_pointer_capture();
            if e.sample.phase==Cancel {ended.set(ended.get()+1);}
        }}/>}
    };
    let mut a = mount(build());
    let mut b = mount(build());
    for v in [&mut a, &mut b] {
        assert!(contact(v, touch(1), Down, 10.));
        assert!(contact(v, touch(2), Down, 50.));
    }
    a.set_host_focus(false);
    assert_eq!(ended.get(), 2);
    assert_eq!(a.active_contact_count(), 0);
    assert_eq!(b.active_contact_count(), 2);
    assert!(b.contact_capture(touch(2)).is_some());
    assert!(!contact(&mut a, touch(3), Down, 10.));
    a.set_host_focus(true);
    assert!(!contact(&mut a, touch(1), Move, 10.));
    assert!(!contact(&mut a, touch(2), Up, 10.));
    assert!(contact(&mut b, touch(2), Cancel, f32::NAN));
    assert!(b.is_pointer_button_pressed(Left));
    assert!(contact(&mut b, touch(1), Up, 10.));
    assert_eq!(ended.get(), 3);
}

#[test]
fn captured_contact_cannot_follow_replaced_disabled_or_modal_content() {
    for replacement in [
        rsx! {<Host disabled/>},
        rsx! {<Host><Host modal/></Host>},
        rsx! {<TextArea/>},
    ] {
        let mut v = mount(
            rsx! {<Host style={{width:Length::px(130.),height:Length::px(60.)}}
            on_contact={|e:&mut ContactEvent|e.meta.request_pointer_capture()}/>},
        );
        assert!(contact(&mut v, touch(1), Down, 10.));
        assert!(v.contact_capture(touch(1)).is_some());
        v.render_rsx(&replacement).unwrap();
        assert_eq!(v.active_contact_count(), 0);
        assert!(!v.is_pointer_button_pressed(Left));
        assert!(!contact(&mut v, touch(1), Up, 10.));
    }
}

#[test]
fn ancestor_capture_is_local_and_down_can_suppress_compatibility_events() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sink = calls.clone();
    let clicks = Rc::new(Cell::new(0));
    let hit = clicks.clone();
    let mut v = mount(rsx! {
        <Host focusable style={{width:Length::px(150.),height:Length::px(80.)}}
            on_contact={move |e:&mut ContactEvent|{
                sink.borrow_mut().push((e.sample.phase,e.meta.target_id(),e.meta.current_target_id()));
                if e.sample.phase==Down {
                    e.meta.prevent_default();
                    e.meta.request_pointer_capture();
                }
            }}
            on_click={move |_:&mut crate::ui::ClickEvent|hit.set(hit.get()+1)}>
            <Host style={{width:Length::px(100.),height:Length::px(60.)}}/>
        </Host>
    });
    let root = v.node_arena().roots()[0];
    let child = v.node_arena().children_of(root)[0];
    assert!(contact(&mut v, touch(1), Down, 10.));
    assert_eq!(v.contact_capture(touch(1)), Some(root));
    assert!(!v.is_pointer_button_pressed(Left));
    assert!(contact(&mut v, touch(1), Move, 200.));
    assert!(contact(&mut v, touch(1), Up, 10.));
    assert_eq!(
        calls.take(),
        [(Down, child, root), (Move, root, root), (Up, root, root)]
    );
    assert_eq!(clicks.get(), 0);
    assert_eq!(v.focused_node_id(), None);
}

#[test]
fn contact_timestamp_reaches_primary_pointer_handlers() {
    let times = Rc::new(RefCell::new(vec![]));
    let observed = times.clone();
    let mut v = mount(
        rsx! {<Host style={{width:Length::px(100.),height:Length::px(60.)}}
        on_pointer_down={move |event:&mut PointerDownEvent|observed.borrow_mut().push(event.pointer.timestamp)}/>},
    );
    let event = sample(touch(1), Down, 10.);
    assert!(v.dispatch_platform_contact(event, HeadlessBackend::default().services()));
    assert_eq!(times.take(), [event.timestamp]);
    assert!(!contact(&mut v, touch(1), Move, f32::NAN));
    assert!(contact(&mut v, touch(1), Up, f32::NAN));
    assert_eq!(v.active_contact_count(), 0);
    assert!(!v.is_pointer_button_pressed(Left));
}

#[test]
fn compatibility_capture_survives_recycling_a_pressed_leaf() {
    let ups = Rc::new(Cell::new(0));
    let tree = |leaf: bool| {
        let calls = ups.clone();
        let children = if leaf {
            vec![rsx! {<Host style={{width:Length::px(100.),height:Length::px(50.)}}/>}]
        } else {
            vec![]
        };
        rsx! {<Host style={{width:Length::px(120.),height:Length::px(60.)}}
            on_pointer_down={|e:&mut PointerDownEvent|e.meta.request_pointer_capture()}
            on_pointer_up={move |_:&mut PointerUpEvent|calls.set(calls.get()+1)}>
            {children}
        </Host>}
    };
    let mut v = mount(tree(true));
    v.set_use_incremental_commit(true);
    assert!(contact(&mut v, touch(1), Down, 8.));
    let owner = v.pointer_capture_node_id().unwrap();
    assert_eq!(owner, v.node_arena().roots()[0]);
    v.render_rsx(&tree(false)).unwrap();
    v.run_layout_pass();
    assert_eq!(v.pointer_capture_node_id(), Some(owner));
    assert!(contact(&mut v, touch(1), Up, 185.));
    assert_eq!(ups.get(), 1);
}

#[test]
fn cursor_leave_preserves_editor_capture_until_real_cancel() {
    let mut v = mount(
        rsx! {<TextArea content="selection" style={{width:Length::px(220.),height:Length::px(70.)}}/>},
    );
    down(&mut v);
    let owner = v.pointer_capture_node_id().unwrap();
    v.pointer_left_viewport();
    assert_eq!(v.pointer_capture_node_id(), Some(owner));
    assert!(send(&mut v, 1, Kind::Cancel));
    assert!(v.pointer_capture_node_id().is_none());
}

#[test]
fn recycled_leaf_cancels_original_raw_ancestor_but_application_pan_continues() {
    use crate::ui::{GestureEvent, GesturePhase};
    let raw = Rc::new(RefCell::new(Vec::new()));
    let pans = Rc::new(RefCell::new(Vec::new()));
    let tree = |leaf: bool| {
        let raw = raw.clone();
        let pans = pans.clone();
        let children = if leaf {
            vec![rsx! {<Host style={{width:Length::px(100.),height:Length::px(50.)}}/>}]
        } else {
            vec![]
        };
        rsx! {<Host style={{width:Length::px(120.),height:Length::px(60.)}}
            on_contact={move |e:&mut ContactEvent|raw.borrow_mut().push(e.sample.phase)}
            on_gesture={move |e:&mut GestureEvent|{e.meta.prevent_default();pans.borrow_mut().push(e.phase);}}>
            {children}
        </Host>}
    };
    let mut v = mount(tree(true));
    v.set_use_incremental_commit(true);
    assert!(contact(&mut v, touch(1), Down, 8.));
    assert!(contact(&mut v, touch(1), Move, 22.));
    v.render_rsx(&tree(false)).unwrap();
    v.run_layout_pass();
    assert!(contact(&mut v, touch(1), Move, 60.));
    assert!(contact(&mut v, touch(1), Up, 60.));
    assert_eq!(&*raw.borrow(), &[Down, Move, Cancel]);
    assert_eq!(
        &*pans.borrow(),
        &[
            GesturePhase::Started,
            GesturePhase::Changed,
            GesturePhase::Ended
        ]
    );
}

#[test]
fn opening_modal_delivers_leave_and_contact_cancel_before_isolation() {
    let leaves = Rc::new(Cell::new(0));
    let phases = Rc::new(RefCell::new(Vec::new()));
    let page = |open: bool| {
        let count = leaves.clone();
        let got = phases.clone();
        let modal = if open {
            vec![rsx! {<Host modal/>}]
        } else {
            vec![]
        };
        rsx! {<Host style={{width:Length::px(120.),height:Length::px(80.)}}
            on_pointer_leave={move |_:&mut crate::ui::PointerLeaveEvent|count.set(count.get()+1)}
            on_contact={move |e:&mut ContactEvent|got.borrow_mut().push(e.sample.phase)}>
            {modal}
        </Host>}
    };
    let mut v = mount(page(false));
    v.set_use_incremental_commit(true);
    assert!(contact(&mut v, touch(1), Down, 10.));
    assert!(contact(&mut v, touch(1), Move, 12.));
    v.render_rsx(&page(true)).unwrap();
    assert_eq!(&*phases.borrow(), &[Down, Move, Cancel]);
    assert_eq!(leaves.get(), 1);
    assert_eq!(v.pointer_position_viewport(), None);
    assert_eq!(v.active_contact_count(), 0);
}

#[test]
fn modal_opened_on_press_keeps_physical_release_out_of_new_tree() {
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let mut v = mount(rsx! {<Host style={{width:Length::px(180.),height:Length::px(100.)}}/>});
    let send_mouse = |v: &mut Viewport, kind| {
        v.dispatch_platform_pointer_event(&PlatformPointerEvent {
            pointer_id: 0,
            pointer_type: PointerType::Mouse,
            kind,
            pressure: 0.,
        })
    };
    v.set_pointer_position_viewport(15., 15.);
    v.set_pointer_button_pressed(Left, true);
    assert!(send_mouse(&mut v, Kind::Down(Left)));
    v.render_rsx(&rsx!{<Host modal style={{width:Length::px(180.),height:Length::px(100.)}} on_pointer_up={move |_:&mut PointerUpEvent|count.set(count.get()+1)}/>}).unwrap();
    v.run_layout_pass();
    assert!(send_mouse(&mut v, Kind::Up(Left)));
    assert!(!send_mouse(&mut v, Kind::Up(Left)));
    assert_eq!(calls.get(), 0);
}

#[test]
fn lost_contact_recovery_does_not_leave_mouse_locked_out() {
    let mut v = mount(rsx! {<Host style={{width:Length::px(170.),height:Length::px(70.)}}/>});
    assert!(contact(&mut v, touch(1), Down, 10.));
    v.cancel_platform_contacts();
    assert_eq!(v.active_contact_count(), 0);
    assert!(v.dispatch_platform_pointer_event(&PlatformPointerEvent {
        pointer_id: 0,
        pointer_type: PointerType::Mouse,
        kind: Kind::Move { x: 10., y: 12. },
        pressure: 0.,
    }));
}

#[test]
fn viewport_observers_receive_motion_and_release_outside_modal() {
    use crate::ui;
    struct Observers;
    let mut v = mount(rsx! {<Host modal style={{width:Length::px(80.),height:Length::px(60.)}}/>});
    let seen = Rc::new(RefCell::new(Vec::new()));
    v.with_ui_runtime(|| {
        ui::build_scope(|| {
            ui::render_component::<Observers, _>(|| {
                let moves = seen.clone();
                let ups = seen.clone();
                ui::use_viewport_pointer_move(move |e| {
                    moves.borrow_mut().push(("move", e.pointer.viewport_x))
                });
                ui::use_viewport_pointer_up(move |e| {
                    ups.borrow_mut().push(("up", e.pointer.viewport_x))
                });
            })
        })
    });
    v.set_pointer_position_viewport(10., 12.);
    v.set_pointer_button_pressed(Left, true);
    assert!(v.dispatch_pointer_down_event(Left));
    v.set_pointer_position_viewport(180., 12.);
    v.dispatch_pointer_move_event();
    v.set_pointer_button_pressed(Left, false);
    v.dispatch_pointer_up_event(Left);
    assert_eq!(&*seen.borrow(), &[("move", 180.), ("up", 180.)]);
}
