//! A recording with the property nodes to draw it with, for tests that change
//! either of them by hand.

use std::ops::{Deref, DerefMut};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::view::compositor::PropertyTrees;
use crate::view::compositor::property_tree::{
    ClipNodeId, ClipNodeRole, ClipNodeSnapshot, EffectNodeId, EffectNodeSnapshot,
    LayoutPositionNodeId, LayoutPositionNodeSnapshot, PropertyTreeState, ScrollNodeId,
    ScrollNodeSnapshot, TransformNodeId, TransformNodeSnapshot, VisualOffsetNodeId,
    VisualOffsetNodeSnapshot,
};
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::node_arena::NodeKey;
use crate::view::paint::PaintArtifact;

#[derive(Clone, Debug, Default)]
pub(crate) struct RecordedFrame {
    pub(crate) artifact: PaintArtifact,
    pub(crate) clip_nodes: Vec<ClipNodeSnapshot>,
    pub(crate) effect_nodes: Vec<EffectNodeSnapshot>,
    pub(crate) transform_nodes: Vec<TransformNodeSnapshot>,
    pub(crate) layout_position_nodes: Vec<LayoutPositionNodeSnapshot>,
    pub(crate) visual_offset_nodes: Vec<VisualOffsetNodeSnapshot>,
    pub(crate) scroll_nodes: Vec<ScrollNodeSnapshot>,
    pub(crate) owner_property_states: Vec<OwnerPropertyState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OwnerPropertyState {
    pub(crate) owner: NodeKey,
    pub(crate) paint: PropertyTreeState,
    pub(crate) descendants: PropertyTreeState,
}

impl RecordedFrame {
    /// With all nodes of `trees`, ordered by owner.
    pub(crate) fn new(artifact: PaintArtifact, trees: &PropertyTrees) -> Self {
        let clip = |id: &ClipNodeId| (id.owner, id.role == ClipNodeRole::ContentsClip);
        let clips = sorted(trees.clips.keys(), clip);
        let effects = sorted(trees.effects.keys(), |id| id.0);
        let transforms = sorted(trees.transforms.keys(), |id| id.0);
        let positions = sorted(trees.layout_positions.keys(), |id| id.0);
        let visuals = sorted(trees.visual_offsets.keys(), |id| id.0);
        let scrolls = sorted(trees.scrolls.keys(), |id| id.0);
        let states = sorted(trees.states.iter().map(|(owner, _)| owner), |owner| *owner);
        Self {
            artifact,
            clip_nodes: nodes(clips, |id| trees.clip_node_snapshot_for(id)),
            effect_nodes: nodes(effects, |id| trees.effect_node_snapshot_for(id)),
            transform_nodes: nodes(transforms, |id| trees.transform_snapshot_for(id)),
            layout_position_nodes: nodes(positions, |id| trees.layout_position_snapshot_for(id)),
            visual_offset_nodes: nodes(visuals, |id| trees.visual_offset_snapshot_for(id)),
            scroll_nodes: nodes(scrolls, |id| trees.scroll_snapshot_for(id)),
            owner_property_states: nodes(states, |owner| {
                let state = trees.node_state_for(owner)?;
                Some(OwnerPropertyState {
                    owner,
                    paint: state.paint,
                    descendants: state.descendants,
                })
            }),
        }
    }
}

fn sorted<'a, K: Copy + 'a, O: Ord>(
    ids: impl Iterator<Item = &'a K>,
    order: impl Fn(&K) -> O,
) -> Vec<K> {
    let mut ids: Vec<K> = ids.copied().collect();
    ids.sort_unstable_by_key(order);
    ids
}

fn nodes<K, N>(ids: Vec<K>, node: impl Fn(K) -> Option<N>) -> Vec<N> {
    let nodes = ids.into_iter().map(node);
    nodes.map(|node| node.expect("a node of its own")).collect()
}

impl Deref for RecordedFrame {
    type Target = PaintArtifact;

