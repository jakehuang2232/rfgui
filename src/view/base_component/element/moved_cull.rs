//! Culls what a transform moves.
//!
//! Without a transform a child is inside of its parent, or the parent clips
//! it, so the parent's box bounds what can show of it. A transform moves the
//! child out of ancestors that do not clip, so it is culled by the scroll
//! containers around it alone, and an ancestor that is culled itself is still
//! rendered while such a descendant may show.

use super::*;

const FAR: f32 = 1e9;
pub(super) const EVERYWHERE: Rect = Rect {
    x: -FAR,
    y: -FAR,
    width: 2.0 * FAR,
    height: 2.0 * FAR,
};

impl Element {
    pub(super) fn current_child_cull(&self) -> Option<ChildCull> {
        PLACEMENT_RUNTIME.with(|runtime| runtime.borrow().child_clip_stack.last().copied())
    }

    /// What this element's children are culled by: `rect` without a
    /// transform.
    pub(super) fn child_cull(&self, rect: Rect) -> ChildCull {
        let around = self.current_child_cull();
        ChildCull {
            rect,
            moved: self.child_moved_cull(current_moved_cull()),
            is_in_transform: self.is_transformed() || around.is_some_and(|c| c.is_in_transform),
        }
    }

    /// What transformed descendants are culled by, in the children's layout
    /// space, given that of this element.
    pub(super) fn child_moved_cull(&self, inherited: Option<Rect>) -> Option<Rect> {
        let around = (!self.is_transformed() && !self.has_clip_of_its_own())
            .then_some(inherited)
            .flatten()
            .map(|rect| self.inherited_cull_in_children_space(rect));
        let (max_x, max_y) = self.max_scroll();
        let scrolls = self.scroll_direction != ScrollDirection::None
            && !self.shows_overflow()
            && (max_x > 0.0 || max_y > 0.0);
        let own = scrolls.then(|| self.own_child_paint_cull_rect());
        match (around, own) {
            (Some(around), Some(own)) => Some(intersect_rect(around, own)),
            (around, own) => around.or(own),
        }
    }

    /// Whether this element's clip replaces those around it.
    fn has_clip_of_its_own(&self) -> bool {
        self.computed_style.position.mode() == PositionMode::Absolute
            && self.computed_style.position.clip_mode() != ClipMode::Parent
    }

    /// Whether some of `frame` may show.
    pub(super) fn frame_may_show(&self, frame: LayoutFrame, cull: ChildCull) -> bool {
        if frame.width <= 0.0 || frame.height <= 0.0 {
            return false;
        }
        let bounds = self.transformed_frame_bounding_rect(frame);
        if self.has_clip_of_its_own() {
            return (cull.is_in_transform
                && self.computed_style.position.clip_mode() == ClipMode::Viewport)
                || self
                    .absolute_clip_rect
                    .is_none_or(|clip| bounds.intersects(clip));
        }
        if self.is_transformed() {
            return cull.moved.is_none_or(|clip| bounds.intersects(clip));
        }
        bounds.intersects(self.absolute_clip_rect.unwrap_or(cull.rect))
    }

    pub(super) fn current_frame(&self) -> LayoutFrame {
        LayoutFrame {
            x: self.layout_state.layout_position.x,
            y: self.layout_state.layout_position.y,
            width: self.layout_state.layout_size.width,
            height: self.layout_state.layout_size.height,
        }
    }

    /// What culls the transformed descendants with the content extent as it
    /// is now.
    pub(super) fn current_child_moved_cull(&self) -> Option<Rect> {
        self.child_moved_cull(current_moved_cull())
    }

