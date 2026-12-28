//! What winit measured, in the direction and units the viewport takes.
use rfgui::platform::{Modifiers, PlatformWheelEvent, WheelDeltaMode, WheelPhase};
use winit::event::{MouseScrollDelta, TouchPhase};

pub(crate) fn event(
    delta: MouseScrollDelta,
    phase: TouchPhase,
    position: (f32, f32),
    scale: f64,
    modifiers: Modifiers,
) -> PlatformWheelEvent {
    let (delta_mode, (dx, dy)) = match delta {
        MouseScrollDelta::LineDelta(x, y) => (WheelDeltaMode::Line, (x, y)),
        MouseScrollDelta::PixelDelta(p) => {
            (WheelDeltaMode::Pixel, p.to_logical::<f32>(scale).into())
        }
    };
    PlatformWheelEvent {
        delta_x: -dx,
        delta_y: -dy,
        position,
        modifiers,
        delta_mode,
        phase: match phase {
            TouchPhase::Started => WheelPhase::Began,
            TouchPhase::Moved => WheelPhase::Changed,
            TouchPhase::Ended | TouchPhase::Cancelled => WheelPhase::Ended,
        },
        timestamp: rfgui::time::Instant::now(),
    }
}

#[cfg(test)]
mod tests;
