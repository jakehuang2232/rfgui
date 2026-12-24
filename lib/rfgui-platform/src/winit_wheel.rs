//! What winit measured, in the direction and units the viewport takes.
use rfgui::{
    platform::{PlatformWheelEvent, WheelDeltaMode, WheelPhase},
    view::Viewport,
};
use winit::event::{MouseScrollDelta, TouchPhase};

pub(crate) fn dispatch(
    view: &mut Viewport,
    delta: MouseScrollDelta,
    phase: TouchPhase,
    position: (f32, f32),
) {
    let (delta_mode, (dx, dy)) = match delta {
        MouseScrollDelta::LineDelta(x, y) => (WheelDeltaMode::Line, (x, y)),
        MouseScrollDelta::PixelDelta(p) => (
            WheelDeltaMode::Pixel,
            view.physical_to_logical_point(p.x as f32, p.y as f32),
        ),
    };
    view.dispatch_app_wheel(&PlatformWheelEvent {
        delta_x: -dx,
        delta_y: -dy,
        position,
        modifiers: view.modifiers(),
        delta_mode,
        phase: match phase {
            TouchPhase::Started => WheelPhase::Began,
            TouchPhase::Moved => WheelPhase::Changed,
            TouchPhase::Ended | TouchPhase::Cancelled => WheelPhase::Ended,
        },
        timestamp: rfgui::time::Instant::now(),
    });
}

#[cfg(test)]
mod tests;
