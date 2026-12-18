use super::{Instant, Point, length, scale, sub};
use std::{collections::VecDeque, time::Duration};

const WINDOW: Duration = Duration::from_millis(80);
const MIN_SPAN: Duration = Duration::from_millis(8);
const MAX_SAMPLES: usize = 32;

/// One history per viewport, reused across single-finger scrolls. Only
/// movements on an unlocked axis advance the last-motion time.
#[derive(Clone, Debug, Default)]
pub(super) struct PanVelocity {
    samples: VecDeque<(Instant, Point)>,
}

impl PanVelocity {
    pub(super) fn begin(&mut self, time: Instant, position: Point) {
        self.samples.clear();
        self.samples.push_back((time, position));
    }

    pub(super) fn record(&mut self, time: Instant, position: Point) {
        // A coalesced batch can have many positions at one timestamp.
        // Keep its endpoint and the original press as the first anchor.
        if self.samples.len() > 1
            && let Some((last, end)) = self.samples.back_mut()
            && time <= *last
        {
            *end = position;
            return;
        }
        while let Some(&(start, _)) = self.samples.front() {
            if self.samples.len() < MAX_SAMPLES && time.saturating_duration_since(start) < WINDOW {
                break;
            }
            self.samples.pop_front();
        }
        self.samples.push_back((time, position));
    }

    pub(super) fn release(&self, time: Instant, mask: Point, slop: f32) -> Option<Point> {
        let &(last, end) = self.samples.back()?;
        if time.checked_duration_since(last)? >= WINDOW {
            return None;
        }
        // Walk back to the last clear reversal. A brief wobble inside
        // touch slop should not discard the rest of a consistent swipe.
        let mut first = last;
        let mut travel = (0., 0.);
        let mut turn = last;
        let mut peak = travel;
        let mut peak_distance = 0.;
        for &(at, position) in self.samples.iter().rev().skip(1) {
            let d = sub(position, end);
            let delta = (d.0 * mask.0, d.1 * mask.1);
            let retreat = sub(peak, delta);
            if peak_distance >= slop
                && retreat.0 * peak.0 + retreat.1 * peak.1 >= slop * peak_distance
            {
                (first, travel) = (turn, peak);
                break;
            }
            let distance = length(delta);
            if distance > peak_distance {
                (turn, peak, peak_distance) = (at, delta, distance);
            }
            (first, travel) = (at, delta);
        }
        let span = last.checked_duration_since(first)?;
        if span < MIN_SPAN {
            return None;
        }
        let velocity = scale(travel, span.as_secs_f32().recip());
        let speed = length(velocity);
        if !speed.is_finite() || speed <= 40. {
            return None;
        }
        Some(scale(velocity, (5000. / speed).min(1.)))
    }
}
