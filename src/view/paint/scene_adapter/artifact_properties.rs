//! Property nodes read from an artifact's snapshots, for artifacts made by
//! hand.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::view::compositor::property_tree::{
    ClipNodeId, ClipNodeSnapshot, EffectNodeId, EffectNodeSnapshot, LayoutPositionNodeId,
    LayoutPositionNodeSnapshot, ScrollNodeId, ScrollNodeSnapshot, TransformNodeId,
    TransformNodeSnapshot, VisualOffsetNodeId, VisualOffsetNodeSnapshot,
};
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::node_arena::NodeKey;
use crate::view::paint::PaintArtifact;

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
    pub(crate) fn new(artifact: &PaintArtifact) -> Self {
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
