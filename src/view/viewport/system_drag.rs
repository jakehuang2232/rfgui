//! A drag that an element started can leave the window. The system then
//! carries it on, so that other apps can take it.
use super::*;
use crate::platform::{PendingDrag, PlatformDrag};
use crate::ui::{DragEffect, DragPayload};
use dispatch::pointer_data_for_sample;
use input::DragCarrier;

/// Whether another app could make use of it.
fn leaves_the_window(item: &DragPayload) -> bool {
    match item {
        DragPayload::Text(_) | DragPayload::Html(_) | DragPayload::Image(_) => true,
        DragPayload::Files(files) => files.iter().any(|file| file.path().is_some()),
        DragPayload::Custom { .. } => false,
    }
}

impl Viewport {
    /// Report what becomes of a drag that the platform took on in
    /// [`Platform::start_drag`](crate::platform::Platform::start_drag).
    ///
    /// Returns what a drop does here, or did, to show it at the cursor. With
    /// `None` no element takes it.
    pub fn dispatch_app_drag(&mut self, drag: PlatformDrag) -> Option<DragEffect> {
        self.begin_host_call();
        let effect = {
            let _batch = self.runtime.begin_batch();
            self.system_drag(drag)
        };
        self.flush_platform();
        effect
    }

    pub(super) fn system_carries_drag(&self) -> bool {
        let drag = self.input_state.drag_state.as_ref();
        drag.is_some_and(|drag| drag.carrier == DragCarrier::System)
    }

    /// The pointer moves a drag to this place. Ask the platform to take it on
    /// each time it leaves the window.
    pub(super) fn offer_drag(&mut self, (x, y): (f32, f32)) {
        let inside =
            (0. ..self.logical_width).contains(&x) && (0. ..self.logical_height).contains(&y);
        let is_mouse = self.input_state.pointer.kind == PointerType::Mouse;
        let Some(drag) = self.input_state.drag_state.as_mut() else {
            return;
        };
        if inside {
            drag.carrier = DragCarrier::Viewport;
            self.pending_platform_requests.pending_drag = None;
        } else if drag.carrier == DragCarrier::Viewport && is_mouse {
            drag.carrier = DragCarrier::Refused;
            let payload = drag.data.items();
            if payload.iter().any(leaves_the_window) {
                self.pending_platform_requests.pending_drag = Some(PendingDrag {
                    source_id: drag.source_id,
                    payload,
                    effect_allowed: drag.data.effect_allowed(),
                });
            }
        }
    }

    pub(super) fn system_takes_drag(&mut self) {
        self.leave_drag_target();
        if let Some(drag) = self.input_state.drag_state.as_mut() {
            drag.carrier = DragCarrier::System;
        }
    }

    fn leave_drag_target(&mut self) {
        let drag = self.input_state.drag_state.as_mut();
        if let Some(target) = drag.and_then(|drag| {
            drag.last_drop_effect = None;
            drag.last_over_target.take()
        }) {
            self.dispatch_drag_leave_event(target);
            self.request_redraw();
        }
    }

    pub(super) fn system_drag(&mut self, event: PlatformDrag) -> Option<DragEffect> {
        if !self.system_carries_drag() {
            return None;
        }
        match event {
            PlatformDrag::Over { position } => self.system_drag_over(position),
            PlatformDrag::Leave => {
                self.leave_drag_target();
                None
            }
            PlatformDrag::Drop { position } => {
                let effect = self.system_drag_over(position);
                let drag = self.input_state.drag_state.as_mut()?;
                if let Some(effect) = effect
                    && let Some(target) = drag.last_over_target.take()
                {
                    let data = drag.data.clone();
                    let pointer = self.drag_pointer(position);
                    self.dispatch_drop_event(target, pointer, data, effect);
                }
                self.leave_drag_target();
                effect
            }
            PlatformDrag::Returned => {
                let pointer = self.input_state.pointer;
                self.input_state.pointer_owner = Some((pointer.kind, pointer.id));
                self.set_pointer_button_pressed(PointerButton::Left, true);
                let drag = self.input_state.drag_state.as_mut()?;
                drag.carrier = DragCarrier::Viewport;
                None
            }
            PlatformDrag::Ended { effect } => {
                self.leave_drag_target();
                let drag = self.input_state.drag_state.take()?;
                if self.scene.node_arena.interactive(drag.source_id) {
                    let pointer = self.drag_pointer(Default::default());
                    self.dispatch_drag_end_event(drag.source_id, pointer, effect);
                }
                self.request_redraw();
                None
            }
        }
    }

    fn system_drag_over(&mut self, position: (f32, f32)) -> Option<DragEffect> {
        let target = self.drag_target_at(position.0, position.1);
        let drag = self.input_state.drag_state.as_mut()?;
        let previous = std::mem::replace(&mut drag.last_over_target, target);
        let data = drag.data.clone();
        let pointer = self.drag_pointer(position);
        let effect = self
            .drag_over(previous, target, pointer, data)
            .filter(|effect| *effect != DragEffect::None);
        self.request_redraw();
        effect
    }

    fn drag_pointer(&self, position: (f32, f32)) -> PointerEventData {
        pointer_data_for_sample(
            Default::default(),
            position,
            self.current_key_modifiers(),
            UiPointerButtons::default(),
        )
    }
}

#[cfg(test)]
mod tests;
