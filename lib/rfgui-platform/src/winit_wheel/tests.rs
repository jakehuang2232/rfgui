use super::*;
use winit::dpi::PhysicalPosition;

#[test]
fn direction_units_modifiers_and_phase_are_translated() {
    let send = |delta, phase| event(delta, phase, (27., 34.), 2., Modifiers::CTRL);
    let line = send(MouseScrollDelta::LineDelta(1., -2.), TouchPhase::Started);
    assert_eq!(line.position, (27., 34.));
    assert_eq!(line.phase, WheelPhase::Began);
    assert_eq!(line.modifiers, Modifiers::CTRL);
    assert_eq!(line.delta_mode, WheelDeltaMode::Line);
    assert_eq!((line.delta_x, line.delta_y), (-1., 2.));
    let pixel = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., 32.));
    let pixel = send(pixel, TouchPhase::Moved);
    assert_eq!(pixel.delta_mode, WheelDeltaMode::Pixel);
    assert_eq!(pixel.delta_y, -16.);
}