    /// Looks for transformed descendants once the children are placed, and
    /// keeps this element rendered if one may show.
    pub(super) fn sync_moved_descendants(&mut self, arena: &NodeArena) {
        let inherited = current_moved_cull();
        let below = self.child_moved_cull(inherited);
        let (mut has_moved, mut shows_moved) = (false, false);
        for &child in &self.children {
            let Some(node) = arena.get(child) else {
                continue;
            };
            let host = node.element.as_ref();
            let element = crate::view::base_component::host_element(host);
            if host.has_retained_transform_surface() {
                has_moved = true;
                shows_moved |= element.map_or_else(
                    || moved_host_may_show(host, below),
                    |element| element.layout_state.should_render,
                );
            } else if let Some(element) = element {
                has_moved |= element.has_moved_descendant;
                shows_moved |= element.shows_moved_descendant;
            }
        }
        self.has_moved_descendant = has_moved;
        self.shows_moved_descendant = shows_moved;
        self.layout_state.should_render |= shows_moved;
        self.moved_cull =
            (has_moved || self.is_transformed()).then(|| Box::new([inherited, below]));
    }

    /// Whether something below this element has a transform.
    pub(crate) fn has_moved_descendant(&self) -> bool {
        self.has_moved_descendant
    }

    /// Whether what culls this element and its descendants with a transform
    /// is what it was at the last place.
    pub(super) fn moved_cull_matches(&self) -> bool {
        if !self.has_moved_descendant && !self.is_transformed() {
            return true;
        }
        let inherited = current_moved_cull();
        self.moved_cull.as_deref().is_some_and(|&[last, below]| {
            rect_approx_eq(last, inherited)
                && (self.children.is_empty()
                    || rect_approx_eq(below, self.child_moved_cull(inherited)))
        })
    }

    /// Whether moving this element and all below it by `(dx, dy)` culls the
    /// same of them.
    pub(crate) fn culls_the_same_moved_by(&self, dx: f32, dy: f32, arena: &NodeArena) -> bool {
        let Some(&[last, _]) = self.moved_cull.as_deref() else {
            return true;
        };
        // As if what culls them moved the other way.
        let inherited = current_moved_cull().map(|rect| Rect {
            x: rect.x - dx,
            y: rect.y - dy,
            ..rect
        });
        if rect_approx_eq(last, inherited) {
            return true;
        }
        if self.shows_moved_under(inherited, arena) != Some(self.shows_moved_descendant) {
            return false;
        }
        let may_show = |cull: ChildCull| {
            let cull = ChildCull {
                moved: inherited,
                ..cull
            };
            self.shows_moved_descendant || self.may_show_unclipped(cull, arena)
        };
        !self.is_transformed()
            || self
                .current_child_cull()
                .is_some_and(|cull| may_show(cull) == self.layout_state.should_render)
    }

    /// Whether a transformed descendant may show with `inherited` culling
    /// them; `None` if one of them would have to place for it.
    pub(super) fn shows_moved_under(
        &self,
        inherited: Option<Rect>,
        arena: &NodeArena,
    ) -> Option<bool> {
        if !self.has_moved_descendant {
            return Some(false);
        }
        let below = self.child_moved_cull(inherited);
        let mut shows_moved = false;
        for &child in &self.children {
            let Some(node) = arena.get(child) else {
                continue;
            };
            let host = node.element.as_ref();
            let is_moved = host.has_retained_transform_surface();
            shows_moved |= match crate::view::base_component::host_element(host) {
                Some(element) if is_moved => {
                    let cull = ChildCull {
                        rect: element.current_frame().into(),
                        moved: below,
                        is_in_transform: false,
                    };
                    let shows =
                        element.shows_moved_descendant || element.may_show_unclipped(cull, arena);
                    let is_rendered = element.layout_state.should_render;
                    if shows != is_rendered && !element.has_clip_of_its_own() {
                        return None;
                    }
                    is_rendered
                }
                Some(element) => {
                    let shows = element.shows_moved_under(below, arena)?;
                    if shows != element.shows_moved_descendant {
                        return None;
                    }
                    shows
                }
                None => is_moved && moved_host_may_show(host, below),
            };
        }
        Some(shows_moved)
    }
}

