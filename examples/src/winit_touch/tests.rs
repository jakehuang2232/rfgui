use super::*;
use rfgui::app::{App, AppContext, AppEvent};
use rfgui::platform::HeadlessBackend;
use rfgui::platform::{PlatformPointerEvent, PlatformPointerEventKind as Kind};
use rfgui::time::{Duration, Instant};
use rfgui::ui::RsxNode;
use std::{cell::RefCell, rc::Rc};
use winit::dpi::PhysicalPosition;
use winit::event::{Force, TouchPhase::*};

struct Harness {
    touch: TouchDevices,
    view: Viewport,
    backend: HeadlessBackend,
}

impl Harness {
    fn new() -> Self {
        Self {
            touch: Default::default(),
            view: Viewport::new(),
            backend: HeadlessBackend::default(),
        }
    }
    fn send(&mut self, phase: TouchPhase, id: u64, x: f64) {
        self.send_at(phase, id, x, Instant::now());
    }
    fn send_at(&mut self, phase: TouchPhase, id: u64, x: f64, timestamp: Instant) {
        self.touch.dispatch(
            &mut self.view,
            Touch {
                device_id: DeviceId::dummy(),
                phase,
                location: PhysicalPosition::new(x, 12.),
                force: Some(Force::Normalized(0.75)),
                id,
            },
            timestamp,
            self.backend.services(),
        );
    }
}

struct Observe(Rc<RefCell<Vec<PlatformPointerEvent>>>);
impl App for Observe {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        RsxNode::fragment(Vec::new())
    }
    fn on_event(&mut self, event: &AppEvent, _: &mut AppContext<'_>) {
        if let AppEvent::Pointer(pointer) = event {
            self.0.borrow_mut().push(*pointer);
        }
    }
}

#[test]
fn first_contact_owns_the_entire_sequence_in_logical_coordinates() {
    let mut host = Harness::new();
    host.view.set_scale_factor(2.);
    let log = Rc::new(RefCell::new(Vec::new()));
    host.view.set_app(Box::new(Observe(log.clone())));
    host.send(Started, 43, 10.);
    assert_eq!(host.view.pointer_position_viewport(), Some((5., 6.)));
    host.send(Started, 17, 90.);
    assert_eq!(host.view.active_contact_count(), 2);
    host.send(Moved, 17, 90.);
    host.send(Ended, 17, 90.);
    assert!(host.view.is_pointer_button_pressed(Left));
    host.send(Moved, 43, 14.);
    assert_eq!(host.view.pointer_position_viewport(), Some((7., 6.)));
    host.send(Ended, 43, 14.);
    assert_eq!(host.view.active_contact_count(), 0);
    assert!(!host.view.is_pointer_button_pressed(Left));
    assert_eq!(host.view.pointer_position_viewport(), None);
    let log = log.borrow();
    assert!(
        log.iter()
            .all(|ev| ev.pointer_type == PointerType::Touch && ev.pointer_id == 43)
    );
    assert_eq!(
        log.iter()
            .map(|ev| (ev.kind, ev.pressure))
            .collect::<Vec<_>>(),
        [
            (Kind::Down(Left), 0.75),
            (Kind::Move { x: 7., y: 6. }, 0.75),
            (Kind::Up(Left), 0.),
            (Kind::Click(Left), 0.),
        ]
    );
}

#[test]
fn cancellation_clears_capture_without_click_or_keyboard_reset() {
    let mut host = Harness::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    host.view.set_app(Box::new(Observe(log.clone())));
    host.view.set_key_pressed("a", true);
    host.view.set_pointer_button_pressed(Left, true);
    host.send(Started, 1, 10.);
    assert_eq!(host.view.active_contact_count(), 0);
    host.view.set_pointer_button_pressed(Left, false);
    use rfgui::{ui::rsx, view::Element};
    host.view
        .render_rsx(&rsx! {<Element focusable auto_focus />})
        .unwrap();
    let owner = host.view.focused_node_id().unwrap();
    host.send(Started, 2, 10.);
    host.view.set_pointer_capture_node_id(Some(owner));
    assert_eq!(host.view.pointer_capture_node_id(), Some(owner));
    host.send(Cancelled, 1, 10.);
    assert_eq!(host.view.active_contact_count(), 1);
    host.send(Cancelled, 2, 10.);
    host.send(Ended, 2, 10.);
    assert_eq!(host.view.pointer_capture_node_id(), None);
    assert_eq!(host.view.pointer_position_viewport(), None);
    assert!(!host.view.is_pointer_button_pressed(Left));
    assert_eq!(host.view.pressed_keys().collect::<Vec<_>>(), ["a"]);
    assert_eq!(
        log.borrow().iter().map(|ev| ev.kind).collect::<Vec<_>>(),
        [Kind::Down(Left), Kind::Cancel]
    );
}

