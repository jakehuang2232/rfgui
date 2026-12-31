//! Culls the children of a scroll container again after a scroll of its own.
//!
//! A scroll leaves the children at their scroll-zero positions, and moves only
//! the interest they are culled by. In a long list that changes something for
//! the few children near an edge of the interest, and only those are placed.
//! All others, whatever else they need, would find nothing to do.

use super::*;
use std::ops::Range;

/// A shorter list is placed as a whole, and a hit tries all of it.
pub(super) const LONG_LIST: usize = 32;

/// Whether the children were in order at the last place: each neither starts
/// nor ends before the one ahead of it. A layout may put them in any order;
/// this one only saves looking at all of them. Known only for a long list
/// that scrolls.
#[derive(Clone, Copy, Default)]
pub(super) struct ChildOrder {
    along_x: bool,
    along_y: bool,
}

impl Element {
    /// Looks at the order of the children once they are placed.
    pub(super) fn note_child_order(&mut self, arena: &NodeArena) {
        self.child_order = ChildOrder::default();
        if self.children.len() <= LONG_LIST || self.scroll_direction == ScrollDirection::None {
            return;
        }
        let mut extents = self.children.iter().map(|&child| extent(arena, child));
        let Some(Some(mut last)) = extents.next() else {
            return;
        };
        let (mut along_x, mut along_y) = (true, true);
        for next in extents {
            let Some(next) = next else {
                return;
            };
            along_x &= last.x <= next.x && last.x + last.width <= next.x + next.width;
            along_y &= last.y <= next.y && last.y + last.height <= next.y + next.height;
            if !along_x && !along_y {
                return;
            }
            last = next;
        }
        self.child_order = ChildOrder { along_x, along_y };
    }

    /// Takes in the interest that a scroll of this element, and nothing else,
    /// has moved: places the children it may change something for. False, with
    /// nothing done, if all of them have to place.
    pub(super) fn cull_scrolled_children(
        &mut self,
        placement: LayoutPlacement,
        arena: &mut NodeArena,
    ) -> bool {
        let Some(near) = self.children_near_moved_edges(arena) else {
            return false;
        };
        let mut placements = Vec::new();
        for child in near.iter().map(|&index| self.children[index]) {
            let last = arena
                .get(child)
                .and_then(|node| node.element.last_placement());
            let Some(last) = last else {
                return false;
            };
            placements.push((child, last));
        }

        self.begin_place_scope(placement);
        let child_clip = self.current_child_clip();
        self.last_child_clip = Some(child_clip);
        self.push_hit_test_clip_scope(child_clip);
        let interest = self.child_paint_cull_rect();
        self.last_child_paint_cull_rect = Some(interest);
        self.push_child_clip_scope(interest);
        self.push_children_scroll_scope();
        with_layout_place_profile(|p| p.child_place_calls += placements.len());
        for (child, placement) in placements {
            arena.with_element_taken_classified(child, |child, arena| {
                child.place(placement, arena);
                ((), take_place_change(child))
            });
        }
        self.pop_children_scroll_scope();
        self.pop_child_clip_scope();
        self.pop_hit_test_clip_scope();
        self.end_place_scope();
        self.update_hit_test_children(&near, arena);
        true
    }

    /// The indices of the children for which the interest may have changed
    /// something since the last place, in order; `None` if they are not known.
    fn children_near_moved_edges(&self, arena: &NodeArena) -> Option<Vec<usize>> {
        let places_all_children = self.features.custom_layout.is_some()
            || matches!(
                self.computed_style.layout,
                Layout::Flex { .. } | Layout::Flow { .. }
            );
        if !places_all_children
            || self.children.len() <= LONG_LIST
            || self.has_moved_descendant
            || self.is_transformed()
        {
            return None;
        }
        let last = self.last_child_paint_cull_rect?;
        let now = self.child_paint_cull_rect();
        // How far the interest a child hands on reaches out of the child: the
        // overscan, grown to a whole step if it scrolls too.
        let reach = Self::SHOULD_RENDER_OVERSCAN_PX * 5.0;
        // Another part of the child may show, or what is below it.
        let changes = |index: &usize| {
            extent(arena, self.children[*index]).is_none_or(|child| {
                let child = Rect {
                    x: child.x - reach,
                    y: child.y - reach,
                    width: child.width + reach * 2.0,
                    height: child.height + reach * 2.0,
                };
                match [last, now].map(|interest| child.intersects(interest)) {
                    [false, false] => false,
                    [true, true] => !rect_approx_eq(
                        Some(intersect_rect(child, last)),
                        Some(intersect_rect(child, now)),
                    ),
                    _ => true,
                }
            })
        };
        let within = self.children_between(last, now, reach, arena);
        Some(within.filter(changes).collect())
    }