/// Runs `place`, which places a child of `parent`, with what culls and clips
/// it if `parent` is a span. The root of the formatting context places what is
/// in its spans, but one with a transform hands on its own box, as any element
/// does. The clips around it cut it once it is drawn, and a span has none.
pub(super) fn in_scope_of_span<R>(
    arena: &mut NodeArena,
    parent: Option<NodeKey>,
    place: impl FnOnce(&mut NodeArena) -> R,
) -> R {
    let Some(cull) = transformed_span_cull(arena, parent) else {
        return place(arena);
    };
    PLACEMENT_RUNTIME.with(|runtime| {
        let mut runtime = runtime.borrow_mut();
        runtime.child_clip_stack.push(cull);
        let around = runtime.clip_stack.last().copied();
        runtime.clip_stack.push(ChildClip {
            rect: around.map_or(EVERYWHERE, |clip| clip.rect),
            in_transform: EVERYWHERE,
        });
    });
    let placed = place(arena);
    PLACEMENT_RUNTIME.with(|runtime| {
        let mut runtime = runtime.borrow_mut();
        runtime.clip_stack.pop();
        runtime.child_clip_stack.pop();
    });
    placed
}

/// What the closest span with a transform culls its children by, from
/// `parent` up to the root of the formatting context.
fn transformed_span_cull(arena: &NodeArena, parent: Option<NodeKey>) -> Option<ChildCull> {
    let mut around = parent;
    while let Some(key) = around {
        let node = arena.get(key)?;
        let span = crate::view::base_component::host_element(node.element.as_ref())?;
        if !span.is_inline_ifc_owned() {
            return None;
        }
        if span.is_transformed() {
            return Some(span.child_cull(span.own_child_paint_cull_rect()));
        }
        around = arena.parent_of(key);
    }
    None
}

/// What culls the element being placed if it has a transform: the scroll
/// containers around it, or at least the viewport; `None` where that is not
/// known.
pub(super) fn current_moved_cull() -> Option<Rect> {
    PLACEMENT_RUNTIME.with(|runtime| {
        let runtime = runtime.borrow();
        if let Some(cull) = runtime.child_clip_stack.last() {
            return cull.moved;
        }
        let margin = Element::SHOULD_RENDER_OVERSCAN_PX;
        (runtime.viewport_width > 0.0 && runtime.viewport_height > 0.0).then(|| Rect {
            x: -margin,
            y: -margin,
            width: runtime.viewport_width + 2.0 * margin,
            height: runtime.viewport_height + 2.0 * margin,
        })
    })
}

/// What culls a child without a transform that is being placed, in its layout
/// space; `None` outside of any element.
pub(crate) fn current_child_cull_rect() -> Option<Rect> {
    PLACEMENT_RUNTIME.with(|runtime| Some(runtime.borrow().child_clip_stack.last()?.rect))
}

impl From<LayoutFrame> for Rect {
    fn from(frame: LayoutFrame) -> Self {
        Self {
            x: frame.x,
            y: frame.y,
            width: frame.width.max(0.0),
            height: frame.height.max(0.0),
        }
    }
}

/// Whether some of a transformed host that is no element may show.
fn moved_host_may_show(host: &dyn ElementTrait, clip: Option<Rect>) -> bool {
    let bounds = host
        .as_any()
        .downcast_ref::<Text>()
        .and_then(Text::transformed_bounds);
    match (bounds, clip) {
        (Some(bounds), Some(clip)) => bounds.intersects(clip),
        _ => true,
    }
}

/// The box around `rect` as `matrix` draws it: everything if some of it is
/// behind the viewer.
pub(crate) fn transformed_bounds(matrix: Mat4, rect: Rect) -> Rect {
    let (right, bottom) = (rect.x + rect.width.max(0.0), rect.y + rect.height.max(0.0));
    let (mut min, mut max) = (glam::Vec2::INFINITY, glam::Vec2::NEG_INFINITY);
    for (x, y) in [
        (rect.x, rect.y),
        (right, rect.y),
        (right, bottom),
        (rect.x, bottom),
    ] {
        let corner = matrix * Vec4::new(x, y, 0.0, 1.0);
        if corner.w <= 0.000_001 {
            return EVERYWHERE;
        }
        let corner = glam::Vec2::new(corner.x, corner.y) / corner.w;
        (min, max) = (min.min(corner), max.max(corner));
    }
    Rect {
        x: min.x,
        y: min.y,
        width: max.x - min.x,
        height: max.y - min.y,
    }
}

#[cfg(test)]
mod tests;
