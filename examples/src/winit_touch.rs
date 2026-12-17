//! Winit contact routing shared by native and browser windows.
use rfgui::app::AppEvent;
use rfgui::platform::{
    PlatformPointerButton::Left, PlatformPointerEvent, PlatformPointerEventKind as Kind,
    PlatformServices, PointerType,
};
use rfgui::view::viewport::Viewport;
use winit::event::{DeviceId, Touch, TouchPhase};

/// A viewport has one capture and drag owner. Never promote an already-down
/// secondary finger or allow it to release the current contact.
#[derive(Default)]
pub(crate) struct PrimaryTouch(Option<(DeviceId, u64)>);

impl PrimaryTouch {
    pub(crate) fn active(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn dispatch(
        &mut self,
        view: &mut Viewport,
        touch: Touch,
        services: PlatformServices<'_>,
    ) {
        let owner = (touch.device_id, touch.id);
        if touch.phase == TouchPhase::Started {
            if self.active()
                || !view.has_host_focus()
                || view.pressed_pointer_buttons().next().is_some()
            {
                return;
            }
            self.0 = Some(owner);
        } else if self.0 != Some(owner) {
            return;
        }

        let (x, y) =
            view.physical_to_logical_point(touch.location.x as f32, touch.location.y as f32);
        let pressure = touch
            .force
            .map(|f| f.normalized() as f32)
            .filter(|p| p.is_finite())
            .unwrap_or(0.5)
            .clamp(0., 1.);
        let mut send = |view: &mut Viewport, kind, pressure| {
            let event = PlatformPointerEvent {
                kind,
                pointer_id: touch.id,
                pointer_type: PointerType::Touch,
                pressure,
            };
            view.dispatch_app_event(
                &AppEvent::Pointer(event),
                PlatformServices {
                    clipboard: &mut *services.clipboard,
                    cursor: &mut *services.cursor,
                    redraw: services.redraw,
                },
            );
            view.dispatch_platform_pointer_event(&event);
        };
        match touch.phase {
            TouchPhase::Started => {
                view.set_pointer_position_viewport(x, y);
                view.set_pointer_button_pressed(Left, true);
                send(view, Kind::Down(Left), pressure);
            }
            TouchPhase::Moved => send(view, Kind::Move { x, y }, pressure),
            TouchPhase::Ended => {
                self.0 = None;
                view.set_pointer_position_viewport(x, y);
                view.set_pointer_button_pressed(Left, false);
                send(view, Kind::Up(Left), 0.);
                send(view, Kind::Click(Left), 0.);
                view.clear_pointer_position_viewport();
            }
            TouchPhase::Cancelled => {
                self.0 = None;
                send(view, Kind::Cancel, 0.);
            }
        }
    }
}

#[cfg(test)]
mod tests;
