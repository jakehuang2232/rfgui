//! Places what is out of the flow of a line in the order of the tree, between
//! what is in the line, so that each finds the anchors that stand before it.

use super::*;

/// A walk through what the root of a formatting context places, from the root
/// into its spans.
pub(super) struct LineOrder {
    /// The root and the spans around what is placed next, outermost first.
    open: Vec<OpenLine>,
    /// That of the root.
    placement: LayoutPlacement,
    places_positioned: bool,
}

struct OpenLine {
    /// `None` for the root.
    span: Option<NodeKey>,
    /// The children, and whether they are out of the flow. Empty when none is.
    children: Vec<(NodeKey, bool)>,
    next: usize,
    /// For the children out of the flow.
    placement: LayoutPlacement,
}

impl LineOrder {
    /// `placement` is that of `root`, and `positioned` that of its children
    /// out of the flow. Without `places_positioned` those are left alone, as
    /// are those of the spans.
    pub(super) fn new(
        root: &Element,
        placement: LayoutPlacement,
        positioned: Option<LayoutPlacement>,
        places_positioned: bool,
        arena: &NodeArena,
    ) -> Self {
        let children = match positioned {
            Some(_) if places_positioned => root.children_with_positioned(arena),
            _ => Vec::new(),
        };
        let root = OpenLine {
            span: None,
            children,
            next: 0,
            placement: positioned.unwrap_or(placement),
        };
        Self {
            open: vec![root],
            placement,
            places_positioned,
        }
    }

    /// Places what comes before `key`, which is in the line.
    pub(super) fn advance_to(&mut self, key: NodeKey, arena: &mut NodeArena) {
        let parent = arena.parent_of(key);
        while let Some(line) = self
            .open
            .pop_if(|line| line.span.is_some() && line.span != parent)
        {
            line.close(arena);
        }
        if let Some(line) = self.open.last_mut() {
            line.place_until(Some(key), arena);
        }
    }

    /// Goes into a span once it has its box: makes it known as an anchor and
    /// as the closest ancestor, as `Element::place` does for an element. A
    /// span has no `place` of its own.
    pub(super) fn enter(&mut self, span: NodeKey, arena: &mut NodeArena) {
        let around = self.placement;
        let places_positioned = self.places_positioned;
        let line = arena.with_element_taken_classified(span, |node, arena| {
            let line = node.as_any_mut().downcast_mut::<Element>().map(|element| {
                if let Some(clip) = element.current_parent_child_clip() {
                    element.anchor_parent_clip_rect = Some(clip.rect);
                }
                element.update_anchor_snapshot();
                element.push_ancestor_anchor_scope();
                let origin = element.layout_state.layout_inner_position;
                let size = element.layout_state.layout_inner_size;
                OpenLine {
                    span: Some(span),
                    children: if places_positioned {
                        element.children_with_positioned(arena)
                    } else {
                        Vec::new()
                    },
                    next: 0,
                    // Against the box its fragments span, as an element's
                    // positioned children are against its inner box.
                    placement: LayoutPlacement {
                        parent_x: origin.x,
                        parent_y: origin.y,
                        visual_offset_x: 0.0,
                        visual_offset_y: 0.0,
                        available_width: size.width,
                        available_height: size.height,
                        percent_base_width: Some(size.width),
                        percent_base_height: Some(size.height),
                        ..around
                    },
                }
            });
            (line, None)
        });
        self.open.extend(line.flatten());
    }

    /// Places what comes after everything in the lines.
    pub(super) fn finish(mut self, arena: &mut NodeArena) {
        while let Some(line) = self.open.pop() {
            line.close(arena);
        }
    }
}

impl OpenLine {
    fn place_until(&mut self, key: Option<NodeKey>, arena: &mut NodeArena) {
        while let Some(&(child, is_positioned)) = self.children.get(self.next) {
            if Some(child) == key {
                return;
            }
            self.next += 1;
            if is_positioned {
                with_layout_place_profile(|profile| {
                    profile.child_place_calls += 1;
                    profile.absolute_child_place_calls += 1;
                });
                moved_cull::in_scope_of_span(arena, self.span, |arena| {
                    place_child(arena, child, self.placement);
                });
            }
        }
    }

    fn close(mut self, arena: &mut NodeArena) {
        self.place_until(None, arena);
        if self.span.is_some() {
            PLACEMENT_RUNTIME.with(|runtime| runtime.borrow_mut().ancestor_stack.pop());
        }
    }
}

impl Element {
    /// The children and whether each is out of the flow; empty when none is.
    fn children_with_positioned(&self, arena: &NodeArena) -> Vec<(NodeKey, bool)> {
        let is_positioned = self.compute_children_absolute_mask(arena);
        if !is_positioned.contains(&true) {
            return Vec::new();
        }
        self.children.iter().copied().zip(is_positioned).collect()
    }
}
