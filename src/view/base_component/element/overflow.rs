//! What an element with [`Overflow::Visible`] shows outside of itself.
//!
//! It clips nothing, so its box bounds neither what is drawn below it nor
//! what can be hit there. Its children are culled by what culls the element,
//! it is rendered while one of them may show, and an ancestor that clips
//! looks at them as at children of its own.

use super::*;

impl Element {
    pub(crate) fn shows_overflow(&self) -> bool {
        self.computed_style.overflow == Overflow::Visible
    }

    /// Whether what is below this element may be drawn and hit outside of it.
    pub(crate) fn lets_overflow_out(&self) -> bool {
        self.shows_overflow() && !self.children.is_empty()
    }

    /// Whether `test` holds for the box of a rendered descendant that this
    /// element does not clip, in the space this element is laid out in. Those
    /// that a clip of their own lets out are left out, and where a transform
    /// draws a descendant does not count.
    pub(super) fn any_overflowing_box(
        &self,
        arena: &NodeArena,
        test: &mut dyn FnMut(Rect) -> bool,
    ) -> bool {
        if !self.lets_overflow_out() {
            return false;
        }
        let (dx, dy) = self.children_space_offset();
        let mut test = |rect: Rect| {
            test(Rect {
                x: rect.x - dx,
                y: rect.y - dy,
                ..rect
            })
        };
        self.children.iter().any(|&child| {
            let Some(node) = arena.get(child) else {
                return false;
            };
            let host = node.element.as_ref();
            let snapshot = host.box_model_snapshot();
            let escapes = || {
                host.is_deferred_to_root_viewport_render()
                    || host.retained_absolute_clip_mode_witness(child, arena)
                        != RetainedAbsoluteClipModeWitness::Normal
            };
            if !snapshot.should_render || escapes() {
                return false;
            }
            test(Rect {
                x: snapshot.x,
                y: snapshot.y,
                width: snapshot.width,
                height: snapshot.height,
            }) || crate::view::base_component::host_element(host)
                .is_some_and(|element| element.any_overflowing_box(arena, &mut test))
        })
    }

    /// The box around all this element shows without clipping it.
    pub(super) fn unclipped_frame(&self, arena: &NodeArena) -> LayoutFrame {
        let own = self.current_frame();
        let mut shown: Option<Rect> = (own.width > 0.0 && own.height > 0.0).then(|| own.into());
        self.any_overflowing_box(arena, &mut |rect| {
            if rect.width > 0.0 && rect.height > 0.0 {
                shown = Some(shown.map_or(rect, |shown| union_rect(shown, rect)));
            }
            false
        });
        shown.map_or(own, |shown| LayoutFrame {
            x: shown.x,
            y: shown.y,
            width: shown.width,
            height: shown.height,
        })
    }

    /// Whether this element, or what it shows outside of itself, may show.
    pub(super) fn may_show_unclipped(&self, cull: ChildCull, arena: &NodeArena) -> bool {
        self.frame_may_show(self.current_frame(), cull)
            || (self.lets_overflow_out() && self.frame_may_show(self.unclipped_frame(arena), cull))
    }

    /// Keeps this element rendered while something below it may show outside
    /// of it, once the children are placed.
    pub(super) fn sync_overflow(&mut self, arena: &NodeArena) {
        if !self.layout_state.should_render && self.lets_overflow_out() {
            // Nothing culls the content of a root.
            let shows = self
                .current_child_cull()
                .is_none_or(|cull| self.may_show_unclipped(cull, arena));
            self.layout_state.should_render = shows;
        }
    }

    /// What culls the children if this element does not clip them, in their
    /// layout space.
    pub(super) fn overflow_cull_rect(&self) -> Rect {
        let around = if self.is_transformed() {
            // It bounds them in another space.
            None
        } else if self.computed_style.position.mode() != PositionMode::Absolute {
            self.inherited_paint_cull_rect
        } else if self.computed_style.position.clip_mode() == ClipMode::Viewport {
            // Below a transform it is not known where the viewport is.
            None
        } else {
            self.absolute_clip_rect.map(|clip| {
                let margin = Self::SHOULD_RENDER_OVERSCAN_PX;
                Rect {
                    x: clip.x - margin,
                    y: clip.y - margin,
                    width: clip.width + 2.0 * margin,
                    height: clip.height + 2.0 * margin,
                }
            })
        };
        around.map_or(moved_cull::EVERYWHERE, |around| {
            self.inherited_cull_in_children_space(around)
        })
    }
}

fn union_rect(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}
