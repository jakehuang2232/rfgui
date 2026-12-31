//! How a full `place` changed an Element, for the arena's change
//! classification. A place that changed nothing a recording of the node
//! reads, apart from where the node sits against its layout frame, is an own
//! move ([`NodeChange::Move`]): its recorded paint is relative to that frame,
//! and the property tree carries where the frame is. Anything else, and
//! anything the witness cannot tell, is a mutation.
use super::*;

/// What a recording of the node reads that a place can change, read before
/// and after the place.
#[derive(PartialEq)]
pub(super) struct PlaceWitness {
    /// The node's own paint inputs that a place writes. Decoration is not
    /// among them: it comes from the style, which a place only reads.
    inputs: PlacedPaintInputs,
    /// Of the inline fragments, if there are any.
    fragments: Option<u64>,
    /// Its lengths can depend on the size of the window.
    backdrop: Option<Arc<BackdropLook>>,
    #[cfg(test)]
    signature: u64,
    /// Which children render outside the inner clip, when the children are
    /// clipped. Child boxes decide both, and the child mask records them.
    child_clip: Option<Arc<[bool]>>,
    /// Where the node sits, in viewport space.
    position: [u32; 2],
    /// Its recorded inputs are all covered above. Otherwise no place of it
    /// is a move.
    movable: bool,
    /// A recorded input reads the viewport position: the child mask's
    /// scissor or scroll admission. Moving it is a mutation. A transform
    /// does not pin: the property tree carries it about the node's own box.
    pinned: bool,
}

/// See [`Element::placed_paint_inputs`].
pub(super) type PlacedPaintInputs = [u32; 26];

impl Element {
    /// The part of the paint signature that a place writes, except for the
    /// inline fragments: culling outcome, sizes, insets, corners, scroll and
    /// layout-transition offsets, and whether a transform applies. Its matrix
    /// is composition state the property tree carries, never recorded. All of
    /// it is relative to the node's layout frame. Whatever a place writes and
    /// a recording reads belongs here.
    pub(super) fn placed_paint_inputs(&self) -> PlacedPaintInputs {
        let layout = &self.layout_state;
        let transition = &self.layout_transition;
        let flags = [
            layout.should_render,
            self.backface_culled,
            self.core.should_paint,
            self.resolved_transform.is_some(),
            transition.override_width.is_some(),
            transition.override_height.is_some(),
        ];
        let flags = flags
            .iter()
            .fold(0, |bits, &flag| bits << 1 | u32::from(flag));
        let direction = match self.scroll_direction {
            ScrollDirection::None => 0,
            ScrollDirection::Vertical => 1,
            ScrollDirection::Horizontal => 2,
            ScrollDirection::Both => 3,
        };
        let numbers = [
            layout.layout_size.width.max(0.0),
            layout.layout_size.height.max(0.0),
            layout.layout_inner_size.width.max(0.0),
            layout.layout_inner_size.height.max(0.0),
            layout.content_size.width.max(0.0),
            layout.content_size.height.max(0.0),
            self.padding.left,
            self.padding.right,
            self.padding.top,
            self.padding.bottom,
            self.border_widths.left,
            self.border_widths.right,
            self.border_widths.top,
            self.border_widths.bottom,
            self.border_radii.top_left,
            self.border_radii.top_right,
            self.border_radii.bottom_right,
            self.border_radii.bottom_left,
            self.scroll.offset.x,
            self.scroll.offset.y,
            transition.visual_offset_x,
            transition.visual_offset_y,
            transition.override_width.unwrap_or(0.0),
            transition.override_height.unwrap_or(0.0),
        ];
        let mut inputs = [0; 26];
        inputs[0] = flags;
        inputs[1] = direction;
        for (input, number) in inputs[2..].iter_mut().zip(numbers) {
            *input = number.to_bits();
        }
        inputs
    }