    fn deref(&self) -> &PaintArtifact {
        &self.artifact
    }
}

impl DerefMut for RecordedFrame {
    fn deref_mut(&mut self) -> &mut PaintArtifact {
        &mut self.artifact
    }
}

/// The nodes of a [`RecordedFrame`], by id.
pub(crate) struct ArtifactProperties {
    transforms: FxHashMap<TransformNodeId, TransformNodeSnapshot>,
    clips: FxHashMap<ClipNodeId, ClipNodeSnapshot>,
    effects: FxHashMap<EffectNodeId, EffectNodeSnapshot>,
    scrolls: FxHashMap<ScrollNodeId, ScrollNodeSnapshot>,
    layout_positions: FxHashMap<LayoutPositionNodeId, LayoutPositionNodeSnapshot>,
    visual_offsets: FxHashMap<VisualOffsetNodeId, VisualOffsetNodeSnapshot>,
    paint_clips: FxHashMap<NodeKey, Option<ClipNodeId>>,
}

impl ArtifactProperties {
    pub(crate) fn new(artifact: &RecordedFrame) -> Self {
        Self {
            transforms: by_id(&artifact.transform_nodes, |node| node.id),
            clips: by_id(&artifact.clip_nodes, |node| node.id),
            effects: by_id(&artifact.effect_nodes, |node| node.id),
            scrolls: by_id(&artifact.scroll_nodes, |node| node.id),
            layout_positions: by_id(&artifact.layout_position_nodes, |node| node.id),
            visual_offsets: by_id(&artifact.visual_offset_nodes, |node| node.id),
            paint_clips: artifact
                .owner_property_states
                .iter()
                .map(|state| (state.owner, state.paint.clip))
                .collect(),
        }
    }

    /// The owners with other nodes than in `old`.
    pub(crate) fn written_since(&self, old: &Self) -> FxHashSet<NodeKey> {
        let changes = [
            changed(&self.transforms, &old.transforms, |id| id.0),
            changed(&self.clips, &old.clips, |id| id.owner),
            changed(&self.effects, &old.effects, |id| id.0),
            changed(&self.scrolls, &old.scrolls, |id| id.0),
            changed(&self.layout_positions, &old.layout_positions, |id| id.0),
            changed(&self.visual_offsets, &old.visual_offsets, |id| id.0),
            changed(&self.paint_clips, &old.paint_clips, |owner| *owner),
        ];
        changes.into_iter().flatten().collect()
    }
}

/// The owners of the entries that differ.
pub(crate) fn changed<K: Copy + Eq + std::hash::Hash, V: PartialEq>(
    new: &FxHashMap<K, V>,
    old: &FxHashMap<K, V>,
    owner: impl Fn(&K) -> NodeKey,
) -> Vec<NodeKey> {
    let ids = new.keys().chain(old.keys());
    let ids = ids.filter(|id| new.get(id) != old.get(id));
    ids.map(owner).collect()
}

fn by_id<K: Eq + std::hash::Hash, N: Copy>(nodes: &[N], id: impl Fn(&N) -> K) -> FxHashMap<K, N> {
    nodes.iter().map(|node| (id(node), *node)).collect()
}

impl PropertySource for ArtifactProperties {
    fn transform(&self, id: TransformNodeId) -> Option<TransformNodeSnapshot> {
        self.transforms.get(&id).copied()
    }

    fn clip(&self, id: ClipNodeId) -> Option<ClipNodeSnapshot> {
        self.clips.get(&id).copied()
    }

    fn effect(&self, id: EffectNodeId) -> Option<EffectNodeSnapshot> {
        self.effects.get(&id).copied()
    }

    fn scroll(&self, id: ScrollNodeId) -> Option<ScrollNodeSnapshot> {
        self.scrolls.get(&id).copied()
    }

    fn layout_position(&self, id: LayoutPositionNodeId) -> Option<LayoutPositionNodeSnapshot> {
        self.layout_positions.get(&id).copied()
    }

    fn visual_offset(&self, id: VisualOffsetNodeId) -> Option<VisualOffsetNodeSnapshot> {
        self.visual_offsets.get(&id).copied()
    }

    fn paint_clip(&self, owner: NodeKey) -> Option<Option<ClipNodeId>> {
        self.paint_clips.get(&owner).copied()
    }
}