#[test]
fn secondary_is_not_promoted_when_the_primary_finishes_first() {
    let mut host = Harness::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    host.view.set_app(Box::new(Observe(log.clone())));
    host.send(Started, 1, 10.);
    host.send(Started, 2, 30.);
    host.send(Ended, 1, 10.);
    assert_eq!(host.view.active_contact_count(), 1);
    assert_eq!(host.view.pointer_position_viewport(), None);
    host.send(Moved, 2, 40.);
    host.send(Started, 3, 20.);
    host.send(Ended, 3, 20.);
    host.send(Ended, 2, 40.);
    assert_eq!(host.view.active_contact_count(), 0);
    assert!(log.take().iter().all(|p| p.pointer_id == 1));
    host.send(Started, 4, 20.);
    assert_eq!(log.borrow()[0].pointer_id, 4);
}

#[test]
fn both_touches_reach_the_same_host_with_logical_positions_and_separate_capture() {
    use ContactPhase::*;
    use rfgui::style::Length;
    use rfgui::ui::{ContactEvent, rsx};
    use rfgui::view::Element;
    let mut host = Harness::new();
    host.view.set_size(300, 120);
    host.view.set_scale_factor(2.);
    assert_eq!(host.view.logical_size(), (150., 60.));
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    host.view.render_rsx(&rsx!{
        <Element style={{width:Length::px(100.),height:Length::px(40.)}}
            on_contact={move |e:&mut ContactEvent|{
                if e.sample.phase==Down {e.meta.request_pointer_capture();}
                sink.borrow_mut().push((e.sample.id.pointer_id,e.is_primary,e.sample.phase,e.sample.position));
            }}/>
    }).unwrap();
    host.view.layout_for_test();
    host.send(Started, 11, 10.);
    host.send(Started, 22, 90.);
    host.send(Moved, 22, 260.);
    host.send(Cancelled, 11, 10.);
    host.send(Ended, 22, 260.);
    assert_eq!(
        log.take(),
        [
            (11, true, Down, (5., 6.)),
            (22, false, Down, (45., 6.)),
            (22, false, Move, (130., 6.)),
            (11, true, Cancel, (5., 6.)),
            (22, false, Up, (130., 6.)),
        ]
    );
    assert_eq!(host.view.active_contact_count(), 0);
}

#[test]
fn host_batch_timestamps_reach_contacts_unchanged() {
    use rfgui::{
        style::Length,
        ui::{ContactEvent, rsx},
        view::Element,
    };
    let mut host = Harness::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    host.view.set_size(100, 100);
    host.view
        .render_rsx(&rsx! {
            <Element style={{width:Length::px(100.),height:Length::px(100.)}}
                on_contact={move |e:&mut ContactEvent|sink.borrow_mut().push(e.sample.timestamp)}/>
        })
        .unwrap();
    host.view.layout_for_test();
    let start = Instant::now();
    let batch = start + Duration::from_millis(32);
    let end = batch + Duration::from_millis(3);
    host.send_at(Started, 7, 10., start);
    host.send_at(Moved, 7, 25., batch);
    host.send_at(Moved, 7, 42., batch);
    host.send_at(Ended, 7, 42., end);
    assert_eq!(log.take(), [start, batch, batch, end]);
}

#[test]
fn web_pointer_device_ids_share_one_surface_without_growing_the_native_table() {
    // DeviceId is opaque on desktop. Model the distinct web pointerId values.
    let mut devices = Vec::new();
    for id in [7_u64, 12, 98] {
        for phase in [ContactPhase::Down, ContactPhase::Move, ContactPhase::Up] {
            assert_eq!(device_index(&mut devices, id, phase, true), Some(0));
        }
    }
    assert!(devices.is_empty());
    assert_eq!(
        device_index(&mut devices, 7, ContactPhase::Down, false),
        Some(0)
    );
    assert_eq!(
        device_index(&mut devices, 12, ContactPhase::Down, false),
        Some(1)
    );
}
