//! Convert exactly once for both the app and the default viewport action.
use rfgui::{
    app::WheelConfig,
    platform::{PlatformWheelEvent, WheelDeltaMode, WheelPhase},
    view::Viewport,
};
use winit::event::{MouseScrollDelta, TouchPhase};

pub(crate) fn wheel_event(
    view: &Viewport,
    cfg: WheelConfig,
    delta: MouseScrollDelta,
    phase: TouchPhase,
) -> Option<PlatformWheelEvent> {
    let position = view.pointer_position_viewport()?;
    let (dx, dy) = match delta {
        MouseScrollDelta::LineDelta(x, y) => (x * cfg.mouse_line_step, y * cfg.mouse_line_step),
        MouseScrollDelta::PixelDelta(p) => {
            let (x, y) = view.physical_to_logical_point(p.x as f32, p.y as f32);
            let filter = |d: f32| {
                let px = d * cfg.touchpad_pixel_scale;
                if px.abs() < cfg.touchpad_deadzone {
                    0.
                } else {
                    px
                }
            };
            (filter(x), filter(y))
        }
    };
    let phase = match phase {
        TouchPhase::Started => WheelPhase::Began,
        TouchPhase::Moved => WheelPhase::Changed,
        TouchPhase::Ended | TouchPhase::Cancelled => WheelPhase::Ended,
    };
    if !dx.is_finite() || !dy.is_finite() || (dx == 0. && dy == 0. && phase == WheelPhase::Changed)
    {
        return None;
    }
    Some(PlatformWheelEvent {
        delta_x: -dx,
        delta_y: -dy,
        position,
        modifiers: view.modifiers(),
        delta_mode: WheelDeltaMode::Pixel,
        phase,
        timestamp: rfgui::time::Instant::now(),
    })
}

#[cfg(test)]
mod tests;
