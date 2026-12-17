//! Native and Web share coordinate conversion and local device numbering.
//! The Viewport owns every live contact, capture and compatibility decision.
use rfgui::platform::{
    ContactId, ContactPhase, PlatformContact, PlatformPointerButton::Left, PlatformServices,
    PointerType,
};
use rfgui::view::viewport::Viewport;
use winit::event::{DeviceId, Touch, TouchPhase};

#[derive(Default)]
pub(crate) struct TouchDevices(Vec<DeviceId>);

impl TouchDevices {
    pub(crate) fn dispatch(
        &mut self,
        view: &mut Viewport,
        touch: Touch,
        services: PlatformServices<'_>,
    ) {
        let phase = match touch.phase {
            TouchPhase::Started => ContactPhase::Down,
            TouchPhase::Moved => ContactPhase::Move,
            TouchPhase::Ended => ContactPhase::Up,
            TouchPhase::Cancelled => ContactPhase::Cancel,
        };
        let device = match self.0.iter().position(|id| *id == touch.device_id) {
            Some(device) => device,
            None if phase == ContactPhase::Down => {
                self.0.push(touch.device_id);
                self.0.len() - 1
            }
            None => return,
        };
        let position =
            view.physical_to_logical_point(touch.location.x as f32, touch.location.y as f32);
        let pressure = touch
            .force
            .map(|f| f.normalized() as f32)
            .filter(|p| p.is_finite())
            .unwrap_or(0.5);
        view.dispatch_platform_contact(
            PlatformContact {
                id: ContactId {
                    device: device as u64,
                    pointer_type: PointerType::Touch,
                    pointer_id: touch.id,
                },
                phase,
                position,
                pressure,
                button: Left,
                timestamp: rfgui::time::Instant::now(),
            },
            services,
        );
    }
}

#[cfg(test)]
mod tests;
