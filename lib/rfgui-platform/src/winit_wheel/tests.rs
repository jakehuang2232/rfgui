use super::*;
use rfgui::{
    app::{App, AppContext, AppEvent, WheelConfig},
    platform::Modifiers,
    ui::RsxNode,
};
use std::{cell::Cell, rc::Rc};
use winit::dpi::PhysicalPosition;

struct Observe(Rc<Cell<Option<PlatformWheelEvent>>>);

impl App for Observe {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        RsxNode::fragment(Vec::new())
    }
    fn on_event(&mut self, event: &AppEvent, _: &mut AppContext<'_>) {
        if let AppEvent::Wheel(event) = event {
            self.0.set(Some(*event));
        }
    }
}

#[test]
fn direction_units_modifiers_and_phase_are_translated() {
    let seen = Rc::new(Cell::new(None));
    let mut view = Viewport::new();
    view.set_app(Box::new(Observe(seen.clone())));
    view.set_scale_factor(2.);
    view.set_modifiers(Modifiers::CTRL);
    let mut send = |delta, phase| {
        dispatch(&mut view, delta, phase, (27., 34.));
        seen.take()
    };
    let cfg = WheelConfig::default();
    let line = MouseScrollDelta::LineDelta(1., -2.);
    let event = send(line, TouchPhase::Started).unwrap();
    assert_eq!(event.position, (27., 34.));
    assert_eq!(event.phase, WheelPhase::Began);
    assert_eq!(event.modifiers, Modifiers::CTRL);
    assert_eq!(event.delta_x, -cfg.mouse_line_step);
    assert_eq!(event.delta_y, 2. * cfg.mouse_line_step);
    let pixel = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., 32.));
    let event = send(pixel, TouchPhase::Moved).unwrap();
    assert_eq!(event.delta_y, -16. * cfg.touchpad_pixel_scale);
}
