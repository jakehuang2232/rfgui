//! Direct contacts are viewport-local. Only the primary contact feeds the
//! compatibility stream (click, focus, hover and desktop drag and drop).
use super::*;
use crate::platform::{ContactId, ContactPhase, PlatformContact, PlatformServices};
use crate::ui::{ContactEvent, EventPhase, EventTarget, Rect};

#[derive(Clone, Debug)]
pub(super) struct ActiveContact {
    pub(super) sample: PlatformContact,
    pub(super) origin: Option<NodeId>,
    pub(super) capture: Option<NodeId>,
    scroll_owner: Option<NodeId>,
    pub(super) primary: bool,
    pub(super) compatibility: bool,
}

impl ActiveContact {
    fn target(&self) -> Option<NodeId> {
        self.capture.or(self.origin)
    }
}

impl Viewport {
    pub fn active_contact_count(&self) -> usize {
        self.input_state.contacts.len()
    }

    pub fn contact_capture(&self, id: ContactId) -> Option<NodeId> {
        self.input_state
            .contacts
            .iter()
            .find(|c| c.sample.id == id)?
            .capture
    }

    /// Accept one sample. A true result means the sequence was accepted,
    /// independently of whether a handler consumed the event. Do not send
    /// a second pointer event for the same contact.
    pub fn dispatch_platform_contact(
        &mut self,
        mut sample: PlatformContact,
        services: PlatformServices<'_>,
    ) -> bool {
        use ContactPhase::*;
        if !self.has_host_focus() {
            return false;
        }
        let _batch = self.runtime.begin_batch();
        let index = self
            .input_state
            .contacts
            .iter()
            .position(|c| c.sample.id == sample.id);
        let terminal = matches!(sample.phase, Up | Cancel);
        let valid = sample.position.0.is_finite() && sample.position.1.is_finite();
        if !valid && !terminal {
            return false;
        }
        sample.pressure = if terminal || !sample.pressure.is_finite() {
            0.
        } else {
            sample.pressure.clamp(0., 1.)
        };
        let mut contact = match (sample.phase, index) {
            (Down, None) => {
                let primary = self.input_state.contacts.is_empty();
                if primary
                    && (self.input_state.pointer_owner.is_some()
                        || !self.input_state.pressed_pointer_buttons.is_empty())
                {
                    return false;
                }
                let origin = Self::hit_test_pointer_target(
                    &self.scene.node_arena,
                    &self.scene.popup_stack,
                    &self.scene.ui_root_keys,
                    sample.position.0,
                    sample.position.1,
                )
                .map(|(_, key)| key);
                ActiveContact {
                    sample,
                    origin,
                    capture: None,
                    scroll_owner: None,
                    primary,
                    compatibility: primary,
                }
            }
            (Down, Some(_)) | (_, None) => return false,
            (_, Some(i)) => {
                let mut contact = self.input_state.contacts.swap_remove(i);
                if !valid {
                    sample.position = contact.sample.position;
                    sample.phase = Cancel;
                }
                sample.button = contact.sample.button;
                contact.sample = sample;
                contact
            }
        };
        let suppressed = self.route_contact(&mut contact);
        if sample.phase == Down && suppressed {
            contact.compatibility = false;
        }
        if let Some(press) = self.gesture_contact(&mut contact, suppressed) {
            self.forward_primary_contact(
                PlatformContact {
                    phase: Cancel,
                    pressure: 0.,
                    ..press
                },
                PlatformServices {
                    clipboard: &mut *services.clipboard,
                    cursor: &mut *services.cursor,
                    redraw: services.redraw,
                },
            );
        }
        let compatibility = contact.compatibility;
        if !terminal {
            self.input_state.contacts.push(contact);
        }
        if compatibility {
            self.forward_primary_contact(sample, services);
        }
        true
    }

