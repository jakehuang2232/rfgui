//! Scrolling with the middle button, as in browsers: a press marks a place,
//! and the content scrolls faster the further the pointer is from it.
use super::*;
use crate::ui::AutoscrollMark;
use crate::view::base_component::AnimationFrameRequest;
use std::time::Duration;

type Point = (f32, f32);

/// How far from the mark, along an axis, nothing scrolls yet.
const DEAD_ZONE: f32 = 15.;
/// After a frame this late, the content goes on instead of jumping.
const LONGEST_STEP: Duration = Duration::from_millis(100);

#[derive(Clone, Debug)]
pub(super) struct Autoscroll {
    mark: Point,
    pointer: Point,
    /// What scrolls on each axis, x first. It stays the same to the end.
    containers: [Option<NodeId>; 2],
    /// The frame that scrolled last, while there is somewhere to scroll to.
    last: Option<Instant>,
    /// The press that started it goes on.
    is_held: bool,
    /// The pointer left the dead zone during that press.
    is_dragged: bool,
}

/// In logical pixels per second. It is slow near the mark, to read along, and
/// passes 2,000 at a distance of 300.
fn speed(distance: f32) -> f32 {
    if distance.abs() <= DEAD_ZONE {
        return 0.;
    }
    distance.signum() * distance.abs().powf(2.2) * 0.008
}

/// A step along one axis, x first.
fn along(axis: usize, step: f32) -> Point {
    if axis == 0 { (step, 0.) } else { (0., step) }
}

impl Autoscroll {
    fn distance(&self) -> [f32; 2] {
        [self.pointer.0 - self.mark.0, self.pointer.1 - self.mark.1]
    }
}

impl Viewport {
    pub(super) fn is_autoscrolling(&self) -> bool {
        self.input_state.gestures.autoscroll.is_some()
    }

    /// The middle button went down on `target` and nobody took the press.
    pub(super) fn start_autoscroll(&mut self, target: NodeId, mark: Point) {
        if !self.gesture_config.autoscroll {
            return;
        }
        let containers = [0, 1].map(|axis| self.scroll_owner(target, along(axis, 1.)));
        if containers == [None; 2] {
            return;
        }
        self.brake_smooth_scroll(target);
        self.input_state.gestures.autoscroll = Some(Autoscroll {
            mark,
            pointer: mark,
            containers,
            last: None,
            is_held: true,
            is_dragged: false,
        });
        self.show_autoscroll_mark(Some(AutoscrollMark {
            position: mark,
            axes: containers.map(|container| container.is_some()),
        }));
    }

    /// Returns whether there was something to end.
    pub(super) fn end_autoscroll(&mut self) -> bool {
        let ended = self.input_state.gestures.autoscroll.take().is_some();
        if ended {
            self.show_autoscroll_mark(None);
        }
        ended
    }

    fn show_autoscroll_mark(&mut self, mark: Option<AutoscrollMark>) {
        let _runtime = self.runtime.enter();
        self.runtime.host_state().autoscroll.set(mark);
        self.request_redraw();
    }

    pub(super) fn move_autoscroll(&mut self, x: f32, y: f32) {
        let Some(scroll) = &mut self.input_state.gestures.autoscroll else {
            return;
        };
        scroll.pointer = (x, y);
        scroll.is_dragged |=
            scroll.is_held && scroll.distance().iter().any(|&d| d.abs() > DEAD_ZONE);
        self.request_redraw();
    }

    /// The middle button was let go. That ends a drag. After a click, the
    /// content scrolls on until the next press.
    pub(super) fn release_autoscroll(&mut self) {
        let Some(scroll) = &mut self.input_state.gestures.autoscroll else {
            return;
        };
        scroll.is_held = false;
        if scroll.is_dragged {
            self.end_autoscroll();
            self.input_state.click_moved = true;
        }
    }

    pub(super) fn autoscroll_frame_request(&self) -> AnimationFrameRequest {
        match &self.input_state.gestures.autoscroll {
            Some(scroll) if scroll.last.is_some() => AnimationFrameRequest::NextFrame,
            _ => AnimationFrameRequest::None,
        }
    }

    pub(super) fn tick_autoscroll(&mut self, now: Instant) {
        let Some(mut scroll) = self.input_state.gestures.autoscroll.take() else {
            return;
        };
        let arena = &self.scene.node_arena;
        let distance = scroll.distance();
        let mut moves = [None; 2];
        for (axis, container) in scroll.containers.iter_mut().enumerate() {
            *container = container.filter(|&key| arena.interactive(key));
            let speed = speed(distance[axis]);
            let (dx, dy) = along(axis, speed.signum());
            moves[axis] = container
                .filter(|&key| {
                    speed != 0.
                        && (arena.get(key)).is_some_and(|node| node.element.can_scroll_by(dx, dy))
                })
                .map(|key| (key, speed));
        }
        let is_over = scroll.containers == [None; 2];
        let last = scroll.last.take();
        // At an edge there is nothing to do until the pointer moves or the
        // content grows, and either one brings a frame.
        if moves != [None; 2] {
            scroll.last = Some(now);
        }
        self.input_state.gestures.autoscroll = Some(scroll);
        if is_over {
            self.end_autoscroll();
            return;
        }
        let Some(last) = last else { return };
        let step = now.saturating_duration_since(last).min(LONGEST_STEP);
        for (axis, container) in moves.into_iter().enumerate() {
            if let Some((key, speed)) = container {
                self.scroll_motion(key, along(axis, speed * step.as_secs_f32()), false);
            }
        }
    }
}

#[cfg(test)]
mod tests;
