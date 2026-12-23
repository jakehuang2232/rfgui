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
    /// The node's own paint inputs in relative geometry, as the paint
    /// generation observer compares them: culling outcome, sizes, insets,
    /// scroll, inline fragments, layout-transition offsets, whether a
    /// transform applies, and decoration.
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

impl Element {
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
            && self.inline_ifc_rollout_packages.is_none()
            // Only an edge against the layout parent is a plain move.
            && self.spatial_placement_snapshot.is_some_and(|snapshot| {
                matches!(
                    snapshot.reference(),
                    SpatialPositionReferenceSnapshot::LayoutParent(None)
                )
            });
        PlaceWitness {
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
            && before.signature == after.signature
            && before.child_clip == after.child_clip
            && !(moved && (before.pinned || after.pinned))
        {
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
