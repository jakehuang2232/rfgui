//! The scrollbars of a host that scrolls: where they are, when they show and
//! what the pointer does to them. `Element` and `TextArea` share them.

use super::scrollbar_visibility::{Hold, ScrollbarVisibility};
use super::{
    AnimationFrameRequest, Position, Rect, SCROLLBAR_REVEAL_DISTANCE, ScrollbarLook,
    ScrollbarOverlayWitness, Size, canonical_horizontal_scrollbar_geometry,
    canonical_vertical_scrollbar_geometry, hash_f32,
};
use crate::platform::PointerType;
use crate::time::Instant;
use crate::ui::{
    PointerButton, PointerButtons, PointerDownEvent, PointerMoveEvent, PointerUpEvent,
};
use crate::view::node_arena::NodeKey;
use crate::view::viewport::ViewportControl;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::view::base_component) enum ScrollbarAxis {
    Horizontal,
    Vertical,
}

impl ScrollbarAxis {
    /// In the order of [`Scrollbars::visibility`].
    pub(super) const BOTH: [Self; 2] = [Self::Horizontal, Self::Vertical];

    fn scroll_axis(self) -> crate::transition::ScrollAxis {
        match self {
            Self::Horizontal => crate::transition::ScrollAxis::X,
            Self::Vertical => crate::transition::ScrollAxis::Y,
        }
    }

