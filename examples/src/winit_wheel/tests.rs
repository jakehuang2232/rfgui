use super::*;
use rfgui::platform::Modifiers;
use winit::dpi::PhysicalPosition;

#[test]
fn coordinates_units_modifiers_and_terminal_phase_are_preserved() {
    let mut view = Viewport::new();
    let cfg = WheelConfig::default();
    let line = MouseScrollDelta::LineDelta(1., -2.);
    assert!(wheel_event(&view, cfg, line, TouchPhase::Moved).is_none());
    view.set_scale_factor(2.);
    view.set_pointer_position_viewport(27., 34.);
    view.set_modifiers(Modifiers::CTRL);
    let event = wheel_event(&view, cfg, line, TouchPhase::Started).unwrap();
    assert_eq!(event.position, (27., 34.));
    assert_eq!(event.phase, WheelPhase::Began);
    assert_eq!(event.modifiers, Modifiers::CTRL);
    assert_eq!(event.delta_y, 2. * cfg.mouse_line_step);
    let pixel = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., 32.));
    assert_eq!(
        wheel_event(&view, cfg, pixel, TouchPhase::Moved)
            .unwrap()
            .delta_y,
        -16. * cfg.touchpad_pixel_scale
    );
    let zero = MouseScrollDelta::LineDelta(0., 0.);
    for phase in [
        TouchPhase::Started,
        TouchPhase::Moved,
        TouchPhase::Ended,
        TouchPhase::Cancelled,
    ] {
        assert!(wheel_event(&view, cfg, zero, phase).is_none());
    }
}
