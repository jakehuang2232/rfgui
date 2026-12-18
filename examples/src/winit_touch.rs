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

fn device_index<D: PartialEq>(
    devices: &mut Vec<D>,
    id: D,
    phase: ContactPhase,
    web: bool,
) -> Option<usize> {
    if web {
        return Some(0);
    }
    if let Some(index) = devices.iter().position(|d| *d == id) {
        return Some(index);
    }
    if phase != ContactPhase::Down {
        return None;
    }
    devices.push(id);
    Some(devices.len() - 1)
}

impl TouchDevices {
    pub(crate) fn dispatch(
        &mut self,
        view: &mut Viewport,
        touch: Touch,
        timestamp: rfgui::time::Instant,
        services: PlatformServices<'_>,
    ) {
        let phase = match touch.phase {
            TouchPhase::Started => ContactPhase::Down,
            TouchPhase::Moved => ContactPhase::Move,
            TouchPhase::Ended => ContactPhase::Up,
            TouchPhase::Cancelled => ContactPhase::Cancel,
        };
        // On Web winit exposes pointerId as both DeviceId and Touch::id.
        // Only the latter identifies a finger, the canvas has one surface.
        let Some(device) = device_index(
            &mut self.0,
            touch.device_id,
            phase,
            cfg!(target_arch = "wasm32"),
        ) else {
            return;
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
                timestamp,
            },
            services,
        );
    }
}

#[cfg(test)]
mod tests;
