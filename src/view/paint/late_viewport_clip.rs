//! Proves the clip of a node that paints late: the viewport's, instead of
//! every clip around it.

use super::PaintDeferredViewportSelfClipWitness;
use crate::view::compositor::PropertyTrees;
use crate::view::compositor::property_tree::{
    ClipBehavior, ClipNodeId, ClipNodeRole, EffectNodeId, PropertyTreeState,
};
use crate::view::node_arena::{NodeArena, NodeKey};

pub(super) fn exact_deferred_viewport_self_clip_witness(
    arena: &NodeArena,
    owner: NodeKey,
    property_trees: &PropertyTrees,
) -> Option<PaintDeferredViewportSelfClipWitness> {
    let node = arena.get(owner)?;
    let stable_id = node.element.stable_id();
    let id = ClipNodeId {
        owner,
        role: ClipNodeRole::SelfClip,
    };
    // A deferred host that reports no clip of its own paints under the
    // viewport clip the property tree gave it.
    let geometry = match node
        .element
        .exact_retained_deferred_viewport_self_clip_geometry(owner, arena)
    {
        Some(geometry) => geometry,
        None if node.element.is_deferred_to_root_viewport_render() => {
            property_trees.clips.get(&id)?.geometry
        }
        None => return None,
    };
    let state = property_trees.node_state_for(owner)?;
    let exact_clip_state = PropertyTreeState {
        clip: Some(id),
        ..Default::default()
    };
    let effect_id = EffectNodeId(owner);
    let exact_clip_effect_state = PropertyTreeState {
        clip: Some(id),
        effect: Some(effect_id),
        ..Default::default()
    };
    let exact_root_effect = property_trees
        .effects
        .get(&effect_id)
        .is_some_and(|effect| {
            effect.owner == owner
                && effect.parent.is_none()
                && effect.opacity.is_finite()
                && (0.0..=1.0).contains(&effect.opacity)
                && effect.generation != 0
        });
    let state_is_exact = (state.paint.legacy_boundary_eq(exact_clip_state)
        && state.descendants.legacy_boundary_eq(exact_clip_state))
        || (exact_root_effect
            && state.paint.legacy_boundary_eq(exact_clip_effect_state)
            && state
                .descendants
                .legacy_boundary_eq(exact_clip_effect_state));
    // This witness only proves the late Replace clip.
    let generic_clip_scope = state.paint.clip == Some(id)
        && property_trees
            .clip_snapshot_for(state.descendants.clip)
            .is_some_and(|chain| {
                // Descendants may tighten this owner's scope, but cannot
                // replace it or borrow another owner's contents clip.
                chain
                    .iter()
                    .position(|clip| clip.id == id)
                    .is_some_and(|at| {
                        chain[at].behavior == ClipBehavior::Replace
                            && chain[..at].iter().all(|clip| {
                                clip.owner == owner
                                    && clip.id.owner == owner
                                    && clip.id.role == ClipNodeRole::ContentsClip
                                    && clip.behavior == ClipBehavior::Intersect
                                    && clip.generation != 0
                            })
                    })
            });
    if !generic_clip_scope && !state_is_exact {
        return None;
    }
    let clip_chain = property_trees.clip_snapshot_for(Some(id))?;
    let mut clip = *clip_chain.first()?;
    if generic_clip_scope {
        // A Replace self clip supersedes its inherited ancestors.
        clip.parent = None;
    } else if clip_chain.len() != 1 {
        return None;
    }
    PaintDeferredViewportSelfClipWitness::new(owner, stable_id, clip, geometry)
}