    /// The inline fragments' part of the paint signature.
    pub(super) fn hash_paint_fragments(&self, hasher: &mut impl Hasher) {
        self.inline_span.paint_fragments.len().hash(hasher);
        let origin = self.layout_state.layout_position;
        for fragment in &self.inline_span.paint_fragments {
            hash_f32(hasher, fragment.x - origin.x);
            hash_f32(hasher, fragment.y - origin.y);
            hash_f32(hasher, fragment.width.max(0.0));
            hash_f32(hasher, fragment.height.max(0.0));
        }
    }

    pub(super) fn place_witness(&self, arena: &NodeArena) -> PlaceWitness {
        let classification = self.child_clip_classification(arena);
        let child_clip = classification
            .clip_children
            .then_some(classification.outside_inner_clip);
        let movable = self.paint_signature_inputs_are_tracked()
            // Viewport and anchor-parent clipping, and deferral to the root
            // viewport, read the viewport position.
            && (self.computed_style.position.mode() != PositionMode::Absolute
                || self.computed_style.position.clip_mode() == ClipMode::Parent)
            // An inline formatting context installs these; their packages
            // are not in the signature.
            && !self.inline_ifc_owned_by_root
            && self.inline_span.packages.is_none()
            // Only an edge against the layout parent is a plain move.
            && self.spatial_placement_snapshot.is_some_and(|snapshot| {
                matches!(
                    snapshot.reference(),
                    SpatialPositionReferenceSnapshot::LayoutParent(None)
                )
            });
        let has_fragments = !self.inline_span.paint_fragments.is_empty();
        PlaceWitness {
            inputs: self.placed_paint_inputs(),
            fragments: has_fragments.then(|| {
                let mut hasher = crate::view::compositor::paint_signature_hasher();
                self.hash_paint_fragments(&mut hasher);
                hasher.finish()
            }),
            backdrop: self.features.backdrop.clone(),
            #[cfg(test)]
            signature: self.retained_paint_signature(),
            pinned: child_clip.is_some() || self.scroll_direction != ScrollDirection::None,
            child_clip,
            position: [
                self.layout_state.layout_position.x.to_bits(),
                self.layout_state.layout_position.y.to_bits(),
            ],
            movable,
        }
    }

    /// Whether the node changed since the last layout, so that this place
    /// is a mutation whatever it does: then reading the witness is wasted.
    /// A node the arena cannot find by its id counts as changed.
    pub(super) fn mutated_since_layout(&self, arena: &NodeArena) -> bool {
        arena
            .find_by_stable_id(self.core.id)
            .is_none_or(|key| arena.mutated_since_layout(key))
    }

    /// How the full place that read `before` changed the node.
    pub(super) fn place_change_since(
        &self,
        before: &PlaceWitness,
        arena: &NodeArena,
    ) -> NodeChange {
        let after = self.place_witness(arena);
        let moved = before.position != after.position;
        if before.movable
            && after.movable
            && before.inputs == after.inputs
            && before.fragments == after.fragments
            && before.backdrop == after.backdrop
            && before.child_clip == after.child_clip
            && !(moved && (before.pinned || after.pinned))
        {
            #[cfg(test)]
            assert_eq!(before.signature, after.signature, "a move changed paint");
            NodeChange::Move
        } else {
            NodeChange::Mutation
        }
    }

    /// How the last `place` changed the node: `None` when it found nothing
    /// to do. Reading it resets it to a mutation.
    pub(crate) fn take_place_change(&mut self) -> Option<NodeChange> {
        std::mem::replace(&mut self.place_change, Some(NodeChange::Mutation))
    }
}

/// How the `place` just run on `node` changed it. A Text reports only that
/// it found nothing to do; other hosts report nothing, so their places are
/// mutations.
pub(crate) fn take_place_change(node: &mut Box<dyn ElementTrait>) -> Option<NodeChange> {
    if let Some(text) = node.as_any().downcast_ref::<Text>() {
        return text.was_placed().then_some(NodeChange::Mutation);
    }
    node.as_any_mut()
        .downcast_mut::<Element>()
        .map_or(Some(NodeChange::Mutation), Element::take_place_change)
}

#[cfg(test)]
mod tests;