    // Retain the original hit chain until an ancestor explicitly captures.
    // Moving over another control never gives it the tail of an alien press.
    fn route_contact(&mut self, contact: &mut ActiveContact) -> bool {
        let Some(target) = contact.target() else {
            return false;
        };
        let arena = &self.scene.node_arena;
        if !arena.interactive(target) {
            return false;
        }
        // Most controls use only the compatibility stream. Avoid a second
        // event allocation and dispatch scope when no contact hook is present.
        let ancestors = std::iter::successors(Some(target), |key| arena.input_parent(*key));
        if !ancestors.clone().any(|key| {
            arena
                .get(key)
                .is_some_and(|n| n.interaction.on_contact.is_some())
        }) {
            return false;
        }
        let path: Vec<_> = ancestors.collect();
        let mut meta = {
            let Some(node) = arena.get(target) else {
                return false;
            };
            let bounds = node.element.box_model_snapshot();
            EventMeta::with_target(EventTarget::snapshot(
                target,
                dispatch::event_bounds(arena, target, &bounds),
                Rect::new(0., 0., bounds.width, bounds.height),
            ))
        };
        let sample = contact.sample;
        self.dispatch_scope(|scene, _| {
            let arena = scene.arena();
            let mut event = ContactEvent {
                meta: meta.in_scene(scene),
                sample,
                is_primary: contact.primary,
                local_position: (0., 0.),
            };
            event.meta.set_path(path);
            let mut current = Some(target);
            while let Some(key) = current {
                let Some(node) = arena.get(key) else { break };
                let next = arena.input_parent(key);
                if let Some(handler) = node.interaction.on_contact.as_ref() {
                    let bounds = node.element.box_model_snapshot();
                    let (x, y) = sample.position;
                    event.local_position = dispatch::local_point_for_node(
                        arena,
                        key,
                        node.element.as_ref(),
                        &bounds,
                        x,
                        y,
                    );
                    event.meta.set_phase(if key == target {
                        EventPhase::AtTarget
                    } else {
                        EventPhase::Bubbling
                    });
                    event.meta.set_current_target(EventTarget::snapshot(
                        key,
                        dispatch::event_bounds(arena, key, &bounds),
                        Rect::new(0., 0., bounds.width, bounds.height),
                    ));
                    handler.call(&mut event);
                    if event.meta.propagation_stopped() || !event.meta.bubbles() {
                        break;
                    }
                }
                current = next;
            }
            event.meta.set_phase(EventPhase::None);
        });
        if let Some(key) = meta.pointer_capture_target_id() {
            contact.capture = Some(key);
        }
        let actions = meta.take_viewport_listener_actions();
        if !actions.is_empty() && contact.sample.phase != ContactPhase::Cancel {
            self.apply_viewport_listener_actions(actions);
        }
        meta.default_prevented()
    }

    fn forward_primary_contact(&mut self, sample: PlatformContact, services: PlatformServices<'_>) {
        use PlatformPointerEventKind as Kind;
        let mut send = |v: &mut Self, kind| {
            let event = PlatformPointerEvent {
                kind,
                pointer_id: sample.id.pointer_id,
                pointer_type: sample.id.pointer_type,
                pressure: sample.pressure,
            };
            v.dispatch_app_event(
                &crate::app::AppEvent::Pointer(event),
                PlatformServices {
                    clipboard: &mut *services.clipboard,
                    cursor: &mut *services.cursor,
                    redraw: services.redraw,
                },
            );
            v.dispatch_pointer_at(&event, Some(sample.timestamp));
        };
        let (x, y) = sample.position;
        match sample.phase {
            ContactPhase::Down => {
                self.set_pointer_position_viewport(x, y);
                self.set_pointer_button_pressed(sample.button, true);
                send(self, Kind::Down(sample.button));
            }
            ContactPhase::Move => send(self, Kind::Move { x, y }),
            ContactPhase::Up => {
                self.set_pointer_position_viewport(x, y);
                self.set_pointer_button_pressed(sample.button, false);
                send(self, Kind::Up(sample.button));
                if !self.input_state.click_moved {
                    send(self, Kind::Click(sample.button));
                } else {
                    self.input_state.pending_click = None;
                    self.input_state.last_click = None;
                }
                if sample.id.pointer_type == PointerType::Touch {
                    self.clear_pointer_position_viewport();
                }
            }
            ContactPhase::Cancel => {
                self.set_pointer_position_viewport(x, y);
                send(self, Kind::Cancel);
            }
        }
    }

    pub(super) fn cancel_all_contacts(&mut self) {
        self.cancel_gestures();
        while let Some(mut contact) = self.input_state.contacts.pop() {
            contact.sample.phase = ContactPhase::Cancel;
            contact.sample.timestamp = Instant::now();
            contact.sample.pressure = 0.;
            self.route_contact(&mut contact);
        }
    }

    pub(super) fn retire_invalid_contacts(&mut self) {
        let arena = &self.scene.node_arena;
        let mut cancel_primary = false;
        let state = &self.input_state.gestures;
        let mut retired_gesture = false;
        self.input_state.contacts.retain_mut(|contact| {
            let live = contact
                .target()
                .or(contact.scroll_owner)
                .is_none_or(|key| arena.interactive(key));
            if !live {
                if let Some(host) = state
                    .scroll_host(contact.sample.id)
                    .filter(|&k| arena.interactive(k))
                {
                    // The row was recycled. The default pan still belongs
                    // to its live scroll host. Never retarget raw callbacks.
                    contact.origin = None;
                    contact.capture = None;
                    contact.scroll_owner = Some(host);
                    return true;
                }
                retired_gesture |= state.includes(contact.sample.id);
            }
            cancel_primary |= !live && contact.compatibility;
            live
        });
        if retired_gesture || state.fling.is_some_and(|f| !arena.interactive(f.target)) {
            self.cancel_gestures();
        }
        if cancel_primary {
            self.cancel_pointer_input();
        }
    }
}
