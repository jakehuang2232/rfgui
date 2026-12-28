//! When a scrollbar shows. As on macOS, scrolling along its axis brings it
//! up, and it fades out once that has stopped for a while. A mouse also brings
//! it up by going near its edge. Pointing at it widens it, for as long as it
//! shows.

use super::{AnimationFrameRequest, ScrollbarLook};
use crate::time::{Duration, Instant};

const HOLD: Duration = Duration::from_millis(500);
const FADE: Duration = Duration::from_millis(250);
const EXPANSION: Duration = Duration::from_millis(125);

/// What the pointer does to a scrollbar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hold {
    None,
    /// Near it, which keeps it up.
    Near,
    /// On it, which also widens it.
    On,
}

/// Of the scrollbar of one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ScrollbarVisibility {
    /// The frame that saw the latest use.
    last_used: Option<Instant>,
    /// Used since the last frame. Events do not sample time themselves.
    is_used: bool,
    /// The first frame that saw the pointer on it.
    expanded: Option<Instant>,
    look: ScrollbarLook,
}

impl ScrollbarVisibility {
    pub(super) const HIDDEN: Self = Self {
        last_used: None,
        is_used: false,
        expanded: None,
        look: ScrollbarLook::HIDDEN,
    };

    pub(super) fn note_use(&mut self) {
        self.is_used = true;
    }

    /// A use counts at once, so that hit tests before the next frame find the
    /// scrollbar.
    pub(super) fn look(&self) -> ScrollbarLook {
        let opacity = if self.is_used { 1.0 } else { self.look.opacity };
        ScrollbarLook {
            opacity,
            ..self.look
        }
    }

    /// Whether the frames that sampled the two drew the same.
    pub(super) fn looks_like(&self, other: &Self) -> bool {
        self.look == other.look
    }

    /// This scrollbar at `now`. A hold keeps it up with no further use.
    pub(super) fn at(mut self, now: Instant, hold: Hold) -> Self {
        if self.is_used || hold != Hold::None {
            self.last_used = Some(now);
            self.is_used = false;
        }
        if hold == Hold::On {
            self.expanded.get_or_insert(now);
        }
        let since = |start: Instant| now.duration_since(start);
        let Some(idle) = self.last_used.map(since).filter(|&idle| idle < HOLD + FADE) else {
            return Self::HIDDEN;
        };
        let part = |time: Duration, of: Duration| (time.as_secs_f32() / of.as_secs_f32()).min(1.0);
        self.look = ScrollbarLook {
            opacity: 1.0 - part(idle.saturating_sub(HOLD), FADE),
            expansion: self
                .expanded
                .map_or(0.0, |start| part(since(start), EXPANSION)),
        };
        self
    }

    /// When [`Self::at`] next gives something else.
    pub(super) fn next_frame(&self, now: Instant, hold: Hold) -> AnimationFrameRequest {
        let is_held = hold != Hold::None;
        let is_expanding = self.expanded.is_some() && self.look.expansion < 1.0;
        if self.is_used || is_expanding {
            return AnimationFrameRequest::NextFrame;
        }
        match self.last_used {
            Some(last) if !is_held && now < last + HOLD => AnimationFrameRequest::At(last + HOLD),
            Some(_) if !is_held => AnimationFrameRequest::NextFrame,
            _ => AnimationFrameRequest::None,
        }
    }
}

#[cfg(test)]
mod tests;
