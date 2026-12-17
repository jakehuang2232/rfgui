use super::*;
use rfgui::app::{App, AppContext};
use rfgui::platform::HeadlessBackend;
use rfgui::ui::RsxNode;
use std::{cell::RefCell, rc::Rc};
use winit::dpi::PhysicalPosition;
use winit::event::{Force, TouchPhase::*};

struct Harness {
    touch: PrimaryTouch,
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
        self.touch.dispatch(
            &mut self.view,
            Touch {
                device_id: DeviceId::dummy(),
                phase,
                location: PhysicalPosition::new(x, 12.),
                force: Some(Force::Normalized(0.75)),
                id,
            },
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
    host.send(Moved, 17, 90.);
    host.send(Ended, 17, 90.);
    assert!(host.view.is_pointer_button_pressed(Left));
    host.send(Moved, 43, 14.);
    assert_eq!(host.view.pointer_position_viewport(), Some((7., 6.)));
    host.send(Ended, 43, 14.);
    assert!(!host.touch.active());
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
    assert!(!host.touch.active());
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
    assert!(host.touch.active());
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