    /// Where among the children all those within `reach` of `a` or `b` are, as
    /// far as their order tells.
    fn children_between(&self, a: Rect, b: Rect, reach: f32, arena: &NodeArena) -> Range<usize> {
        let mut within = 0..self.children.len();
        let mut narrow = |ends: fn(Rect) -> (f32, f32)| {
            let (a, b) = (ends(a), ends(b));
            let (from, to) = (a.0.min(b.0) - reach, a.1.max(b.1) + reach);
            let ends = |child: &NodeKey| extent(arena, *child).map_or((0.0, 0.0), ends);
            let start = self.children.partition_point(|child| ends(child).1 < from);
            let end = self.children.partition_point(|child| ends(child).0 <= to);
            within = within.start.max(start)..within.end.min(end);
        };
        if self.child_order.along_x {
            narrow(|rect| (rect.x, rect.x + rect.width));
        }
        if self.child_order.along_y {
            narrow(|rect| (rect.y, rect.y + rect.height));
        }
        within
    }

    /// Of a long list, keeps the children a hit can land in: those at the
    /// indices `placed` were just placed, and the others are as they were.
    fn update_hit_test_children(&mut self, placed: &[usize], arena: &NodeArena) {
        let Some(known) = self.features.hit_test_children.as_deref() else {
            return;
        };
        let mut candidates: Vec<u32> = known
            .iter()
            .copied()
            .filter(|&index| placed.binary_search(&(index as usize)).is_err())
            .collect();
        for &index in placed {
            let child = arena.get(self.children[index]);
            if child.is_some_and(|child| is_hit_candidate(child.element.as_ref())) {
                candidates.push(index as u32);
            }
        }
        candidates.sort_unstable();
        set_rare!(
            self.features,
            hit_test_children,
            Some(candidates.into_boxed_slice())
        );
    }

    /// The children a hit test has to try, when the last place narrowed
    /// them down.
    pub(crate) fn hit_test_children(&self) -> Option<Vec<NodeKey>> {
        let candidates = self.features.hit_test_children.as_deref()?;
        let child = |&index: &u32| self.children.get(index as usize).copied();
        Some(candidates.iter().filter_map(child).collect())
    }
}

/// Whether a hit can land in this child, or in one that it does not clip.
pub(super) fn is_hit_candidate(child: &dyn ElementTrait) -> bool {
    let host = child.as_any();
    if let Some(element) = host.downcast_ref::<Element>() {
        element.layout_state.should_render || has_hit_escape(element)
    } else if host.is::<Text>() {
        child.box_model_snapshot().should_render
    } else {
        true
    }
}

/// Whether this child, or something below it, may be hit outside of its
/// parent.
pub(super) fn has_hit_escape(child: &Element) -> bool {
    child.is_absolute_positioned_for_hit_test() || child.has_absolute_descendant_for_hit_test
}

/// All of `child` that decides whether it may show.
fn extent(arena: &NodeArena, child: NodeKey) -> Option<Rect> {
    let node = arena.get(child)?;
    let host = node.element.as_ref();
    if let Some(text) = host.as_any().downcast_ref::<Text>() {
        return Some(text.standalone_paint_bounds());
    }
    if let Some(element) = crate::view::base_component::host_element(host)
        && element.lets_overflow_out()
    {
        return Some(element.unclipped_frame(arena).into());
    }
    let snapshot = host.box_model_snapshot();
    Some(Rect {
        x: snapshot.x,
        y: snapshot.y,
        width: snapshot.width,
        height: snapshot.height,
    })
}
