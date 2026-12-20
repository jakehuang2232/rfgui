use super::*;
use crate::view::compositor::property_tree::{
    ClipNodeSnapshot, EffectNodeSnapshot, PropertyTreeState,
};

struct Inputs {
    seeds: Vec<(NodeKey, PropertyTreeState)>,
    supplied_clips: usize,
    supplied_effects: usize,
}
fn seeds(artifact: &PaintArtifact) -> impl Iterator<Item = (NodeKey, PropertyTreeState)> + '_ {
    artifact
        .chunks
        .iter()
        .map(|chunk| (chunk.owner, chunk.properties))
        .chain(
            artifact
                .owner_property_states
                .iter()
                .flat_map(|state| [(state.owner, state.paint), (state.owner, state.descendants)]),
        )
}
impl Inputs {
    fn new(artifact: &PaintArtifact) -> Self {
        Self {
            seeds: seeds(artifact).collect(),
            supplied_clips: artifact.clip_nodes.len(),
            supplied_effects: artifact.effect_nodes.len(),
        }
    }
    fn matches(&self, artifact: &PaintArtifact) -> bool {
        self.supplied_clips == artifact.clip_nodes.len()
            && self.supplied_effects == artifact.effect_nodes.len()
            && self.seeds.iter().copied().eq(seeds(artifact))
    }
}

/// Retain closure topology/order and exact values whose stores were not written.
/// Changed or unproven stores are read again. Dirty flags are never an
/// absence-of-write proof.
pub(in super::super) struct PropertyClosureCache {
    stamp: crate::view::compositor::property_tree::PropertyStoreStamp,
    inputs: Inputs,
    clips: Vec<ClipNodeSnapshot>,
    effects: Vec<EffectNodeSnapshot>,
    transforms: Vec<TransformNodeSnapshot>,
    positions: Vec<LayoutPositionNodeSnapshot>,
    visuals: Vec<VisualOffsetNodeSnapshot>,
    scrolls: Vec<ScrollNodeSnapshot>,
}
fn refresh<S: Copy>(
    old: &[S],
    writes: Option<&rustc_hash::FxHashSet<NodeKey>>,
    owner: impl Fn(&S) -> NodeKey,
    mut fetch: impl FnMut(&S) -> Option<S>,
    same_edges: impl Fn(&S, &S) -> bool,
) -> Option<Vec<S>> {
    old.iter()
        .map(|before| {
            if writes.is_some_and(|keys| !keys.contains(&owner(before))) {
                return Some(*before);
            }
            let now = fetch(before)?;
            same_edges(before, &now).then_some(now)
        })
        .collect()
}
impl PropertyClosureCache {
    fn replay(&mut self, artifact: &mut PaintArtifact, trees: &PropertyTrees) -> Option<()> {
        if !self.inputs.matches(artifact) {
            return None;
        }
        let writes = trees.property_writes_since(&self.stamp);
        // An owner-local clip adds its owner's spatial chains to the closure.
        let clips = refresh(
            &self.clips,
            writes.as_deref(),
            |n| n.owner,
            |n| trees.clip_node_snapshot_for(n.id),
            |a, b| {
                a.id == b.id
                    && a.owner == b.owner
                    && a.parent == b.parent
                    && a.geometry.is_owner_local() == b.geometry.is_owner_local()
            },
        )?;
        let effects = refresh(
            &self.effects,
            writes.as_deref(),
            |n| n.owner,
            |n| trees.effect_node_snapshot_for(n.id),
            |a, b| a.id == b.id && a.owner == b.owner && a.parent == b.parent,
        )?;
        // Closure construction only appends missing ancestors. The supplied
        // counts were checked above, so comparing the prefixes validates
        // every supplied ID, its order and its current value in one pass.
        if !clips.starts_with(&artifact.clip_nodes) || !effects.starts_with(&artifact.effect_nodes)
        {
            return None;
        }
        let transforms = refresh(
            &self.transforms,
            writes.as_deref(),
            |n| n.owner,
            |n| trees.transform_snapshot_for(n.id),
            |a, b| a.id == b.id && a.owner == b.owner && a.parent == b.parent,
        )?;
        let positions = refresh(
            &self.positions,
            writes.as_deref(),
            |n| n.owner,
            |n| trees.layout_position_snapshot_for(n.id),
            |a, b| {
                a.id == b.id
                    && a.owner == b.owner
                    && a.reference == b.reference
                    && a.reference_scroll == b.reference_scroll
            },
        )?;
        let visuals = refresh(
            &self.visuals,
            writes.as_deref(),
            |n| n.owner,
            |n| trees.visual_offset_snapshot_for(n.id),
            |a, b| a.id == b.id && a.owner == b.owner && a.parent == b.parent,
        )?;
        let scrolls = refresh(
            &self.scrolls,
            writes.as_deref(),
            |n| n.owner,
            |n| trees.scroll_snapshot_for(n.id),
            |a, b| a.id == b.id && a.owner == b.owner && a.parent == b.parent,
        )?;
        // The same seeds plus every same parent/reference edge imply the same
        // complete closure the miss path walked. Publish only after all
        // fetches/comparisons succeed; a miss walks the closure again.
        self.clips.clone_from(&clips);
        self.effects.clone_from(&effects);
        self.transforms.clone_from(&transforms);
        self.positions.clone_from(&positions);
        self.visuals.clone_from(&visuals);
        self.scrolls.clone_from(&scrolls);
        self.stamp = trees.property_store_stamp();
        artifact.clip_nodes = clips;
        artifact.effect_nodes = effects;
        artifact.transform_nodes = transforms;
        artifact.layout_position_nodes = positions;
        artifact.visual_offset_nodes = visuals;
        artifact.scroll_nodes = scrolls;
        Some(())
    }
}

/// [`populate_referenced_property_snapshots`] reusing the closure `cache`
/// kept from an earlier frame while its inputs are unchanged.
pub(super) fn populate(
    artifact: &mut PaintArtifact,
    trees: &PropertyTrees,
    cache: &mut crate::view::paint::RecordingCache,
) -> Result<(), FxHashSet<NodeKey>> {
    if cache
        .property_closure
        .as_mut()
        .and_then(|entry| entry.replay(artifact, trees))
        .is_some()
    {
        cache.property_closure_hits += 1;
        return Ok(());
    }
    let inputs = Inputs::new(artifact);
    populate_referenced_property_snapshots(artifact, trees)?;
    cache.property_closure = Some(PropertyClosureCache {
        stamp: trees.property_store_stamp(),
        inputs,
        clips: artifact.clip_nodes.clone(),
        effects: artifact.effect_nodes.clone(),
        transforms: artifact.transform_nodes.clone(),
        positions: artifact.layout_position_nodes.clone(),
        visuals: artifact.visual_offset_nodes.clone(),
        scrolls: artifact.scroll_nodes.clone(),
    });
    Ok(())
}