    /// Of a pair with x first.
    fn of<T>(self, (x, y): (T, T)) -> T {
        match self {
            Self::Horizontal => x,
            Self::Vertical => y,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ScrollbarDrag {
    pub(super) axis: ScrollbarAxis,
    pub(super) grab_offset: f32,
    pub(super) reanchor_on_first_move: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ScrollbarGeometry {
    pub(super) vertical_track: Option<Rect>,
    pub(super) vertical_thumb: Option<Rect>,
    pub(super) horizontal_track: Option<Rect>,
    pub(super) horizontal_thumb: Option<Rect>,
}

impl ScrollbarGeometry {
    fn track_and_thumb(&self, axis: ScrollbarAxis) -> Option<(Rect, Rect)> {
        match axis {
            ScrollbarAxis::Horizontal => self.horizontal_track.zip(self.horizontal_thumb),
            ScrollbarAxis::Vertical => self.vertical_track.zip(self.vertical_thumb),
        }
    }
}

/// What scrollbars are drawn for: content seen through a view.
#[derive(Clone, Copy, Debug)]
pub(in crate::view::base_component) struct ScrollPort {
    /// In the space the scrollbars are wanted in.
    pub(in crate::view::base_component) view: Rect,
    pub(in crate::view::base_component) content: Size,
    pub(in crate::view::base_component) offset: Position,
    /// The largest offset by axis, x first, and 0 for an axis without a
    /// scrollbar.
    pub(in crate::view::base_component) max: (f32, f32),
    pub(in crate::view::base_component) device_scale: f32,
}

impl ScrollPort {
    pub(super) fn has_scrollbar(&self, axis: ScrollbarAxis) -> bool {
        axis.of(self.max) > 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::view::base_component) struct Scrollbars {
    pub(super) drag: Option<ScrollbarDrag>,
    /// The one the pointer is on or near.
    pub(super) pointed: Option<(ScrollbarAxis, Hold)>,
    /// By axis, x first.
    pub(super) visibility: [ScrollbarVisibility; 2],
}

impl Scrollbars {
    pub(in crate::view::base_component) const HIDDEN: Self = Self {
        drag: None,
        pointed: None,
        visibility: [ScrollbarVisibility::HIDDEN; 2],
    };

    /// Whether time changes nothing about them.
    pub(super) fn are_idle(&self) -> bool {
        self.visibility == [ScrollbarVisibility::HIDDEN; 2] && self.drag.is_none()
    }

    /// Whether the pointer holds one up, on it or near it.
    pub(in crate::view::base_component) fn is_pointed_at(&self) -> bool {
        self.pointed.is_some()
    }

    /// Whether the pointer is for one, instead of for what is behind it.
    pub(in crate::view::base_component) fn has_pointer(&self) -> bool {
        self.is_dragged() || self.pointed.is_some_and(|(_, hold)| hold == Hold::On)
    }

    pub(in crate::view::base_component) fn is_dragged(&self) -> bool {
        self.drag.is_some()
    }

    fn note_use(&mut self, axis: ScrollbarAxis) {
        self.visibility[axis as usize].note_use();
    }

    /// Scrolling along an axis brings up its scrollbar.
    pub(in crate::view::base_component) fn note_scroll(
        &mut self,
        from: (f32, f32),
        to: (f32, f32),
    ) {
        for axis in ScrollbarAxis::BOTH {
            if !super::approx_eq(axis.of(from), axis.of(to)) {
                self.note_use(axis);
            }
        }
    }

    fn hold(&self, axis: ScrollbarAxis) -> Hold {
        if self.drag.is_some_and(|drag| drag.axis == axis) {
            return Hold::On;
        }
        self.pointed
            .filter(|&(pointed, _)| pointed == axis)
            .map_or(Hold::None, |(_, hold)| hold)
    }

    pub(super) fn look(&self, axis: ScrollbarAxis) -> ScrollbarLook {
        self.visibility[axis as usize].look()
    }

    /// Returns whether a scrollbar looks different at `now`.
    pub(in crate::view::base_component) fn tick(
        &mut self,
        port: &ScrollPort,
        now: Instant,
    ) -> bool {
        self.pointed = self.pointed.filter(|&(axis, _)| port.has_scrollbar(axis));
        let before = self.visibility;
        self.visibility = ScrollbarAxis::BOTH.map(|axis| {
            if port.has_scrollbar(axis) {
                before[axis as usize].at(now, self.hold(axis))
            } else {
                ScrollbarVisibility::HIDDEN
            }
        });
        std::iter::zip(before, self.visibility).any(|(before, after)| !before.looks_like(&after))
    }

    pub(in crate::view::base_component) fn next_frame(
        &self,
        now: Instant,
    ) -> AnimationFrameRequest {
        ScrollbarAxis::BOTH
            .map(|axis| self.visibility[axis as usize].next_frame(now, self.hold(axis)))
            .into_iter()
            .fold(Default::default(), AnimationFrameRequest::merge)
    }

    pub(super) fn geometry(&self, port: &ScrollPort) -> ScrollbarGeometry {
        let has_x = port.has_scrollbar(ScrollbarAxis::Horizontal);
        let has_y = port.has_scrollbar(ScrollbarAxis::Vertical);
        let vertical = has_y
            .then(|| {
                canonical_vertical_scrollbar_geometry(
                    port.view,
                    port.content.height,
                    port.offset.y,
                    has_x,
                    self.look(ScrollbarAxis::Vertical),
                    port.device_scale,
                )
            })
            .flatten();
        let horizontal = has_x
            .then(|| {
                canonical_horizontal_scrollbar_geometry(
                    port.view,
                    port.content.width,
                    port.offset.x,
                    has_y,
                    self.look(ScrollbarAxis::Horizontal),
                    port.device_scale,
                )
            })
            .flatten();
        ScrollbarGeometry {
            vertical_track: vertical.map(|(track, _)| track),
            vertical_thumb: vertical.map(|(_, thumb)| thumb),
            horizontal_track: horizontal.map(|(track, _)| track),
            horizontal_thumb: horizontal.map(|(_, thumb)| thumb),
        }
    }

    /// What they paint, white with `is_light` and otherwise black.
    pub(in crate::view::base_component) fn overlay(
        &self,
        port: &ScrollPort,
        is_light: bool,
    ) -> ScrollbarOverlayWitness {
        let geometry = self.geometry(port);
        let look =
            |axis, thumb: Option<Rect>| thumb.map_or(ScrollbarLook::HIDDEN, |_| self.look(axis));
        ScrollbarOverlayWitness {
            vertical_track: geometry.vertical_track,
            vertical_thumb: geometry.vertical_thumb,
            horizontal_track: geometry.horizontal_track,
            horizontal_thumb: geometry.horizontal_thumb,
            vertical_look: look(ScrollbarAxis::Vertical, geometry.vertical_thumb),
            horizontal_look: look(ScrollbarAxis::Horizontal, geometry.horizontal_thumb),
            is_light,
            device_scale: port.device_scale,
        }
    }

    /// Hashes all that decides what they paint. `port` is relative to the
    /// host, so that moving the host changes nothing.
    pub(in crate::view::base_component) fn hash_paint<H: Hasher>(
        &self,
        port: &ScrollPort,
        is_light: bool,
        hasher: &mut H,
    ) {
        for axis in ScrollbarAxis::BOTH {
            let look = self.look(axis);
            hash_f32(hasher, look.opacity);
            hash_f32(hasher, look.expansion);
        }
        is_light.hash(hasher);
        let geometry = self.geometry(port);
        for rect in [
            geometry.vertical_track,
            geometry.vertical_thumb,
            geometry.horizontal_track,
            geometry.horizontal_thumb,
        ] {
            rect.is_some().hash(hasher);
            if let Some(rect) = rect {
                hash_f32(hasher, rect.width.max(0.0));
                hash_f32(hasher, rect.height.max(0.0));
                hash_f32(hasher, rect.x.max(0.0));
                hash_f32(hasher, rect.y.max(0.0));
            }
        }
    }

    /// The axis of the scrollbar at a point. One that does not show is not
    /// there: what is behind it gets the pointer.
    pub(in crate::view::base_component) fn at(
        &self,
        port: &ScrollPort,
        x: f32,
        y: f32,
    ) -> Option<ScrollbarAxis> {
        Self::edges(port, x, y)
            .find(|&(axis, distance)| {
                let look = self.look(axis);
                look.opacity > 0.0 && distance <= look.hit_thickness()
            })
            .map(|(axis, _)| axis)
    }

    /// The scrollbar that a mouse at a point brings up, whether or not it
    /// shows already.
    fn near(&self, port: &ScrollPort, x: f32, y: f32) -> Option<(ScrollbarAxis, Hold)> {
        let (axis, distance) = Self::edges(port, x, y)
            .filter(|&(_, distance)| distance <= SCROLLBAR_REVEAL_DISTANCE)
            .min_by(|(_, a), (_, b)| a.total_cmp(b))?;
        let is_on = distance <= self.look(axis).hit_thickness();
        Some((axis, if is_on { Hold::On } else { Hold::Near }))
    }

    /// The axes with a scrollbar, and how far a point inside is from its edge.
    fn edges(port: &ScrollPort, x: f32, y: f32) -> impl Iterator<Item = (ScrollbarAxis, f32)> {
        let Rect { width, height, .. } = port.view;
        let (x, y) = (x - port.view.x, y - port.view.y);
        let is_inside = (0.0..width).contains(&x) && (0.0..height).contains(&y);
        [
            (ScrollbarAxis::Vertical, width - x),
            (ScrollbarAxis::Horizontal, height - y),
        ]
        .into_iter()
        .filter(move |&(axis, _)| is_inside && port.has_scrollbar(axis))
    }

    /// The offset along `axis` that puts the thumb `grab_offset` before `at`.
    fn offset_for_drag(
        &self,
        port: &ScrollPort,
        axis: ScrollbarAxis,
        at: f32,
        grab_offset: f32,
    ) -> Option<f32> {
        let (track, thumb) = self.geometry(port).track_and_thumb(axis)?;
        let track_start = axis.of((track.x, track.y));
        let travel = axis.of((track.width - thumb.width, track.height - thumb.height));
        let max = axis.of(port.max);
        if travel <= 0.0 || max <= 0.0 {
            return None;
        }
        let thumb_start = (at - grab_offset).clamp(track_start, track_start + travel);
        Some(((thumb_start - track_start) / travel).clamp(0.0, 1.0) * max)
    }

    /// Takes a press on a scrollbar of the node `key`, whose stable id is
    /// `id` and which is scrolled to `from`.
    pub(in crate::view::base_component) fn pointer_down(
        &mut self,
        port: &ScrollPort,
        from: (f32, f32),
        event: &PointerDownEvent,
        control: &mut ViewportControl<'_>,
        id: u64,
        key: NodeKey,
    ) -> bool {
        if event.pointer.button != Some(PointerButton::Left) {
            return false;
        }
        let (local_x, local_y) = (event.pointer.local_x, event.pointer.local_y);
        let Some(axis) = self.at(port, local_x, local_y) else {
            return false;
        };
        let Some((_, thumb)) = self.geometry(port).track_and_thumb(axis) else {
            return false;
        };
        let at = axis.of((local_x, local_y));
        let start = axis.of((thumb.x, thumb.y));
        let length = axis.of((thumb.width, thumb.height));
        let is_on_thumb = (start..start + length).contains(&at);
        let grab_offset = if is_on_thumb {
            at - start
        } else {
            // The thumb comes to the pointer, middle first.
            length * 0.5
        };
        if is_on_thumb {
            control.cancel_scroll_track(id, axis.scroll_axis());
        } else if let Some(to) = self.offset_for_drag(port, axis, at, grab_offset) {
            let _ = control.start_scroll_track(id, axis.scroll_axis(), axis.of(from), to);
        }
        self.drag = Some(ScrollbarDrag {
            axis,
            grab_offset,
            reanchor_on_first_move: !is_on_thumb,
        });
        control.set_pointer_capture(key);
        self.note_use(axis);
        true
    }

    /// Where the host has to scroll to while a scrollbar is dragged.
    pub(in crate::view::base_component) fn pointer_move(
        &mut self,
        port: &ScrollPort,
        from: (f32, f32),
        event: &PointerMoveEvent,
        control: &mut ViewportControl<'_>,
        id: u64,
    ) -> Option<(f32, f32)> {
        let (local_x, local_y) = (event.pointer.local_x, event.pointer.local_y);
        let Some(mut drag) = self.drag else {
            // A mouse brings a hidden one up by going to its edge, as it may
            // have no wheel for that axis. A finger scrolls the content, and a
            // pressed button already does something else.
            let is_free = event.pointer.pointer_type != PointerType::Touch
                && event.pointer.buttons == PointerButtons::default();
            let shown = self.at(port, local_x, local_y).map(|axis| (axis, Hold::On));
            let near = || self.near(port, local_x, local_y);
            if self.point_at(shown.or_else(|| is_free.then(near).flatten())) {
                control.request_redraw();
            }
            return None;
        };
        let axis = drag.axis;
        let at = axis.of((local_x, local_y));
        control.cancel_scroll_track(id, axis.scroll_axis());
        if drag.reanchor_on_first_move {
            if let Some((_, thumb)) = self.geometry(port).track_and_thumb(axis) {
                drag.grab_offset = (at - axis.of((thumb.x, thumb.y)))
                    .clamp(0.0, axis.of((thumb.width, thumb.height)));
            }
            drag.reanchor_on_first_move = false;
            self.drag = Some(drag);
        }
        let to = self
            .offset_for_drag(port, axis, at, drag.grab_offset)
            .unwrap_or(axis.of(from));
        if !super::approx_eq(to, axis.of(from)) {
            control.request_redraw();
        }
        Some(match axis {
            ScrollbarAxis::Horizontal => (to, from.1),
            ScrollbarAxis::Vertical => (from.0, to),
        })
    }

    /// Returns whether the release belongs to a scrollbar.
    pub(in crate::view::base_component) fn pointer_up(
        &mut self,
        port: &ScrollPort,
        event: &PointerUpEvent,
        control: &mut ViewportControl<'_>,
        key: NodeKey,
    ) -> bool {
        if event.pointer.button != Some(PointerButton::Left) {
            return false;
        }
        let hit = self.at(port, event.pointer.local_x, event.pointer.local_y);
        if self.end_drag() {
            control.release_pointer_capture(key);
            self.point_at(hit.map(|axis| (axis, Hold::On)));
            return true;
        }
        hit.is_some()
    }

    /// Returns whether one was being dragged.
    pub(in crate::view::base_component) fn end_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.note_use(drag.axis);
        true
    }

    /// The pointer is on or near a scrollbar, which holds it up, or at none.
    /// Returns whether that is news.
    pub(super) fn point_at(&mut self, pointed: Option<(ScrollbarAxis, Hold)>) -> bool {
        let before = std::mem::replace(&mut self.pointed, pointed);
        if before == pointed {
            return false;
        }
        for (axis, _) in before.into_iter().chain(pointed) {
            self.note_use(axis);
        }
        true
    }

    /// The pointer went to something else.
    pub(in crate::view::base_component) fn leave(&mut self) {
        self.point_at(None);
    }
}
