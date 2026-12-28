//! Contact arbitration and timers live in the viewport, never on a device singleton.
use super::contacts::ActiveContact;
use super::*;
use crate::platform::{
    ContactId, ContactPhase, PlatformContact, PlatformGesture, PlatformGestureEvent,
};
use crate::ui::{Gesture, GestureEvent, GesturePhase};
use crate::view::base_component::AnimationFrameRequest;
use std::time::Duration;

mod velocity;

type Point = (f32, f32);

#[derive(Debug, Clone, Copy)]
pub struct GestureConfig {
    /// Logical pixels of travel before a pan wins.
    pub touch_slop: f32,
    pub long_press: Duration,
    pub double_tap: Duration,
    pub smooth_wheel: bool,
    pub inertia: bool,
    /// Whether a press of the middle button scrolls.
    pub autoscroll: bool,
    /// Exponential damping in inverse seconds.
    pub friction: f32,
    /// Lock strongly directional pans to the dominant axis.
    pub axis_lock: bool,
}

impl Default for GestureConfig {
    fn default() -> Self {
        Self {
            touch_slop: 6.,
            long_press: Duration::from_millis(500),
            double_tap: Duration::from_millis(350),
            smooth_wheel: true,
            inertia: true,
            autoscroll: true,
            friction: 6.,
            axis_lock: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Winner {
    Pending,
    Hold,
    Pan { scroll: Option<NodeId>, mask: Point },
}

#[derive(Debug, Clone, Copy)]
struct Single {
    down: PlatformContact,
    last: PlatformContact,
    target: NodeId,
    handler: Option<NodeId>,
    winner: Winner,
    hold_sent: bool,
    braking: bool,
}

#[derive(Debug, Clone, Copy)]
struct Pair {
    points: [PlatformContact; 2],
    target: NodeId,
    initial: Point,
    started: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Fling {
    pub(super) target: NodeId,
    velocity: Point,
    last: Instant,
}

#[derive(Clone, Debug, Default)]
pub(super) struct GestureState {
    single: Option<Single>,
    velocity: velocity::PanVelocity,
    pair: Option<Pair>,
    tap: Option<(NodeId, PlatformContact)>,
    /// What the system recognized, with the element that gets it.
    pinch: Option<(NodeId, PlatformContact, Gesture)>,
    rotation: Option<(NodeId, PlatformContact, Gesture)>,
    pub(super) fling: Option<Fling>,
    pub(super) autoscroll: Option<super::autoscroll::Autoscroll>,
}

fn sub(a: Point, b: Point) -> Point {
    (a.0 - b.0, a.1 - b.1)
}
fn length(p: Point) -> f32 {
    p.0.hypot(p.1)
}
fn scale(p: Point, a: f32) -> Point {
    (p.0 * a, p.1 * a)
}

impl GestureState {
    pub(super) fn includes(&self, id: crate::platform::ContactId) -> bool {
        self.single.is_some_and(|one| one.down.id == id)
            || self
                .pair
                .is_some_and(|pair| pair.points.iter().any(|p| p.id == id))
    }
    pub(super) fn scroll_host(&self, id: crate::platform::ContactId) -> Option<NodeId> {
        let one = self.single.filter(|s| s.down.id == id)?;
        match one.winner {
            Winner::Pan { scroll, .. } => scroll.or(one.handler),
            _ => None,
        }
    }
}

impl Viewport {
    pub fn gesture_config(&self) -> GestureConfig {
        self.gesture_config
    }

    pub fn set_gesture_config(&mut self, mut config: GestureConfig) {
        if !config.touch_slop.is_finite() || config.touch_slop <= 0. {
            config.touch_slop = GestureConfig::default().touch_slop;
        }
        if !config.friction.is_finite() || config.friction <= 0. {
            config.friction = GestureConfig::default().friction;
        }
        if !config.inertia {
            self.input_state.gestures.fling = None;
        }
        if !config.autoscroll {
            self.end_autoscroll();
        }
        self.gesture_config = config;
    }

    fn gesture_target(&self, start: NodeId, second: Option<NodeId>) -> Option<NodeId> {
        let arena = &self.scene.node_arena;
        std::iter::successors(Some(start), |k| arena.input_parent(*k)).find(|k| {
            arena
                .get(*k)
                .is_some_and(|n| n.interaction.on_gesture.is_some())
                && second.is_none_or(|other| {
                    std::iter::successors(Some(other), |p| arena.input_parent(*p)).any(|p| p == *k)
                })
        })
    }

    fn emit_gesture(
        &mut self,
        target: NodeId,
        sample: PlatformContact,
        gesture: Gesture,
        phase: GesturePhase,
    ) -> bool {
        let arena = &self.scene.node_arena;
        if !arena.interactive(target) {
            return false;
        }
        let Some(node) = arena.get(target) else {
            return false;
        };
        let Some(handler) = node.interaction.on_gesture.clone() else {
            return false;
        };
        let bounds = node.element.box_model_snapshot();
        let mut meta = EventMeta::with_target(crate::ui::EventTarget::snapshot(
            target,
            dispatch::event_bounds(arena, target, &bounds),
            crate::ui::Rect::new(0., 0., bounds.width, bounds.height),
        ));
        drop(node);
        self.dispatch_scope(|scene, _| {
            let mut event = GestureEvent {
                meta: meta.in_scene(scene),
                gesture,
                phase,
                contact: sample.id,
                position: sample.position,
                timestamp: sample.timestamp,
            };
            event.meta.set_path(vec![target]);
            event.meta.set_phase(crate::ui::EventPhase::AtTarget);
            handler.call(&mut event);
        });
        let actions = meta.take_viewport_listener_actions();
        if !actions.is_empty() || crate::ui::has_queued_commands() {
            self.apply_viewport_listener_actions(actions)
        }
        self.request_redraw();
        meta.default_prevented() || (gesture == Gesture::LongPress && meta.handled())
    }

    /// Report a pinch or a rotation that the system recognized, as on a
    /// trackpad. The element under the pointer that has `on_gesture`, or its
    /// closest ancestor that does, gets all of it.
    ///
    /// Returns whether there is one.
    pub fn dispatch_app_gesture(&mut self, event: &PlatformGestureEvent) -> bool {
        self.begin_host_call();
        let handled = {
            let _batch = self.runtime.begin_batch();
            self.system_gesture(event)
        };
        self.flush_platform();
        handled
    }

    fn system_gesture(&mut self, event: &PlatformGestureEvent) -> bool {
        let sample = PlatformContact {
            id: ContactId {
                device: 0,
                pointer_type: PointerType::Mouse,
                pointer_id: 0,
            },
            phase: ContactPhase::Move,
            position: event.position,
            button: PointerButton::Left,
            pressure: 0.,
            timestamp: event.timestamp,
        };
        let starts = event.phase == GesturePhase::Started && self.input_state.contacts.is_empty();
        let started = starts.then(|| {
            let target = self.drag_target_at(event.position.0, event.position.1)?;
            self.gesture_target(target, None)
        });
        let gestures = &mut self.input_state.gestures;
        let (slot, neutral) = match event.gesture {
            PlatformGesture::Pinch(_) => (&mut gestures.pinch, Gesture::Pinch { scale: 1. }),
            PlatformGesture::Rotate(_) => (&mut gestures.rotation, Gesture::Rotate { radians: 0. }),
        };
        let current = match started {
            Some(target) => target.map(|target| (target, sample, neutral)),
            None => slot.take(),
        };
        let Some((target, _, before)) = current else {
            *slot = None;
            return false;
        };
        let gesture = match (before, event.gesture) {
            (Gesture::Pinch { scale }, PlatformGesture::Pinch(change)) => Gesture::Pinch {
                scale: scale * (1. + change).max(0.01),
            },
            (Gesture::Rotate { radians }, PlatformGesture::Rotate(change)) => Gesture::Rotate {
                radians: radians + change,
            },
            _ => before,
        };
        let goes_on = matches!(event.phase, GesturePhase::Started | GesturePhase::Changed);
        *slot = goes_on.then_some((target, sample, gesture));
        self.emit_gesture(target, sample, gesture, event.phase);
        true
    }

    fn update_pair(&mut self, mut pair: Pair, mut sample: PlatformContact) {
        use GesturePhase::*;
        let Some(i) = pair.points.iter().position(|p| p.id == sample.id) else {
            self.input_state.gestures.pair = Some(pair);
            return;
        };
        pair.points[i] = sample;
        let [a, b] = pair.points;
        let v = sub(b.position, a.position);
        let u = pair.initial;
        let terminal = matches!(sample.phase, ContactPhase::Up | ContactPhase::Cancel);
        if !pair.started && length(u) < 0.001 {
            pair.initial = v;
        } else if pair.started || length(sub(v, u)) >= self.gesture_config.touch_slop {
            let phase = match sample.phase {
                ContactPhase::Up => Ended,
                ContactPhase::Cancel => Cancelled,
                _ if !pair.started => Started,
                _ => Changed,
            };
            if pair.started || !terminal {
                pair.started = true;
                sample.position = (
                    a.position.0 * 0.5 + b.position.0 * 0.5,
                    a.position.1 * 0.5 + b.position.1 * 0.5,
                );
                let radians = (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1);
                let scale = length(v) / length(u);
                self.emit_gesture(pair.target, sample, Gesture::Pinch { scale }, phase);
                self.emit_gesture(pair.target, sample, Gesture::Rotate { radians }, phase);
            }
        }
        if !terminal {
            self.input_state.gestures.pair = Some(pair);
        }
    }

    /// Returns the compatibility press that must receive Cancel before the next sample.
    pub(super) fn gesture_contact(
        &mut self,
        c: &mut ActiveContact,
        suppressed: bool,
    ) -> Option<PlatformContact> {
        use ContactPhase::*;
        use GesturePhase::*;
        let s = c.sample;
        let mut braking = s.phase == Down && self.input_state.gestures.fling.take().is_some();
        if s.phase == Down
            && s.id.pointer_type == PointerType::Touch
            && let Some(target) = c.origin
        {
            braking |= self.brake_smooth_scroll(target);
        }
        if braking {
            self.input_state.gestures.tap = None;
        }
        if s.id.pointer_type != PointerType::Touch {
            return None;
        }
        if let Some(pair) = self.input_state.gestures.pair.take() {
            self.update_pair(pair, s);
            return None;
        }
        if s.phase == Down {
            let target = c.origin?;
            if suppressed || c.capture.is_some() || self.input_state.drag_state.is_some() {
                return None;
            }
            if c.primary {
                let handler = self.gesture_target(target, None);
                self.input_state.gestures.single = Some(Single {
                    down: s,
                    last: s,
                    target,
                    handler,
                    winner: Winner::Pending,
                    braking,
                    hold_sent: false,
                });
                // A frame has to come when the press becomes a long one.
                self.request_redraw();
                return None;
            }
            let first = self.input_state.gestures.single?;
            if !matches!(first.winner, Winner::Pending)
                || first.down.id.device != s.id.device
                || self.pointer_capture_node_id().is_some()
            {
                return None;
            }
            let common = self.gesture_target(first.target, Some(target))?;
            let primary = self
                .input_state
                .contacts
                .iter_mut()
                .find(|p| p.sample.id == first.down.id)?;
            primary.compatibility = false;
            self.input_state.gestures.single = None;
            self.input_state.gestures.tap = None;
            self.input_state.gestures.pair = Some(Pair {
                points: [first.last, s],
                target: common,
                initial: sub(s.position, first.last.position),
                started: false,
            });
            return Some(PlatformContact {
                timestamp: s.timestamp,
                ..first.last
            });
        }
        if !c.primary {
            return None;
        }
        let mut one = self.input_state.gestures.single.take()?;
        if one.braking {
            self.input_state.click_moved = true;
        }
        let distance = sub(s.position, one.down.position);
        if matches!(one.winner, Winner::Pending)
            && (self.pointer_capture_node_id().is_some()
                || c.capture.is_some()
                || self.input_state.drag_state.is_some())
        {
            // A text field captures each press, and one that stays in place
            // can still ask for its menu.
            let still = s.phase == Move && length(distance) < self.gesture_config.touch_slop;
            if still && !one.hold_sent && self.input_state.drag_state.is_none() {
                let menu = self.hold_due(&one, s.timestamp)
                    && self.recognize_hold(&mut one, s.timestamp, true);
                one.last = s;
                self.input_state.gestures.single = Some(one);
                if menu {
                    c.compatibility = false;
                    return Some(s);
                }
            }
            return None;
        }
        if s.phase == Cancel {
            self.input_state.gestures.tap = None;
        }
        let mut cancel = None;
        if matches!(one.winner, Winner::Pending) && s.phase != Cancel {
            if length(distance) >= self.gesture_config.touch_slop {
                self.input_state.gestures.tap = None;
                let mask = if !self.gesture_config.axis_lock {
                    (1., 1.)
                } else if distance.0.abs() > 2. * distance.1.abs() {
                    (1., 0.)
                } else if distance.1.abs() > 2. * distance.0.abs() {
                    (0., 1.)
                } else {
                    (1., 1.)
                };
                let delta = (distance.0 * mask.0, distance.1 * mask.1);
                let mut scroll = self.scroll_owner(one.target, delta);
                if let Some(handler) = one.handler {
                    if self.emit_gesture(handler, s, Gesture::Pan { delta }, Started) {
                        scroll = None;
                    }
                } else if scroll.is_none() {
                    self.input_state.click_moved = true;
                    return None;
                }
                one.winner = Winner::Pan { scroll, mask };
                if scroll.is_some() {
                    self.input_state
                        .gestures
                        .velocity
                        .begin(one.down.timestamp, one.down.position);
                }
                one.last = one.down;
                cancel = Some(s);
            } else if self.hold_due(&one, s.timestamp)
                && self.recognize_hold(&mut one, s.timestamp, false)
            {
                cancel = Some(s);
            }
        }
        let terminal = matches!(s.phase, Up | Cancel);
        match one.winner {
            Winner::Pending if s.phase == Up && !one.braking => {
                if let Some(key) = one.handler {
                    let double = self.input_state.gestures.tap.take().is_some_and(|(k, p)| {
                        k == one.target
                            && p.id.device == s.id.device
                            && s.timestamp >= p.timestamp
                            && s.timestamp - p.timestamp <= self.gesture_config.double_tap
                            && length(sub(p.position, s.position))
                                <= self.gesture_config.touch_slop * 2.
                    });
                    if !double {
                        self.input_state.gestures.tap = Some((one.target, s));
                    }
                    if self.emit_gesture(
                        key,
                        s,
                        if double {
                            Gesture::DoubleTap
                        } else {
                            Gesture::Tap
                        },
                        Recognized,
                    ) {
                        self.input_state.click_moved = true;
                    }
                }
            }
            Winner::Pan { scroll, mask } => {
                let travel = sub(s.position, one.last.position);
                let delta = (travel.0 * mask.0, travel.1 * mask.1);
                if s.phase != Cancel && delta != (0., 0.) {
                    if cancel.is_none()
                        && let Some(h) = one.handler
                    {
                        self.emit_gesture(h, s, Gesture::Pan { delta }, Changed);
                    }
                    if let Some(host) = scroll {
                        self.scroll_chain(host, scale(delta, -1.), false);
                        // Up still contributes its final displacement. Its
                        // position and pressure-only moves cannot set speed.
                        if s.phase == Move {
                            self.input_state
                                .gestures
                                .velocity
                                .record(s.timestamp, s.position);
                        }
                    }
                }
                if terminal {
                    if let Some(h) = one.handler {
                        self.emit_gesture(
                            h,
                            s,
                            Gesture::Pan { delta: (0., 0.) },
                            if s.phase == Up { Ended } else { Cancelled },
                        );
                    }
                    if let Some(target) = scroll
                        && s.phase == Up
                        && self.gesture_config.inertia
                        && let Some(velocity) = self.input_state.gestures.velocity.release(
                            s.timestamp,
                            mask,
                            self.gesture_config.touch_slop,
                        )
                    {
                        self.input_state.gestures.fling = Some(Fling {
                            target,
                            velocity,
                            last: s.timestamp,
                        });
                        self.request_redraw();
                    }
                }
            }
            _ => {}
        }
        if !terminal {
            one.last = s;
            self.input_state.gestures.single = Some(one);
        }
        if cancel.is_some() {
            c.compatibility = false;
        }
        cancel
    }

    fn hold_due(&self, one: &Single, now: Instant) -> bool {
        !one.hold_sent
            && !one.braking
            && matches!(one.winner, Winner::Pending)
            && now.saturating_duration_since(one.down.timestamp) >= self.gesture_config.long_press
    }

    /// Returns whether a context menu opened, which ends the press.
    fn recognize_hold(&mut self, one: &mut Single, now: Instant, captured: bool) -> bool {
        one.hold_sent = true;
        let sample = PlatformContact {
            timestamp: now,
            ..one.last
        };
        let taken = !captured
            && one.handler.is_some_and(|handler| {
                self.emit_gesture(
                    handler,
                    sample,
                    Gesture::LongPress,
                    GesturePhase::Recognized,
                )
            });
        let menu = !taken && self.context_menu_touch(one.target, sample);
        if taken || menu {
            one.winner = Winner::Hold;
            self.input_state.click_moved = true;
            self.input_state.gestures.tap = None;
        }
        menu
    }

    pub(super) fn gesture_frame_request(&self) -> AnimationFrameRequest {
        if self.input_state.gestures.fling.is_some() {
            return AnimationFrameRequest::NextFrame;
        }
        if let Some(one) = self.input_state.gestures.single
            && !one.braking
            && !one.hold_sent
            && matches!(one.winner, Winner::Pending)
            && self.input_state.drag_state.is_none()
            && let Some(at) = one
                .down
                .timestamp
                .checked_add(self.gesture_config.long_press)
        {
            return AnimationFrameRequest::At(at);
        }
        AnimationFrameRequest::None
    }

    pub(super) fn tick_gestures(&mut self, now: Instant) {
        self.tick_autoscroll(now);
        if let Some(mut one) = self.input_state.gestures.single
            && self.hold_due(&one, now)
            && self.input_state.drag_state.is_none()
        {
            let captured = self.pointer_capture_node_id().is_some();
            let menu = self.recognize_hold(&mut one, now, captured);
            self.input_state.gestures.single = Some(one);
            let mut contacts = self.input_state.contacts.iter_mut();
            if menu
                && let Some(contact) = contacts.find(|c| c.sample.id == one.down.id)
                && std::mem::take(&mut contact.compatibility)
            {
                self.cancel_primary_contact(PlatformContact {
                    timestamp: now,
                    ..one.last
                });
            }
        }
        if let Some(mut f) = self.input_state.gestures.fling.take() {
            let dt = now.saturating_duration_since(f.last).as_secs_f32();
            if dt == 0. {
                self.input_state.gestures.fling = Some(f);
                return;
            }
            if dt > 0.25 {
                return;
            }
            let k = self.gesture_config.friction;
            let delta = scale(f.velocity, -(-k * dt).exp_m1() / k);
            f.velocity = scale(f.velocity, (-k * dt).exp());
            f.last = now;
            if self.scroll_motion(f.target, delta, false) && length(f.velocity) > 10. {
                self.input_state.gestures.fling = Some(f);
            }
        }
    }

    pub(super) fn cancel_gestures(&mut self) {
        self.end_autoscroll();
        let state = std::mem::take(&mut self.input_state.gestures);
        if let Some(one) = state.single
            && matches!(one.winner, Winner::Pan { .. })
            && let Some(h) = one.handler
        {
            self.emit_gesture(
                h,
                one.last,
                Gesture::Pan { delta: (0., 0.) },
                GesturePhase::Cancelled,
            );
        }
        for (target, sample, gesture) in [state.pinch, state.rotation].into_iter().flatten() {
            self.emit_gesture(target, sample, gesture, GesturePhase::Cancelled);
        }
        if let Some(pair) = state.pair {
            self.update_pair(
                pair,
                PlatformContact {
                    phase: ContactPhase::Cancel,
                    ..pair.points[0]
                },
            );
        }
    }
}

#[cfg(test)]
mod tests;
